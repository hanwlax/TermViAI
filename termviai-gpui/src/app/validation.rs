//! Opt-in native UI inspection, only permitted in an explicitly marked isolated data directory.
use super::*;
impl AppView {
    pub fn validation_scene(&mut self, scene: &str, w: &mut Window, cx: &mut Context<Self>) {
        let dir = HostStore::path().parent().unwrap().to_path_buf();
        assert!(
            dir.join(".gpui-validation").is_file(),
            "Validation requires a marked isolated data directory"
        );
        #[cfg(all(feature = "ux-audit", target_os = "macos"))]
        if scene == "ux-audit" {
            self.start_audit(dir, w, cx);
            return;
        }
        if scene == "close-background-tab" {
            let app = cx.entity();
            w.defer(cx, move |w, cx| {
                app.update(cx, |s, cx| s.connect(None, w, cx));
                w.draw(cx).clear();
                app.update(cx, |s, cx| s.open_new_tab(w, cx));
                w.draw(cx).clear();
                app.update(cx, |s, cx| s.request_close(Scope::Tab(s.tabs[0].id), w, cx));
                // Render before accepting. Building the confirmation buttons used
                // to trip GPUI's duplicate hover-style assertion in debug builds.
                w.draw(cx).clear();
                app.update(cx, |s, cx| {
                    assert!(matches!(s.confirm, Some(Confirm::Close(_))));
                    assert!(s.page == Page::NewTab && s.tabs.len() == 1);
                    s.confirm_action(w, cx);
                });
                w.draw(cx).clear();
                let s = app.read(cx);
                assert!(s.tabs.is_empty() && s.panes.is_empty() && s.confirm.is_none());
                assert!(s.page == Page::NewTab && s.new_tab_open());
                assert!(s.new_tab_search.focus_handle(cx).is_focused(w));
                assert!(s.focused.is_none(), "closed pane still marked focused");
                std::fs::write(dir.join("close-background-tab.ok"), b"ok").unwrap();
                cx.quit();
            });
            return;
        }
        self.store = HostStore::default();
        self.store.groups.push(HostGroup {
            id: "development".into(),
            name: "Development".into(),
            parent_id: String::new(),
        });
        self.store.groups.push(HostGroup {
            id: "compute".into(),
            name: "Compute".into(),
            parent_id: "development".into(),
        });
        for (i, label) in ["Build server", "Compute 01", "Compute 02", "Staging"]
            .iter()
            .enumerate()
        {
            self.store.hosts.push(Host {
                label: label.to_string(),
                address: format!("192.0.2.{}", i + 1),
                port: 22,
                username: "developer".into(),
                group_id: if i == 3 {
                    String::new()
                } else {
                    "compute".into()
                },
                ..Host::default()
            });
        }
        self.store.keys.push(KeyFile {
            label: "Development key".into(),
            path: "C:\\Keys\\development_ed25519".into(),
            ..KeyFile::default()
        });
        self.store.identities.push(Identity {
            id: "validation-no-secret".into(),
            label: "Developer".into(),
            username: "developer".into(),
            ..Default::default()
        });
        match scene {
            "shortcuts" => {
                self.open_form(FormKind::Settings, w, cx);
                self.open_shortcuts(w, cx);
            }
            "ux-smoke" | "ux-compact" => {
                let compact = scene == "ux-compact";
                let app = cx.entity();
                w.defer(cx, move |w, cx| {
                    // Exercise real layouts and GPUI event registrations without saving
                    // credentials, starting a remote connection or acting on a process.
                    macro_rules! frame {
                        ($change:expr) => {{
                            app.update(cx, $change);
                            w.refresh();
                            w.draw(cx).clear();
                        }};
                    }
                    frame!(|s, cx| {
                        s.settings.npu_monitor_enabled = true;
                        s.validation_scene("new-tab", w, cx);
                        s.workspaces.tab_groups.push(SavedTabGroup {
                            id: "ops".into(),
                            name: "Operations".into(),
                            tabs: vec![],
                            active_tab: None,
                            new_tab_open: true,
                        });
                    });
                    let current = app.read(cx);
                    let content = current.scrollers["new-tab-page"].bounds();
                    assert_eq!(content.left(), px(style::SIDEBAR));
                    assert!(content.top() >= px(style::BAR + 100.));
                    assert!(current.scrollers["tab-groups"].bounds().size.height > px(70.));
                    let host = current.store.hosts[0].clone();
                    let group = app.read(cx).store.groups[0].clone();
                    let key = app.read(cx).store.keys[0].clone();
                    let identity = app.read(cx).store.identities[0].clone();
                    let workspace = app.read(cx).workspaces.saved[0].clone();
                    let template = app.read(cx).workspaces.tab_groups[0].clone();
                    for theme in Theme::ALL {
                        frame!(|s, cx| {
                            s.apply_theme(theme, w, cx);
                            s.page = Page::NewTab;
                        });
                        for page in [
                            Page::EmptyTabGroup,
                            Page::Hosts,
                            Page::KnownHosts,
                            Page::Keychain,
                            Page::Forwarding,
                            Page::Monitor,
                        ] {
                            frame!(|s, _| s.page = page);
                        }
                    }
                    frame!(|s, _| {
                        s.page = Page::Hosts;
                        s.group = group.id.clone();
                    });
                    frame!(|s, _| {
                        s.group.clear();
                        s.page = Page::Keychain;
                        s.store.identities.clear();
                    });
                    frame!(|s, _| {
                        s.store.keys.clear();
                    });
                    assert_eq!(
                        app.read(cx).scrollers["keychain-page"].max_offset().height,
                        px(0.)
                    );
                    frame!(|s, _| s.store.identities.push(identity.clone()));
                    frame!(|s, _| s.store.keys.push(key.clone()));
                    let rule = forwarding::Rule {
                        name: "Development".into(),
                        ..forwarding::Rule::new(host.clone())
                    };
                    frame!(|s, _| {
                        s.page = Page::Forwarding;
                        s.forwarding = vec![forwarding::View {
                            rule: rule.clone(),
                            state: forwarding::State::Attention,
                            error: "Sample error".into(),
                            last_failure: String::new(),
                            attempt: 0,
                            last_attempt: None,
                            retry_at: None,
                            service: None,
                            inspection: None,
                            busy: false,
                        }];
                        s.forward_detail = Some(rule.id.clone());
                    });
                    let process = monitor::Process {
                        npu: 0,
                        die: 0,
                        pid: 100,
                        name: "sample".into(),
                        memory_mb: Some(512.),
                        token: String::new(),
                        command: "sample --help".into(),
                        cwd: "/tmp".into(),
                        owner: "demo".into(),
                        controllable: false,
                    };
                    frame!(|s, _| {
                        s.forward_detail = None;
                        s.page = Page::Monitor;
                        for host in s.store.hosts.iter().take(2) {
                            s.monitor.add(host.clone());
                            let e = s.monitor.entries.last_mut().unwrap();
                            e.paused = true;
                            e.snapshot = Some(monitor::Snapshot {
                                dies: (0..8)
                                    .map(|i| monitor::Die {
                                        npu: i / 2,
                                        die: i % 2,
                                        used_mb: Some(1024.),
                                        total_mb: Some(4096.),
                                        core: Some(45.),
                                    })
                                    .collect(),
                                processes: vec![process.clone()],
                                processes_available: true,
                                stop_reason: String::new(),
                            });
                        }
                        s.settings.monitor_view_mode = MonitorViewMode::Grid;
                    });
                    frame!(|s, _| s.settings.monitor_view_mode = MonitorViewMode::Table);
                    frame!(|s, _| {
                        s.monitor_reason = Some(0);
                        s.monitor.entries[0].error = "Sample unavailable".into();
                    });
                    frame!(|s, _| {
                        s.monitor_reason = None;
                        s.monitor.entries[0].error.clear();
                    });
                    frame!(|s, _| s.monitor_detail = Some((0, Some(0), None)));
                    frame!(|s, cx| {
                        s.monitor_detail = None;
                        s.connect(None, w, cx);
                    });
                    let tab = app.read(cx).tabs[0].id;
                    let pane = app.read(cx).tabs[0].layout.panes()[0];
                    frame!(|s, cx| {
                        let next = s.spawn_pane(None, w, cx);
                        let t = &mut s.tabs[0];
                        t.layout.dock(next, pane, Side::Right);
                        t.broadcast.sync_panes(t.layout.panes());
                        t.tray = true;
                        s.broadcast_all(tab, cx);
                    });
                    frame!(|s, cx| s.toggle_tab_picker(w, cx));
                    frame!(|s, cx| s.open_palette(w, cx));
                    frame!(|s, _| s.palette = None);
                    for kind in [
                        MenuKind::Remote(pane),
                        MenuKind::Pane(tab, pane),
                        MenuKind::Saved(workspace.clone()),
                        MenuKind::SavedGroup(template),
                        MenuKind::AddCredential,
                        MenuKind::Forward(rule.id.clone()),
                        MenuKind::Host(host.clone()),
                        MenuKind::Group(group.clone()),
                        MenuKind::Tab(tab),
                        MenuKind::TabGroup(0),
                        MenuKind::AddHost(String::new()),
                        MenuKind::Monitor(0),
                        MenuKind::MonitorInterval,
                        MenuKind::MonitorGroup,
                        MenuKind::MonitorSort,
                    ] {
                        frame!(|s, _| s.menu = Some((kind, point(px(700.), px(430.)))));
                    }
                    for kind in [
                        FormKind::Host(None),
                        FormKind::Host(Some(host.clone())),
                        FormKind::Group(String::new()),
                        FormKind::RenameTabGroup(0),
                        FormKind::RenameWorkspace(workspace),
                        FormKind::Rename(tab),
                        FormKind::Existing(group.id.clone()),
                        FormKind::Monitor,
                        FormKind::MonitorReplace(host.clone()),
                        FormKind::Forward(Some(rule.clone())),
                        FormKind::Forward(None),
                        FormKind::Key(None),
                        FormKind::Key(Some(key.clone())),
                        FormKind::Identity(None),
                        FormKind::Identity(Some(identity.clone())),
                        FormKind::Settings,
                    ] {
                        frame!(|s, cx| {
                            s.page = if matches!(kind, FormKind::Key(_) | FormKind::Identity(_)) {
                                Page::Keychain
                            } else {
                                Page::Hosts
                            };
                            s.open_form(kind, w, cx)
                        });
                        let s = app.read(cx);
                        if matches!(s.drawer.as_ref().unwrap().kind, FormKind::Host(_)) {
                            let bounds = s.scrollers["drawer-scroll"].bounds();
                            assert!((f32::from(bounds.size.width) - 558.).abs() < 2.);
                            assert!(bounds.size.height > px(260.));
                        }
                    }
                    frame!(|s, cx| s.open_shortcuts(w, cx));
                    assert!(
                        app.read(cx)
                            .drawer
                            .as_ref()
                            .unwrap()
                            .shortcut_editor
                            .is_some()
                    );
                    frame!(|s, cx| s.close_form(w, cx));
                    let session = app.read(cx).panes[&pane].session.clone();
                    for confirm in [
                        Confirm::EndRemote(pane, session),
                        Confirm::Host(host),
                        Confirm::Group(group),
                        Confirm::Key(key),
                        Confirm::Identity(identity),
                        Confirm::Quit,
                        Confirm::Stop(0, vec![process]),
                        Confirm::Forward(rule.id),
                        Confirm::RemoveMonitor(0),
                    ] {
                        frame!(|s, _| s.confirm = Some(confirm));
                    }
                    frame!(|s, cx| {
                        s.confirm = None;
                        s.request_close(Scope::Tab(tab), w, cx);
                    });
                    assert!(matches!(app.read(cx).confirm, Some(Confirm::Close(_))));
                    std::fs::write(
                        dir.join(if compact {
                            "ux-compact.ok"
                        } else {
                            "ux-smoke.ok"
                        }),
                        b"ok",
                    )
                    .unwrap();
                    cx.quit();
                });
            }
            "chrome" => {
                self.connect(None, w, cx);
                self.tabs[0].name = "209".into();
                self.connect(None, w, cx);
                self.tabs[1].name = "212".into();
                let sessions: Vec<_> = self.panes.values().map(|p| p.session.clone()).collect();
                cx.spawn_in(w, async move |_, cx| {
                    for _ in 0..100 {
                        cx.background_executor()
                            .timer(Duration::from_millis(50))
                            .await;
                        if sessions.iter().all(|s| s.online()) {
                            break;
                        }
                    }
                    for s in &sessions {
                        let _ = s.send(b"exit\r");
                    }
                })
                .detach();
            }
            "hosts" => self.page = Page::Hosts,
            "group" => {
                self.page = Page::Hosts;
                self.group = "development".into();
            }
            "host-edit" => self.open_form(FormKind::Host(Some(self.store.hosts[0].clone())), w, cx),
            "keychain" => self.page = Page::Keychain,
            "key-edit" => {
                self.page = Page::Keychain;
                self.open_form(FormKind::Key(Some(self.store.keys[0].clone())), w, cx);
            }
            "identity-edit" => {
                self.page = Page::Keychain;
                self.open_form(
                    FormKind::Identity(Some(self.store.identities[0].clone())),
                    w,
                    cx,
                );
            }
            "settings" => self.open_form(FormKind::Settings, w, cx),
            "monitor" | "monitor-add" if !self.settings.npu_monitor_enabled => {
                self.page = Page::Hosts
            }
            "monitor" => self.page = Page::Monitor,
            "monitor-add" => {
                self.page = Page::Monitor;
                self.open_form(FormKind::Monitor, w, cx);
            }
            "forwarding" => self.page = Page::Forwarding,
            "forward-add" => {
                self.page = Page::Forwarding;
                self.open_form(FormKind::Forward(None), w, cx);
            }
            "new-tab" => {
                self.page = Page::NewTab;
                for h in &self.store.hosts {
                    self.workspaces.record_recent(h).unwrap();
                }
                let h = self.store.hosts[0].clone();
                self.workspaces
                    .save_group(
                        None,
                        "Development",
                        SavedLayout::Split {
                            axis: SplitAxis::Horizontal,
                            first_percent: 50,
                            first: Box::new(SavedLayout::Pane { host: h }),
                            second: Box::new(SavedLayout::Pane {
                                host: self.store.hosts[1].clone(),
                            }),
                        },
                    )
                    .unwrap();
            }
            "terminal" | "broadcast" => {
                self.connect(None, w, cx);
                let tab = self.tabs[0].id;
                let first = self.tabs[0].layout.panes()[0];
                let second = self.spawn_pane(None, w, cx);
                let third = self.spawn_pane(None, w, cx);
                let fourth = self.spawn_pane(None, w, cx);
                self.tabs[0].layout.dock(second, first, Side::Right);
                self.tabs[0].layout.dock(third, first, Side::Bottom);
                self.tabs[0].layout.dock(fourth, second, Side::Bottom);
                let ids = self.tabs[0].layout.panes();
                self.tabs[0].broadcast.sync_panes(ids);
                self.tabs[0].name = "Terminal workspace".into();
                self.broadcast_all(tab, cx);
                self.tabs[0].tray = scene == "broadcast";
                cx.spawn(async move |this,cx| {
                    for _ in 0..100 {
                        cx.background_executor().timer(Duration::from_millis(100)).await;
                        if this.update(cx,|s,cx| {
                            if !s.panes.values().all(|p|p.session.online()){return false;}
                            s.route_input(first,session::Input::Text("echo Native GPUI - TermViAI terminal core\recho 中文终端 - A中文B\r".into()),cx);
                            true
                        }).unwrap_or(true){break;}
                    }
                }).detach();
            }
            _ => panic!("Unknown validation page"),
        }
        cx.notify();
    }
}

#[cfg(all(test, target_os = "windows"))]
mod tests {
    use super::{AppView, FormKind, MenuKind, Page};
    use gpui::{
        AppContext, Application, Context, Entity, IntoElement, ParentElement, Pixels, Render,
        ScrollHandle, Size, Styled, Window, WindowOptions, div, px, size,
    };

    // A hidden Win32 window defers its placement until shown. Size the app
    // surface explicitly so the native layout pass uses the requested viewport.
    struct Surface(Size<Pixels>, Entity<AppView>);
    impl Render for Surface {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(self.0.width).h(self.0.height).child(self.1.clone())
        }
    }

    fn native_test(name: &str, run: impl FnOnce(&mut gpui::App) + 'static) {
        // Isolate the native event loop and application data from the test runner.
        const CHILD: &str = "TERMVIAI_LAYOUT_TEST";
        if std::env::var_os(CHILD).is_none() {
            let dir = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .arg("--exact")
                .arg(format!("app::validation::tests::{name}"))
                .arg("--nocapture")
                .env(CHILD, "1")
                .env("TERMVIAI_DATA_DIR", dir.path())
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        Application::new()
            .with_assets(crate::Assets)
            .run(move |cx| {
                gpui_component::init(cx);
                crate::terminal_view::fonts::register(cx.text_system());
                run(cx);
            });
    }

    #[test]
    fn restart_restores_pane_bindings_groups_and_focus() {
        native_test(
            "restart_restores_pane_bindings_groups_and_focus",
            super::super::recovery::tests::verify_window,
        );
    }

    #[test]
    fn idle_terminal_only_refreshes_when_status_changes() {
        use std::{cell::Cell, rc::Rc, time::Duration};

        native_test("idle_terminal_only_refreshes_when_status_changes", |cx| {
            let mut app = None;
            let window = cx
                .open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        ..Default::default()
                    },
                    |w, cx| {
                        let view = cx.new(|cx| AppView::new(w, cx));
                        view.update(cx, |s, cx| {
                            // A missing hop fails locally without opening a socket.
                            let mut host = super::Host::quick_connect("listing.invalid").unwrap();
                            host.chain.push("missing-hop".into());
                            s.connect(Some(host), w, cx);
                        });
                        app = Some(view.clone());
                        cx.new(|cx| gpui_component::Root::new(view, w, cx))
                    },
                )
                .unwrap();
            let app = app.unwrap();
            let view = app.read(cx);
            let session = view.panes[&view.focused.unwrap()].session.clone();
            cx.spawn(async move |cx| {
                // Wait for the worker to stop before simulating a connected pane.
                for _ in 0..100 {
                    if session.state.lock().unwrap().ended {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(10))
                        .await;
                }
                {
                    let mut state = session.state.lock().unwrap();
                    assert!(state.ended);
                    state.connected = true;
                    state.ended = false;
                    state.error.clear();
                }
                session.auth.update(super::Phase::Connected, String::new());
                let poll = |cx: &mut gpui::AsyncApp| {
                    cx.update_window(window.into(), |_, w, cx| {
                        app.update(cx, |s, cx| {
                            s.last_tick -= Duration::from_secs(1);
                            s.tick(w, cx);
                        });
                    })
                    .unwrap();
                };
                poll(cx);
                let updates = Rc::new(Cell::new(0));
                let _watch = cx
                    .update(|cx| {
                        let updates = updates.clone();
                        cx.observe(&app, move |_, _| updates.set(updates.get() + 1))
                    })
                    .unwrap();
                for _ in 0..5 {
                    poll(cx);
                }
                assert_eq!(updates.get(), 0);

                // Reader EOF can precede a change to the authentication phase.
                {
                    let mut state = session.state.lock().unwrap();
                    state.connected = false;
                    state.ended = true;
                }
                poll(cx);
                assert_eq!(updates.get(), 1);
                cx.update(|cx| cx.quit()).unwrap();
            })
            .detach();
        });
    }

    #[test]
    fn host_edit_retries_failed_panes_and_preserves_connected_panes() {
        use super::{Authentication, Host, HostStore, Phase};
        use std::sync::Arc;
        native_test(
            "host_edit_retries_failed_panes_and_preserves_connected_panes",
            |cx| {
                let host = Host {
                    label: "fixture".into(),
                    address: "old.invalid".into(),
                    port: 22,
                    authentication: Some(Authentication::Password),
                    ..Default::default()
                };
                HostStore {
                    hosts: vec![host.clone()],
                    ..Default::default()
                }
                .save()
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
                            let failed = s.spawn_pane(Some(host.clone()), w, cx);
                            let live = s.spawn_pane(Some(host.clone()), w, cx);
                            s.open_monitor_terminal(host.clone(), w, cx);
                            let quick = s.monitor_active_terminal.unwrap();
                            let live_session = s.panes[&live].session.clone();
                            live_session.state.lock().unwrap().connected = true;
                            let old_attempt = s.panes[&failed].session.clone();
                            old_attempt
                                .auth
                                .update(Phase::Failed, "Fixture failure".into());
                            s.change_store(w, cx, |store| {
                                store.hosts[0].chain_id = host.chain_key();
                                store.hosts[0].address = "new.invalid".into();
                                Ok(())
                            })
                            .unwrap();
                            assert!(Arc::ptr_eq(&live_session, &s.panes[&live].session));
                            assert_eq!(
                                s.panes[&live].host.as_ref().unwrap().address,
                                "old.invalid"
                            );
                            for id in [failed, quick] {
                                assert_eq!(s.panes[&id].session.route[0].address, "new.invalid");
                            }
                            assert!(!Arc::ptr_eq(&old_attempt, &s.panes[&failed].session));
                            assert_eq!(s.focused, Some(quick));
                            let retry = s.panes[&failed].session.clone();
                            s.change_store(w, cx, |store| {
                                store.hosts[0].label = "renamed".into();
                                Ok(())
                            })
                            .unwrap();
                            assert!(Arc::ptr_eq(&retry, &s.panes[&failed].session));
                            // Let the old authenticated pane disconnect, then use the same manual retry as the footer.
                            {
                                let mut st = live_session.state.lock().unwrap();
                                st.connected = false;
                                st.ended = true;
                            }
                            s.reconnect_pane(live, w, cx);
                            assert_eq!(s.panes[&live].session.route[0], s.store.hosts[0]);
                            let restored = s.spawn_pane(Some(host), w, cx);
                            assert_eq!(s.panes[&restored].session.route[0], s.store.hosts[0]);
                        });
                        cx.new(|cx| gpui_component::Root::new(app, w, cx))
                    },
                )
                .unwrap();
                cx.quit();
            },
        );
    }

    #[test]
    fn existing_hosts_drawer_moves_checked_hosts_across_searches() {
        use gpui::{Focusable, Keystroke};
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{
            Foundation::{HWND, WPARAM},
            UI::WindowsAndMessaging::{SendMessageW, WM_KEYUP},
        };
        native_test(
            "existing_hosts_drawer_moves_checked_hosts_across_searches",
            |cx| {
                let mut store = super::HostStore::default();
                let target = store.add_group("HiDevLab", "").unwrap();
                let other = store.add_group("blue-c-4", "").unwrap();
                for (label, group) in [
                    ("already", target.as_str()),
                    ("jump", other.as_str()),
                    ("free", ""),
                ] {
                    let mut host = super::Host::quick_connect(label).unwrap();
                    host.group_id = group.into();
                    host.group = store.group_path(group);
                    store.hosts.push(host);
                }
                store.save().unwrap();
                let mut app = None;
                let window = cx
                    .open_window(
                        WindowOptions {
                            show: false,
                            focus: false,
                            ..Default::default()
                        },
                        |w, cx| {
                            let view = cx.new(|cx| AppView::new(w, cx));
                            view.update(cx, |s, cx| {
                                s.initialize(false, w, cx);
                                s.page = Page::Hosts;
                                s.group = target.clone();
                                s.open_form(FormKind::Existing(target.clone()), w, cx);
                            });
                            app = Some(view.clone());
                            let surface = cx.new(|_| Surface(size(px(1280.), px(820.)), view));
                            cx.new(|cx| gpui_component::Root::new(surface, w, cx))
                        },
                    )
                    .unwrap();
                let app = app.unwrap();
                let handle = cx
                    .update_window(window.into(), |_, w, cx| {
                        w.draw(cx).clear();
                        w.dispatch_keystroke(Keystroke::parse("ctrl-enter").unwrap(), cx);
                        let form = app.read(cx).drawer.as_ref().unwrap();
                        assert!(form.selected.is_empty() && form.error.is_empty());
                        let RawWindowHandle::Win32(handle) =
                            HasWindowHandle::window_handle(w).unwrap().as_raw()
                        else {
                            unreachable!()
                        };
                        handle.hwnd
                    })
                    .unwrap();
                cx.spawn(async move |cx| {
                    // Deliver the native key-up between GPUI window updates, as Win32 does.
                    for (query, expected) in
                        [("", vec!["free"]), ("BLUE-C-4", vec!["free", "jump"])]
                    {
                        cx.update_window(window.into(), |_, w, cx| {
                            let search =
                                app.read(cx).drawer.as_ref().unwrap().fields["search"].clone();
                            search.update(cx, |input, cx| input.set_value(query, w, cx));
                            search.focus_handle(cx).focus(w);
                            w.refresh();
                            w.draw(cx).clear();
                            w.focus_next();
                            w.draw(cx).clear();
                        })
                        .unwrap();
                        unsafe {
                            SendMessageW(
                                HWND(handle.get() as *mut _),
                                WM_KEYUP,
                                Some(WPARAM(0x0D)),
                                None,
                            );
                        }
                        cx.update(|cx| {
                            let form = app.read(cx).drawer.as_ref().unwrap();
                            assert_eq!(
                                form.selected
                                    .iter()
                                    .map(|h| h.label.as_str())
                                    .collect::<Vec<_>>(),
                                expected
                            );
                        })
                        .unwrap();
                    }
                    cx.update_window(window.into(), |_, w, cx| {
                        w.draw(cx).clear();
                        w.dispatch_keystroke(Keystroke::parse("ctrl-enter").unwrap(), cx);
                        assert!(app.read(cx).drawer.is_none());
                        let saved = super::HostStore::load().unwrap();
                        assert_eq!(saved.hosts.len(), 3);
                        assert!(saved.hosts.iter().all(|h| h.group_id == target));
                        cx.quit();
                    })
                    .unwrap();
                })
                .detach();
            },
        );
    }

    #[test]
    fn verify_card_contains_footer_with_logs_collapsed_and_expanded() {
        native_test(
            "verify_card_contains_footer_with_logs_collapsed_and_expanded",
            |cx| {
                for (width, height) in [(1282., 822.), (540., 360.)] {
                    for logs in [false, true] {
                        let card_row = ScrollHandle::new();
                        let footer = ScrollHandle::new();
                        let mut scroll = ScrollHandle::new();
                        let options = WindowOptions {
                            show: false,
                            focus: false,
                            ..Default::default()
                        };
                        let message = concat!(
                            "First connection to 192.0.2.123:22.\n",
                            "Presented fingerprint: SHA256:btoKhMEtAZZ7TG1uemePD2thW2Z2mop60bE9b8Dx+uk"
                        );
                        cx.open_window(options, |w, cx| {
                            let app = cx.new(|cx| AppView::new(w, cx));
                            app.update(cx, |s, cx| {
                                // An unresolved hop ends locally without making a network connection.
                                s.initialize(false, w, cx);
                                let mut host = super::Host::quick_connect("192.0.2.123").unwrap();
                                host.label = "im-jump".into();
                                host.chain = vec!["missing-test-hop".into()];
                                s.connect(Some(host), w, cx);
                                let pane = s.panes.get_mut(&s.focused.unwrap()).unwrap();
                                let deadline =
                                    std::time::Instant::now() + std::time::Duration::from_secs(3);
                                while !pane.session.state.lock().unwrap().ended {
                                    assert!(std::time::Instant::now() < deadline);
                                    std::thread::sleep(std::time::Duration::from_millis(1));
                                }
                                let mut state = pane.session.state.lock().unwrap();
                                state.ended = false;
                                state.error.clear();
                                drop(state);
                                pane.session
                                    .auth
                                    .update(super::Phase::Verify, message.into());
                                pane.show_auth_logs = logs;
                                scroll = pane.auth_scroll.clone();
                                s.scrollers.insert("measure-auth-card", card_row.clone());
                                s.scrollers.insert("measure-auth-footer", footer.clone());
                            });
                            let surface = cx.new(|_| Surface(size(px(width), px(height)), app));
                            cx.new(|cx| gpui_component::Root::new(surface, w, cx))
                        })
                        .unwrap();
                        let card = card_row.bounds_for_item(0).expect("authentication card");
                        assert!(card.top() >= scroll.bounds().top());
                        for index in 0..2 {
                            let button =
                                footer.bounds_for_item(index).expect("verification action");
                            let inset = card.bottom() - button.bottom();
                            eprintln!(
                                "Verify {width}x{height}, logs {logs}: card {card:?}, button {button:?}, bottom inset {inset:?}"
                            );
                            assert!(button.size.height >= px(30.) && inset >= px(12.));
                            assert!(
                                button.bottom()
                                    <= scroll.bounds().bottom() + scroll.max_offset().height
                            );
                        }
                        if card.size.height > scroll.bounds().size.height {
                            assert!(scroll.max_offset().height > px(0.));
                        } else {
                            // The route card is top-aligned 42 px inside the pane.
                            let top = card.top() - scroll.bounds().top();
                            assert!((top - px(42.)).abs() <= px(2.));
                        }
                    }
                }
                cx.quit();
            },
        );
    }

    #[test]
    fn terminal_shapes_private_use_prompt_icons_in_a_mixed_line() {
        use crate::terminal_view::fonts;
        use gpui::{TextRun, font, transparent_black};
        native_test(
            "terminal_shapes_private_use_prompt_icons_in_a_mixed_line",
            |cx| {
                cx.open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        ..Default::default()
                    },
                    |w, cx| {
                        for base in [font("JetBrains Mono"), fonts::text_font(cx.text_system())] {
                            let cells = ["A", "\u{f17a}", "中", "\u{f07c}", "\u{f018d}", ">"];
                            let runs: Vec<_> = cells
                                .iter()
                                .map(|cell| TextRun {
                                    len: cell.len(),
                                    font: fonts::for_cell(&base, cell),
                                    color: transparent_black(),
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                })
                                .collect();
                            let icon_font = w.text_system().resolve_font(&runs[1].font);
                            let line = fonts::shape_row(
                                w.text_system(),
                                cells.concat().into(),
                                px(16.),
                                &runs,
                            )
                            .unwrap();
                            let mut icons = std::collections::HashSet::new();
                            let mut offset = 0;
                            for (i, cell) in cells.iter().enumerate() {
                                if [1, 3, 4].contains(&i) {
                                    let glyph = line
                                        .unwrapped_layout
                                        .runs
                                        .iter()
                                        .filter(|r| r.font_id == icon_font)
                                        .flat_map(|r| &r.glyphs)
                                        .find(|g| g.index == offset)
                                        .unwrap_or_else(|| {
                                            panic!(
                                                "Missing icon at byte {offset}: {:?}",
                                                line.unwrapped_layout
                                            )
                                        });
                                    assert!(
                                        icons.insert(glyph.id),
                                        "Distinct icons must not collapse to a missing glyph"
                                    );
                                } else {
                                    assert_eq!(runs[i].font, base);
                                }
                                offset += cell.len();
                            }
                        }
                        let app = cx.new(|cx| AppView::new(w, cx));
                        cx.new(|cx| gpui_component::Root::new(app, w, cx))
                    },
                )
                .unwrap();
                cx.quit();
            },
        );
    }

    #[test]
    fn toast_preserves_terminal_focus_and_host_form_focuses_label() {
        use gpui::Focusable;
        native_test(
            "toast_preserves_terminal_focus_and_host_form_focuses_label",
            |cx| {
                cx.open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        ..Default::default()
                    },
                    |w, cx| {
                        let view = cx.new(|cx| AppView::new(w, cx));
                        view.update(cx, |s, cx| {
                            s.connect(None, w, cx);
                            let terminal = s.panes[&s.focused.unwrap()].view.focus_handle(cx);
                            assert!(terminal.is_focused(w));
                            s.show_toast("First", cx);
                            s.show_toast("Second", cx);
                            assert!(terminal.is_focused(w));
                            assert_eq!(s.toast.as_ref().unwrap().1, "Second");
                            s.open_form(FormKind::Host(None), w, cx);
                            assert!(
                                s.drawer.as_ref().unwrap().fields["label"]
                                    .focus_handle(cx)
                                    .is_focused(w)
                            );
                        });
                        cx.new(|cx| gpui_component::Root::new(view, w, cx))
                    },
                )
                .unwrap();
                cx.quit();
            },
        );
    }

    #[test]
    fn monitor_promotion_preserves_the_session_and_close_releases_the_pane() {
        native_test(
            "monitor_promotion_preserves_the_session_and_close_releases_the_pane",
            |cx| {
                cx.open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        ..Default::default()
                    },
                    |w, cx| {
                        let app = cx.new(|cx| AppView::new(w, cx));
                        app.update(cx, |s, cx| {
                            s.page = Page::Monitor;
                            let first = s.spawn_pane(None, w, cx);
                            let second = s.spawn_pane(None, w, cx);
                            s.monitor_terminals = vec![first, second];
                            s.monitor_active_terminal = Some(first);
                            let session = s.panes[&first].session.clone();
                            s.promote_monitor_terminal(first, w, cx);
                            assert!(std::sync::Arc::ptr_eq(&session, &s.panes[&first].session));
                            assert_eq!(s.monitor_active_terminal, Some(second));
                            assert_eq!(s.tabs.last().unwrap().layout.panes(), vec![first]);
                            s.remove_monitor_terminal(second, w, cx);
                            assert!(
                                s.monitor_active_terminal.is_none()
                                    && s.monitor_terminals.is_empty()
                            );
                            assert!(!s.panes.contains_key(&second) && s.panes.contains_key(&first));
                        });
                        cx.new(|cx| gpui_component::Root::new(app, w, cx))
                    },
                )
                .unwrap();
                cx.quit();
            },
        );
    }
    #[test]
    fn command_palette_escape_restores_the_active_terminal() {
        use gpui::Focusable;
        native_test(
            "command_palette_escape_restores_the_active_terminal",
            |cx| {
                cx.bind_keys(termviai_gpui::tab_strip::bindings());
                let mut app = None;
                let window = cx
                    .open_window(
                        WindowOptions {
                            show: false,
                            focus: false,
                            ..Default::default()
                        },
                        |w, cx| {
                            let view = cx.new(|cx| AppView::new(w, cx));
                            view.update(cx, |s, cx| s.connect(None, w, cx));
                            app = Some(view.clone());
                            cx.new(|cx| gpui_component::Root::new(view, w, cx))
                        },
                    )
                    .unwrap();
                let app = app.unwrap();
                let state = app.read(cx);
                let pane = &state.panes[&state.focused.unwrap()];
                let limit = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while !pane.session.online() {
                    assert!(std::time::Instant::now() < limit);
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                cx.update_window(window.into(), |_, w, cx| {
                    w.draw(cx).clear();
                    w.dispatch_keystroke(gpui::Keystroke::parse("ctrl-shift-p").unwrap(), cx);
                    assert!(app.read(cx).palette.is_some());
                    w.draw(cx).clear();
                    w.dispatch_keystroke(gpui::Keystroke::parse("escape").unwrap(), cx);
                    let s = app.read(cx);
                    assert!(
                        s.palette.is_none()
                            && s.panes[&s.focused.unwrap()]
                                .view
                                .focus_handle(cx)
                                .is_focused(w)
                    );
                })
                .unwrap();
                cx.quit();
            },
        );
    }
    #[test]
    fn find_shortcut_restores_terminal_focus_in_tabs_and_monitor() {
        use gpui::Focusable;
        native_test(
            "find_shortcut_restores_terminal_focus_in_tabs_and_monitor",
            |cx| {
                cx.bind_keys(termviai_gpui::tab_strip::bindings());
                cx.bind_keys(termviai_gpui::terminal_keys::bindings());
                let mut app = None;
                let window = cx
                    .open_window(
                        WindowOptions {
                            show: false,
                            focus: false,
                            ..Default::default()
                        },
                        |w, cx| {
                            let view = cx.new(|cx| AppView::new(w, cx));
                            view.update(cx, |s, cx| s.connect(None, w, cx));
                            app = Some(view.clone());
                            cx.new(|cx| gpui_component::Root::new(view, w, cx))
                        },
                    )
                    .unwrap();
                let app = app.unwrap();
                let pane_id = app.read(cx).focused.unwrap();
                let pane = &app.read(cx).panes[&pane_id];
                let session = pane.session.clone();
                let terminal = pane.view.clone();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while !session.online() {
                    assert!(std::time::Instant::now() < deadline);
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                cx.spawn(async move |cx| {
                    for monitor in [false, true] {
                        let before = session.follow.load(std::sync::atomic::Ordering::Acquire);
                        cx.update_window(window.into(), |_, w, cx| {
                            if monitor {
                                app.update(cx, |s, cx| {
                                    s.tabs.clear();
                                    s.settings.npu_monitor_enabled = false;
                                    s.monitor.add(super::Host::default());
                                    s.monitor_detail = Some((0, Some(0), None));
                                    s.monitor_terminals = vec![pane_id];
                                    s.monitor_active_terminal = Some(pane_id);
                                    s.activate_tab(Page::Monitor, w, cx);
                                });
                            }
                            w.refresh();
                            w.draw(cx).clear();
                            terminal.focus_handle(cx).focus(w);
                            w.dispatch_keystroke(
                                gpui::Keystroke::parse("ctrl-shift-f").unwrap(),
                                cx,
                            );
                            assert!(terminal.read(cx).find_focused(w, cx));
                            w.refresh();
                            w.draw(cx).clear();
                            w.dispatch_keystroke(gpui::Keystroke::parse("escape").unwrap(), cx);
                            assert!(terminal.focus_handle(cx).is_focused(w));
                            assert!(!terminal.read(cx).find_focused(w, cx));
                            w.refresh();
                            w.draw(cx).clear();
                            w.dispatch_keystroke(
                                gpui::Keystroke::parse(if monitor { "escape" } else { "left" })
                                    .unwrap(),
                                cx,
                            );
                            if monitor {
                                assert_eq!(app.read(cx).monitor_detail, Some((0, Some(0), None)));
                            }
                        })
                        .unwrap();
                        gpui::Timer::after(std::time::Duration::from_millis(30)).await;
                        assert!(
                            session.follow.load(std::sync::atomic::Ordering::Acquire) > before,
                            "terminal input after Escape must reach the PTY (monitor={monitor})"
                        );
                    }
                    cx.update(|cx| cx.quit()).unwrap();
                })
                .detach();
            },
        );
    }

    #[test]
    fn shortcut_split_and_zoom_keep_the_new_pane_visible() {
        use gpui::Focusable;
        use termviai_gpui::terminal_keys::Shortcut;
        native_test("shortcut_split_and_zoom_keep_the_new_pane_visible", |cx| {
            cx.open_window(
                WindowOptions {
                    show: false,
                    focus: false,
                    ..Default::default()
                },
                |w, cx| {
                    let app = cx.new(|cx| AppView::new(w, cx));
                    app.update(cx, |s, cx| {
                        s.connect(None, w, cx);
                        assert!(s.handle_shortcut(Shortcut::SplitRight, false, w, cx));
                        let second = s.focused.unwrap();
                        assert!(s.handle_shortcut(Shortcut::ZoomPane, false, w, cx));
                        assert_eq!(s.tabs.last().unwrap().zoom, Some(second));
                        assert!(s.handle_shortcut(Shortcut::SplitDown, false, w, cx));
                        let tab = s.tabs.last().unwrap();
                        assert_eq!(tab.layout.panes().len(), 3);
                        assert_eq!(tab.broadcast.pane_count(), 3);
                        assert!(tab.zoom.is_none());
                        let third = s.focused.unwrap();
                        assert_ne!(third, second);
                        assert!(s.panes[&third].view.focus_handle(cx).is_focused(w));
                    });
                    cx.new(|cx| gpui_component::Root::new(app, w, cx))
                },
            )
            .unwrap();
            cx.quit();
        });
    }
    #[test]
    fn settings_scroll_range_tracks_visible_controls() {
        native_test("settings_scroll_range_tracks_visible_controls", |cx| {
            for (width, height, overflows) in [
                (1280., 820., false),
                (780., 520., true),
                (920., 960., false),
            ] {
                let mut scroll = ScrollHandle::new();
                cx.open_window(
                    WindowOptions {
                        show: false,
                        focus: false,
                        ..Default::default()
                    },
                    |w, cx| {
                        let view = cx.new(|cx| AppView::new(w, cx));
                        view.update(cx, |s, cx| {
                            s.initialize(false, w, cx);
                            s.open_form(FormKind::Settings, w, cx);
                            scroll = s.scrollers["drawer-scroll"].clone();
                        });
                        let surface = cx.new(|_| Surface(size(px(width), px(height)), view));
                        cx.new(|cx| gpui_component::Root::new(surface, w, cx))
                    },
                )
                .unwrap();
                let bounds = scroll.bounds();
                let viewport = bounds.size;
                let range = scroll.max_offset().height;
                eprintln!(
                    "Settings {width}x{height}: viewport {viewport:?}, vertical range {range:?}"
                );
                // Both the window chrome and the Settings toolbar sit above the scroller.
                assert!(bounds.origin.y >= px(38. + 32.));
                assert!((height - f32::from(bounds.bottom())).abs() <= 2.);
                assert_eq!(range > px(0.), overflows, "{width}x{height}");
            }
            cx.quit();
        });
    }

    #[test]
    fn tool_pages_expose_add_actions_and_reflow_cards_on_resize() {
        use gpui::{Focusable, point};
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{
            Foundation::{HWND, LPARAM, WPARAM},
            UI::WindowsAndMessaging::{
                SendMessageW, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONDOWN,
                WM_RBUTTONUP, WM_SIZE,
            },
        };
        native_test(
            "tool_pages_expose_add_actions_and_reflow_cards_on_resize",
            |cx| {
                let mut app = None;
                let window = cx
                    .open_window(
                        WindowOptions {
                            show: false,
                            focus: false,
                            ..Default::default()
                        },
                        |w, cx| {
                            let view = cx.new(|cx| AppView::new(w, cx));
                            view.update(cx, |s, cx| s.initialize(false, w, cx));
                            app = Some(view.clone());
                            cx.new(|cx| gpui_component::Root::new(view, w, cx))
                        },
                    )
                    .unwrap();
                let app = app.unwrap();
                let (handle, scale) = cx
                    .update_window(window.into(), |_, w, cx| {
                        let view = app.read(cx);
                        assert!(view.page == Page::NewTab && view.new_tab_open());
                        assert_eq!(view.tab_groups.len(), 1);
                        assert!(view.tabs.is_empty() && view.panes.is_empty());
                        assert!(view.new_tab_search.focus_handle(cx).is_focused(w));
                        let RawWindowHandle::Win32(handle) =
                            HasWindowHandle::window_handle(w).unwrap().as_raw()
                        else {
                            unreachable!()
                        };
                        (handle.hwnd, w.scale_factor())
                    })
                    .unwrap();
                let coords = move |x: f32, y: f32| {
                    LPARAM((((y * scale).round() as isize) << 16) | (x * scale).round() as isize)
                };
                cx.spawn(async move |cx| {
                let hwnd = HWND(handle.get() as *mut _);
                // A hidden window needs a client viewport for GPUI's hit-test clip.
                // Send messages only to this HWND, outside GPUI's window update.
                // Use the startup page itself and hit the menu on its last first-row host.
                for (width, column) in [(780., 1), (1280., 3), (2076., 4)] {
                    unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(width, 820.))); }
                    let pos = cx.update_window(window.into(), |_, w, cx| {
                        app.update(cx, |s, cx| {
                            s.menu = None;
                            s.store.hosts = (1..=6).map(|i| super::Host {
                                label: i.to_string(), ..Default::default()
                            }).collect();
                            cx.notify();
                        });
                        w.refresh();
                        w.draw(cx).clear();
                        let pane = app.read(cx).scrollers["new-tab-page"].bounds();
                        let gutter = app.read(cx).tool_gutter(w);
                        coords(f32::from(pane.right()) - gutter - 27.,
                               f32::from(pane.top()) + 83.)
                    }).unwrap();
                    unsafe {
                        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pos));
                        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
                    }
                    let opened = cx.update(|cx| matches!(&app.read(cx).menu,
                        Some((MenuKind::Host(host), _)) if host.label == column.to_string())).unwrap();
                    if !opened {
                        eprintln!("New Tab {width} px: expected host menu {column} at the right edge");
                        std::process::exit(1);
                    }
                }
                // Match the reported 831 x 964 window including its 1 px native frame.
                // Four group pills wrap the selection hint and the 18 host rows require scrolling.
                let first_host = ScrollHandle::new();
                cx.update(|cx| app.update(cx, |s, cx| {
                    s.page = Page::Hosts;
                    s.menu = None;
                    let mut store = super::HostStore::default();
                    let mut ids = vec![String::new(); 2];
                    for (name, count) in [("blue-c-4", 5), ("HiDevLab", 5), ("hw cloud", 2), ("ncard", 4)] {
                        let id = store.add_group(name, "").unwrap();
                        ids.extend(std::iter::repeat_n(id, count));
                    }
                    store.hosts = ids.into_iter().enumerate().map(|(i, group_id)| super::Host {
                        label: format!("Saved host {i}"), address: format!("host-{i}.example.invalid"),
                        group_id, authentication: Some(super::Authentication::Key), ..Default::default()
                    }).collect();
                    s.store = store;
                    s.scrollers.insert("host", first_host.clone());
                    cx.notify();
                })).unwrap();
                // With a full host library, changing the column count also toggles vertical scrolling.
                let section_ids = ["saved-tab-group", "workspace", "recent", "host"];
                cx.update(|cx| app.update(cx, |s, cx| {
                    s.page = Page::NewTab;
                    for (i, name) in ["NPUs", "Kimi Flash MLA"].into_iter().enumerate() {
                        s.workspaces.tab_groups.push(super::SavedTabGroup {
                            id: i.to_string(), name: name.into(), tabs: vec![], active_tab: None, new_tab_open: true,
                        });
                        s.workspaces.saved.push(super::SavedWorkspace {
                            id: i.to_string(), name: format!("Workspace {i}"),
                            layout: super::SavedLayout::Pane { host: s.store.hosts[i].clone() }, updated_at_ms: 0,
                        });
                    }
                    for key in &section_ids[..3] {
                        s.scrollers.insert(key, ScrollHandle::new());
                    }
                    cx.notify();
                })).unwrap();
                for (width, with_recent) in [(2185., false), (1280., false), (829., false),
                                               (1280., true), (2185., false), (1280., false)] {
                    unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(width, 820.))); }
                    let ok = cx.update_window(window.into(), |_, w, cx| {
                        app.update(cx, |s, cx| {
                            s.workspaces.recent.clear();
                            if with_recent {
                                s.workspaces.recent.push(super::RecentConnection { host: s.store.hosts[0].clone(), last_connected_ms: 0 });
                            }
                            cx.notify();
                        });
                        w.refresh();
                        w.draw(cx).clear();
                        let s = app.read(cx);
                        let available = s.tool_content_width(w);
                        let mut last_bottom = px(0.);
                        let mut valid = true;
                        for key in section_ids {
                            if key == "recent" && !with_recent { continue; }
                            let expected_width=match key{
 "recent"=>available-2.,
 "host"=>if width==2185.{303.}else if width==1280.{324.}else{284.5},
 _=>(available-12.)/2.,
};
let card = &s.scrollers[key];
                            let bounds = card.bounds();
                            let text = card.bounds_for_item(1).unwrap();
                            eprintln!("New Tab {width}, recent={with_recent}, {key}: {bounds:?}, label {text:?}");
                            valid &= (bounds.size.width - px(expected_width)).abs() <= px(1.)
                                && bounds.top() > last_bottom && text.size.width > px(60.)
                                && text.bottom() <= bounds.bottom() && text.right() <= bounds.right();
                            last_bottom = bounds.bottom();
                        }
                        valid
                    }).unwrap();
                    if !ok {
                        eprintln!("New Tab card sections collapsed or overlapped on resize");
                        std::process::exit(1);
                    }
                }
                cx.update(|cx| app.update(cx, |s, cx| {
                    s.page = Page::Hosts;
                    s.workspaces = super::WorkspaceStore::default();
                    for key in &section_ids[..3] { s.scrollers.remove(key); }
                    cx.notify();
                })).unwrap();
                for (width, expected) in [(813.,565.),(815.,567.),(816.,278.),(813.,565.)] {
                    unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(width, 962.))); }
                    let ok = cx.update_window(window.into(), |_, w, cx| {
                        w.refresh();
                        w.draw(cx).clear();
                        let card = first_host.bounds();
                        let text = first_host.bounds_for_item(1).expect("host label and address");
                        let list = &app.read(cx).scrollers["hosts-page"];
                        eprintln!("Hosts {width} x 962: first card {card:?}, text {text:?}, expected width {expected}");
                        (card.size.width - px(expected)).abs() <= px(1.)
                            && text.size.width > px(60.)
                            && text.left() >= card.left() && text.right() <= card.right()
                            && (width >= 816. || list.max_offset().height > px(0.))
                    }).unwrap();
                    if !ok {
                        eprintln!("Wrong host card geometry in the narrow grouped Hosts fixture");
                        std::process::exit(1);
                    }
                }
                cx.update(|cx| app.update(cx, |s, _| {
                    s.scrollers.remove("host");
                    s.store.groups.clear();
                })).unwrap();
                // Exercise the Hosts page with enough rows to scroll across a column breakpoint.
                for (width, expected) in [(1431., 3), (1432., 4), (1433., 4), (1280., 3)] {
                    unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(width, 820.))); }
                    let pos = cx.update_window(window.into(), |_, w, cx| {
                        app.update(cx, |s, cx| {
                            s.page = Page::Hosts;
                            s.menu = None;
                            s.store.hosts = (1..=41).map(|i| super::Host {
                                label: format!("Long host label {i}"),
                                address: format!("host-{i}.example.invalid"),
                                authentication: Some(super::Authentication::Key),
                                ..Default::default()
                            }).collect();
                            cx.notify();
                        });
                        w.refresh();
                        w.draw(cx).clear();
                        let pane = app.read(cx).scrollers["hosts-page"].bounds();
                        let gutter = app.read(cx).tool_gutter(w);
                        coords(f32::from(pane.right()) - gutter - 27.,
                               f32::from(pane.top()) + 75.)
                    }).unwrap();
                    unsafe {
                        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pos));
                        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
                    }
                    let opened = cx.update(|cx| matches!(&app.read(cx).menu,
                        Some((MenuKind::Host(h), _)) if h.label == format!("Long host label {expected}"))).unwrap();
                    if !opened {
                        eprintln!("Hosts {width} px: rightmost card did not expose host {expected}");
                        std::process::exit(1);
                    }
                }
                // New Tab group pills filter only Saved Hosts and have no management menu.
                let (pill, group_id) = cx.update_window(window.into(), |_, w, cx| {
                    let id = app.update(cx, |s, cx| {
                        s.page = Page::NewTab;
                        s.menu = None;
                        let id = s.store.add_group("Lab", "").unwrap();
                        s.store.hosts[0].group_id = id.clone();
                        cx.notify();
                        id
                    });
                    w.refresh();
                    w.draw(cx).clear();
                    let pane = app.read(cx).scrollers["new-tab-page"].bounds();
                    let gutter = app.read(cx).tool_gutter(w);
                    (coords(f32::from(pane.left()) + gutter + 105.,
                            f32::from(pane.top()) + 62.), id)
                }).unwrap();
                unsafe {
                    SendMessageW(hwnd, WM_RBUTTONDOWN, Some(WPARAM(2)), Some(pill));
                    SendMessageW(hwnd, WM_RBUTTONUP, None, Some(pill));
                    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pill));
                    SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pill));
                }
                let filtered = cx.update(|cx| {
                    let s = app.read(cx);
                    s.menu.is_none() && s.group.is_empty() && s.new_tab_group == group_id
                        && s.store.hosts.iter().filter(|h| s.matches_host(h, "", &s.new_tab_group)).count() == 1
                }).unwrap();
                if !filtered {
                    eprintln!("New Tab group pill did not independently filter Saved Hosts");
                    std::process::exit(1);
                }
                unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(1280., 820.))); }
                for (page, scroll_id) in [
                    (Page::Keychain, "keychain-page"), (Page::Hosts, "hosts-page"),
                    (Page::Forwarding, "forward-page"), (Page::Monitor, "monitor-page")
                ] {
                    let bounds = cx.update_window(window.into(), |_, w, cx| {
                        app.update(cx, |s, cx| {
                            s.menu = None;
                            s.drawer = None;
                            s.page = page;
                            cx.notify();
                        });
                        w.refresh();
                        w.draw(cx).clear();
                        app.read(cx).scrollers[scroll_id].bounds()
                    }).unwrap();
                    let offset=match page{ Page::Hosts=>112.,Page::Forwarding=>98.,_=>40.};
let position=point(bounds.right()-px(82.),bounds.top()-px(offset));
let pos = coords(f32::from(position.x), f32::from(position.y));
                    unsafe {
                        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pos));
                        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
                    }
                    let opened = cx
                        .update(|cx| {
                            let s = app.read(cx);
                            match page {
                                Page::Keychain => {
                                    matches!(s.menu, Some((MenuKind::AddCredential, _)))
                                }
                                Page::Hosts => matches!(s.menu, Some((MenuKind::AddHost(_), _))),
                                Page::Forwarding => matches!(
                                    s.drawer.as_ref().map(|f| &f.kind),
                                    Some(FormKind::Forward(None))
                                ),
                                Page::Monitor => {
                                    matches!(
                                        s.drawer.as_ref().map(|f| &f.kind),
                                        Some(FormKind::Monitor)
                                    )
                                }
                                _ => unreachable!(),
                            }
                        })
                        .unwrap();
                    if !opened {
                        eprintln!(
                            "{scroll_id}: click at {position:?} did not open the expected action (content {bounds:?})"
                        );
                        std::process::exit(1);
                    }
                }
                // Hit service menus in the responsive grid, including a filtered result set.
                for (width, active_only, expected_id) in [
                    (780., false, "1"), (1332., false, "2"),
                    (1332., true, "4"), (2076., false, "3"),
                ] {
                    unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(width, 820.))); }
                    let pos = cx.update_window(window.into(), |_, w, cx| {
                        app.update(cx, |s, cx| {
                            use super::forwarding::{Rule, State, View};
                            s.drawer = None;
                            s.menu = None;
                            s.page = Page::Forwarding;
                            s.forwarding_error.clear();
                            s.forward_filter = if active_only { super::ForwardFilter::Active } else { super::ForwardFilter::All };
                            s.forwarding = (1..=6).map(|i| View {
                                rule: Rule { id: i.to_string(), name: format!("Proxy {i}"), ..Rule::new(Default::default()) },
                                state: if i % 2 == 0 { State::Running } else { State::Stopped },
                                error: String::new(), last_failure: String::new(), attempt: 0,
                                last_attempt: None, retry_at: None, service: None, inspection: None, busy: false,
                            }).collect();
                            cx.notify();
                        });
                        w.refresh();
                        w.draw(cx).clear();
                        let pane = app.read(cx).scrollers["forward-page"].bounds();
                        let gutter = app.read(cx).tool_gutter(w);
                        coords(f32::from(pane.right()) - gutter - 31., f32::from(pane.top()) + 36.)
                    }).unwrap();
                    unsafe {
                        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pos));
                        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
                    }
                    let matched = cx.update(|cx| matches!(&app.read(cx).menu,
                        Some((MenuKind::Forward(id), _)) if id == expected_id)).unwrap();
                    if !matched {
                        eprintln!("Forwarding {width} px (active only: {active_only}): expected menu for service {expected_id}");
                        std::process::exit(1);
                    }
                }
                // Hit the far-right card on the first row after each native resize.
                // Wide clients keep the content centered within the design maximum.
                for (width, expected_column, sidebar) in [
                    (2076., 4, true), (780., 1, true), (1280., 3, true),
                    (1877., 4, true), (1320., 4, false),
                ] {
                    unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(width, 820.))); }
                    let pos = cx.update_window(window.into(), |_, w, cx| {
                        app.update(cx, |s, cx| {
                            s.menu = None;
                            s.drawer = None;
                            s.page = Page::Keychain;
                            s.sidebar = sidebar;
                            s.store.keys = (1..=6).map(|i| super::KeyFile {
                                label: i.to_string(), ..Default::default()
                            }).collect();
                            cx.notify();
                        });
                        w.refresh();
                        w.draw(cx).clear();
                        let pane = app.read(cx).scrollers["keychain-page"].bounds();
                        coords(f32::from(pane.right()) - app.read(cx).tool_gutter(w) - 8.,
                               f32::from(pane.top()) + 80.)
                    }).unwrap();
                    unsafe {
                        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pos));
                        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
                    }
                    let selected = cx.update(|cx| {
                        match app.read(cx).drawer.as_ref().map(|f| &f.kind) {
                            Some(FormKind::Key(Some(key))) => Some(key.label.clone()),
                            _ => None,
                        }
                    }).unwrap();
                    eprintln!("Keychain {width} px, sidebar expanded {sidebar}: rightmost key {selected:?}");
                    if selected != Some(expected_column.to_string()) {
                        eprintln!("At {width} px (sidebar expanded: {sidebar}), expected key {expected_column} at the right edge, opened {selected:?}");
                        std::process::exit(1);
                    }
                }
                cx.update(|cx| app.update(cx, |s, cx| {
                    s.drawer = None;
                    s.page = Page::Monitor;
                    s.sidebar = true;
                    s.monitor.add(super::Host::default());
                    let entry = &mut s.monitor.entries[0];
                    entry.paused = true;
                    entry.snapshot = Some(super::monitor::Snapshot {
                        dies: (0..16).map(|id| super::monitor::Die {
                            npu: id / 2, die: id % 2,
                            used_mb: Some(2048.), total_mb: Some(4096.), core: Some(0.),
                        }).collect(),
                        processes: vec![], processes_available: true, stop_reason: String::new(),
                    });
                    cx.notify();
                })).unwrap();
                // The last NPU on row one changes with the width left by the inspector.
                for (width, inspecting, last_npu) in [
                    (2080., false, 3), (2080., true, 1), (2560., false, 3),
                    (1140., true, 1), (1280., false, 3), (780., false, 1),
                ] {
                    unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(width, 820.))); }
                    let pos = cx.update_window(window.into(), |_, w, cx| {
                        app.update(cx, |s, cx| {
                            s.monitor_detail = Some((0, inspecting.then_some(7), None));
                            cx.notify();
                        });
                        w.refresh();
                        w.draw(cx).clear();
                        if inspecting {
                            let edge = app.read(cx).scrollers["monitor-process"].bounds().right();
                            let gap = f32::from(w.viewport_size().width - edge);
                            if gap.abs() > 1. {
                                eprintln!("Monitor {width} px: docked process pane ends {gap} px from the window edge");
                                std::process::exit(1);
                            }
                        }
                        let pane = app.read(cx).scrollers["monitor-detail"].bounds();
                        let gutter = app.read(cx).tool_gutter(w);
                        coords(f32::from(pane.right()) - gutter - 8.,
                               f32::from(pane.top()) + 80.)
                    }).unwrap();
                    unsafe {
                        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pos));
                        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
                    }
                    let selected = cx.update(|cx| app.read(cx).monitor_detail).unwrap();
                    if selected != Some((0, Some(last_npu), None)) {
                        eprintln!("Monitor {width} px, inspector {inspecting}: expected NPU {last_npu} at the right edge, got {selected:?}");
                        std::process::exit(1);
                    }
                }
                // Exercise the two expanded read-only fields, including a refresh during selection.
                let cwd = format!("/项目/{}", "long-directory/".repeat(10));
                let command = format!("worker  --name '测试 & <job>'  {}", "--option=abc ".repeat(240));
                let fields = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
                let _watch = cx.update(|cx| cx.observe_new({
                    let fields = fields.clone();
                    move |_: &mut super::InputState, _, cx| fields.borrow_mut().push(cx.entity())
                })).unwrap();
                cx.update_window(window.into(), |_, w, cx| {
                    app.update(cx, |s, cx| {
                        s.monitor_detail = Some((0, Some(0), None));
                        s.expanded_process = Some((0, 42));
                        s.monitor.entries[0].snapshot.as_mut().unwrap().processes = vec![
                            super::monitor::Process {
                                npu: 0, die: 0, pid: 42, name: "worker".into(),
                                cwd: cwd.clone(), command: command.clone(), owner: "test".into(),
                                token: String::new(), controllable: false, memory_mb: None,
                            }
                        ];
                        cx.notify();
                    });
                    w.refresh();
                    w.draw(cx).clear();
                }).unwrap();
                cx.update_window(window.into(), |_, w, cx| {
                    use gpui::{Bounds, EntityInputHandler, Keystroke};
                    for raw in [&cwd, &command] {
                        let field = fields.borrow().iter()
                            .find(|field| field.read(cx).value().as_ref() == raw.as_str())
                            .expect("process field with the original value").clone();
                        field.read(cx).focus_handle(cx).focus(w);
                        w.draw(cx).clear();
                        // An empty selection exercises the Copy binding without changing the user's clipboard.
                        assert!(w.dispatch_keystroke(Keystroke::parse("ctrl-c").unwrap(), cx));
                        for _ in 0..4 {
                            w.dispatch_keystroke(Keystroke::parse("shift-right").unwrap(), cx);
                        }
                        app.update(cx, |_, cx| cx.notify());
                        w.draw(cx).clear();
                        field.update(cx, |s, cx| {
                            let range = s.selected_text_range(false, w, cx).unwrap().range;
                            let text = s.text_for_range(range, &mut None, w, cx).unwrap();
                            assert_eq!(text, raw.chars().take(4).collect::<String>());
                            let end = raw.encode_utf16().count();
                            let first = s.bounds_for_range(0..0, Bounds::default(), w, cx).unwrap();
                            let last = s.bounds_for_range(end..end, Bounds::default(), w, cx).unwrap();
                            assert!(last.top() > first.top(), "long field must wrap");
                            s.replace_text_in_range(None, "edit", w, cx);
                            assert_eq!(s.value().as_ref(), raw.as_str(), "field must be read-only");
                        });
                    }
                }).unwrap();
                // At the end of a long command the thumb must still be draggable at the viewport bottom.
                let (bottom, top) = cx.update_window(window.into(), |_, w, cx| {
                    let scroll = app.read(cx).scrollers["monitor-process"].clone();
                    scroll.scroll_to_bottom();
                    w.refresh();
                    w.draw(cx).clear();
                    w.draw(cx).clear();
                    let bounds = scroll.bounds();
                    assert!(scroll.max_offset().height > bounds.size.height);
                    assert_eq!(scroll.offset().y, -scroll.max_offset().height);
                    let x = f32::from(bounds.right()) - 8.;
                    (coords(x, f32::from(bounds.bottom()) - 10.), coords(x, f32::from(bounds.top()) + 10.))
                }).unwrap();
                unsafe {
                    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(bottom));
                    SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), Some(top));
                    SendMessageW(hwnd, WM_LBUTTONUP, None, Some(top));
                }
                let offset = cx.update(|cx| app.read(cx).scrollers["monitor-process"].offset()).unwrap();
                assert_eq!(offset.y, px(0.), "dragging the bottom thumb should return to the top");
                // Exercise the full form layer, including its animated hitboxes and backdrop.
                for (width, theme) in [(1280., super::Theme::Ink), (780., super::Theme::Navy), (550., super::Theme::Light)] {
                    unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(width, 820.))); }
                    cx.update_window(window.into(), |_, w, cx| {
                        app.update(cx, |s, cx| {
                            s.apply_theme(theme, w, cx);
                            s.activate_tab(Page::Hosts, w, cx);
                            s.open_form(FormKind::Host(None), w, cx);
                        });
                        w.refresh();
                        w.draw(cx).clear();
                    }).unwrap();
                    cx.background_executor().timer(std::time::Duration::from_millis(220)).await;
                    let (inside, outside) = cx.update_window(window.into(), |_, w, cx| {
                        w.refresh();
                        w.draw(cx).clear();
                        let s = app.read(cx);
                        let bounds = s.scrollers["drawer-scroll"].bounds();
                        let edge = f32::from(w.viewport_size().width);
                        let expected=560_f32.min(edge-40.)-2.;
                        if (f32::from(bounds.center().x) - edge/2.).abs() > 2.
                            || (f32::from(bounds.size.width) - expected).abs() > 2. {
                            eprintln!("Inspector at {width} px: expected width {expected} centered in {edge}, got {bounds:?}");
                            std::process::exit(1);
                        }
                        let y = f32::from(bounds.top()) + 8.;
                        (coords(f32::from(bounds.left()) + 6., y), coords(f32::from(bounds.left()) - 8., y))
                    }).unwrap();
                    for (position, stays_open) in [(inside, true), (outside, false)] {
                        unsafe {
                            SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(position));
                            SendMessageW(hwnd, WM_LBUTTONUP, None, Some(position));
                        }
                        if cx.update(|cx| app.read(cx).drawer.is_some()).unwrap() != stays_open {
                            eprintln!("Inspector at {width} px: incorrect dismissal at {position:?}");
                            std::process::exit(1);
                        }
                    }
                    // Enter from the Port field's next tab stop must open every chain state directly.
                    let keys = cx.update(|cx| app.read(cx).store.hosts.iter()
                        .take(2).map(super::Host::chain_key).collect::<Vec<_>>()).unwrap();
                    assert_eq!(keys.len(), 2);
                    for (chain, legacy) in [(vec![], ""), (keys[..1].to_vec(), ""), (keys.clone(), ""),
                        (vec!["missing-hop".into()], ""), (vec![], "user@gateway.example")] {
                        cx.update_window(window.into(), |_, w, cx| {
                            app.update(cx, |s, cx| {
                                let mut target = super::Host::quick_connect("target.example").unwrap();
                                target.chain = chain.clone();
                                target.jump_host = legacy.into();
                                s.open_form(FormKind::Host(Some(target)), w, cx);
                                s.drawer.as_ref().unwrap().fields["port"].focus_handle(cx).focus(w);
                            });
                            w.refresh();
                            w.draw(cx).clear();
                            w.focus_next();
                            w.draw(cx).clear();
                        }).unwrap();
                        unsafe { SendMessageW(hwnd, WM_KEYUP, Some(WPARAM(0x0D)), None); }
                        let opened = cx.update(|cx| app.read(cx).drawer.as_ref()
                            .and_then(|f| f.chain_editor.as_ref()).is_some_and(|editor| editor.chain == chain)).unwrap();
                        if !opened {
                            eprintln!("{theme:?}: Enter did not open the chain editor with draft {chain:?}");
                            std::process::exit(1);
                        }
                    }
                    cx.update_window(window.into(), |_, w, cx| app.update(cx, |s, cx| {
                        s.drawer = None;
                        s.focus.focus(w);
                        cx.notify();
                    })).unwrap();
                }
                unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(780., 820.))); }
                // Use an in-memory fixture, never a credential from the Windows account.
                let reference = "session-host-preview";
                let fixture = "  测试 & spaces  ";
                wezterm_ssh::credentials::save(reference, fixture, false).unwrap();
                let eye = cx.update_window(window.into(), |_, w, cx| {
                    app.update(cx, |s, cx| {
                        let mut host = super::Host::quick_connect("user@preview.invalid").unwrap();
                        host.credential_id = reference.into();
                        s.change_store(w, cx, |store| {
                            store.hosts.push(host.clone());
                            Ok(())
                        }).unwrap();
                        s.open_form(FormKind::Host(Some(host)), w, cx);
                        assert!(s.drawer.as_ref().unwrap().password_preview.is_none());
                    });
                    w.refresh();
                    w.draw(cx).clear();
                    let body = app.read(cx).scrollers["drawer-scroll"].bounds_for_item(0).unwrap();
                    coords(f32::from(body.right()) - 43., f32::from(body.bottom()) - 36.)
                }).unwrap();
                for visible in [true, false, true] {
                    unsafe {
                        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(eye));
                        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(eye));
                    }
                    cx.update_window(window.into(), |_, w, cx| {
                        w.refresh();
                        w.draw(cx).clear();
                        let f = app.read(cx).drawer.as_ref().unwrap();
                        assert_eq!(f.password_preview.is_some(), visible);
                        assert!(f.fields["password"].read(cx).value().is_empty());
                        if let Some((preview, _)) = &f.password_preview {
                            use gpui::EntityInputHandler;
                            assert!(preview.focus_handle(cx).is_focused(w));
                            preview.clone().update(cx, |input, cx| {
                                input.replace_text_in_range(None, "edit", w, cx);
                                assert!(input.value().as_ref() == fixture);
                            });
                        }
                    }).unwrap();
                }
                cx.update_window(window.into(), |_, w, cx| app.update(cx, |s, cx| {
                    s.save_form(w, cx);
                    assert!(s.drawer.is_none());
                    let mut host = super::HostStore::load().unwrap().hosts.pop().unwrap();
                    assert_eq!(host.credential_id, reference);
                    s.open_form(FormKind::Host(Some(host.clone())), w, cx);
                    s.toggle_host_password(w, cx);
                    let f = s.drawer.as_mut().unwrap();
                    f.password_preview.as_mut().unwrap().1 -= std::time::Duration::from_secs(16);
                    s.tick(w, cx);
                    assert!(s.drawer.as_ref().unwrap().password_preview.is_none());
                    let draft = s.drawer.as_ref().unwrap().fields["password"].clone();
                    draft.update(cx, |i, cx| i.set_value("replacement", w, cx));
                    s.toggle_host_password(w, cx);
                    assert!(s.drawer.as_ref().unwrap().password_preview.is_none());
                    assert!(draft.read(cx).value().as_ref() == "replacement");
                    // Legacy hosts sometimes stored an Identity reference in both slots.
                    host.identity_id = reference.into();
                    host.authentication = Some(super::Authentication::Password);
                    s.open_form(FormKind::Host(Some(host)), w, cx);
                    s.toggle_host_password(w, cx);
                    assert!(s.drawer.as_ref().unwrap().password_preview.is_none());
                    let mut missing = super::Host::quick_connect("user@missing.invalid").unwrap();
                    missing.credential_id = "session-missing".into();
                    s.open_form(FormKind::Host(Some(missing)), w, cx);
                    s.toggle_host_password(w, cx);
                    assert!(s.drawer.as_ref().unwrap().password_preview.is_none());
                    assert!(s.toast.take().unwrap().1.contains("unavailable"));
                    s.close_form(w, cx);
                })).unwrap();
                let pin_path = super::HostStore::known_hosts_path();
                std::fs::create_dir_all(pin_path.parent().unwrap()).unwrap();
                std::fs::write(&pin_path, r#"{"example.test:22":"SHA256:test"}"#).unwrap();
                let pos = cx.update_window(window.into(), |_, w, cx| {
                    app.update(cx, |s, cx| s.activate_tab(Page::KnownHosts, w, cx));
                    w.refresh();
                    w.draw(cx).clear();
                    let bounds = app.read(cx).scrollers["known-hosts-page"].bounds();
                    coords(f32::from(bounds.right()) - app.read(cx).tool_gutter(w) - 30.,
                           f32::from(bounds.top()) + 39.)
                }).unwrap();
                unsafe {
                    SendMessageW(hwnd, WM_MOUSEMOVE, None, Some(pos));
                    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pos));
                    SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
                }
                if !wezterm_ssh::known_hosts::load(&pin_path).unwrap().is_empty() {
                    eprintln!("Clicking the hovered known host did not remove its pin");
                    std::process::exit(1);
                }

                unsafe { SendMessageW(hwnd, WM_SIZE, None, Some(coords(1280., 820.))); }
                let (pills_x, pills_y, group_bounds) = cx.update_window(window.into(), |_, w, cx| {
                    app.update(cx, |s, cx| {
                        s.store.groups = [("A", ""), ("B", ""), ("C", "B")]
                            .into_iter().map(|(name, parent)| super::HostGroup {
                                id: name.into(), name: name.into(), parent_id: parent.into(),
                            }).collect();
                        s.activate_tab(Page::Hosts, w, cx);
                    });
                    w.refresh();
                    w.draw(cx).clear();
                    let s = app.read(cx);
                    let body = s.scrollers["hosts-page"].bounds();
                    let gutter = app.read(cx).tool_gutter(w);
                    (f32::from(body.left()) + gutter, f32::from(body.top()) + 14.,
                     s.scrollers["tab-groups"].bounds())
                }).unwrap();
                // Root pills stay at the same location on leaf, parent and nested pages.
                for (x, y, expected) in [(90., 0., "A"), (174., 0., "B"), (14., 88., "C"), (90., 0., "A"), (20., 0., "")] {
                    let pos = coords(pills_x + x, pills_y + y);
                    unsafe {
                        SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(pos));
                        SendMessageW(hwnd, WM_LBUTTONUP, None, Some(pos));
                    }
                    cx.update_window(window.into(), |_, w, cx| {
                        let group = &app.read(cx).group;
                        if group != expected {
                            eprintln!("Hosts pill at ({x}, {y}): expected {expected:?}, got {group:?}");
                            std::process::exit(1);
                        }
                        w.refresh();
                        w.draw(cx).clear();
                    }).unwrap();
                }
                let group_row = cx.update_window(window.into(), |_, w, cx| {
                    app.update(cx, |s, cx| {
                        for _ in 0..24 {
                            s.page = Page::Hosts;
                            s.add_tab_group(w, cx);
                        }
                        s.page = Page::Hosts;
                        s.menu = Some((MenuKind::AddCredential, point(px(500.), px(150.))));
                        cx.notify();
                    });
                    w.refresh();
                    w.draw(cx).clear();
                    let scroll = &app.read(cx).scrollers["tab-groups"];
                    if scroll.bounds() != group_bounds || scroll.max_offset().height <= px(1.) {
                        eprintln!("Tab Groups must overflow within the original sidebar viewport");
                        std::process::exit(1);
                    }
                    scroll.scroll_to_bottom();
                    w.refresh();
                    w.draw(cx).clear();
                    let scroll = &app.read(cx).scrollers["tab-groups"];
                    if (scroll.offset().y + scroll.max_offset().height).abs() > px(1.) {
                        eprintln!("Bottom tab group is unreachable");
                        std::process::exit(1);
                    }
                    coords(f32::from(group_bounds.left()) + 22., f32::from(group_bounds.bottom()) - 18.)
                }).unwrap();
                // A right press here would normally open the underlying group's own menu.
                unsafe { SendMessageW(hwnd, WM_RBUTTONDOWN, Some(WPARAM(2)), Some(group_row)); }
                if cx.update(|cx| app.read(cx).menu.is_some()).unwrap() {
                    eprintln!("Right press outside the menu reopened or retained a menu");
                    std::process::exit(1);
                }
                unsafe { SendMessageW(hwnd, WM_RBUTTONUP, None, Some(group_row)); }
                cx.update_window(window.into(), |_, w, cx| {
                    app.update(cx, |s, cx| {
                        s.active_tab_group = 0;
                        s.tab_groups.truncate(1);
                        cx.notify();
                    });
                    w.refresh();
                    w.draw(cx).clear();
                }).unwrap();
                let (left, right, left_press, track, track_end, close) =
                    cx.update_window(window.into(), |_, w, cx| {
                        let (left, right) = app.update(cx, |s, cx| {
                            s.connect(None, w, cx);
                            let left = s.tabs[0].layout.panes()[0];
                            let right = s.spawn_pane(None, w, cx);
                            let tab = &mut s.tabs[0];
                            tab.layout.dock(right, left, super::Side::Right);
                            tab.broadcast.sync_panes([left, right].to_vec());
                            let tab_id = tab.id;
                            s.broadcast_all(tab_id, cx);
                            for id in [left, right] {
                                let mut state = s.panes[&id].session.state.lock().unwrap();
                                state.term.advance_bytes("scrollback\r\n".repeat(240).as_bytes());
                                state.bytes += 240;
                            }
                            cx.notify();
                            (left, right)
                        });
                        w.refresh();
                        w.draw(cx).clear();
                        let s = app.read(cx);
                        let a = s.panes[&left].view.read(cx).pointer_test_state().0;
                        let b = s.panes[&right].view.read(cx).pointer_test_state().0;
                        (left, right, coords(f32::from(a.left())+30., f32::from(a.top())+80.),
                         coords(f32::from(b.right())-3., f32::from(b.bottom())-8.),
                         coords(f32::from(b.right())-3., f32::from(b.top())+8.),
                         coords(f32::from(b.right())-15., f32::from(b.top())-22.))
                    }).unwrap();
                cx.update_window(window.into(), |_, w, cx| {
                    app.update(cx, |s, cx| {
                        s.menu = Some((MenuKind::Tab(s.tabs[0].id), point(px(850.), px(50.))));
                        cx.notify();
                    });
                    w.refresh();
                    w.draw(cx).clear();
                }).unwrap();
                unsafe { SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(left_press)); }
                let dismissed = cx.update(|cx| {
                    let s = app.read(cx);
                    s.menu.is_none() && !s.panes[&left].view.read(cx).pointer_test_state().2
                }).unwrap();
                if !dismissed {
                    eprintln!("Press in terminal did not dismiss menu cleanly");
                    std::process::exit(1);
                }
                unsafe { SendMessageW(hwnd, WM_LBUTTONUP, None, Some(left_press)); }
                // Hidden HWNDs do not present another frame between synchronous messages.
                // Rebuild hitboxes after the menu closes before starting the next gesture.
                cx.update_window(window.into(), |_, w, cx| {
                    w.refresh();
                    w.draw(cx).clear();
                }).unwrap();
                // Simulate a lost release on the left, then a fresh scrollbar gesture on the right.
                unsafe {
                    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(left_press));
                    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(track));
                    SendMessageW(hwnd, WM_MOUSEMOVE, Some(WPARAM(1)), Some(track_end));
                    SendMessageW(hwnd, WM_LBUTTONUP, None, Some(track_end));
                }
                let scrolled = cx.update(|cx| {
                    let s = app.read(cx);
                    let (_, left_offset, left_drag) = s.panes[&left].view.read(cx).pointer_test_state();
                    let (_, right_offset, right_drag) = s.panes[&right].view.read(cx).pointer_test_state();
                    left_offset == 0. && right_offset > 0. && !left_drag && !right_drag
                }).unwrap();
                unsafe {
                    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(left_press));
                    SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(1)), Some(close));
                    SendMessageW(hwnd, WM_LBUTTONUP, None, Some(close));
                }
                let closed = cx.update(|cx| matches!(app.read(cx).confirm,
                    Some(super::Confirm::Close(ref plan)) if plan.scope == super::Scope::Pane(right))).unwrap();
                if !(scrolled && closed) {
                    eprintln!("Right broadcast pane: scrollbar drag={scrolled}, close={closed}");
                    std::process::exit(1);
                }
                cx.update(|cx| cx.quit()).unwrap();
            })
            .detach();
            },
        );
    }
}
