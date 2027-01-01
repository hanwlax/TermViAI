use super::*;
use anyhow::{Context as _, ensure};
impl AppView {
    pub(super) fn open_selected_hosts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.page, Page::Hosts | Page::NewTab)
            || self.drawer.is_some()
            || self.menu.is_some()
            || self.confirm.is_some()
        {
            return;
        }
        let input = if self.page == Page::NewTab {
            &self.new_tab_search
        } else {
            &self.hosts_search
        };
        let query = input.read(cx).value().trim().to_lowercase();
        let visible: Vec<_> = self
            .store
            .hosts
            .iter()
            .filter(|h| {
                self.matches_host(
                    h,
                    &query,
                    if self.page == Page::NewTab {
                        &self.new_tab_group
                    } else {
                        &self.group
                    },
                )
            })
            .cloned()
            .collect();
        let hosts = self.host_selection.take(&visible);
        if hosts.is_empty() {
            return;
        }
        self.connect_panes(hosts.into_iter().map(Some).collect(), window, cx);
        cx.notify();
    }

    pub(super) fn change_store(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut HostStore) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        ensure!(self.load_error.is_empty(), "{}", self.load_error);
        let mut store = HostStore::load()?;
        change(&mut store)?;
        store.save()?;
        self.apply_host_store(store, None, w, cx);
        Ok(())
    }
    pub(super) fn reload_host_store(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let stamp = Self::host_file_stamp();
        if self.host_file_stamp == stamp {
            return;
        }
        match HostStore::load() {
            Ok(store) => {
                self.host_file_stamp = stamp;
                if store != self.store {
                    self.apply_host_store(store, None, w, cx);
                }
            }
            Err(err) => {
                self.fail(err);
                cx.notify();
            }
        }
    }

    pub(super) fn host_file_stamp() -> Option<(std::time::SystemTime, u64)> {
        let file = std::fs::metadata(HostStore::path()).ok()?;
        Some((file.modified().ok()?, file.len()))
    }

    fn apply_host_store(
        &mut self,
        store: HostStore,
        source: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.host_selection.retain(&store.hosts);
        for selected in [&mut self.group, &mut self.new_tab_group] {
            if !selected.is_empty() && store.group(selected).is_none() {
                selected.clear();
            }
        }
        let before = std::mem::replace(&mut self.store, store);
        let mut retry = Vec::new();
        for (&id, pane) in &mut self.panes {
            let Some(host) = &mut pane.host else { continue };
            if Some(id) == source {
                continue;
            }
            if !self.store.connection_changed(&before, host) {
                if !pane.config_changed {
                    if let Some(current) = self.store.current_host(host) {
                        if host.label != current.label {
                            pane.notices
                                .update(cx, |notices, cx| notices.rename(&current.label, cx));
                        }
                        *host = current.clone();
                    }
                }
                continue;
            }
            pane.config_changed = true;
            if pane.session.online() {
                continue;
            }
            if pane.saved_host && self.store.current_host(host).is_none() {
                pane.session.auth.cancel();
            } else if pane.session.auth.phase() != Phase::Connected
                || !pane.session.state.lock().unwrap().error.is_empty()
            {
                retry.push(id);
            }
        }
        for id in retry {
            self.restart_pane(id, w, cx);
        }
        self.monitor.hosts_changed(&before, &self.store);
        forwarding::manager()
            .lock()
            .unwrap()
            .hosts_changed(&before, &self.store);
        self.refresh_tab_names();
        cx.notify();
    }

    pub(super) fn spawn_pane(
        &mut self,
        host: Option<Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        self.reload_host_store(window, cx);
        let id = self.id();
        self.install_pane(id, host, Intent::Auto, window, cx);
        self.panes[&id].view.focus_handle(cx).focus(window);
        self.focused = Some(id);
        id
    }

    pub(super) fn open_remote(
        &mut self,
        source: usize,
        intent: Intent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.panes.get(&source).and_then(|p| p.host.clone()) else {
            return;
        };
        let id = self.id();
        self.install_pane(id, Some(host), intent, w, cx);
        self.open_panes_tab(vec![id], cx);
        self.focused = Some(id);
        self.panes[&id].view.focus_handle(cx).focus(w);
    }
    pub(super) fn install_pane(
        &mut self,
        id: usize,
        host: Option<Host>,
        intent: Intent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved = host
            .as_ref()
            .and_then(|h| self.store.current_host(h))
            .cloned();
        let saved_host = saved.is_some();
        let host = saved.or(host);
        let session = Session::with_intent(
            id,
            host.clone(),
            &self.store,
            self.theme,
            self.settings.keepalive(),
            self.settings.local_shell,
            intent,
            self.panes.get(&id).map(|p| p.session.as_ref()),
        );
        let s = session.clone();
        let view = cx.new(|cx| {
            TerminalView::new(
                s,
                self.settings.font_size(),
                self.theme,
                self.ime_epoch.clone(),
                window,
                cx,
            )
        });
        cx.subscribe(&view, |s, _, e: &TerminalEvent, cx| match e {
            TerminalEvent::Input(id, input) => s.route_input(*id, input.clone(), cx),
            TerminalEvent::Focused(id) => {
                s.focused = Some(*id);
                cx.notify();
            }
        })
        .detach();
        let notices = cx.new(|cx| {
            crate::notice_view::NoticeView::new(
                session.clone(),
                view.downgrade(),
                host.as_ref()
                    .map(|h| h.label.clone())
                    .unwrap_or_else(|| "Local terminal".into()),
                self.theme,
                cx,
            )
        });
        cx.subscribe(
            &notices,
            |s, _, e: &crate::notice_view::RetryCredentialSave, _| {
                if let Some(p) = s.panes.get_mut(&e.0) {
                    for pending in p.pending.values_mut() {
                        pending.attempted = false;
                    }
                }
            },
        )
        .detach();
        self.panes.insert(
            id,
            Pane {
                saved_host,
                config_changed: false,
                host,
                session,
                view,
                notices,
                form: None,
                pending: BTreeMap::new(),
                show_auth_logs: false,
                error: String::new(),
                was_online: false,
                auth_revision: 0,
                auth_scroll: ScrollHandle::new(),
            },
        );
    }
    pub(super) fn connect(
        &mut self,
        host: Option<Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.connect_panes(vec![host], window, cx);
    }
    fn connect_panes(
        &mut self,
        hosts: Vec<Option<Host>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_page_search(window, cx);
        self.ensure_tab_group();
        if self.page == Page::NewTab {
            self.set_new_tab_open(false);
        }
        let panes: Vec<_> = hosts
            .into_iter()
            .map(|host| self.spawn_pane(host, window, cx))
            .collect();
        self.open_panes_tab(panes, cx);
    }
    pub(super) fn open_panes_tab(&mut self, panes: Vec<usize>, cx: &mut Context<Self>) {
        self.ensure_tab_group();
        let layout = Layout::balanced(&panes, SplitAxis::Vertical);
        let name = tab_policy::default_name(
            &layout
                .visual_panes()
                .into_iter()
                .map(|p| self.pane_label(p))
                .collect::<Vec<_>>(),
        );
        let id = self.id();
        self.tabs.push(Tab {
            id,
            group: self.active_tab_group,
            last_focused: self.focused,
            name,
            custom_name: false,
            layout,
            broadcast: BroadcastState::new(panes),
            saved: None,
            tray: false,
            tray_motion: None,
            zoom: None,
        });
        self.page = Page::Terminal(id);
        self.menu = None;
        cx.notify();
    }
    pub(super) fn restore(
        &mut self,
        saved: SavedWorkspace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_page_search(window, cx);
        self.ensure_tab_group();
        if self.page == Page::NewTab {
            self.set_new_tab_open(false);
        }
        let layout = Layout::restore(&saved.layout, &mut |h| {
            self.spawn_pane(Some(h.clone()), window, cx)
        });
        let id = self.id();
        let broadcast = BroadcastState::new(layout.panes());
        self.tabs.push(Tab {
            id,
            group: self.active_tab_group,
            last_focused: self.focused,
            custom_name: saved.name
                != tab_policy::default_name(
                    &layout
                        .visual_panes()
                        .iter()
                        .map(|id| self.pane_label(*id))
                        .collect::<Vec<_>>(),
                ),
            name: saved.name,
            layout,
            broadcast,
            saved: Some(saved.id),
            tray: false,
            tray_motion: None,
            zoom: None,
        });
        self.page = Page::Terminal(id);
        cx.notify();
    }
    pub(super) fn route_input(&mut self, id: usize, input: session::Input, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get(&id) else {
            return;
        };
        let bytes = match pane.session.encode(input) {
            Ok(v) => v,
            Err(e) => {
                self.panes.get_mut(&id).unwrap().error = e.to_string();
                cx.notify();
                return;
            }
        };
        // Legacy key-up encodings are empty. They must not reset scrollback or
        // clear a selection just because a copy shortcut was released.
        if bytes.is_empty() {
            return;
        }
        let Some(tab) = self.tabs.iter().find(|t| t.layout.panes().contains(&id)) else {
            if self.monitor_terminals.contains(&id) {
                let result = pane.session.send(&bytes);
                if let Err(err) = result {
                    self.panes.get_mut(&id).unwrap().error = err.to_string();
                    cx.notify();
                }
            }
            return;
        };
        let report = termviai_broadcast::route_input(
            &tab.broadcast,
            id,
            &bytes,
            |p| self.panes.get(&p).is_some_and(|p| p.session.online()),
            |p, b| self.panes[&p].session.send(b),
        );
        if let Ok(report) = report {
            for p in report.delivered {
                self.panes.get_mut(&p).unwrap().error.clear();
            }
            for p in report.disconnected {
                self.panes.get_mut(&p).unwrap().error =
                    "Broadcast not sent: this terminal is offline".into();
            }
            for (p, e) in report.failures {
                self.panes.get_mut(&p).unwrap().error = e.to_string();
            }
        }
        cx.notify();
    }
    pub(super) fn tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.poll_closing(w, cx);
        let mut record = vec![];
        let mut saves = vec![];
        let mut changed = false;
        let mut ring = false;
        if let Some(f) = &mut self.drawer
            && let Some((preview, since)) = &f.password_preview
            && (!w.is_window_active()
                || !preview.focus_handle(cx).is_focused(w)
                || since.elapsed() >= Duration::from_secs(15))
        {
            f.hide_password_preview(w, cx);
            changed = true;
        }
        for (&id, pane) in &mut self.panes {
            changed |= pane
                .session
                .remote
                .changed
                .swap(false, std::sync::atomic::Ordering::AcqRel);
            ring |= pane
                .session
                .bells
                .swap(0, std::sync::atomic::Ordering::AcqRel)
                > 0;
            let view = pane.session.auth.view();
            if view.revision != pane.auth_revision {
                pane.auth_revision = view.revision;
                changed = true;
            }
            for (&hop, pending) in &pane.pending {
                if !pending.attempted && view.accepted_retries.contains(&hop) {
                    saves.push((id, hop));
                }
            }
            // PTY EOF can arrive without an authentication revision change.
            let online = pane.session.online();
            if online != pane.was_online {
                pane.was_online = online;
                if online && pane.host.is_some() {
                    record.push(id);
                }
                changed = true;
            }
        }
        if ring && self.settings.bell() {
            session::ring_bell();
        }
        for (id, hop) in saves {
            if let Err(e) = self.save_auth(id, hop, w, cx) {
                if let Some(p) = self.panes.get_mut(&id) {
                    p.error = format!("Connected; authentication not saved: {e:#}");
                }
            }
            changed = true;
        }
        for id in record {
            let Some(h) = self.panes[&id].host.as_ref() else {
                continue;
            };
            if let Err(e) = self.workspaces.record_recent(h) {
                self.fail(e);
            }
        }
        if self.last_tick.elapsed() >= Duration::from_millis(500) {
            self.last_tick = Instant::now();
            self.checkpoint(false, cx);
            self.reload_host_store(w, cx);
            if self.settings.npu_monitor_enabled {
                let keepalive = self.settings.keepalive();
                self.monitor.tick(&self.store, |h| {
                    self.store
                        .background_config(h, |node| session::connection_config(node, keepalive))
                });
            }
            let mut manager = forwarding::manager().lock().unwrap();
            self.forwarding = manager.views();
            self.forwarding_error = manager.load_error.clone();
            // Keep polling in the background. Only the live tool pages display
            // sampled data and countdowns. Terminals track their own output.
            changed |= matches!(self.page, Page::Monitor | Page::Forwarding);
        }
        if changed {
            cx.notify();
        }
    }
    fn save_auth(
        &mut self,
        id: usize,
        hop: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let Some(pane) = self.panes.get_mut(&id) else {
            return Ok(());
        };
        let Some(pending) = pane.pending.get_mut(&hop) else {
            return Ok(());
        };
        pending.attempted = true;
        let mut store = HostStore::load()?;
        let index = if pending.saved {
            Some(
                store
                    .hosts
                    .iter()
                    .position(|h| h == &pending.original)
                    .context("Host was changed or deleted; it was not overwritten")?,
            )
        } else {
            None
        };
        let mut selected = pending.selected.clone();
        let mut created = None;
        if !pending.secret.is_empty() {
            let password = wezterm_ssh::credentials::load(&pending.secret)?
                .context("Temporary password expired")?;
            let reference = new_credential_id();
            wezterm_ssh::credentials::save(&reference, &password, true)?;
            selected.credential_id = reference.clone();
            selected.session_credential.clear();
            created = Some(reference);
        }
        let mut host = pending.original.clone();
        if pending.saved {
            host.chain_id = host.chain_key();
        }
        host.apply_authentication(&selected, pending.mode);
        if let Some(i) = index {
            store.hosts[i] = host.clone();
            if let Err(e) = store.save() {
                if let Some(id) = created {
                    let _ = wezterm_ssh::credentials::delete(&id);
                }
                return Err(e);
            }
        }
        pane.pending.remove(&hop);
        if hop + 1 == pane.session.route.len() {
            pane.host = Some(host);
        }
        if pane.form.as_ref().is_some_and(|f| f.auth_hop == hop) {
            pane.form = None;
        }
        if pane.pending.is_empty() {
            pane.error.clear();
        }

        self.apply_host_store(store, Some(id), w, cx);
        Ok(())
    }
    pub(super) fn reconnect(&mut self, tab_id: usize, w: &mut Window, cx: &mut Context<Self>) {
        let ids = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .map(|t| t.layout.panes())
            .unwrap_or_default();
        for id in ids {
            self.reconnect_pane(id, w, cx);
        }
        self.menu = None;
        if let Some(id) = self.focused {
            if let Some(p) = self.panes.get(&id) {
                p.view.focus_handle(cx).focus(w);
            }
        }
        cx.notify();
    }
    pub(super) fn reconnect_pane(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.reload_host_store(w, cx);
        let session = &self.panes[&id].session;
        if session.status() != PaneStatus::Offline {
            return;
        }
        if !session.state.lock().unwrap().ended {
            let view = session.auth.view();
            if view.phase == Phase::Failed && view.retry_hop {
                let result = session
                    .auth
                    .respond(view.revision, authentication::Command::RetryHop);
                self.notify_error(result, cx);
            }
            return;
        }
        self.restart_pane(id, w, cx);
    }

    fn restart_pane(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.restart_with_control(id, false, w, cx);
    }
    pub(super) fn restart_with_control(
        &mut self,
        id: usize,
        takeover: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = &self.panes[&id];
        if pane.saved_host
            && pane
                .host
                .as_ref()
                .and_then(|h| self.store.current_host(h))
                .is_none()
        {
            self.fail(anyhow::anyhow!(
                "This saved host was removed. Choose a host from Hosts."
            ));
            cx.notify();
            return;
        }
        let focused = pane.view.focus_handle(cx).is_focused(w);
        let host = pane.host.clone();
        pane.session.auth.cancel();
        let intent = pane
            .session
            .remote
            .ticket()
            .map(|ticket| Intent::Resume(ticket, takeover))
            .unwrap_or(Intent::Auto);
        self.install_pane(id, host, intent, w, cx);
        if focused {
            self.panes[&id].view.focus_handle(cx).focus(w);
        }
        cx.notify();
    }
    pub(super) fn close_tab(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.tabs.iter().position(|t| t.id == id) {
            let tab = self.tabs.remove(index);
            for p in tab.layout.panes() {
                self.panes.remove(&p);
            }
            let was_active = self.page == Page::Terminal(id);
            if was_active {
                let next = self.tabs[index..]
                    .iter()
                    .chain(self.tabs[..index].iter().rev())
                    .find(|t| t.group == tab.group)
                    .map(|t| Page::Terminal(t.id))
                    .unwrap_or_else(|| self.group_page(tab.group));
                self.page = next;
            }
            self.remove_empty_tab_group(tab.group);
            if was_active {
                self.focus_active_tab(w, cx);
            }
        }
        self.menu = None;
        cx.notify();
    }
    pub(super) fn close_pane(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        if self.monitor_terminals.contains(&id) {
            self.remove_monitor_terminal(id, w, cx);
            return;
        }
        if let Some(index) = self
            .tabs
            .iter()
            .position(|t| t.layout.panes().contains(&id))
        {
            let tab = &mut self.tabs[index];
            if let Some(layout) = tab.layout.clone().remove(id) {
                tab.layout = layout;
                tab.broadcast.sync_panes(tab.layout.panes());
                tab.zoom = None;
                self.panes.remove(&id);
            } else {
                let id = tab.id;
                self.close_tab(id, w, cx);
            }
        }
        self.refresh_tab_names();
        cx.notify();
    }
    pub(super) fn save_workspace(&mut self, id: usize) -> anyhow::Result<()> {
        let tab = self
            .tabs
            .iter_mut()
            .find(|t| t.id == id)
            .context("Tab closed")?;
        let layout = tab
            .layout
            .save(&|p| self.panes.get(&p).and_then(|p| p.host.clone()))
            .context("Save a group of SSH terminals")?;
        tab.saved = Some(
            self.workspaces
                .save_group(tab.saved.as_deref(), &tab.name, layout)?,
        );
        Ok(())
    }
    pub(super) fn broadcast_all(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == id) {
            termviai_gpui::broadcast::toggle_all(&mut t.broadcast);
        }
        cx.notify();
    }
    pub(super) fn member(&mut self, tab: usize, pane: usize, cx: &mut Context<Self>) {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
            termviai_gpui::broadcast::toggle_member(&mut t.broadcast, pane);
        }
        cx.notify();
    }
    pub(super) fn pane_label(&self, id: usize) -> String {
        self.panes
            .get(&id)
            .and_then(|p| p.host.as_ref())
            .map(|h| h.label.clone())
            .unwrap_or_else(|| "Local terminal".into())
    }
    pub(super) fn refresh_tab_names(&mut self) {
        let names = self
            .tabs
            .iter()
            .map(|t| {
                tab_policy::default_name(
                    &t.layout
                        .visual_panes()
                        .iter()
                        .map(|id| self.pane_label(*id))
                        .collect::<Vec<_>>(),
                )
            })
            .collect::<Vec<_>>();
        for (tab, name) in self.tabs.iter_mut().zip(names) {
            if !tab.custom_name {
                tab.name = name;
            }
        }
    }
    pub(super) fn dock_source(&self, drag: &Drag) -> Option<usize> {
        let tab = self.tabs.iter().find(|t| t.id == drag.tab)?;
        tab_policy::dock_source(&tab.layout, drag.pane).filter(|id| self.panes.contains_key(id))
    }
    pub(super) fn clear_drag(&mut self) {
        self.drag_source = None;
        self.drop_target = None;
        self.tab_join_target = None;
        self.tab_drop_target = None;
        self.tab_rail.edge = 0;
        self.tab_rail.motion = None;
    }
    // The same destination rule drives the preview and the committed move.
    pub(super) fn tab_drop_gap(&self, drag: &Drag, target: usize, after: bool) -> Option<usize> {
        let from = self.tabs.iter().position(|t| t.id == drag.tab)?;
        let visible = self.group_tabs().map(|t| t.id).collect::<Vec<_>>();
        let source = visible.iter().position(|id| *id == drag.tab)?;
        let visible_gap = if target == usize::MAX {
            visible.len()
        } else {
            visible.iter().position(|id| *id == target)? + usize::from(after)
        };
        let gap = if target == usize::MAX {
            self.tabs.len()
        } else {
            self.tabs.iter().position(|t| t.id == target)? + usize::from(after)
        };
        if drag.pane.is_some() {
            (self.tabs[from].layout.panes().len() > 1 && self.dock_source(drag).is_some())
                .then_some(gap)
        } else {
            tab_policy::reorder_destination(visible.len(), source, visible_gap).map(|_| gap)
        }
    }
    pub(super) fn drop_on_tab(&mut self, drag: &Drag, target: usize, cx: &mut Context<Self>) {
        if let Some((id, after)) = self.tab_drop_target.filter(|(id, _)| *id == target) {
            if let Some(gap) = self.tab_drop_gap(drag, id, after) {
                if drag.pane.is_some() {
                    self.detach_pane_at(drag, gap, cx);
                } else if let Some(from) = self.tabs.iter().position(|t| t.id == drag.tab) {
                    if let Some(to) = tab_policy::reorder_destination(self.tabs.len(), from, gap) {
                        let tab = self.tabs.remove(from);
                        self.tabs.insert(to, tab);
                    }
                }
            }
        }
        self.clear_drag();
        cx.notify();
    }
    pub(super) fn detach_pane(&mut self, drag: &Drag, cx: &mut Context<Self>) {
        self.detach_pane_at(drag, self.tabs.len(), cx);
        self.clear_drag();
        cx.notify();
    }
    fn detach_pane_at(&mut self, drag: &Drag, gap: usize, cx: &mut Context<Self>) {
        let Some(pane) = drag.pane else { return };
        let Some(i) = self.tabs.iter().position(|t| t.id == drag.tab) else {
            return;
        };
        if self.tabs[i].layout.panes().len() < 2 || self.dock_source(drag) != Some(pane) {
            return;
        }
        let Some(layout) = self.tabs[i].layout.clone().remove(pane) else {
            return;
        };
        self.tabs[i].layout = layout;
        let ids = self.tabs[i].layout.panes();
        self.tabs[i].broadcast.sync_panes(ids);
        self.tabs[i].zoom = None;
        let id = self.id();
        let name = self.panes[&pane]
            .host
            .as_ref()
            .map(|h| h.label.clone())
            .unwrap_or("Local terminal".into());
        self.tabs.insert(
            gap.min(self.tabs.len()),
            Tab {
                id,
                group: self.active_tab_group,
                last_focused: Some(pane),
                name,
                custom_name: false,
                layout: Layout::Pane(pane),
                broadcast: BroadcastState::new([pane]),
                saved: None,
                tray: false,
                tray_motion: None,
                zoom: None,
            },
        );
        self.page = Page::Terminal(id);
        self.focused = Some(pane);
        self.refresh_tab_names();
        self.clear_drag();
        cx.notify();
    }
    pub(super) fn dock(
        &mut self,
        drag: &Drag,
        target_tab: usize,
        target: usize,
        side: Side,
        cx: &mut Context<Self>,
    ) {
        let source = self.dock_source(drag);
        let Some(source) = source else { return };
        if source == target {
            return;
        }
        let Some(target_index) = self.tabs.iter().position(|t| t.id == target_tab) else {
            return;
        };
        if self.tabs[target_index].layout.dock(source, target, side) {
            self.active_tab_group = self.tabs[target_index].group;
            let mut emptied_group = None;
            if drag.tab != target_tab {
                if let Some(i) = self.tabs.iter().position(|t| t.id == drag.tab) {
                    if let Some(l) = self.tabs[i].layout.clone().remove(source) {
                        self.tabs[i].layout = l;
                        let ids = self.tabs[i].layout.panes();
                        self.tabs[i].broadcast.sync_panes(ids);
                    } else {
                        emptied_group = Some(self.tabs.remove(i).group);
                    }
                }
            }
            for t in &mut self.tabs {
                if t.id == target_tab || t.id == drag.tab {
                    t.broadcast.sync_panes(t.layout.panes());
                    t.zoom = None;
                }
            }
            self.page = Page::Terminal(target_tab);
            self.focused = Some(source);
            if let Some(t) = self.tabs.iter_mut().find(|t| t.id == target_tab) {
                t.last_focused = Some(source);
            }
            if let Some(group) = emptied_group {
                self.remove_empty_tab_group(group);
            }
        }
        self.refresh_tab_names();
        self.clear_drag();
        cx.notify();
    }
    pub(super) fn confirm_action(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.confirm.take() else {
            return;
        };
        let result = (|| -> anyhow::Result<()> {
            match action {
                Confirm::Host(h) => self.change_store(w, cx, |s| s.remove_host(&h))?,
                Confirm::Group(g) => self.change_store(w, cx, |s| s.remove_group(&g))?,
                Confirm::Key(k) => {
                    self.change_store(w, cx, |s| s.remove_key(&k))?;
                    self.drawer = None;
                }
                Confirm::Identity(i) => {
                    self.change_store(w, cx, |s| {
                        let n = s
                            .identities
                            .iter()
                            .position(|x| x == &i)
                            .context("Identity changed")?;
                        s.identities.remove(n);
                        Ok(())
                    })?;
                    self.drawer = None;
                }
                Confirm::Close(plan) => self.apply_close(plan, false, w, cx)?,
                Confirm::EndRemote(id, session) => {
                    ensure!(
                        self.panes
                            .get(&id)
                            .is_some_and(|p| Arc::ptr_eq(&p.session, &session)),
                        "Terminal changed"
                    );
                    session.terminate_remote()?;
                }
                Confirm::Quit => {
                    self.checkpoint(true, cx);
                    self.quit_allowed = true;
                    w.remove_window();
                }
                Confirm::Stop(id, processes) => {
                    self.monitor.stop(
                        id,
                        processes
                            .iter()
                            .map(|p| monitor::Target {
                                pid: p.pid,
                                token: p.token.clone(),
                            })
                            .collect(),
                    )?;
                }
                Confirm::RemoveMonitor(id) => {
                    anyhow::ensure!(
                        id < self.monitor.entries.len(),
                        "Monitor host no longer exists"
                    );
                    self.monitor.entries.remove(id);
                    self.monitor_detail = self.monitor_detail.and_then(|(i, n, d)| {
                        if i == id {
                            None
                        } else {
                            Some((if i > id { i - 1 } else { i }, n, d))
                        }
                    });
                    self.monitor_reason = None;
                    self.monitor.save()?;
                }
                Confirm::Forward(id) => {
                    forwarding::manager().lock().unwrap().delete(&id)?;
                    self.drawer = None;
                }
            }
            Ok(())
        })();
        self.notify_error(result, cx);
    }
}
