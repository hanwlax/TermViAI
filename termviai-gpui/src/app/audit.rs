//! Native renderer inspection with synthetic, disconnected data. Never compiled into normal builds.
use super::*;
use image::{RgbaImage, imageops};
use std::sync::atomic::Ordering;
use termviai_gpui::terminal_notifications::{Notice, NoticeSource};
const SPEC: &str = include_str!("../../../docs/termviai/ux-v1/coverage.json");
const GROUPS: [&str; 16] = [
    "Operations",
    "ML training",
    "Sandbox",
    "Platform",
    "Staging",
    "Observability",
    "East cluster",
    "West cluster",
    "Databases",
    "Release",
    "Automation",
    "API gateways",
    "Build agents",
    "Research",
    "Archived",
    "Local tools",
];

fn data() -> HostStore {
    let mut store = HostStore::default();
    for name in ["Production", "Compute", "Development", "East"] {
        store.groups.push(HostGroup {
            id: name.into(),
            name: name.into(),
            parent_id: if name == "East" { "Production" } else { "" }.into(),
        });
    }
    for (label, user, address, group) in [
        ("atlas-api", "ops", "10.24.8.12", "Production"),
        ("boreal-db", "dba", "10.24.8.24", "Production"),
        ("orion-npu-01", "ml", "10.32.0.41", "Compute"),
        ("orion-npu-02", "ml", "10.32.0.42", "Compute"),
        ("edge-proxy", "ops", "10.24.8.30", "East"),
        ("studio-dev", "dev", "192.0.2.18", "Development"),
        ("jump-east", "ops", "192.0.2.44", "East"),
        ("build-runner", "ci", "10.12.3.10", "Development"),
        ("metrics", "ops", "10.24.8.19", "Production"),
    ] {
        let mode = match label {
            "studio-dev" => Authentication::Password,
            "build-runner" | "orion-npu-01" => Authentication::Identity,
            _ => Authentication::Key,
        };
        store.hosts.push(Host {
            label: label.into(),
            address: address.into(),
            port: 22,
            username: user.into(),
            group_id: group.into(),
            chain_id: label.into(),
            authentication: Some(mode),
            key_label: if mode == Authentication::Key {
                "Platform SSH"
            } else {
                ""
            }
            .into(),
            identity_id: if mode == Authentication::Identity {
                "Training"
            } else {
                ""
            }
            .into(),
            ..Default::default()
        });
    }
    store.hosts[1].chain = vec![store.hosts[6].chain_key()];
    for (label, path) in [
        ("Platform SSH", "~/.ssh/id_ed25519"),
        ("Build agent", "~/.ssh/build_ed25519"),
    ] {
        store.keys.push(KeyFile {
            label: label.into(),
            path: path.into(),
            ..Default::default()
        });
    }
    for (label, user) in [("Operations", "ops"), ("Training", "ml")] {
        store.identities.push(Identity {
            id: label.into(),
            label: label.into(),
            username: user.into(),
            ..Default::default()
        });
    }
    store
}
fn sample_transcript(index: Option<usize>, label: &str) -> String {
    let prompt = format!("\x1b[36mops@{label}\x1b[0m \x1b[35m~/api\x1b[0m $ ");
    let lines = match index {
        None => "pwd\r\n/Users/developer/workspace\r\n",
        Some(1) => {
            "df -h\r\nFilesystem    Size   Used   Avail  Use%  Mounted\r\n/dev/nvme0    240G    82G    158G   35%  /\r\n/dev/nvme1    1.8T   820G    980G   46%  /data\r\n"
        }
        Some(2) => "",
        Some(4) => "uptime\r\n 10:24:18 up 22 days, 3 users, load average: 0.6\r\n",
        _ => {
            "systemctl status api\r\n\x1b[32m●\x1b[0m api.service - Atlas API\r\n    Loaded: loaded (/etc/systemd/system/api.service)\r\n    Active: \x1b[32mactive (running)\x1b[0m since Mon 09:41 UTC\r\n  Main PID: 2471 (api)\r\n     Tasks: 12\r\n    Memory: 121.8M\r\n    CGroup: /system.slice/api.service\r\n            └─2471 /opt/atlas/bin/api\r\n\r\n"
        }
    };
    let mut content = if index == Some(2) {
        "ml@orion-npu-01:~$ ".to_string()
    } else {
        format!("{prompt}{lines}\r\n{prompt}")
    };
    if index == Some(0) {
        content.push_str("tail -n 6 api.log\r\n\r\n");
        for (j, msg) in [
            "Listening on :8080",
            "GET /health 200",
            "Worker ready",
            "GET /api/users 200",
            "GET /health 200",
            "Completed in 4 ms",
        ]
        .iter()
        .enumerate()
        {
            content += &format!("10:24:1{j}  \x1b[36mINFO\x1b[0m  {msg}\r\n");
        }
        content += &format!("\r\n{prompt}");
    }

    content
}

impl AppView {
    pub(super) fn start_audit(
        &mut self,
        dir: std::path::PathBuf,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let app = cx.entity();
        self.settings.npu_monitor_enabled = true;
        self.monitor.interval = 5;
        self.store = data();
        let ids = [Some(0), Some(1), Some(4), None, Some(0), Some(2), Some(3)].map(|index| {
            let id = self.id();
            let mut h = index.map(|i| self.store.hosts[i].clone());
            if index == Some(0) && self.panes.len() == 4 {
                let dest = h.as_mut().unwrap();
                dest.chain_id = "audit-jump".into();
                dest.chain = vec![self.store.hosts[6].chain_key()];
            }
            let label = h.as_ref().map_or("local", |h| &h.label);
            let content = sample_transcript(index, label);
            self.install_pane(id, h, Intent::Offline(None, "Visual fixture"), w, cx);
            let mut st = self.panes[&id].session.state.lock().unwrap();
            st.term.advance_bytes(content.as_bytes());
            id
        });
        w.defer(cx, move |w, cx| {
            let spec: serde_json::Value = serde_json::from_str(SPEC).unwrap();
            let list = spec["scenes"].as_array().unwrap();
            let only = std::env::var("UX_ONLY").ok();
            let mut sheet = RgbaImage::new(4 * 324, 3 * 209);
            for (n, row) in list.iter().enumerate() {
                let id = row["id"].as_str().unwrap();
                if only
                    .as_ref()
                    .is_some_and(|l| !l.split(',').any(|k| k == id))
                {
                    continue;
                }
                eprintln!("{} {}", n + 1, id);
                app.update(cx, |s, cx| s.show_scene(id, ids, w, cx));
                w.refresh();
                w.draw(cx).clear();
                let (frame, mut meta) = w.visual_test_frame(cx);
                if matches!(id, "edit" | "useid" | "inspector") {
                    app.update(cx, |s, cx| {
                        if id == "inspector" {
                            s.expanded_process = Some((0, 8112));
                            cx.notify();
                            return;
                        }
                        let f = s.drawer.as_mut().unwrap();
                        f.keychain = true;
                        f.credentials_expanded = true;
                        cx.notify();
                    });
                    w.refresh();
                    let (_, expanded) = w.visual_test_frame(cx);
                    meta["expanded"] = expanded["text"].clone();
                }
                let logical = imageops::thumbnail(&frame, 1280, 820);
                logical.save(dir.join(format!("{id}.png"))).unwrap();
                std::fs::write(
                    dir.join(format!("{id}.json")),
                    serde_json::to_vec(&meta).unwrap(),
                )
                .unwrap();
                if only.is_none() {
                    let preview = imageops::thumbnail(&logical, 320, 205);
                    imageops::replace(
                        &mut sheet,
                        &preview,
                        (n % 4 * 324) as i64,
                        (n % 12 / 4 * 209) as i64,
                    );
                    if n % 12 == 11 || n + 1 == list.len() {
                        sheet
                            .save(dir.join(format!("sheet-{}.png", n / 12)))
                            .unwrap();
                        sheet.fill(0);
                    }
                }
            }
            cx.quit();
        });
    }
    fn show_scene(
        &mut self,
        id: &str,
        [a, b, c, l, r, m, k]: [usize; 7],
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.store = data();
        let hosts = self.store.hosts.clone();
        let host = hosts[0].clone();
        let group = self.store.groups[0].clone();
        let key = self.store.keys[0].clone();
        let identity = self.store.identities[0].clone();
        self.known_hosts = Ok([0, 1, 4, 2, 3, 5]
            .into_iter()
            .map(|index| &hosts[index])
            .map(|h| {
                (
                    format!("{}:22", h.address),
                    "SHA256:X6vbT7Jx7rpshWCds3Hqy2IXNy9FSyNg8ZCzA9x76GA".into(),
                )
            })
            .collect());
        self.workspaces = WorkspaceStore::default();
        self.workspaces.recent = hosts
            .iter()
            .take(3)
            .map(|h| RecentConnection {
                host: h.clone(),
                last_connected_ms: 0,
            })
            .collect();
        for (j, name) in ["Production watch", "Training nodes", "API & logs"]
            .iter()
            .enumerate()
        {
            let pane = |i: usize| SavedLayout::Pane {
                host: hosts[i].clone(),
            };
            self.workspaces.saved.push(SavedWorkspace {
                id: name.to_string(),
                name: name.to_string(),
                updated_at_ms: 0,
                layout: SavedLayout::Split {
                    axis: SplitAxis::Horizontal,
                    first_percent: 52,
                    first: Box::new(pane(j)),
                    second: Box::new(if j == 1 {
                        pane(j + 1)
                    } else {
                        SavedLayout::Split {
                            axis: SplitAxis::Vertical,
                            first_percent: 50,
                            first: Box::new(pane(j + 1)),
                            second: Box::new(pane(8)),
                        }
                    }),
                },
            });
            let group_pane = |i: usize| SavedLayout::Pane {
                host: SavedGroupPane {
                    host: Some(hosts[i].clone()),
                    broadcast_member: false,
                    focused: false,
                },
            };
            let name = ["Platform ops", "Model training", "Development"][j];
            self.workspaces.tab_groups.push(SavedTabGroup {
                id: name.into(),
                name: name.into(),
                tabs: (0..[3, 2, 4][j])
                    .map(|i| SavedGroupTab {
                        name: hosts[i].label.clone(),
                        custom_name: false,
                        layout: if i < 2 && j != 2 {
                            SavedLayout::Split {
                                axis: SplitAxis::Horizontal,
                                first_percent: 50,
                                first: Box::new(group_pane(i)),
                                second: Box::new(if j == 1 {
                                    SavedLayout::Split {
                                        axis: SplitAxis::Vertical,
                                        first_percent: 50,
                                        first: Box::new(group_pane(i + 1)),
                                        second: Box::new(group_pane(i + 2)),
                                    }
                                } else {
                                    group_pane(i + 1)
                                }),
                            }
                        } else {
                            SavedLayout::Pane {
                                host: SavedGroupPane {
                                    host: Some(hosts[i].clone()),
                                    broadcast_member: false,
                                    focused: false,
                                },
                            }
                        },
                        workspace_id: None,
                    })
                    .collect(),
                new_tab_open: false,
                active_tab: None,
            });
        }
        let workspace = self.workspaces.saved[0].clone();
        let template = self.workspaces.tab_groups[0].clone();
        self.tab_groups = GROUPS
            .iter()
            .take(match id {
                "first" => 1,
                "manygroups" => 16,
                _ => 3,
            })
            .enumerate()
            .map(|(j, name)| tabs::TabGroup {
                name: if id == "first" {
                    "Group 1".into()
                } else {
                    name.to_string()
                },
                saved_id: None,
                number: j + 1,
                last_page: None,
                new_tab_open: false,
            })
            .collect();
        self.tabs.clear();
        self.active_tab_group = 0;
        self.drawer = None;
        self.confirm = None;
        self.closing.clear();
        self.toast = None;
        self.drop_target = None;
        self.tab_picker = false;
        self.palette = None;
        self.menu = None;
        self.group.clear();
        self.host_selection.clear();
        self.preview_fixture = id == "preview";
        self.monitor_reason = None;
        self.monitor_detail = None;
        self.expanded_process = None;
        self.monitor_terminals.clear();
        self.monitor_active_terminal = None;
        self.forward_detail = None;
        self.forwarding_error.clear();
        self.settings.monitor_view_mode = MonitorViewMode::Grid;
        self.new_tab_search.update(cx, |i, cx| {
            i.set_value(if id == "none" { "studio-x" } else { "" }, w, cx)
        });
        self.focus.focus(w);
        for (&pid, p) in &mut self.panes {
            let phase = if pid == r {
                match id {
                    "trust" | "changed" => Phase::Verify,
                    "auth" => Phase::Waiting,
                    "challenge" => Phase::Challenge,
                    "failed" | "offline" | "busy" => Phase::Failed,
                    "connecting" => Phase::Trying,
                    _ => Phase::Connected,
                }
            } else if pid == a && id == "blocked" {
                Phase::Closed
            } else {
                Phase::Connected
            };
            let session = &p.session;
            p.form = None;
            p.error.clear();
            p.show_auth_logs = id == "failed";
            session.auth.update(phase, String::new());
            let mut v = session.auth.view();
            v.hop = session.route.len().saturating_sub(1);
            v.logs = vec![
                "Connecting to atlas-api:22".into(),
                "Key exchange completed".into(),
                "Requesting public key authentication".into(),
            ];
            v.host_key_changed = id == "changed";
            v.error = match phase {
                Phase::Verify => "ED25519\nSHA256:X6vbT7Jx7rpshWCds3Hqy2IXNy9FSyNg8ZCzA9x76GA",
                Phase::Failed => "Permission denied (publickey,password).",
                _ => "",
            }
            .into();
            if pid == r && id == "auth" {
                v.error = "Permission denied.".into();
            }
            v.retry_hop = id == "failed";
            v.prompts = vec![("Verification code".into(), false)];
            *session.preview.lock().unwrap() = Some(v);
            session.remote.fixture(
                (pid == a
                    && matches!(
                        id,
                        "persist"
                            | "blocked"
                            | "endremote"
                            | "remote"
                            | "panemenu"
                            | "waiting"
                            | "closegroup"
                    ))
                    || (pid == r && matches!(id, "busy" | "offline")),
            );
            session
                .remote
                .busy
                .store(pid == r && id == "busy", Ordering::Relaxed);
            let mut st = session.state.lock().unwrap();
            st.connected = phase == Phase::Connected;
            st.ended = matches!(phase, Phase::Failed | Phase::Closed);
            st.bytes = if st.connected || matches!(id, "blocked") {
                100
            } else {
                0
            };
            st.notifications.clear();
            drop(st);
            p.notices.update(cx, |n, cx| n.reset_fixture(cx));
        }
        self.panes[&a].view.update(cx, |v, cx| v.close_find(w, cx));
        self.open_panes_tab(vec![a, b, c], cx);
        let t = &mut self.tabs[0];
        t.name = "Production watch".into();
        t.layout = Layout::Pane(a);
        t.layout.dock(b, a, Side::Right);
        t.layout.dock(c, b, Side::Bottom);
        if let Layout::Split { ratio, second, .. } = &mut t.layout {
            *ratio = 0.522;
            if let Layout::Split { ratio, .. } = second.as_mut() {
                *ratio = 0.496;
            }
        }
        let tab = t.id;
        self.open_panes_tab(vec![l], cx);
        let local = self.tabs[1].id;
        let ssh = matches!(
            id,
            "ssh"
                | "connecting"
                | "trust"
                | "changed"
                | "auth"
                | "challenge"
                | "failed"
                | "offline"
                | "busy"
        );
        if ssh {
            self.open_panes_tab(vec![r], cx);
        }
        let remote = self.tabs.last().unwrap().id;
        self.set_new_tab_open(!ssh);
        if id == "first" {
            self.tabs.clear();
            self.workspaces = WorkspaceStore::default();
            self.store = HostStore::default();
        } else {
            self.active_tab_group = 1;
            self.open_panes_tab(vec![m], cx);
            self.open_panes_tab(vec![k], cx);
            self.active_tab_group = 0;
        }
        self.focused = Some(if ssh {
            r
        } else if id == "local" {
            l
        } else {
            a
        });
        self.page = match id {
            "home" | "first" | "none" | "recovery" | "background" | "savedmenu"
            | "templatemenu" | "workname" => Page::NewTab,
            "blank" => {
                self.active_tab_group = 2;
                Page::EmptyTabGroup
            }
            "hosts" | "password" | "useid" | "multi" | "folder" | "ha" | "hm" | "gm"
            | "newhost" | "edit" | "invalid" | "chain" | "hop" | "addgroup" | "existing"
            | "delhost" | "delgroup" | "nohosts" => Page::Hosts,
            "keys" | "onlykeys" | "onlyids" | "ka" | "key" | "identity" | "delkey" | "delid"
            | "nokeys" => Page::Keychain,
            "known" | "noknown" | "knownerr" => Page::KnownHosts,
            "monitor" | "stale" | "table" | "inspector" | "preview" | "quick" | "mm"
            | "interval" | "mg" | "sort" | "addmon" | "replace" | "problem" | "paused"
            | "loading" | "nodevice" | "stop" | "remove" | "nomon" => Page::Monitor,
            "ports" | "fm" | "service" | "editservice" | "detail" | "delservice" | "lock"
            | "noports" => Page::Forwarding,
            "local" => Page::Terminal(local),
            _ if ssh => Page::Terminal(remote),
            _ => Page::Terminal(tab),
        };
        if self.page == Page::NewTab {
            self.new_tab_search.focus_handle(cx).focus(w);
        }

        self.monitor.entries.clear();
        let process = monitor::Process {
            npu: 0,
            die: 0,
            pid: 8112,
            name: "python".into(),
            memory_mb: Some(38912.),
            token: "sample".into(),
            command: "python train.py --model orion".into(),
            cwd: "/srv/models/orion".into(),
            owner: "ml".into(),
            controllable: true,
        };
        if self.page == Page::Monitor && id != "nomon" {
            for h in &hosts[2..4] {
                self.monitor.add(h.clone());
                let e = self.monitor.entries.last_mut().unwrap();
                e.paused = id == "paused";
                if !matches!(id, "loading" | "problem") {
                    e.updated = Some(
                        Instant::now() - Duration::from_secs(if id == "stale" { 120 } else { 1 }),
                    );
                    let dies = [78., 54., 64., 43., 89., 67., 23., 50.]
                        .into_iter()
                        .enumerate()
                        .map(|(j, v)| monitor::Die {
                            npu: j as u32,
                            die: 0,
                            used_mb: Some(v * 655.36),
                            total_mb: Some(65536.),
                            core: Some([54., 76., 88., 24., 30., 54., 6., 12.][j]),
                        })
                        .collect();
                    e.snapshot = Some(monitor::Snapshot {
                        dies: if id == "nodevice" { vec![] } else { dies },
                        processes: if id == "nodevice" {
                            vec![]
                        } else {
                            vec![
                                process.clone(),
                                monitor::Process {
                                    pid: 8429,
                                    command: "python eval.py --model orion".into(),
                                    memory_mb: Some(12288.),
                                    ..process.clone()
                                },
                            ]
                        },
                        processes_available: true,
                        stop_reason: String::new(),
                    });
                }
                if id == "problem" {
                    e.updated = Some(Instant::now() - Duration::from_secs(18));
                    e.error = "Connection timed out".into();
                }
            }
        }
        self.forwarding = vec![];
        for (i, name) in ["API preview", "Model lab", "Metrics relay", "Dev server"]
            .iter()
            .enumerate()
        {
            let mut rule = forwarding::Rule::new(hosts[[0, 2, 8, 5][i]].clone());
            rule.name = name.to_string();
            rule.local_port = [3000, 8888, 9090, 5173][i];
            rule.remote_port = [8080, 8888, 9090, 4000][i];
            self.forwarding.push(forwarding::View {
                rule,
                state: [
                    forwarding::State::Running,
                    forwarding::State::Attention,
                    forwarding::State::Running,
                    forwarding::State::Stopped,
                ][i]
                    .clone(),
                error: if i == 1 { "Connection timed out" } else { "" }.into(),
                last_failure: String::new(),
                attempt: 0,
                last_attempt: Some(std::time::SystemTime::now() - Duration::from_secs(18)),
                retry_at: None,
                service: None,
                inspection: None,
                busy: false,
            });
        }
        let rule = self.forwarding[1].rule.clone();
        let menu = |kind, x: f32, y: f32| Some((kind, point(px(x), px(y))));
        self.menu = match id {
            "tabmenu" => menu(MenuKind::Tab(tab), 320., 44.),
            "groupmenu" => menu(MenuKind::TabGroup(0), 65., 130.),
            "savedmenu" => menu(MenuKind::Saved(workspace.clone()), 448., 440.),
            "templatemenu" => menu(MenuKind::SavedGroup(template), 448., 286.),
            "panemenu" => menu(MenuKind::Pane(tab, a), 525., 90.),
            "remote" => menu(MenuKind::Remote(a), 525., 90.),
            "ha" => menu(MenuKind::AddHost(String::new()), 1004., 96.),
            "hm" => menu(MenuKind::Host(host.clone()), 435., 260.),
            "gm" => menu(MenuKind::Group(group.clone()), 384., 225.),
            "ka" => menu(MenuKind::AddCredential, 1004., 96.),
            "mm" => menu(MenuKind::Monitor(0), 976., 292.),
            "mg" => menu(MenuKind::MonitorGroup, 320., 168.),
            "interval" => menu(MenuKind::MonitorInterval, 835., 118.),
            "sort" => menu(MenuKind::MonitorSort, 448., 168.),
            "fm" => menu(MenuKind::Forward(rule.id.clone()), 963., 248.),
            _ => None,
        };
        match id {
            "palette" => self.open_palette(w, cx),
            "tablist" => {
                for i in 0..9 {
                    self.open_panes_tab(vec![r], cx);
                    self.tabs.last_mut().unwrap().name = [
                        "Training nodes",
                        "API & logs",
                        "Build runner",
                        "Metrics",
                        "Jump east",
                        "Atlas",
                        "Proxy",
                        "Studio",
                        "Boreal",
                    ][i]
                        .into();
                }
                self.page = Page::Terminal(tab);
                self.toggle_tab_picker(w, cx)
            }
            "name" => self.open_form(FormKind::Rename(tab), w, cx),
            "groupname" => self.open_form(FormKind::RenameTabGroup(0), w, cx),
            "workname" => self.open_form(FormKind::RenameWorkspace(workspace), w, cx),
            "recovery" => {
                self.toast = Some((
                    0,
                    "Session restore disabled. Previous file preserved · Invalid split ratio."
                        .into(),
                    IconName::TriangleAlert,
                ))
            }
            "broadcast" => {
                self.tabs[0].tray = true;
                self.broadcast_all(tab, cx);
                self.member(tab, c, cx);
            }
            "zoom" => self.tabs[0].zoom = Some(a),
            "drag" => self.drop_target = Some((tab, c, Side::Right)),
            "find" => self.panes[&a]
                .view
                .update(cx, |v, cx| v.fixture_find(w, cx)),
            "message" | "error" => {
                let p = self.panes.get_mut(&a).unwrap();
                p.error = "Connected; authentication not saved: The saved host has changed.".into();
                p.session.state.lock().unwrap().notifications.push(Notice {
                    id: 0,
                    source: NoticeSource::Broadcast {
                        sender: "ops".into(),
                        tty: "pts/1".into(),
                        date: "10:24".into(),
                        original: String::new(),
                    },
                    wire: vec![],
                    body: "Maintenance begins at 11:00 UTC.".into(),
                });
                p.notices.update(cx, |v, cx| {
                    v.appearance(self.theme, p.error.clone(), true, cx);
                    v.open_details(id == "error", w, cx)
                });
            }
            "auth" => {
                self.prepare_auth(w, cx);
                if let Some(f) = self.panes.get_mut(&r).unwrap().form.as_mut() {
                    f.mode = Authentication::Password;
                }
            }
            "background" => self.request_close(Scope::Tab(local), w, cx),
            "closegroup" => self.request_close(Scope::Group(1), w, cx),
            "closepane" => self.request_close(Scope::Pane(b), w, cx),
            "persist" | "blocked" | "waiting" => {
                self.request_close(Scope::Tab(tab), w, cx);
                if id == "waiting"
                    && let Some(Confirm::Close(plan)) = self.confirm.take()
                {
                    self.show_close_progress = true;
                    self.closing.push((plan, Instant::now()));
                }
            }
            "endremote" => {
                self.confirm = Some(Confirm::EndRemote(a, self.panes[&a].session.clone()))
            }
            "quit" => self.confirm = Some(Confirm::Quit),
            "folder" | "gm" => self.group = group.id.clone(),
            "multi" => {
                for h in &hosts[..2] {
                    self.host_selection.toggle(h.clone())
                }
            }
            "newhost" | "edit" | "password" | "useid" | "invalid" | "chain" | "hop" => {
                let mut edited = host;
                edited.chain = vec![hosts[6].chain_key()];
                self.open_form(FormKind::Host((id != "newhost").then_some(edited)), w, cx);
                let f = self.drawer.as_mut().unwrap();
                if matches!(id, "newhost" | "edit" | "invalid") {
                    f.mode = Authentication::Key;
                    f.keychain = false;
                }
                if id == "password" {
                    f.mode = Authentication::Password;
                }
                if id == "useid" {
                    f.mode = Authentication::Identity;
                    f.identity = "Operations".into();
                }
                if id == "invalid" {
                    f.field_errors
                        .insert("port", "Enter a port from 1 to 65535.".into());
                    f.fields["port"].update(cx, |i, cx| i.set_value("99999", w, cx));
                }
                if matches!(id, "chain" | "hop") {
                    f.chain_editor = Some(chaining::ChainEditor {
                        chain: vec![hosts[6].chain_key()],
                        picks: (id == "hop").then(|| vec![hosts[4].chain_key()]),
                        legacy: String::new(),
                    });
                }
            }
            "addgroup" => self.open_form(FormKind::Group(String::new()), w, cx),
            "existing" => {
                self.open_form(FormKind::Existing(group.id), w, cx);
                self.drawer.as_mut().unwrap().selected = vec![hosts[2].clone()];
            }
            "delhost" => self.confirm = Some(Confirm::Host(host)),
            "delgroup" => self.confirm = Some(Confirm::Group(group)),
            "nohosts" => self.store = HostStore::default(),
            "key" | "delkey" => {
                self.open_form(FormKind::Key(Some(key.clone())), w, cx);
                if id == "delkey" {
                    self.confirm = Some(Confirm::Key(key));
                }
            }
            "identity" | "delid" => {
                self.open_form(FormKind::Identity(Some(identity.clone())), w, cx);
                if id == "delid" {
                    self.confirm = Some(Confirm::Identity(identity));
                }
            }
            "nokeys" => {
                self.store.keys.clear();
                self.store.identities.clear();
            }
            "onlykeys" => self.store.identities.clear(),
            "onlyids" => self.store.keys.clear(),
            "noknown" => self.known_hosts = Ok(Default::default()),
            "knownerr" => self.known_hosts = Err("Cannot read known_hosts".into()),
            "table" => self.settings.monitor_view_mode = MonitorViewMode::Table,
            "inspector" | "stop" => {
                self.monitor_detail = Some((0, Some(0), None));

                if id == "stop" {
                    self.confirm = Some(Confirm::Stop(
                        0,
                        self.monitor.entries[0]
                            .snapshot
                            .as_ref()
                            .unwrap()
                            .processes(Some(0), None),
                    ));
                }
            }
            "quick" => {
                self.monitor_terminals.push(m);
                self.monitor_active_terminal = Some(m);
            }
            "addmon" | "replace" => {
                self.open_form(
                    if id == "replace" {
                        FormKind::MonitorReplace(hosts[2].clone())
                    } else {
                        FormKind::Monitor
                    },
                    w,
                    cx,
                );
                self.drawer.as_mut().unwrap().selected = vec![hosts[0].clone()];
            }
            "problem" => self.monitor_reason = Some(0),
            "remove" => self.confirm = Some(Confirm::RemoveMonitor(0)),
            "service" => {
                self.open_form(FormKind::Forward(None), w, cx);
                self.drawer.as_mut().unwrap().selected = vec![hosts[0].clone()];
            }
            "editservice" => self.open_form(FormKind::Forward(Some(rule)), w, cx),
            "detail" => self.forward_detail = Some(rule.id),
            "delservice" => self.confirm = Some(Confirm::Forward(rule.id)),
            "lock" => self.forwarding_error = "Another instance is managing these services.".into(),
            "noports" => self.forwarding.clear(),
            "settings" | "shortcuts" | "record" | "conflict" => {
                self.open_form(FormKind::Settings, w, cx);
                if id != "settings" {
                    self.open_shortcuts(w, cx);
                    if id != "shortcuts" {
                        self.drawer
                            .as_mut()
                            .unwrap()
                            .shortcut_editor
                            .as_mut()
                            .unwrap()
                            .fixture(id == "conflict");
                    }
                }
            }
            _ => {}
        }
        cx.notify();
    }
}
