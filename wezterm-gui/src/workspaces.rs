//! Local SSH workspace shortcuts. These contain connection metadata, never credentials.
use crate::hosts::{Authentication, Host, HostStore};
use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const SCHEMA_VERSION: u32 = 1;
const MAX_RECENT: usize = 30;
const MAX_SAVED: usize = 100;
const MAX_PANES: usize = 64;
const MAX_DEPTH: usize = 16;
// A process can have several windows, each with its own cached library.
static STORE_WRITE: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    /// First is left, second is right.
    Horizontal,
    /// First is above, second is below.
    Vertical,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedLayout<T = Host> {
    Pane {
        host: T,
    },
    Split {
        axis: SplitAxis,
        first_percent: u8,
        first: Box<SavedLayout<T>>,
        second: Box<SavedLayout<T>>,
    },
}

impl<T> SavedLayout<T> {
    pub fn pane_count(&self) -> usize {
        match self {
            Self::Pane { .. } => 1,
            Self::Split { first, second, .. } => first.pane_count() + second.pane_count(),
        }
    }

    pub fn hosts(&self) -> Vec<&T> {
        let mut hosts = Vec::new();
        self.collect_hosts(&mut hosts);
        hosts
    }

    fn collect_hosts<'a>(&'a self, hosts: &mut Vec<&'a T>) {
        match self {
            Self::Pane { host } => hosts.push(host),
            Self::Split { first, second, .. } => {
                first.collect_hosts(hosts);
                second.collect_hosts(hosts);
            }
        }
    }

    fn validate_with(
        &self,
        depth: usize,
        panes: &mut usize,
        check: &impl Fn(&T) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        if depth > MAX_DEPTH {
            bail!("The workspace layout has too many nested splits.");
        }
        match self {
            Self::Pane { host } => {
                *panes += 1;
                if *panes > MAX_PANES {
                    bail!(
                        "A saved workspace can contain at most {} terminals.",
                        MAX_PANES
                    );
                }
                check(host)
            }
            Self::Split {
                first_percent,
                first,
                second,
                ..
            } => {
                if !(1..=99).contains(first_percent) {
                    bail!("A workspace split must leave space for both terminals.");
                }
                first.validate_with(depth + 1, panes, check)?;
                second.validate_with(depth + 1, panes, check)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecentConnection {
    pub host: Host,
    pub last_connected_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedWorkspace {
    pub id: String,
    pub name: String,
    pub layout: SavedLayout,
    pub updated_at_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedGroupPane {
    pub host: Option<Host>,
    pub broadcast_member: bool,
    pub focused: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedGroupTab {
    pub name: String,
    pub custom_name: bool,
    pub layout: SavedLayout<SavedGroupPane>,
    pub workspace_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedTabGroup {
    pub id: String,
    pub name: String,
    pub tabs: Vec<SavedGroupTab>,
    pub new_tab_open: bool,
    pub active_tab: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceStore {
    pub recent: Vec<RecentConnection>,
    pub saved: Vec<SavedWorkspace>,
    pub tab_groups: Vec<SavedTabGroup>,
    version: u32,
    // Retain unrelated metadata written by a compatible newer application.
    #[serde(flatten)]
    extra: BTreeMap<String, serde_json::Value>,
    #[serde(skip)]
    source: Option<PathBuf>,
    #[serde(skip)]
    loaded_recent: Vec<RecentConnection>,
    #[serde(skip)]
    loaded_saved: Vec<String>,
}

impl Default for WorkspaceStore {
    fn default() -> Self {
        Self {
            recent: Vec::new(),
            saved: Vec::new(),
            tab_groups: Vec::new(),
            version: SCHEMA_VERSION,
            extra: BTreeMap::new(),
            source: None,
            loaded_recent: Vec::new(),
            loaded_saved: Vec::new(),
        }
    }
}

impl WorkspaceStore {
    pub fn path() -> PathBuf {
        std::env::var_os("TERMVIAI_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| config::DATA_DIR.join("termviai"))
            .join("workspaces.json")
    }

    pub fn load() -> anyhow::Result<Self> {
        Self::load_from(&Self::path())
    }

    fn load_from(path: &Path) -> anyhow::Result<Self> {
        let mut store: Self = match std::fs::File::open(path) {
            Ok(file) => serde_json::from_reader(file).context(
                "Could not read saved workspaces. The existing file has been preserved.",
            )?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error).context("Could not open saved workspaces."),
        };
        store.source = Some(path.to_owned());
        // Automatic group history was retired. Ignore legacy entries on load
        // and omit them on the next normal write; keep saved groups intact.
        store.extra.remove("history");
        store.validate()?;
        store.sort_and_trim();
        store.loaded_recent = store.recent.clone();
        store.loaded_saved = store.saved.iter().map(|entry| entry.id.clone()).collect();
        Ok(store)
    }

    /// Record a successful SSH connection. Address/user/port/key identify an entry;
    /// changing its label updates that entry instead of creating a duplicate.
    pub fn record_recent(&mut self, host: &Host) -> anyhow::Result<()> {
        validate_host(host)?;
        self.mutate(|latest| {
            let stamp = latest.next_stamp();
            let library = latest.host_library();
            let key = recent_key(host, &library);
            latest
                .recent
                .retain(|entry| recent_key(&entry.host, &library) != key);
            latest.recent.push(RecentConnection {
                host: host.clone(),
                last_connected_ms: stamp,
            });
            Ok(())
        })
    }

    /// Remove only the selected history entry, preserving a newer reconnect.
    pub fn remove_recent(&mut self, entry: &RecentConnection) -> anyhow::Result<()> {
        self.mutate(|latest| {
            latest.recent.retain(|current| current != entry);
            Ok(())
        })
    }

    /// Delete this exact saved template; never overwrite a concurrent edit.
    pub fn remove_saved(&mut self, entry: &SavedWorkspace) -> anyhow::Result<()> {
        self.mutate(|latest| {
            if let Some(current) = latest.saved.iter().find(|current| current.id == entry.id) {
                anyhow::ensure!(
                    current == entry,
                    "This workspace changed. Reopen New Tab before removing it."
                );
            }
            latest.saved.retain(|current| current.id != entry.id);
            Ok(())
        })
    }

    /// Save a group, or update its stable ID after another Ctrl+S.
    /// Returns the ID to associate with the live tab.
    pub fn save_group(
        &mut self,
        id: Option<&str>,
        name: &str,
        layout: SavedLayout,
    ) -> anyhow::Result<String> {
        layout.validate_with(0, &mut 0, &validate_host)?;
        if layout.pane_count() < 2 {
            bail!("Save a workspace after adding at least two SSH terminals.");
        }
        let name = workspace_name(name)?;
        if id.is_some_and(|id| id.is_empty() || id.chars().any(char::is_control)) {
            bail!("The saved workspace ID is invalid.");
        }
        self.mutate(|latest| {
            let id = id.map(str::to_owned).unwrap_or_else(new_id);
            if latest.saved.len() >= MAX_SAVED && !latest.saved.iter().any(|entry| entry.id == id) {
                bail!(
                    "The saved workspace library is full ({} groups).",
                    MAX_SAVED
                );
            }
            let stamp = latest.next_stamp();
            latest.saved.retain(|entry| entry.id != id);
            latest.saved.push(SavedWorkspace {
                id: id.clone(),
                name,
                layout,
                updated_at_ms: stamp,
            });
            Ok(id)
        })
    }

    /// Store a group independently of individual workspace shortcuts.
    pub fn save_tab_group(
        &mut self,
        id: Option<&str>,
        name: &str,
        tabs: Vec<SavedGroupTab>,
        new_tab_open: bool,
        active_tab: Option<usize>,
    ) -> anyhow::Result<String> {
        anyhow::ensure!(
            !tabs.is_empty(),
            "Open a terminal before saving this tab group."
        );
        let id = id.map(str::to_owned).unwrap_or_else(new_id);
        let name = workspace_name(name)?;
        self.mutate(|latest| {
            latest.tab_groups.retain(|group| group.id != id);
            latest.tab_groups.insert(
                0,
                SavedTabGroup {
                    id: id.clone(),
                    name,
                    tabs,
                    new_tab_open,
                    active_tab,
                },
            );
            Ok(id)
        })
    }

    pub fn remove_tab_group(&mut self, group: &SavedTabGroup) -> anyhow::Result<()> {
        self.mutate(|latest| {
            if let Some(current) = latest.tab_groups.iter().find(|g| g.id == group.id) {
                anyhow::ensure!(
                    current == group,
                    "This saved group has changed. Reopen it before removing it."
                );
            }
            latest.tab_groups.retain(|g| g.id != group.id);
            Ok(())
        })
    }

    pub fn rename_tab_group(&mut self, id: &str, name: &str) -> anyhow::Result<()> {
        let name = workspace_name(name)?;
        self.mutate(|latest| {
            let group = latest
                .tab_groups
                .iter_mut()
                .find(|g| g.id == id)
                .context("The saved tab group no longer exists.")?;
            group.name = name;
            Ok(())
        })
    }

    pub fn rename_saved(&mut self, id: &str, name: &str) -> anyhow::Result<()> {
        let name = workspace_name(name)?;
        self.mutate(|latest| {
            let stamp = latest.next_stamp();
            let entry = latest
                .saved
                .iter_mut()
                .find(|entry| entry.id == id)
                .context("The saved workspace no longer exists.")?;
            entry.name.clone_from(&name);
            entry.updated_at_ms = stamp;
            for group in &mut latest.tab_groups {
                for tab in &mut group.tabs {
                    if tab.workspace_id.as_deref() == Some(id) {
                        tab.name.clone_from(&name);
                        tab.custom_name = true;
                    }
                }
            }
            Ok(())
        })
    }

    /// Merge this cache with the current disk state. Prefer the operation methods
    /// above; they automatically persist and refresh the local cache.
    pub fn save(&mut self) -> anyhow::Result<()> {
        self.validate()?;
        let cache = self.clone();
        self.mutate(|latest| {
            let library = latest.host_library();
            for incoming in cache.recent {
                let existing = latest.recent.iter_mut().find(|entry| {
                    recent_key(&entry.host, &library) == recent_key(&incoming.host, &library)
                });
                match existing {
                    Some(existing) if incoming.last_connected_ms > existing.last_connected_ms => {
                        *existing = incoming;
                    }
                    None if !cache.loaded_recent.iter().any(|entry| {
                        recent_key(&entry.host, &library) == recent_key(&incoming.host, &library)
                    }) =>
                    {
                        latest.recent.push(incoming);
                    }
                    _ => {}
                }
            }
            merge_groups(&mut latest.saved, cache.saved, &cache.loaded_saved);
            for (key, value) in cache.extra {
                latest.extra.entry(key).or_insert(value);
            }
            Ok(())
        })
    }

    fn mutate<T>(
        &mut self,
        operation: impl FnOnce(&mut Self) -> anyhow::Result<T>,
    ) -> anyhow::Result<T> {
        let _guard = STORE_WRITE
            .lock()
            .map_err(|_| anyhow::anyhow!("The workspace library lock is unavailable."))?;
        let path = self.source.clone().unwrap_or_else(Self::path);
        // Never overwrite a corrupt or unsupported file, including when the UI
        // recovered from a failed initial load using an empty in-memory library.
        let mut latest = Self::load_from(&path)?;
        let result = operation(&mut latest)?;
        latest.sort_and_trim();
        latest.validate()?;
        latest.write_to(&path)?;
        latest.loaded_recent = latest.recent.clone();
        latest.loaded_saved = latest.saved.iter().map(|entry| entry.id.clone()).collect();
        *self = latest;
        Ok(result)
    }

    fn write_to(&self, path: &Path) -> anyhow::Result<()> {
        let directory = path
            .parent()
            .context("Missing workspace library directory.")?;
        std::fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(path)
            .map_err(|error| error.error)
            .context("Could not save the workspace library.")?;
        Ok(())
    }

    fn validate(&self) -> anyhow::Result<()> {
        if self.version != SCHEMA_VERSION {
            bail!("Unsupported workspace library version. The existing file has been preserved.");
        }
        if self.saved.len() > MAX_SAVED {
            bail!("The workspace library has too many saved groups. The file has been preserved.");
        }
        for entry in &self.recent {
            validate_host(&entry.host)?;
        }
        for group in &self.tab_groups {
            workspace_name(&group.name)?;
            anyhow::ensure!(
                !group.id.is_empty() && group.active_tab.map_or(true, |i| i < group.tabs.len()),
                "Invalid saved tab group."
            );
            for tab in &group.tabs {
                tab.layout
                    .validate_with(0, &mut 0, &|pane| match &pane.host {
                        Some(host) => validate_host(host),
                        None => Ok(()),
                    })?;
            }
        }
        for entry in &self.saved {
            if entry.id.is_empty() || entry.id.chars().any(char::is_control) {
                bail!("The workspace library contains an invalid ID.");
            }
            workspace_name(&entry.name)?;
            entry.layout.validate_with(0, &mut 0, &validate_host)?;
        }
        Ok(())
    }

    fn host_library(&self) -> HostStore {
        let path = self
            .source
            .clone()
            .unwrap_or_else(Self::path)
            .with_file_name("hosts.json");
        // History remains usable when the host library is temporarily unavailable.
        // Unresolved references stay distinct; never guess their usernames/keys.
        HostStore::load_from(&path).unwrap_or_else(|error| {
            log::warn!("Could not resolve recent connection metadata: {error:#}");
            HostStore::default()
        })
    }

    fn sort_and_trim(&mut self) {
        self.recent
            .sort_by_key(|entry| std::cmp::Reverse(entry.last_connected_ms));
        let library = self.host_library();
        let mut seen = HashSet::new();
        self.recent
            .retain(|entry| seen.insert(recent_key(&entry.host, &library)));
        self.recent.truncate(MAX_RECENT);
        self.saved
            .sort_by_key(|entry| std::cmp::Reverse(entry.updated_at_ms));
    }

    fn next_stamp(&self) -> u64 {
        let previous = self
            .recent
            .iter()
            .map(|entry| entry.last_connected_ms)
            .chain(self.saved.iter().map(|entry| entry.updated_at_ms))
            .max()
            .unwrap_or(0);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
            .min(u64::MAX as u128) as u64;
        now.max(previous.saturating_add(1))
    }
}

fn merge_groups(
    current: &mut Vec<SavedWorkspace>,
    incoming: Vec<SavedWorkspace>,
    loaded_ids: &[String],
) {
    for entry in incoming {
        let existing = current.iter_mut().find(|existing| existing.id == entry.id);
        match existing {
            Some(existing) if entry.updated_at_ms > existing.updated_at_ms => *existing = entry,
            None if !loaded_ids.contains(&entry.id) => current.push(entry),
            _ => {}
        }
    }
}

fn new_id() -> String {
    format!(
        "workspace-{:016x}{:016x}",
        fastrand::u64(..),
        fastrand::u64(..)
    )
}

fn workspace_name(name: &str) -> anyhow::Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
        bail!("Give the workspace a name of 1–120 characters, without control characters.");
    }
    Ok(name.to_owned())
}

fn validate_host(host: &Host) -> anyhow::Result<()> {
    let mut host = host.clone();
    // An unavailable removable key drive must not invalidate an entire library.
    // Actual connections revalidate the chosen key using the normal SSH flow.
    if host.identity_file.chars().any(char::is_control) {
        bail!("The SSH key path contains control characters.");
    }
    host.identity_file.clear();
    host.validate()
}

fn normalized_address(host: &Host) -> String {
    let address = host
        .address
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    match address.parse::<std::net::IpAddr>() {
        Ok(address) => address.to_string(),
        Err(_) => address.to_ascii_lowercase(),
    }
}

// Match connection destinations, not display labels or unresolved form fields.
// Keep the original Host in the history so Keychain references remain editable.
#[derive(Debug, PartialEq, Eq, Hash)]
enum RecentReference {
    Value(String),
    Unresolved(String),
}

fn recent_key(
    host: &Host,
    library: &HostStore,
) -> (
    String,
    u16,
    RecentReference,
    RecentReference,
    Vec<String>,
    String,
) {
    let host = library.workspace_host(host);
    let uses_identity = !host.identity_id.is_empty()
        && !matches!(
            host.authentication,
            Some(Authentication::Password | Authentication::Key)
        );
    let username = if uses_identity {
        library
            .identities
            .iter()
            .find(|identity| identity.id == host.identity_id)
            .map(|identity| RecentReference::Value(identity.username.trim().into()))
            .unwrap_or_else(|| RecentReference::Unresolved(host.identity_id.clone()))
    } else {
        RecentReference::Value(host.username.trim().into())
    };
    let key = if matches!(
        host.authentication,
        Some(Authentication::Password | Authentication::Identity)
    ) {
        RecentReference::Value(String::new())
    } else if !host.key_label.is_empty() {
        library
            .keys
            .iter()
            .find(|key| key.matches_label(&host.key_label))
            .map(|key| RecentReference::Value(key.path.trim().into()))
            .unwrap_or_else(|| RecentReference::Unresolved(host.key_label.clone()))
    } else {
        RecentReference::Value(host.identity_file.trim().into())
    };
    (
        normalized_address(host),
        host.port,
        username,
        key,
        host.chain.clone(),
        host.jump_host.clone(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(address: &str) -> Host {
        Host::quick_connect(address).unwrap()
    }

    fn group() -> SavedLayout {
        SavedLayout::Split {
            axis: SplitAxis::Horizontal,
            first_percent: 40,
            first: Box::new(SavedLayout::Pane { host: host("one") }),
            second: Box::new(SavedLayout::Split {
                axis: SplitAxis::Vertical,
                first_percent: 65,
                first: Box::new(SavedLayout::Pane {
                    host: host("alice@two:2222"),
                }),
                second: Box::new(SavedLayout::Pane {
                    host: host("[2001:db8::1]"),
                }),
            }),
        }
    }

    #[test]
    fn workspace_round_trip_preserves_nested_layout_and_stable_id() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("workspaces.json");
        let mut store = WorkspaceStore::load_from(&path).unwrap();
        let id = store.save_group(None, "开发环境", group()).unwrap();
        let updated = store.save_group(Some(&id), "生产环境", group()).unwrap();
        assert_eq!(id, updated);
        let loaded = WorkspaceStore::load_from(&path).unwrap();
        assert_eq!(loaded.saved.len(), 1);
        assert_eq!(loaded.saved[0].name, "生产环境");
        assert_eq!(loaded.saved[0].layout, group());
        assert_eq!(loaded.saved[0].layout.pane_count(), 3);
        assert_eq!(loaded.saved[0].layout.hosts()[1].username, "alice");
    }

    #[test]
    fn identity_recents_merge_with_explicit_user_on_load_connect_and_stale_save() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspaces.json");
        let library = HostStore {
            identities: vec![crate::hosts::Identity {
                id: "identity-root".into(),
                label: "Root".into(),
                username: "root".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        library.save_to(&path.with_file_name("hosts.json")).unwrap();
        let explicit = host("root@192.168.25.209");
        let identity = Host {
            authentication: Some(Authentication::Identity),
            identity_id: "identity-root".into(),
            username: String::new(),
            ..explicit.clone()
        };
        let mut legacy = WorkspaceStore::default();
        legacy.recent = vec![
            RecentConnection {
                host: explicit.clone(),
                last_connected_ms: 10,
            },
            RecentConnection {
                host: host("alice@other"),
                last_connected_ms: 20,
            },
            RecentConnection {
                host: identity.clone(),
                last_connected_ms: 30,
            },
        ];
        legacy.write_to(&path).unwrap();
        let mut current = WorkspaceStore::load_from(&path).unwrap();
        assert_eq!(current.recent.len(), 2);
        assert_eq!(current.recent[0].host, identity);
        let mut stale = current.clone();
        current.record_recent(&explicit).unwrap();
        assert_eq!(current.recent.len(), 2);
        stale.save().unwrap();
        assert_eq!(stale.recent[0].host, explicit);
        stale.record_recent(&identity).unwrap();
        assert_eq!(stale.recent.len(), 2);
        assert_eq!(stale.recent[0].host, identity);
        current.save().unwrap();
        let removed = current.recent[0].clone();
        current.remove_recent(&removed).unwrap();
        stale.save().unwrap();
        assert_eq!(stale.recent.len(), 1);
        assert_eq!(
            WorkspaceStore::load_from(&path).unwrap().recent,
            stale.recent
        );
    }

    #[test]
    fn recent_identity_matching_preserves_distinct_accounts_ports_and_missing_references() {
        let mut library = HostStore {
            identities: vec![crate::hosts::Identity {
                id: "identity".into(),
                username: "root".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let root = host("root@server");
        let identity = Host {
            identity_id: "identity".into(),
            authentication: Some(Authentication::Identity),
            username: String::new(),
            ..root.clone()
        };
        assert_eq!(recent_key(&root, &library), recent_key(&identity, &library));
        for other in [
            host("alice@server"),
            host("root@server:2222"),
            host("root@other"),
            Host {
                chain: vec!["gateway".into()],
                ..root.clone()
            },
            Host {
                jump_host: "gateway".into(),
                ..root.clone()
            },
            Host {
                identity_file: "/private/key".into(),
                ..root.clone()
            },
            Host {
                identity_id: "missing".into(),
                ..identity.clone()
            },
        ] {
            assert_ne!(recent_key(&root, &library), recent_key(&other, &library));
        }
        library.identities[0].username = "alice".into();
        assert_ne!(recent_key(&root, &library), recent_key(&identity, &library));
        library.identities.clear();
        assert_ne!(
            recent_key(&host("server"), &library),
            recent_key(&identity, &library)
        );
        assert_ne!(
            recent_key(&identity, &library),
            recent_key(
                &Host {
                    identity_id: "other-missing".into(),
                    ..identity
                },
                &library
            )
        );
    }

    #[test]
    fn recent_keys_resolve_aliases_without_reading_private_key_files() {
        let library = HostStore {
            keys: vec![crate::hosts::KeyFile {
                label: "Renamed".into(),
                previous_labels: vec!["Old name".into()],
                path: "/unmounted/private-key".into(),
            }],
            ..Default::default()
        };
        let direct = Host {
            identity_file: "/unmounted/private-key".into(),
            ..host("root@server")
        };
        let selected = Host {
            key_label: "Old name".into(),
            identity_file: String::new(),
            ..direct.clone()
        };
        assert_eq!(
            recent_key(&direct, &library),
            recent_key(&selected, &library)
        );
        assert_ne!(
            recent_key(&selected, &HostStore::default()),
            recent_key(&direct, &HostStore::default())
        );
        let password = Host {
            authentication: Some(Authentication::Password),
            ..direct.clone()
        };
        assert_eq!(
            recent_key(&password, &library),
            recent_key(&host("root@server"), &library)
        );
    }

    #[test]
    fn workspace_recents_deduplicate_identity_update_label_and_cap_entries() {
        let temporary = tempfile::tempdir().unwrap();
        let mut store =
            WorkspaceStore::load_from(&temporary.path().join("workspaces.json")).unwrap();
        for index in 0..MAX_RECENT + 5 {
            store
                .record_recent(&host(&format!("server-{}", index)))
                .unwrap();
        }
        assert_eq!(store.recent.len(), MAX_RECENT);
        let mut renamed = host("SERVER-34");
        renamed.label = "Staging".into();
        store.record_recent(&renamed).unwrap();
        assert_eq!(store.recent.len(), MAX_RECENT);
        assert_eq!(store.recent[0].host.label, "Staging");
        store.record_recent(&host("alice@SERVER-34")).unwrap();
        assert_eq!(store.recent[0].host.username, "alice");
        assert_eq!(store.recent[1].host.label, "Staging");
    }

    #[test]
    fn reconnecting_an_edited_host_replaces_its_original_recent_entry() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("workspaces.json");
        let old = host("alice@old.example");
        let mut recent = WorkspaceStore::load_from(&path).unwrap();
        recent.record_recent(&old).unwrap();
        let mut new = old.clone();
        new.chain_id = old.chain_key();
        new.address = "new.example".into();
        new.label = "Renamed".into();
        let library = HostStore {
            hosts: vec![new.clone()],
            ..Default::default()
        };
        library.save_to(&path.with_file_name("hosts.json")).unwrap();
        assert_eq!(library.workspace_host(&recent.recent[0].host), &new);
        recent.record_recent(&new).unwrap();
        assert_eq!(recent.recent.len(), 1);
        assert_eq!(recent.recent[0].host, new);
    }

    #[test]
    fn saved_tab_group_round_trip_and_stale_updates() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("workspaces.json");
        std::fs::write(&path, br#"{"version":1,"saved":[],"recent":[]}"#).unwrap();
        let mut store = WorkspaceStore::load_from(&path).unwrap();
        let mut stale = store.clone();
        let workspace_id = store.save_group(None, "Build", group()).unwrap();
        let tab = SavedGroupTab {
            name: "Build".into(),
            custom_name: true,
            layout: SavedLayout::Split {
                axis: SplitAxis::Horizontal,
                first_percent: 35,
                first: Box::new(SavedLayout::Pane {
                    host: SavedGroupPane {
                        host: None,
                        focused: false,
                        broadcast_member: false,
                    },
                }),
                second: Box::new(SavedLayout::Pane {
                    host: SavedGroupPane {
                        host: Some(host("build")),
                        focused: true,
                        broadcast_member: true,
                    },
                }),
            },
            workspace_id: Some(workspace_id.clone()),
        };
        let id = store
            .save_tab_group(None, "Lab", vec![tab.clone()], true, Some(0))
            .unwrap();
        let first = store.tab_groups[0].clone();
        stale.record_recent(&host("other")).unwrap();
        assert_eq!(stale.tab_groups, vec![first.clone()]);
        assert_eq!(stale.tab_groups[0].tabs, vec![tab.clone()]);
        store.rename_saved(&workspace_id, "Build nodes").unwrap();
        stale.rename_tab_group(&id, "Renamed").unwrap();
        let mut expected = first.clone();
        expected.name = "Renamed".into();
        expected.tabs[0].name = "Build nodes".into();
        expected.tabs[0].custom_name = true;
        assert_eq!(stale.tab_groups, vec![expected.clone()]);
        assert_eq!(stale.saved[0].name, "Build nodes");
        assert!(stale.remove_tab_group(&first).is_err());
        let loaded = WorkspaceStore::load_from(&path).unwrap();
        assert_eq!(loaded.tab_groups.len(), 1);
        assert_eq!(loaded.tab_groups[0], expected);
        store.remove_tab_group(&loaded.tab_groups[0]).unwrap();
        stale.save().unwrap();
        assert!(stale.tab_groups.is_empty());
        assert_eq!(stale.recent.len(), 1);
    }

    #[test]
    fn saving_a_launcher_only_group_cannot_create_or_replace_a_template() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("workspaces.json");
        let mut store = WorkspaceStore::load_from(&path).unwrap();
        let tab = SavedGroupTab {
            name: "Local terminal".into(),
            custom_name: false,
            layout: SavedLayout::Pane {
                host: SavedGroupPane {
                    host: None,
                    focused: true,
                    broadcast_member: false,
                },
            },
            workspace_id: None,
        };
        let id = store
            .save_tab_group(None, "Lab", vec![tab], false, Some(0))
            .unwrap();
        let original = store.tab_groups.clone();
        for new_tab_open in [false, true] {
            for target in [None, Some(id.as_str())] {
                assert!(store
                    .save_tab_group(target, "Empty", vec![], new_tab_open, None)
                    .is_err());
            }
        }
        assert_eq!(store.tab_groups, original);
        assert_eq!(
            WorkspaceStore::load_from(&path).unwrap().tab_groups,
            original
        );
    }

    #[test]
    fn workspace_stale_windows_merge_without_reverting_saved_names() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("workspaces.json");
        let mut first = WorkspaceStore::load_from(&path).unwrap();
        let id = first.save_group(None, "Initial", group()).unwrap();
        let mut second = WorkspaceStore::load_from(&path).unwrap();
        first.record_recent(&host("one")).unwrap();
        second.record_recent(&host("two")).unwrap();
        first.rename_saved(&id, "Renamed").unwrap();
        second.save().unwrap();
        let loaded = WorkspaceStore::load_from(&path).unwrap();
        assert_eq!(loaded.recent.len(), 2);
        assert_eq!(loaded.saved[0].name, "Renamed");
    }

    #[test]
    fn remove_saved_preserves_recents_concurrent_edits_and_stays_deleted() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("workspaces.json");
        let mut first = WorkspaceStore::load_from(&path).unwrap();
        let id = first.save_group(None, "Remove", group()).unwrap();
        let selected = first.saved[0].clone();
        let mut stale = WorkspaceStore::load_from(&path).unwrap();
        first.record_recent(&host("one")).unwrap();
        let kept = first.save_group(None, "Keep", group()).unwrap();
        first.rename_saved(&id, "Changed elsewhere").unwrap();
        assert!(stale.remove_saved(&selected).is_err());
        let selected = first
            .saved
            .iter()
            .find(|entry| entry.id == id)
            .unwrap()
            .clone();
        first.remove_saved(&selected).unwrap();
        stale.save().unwrap();
        assert_eq!(stale.saved.len(), 1);
        assert_eq!(stale.saved[0].id, kept);
        assert_eq!(stale.recent.len(), 1);
        first.remove_saved(&selected).unwrap();
        assert_eq!(WorkspaceStore::load_from(&path).unwrap().saved, stale.saved);
        // An explicit save from a live tab may intentionally create it again.
        first.save_group(Some(&id), "Saved again", group()).unwrap();
        assert_eq!(first.saved.len(), 2);
    }

    #[test]
    fn remove_recent_preserves_saved_groups_and_concurrent_connections() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("workspaces.json");
        let mut first = WorkspaceStore::load_from(&path).unwrap();
        first.save_group(None, "Saved", group()).unwrap();
        first.record_recent(&host("one")).unwrap();
        let removed = first.recent[0].clone();
        let mut stale = WorkspaceStore::load_from(&path).unwrap();
        first.record_recent(&host("two")).unwrap();
        stale.remove_recent(&removed).unwrap();
        assert_eq!(stale.recent.len(), 1);
        assert_eq!(stale.recent[0].host.address, "two");
        assert_eq!(stale.saved.len(), 1);
        // A cached library merge must not resurrect a removed row.
        first.save().unwrap();
        assert_eq!(first.recent, stale.recent);
        first.record_recent(&host("one")).unwrap();
        stale.remove_recent(&removed).unwrap();
        assert_eq!(stale.recent.len(), 2);
        assert_eq!(
            WorkspaceStore::load_from(&path).unwrap().recent,
            stale.recent
        );
    }

    #[test]
    fn workspace_corruption_and_future_versions_are_never_overwritten() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("workspaces.json");
        let mut store = WorkspaceStore::load_from(&path).unwrap();
        for invalid in [b"broken json".as_slice(), br#"{"version":999}"#] {
            std::fs::write(&path, invalid).unwrap();
            assert!(WorkspaceStore::load_from(&path).is_err());
            assert!(store.record_recent(&host("server")).is_err());
            assert!(store.save_group(None, "Group", group()).is_err());
            assert!(store.save().is_err());
            assert_eq!(std::fs::read(&path).unwrap(), invalid);
        }
    }

    #[test]
    fn workspace_legacy_history_is_retired_without_losing_saved_groups_or_recents() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("workspaces.json");
        let mut store = WorkspaceStore::load_from(&path).unwrap();
        store.save_group(None, "Saved group", group()).unwrap();
        store.record_recent(&host("one")).unwrap();
        let saved = store.saved.clone();
        let recent = store.recent.clone();
        let mut legacy = serde_json::to_value(&store).unwrap();
        legacy["history"] = serde_json::to_value(&saved).unwrap();
        legacy["future_metadata"] = serde_json::json!({"keep": true});
        let old_bytes = serde_json::to_vec(&legacy).unwrap();
        std::fs::write(&path, &old_bytes).unwrap();

        let mut loaded = WorkspaceStore::load_from(&path).unwrap();
        assert_eq!(loaded.saved, saved);
        assert_eq!(loaded.recent, recent);
        assert!(!loaded.extra.contains_key("history"));
        // Loading alone never rewrites the user's file.
        assert_eq!(std::fs::read(&path).unwrap(), old_bytes);
        loaded.rename_saved(&saved[0].id, "Renamed").unwrap();
        let disk: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(disk.get("history").is_none());
        assert_eq!(disk["future_metadata"]["keep"], true);
        assert_eq!(loaded.saved[0].id, saved[0].id);
        assert_eq!(loaded.saved[0].layout, saved[0].layout);
        assert_eq!(loaded.recent, recent);

        // A stale window cannot restore retired history when merging its cache.
        store.save().unwrap();
        let disk: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert!(disk.get("history").is_none());
        assert_eq!(store.saved[0].name, "Renamed");
    }

    #[test]
    fn workspace_invalid_layout_or_name_does_not_modify_library() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("workspaces.json");
        let mut store = WorkspaceStore::load_from(&path).unwrap();
        store.save_group(None, "Good", group()).unwrap();
        let before = std::fs::read(&path).unwrap();
        let mut invalid = group();
        if let SavedLayout::Split { first_percent, .. } = &mut invalid {
            *first_percent = 100;
        }
        assert!(store.save_group(None, "Invalid", invalid).is_err());
        assert!(store.save_group(None, "\n", group()).is_err());
        assert!(store
            .save_group(None, "Single", SavedLayout::Pane { host: host("one") })
            .is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn workspace_compatible_unknown_metadata_survives_updates() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("workspaces.json");
        std::fs::write(&path, br#"{"version":1,"future_metadata":{"keep":true}}"#).unwrap();
        let mut store = WorkspaceStore::load_from(&path).unwrap();
        store.record_recent(&host("one")).unwrap();
        let value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(value["future_metadata"]["keep"], true);
    }
}
