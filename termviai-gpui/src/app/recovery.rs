//! The last live session is independent of reusable workspace templates.
use super::*;
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

const VERSION: u8 = 1;
const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MAX_PANES: usize = 256;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Snapshot {
    version: u8,
    active: usize,
    groups: Vec<Group>,
    panes: BTreeMap<usize, Slot>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Group {
    name: String,
    number: usize,
    saved_id: Option<String>,
    selected: usize,
    tabs: Vec<WindowTab>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct WindowTab {
    name: String,
    custom_name: bool,
    saved: Option<String>,
    layout: Layout,
    focus: Option<usize>,
    zoom: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Slot {
    host: Option<Destination>,
    ticket: Option<Ticket>,
}

// Explicit allowlist. Never serialize Host, authentication attempts or terminal contents.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
struct Destination {
    saved: bool,
    label: String,
    address: String,
    port: u16,
    username: String,
    chain_id: String,
    chain: Vec<String>,
    jump_host: String,
}

impl Destination {
    fn capture(h: &Host, saved: bool) -> Self {
        Self {
            saved,
            label: h.label.clone(),
            address: h.address.clone(),
            port: h.port,
            username: h.username.clone(),
            chain_id: h.chain_id.clone(),
            chain: h.chain.clone(),
            jump_host: h.jump_host.clone(),
        }
    }
    fn host(&self) -> Host {
        Host {
            label: self.label.clone(),
            address: self.address.clone(),
            port: self.port,
            username: self.username.clone(),
            chain_id: self.chain_id.clone(),
            chain: self.chain.clone(),
            jump_host: self.jump_host.clone(),
            ..Host::default()
        }
    }
}

impl Slot {
    fn intent(&self, store: &HostStore, host: Option<&Host>) -> Intent {
        if self.host.as_ref().is_some_and(|d| d.saved)
            && host.and_then(|h| store.current_host(h)).is_none()
        {
            return Intent::Offline(
                self.ticket.clone(),
                "Saved host unavailable. Original session preserved.",
            );
        }
        match &self.ticket {
            Some(ticket) => Intent::Resume(ticket.clone(), false),
            None => Intent::Offline(
                None,
                "No persistent session. Reconnect to start a new shell.",
            ),
        }
    }
}

fn validate_layout(layout: &Layout, depth: usize) -> Result<()> {
    ensure!(depth <= 48, "Too many nested splits");
    if let Layout::Split {
        first,
        second,
        ratio,
        ..
    } = layout
    {
        ensure!(*ratio > 0. && *ratio < 1., "Invalid split ratio");
        validate_layout(first, depth + 1)?;
        validate_layout(second, depth + 1)?;
    }
    Ok(())
}

impl Snapshot {
    fn validate(&self) -> Result<()> {
        ensure!(self.version == VERSION, "Unknown session format");
        ensure!(self.panes.len() <= MAX_PANES, "Too many restored terminals");
        ensure!(
            self.active < self.groups.len().max(1),
            "Invalid active group"
        );
        let mut ids = HashSet::new();
        let mut bindings = HashSet::new();
        for group in &self.groups {
            ensure!(group.selected < group.tabs.len(), "Invalid selected tab");
            for tab in &group.tabs {
                validate_layout(&tab.layout, 0)?;
                let members = tab.layout.panes();
                for p in [tab.focus, tab.zoom].into_iter().flatten() {
                    ensure!(members.contains(&p), "Invalid pane selection");
                }
                let mut persistent = false;
                for id in members {
                    ensure!(
                        (1..=u32::MAX as usize).contains(&id) && ids.insert(id),
                        "Invalid pane ID"
                    );
                    let slot = self.panes.get(&id).context("Missing pane")?;
                    if let Some(d) = &slot.host {
                        d.host().validate()?;
                    }
                    if let Some(t) = &slot.ticket {
                        ensure!(slot.host.is_some(), "Missing SSH host");
                        ensure!(bindings.insert(t.binding()), "Duplicate session binding");
                        persistent = true;
                    }
                }
                ensure!(persistent, "Missing session binding");
            }
        }
        ensure!(ids.len() == self.panes.len(), "Unused pane records");
        Ok(())
    }

    fn capture(app: &AppView) -> Self {
        let mut result = Self {
            version: VERSION,
            active: 0,
            groups: vec![],
            panes: BTreeMap::new(),
        };
        // A stale pane after explicit takeover must never compete with the current owner.
        let mut owners = HashMap::new();
        let mut slots = BTreeMap::new();
        for id in app.tabs.iter().flat_map(|t| t.layout.panes()) {
            let Some(p) = app.panes.get(&id) else {
                continue;
            };
            let link = &p.session.remote;
            if link.expired.load(Ordering::Acquire) {
                continue;
            }
            let ticket = link.ticket().map(|t| t.for_restart());
            if let Some(t) = &ticket {
                let (peer, uuid) = t.binding();
                let key = (peer.clone(), uuid);
                if let Some(&old) = owners.get(&key) {
                    if !p.session.online() {
                        continue;
                    }
                    slots.remove(&old);
                }
                owners.insert(key, id);
            }
            slots.insert(
                id,
                Slot {
                    host: p
                        .host
                        .as_ref()
                        .map(|h| Destination::capture(h, p.saved_host)),
                    ticket,
                },
            );
        }
        for (index, group) in app.tab_groups.iter().enumerate() {
            let mut tabs = vec![];
            let mut selected = 0;
            let current = if app.active_tab_group == index && matches!(app.page, Page::Terminal(_))
            {
                app.page
            } else {
                app.group_page(index)
            };
            for tab in app.tabs.iter().filter(|t| t.group == index) {
                let ids = tab.layout.panes();
                if !ids
                    .iter()
                    .any(|id| slots.get(id).is_some_and(|p| p.ticket.is_some()))
                {
                    continue;
                }
                let mut layout = tab.layout.clone();
                for id in ids {
                    if let Some(slot) = slots.remove(&id) {
                        result.panes.insert(id, slot);
                    } else {
                        // At least one live ticket remains in this tree.
                        layout = layout.remove(id).unwrap();
                    }
                }
                let members = layout.panes();
                if current == Page::Terminal(tab.id) {
                    selected = tabs.len();
                }
                let focus = if app.page == Page::Terminal(tab.id) {
                    app.focused.or(tab.last_focused)
                } else {
                    tab.last_focused
                };
                tabs.push(WindowTab {
                    name: tab.name.clone(),
                    custom_name: tab.custom_name,
                    saved: tab.saved.clone(),
                    layout,
                    focus: focus.filter(|p| members.contains(p)),
                    zoom: tab.zoom.filter(|p| members.contains(p)),
                });
            }
            if tabs.is_empty() {
                continue;
            }
            if app.active_tab_group == index {
                result.active = result.groups.len();
            }
            result.groups.push(Group {
                name: group.name.clone(),
                number: group.number,
                saved_id: group.saved_id.clone(),
                selected,
                tabs,
            });
        }
        result
    }
}

pub(super) struct Recovery {
    _lock: File,
    path: PathBuf,
    last: Option<Snapshot>,
    pending: Option<std::thread::JoinHandle<Result<Option<Snapshot>>>>,
}

impl Recovery {
    fn open(dir: &Path) -> Result<Option<Self>> {
        fs::create_dir_all(dir)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("session-restore.lock"))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(e)) => return Err(e.into()),
        }
        let path = dir.join("session-restore.json");
        let last = match File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
                ensure!(bytes.len() as u64 <= MAX_BYTES, "Session file too large");
                let snapshot: Snapshot = serde_json::from_slice(&bytes)?;
                snapshot.validate()?;
                Some(snapshot)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        Ok(Some(Self {
            _lock: lock,
            path,
            last,
            pending: None,
        }))
    }

    fn write(path: &Path, snapshot: Snapshot) -> Result<Option<Snapshot>> {
        if snapshot.groups.is_empty() {
            match fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => return Ok(None),
            }
        }
        snapshot.validate()?;
        let bytes = serde_json::to_vec(&snapshot)?;
        ensure!(bytes.len() as u64 <= MAX_BYTES, "Session file too large");
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist(path)?;
        Ok(Some(snapshot))
    }

    fn finish(&mut self) -> Result<()> {
        if let Some(job) = self.pending.take() {
            self.last = job
                .join()
                .map_err(|_| anyhow::anyhow!("Session writer stopped"))??;
        }
        Ok(())
    }

    // At most one disk write in flight. The next tick samples the latest layout
    // instead of growing a queue while a divider is dragged.
    fn save(&mut self, snapshot: Snapshot, closing: bool) -> Result<()> {
        if !closing && self.pending.as_ref().is_some_and(|job| !job.is_finished()) {
            return Ok(());
        }
        let previous = self.finish();
        if !closing {
            previous?;
        }
        if self.last.as_ref() == Some(&snapshot)
            || self.last.is_none() && snapshot.groups.is_empty()
        {
            return Ok(());
        }
        if closing {
            self.last = Self::write(&self.path, snapshot)?;
        } else {
            let path = self.path.clone();
            self.pending =
                Some(std::thread::Builder::new().spawn(move || Self::write(&path, snapshot))?);
        }
        Ok(())
    }
}

impl Drop for Recovery {
    fn drop(&mut self) {
        let _ = self.finish();
    }
}

impl AppView {
    pub(super) fn checkpoint(&mut self, closing: bool, cx: &mut Context<Self>) {
        let Some(store) = self.recovery.as_ref() else {
            return;
        };
        if store.last.is_none()
            && store.pending.is_none()
            && !self
                .panes
                .values()
                .any(|p| p.session.remote.ticket().is_some())
        {
            return;
        }
        let snapshot = Snapshot::capture(self);
        if let Err(e) = self.recovery.as_mut().unwrap().save(snapshot, closing) {
            self.fail(format!("Could not save session layout: {e}"));
            cx.notify();
        }
    }

    pub fn restore_at_startup(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let path = HostStore::path();
        self.recovery = match Recovery::open(path.parent().unwrap()) {
            Ok(recovery) => recovery,
            Err(e) => {
                self.fail(format!(
                    "Session restore disabled. Previous file preserved: {e}"
                ));
                return false;
            }
        };
        let Some(snapshot) = self.recovery.as_ref().and_then(|r| r.last.clone()) else {
            return false;
        };
        if snapshot.groups.is_empty() {
            return false;
        }
        self.apply_theme(self.settings.theme, w, cx);
        self.next_id = snapshot.panes.keys().next_back().unwrap() + 1;
        for (id, slot) in snapshot.panes {
            let host = slot.host.as_ref().map(Destination::host);
            let intent = slot.intent(&self.store, host.as_ref());
            self.install_pane(id, host, intent, w, cx);
            if slot.host.is_some_and(|d| d.saved) {
                self.panes.get_mut(&id).unwrap().saved_host = true;
            }
        }
        for (index, group) in snapshot.groups.into_iter().enumerate() {
            let mut last_page = None;
            for (n, tab) in group.tabs.into_iter().enumerate() {
                let id = self.id();
                if n == group.selected {
                    last_page = Some(Page::Terminal(id));
                }
                self.tabs.push(Tab {
                    id,
                    group: index,
                    name: tab.name,
                    custom_name: tab.custom_name,
                    saved: tab.saved,
                    last_focused: tab.focus,
                    zoom: tab.zoom,
                    broadcast: BroadcastState::new(tab.layout.panes()),
                    tray: false,
                    tray_motion: None,
                    layout: tab.layout,
                });
            }
            self.tab_groups.push(tabs::TabGroup {
                name: group.name,
                number: group.number,
                saved_id: group.saved_id,
                last_page,
                new_tab_open: false,
            });
        }
        self.active_tab_group = snapshot.active;
        self.activate_tab(self.group_page(snapshot.active), w, cx);
        true
    }
}

#[cfg(test)]
pub(super) mod tests {
    #[cfg(windows)]
    use super::{AppContext, AppView, Ordering, Page, WindowOptions};
    use super::{
        Destination, Group, Host, HostStore, Intent, Layout, Recovery, Slot, Snapshot, SplitAxis,
        VERSION, WindowTab, fs,
    };

    fn fixture() -> Snapshot {
        let mut host = Host::quick_connect("root@fixture.invalid").unwrap();
        host.credential_id = "SECRET_REFERENCE".into();
        host.session_credential = "TEMP_SECRET".into();
        host.identity_file = "PRIVATE_PATH".into();
        let panes = (1..=4u8)
            .map(|index| {
                let ticket = serde_json::from_value(serde_json::json!({
                    "peer": {"hostname":host.address,"port":22,"user":"root","digest":vec![1;32]},
                    "id":vec![index;16]
                }))
                .unwrap();
                (
                    index as usize,
                    Slot {
                        host: Some(Destination::capture(&host, true)),
                        ticket: Some(ticket),
                    },
                )
            })
            .collect();
        let mut layout = Layout::balanced(&[4, 2, 1, 3], SplitAxis::Vertical);
        if let Layout::Split { ratio, .. } = &mut layout {
            *ratio = 0.3725;
        }
        let tab = WindowTab {
            name: "Build".into(),
            custom_name: true,
            saved: None,
            layout,
            focus: Some(2),
            zoom: Some(2),
        };
        Snapshot {
            version: VERSION,
            active: 0,
            groups: vec![Group {
                name: "Lab".into(),
                number: 1,
                saved_id: None,
                selected: 0,
                tabs: vec![tab],
            }],
            panes,
        }
    }

    #[test]
    fn restart_roundtrip_lock_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Recovery::open(dir.path()).unwrap().unwrap();
        assert!(Recovery::open(dir.path()).unwrap().is_none());
        let mut snapshot = fixture();
        store.save(snapshot.clone(), false).unwrap();
        snapshot.groups[0].name = "Final layout".into();
        store.save(snapshot.clone(), true).unwrap();
        let text = fs::read_to_string(&store.path).unwrap();
        for secret in [
            "SECRET_REFERENCE",
            "TEMP_SECRET",
            "PRIVATE_PATH",
            "offset",
            "credential",
        ] {
            assert!(!text.contains(secret));
        }
        drop(store);
        let mut store = Recovery::open(dir.path()).unwrap().unwrap();
        assert_eq!(store.last.as_ref(), Some(&snapshot));
        store.save(snapshot.clone(), false).unwrap();
        assert!(store.pending.is_none());
        snapshot.groups.clear();
        snapshot.panes.clear();
        store.save(snapshot, true).unwrap();
        assert!(!store.path.exists());
    }

    #[test]
    fn malformed_layout_and_duplicate_sessions_are_rejected_before_connecting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session-restore.json");
        fs::write(&path, b"{broken").unwrap();
        assert!(Recovery::open(dir.path()).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{broken");
        let mut snapshot = fixture();
        snapshot.version += 1;
        assert!(snapshot.validate().is_err());
        snapshot.version = VERSION;
        snapshot.panes.insert(2, snapshot.panes[&1].clone());
        assert!(snapshot.validate().is_err());
        let mut snapshot = fixture();
        snapshot.groups[0].tabs[0].layout = Layout::balanced(&[1, 1, 3, 4], SplitAxis::Vertical);
        assert!(snapshot.validate().is_err());
        let mut snapshot = fixture();
        if let Layout::Split { ratio, .. } = &mut snapshot.groups[0].tabs[0].layout {
            *ratio = 1.0;
        }
        assert!(snapshot.validate().is_err());
    }

    #[test]
    fn restore_never_creates_or_takes_over_a_shell() {
        let slot = fixture().panes.remove(&1).unwrap();
        let host = slot.host.as_ref().unwrap().host();
        let mut store = HostStore::default();
        assert!(matches!(
            slot.intent(&store, Some(&host)),
            Intent::Offline(Some(_), _)
        ));
        store.hosts.push(host.clone());
        assert!(matches!(
            slot.intent(&store, Some(&host)),
            Intent::Resume(_, false)
        ));
        let mut changed = host.clone();
        changed.port += 1;
        assert!(!slot.ticket.as_ref().unwrap().matches_host(&changed));
        let plain = Slot {
            host: slot.host,
            ticket: None,
        };
        assert!(matches!(
            plain.intent(&store, Some(&host)),
            Intent::Offline(None, _)
        ));
        let local = Slot {
            host: None,
            ticket: None,
        };
        assert!(matches!(
            local.intent(&store, None),
            Intent::Offline(None, _)
        ));
    }

    #[cfg(windows)]
    pub(in crate::app) fn verify_window(cx: &mut gpui::App) {
        let path = HostStore::path();
        let dir = path.parent().unwrap();
        // The synthetic saved hosts are absent. All slots must stay offline.
        let mut snapshot = fixture();
        let mut second = snapshot.groups[0].clone();
        second.name = "Tools".into();
        second.number = 2;
        second.tabs.clear();
        for id in [5, 6] {
            let mut slot = snapshot.panes[&1].clone();
            let mut t = serde_json::to_value(slot.ticket.unwrap()).unwrap();
            t["id"] = serde_json::json!(vec![id; 16]);
            slot.ticket = Some(serde_json::from_value(t).unwrap());
            snapshot.panes.insert(id, slot);
            second.tabs.push(WindowTab {
                name: format!("tool {id}"),
                custom_name: true,
                saved: None,
                layout: Layout::Pane(id),
                focus: Some(id),
                zoom: None,
            });
        }
        second.selected = 1;
        snapshot.groups.push(second);
        Recovery::open(dir)
            .unwrap()
            .unwrap()
            .save(snapshot.clone(), true)
            .unwrap();
        cx.open_window(
            WindowOptions {
                show: false,
                focus: false,
                ..Default::default()
            },
            |w, cx| {
                let app = cx.new(|cx| AppView::new(w, cx));
                app.update(cx, |s, cx| {
                    assert!(s.restore_at_startup(w, cx));
                    assert_eq!(s.tabs.len(), 3);
                    assert_eq!(s.panes.len(), 6);
                    assert_eq!(s.focused, Some(2));
                    assert_eq!(s.tabs[0].zoom, Some(2));
                    assert_eq!(s.tabs[0].layout.panes(), [4, 2, 1, 3]);
                    assert!(s.group_page(1) == Page::Terminal(s.tabs[2].id));
                    assert!(s.tabs.iter().all(|t| !t.broadcast.enabled()));
                    assert!(s.panes.values().all(|p| !p.session.online()));
                    assert_eq!(Snapshot::capture(s), snapshot);
                    use crate::app::{Confirm,Scope};
                    // Offline restores may be removed locally, never silently
                    // terminated or taken over, even with confirmations off.
                    s.settings.confirm_close_tabs=Some(false);
                    s.request_close(Scope::Pane(2),w,cx);
                    assert!(matches!(&s.confirm,Some(Confirm::Close(p)) if p.has_live() && p.prompt().2.is_empty()));
                    s.confirm=None;
                    assert_eq!(Snapshot::capture(s),snapshot);
                    s.request_close(Scope::Pane(2),w,cx);
                    s.keep_sessions(w,cx);
                    assert!(!s.panes.contains_key(&2));
                    assert!(s.closing.is_empty());
                    s.panes[&4]
                        .session
                        .remote
                        .expired
                        .store(true, Ordering::Release);
                    s.checkpoint(true, cx);
                    let saved = s.recovery.as_ref().unwrap().last.as_ref().unwrap();
                    assert_eq!(saved.groups[0].tabs[0].layout.panes(), [1, 3]);
                    assert_eq!(saved.panes.len(), 4);
                    assert!(saved.panes[&1].ticket == snapshot.panes[&1].ticket);
                    s.settings.confirm_close_tabs=Some(true);
                    let tab=s.tabs[0].id;
                    s.request_close(Scope::Tab(tab),w,cx);
                    assert!(matches!(&s.confirm,Some(Confirm::Close(p)) if p.scope==Scope::Tab(tab)));
                    s.keep_sessions(w,cx);
                    assert_eq!(s.panes.len(),2);
                    // The remaining group has moved from index 1 to index 0.
                    s.request_close(Scope::Group(2),w,cx);
                    let Some(Confirm::Close(plan))=s.confirm.take() else {panic!()};
                    assert!(plan.has_live());
                    for id in [5,6] {
                        let session=&s.panes[&id].session;
                        let start=std::time::Instant::now();
                        while !session.state.lock().unwrap().ended {
                            assert!(start.elapsed().as_secs()<3);
                            std::thread::yield_now();
                        }
                        session.state.lock().unwrap().connected=true;
                    }
                    assert_eq!(plan.prompt().2,"End sessions");
                    // A timeout must preserve the layout. Simulate two staggered
                    // acknowledgements on retry without opening real connections.
                    s.closing.push((plan.clone(), std::time::Instant::now()-std::time::Duration::from_secs(9)));
                    s.poll_closing(w,cx);
                    assert!(s.closing.is_empty() && s.panes.len()==2 && !s.error.is_empty());
                    s.closing.push((plan, std::time::Instant::now()));
                    s.panes[&5].session.remote.expired.store(true,Ordering::Release);
                    s.poll_closing(w,cx);
                    assert_eq!(s.panes.len(),2);
                    s.panes[&6].session.remote.expired.store(true,Ordering::Release);
                    s.poll_closing(w,cx);
                    assert!(s.panes.is_empty() && s.tabs.is_empty() && s.tab_groups.is_empty());
                });
                cx.new(|cx| gpui_component::Root::new(app, w, cx))
            },
        )
        .unwrap();
        cx.quit();
    }
}
