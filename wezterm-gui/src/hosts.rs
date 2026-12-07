//! Local host metadata. Authentication stays in the existing SSH transport.
use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Authentication {
    #[default]
    Password,
    Key,
    Identity,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Host {
    pub label: String,
    pub address: String,
    pub port: u16,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub jump_host: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub chain_id: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub chain: Vec<String>,
    pub username: String,
    // Key authentication can use another account without overwriting manual credentials.
    pub key_username: String,
    pub group: String,
    pub group_id: String,
    pub identity_file: String,
    pub identity_id: String,
    // Selected Keychain entry; explicit Key mode stores either this label or a path.
    pub key_label: String,
    // None preserves legacy/quick-connect SSH behavior until explicitly edited.
    pub authentication: Option<Authentication>,
    pub credential_id: String,
    // An opaque session reference may be persisted; its password only lives in memory.
    pub session_credential: String,
}

impl Host {
    pub fn validate(&mut self) -> anyhow::Result<()> {
        self.label = self.label.trim().to_owned();
        self.address = self.address.trim().to_owned();
        self.jump_host = self.jump_host.trim().to_owned();
        if !self.jump_host.is_empty() {
            wezterm_ssh::jump_host::JumpHost::parse(&self.jump_host)?;
        }
        self.username = self.username.trim().to_owned();
        self.group = self.group.trim().to_owned();
        self.identity_file = self.identity_file.trim().to_owned();
        if self.address.is_empty()
            || self
                .address
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
            || self.address.contains("://")
            || self.address.contains('@')
            || self.address.starts_with('-')
        {
            bail!("Enter a hostname or IP address, without a protocol or username.");
        }
        if self.address.contains(':') || self.address.contains('[') || self.address.contains(']') {
            let address = self
                .address
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .unwrap_or(&self.address);
            address
                .parse::<std::net::Ipv6Addr>()
                .context("Enter a valid IPv6 address; put the SSH port in the Port field.")?;
            self.address = address.to_owned();
        }
        if self.port == 0 {
            bail!("Port must be between 1 and 65535.");
        }
        if self
            .username
            .chars()
            .any(|c| c.is_whitespace() || c.is_control())
        {
            bail!("Username cannot contain spaces or control characters.");
        }
        if [&self.label, &self.group, &self.identity_file]
            .iter()
            .any(|s| s.chars().any(char::is_control))
        {
            bail!("Fields cannot contain control characters.");
        }
        if self.label.is_empty() {
            self.label = self.address.clone();
        }
        if self.key_label.is_empty()
            && !self.identity_file.is_empty()
            && !Path::new(&self.identity_file).is_file()
        {
            bail!("The private key file does not exist on this computer.");
        }
        Ok(())
    }

    // Older host files have no ID. Freeze this key on the first edit so references
    // survive a rename, credential change or group move without rewriting old files.
    pub fn chain_key(&self) -> String {
        if self.chain_id.is_empty() {
            serde_json::to_string(&(&self.label, &self.address, self.port, &self.username)).unwrap()
        } else {
            self.chain_id.clone()
        }
    }

    pub fn configure_jump_host(&self, cfg: &mut wezterm_ssh::ConfigMap) -> anyhow::Result<()> {
        use wezterm_ssh::jump_host::{JumpHost, CONFIG_KEY};
        // Only the explicit Host field selects this transport.
        cfg.remove(CONFIG_KEY);
        if !self.jump_host.is_empty() {
            JumpHost::parse(&self.jump_host)?;
            cfg.insert(CONFIG_KEY.into(), self.jump_host.clone());
            cfg.remove("proxycommand");
            cfg.insert("termviai_no_ssh_config".into(), "yes".into());
        }
        Ok(())
    }

    pub fn network_host(&self) -> &str {
        wezterm_ssh::jump_host::JumpHost::parse(&self.jump_host)
            .map(|jump| jump.address)
            .unwrap_or(&self.address)
    }

    pub fn credential_ref(&self) -> &str {
        if !self.session_credential.is_empty() {
            &self.session_credential
        } else {
            &self.credential_id
        }
    }

    pub fn own_credential_ref(&self) -> &str {
        // beta.4 stored the selected Identity's reference on the Host as well.
        let reference = self.credential_ref();
        if !self.identity_id.is_empty() && reference == self.identity_id {
            ""
        } else {
            reference
        }
    }

    pub fn authentication_mode(&self) -> Authentication {
        self.authentication.unwrap_or_else(|| {
            if !self.identity_id.is_empty() {
                Authentication::Identity
            } else if !self.key_label.is_empty() || !self.identity_file.is_empty() {
                Authentication::Key
            } else {
                Authentication::Password
            }
        })
    }

    pub fn resolve_identity(&mut self, store: &HostStore) -> anyhow::Result<()> {
        match self.authentication {
            Some(Authentication::Password) => {
                self.identity_id.clear();
                self.identity_file.clear();
                self.key_label.clear();
            }
            Some(Authentication::Key) => {
                if !self.key_username.is_empty() {
                    self.username = self.key_username.clone();
                }
                self.identity_id.clear();
                self.credential_id.clear();
                self.session_credential.clear();
                anyhow::ensure!(
                    !self.key_label.is_empty() || !self.identity_file.is_empty(),
                    "Choose a private key."
                );
            }
            Some(Authentication::Identity) => {
                self.identity_file.clear();
                self.key_label.clear();
                self.credential_id.clear();
                self.session_credential.clear();
                anyhow::ensure!(
                    !self.identity_id.is_empty(),
                    "Choose an identity from Keychain."
                );
            }
            None => {}
        }
        if !self.identity_id.is_empty() {
            let identity = store
                .identities
                .iter()
                .find(|i| i.id == self.identity_id)
                .context(
                "This identity is no longer in Keychain. Edit the host to choose authentication.",
            )?;
            self.username = identity.username.clone();
            self.credential_id = identity.id.clone();
            self.session_credential.clear();
        }
        if !self.key_label.is_empty() {
            self.identity_file = store
                .keys
                .iter()
                .find(|key| key.matches_label(&self.key_label))
                .context("This key is no longer in Keychain. Edit the host to choose a key.")?
                .path
                .clone();
            anyhow::ensure!(
                Path::new(&self.identity_file).is_file(),
                "The selected Keychain key file does not exist on this computer."
            );
        }
        Ok(())
    }

    /// Resolve each saved alternative independently, never mutating the Host.
    /// An unavailable key or Identity must not prevent the remaining attempts.
    pub fn terminal_authentication(
        &self,
        store: &HostStore,
    ) -> Vec<(Authentication, anyhow::Result<Host>)> {
        let mut modes = vec![];
        if !self.key_label.is_empty() || !self.identity_file.is_empty() {
            modes.push(Authentication::Key);
        }
        if !self.identity_id.is_empty() {
            modes.push(Authentication::Identity);
        }
        if !self.own_credential_ref().is_empty() {
            modes.push(Authentication::Password);
        }
        modes
            .into_iter()
            .map(|mode| {
                let mut host = self.clone();
                host.authentication = Some(mode);
                let result = (|| {
                    host.resolve_identity(store)?;
                    host.validate()?;
                    Ok(host)
                })();
                (mode, result)
            })
            .collect()
    }

    /// Update only the method that was successfully authenticated. The editor's
    /// selected mode reflects the updated slot, without removing other slots.
    pub fn apply_authentication(&mut self, successful: &Host, mode: Authentication) {
        self.authentication = Some(mode);
        match mode {
            Authentication::Password => {
                if self.key_username.is_empty()
                    && (!self.key_label.is_empty() || !self.identity_file.is_empty())
                {
                    self.key_username = self.username.clone();
                }
                self.username = successful.username.clone();
                self.credential_id = successful.credential_id.clone();
                self.session_credential = successful.session_credential.clone();
            }
            Authentication::Key => {
                self.key_username = if successful.key_username.is_empty() {
                    successful.username.clone()
                } else {
                    successful.key_username.clone()
                };
                self.key_label = successful.key_label.clone();
                self.identity_file = successful.identity_file.clone();
            }
            Authentication::Identity => {
                self.identity_id = successful.identity_id.clone();
            }
        }
    }

    pub fn endpoint(&self) -> String {
        let addr = self.address.trim_start_matches('[').trim_end_matches(']');
        if addr.contains(':') {
            format!("[{}]:{}", addr, self.port)
        } else {
            format!("{}:{}", addr, self.port)
        }
    }

    pub fn quick_connect(text: &str) -> anyhow::Result<Self> {
        let text = text.trim().strip_prefix("ssh ").unwrap_or(text.trim());
        if text.contains("://") || text.split_whitespace().count() != 1 {
            bail!("Use user@hostname or user@hostname:port for SSH.");
        }
        let (username, endpoint) = text.rsplit_once('@').unwrap_or(("", text));
        let (address, port) = if endpoint.starts_with('[') {
            let end = endpoint
                .find(']')
                .context("IPv6 address needs a closing ].")?;
            endpoint[1..end]
                .parse::<std::net::Ipv6Addr>()
                .context("Brackets must contain a valid IPv6 address.")?;
            let suffix = &endpoint[end + 1..];
            let port = if suffix.is_empty() {
                22
            } else {
                suffix
                    .strip_prefix(':')
                    .context("Use [IPv6]:port.")?
                    .parse::<u16>()
                    .context("Invalid SSH port.")?
            };
            (endpoint[1..end].to_owned(), port)
        } else if endpoint.matches(':').count() == 1 {
            let (addr, port) = endpoint.rsplit_once(':').unwrap();
            (
                addr.to_owned(),
                port.parse::<u16>().context("Invalid SSH port.")?,
            )
        } else {
            (endpoint.to_owned(), 22)
        };
        let mut host = Self {
            address,
            port,
            username: username.to_owned(),
            ..Default::default()
        };
        host.validate()?;
        Ok(host)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyFile {
    pub label: String,
    pub path: String,
    // Saved workspaces, recents and other windows may still hold the old label.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub previous_labels: Vec<String>,
}

impl KeyFile {
    pub fn matches_label(&self, label: &str) -> bool {
        !label.is_empty()
            && (self.label == label || self.previous_labels.iter().any(|s| s == label))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Identity {
    pub credential_revision: u64,
    pub id: String,
    pub label: String,
    pub username: String,
}

pub fn new_credential_id() -> String {
    format!("{:032x}", fastrand::u128(..))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostGroup {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostStore {
    pub groups: Vec<HostGroup>,
    pub hosts: Vec<Host>,
    pub keys: Vec<KeyFile>,
    pub identities: Vec<Identity>,
}

pub struct ChainIndex<'a> {
    hosts: std::collections::HashMap<String, Option<&'a Host>>,
}

impl<'a> ChainIndex<'a> {
    /// In connection order. The owner marks inherited nodes in the editor.
    pub fn hops(&self, target: &Host) -> anyhow::Result<Vec<(&'a Host, Option<&'a Host>)>> {
        let mut seen = std::collections::HashSet::from([target.chain_key()]);
        let mut result = Vec::new();
        let mut pending: Vec<_> = target
            .chain
            .iter()
            .rev()
            .map(|key| (key, None, false))
            .collect();
        while let Some((key, owner, expanded)) = pending.pop() {
            let host = self
                .hosts
                .get(key)
                .context("A host in this chain was removed. Edit the chain.")?
                .context("Two saved hosts have the same identity. Edit the intended host first.")?;
            if expanded {
                result.push((host, owner));
                continue;
            }
            anyhow::ensure!(
                seen.insert(key.clone()),
                "The chain already includes {}.",
                host.label
            );
            pending.push((key, owner, true));
            pending.extend(host.chain.iter().rev().map(|key| (key, Some(host), false)));
        }
        anyhow::ensure!(
            result.is_empty() || target.jump_host.is_empty(),
            "Replace the destination's legacy OpenSSH hop before adding a chain."
        );
        for (host, _) in result.iter().skip(1) {
            anyhow::ensure!(
                host.jump_host.is_empty(),
                "{} has a legacy OpenSSH hop and must be first in the chain.",
                host.label
            );
        }
        Ok(result)
    }
}

impl HostStore {
    /// A legacy record's key is frozen on its first edit. Never select an
    /// ambiguous legacy record by label or network address alone.
    pub fn current_host<'a>(&'a self, snapshot: &Host) -> Option<&'a Host> {
        let key = snapshot.chain_key();
        let mut matches = self.hosts.iter().filter(|h| h.chain_key() == key);
        let first = matches.next()?;
        if matches.next().is_none() {
            Some(first)
        } else {
            self.hosts.iter().find(|h| *h == snapshot)
        }
    }

    /// Workspaces and history also support independent, unsaved SSH destinations.
    pub fn workspace_host<'a>(&'a self, snapshot: &'a Host) -> &'a Host {
        self.current_host(snapshot).unwrap_or(snapshot)
    }

    pub fn connection_changed(&self, before: &Self, snapshot: &Host) -> bool {
        let old = before.current_host(snapshot);
        let new = self.current_host(snapshot);
        if old.is_some() != new.is_some() {
            return true;
        }
        let old = old.unwrap_or(snapshot);
        let new = new.unwrap_or(snapshot);
        let changed = |a: &Host, b: &Host| {
            a.address != b.address
                || a.port != b.port
                || a.jump_host != b.jump_host
                || a.chain != b.chain
                || a.username != b.username
                || a.key_username != b.key_username
                || a.authentication != b.authentication
                || a.credential_ref() != b.credential_ref()
                || a.identity_id != b.identity_id
                || a.key_label != b.key_label
                || a.identity_file != b.identity_file
                || before
                    .keys
                    .iter()
                    .find(|k| k.matches_label(&a.key_label))
                    .map(|k| &k.path)
                    != self
                        .keys
                        .iter()
                        .find(|k| k.matches_label(&b.key_label))
                        .map(|k| &k.path)
                || before
                    .identities
                    .iter()
                    .find(|i| i.id == a.identity_id)
                    .map(|i| (&i.username, i.credential_revision))
                    != self
                        .identities
                        .iter()
                        .find(|i| i.id == b.identity_id)
                        .map(|i| (&i.username, i.credential_revision))
        };
        if changed(old, new) {
            return true;
        }
        match (before.chain_hops(old), self.chain_hops(new)) {
            (Ok(a), Ok(b)) => {
                a.len() != b.len() || a.iter().zip(&b).any(|((a, _), (b, _))| changed(a, b))
            }
            (Err(_), Err(_)) => false,
            _ => true,
        }
    }

    pub fn chain_index(&self) -> ChainIndex<'_> {
        let mut hosts = std::collections::HashMap::new();
        for host in &self.hosts {
            hosts
                .entry(host.chain_key())
                .and_modify(|h| *h = None)
                .or_insert(Some(host));
        }
        ChainIndex { hosts }
    }

    pub fn chain_hops(&self, target: &Host) -> anyhow::Result<Vec<(&Host, Option<&Host>)>> {
        if target.chain.is_empty() {
            return Ok(Vec::new());
        }
        self.chain_index().hops(target)
    }

    pub fn validate_chain_dependents(&self, changed: &str) -> anyhow::Result<()> {
        let mut affected = std::collections::HashSet::from([changed.to_owned()]);
        loop {
            let before = affected.len();
            for host in &self.hosts {
                if host.chain.iter().any(|key| affected.contains(key)) {
                    affected.insert(host.chain_key());
                }
            }
            if affected.len() == before {
                break;
            }
        }
        for host in &self.hosts {
            if affected.contains(&host.chain_key()) {
                self.chain_hops(host)
                    .with_context(|| format!("Invalid chain for {}", host.label))?;
            }
        }
        Ok(())
    }

    pub fn background_config(
        &self,
        target: &Host,
        build: impl Fn(&Host) -> anyhow::Result<wezterm_ssh::ConfigMap>,
    ) -> anyhow::Result<wezterm_ssh::ConfigMap> {
        let mut config = build(target)?;
        config.remove("termviai_chain_configs");
        config.remove("termviai_first_hop");
        let hops = self.chain_hops(target)?;
        if let Some((first, _)) = hops.first() {
            let mut configs = Vec::new();
            for (host, _) in hops.iter() {
                let mut resolved = (*host).clone();
                resolved.resolve_identity(self)?;
                configs.push(build(&resolved)?);
            }
            config.insert(
                "termviai_chain_configs".into(),
                serde_json::to_string(&configs)?,
            );
            config.insert(
                "termviai_first_hop".into(),
                first.network_host().to_string(),
            );
        }
        Ok(config)
    }

    pub fn save_key(
        &mut self,
        original: Option<&KeyFile>,
        label: &str,
        path: &str,
    ) -> anyhow::Result<()> {
        let label = label.trim();
        let path = path.trim();
        anyhow::ensure!(
            !label.is_empty() && !label.chars().any(char::is_control),
            "Enter a valid key name."
        );
        anyhow::ensure!(
            Path::new(path).is_file(),
            "Enter an existing private key file path."
        );
        let index = original
            .map(|original| {
                self.keys
                    .iter()
                    .position(|key| key == original)
                    .context("This key changed. Reopen it and try again.")
            })
            .transpose()?;
        anyhow::ensure!(
            !self
                .keys
                .iter()
                .enumerate()
                .any(|(i, key)| Some(i) != index && key.matches_label(label)),
            "This name belongs to another key, or one of its previous names."
        );
        let mut key = original.cloned().unwrap_or_default();
        if !key.label.is_empty() && key.label != label {
            key.previous_labels.retain(|name| name != label);
            key.previous_labels.push(key.label.clone());
        }
        key.label = label.into();
        key.path = path.into();
        if let Some(index) = index {
            for host in &mut self.hosts {
                if key.matches_label(&host.key_label) {
                    host.key_label = key.label.clone();
                }
            }
            self.keys[index] = key;
        } else {
            self.keys.push(key);
        }
        Ok(())
    }

    pub fn remove_key(&mut self, original: &KeyFile) -> anyhow::Result<()> {
        let index = self
            .keys
            .iter()
            .position(|key| key == original)
            .context("This key changed. Reopen it and try again.")?;
        anyhow::ensure!(
            !self
                .hosts
                .iter()
                .any(|host| original.matches_label(&host.key_label)),
            "This key is used by a Host. Change that host's authentication first."
        );
        self.keys.remove(index);
        Ok(())
    }

    /// Include old text-only groups without changing Host snapshots or credentials.
    fn prepare_groups(&mut self) -> anyhow::Result<()> {
        let mut ids = std::collections::HashSet::new();
        for group in &self.groups {
            anyhow::ensure!(
                !group.id.is_empty() && ids.insert(group.id.clone()),
                "The group library has duplicate or empty IDs."
            );
            anyhow::ensure!(
                !group.name.trim().is_empty() && !group.name.chars().any(char::is_control),
                "The group library contains an invalid name."
            );
        }
        for group in &self.groups {
            let mut seen = std::collections::HashSet::new();
            let mut id = group.id.as_str();
            while !id.is_empty() {
                anyhow::ensure!(
                    seen.insert(id),
                    "The group library contains a parent cycle."
                );
                let parent = self
                    .groups
                    .iter()
                    .find(|g| g.id == id)
                    .context("A parent group is missing.")?;
                id = &parent.parent_id;
            }
        }
        for host in &self.hosts {
            if !host.group_id.is_empty() {
                anyhow::ensure!(
                    ids.contains(&host.group_id),
                    "A Host refers to a missing group."
                );
            } else if !host.group.is_empty()
                && !self
                    .groups
                    .iter()
                    .any(|g| g.parent_id.is_empty() && g.name == host.group)
            {
                // Deterministic across reloads until the next library save.
                let mut id = format!(
                    "legacy-{}",
                    host.group
                        .as_bytes()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                );
                while ids.contains(&id) {
                    id.push('_');
                }
                ids.insert(id.clone());
                self.groups.push(HostGroup {
                    id,
                    name: host.group.clone(),
                    parent_id: String::new(),
                });
            }
        }
        Ok(())
    }

    pub fn group(&self, id: &str) -> Option<&HostGroup> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn group_trail(&self, id: &str) -> Vec<&HostGroup> {
        let mut result = vec![];
        let mut id = id;
        // Libraries are validated at load/save. The bound also makes temporary
        // in-memory edits safe to display without recursive traversal.
        for _ in 0..self.groups.len() {
            let Some(group) = self.group(id) else { break };
            result.push(group);
            id = &group.parent_id;
        }
        result.reverse();
        result
    }

    pub fn group_path(&self, id: &str) -> String {
        self.group_trail(id)
            .iter()
            .map(|g| g.name.as_str())
            .collect::<Vec<_>>()
            .join(" / ")
    }

    pub fn child_groups(&self, parent: &str) -> Vec<&HostGroup> {
        let mut result: Vec<_> = self
            .groups
            .iter()
            .filter(|g| g.parent_id == parent)
            .collect();
        result.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then(a.name.cmp(&b.name))
        });
        result
    }

    pub fn host_group_id<'a>(&'a self, host: &'a Host) -> &'a str {
        if !host.group_id.is_empty() {
            &host.group_id
        } else {
            self.groups
                .iter()
                .find(|g| g.parent_id.is_empty() && g.name == host.group)
                .map(|g| g.id.as_str())
                .unwrap_or("")
        }
    }

    pub fn host_in_group(&self, host: &Host, group: &str) -> bool {
        group.is_empty()
            || self
                .group_trail(self.host_group_id(host))
                .iter()
                .any(|g| g.id == group)
    }

    pub fn add_group(&mut self, name: &str, parent: &str) -> anyhow::Result<String> {
        let name = name.trim();
        anyhow::ensure!(!name.is_empty(), "Enter a group name.");
        anyhow::ensure!(
            name.chars().count() <= 60 && !name.chars().any(|c| c.is_control() || c == '/'),
            "Use up to 60 characters without / or control characters."
        );
        anyhow::ensure!(
            parent.is_empty() || self.group(parent).is_some(),
            "The parent group changed. Reopen New Group."
        );
        anyhow::ensure!(
            !self
                .groups
                .iter()
                .any(|g| g.parent_id == parent && g.name.to_lowercase() == name.to_lowercase()),
            "A group with this name already exists here."
        );
        let id = format!("group-{}", new_credential_id());
        self.groups.push(HostGroup {
            id: id.clone(),
            name: name.into(),
            parent_id: parent.into(),
        });
        Ok(id)
    }

    /// The existing Host Group input accepts the displayed path. Exact legacy
    /// labels (including slashes) continue to resolve to their original group.
    pub fn assign_host_group(
        &mut self,
        host: &mut Host,
        path: &str,
        original: Option<&Host>,
    ) -> anyhow::Result<()> {
        let path = path.trim();
        let original_id = original.map(|h| self.host_group_id(h)).unwrap_or("");
        let id = if path.is_empty() {
            String::new()
        } else if !original_id.is_empty() && self.group_path(original_id) == path {
            original_id.to_owned()
        } else {
            let matches: Vec<_> = self
                .groups
                .iter()
                .filter(|g| self.group_path(&g.id) == path)
                .map(|g| g.id.clone())
                .collect();
            anyhow::ensure!(
                matches.len() <= 1,
                "This group path is ambiguous. Keep the original group or choose another path."
            );
            if let Some(id) = matches.into_iter().next() {
                id
            } else {
                let mut parent = String::new();
                for name in path.split('/').map(str::trim) {
                    let existing = self
                        .groups
                        .iter()
                        .find(|g| {
                            g.parent_id == parent && g.name.to_lowercase() == name.to_lowercase()
                        })
                        .map(|g| g.id.clone());
                    parent = match existing {
                        Some(id) => id,
                        None => self.add_group(name, &parent)?,
                    };
                }
                parent
            }
        };
        host.group = self.group_path(&id);
        host.group_id = id;
        Ok(())
    }

    /// Delete only the container. Promote direct children; keep every Host and
    /// its stable credential references, including legacy text-only memberships.
    pub fn remove_group(&mut self, original: &HostGroup) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.group(&original.id) == Some(original),
            "This group changed or was deleted. Reopen its menu and try again."
        );
        let children = self.child_groups(&original.id);
        let mut names: std::collections::HashSet<String> = self
            .child_groups(&original.parent_id)
            .iter()
            .filter(|g| g.id != original.id)
            .map(|g| g.name.to_lowercase())
            .collect();
        for child in children {
            anyhow::ensure!(names.insert(child.name.to_lowercase()),
                "Cannot move subgroup '{}' to the parent: that name already exists there. Resolve the duplicate group first.", child.name);
        }
        let memberships: Vec<String> = self
            .hosts
            .iter()
            .map(|h| self.host_group_id(h).to_owned())
            .collect();
        self.groups.retain(|g| g.id != original.id);
        for group in &mut self.groups {
            if group.parent_id == original.id {
                group.parent_id = original.parent_id.clone();
            }
        }
        let assignments: Vec<_> = memberships
            .into_iter()
            .map(|id| {
                let id = if id == original.id {
                    original.parent_id.clone()
                } else {
                    id
                };
                let path = self.group_path(&id);
                (id, path)
            })
            .collect();
        for (host, (id, path)) in self.hosts.iter_mut().zip(assignments) {
            host.group_id = id;
            host.group = path;
        }
        Ok(())
    }

    /// Validate the entire captured selection before moving anything. This is
    /// a metadata move, not a duplicate or a change to live SSH sessions.
    pub fn move_hosts_to_group(&mut self, originals: &[Host], target: &str) -> anyhow::Result<()> {
        anyhow::ensure!(
            target.is_empty() || self.group(target).is_some(),
            "The destination group was deleted. Reopen Add Existing Hosts."
        );
        anyhow::ensure!(!originals.is_empty(), "Select at least one Host.");
        let mut indices = std::collections::HashSet::new();
        for host in originals {
            let index = self
                .hosts
                .iter()
                .enumerate()
                .find(|(index, current)| !indices.contains(index) && *current == host)
                .map(|(index, _)| index)
                .context("A selected Host changed or was deleted. Reopen Add Existing Hosts.")?;
            indices.insert(index);
        }
        let path = self.group_path(target);
        for index in indices {
            self.hosts[index].group_id = target.to_owned();
            self.hosts[index].group = path.clone();
        }
        Ok(())
    }

    /// Remove the exact entry captured by the confirmation, not its current index.
    pub fn remove_host(&mut self, original: &Host) -> anyhow::Result<()> {
        let index = self
            .hosts
            .iter()
            .position(|host| host == original)
            .context("This host changed or was deleted. Reopen its menu and try again.")?;
        if let Some(owner) = self
            .hosts
            .iter()
            .find(|h| h.chain.contains(&original.chain_key()))
        {
            bail!(
                "{} uses this host in its chain. Edit that chain first.",
                owner.label
            );
        }
        self.hosts.remove(index);
        // Saved workspaces, recent connections and duplicates can still own the
        // credential reference. Removing a library entry does not revoke it.
        Ok(())
    }

    /// Duplicate against a freshly loaded library, preserving all connection fields.
    pub fn duplicate_host(&mut self, original: &Host) -> anyhow::Result<Host> {
        anyhow::ensure!(
            self.hosts.contains(original),
            "This host changed. Reopen its menu and try again."
        );
        let mut copy = original.clone();
        let base = format!("{}-copy", original.label);
        copy.chain_id = new_credential_id();
        copy.label = base.clone();
        let mut suffix = 2;
        while self.hosts.iter().any(|host| host.label == copy.label) {
            copy.label = format!("{base}-{suffix}");
            suffix += 1;
        }
        self.hosts.push(copy.clone());
        Ok(copy)
    }

    pub fn known_hosts_path() -> PathBuf {
        Self::path().with_file_name("known_hosts.json")
    }

    pub fn path() -> PathBuf {
        std::env::var_os("TERMVIAI_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| config::DATA_DIR.join("termviai"))
            .join("hosts.json")
    }
    pub fn load() -> anyhow::Result<Self> {
        Self::load_from(&Self::path())
    }
    pub(crate) fn load_from(path: &Path) -> anyhow::Result<Self> {
        match std::fs::File::open(path) {
            Ok(f) => {
                let mut store: Self = serde_json::from_reader(f).context(
                    "Could not read the local host library. The file has been preserved.",
                )?;
                store.prepare_groups()?;
                Ok(store)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).context("Could not open the local host library."),
        }
    }
    pub fn save(&self) -> anyhow::Result<()> {
        self.save_to(&Self::path())
    }
    pub(crate) fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        let mut normalized = self.clone();
        normalized.prepare_groups()?;
        let dir = path.parent().context("Missing library directory")?;
        std::fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&mut file, &normalized)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(path)
            .map_err(|e| e.error)
            .context("Could not save the local host library.")?;
        Ok(())
    }
}

pub fn connect_background_route(
    mut config: wezterm_ssh::ConfigMap,
    mut authenticate: impl FnMut(
        smol::channel::Receiver<wezterm_ssh::SessionEvent>,
    ) -> anyhow::Result<()>,
) -> anyhow::Result<wezterm_ssh::Session> {
    let hops: Vec<wezterm_ssh::ConfigMap> = config
        .remove("termviai_chain_configs")
        .map(|v| serde_json::from_str(&v))
        .transpose()?
        .unwrap_or_default();
    let mut upstream = None;
    for node in hops.into_iter().chain(std::iter::once(config)) {
        let name = node.get("hostname").cloned().unwrap_or_default();
        let (session, events) = wezterm_ssh::Session::connect_via(node, upstream.as_ref())?;
        authenticate(events).with_context(|| format!("Connecting to {name}"))?;
        upstream = Some(session);
    }
    upstream.context("Empty SSH route")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_change_follows_legacy_hops_and_credential_refs_but_ignores_organization() {
        let hop = Host {
            address: "jump.example".into(),
            identity_id: "jump-identity".into(),
            ..Default::default()
        };
        let target = Host {
            address: "target.example".into(),
            chain: vec![hop.chain_key()],
            ..Default::default()
        };
        let mut before = HostStore {
            hosts: vec![hop.clone(), target.clone()],
            ..Default::default()
        };
        before.identities.push(Identity {
            id: "jump-identity".into(),
            ..Default::default()
        });
        let mut next = before.clone();
        next.hosts[0].chain_id = hop.chain_key();
        next.hosts[0].label = "New label".into();
        next.hosts[1].group = "New group".into();
        assert!(!next.connection_changed(&before, &target));
        next.identities[0].credential_revision += 1;
        assert!(next.connection_changed(&before, &target));
        next.identities[0].credential_revision = 0;

        next.hosts[0].address = "replacement.example".into();
        assert!(next.connection_changed(&before, &target));
        assert_eq!(
            next.current_host(&hop).unwrap().address,
            "replacement.example"
        );
    }

    #[test]
    fn saved_host_chains_expand_in_order_and_keep_inherited_ownership() {
        let mut first = Host::quick_connect("first.example").unwrap();
        let first_id = first.chain_key();
        first.chain_id = first_id.clone();
        first.label = "Renamed gateway".into();
        let mut second = Host::quick_connect("second.example").unwrap();
        second.chain = vec![first_id.clone()];
        let mut target = Host::quick_connect("target.example").unwrap();
        target.chain = vec![second.chain_key()];
        let mut store = HostStore {
            hosts: vec![first.clone(), second.clone(), target.clone()],
            ..Default::default()
        };
        assert_eq!(
            store.chain_hops(&target).unwrap(),
            vec![(&first, Some(&second)), (&second, None)]
        );
        assert!(store.remove_host(&first).is_err());
        let cfg = store
            .background_config(&target, |h| {
                Ok(wezterm_ssh::ConfigMap::from([(
                    "hostname".into(),
                    h.address.clone(),
                )]))
            })
            .unwrap();
        let hops: Vec<wezterm_ssh::ConfigMap> =
            serde_json::from_str(&cfg["termviai_chain_configs"]).unwrap();
        assert_eq!(
            (&hops[0]["hostname"], &hops[1]["hostname"]),
            (&first.address, &second.address)
        );
        assert_eq!(cfg["termviai_first_hop"], first.address);
        target.chain.insert(0, first_id.clone());
        assert!(store.chain_hops(&target).is_err());
        target.chain = vec!["missing".into()];
        assert!(store.chain_hops(&target).is_err());
        target.chain.clear();
        assert!(store.chain_hops(&target).unwrap().is_empty());
        store.hosts[0].chain = vec![second.chain_key()];
        assert!(store.validate_chain_dependents(&first_id).is_err());
    }

    #[test]
    fn jump_host_round_trip_and_removal_preserve_ssh_defaults() {
        use wezterm_ssh::jump_host::CONFIG_KEY;
        let mut host: Host = serde_json::from_str(r#"{"address":"internal","port":22}"#).unwrap();
        let mut cfg =
            wezterm_ssh::ConfigMap::from([("proxycommand".into(), "from-ssh-config".into())]);
        host.configure_jump_host(&mut cfg).unwrap();
        assert_eq!(cfg["proxycommand"], "from-ssh-config");
        assert!(!cfg.contains_key(CONFIG_KEY));

        host.jump_host = "  dev@gateway:2222 ".into();
        host.validate().unwrap();
        let mut edited: Host =
            serde_json::from_value(serde_json::to_value(&host).unwrap()).unwrap();
        assert_eq!(edited.jump_host, "dev@gateway:2222");
        assert_eq!(edited.network_host(), "gateway");
        edited.configure_jump_host(&mut cfg).unwrap();
        assert_eq!(cfg[CONFIG_KEY], edited.jump_host);
        assert!(!cfg.contains_key("proxycommand"));

        edited.jump_host.clear();
        assert_eq!(edited.network_host(), "internal");
        assert!(serde_json::to_value(&edited)
            .unwrap()
            .get("jump_host")
            .is_none());
    }

    #[test]
    fn deleting_group_promotes_children_and_preserves_legacy_hosts_and_credentials() {
        let mut store = HostStore::default();
        let parent = store.add_group("Parent", "").unwrap();
        let child = store.add_group("Child", &parent).unwrap();
        let deep = store.add_group("Deep", &child).unwrap();
        for (group, group_id, credential) in [
            ("Parent", "", "old-password"),
            ("Parent / Child", child.as_str(), "key-reference"),
            ("Parent / Child / Deep", deep.as_str(), "identity-reference"),
        ] {
            store.hosts.push(Host {
                label: credential.into(),
                address: "example.org".into(),
                port: 22,
                group: group.into(),
                group_id: group_id.into(),
                credential_id: credential.into(),
                ..Default::default()
            });
        }
        let original = store.group(&parent).unwrap().clone();
        store.remove_group(&original).unwrap();
        assert_eq!(store.hosts.len(), 3);
        assert_eq!(store.hosts[0].group, "");
        assert_eq!(store.hosts[0].group_id, "");
        assert_eq!(store.hosts[0].credential_id, "old-password");
        assert_eq!(store.group(&child).unwrap().parent_id, "");
        assert_eq!(store.hosts[1].group, "Child");
        assert_eq!(store.hosts[2].group, "Child / Deep");
        assert_eq!(store.hosts[2].group_id, deep);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        store.save_to(&path).unwrap();
        let loaded = HostStore::load_from(&path).unwrap();
        assert!(loaded.group(&parent).is_none());
        assert_eq!(loaded.hosts, store.hosts);
        assert!(store.remove_group(&original).is_err());
    }

    #[test]
    fn deleting_group_rejects_stale_target_and_promotion_name_conflicts_atomically() {
        let mut store = HostStore::default();
        let root = store.add_group("Root", "").unwrap();
        let parent = store.add_group("Parent", &root).unwrap();
        store.add_group("Child", &parent).unwrap();
        store.add_group("child", &root).unwrap();
        let original = store.group(&parent).unwrap().clone();
        let before = serde_json::to_value(&store).unwrap();
        assert!(store.remove_group(&original).is_err());
        assert_eq!(serde_json::to_value(&store).unwrap(), before);
        let mut stale = original;
        stale.parent_id.clear();
        assert!(store.remove_group(&stale).is_err());
        assert_eq!(serde_json::to_value(&store).unwrap(), before);
    }

    #[test]
    fn moving_hosts_validates_full_selection_and_changes_only_membership() {
        let mut store = HostStore::default();
        let a = store.add_group("A", "").unwrap();
        let b = store.add_group("B", "").unwrap();
        for n in 0..3 {
            store.hosts.push(Host {
                label: format!("Host {n}"),
                address: format!("host-{n}"),
                port: 22,
                group_id: a.clone(),
                group: "A".into(),
                credential_id: format!("credential-{n}"),
                ..Default::default()
            });
        }
        let selected = store.hosts[..2].to_vec();
        let mut stale = selected.clone();
        stale[1].label = "Changed".into();
        let before = store.hosts.clone();
        assert!(store.move_hosts_to_group(&stale, &b).is_err());
        assert_eq!(store.hosts, before);
        assert!(store.move_hosts_to_group(&selected, "deleted").is_err());
        store.move_hosts_to_group(&selected, &b).unwrap();
        for (i, host) in store.hosts[..2].iter().enumerate() {
            let mut expected = selected[i].clone();
            expected.group_id = b.clone();
            expected.group = "B".into();
            assert_eq!(*host, expected);
        }
        assert_eq!(store.hosts[2], before[2]);
        let selected = store.hosts[..2].to_vec();
        store.move_hosts_to_group(&selected, "").unwrap();
        assert!(store.hosts[0].group.is_empty());
    }

    #[test]
    fn nested_groups_include_descendants_without_name_prefix_matching() {
        let mut store = HostStore::default();
        let parent = store.add_group("PortForwarding", "").unwrap();
        let child = store.add_group("218", &parent).unwrap();
        let deep = store.add_group("Docker", &child).unwrap();
        let other = store.add_group("PortForwarding-copy", "").unwrap();
        let other_child = store.add_group("218", &other).unwrap();
        assert!(store.add_group("  218  ", &parent).is_err());
        assert!(store.add_group("portforwarding", "").is_err());
        for bad in ["", "bad/name", "bad\nname"] {
            assert!(store.add_group(bad, "").is_err());
        }
        assert!(store.add_group("child", "missing").is_err());
        for (name, group) in [
            ("direct", &parent),
            ("child", &child),
            ("deep", &deep),
            ("elsewhere", &other_child),
        ] {
            store.hosts.push(Host {
                label: name.into(),
                group_id: group.clone(),
                ..Default::default()
            });
        }
        assert_eq!(
            store
                .hosts
                .iter()
                .filter(|h| store.host_in_group(h, &parent))
                .count(),
            3
        );
        assert_eq!(
            store
                .hosts
                .iter()
                .filter(|h| store.host_in_group(h, &child))
                .count(),
            2
        );
        assert_eq!(
            store
                .hosts
                .iter()
                .filter(|h| store.host_in_group(h, ""))
                .count(),
            4
        );
        assert_eq!(store.group_path(&deep), "PortForwarding / 218 / Docker");
        assert_eq!(store.child_groups(&parent).len(), 1);
        let mut host = Host::default();
        store
            .assign_host_group(&mut host, "PortForwarding / 218", None)
            .unwrap();
        assert_eq!(host.group_id, child);
        store.assign_host_group(&mut host, "", None).unwrap();
        assert!(host.group.is_empty() && host.group_id.is_empty());
    }

    #[test]
    fn editing_a_host_group_accepts_free_text_and_empty_input() {
        let mut store = HostStore::default();
        let original_group = store.add_group("Dev machines", "").unwrap();
        let mut h = Host::quick_connect("example.test").unwrap();
        store
            .assign_host_group(&mut h, "Dev machines", None)
            .unwrap();
        let original = h.clone();
        store
            .assign_host_group(&mut h, " Dev ", Some(&original))
            .unwrap();
        assert_ne!(h.group_id, original_group);
        assert_eq!(h.group, "Dev");
        assert_eq!(store.groups.len(), 2);
        store
            .assign_host_group(&mut h, "dev MACHINES", Some(&original))
            .unwrap();
        assert_eq!(h.group_id, original_group);
        assert_eq!(store.groups.len(), 2);
        store
            .assign_host_group(&mut h, "  ", Some(&original))
            .unwrap();
        assert!(h.group_id.is_empty() && h.group.is_empty());
        assert_eq!(store.groups.len(), 2);
    }

    #[test]
    fn empty_groups_and_legacy_labels_survive_reload_without_changing_hosts() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let legacy = r#"{"hosts":[{"label":"one","group":"Production"},{"label":"two","group":"literal/name"}]}"#;
        std::fs::write(&path, legacy).unwrap();
        let mut store = HostStore::load_from(&path).unwrap();
        let original = store.hosts.clone();
        assert_eq!(store.child_groups("").len(), 2);
        assert!(store.groups.iter().all(|g| g.parent_id.is_empty()));
        assert_eq!(store.groups, HostStore::load_from(&path).unwrap().groups);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), legacy);
        let empty = store.add_group("Empty", "").unwrap();
        store.save_to(&path).unwrap();
        let loaded = HostStore::load_from(&path).unwrap();
        assert_eq!(loaded.hosts, original);
        assert!(loaded.group(&empty).is_some());
        assert_eq!(
            loaded.group_path(loaded.host_group_id(&loaded.hosts[1])),
            "literal/name"
        );
        let mut edited = loaded.hosts[1].clone();
        store
            .assign_host_group(&mut edited, "literal/name", Some(&loaded.hosts[1]))
            .unwrap();
        assert_eq!(edited.group_id, loaded.host_group_id(&loaded.hosts[1]));
    }

    #[test]
    fn invalid_group_graphs_never_overwrite_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        std::fs::write(&path, "preserve me").unwrap();
        let mut store = HostStore::default();
        let a = store.add_group("A", "").unwrap();
        let b = store.add_group("B", &a).unwrap();
        store.groups[0].parent_id = b;
        assert!(store.save_to(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "preserve me");
        std::fs::write(&path, serde_json::to_string(&store).unwrap()).unwrap();
        assert!(HostStore::load_from(&path).is_err());
        store.groups[0].parent_id = "missing".into();
        assert!(store.save_to(&path).is_err());
        store.groups[0].parent_id.clear();
        store.hosts.push(Host {
            group_id: "missing".into(),
            ..Default::default()
        });
        assert!(store.save_to(&path).is_err());
    }

    #[test]
    fn legacy_libraries_and_identity_references_round_trip_without_passwords() {
        let mut store: HostStore = serde_json::from_str(
            r#"{"hosts":[{"label":"old","address":"example.org","port":22}],"keys":[]}"#,
        )
        .unwrap();
        assert!(store.identities.is_empty());
        assert!(store.hosts[0].credential_ref().is_empty());
        store.identities.push(Identity {
            id: "opaque-ref".into(),
            label: "Operations".into(),
            username: "deploy".into(),
            ..Default::default()
        });
        store.hosts[0].identity_id = "opaque-ref".into();
        let mut host = store.hosts[0].clone();
        host.resolve_identity(&store).unwrap();
        assert_eq!(host.username, "deploy");
        assert_eq!(host.credential_ref(), "opaque-ref");
        let json = serde_json::to_string(&store).unwrap();
        assert!(!json.contains("password"));
        assert_eq!(
            serde_json::from_str::<HostStore>(&json).unwrap().identities,
            store.identities
        );
        host.identity_id = "missing".into();
        assert!(host.resolve_identity(&store).is_err());
    }

    #[test]
    fn keychain_overrides_only_at_connection_and_preserves_manual_fallbacks() {
        let key = tempfile::NamedTempFile::new().unwrap();
        let manual = Host {
            username: "manual-user".into(),
            credential_id: "manual-secret-ref".into(),
            identity_file: "unused-manual-key".into(),
            identity_id: "identity-ref".into(),
            key_label: "Selected key".into(),
            address: "example.invalid".into(),
            port: 22,
            ..Default::default()
        };
        let store = HostStore {
            keys: vec![KeyFile {
                label: "Selected key".into(),
                path: key.path().to_string_lossy().into_owned(),
                ..Default::default()
            }],
            identities: vec![Identity {
                id: "identity-ref".into(),
                label: "Ops".into(),
                username: "selected-user".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut connection = manual.clone();
        connection.resolve_identity(&store).unwrap();
        connection.validate().unwrap();
        assert_eq!(connection.username, "selected-user");
        assert_eq!(connection.credential_ref(), "identity-ref");
        assert_eq!(connection.identity_file, store.keys[0].path);
        assert_eq!(manual.username, "manual-user");
        assert_eq!(manual.own_credential_ref(), "manual-secret-ref");
        let mut unlinked = manual.clone();
        unlinked.identity_id.clear();
        unlinked.key_label.clear();
        unlinked.resolve_identity(&store).unwrap();
        assert_eq!(unlinked.username, manual.username);
        assert_eq!(unlinked.credential_ref(), manual.credential_ref());
        assert_eq!(unlinked.identity_file, manual.identity_file);
        let mut missing = manual.clone();
        missing.key_label = "deleted".into();
        assert!(missing.resolve_identity(&store).is_err());
        let mut legacy = manual;
        legacy.credential_id = legacy.identity_id.clone();
        assert!(legacy.own_credential_ref().is_empty());
    }

    #[test]
    fn explicit_authentication_ignores_inactive_credentials_and_legacy_still_infers() {
        let key = tempfile::NamedTempFile::new().unwrap();
        let store = HostStore {
            keys: vec![KeyFile {
                label: "saved-key".into(),
                path: key.path().to_string_lossy().into(),
                ..Default::default()
            }],
            identities: vec![Identity {
                id: "identity".into(),
                label: "Ops".into(),
                username: "deploy".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let stale = Host {
            username: "manual".into(),
            identity_id: "identity".into(),
            key_label: "saved-key".into(),
            identity_file: "missing/inactive/key".into(),
            credential_id: "host-password".into(),
            ..Default::default()
        };
        assert_eq!(stale.authentication_mode(), Authentication::Identity);
        for mode in [
            Authentication::Password,
            Authentication::Key,
            Authentication::Identity,
        ] {
            let mut host = stale.clone();
            host.authentication = Some(mode);
            host.resolve_identity(&store).unwrap();
            match mode {
                Authentication::Password => {
                    assert_eq!(host.username, "manual");
                    assert_eq!(host.credential_ref(), "host-password");
                    assert!(
                        host.identity_id.is_empty()
                            && host.identity_file.is_empty()
                            && host.key_label.is_empty()
                    );
                }
                Authentication::Key => {
                    assert_eq!(host.username, "manual");
                    assert_eq!(host.identity_file, store.keys[0].path);
                    assert!(host.identity_id.is_empty() && host.credential_ref().is_empty());
                }
                Authentication::Identity => {
                    assert_eq!(host.username, "deploy");
                    assert_eq!(host.credential_ref(), "identity");
                    assert!(host.identity_file.is_empty() && host.key_label.is_empty());
                }
            }
            let json = serde_json::to_string(&host).unwrap();
            assert_eq!(serde_json::from_str::<Host>(&json).unwrap(), host);
        }
        for mode in [Authentication::Key, Authentication::Identity] {
            let mut missing = Host {
                authentication: Some(mode),
                ..Default::default()
            };
            assert!(missing.resolve_identity(&store).is_err());
        }
        let legacy: Host = serde_json::from_str(r#"{"identity_file":"key.pem"}"#).unwrap();
        assert_eq!(legacy.authentication, None);
        assert_eq!(legacy.authentication_mode(), Authentication::Key);
        assert_eq!(
            Host::default().authentication_mode(),
            Authentication::Password
        );
    }

    #[test]
    fn duplicate_preserves_connection_fields_and_avoids_label_collisions() {
        let original = Host {
            label: "开发".into(),
            address: "192.0.2.1".into(),
            port: 2222,
            username: "alice".into(),
            group: "Production".into(),
            identity_file: "C:/keys/id_ed25519".into(),
            ..Default::default()
        };
        let mut store = HostStore {
            hosts: vec![original.clone()],
            ..Default::default()
        };
        let copy = store.duplicate_host(&original).unwrap();
        assert_eq!(copy.label, "开发-copy");
        let mut expected = original.clone();
        assert_ne!(original.chain_key(), copy.chain_key());
        expected.chain_id = copy.chain_id.clone();
        expected.label = copy.label.clone();
        assert_eq!(copy, expected);
        assert_eq!(
            store.duplicate_host(&original).unwrap().label,
            "开发-copy-2"
        );
        assert_eq!(store.hosts[0], original);
        let path = tempfile::tempdir().unwrap();
        store.save_to(&path.path().join("hosts.json")).unwrap();
        let loaded = HostStore::load_from(&path.path().join("hosts.json")).unwrap();
        assert_eq!(loaded.hosts, store.hosts);
        let mut stale = original;
        stale.port = 22;
        assert!(store.duplicate_host(&stale).is_err());
        assert_eq!(store.hosts.len(), 3);
    }

    #[test]
    fn ssh_addresses() {
        let host = Host::quick_connect("ssh alice@[2001:db8::1]:2200").unwrap();
        assert_eq!(host.endpoint(), "[2001:db8::1]:2200");
        assert_eq!(host.username, "alice");
        assert_eq!(Host::quick_connect("example.org").unwrap().port, 22);
        for bad in [
            "telnet://server",
            "ssh://server",
            "server:0",
            "server:65536",
            "-oProxyCommand=x",
            "server command",
            "[not-ipv6]:22",
            "[2001:db8::1]:bad",
        ] {
            assert!(Host::quick_connect(bad).is_err(), "{}", bad);
        }
    }
    #[test]
    fn library_round_trip_and_corruption() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("hosts.json");
        let mut store = HostStore::load_from(&path).unwrap();
        let mut h = Host::quick_connect("用户@example.org:2222").unwrap();
        h.label = "开发服务器".into();
        h.group = "开发".into();
        store.hosts.push(h);
        store.save_to(&path).unwrap();
        let mut read = HostStore::load_from(&path).unwrap();
        assert_eq!(read.hosts[0].label, "开发服务器");
        read.hosts.push(Host::quick_connect("other").unwrap());
        read.save_to(&path).unwrap();
        assert_eq!(HostStore::load_from(&path).unwrap().hosts.len(), 2);
        std::fs::write(&path, b"broken json").unwrap();
        assert!(HostStore::load_from(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"broken json");
    }
}

#[cfg(test)]
mod terminal_fallback_tests {
    use super::*;
    #[test]
    fn saved_alternatives_resolve_in_order_with_independent_usernames() {
        let key = tempfile::NamedTempFile::new().unwrap();
        let store = HostStore {
            keys: vec![KeyFile {
                label: "ops-key".into(),
                path: key.path().to_string_lossy().into(),
                ..Default::default()
            }],
            identities: vec![Identity {
                id: "ops-id".into(),
                label: "Ops".into(),
                username: "identity-user".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let host = Host {
            label: "Test".into(),
            address: "example.invalid".into(),
            port: 22,
            username: "manual-user".into(),
            key_username: "key-user".into(),
            key_label: "ops-key".into(),
            identity_id: "ops-id".into(),
            credential_id: "manual-secret-reference".into(),
            authentication: Some(Authentication::Password),
            ..Default::default()
        };
        let original = host.clone();
        let attempts = host.terminal_authentication(&store);
        assert_eq!(
            attempts.iter().map(|(mode, _)| *mode).collect::<Vec<_>>(),
            vec![
                Authentication::Key,
                Authentication::Identity,
                Authentication::Password
            ]
        );
        assert_eq!(attempts[0].1.as_ref().unwrap().username, "key-user");
        assert_eq!(attempts[1].1.as_ref().unwrap().username, "identity-user");
        assert_eq!(attempts[2].1.as_ref().unwrap().username, "manual-user");
        assert!(attempts[0].1.as_ref().unwrap().credential_ref().is_empty());
        assert_eq!(attempts[1].1.as_ref().unwrap().credential_ref(), "ops-id");
        assert_eq!(
            attempts[2].1.as_ref().unwrap().credential_ref(),
            "manual-secret-reference"
        );
        assert_eq!(host, original);
        let missing = host.terminal_authentication(&HostStore::default());
        assert!(missing[0].1.is_err() && missing[1].1.is_err() && missing[2].1.is_ok());
    }
    #[test]
    fn successful_method_only_replaces_its_own_fields() {
        let base = Host {
            label: "209".into(),
            address: "example.invalid".into(),
            port: 22,
            username: "manual".into(),
            key_username: "key-user".into(),
            key_label: "old-key".into(),
            identity_id: "old-identity".into(),
            credential_id: "old-password".into(),
            ..Default::default()
        };
        let replacement = Host {
            username: "new-user".into(),
            key_username: "new-key-user".into(),
            identity_file: "new-path".into(),
            identity_id: "new-identity".into(),
            credential_id: "new-password".into(),
            ..Default::default()
        };
        let mut host = base.clone();
        host.apply_authentication(&replacement, Authentication::Key);
        assert_eq!(
            (&host.username, &host.credential_id, &host.identity_id),
            (&base.username, &base.credential_id, &base.identity_id)
        );
        assert_eq!(host.identity_file, "new-path");
        assert_eq!(host.key_username, "new-key-user");
        assert!(host.key_label.is_empty());
        let mut host = base.clone();
        host.apply_authentication(&replacement, Authentication::Identity);
        assert_eq!(
            (
                &host.username,
                &host.credential_id,
                &host.key_label,
                &host.key_username
            ),
            (
                &base.username,
                &base.credential_id,
                &base.key_label,
                &base.key_username
            )
        );
        assert_eq!(host.identity_id, "new-identity");
        let mut host = base.clone();
        host.apply_authentication(&replacement, Authentication::Password);
        assert_eq!(
            (&host.key_label, &host.key_username, &host.identity_id),
            (&base.key_label, &base.key_username, &base.identity_id)
        );
        assert_eq!(host.username, "new-user");
        assert_eq!(host.credential_id, "new-password");
    }
    #[test]
    fn legacy_identity_reference_is_never_retried_as_manual_password() {
        let host = Host {
            identity_id: "shared-identity".into(),
            credential_id: "shared-identity".into(),
            ..Default::default()
        };
        let attempts = host.terminal_authentication(&HostStore::default());
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].0, Authentication::Identity);
    }
}
