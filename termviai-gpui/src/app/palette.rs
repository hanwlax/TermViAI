use super::*;

pub(super) struct CommandPalette {
    input: Entity<InputState>,
    selected: usize,
    scroll: ScrollHandle,
    return_focus: Option<FocusHandle>,
}

#[derive(Clone)]
enum Command {
    Host(Box<Host>),
    Tab(usize),
    Workspace(usize),
    Page(Page),
    Settings,
    Local,
    Monitor(usize),
    Quick(String),
}
struct Row {
    section: &'static str,
    title: String,
    detail: String,
    badge: String,
    action: Command,
}
fn fuzzy(text: &str, query: &str) -> bool {
    let lower = text.to_lowercase();
    let mut chars = lower.chars();
    query
        .chars()
        .filter(|c| !c.is_whitespace())
        .all(|c| chars.by_ref().any(|x| x == c))
}
impl AppView {
    pub(super) fn split_pane_with_host(
        &mut self,
        host: Option<Host>,
        side: Side,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Page::Terminal(tab_id) = self.page else {
            return;
        };
        let Some(index) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let tab = &self.tabs[index];
        let members = tab.layout.visual_panes();
        let Some(target) = tab
            .zoom
            .or(self.focused.filter(|id| members.contains(id)))
            .or(tab.last_focused.filter(|id| members.contains(id)))
            .or(members.first().copied())
        else {
            return;
        };
        let pane = self.spawn_pane(host, w, cx);
        let tab = &mut self.tabs[index];
        tab.layout.dock(pane, target, side);
        tab.zoom = None;
        tab.last_focused = Some(pane);
        tab.broadcast.sync_panes(tab.layout.visual_panes());
        self.refresh_tab_names();
        cx.notify();
    }
    pub(super) fn open_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let return_focus = if self.tab_picker {
            self.focused
                .and_then(|id| self.panes.get(&id))
                .map(|p| p.view.focus_handle(cx))
        } else {
            w.focused(cx)
        };
        self.tab_picker = false;
        self.menu = None;
        let input = cx.new(|cx| {
            InputState::new(w, cx).placeholder("Search hosts, tabs, workspaces or actions…")
        });
        cx.subscribe(
            &input,
            |s, _, ev: &gpui_component::input::InputEvent, cx| {
                if matches!(ev, gpui_component::input::InputEvent::Change)
                    && let Some(p) = &mut s.palette
                {
                    p.selected = 0;
                    p.scroll.set_offset(point(px(0.), px(0.)));
                    cx.notify();
                }
            },
        )
        .detach();
        input.focus_handle(cx).focus(w);
        self.palette = Some(CommandPalette {
            input,
            selected: 0,
            scroll: ScrollHandle::new(),
            return_focus,
        });
        cx.notify();
    }
    fn close_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.palette.take() {
            if let Some(f) = p.return_focus {
                f.focus(w);
            } else {
                self.focus_active_tab(w, cx);
            }
            cx.notify();
        }
    }
    fn palette_rows(&self, cx: &App) -> Vec<Row> {
        let Some(p) = &self.palette else {
            return vec![];
        };
        let raw = p.input.read(cx).value();
        let raw = raw.trim();
        let query = raw.to_lowercase();
        let mut rows = vec![];
        let mut add = |section, title: String, detail: String, badge: String, action| {
            rows.push(Row {
                section,
                title,
                detail,
                badge,
                action,
            });
        };
        for h in &self.store.hosts {
            let endpoint = h.endpoint();
            if self.matches_host(h, &query, "")
                || fuzzy(&format!("{} {}", h.label, endpoint), &query)
            {
                let badge = if !h.chain.is_empty() || !h.jump_host.is_empty() {
                    "Jump"
                } else {
                    match h.authentication_mode() {
                        Authentication::Key => "SSH Key",
                        Authentication::Identity => "Identity",
                        Authentication::Password => "Password",
                    }
                };
                add(
                    "HOSTS",
                    h.label.clone(),
                    endpoint,
                    badge.into(),
                    Command::Host(Box::new(h.clone())),
                );
            }
        }
        for t in &self.tabs {
            let group = &self.tab_groups[t.group].name;
            let hosts = t
                .layout
                .visual_panes()
                .into_iter()
                .map(|id| self.pane_label(id))
                .collect::<Vec<_>>()
                .join(" · ");
            if fuzzy(&format!("{} {group} {hosts}", t.name), &query) {
                add(
                    "OPEN TABS",
                    t.name.clone(),
                    hosts,
                    group.clone(),
                    Command::Tab(t.id),
                );
            }
        }
        for (id, ws) in self.workspaces.saved.iter().enumerate() {
            if fuzzy(&ws.name, &query) {
                add(
                    "SAVED WORKSPACES",
                    ws.name.clone(),
                    String::new(),
                    String::new(),
                    Command::Workspace(id),
                );
            }
        }
        for (label, action) in [
            ("Hosts", Command::Page(Page::Hosts)),
            ("Monitor", Command::Page(Page::Monitor)),
            ("Port Forwarding", Command::Page(Page::Forwarding)),
            ("Keychain", Command::Page(Page::Keychain)),
            ("Known Hosts", Command::Page(Page::KnownHosts)),
            ("Settings", Command::Settings),
            ("Local terminal", Command::Local),
        ] {
            if fuzzy(label, &query) {
                add(
                    "TOOLS & ACTIONS",
                    label.into(),
                    String::new(),
                    String::new(),
                    action,
                );
            }
        }
        if !query.is_empty() {
            for (id, e) in self.monitor.entries.iter().enumerate() {
                if fuzzy(&format!("{} {}", e.host.label, e.host.address), &query) {
                    add(
                        "TOOLS & ACTIONS",
                        format!("Monitor › {}", e.host.label),
                        e.host.endpoint(),
                        String::new(),
                        Command::Monitor(id),
                    );
                }
            }
            if (raw.contains('@') || raw.contains('.') || raw.contains(':'))
                && !raw.chars().any(char::is_whitespace)
                && !self
                    .store
                    .hosts
                    .iter()
                    .any(|h| h.label.eq_ignore_ascii_case(raw))
                && Host::quick_connect(raw).is_ok()
            {
                add(
                    "QUICK CONNECT",
                    format!("Quick connect: {raw}"),
                    String::new(),
                    String::new(),
                    Command::Quick(raw.into()),
                );
            }
        }
        rows
    }
    fn run_command(
        &mut self,
        command: Command,
        split: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_palette(w, cx);
        match command {
            Command::Host(snapshot) => {
                self.reload_host_store(w, cx);
                if let Some(host) = self.store.current_host(&snapshot).cloned() {
                    if split && matches!(self.page, Page::Terminal(_)) {
                        self.split_pane_with_host(Some(host), Side::Right, w, cx);
                    } else {
                        self.connect(Some(host), w, cx);
                    }
                }
            }
            Command::Tab(id) => self.activate_tab(Page::Terminal(id), w, cx),
            Command::Workspace(id) => {
                if let Some(ws) = self.workspaces.saved.get(id).cloned() {
                    self.restore(ws, w, cx);
                }
            }
            Command::Page(page) => self.activate_tab(page, w, cx),
            Command::Settings => self.open_form(FormKind::Settings, w, cx),
            Command::Local => self.connect(None, w, cx),
            Command::Monitor(id) => {
                self.activate_tab(Page::Monitor, w, cx);
                self.monitor_reason = None;
                self.monitor_detail = Some((id, None, None));
                self.monitor_technical = false;
                self.scrollers["monitor-detail"].set_offset(point(px(0.), px(0.)));
            }
            Command::Quick(raw) => self.quick_connect(&raw, w, cx),
        }
        cx.notify();
    }
    pub(super) fn palette_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.palette.is_none() {
            return false;
        }
        match e.keystroke.key.as_str() {
            "escape" => self.close_palette(w, cx),
            "up" | "down" => {
                let len = self.palette_rows(cx).len();
                let p = self.palette.as_mut().unwrap();
                p.selected = if e.keystroke.key == "up" {
                    p.selected.saturating_sub(1)
                } else {
                    (p.selected + 1).min(len.saturating_sub(1))
                };
                p.scroll.scroll_to_item(p.selected);
                cx.notify();
            }
            "enter" => {
                let index = self.palette.as_ref().unwrap().selected;
                if let Some(row) = self.palette_rows(cx).into_iter().nth(index) {
                    self.run_command(row.action, e.keystroke.modifiers.shift, w, cx);
                }
            }
            _ => return false,
        }
        true
    }
    pub(super) fn palette_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = &self.palette else {
            return div().into_any_element();
        };
        let rows = self.palette_rows(cx);
        let mut section = "";
        let mut list = div()
            .id("palette-results")
            .w_full()
            .max_h(px(430.))
            .overflow_y_scroll()
            .track_scroll(&p.scroll);
        if rows.is_empty() {
            list = list.child(self.muted("No matches").p_3());
        }
        for (i, row) in rows.into_iter().enumerate() {
            let start = section != row.section;
            section = row.section;
            let icon = match &row.action {
                Command::Host(_) | Command::Quick(_) | Command::Local => IconName::SquareTerminal,
                Command::Monitor(_) => IconName::ChartPie,
                _ => IconName::LayoutDashboard,
            };
            let status = if let Command::Tab(id) = &row.action {
                self.tabs
                    .iter()
                    .find(|t| t.id == *id)
                    .map(|t| self.pane_counts(&t.layout.panes()).status())
            } else {
                None
            };
            list = list.child(
                div()
                    .when(start, |d| {
                        d.child(
                            self.muted(row.section)
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .mb_1(),
                        )
                    })
                    .child(
                        div()
                            .id(("command", i))
                            .flex()
                            .items_center()
                            .px(px(14.))
                            .h(px(50.))
                            .mb_1()
                            .rounded(px(8.))
                            .gap_3()
                            .cursor_pointer()
                            .when(i == p.selected, |d| d.bg(self.c(self.col().soft)))
                            .hover(|d| d.bg(self.c(self.col().hover)))
                            .on_mouse_down(MouseButton::Left, preserve_input_focus)
                            .child(
                                Icon::new(icon)
                                    .when(matches!(row.action, Command::Host(_)), |i| {
                                        i.path("termviai/server.svg")
                                    })
                                    .when(
                                        !matches!(
                                            row.action,
                                            Command::Host(_)
                                                | Command::Quick(_)
                                                | Command::Monitor(_)
                                        ),
                                        |i| i.path("termviai/layers.svg"),
                                    )
                                    .size(px(16.)),
                            )
                            .when_some(status, |d, s| {
                                d.child(self.status_dot(self.status_color(s)))
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(row.title),
                            )
                            .when(!row.detail.is_empty(), |d| {
                                d.child(self.mono(row.detail).min_w_0().truncate())
                            })
                            .when(!row.badge.is_empty(), |d| d.child(self.badge(row.badge)))
                            .child(div().flex_1())
                            .when(
                                i == p.selected && matches!(row.action, Command::Host(_)),
                                |d| {
                                    d.child(self.muted(if matches!(self.page, Page::Terminal(_)) {
                                        "↵ New Tab   ⇧↵ Split"
                                    } else {
                                        "↵ New Tab"
                                    }))
                                },
                            )
                            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                s.run_command(row.action.clone(), e.modifiers().shift, w, cx)
                            })),
                    ),
            );
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_center()
            .p_4()
            .child(
                div()
                    .id("palette-dismiss")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(self.theme.scrim())
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, w, cx| {
                            cx.stop_propagation();
                            s.close_palette(w, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|s, _, w, cx| {
                            cx.stop_propagation();
                            s.close_palette(w, cx);
                        }),
                    ),
            )
            .child(
                div()
                    .occlude()
                    .key_context("TermViAICommandPalette")
                    .w(px(624.))
                    .max_h_full()
                    .flex()
                    .flex_col()
                    .px(px(24.))
                    .pt(px(20.))
                    .pb(px(24.))
                    .gap(px(16.))
                    .max_w_full()
                    .rounded(px(style::DIALOG_RADIUS))
                    .bg(self.popup_fill())
                    .border_1()
                    .border_color(self.c(self.col().border_strong))
                    .shadow_lg()
                    .overflow_hidden()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .flex_shrink_0()
                            .mb(px(4.))
                            .child(self.dialog_title("Command palette"))
                            .child(
                                self.close("close-palette")
                                    .size(px(28.))
                                    .on_click(cx.listener(|s, _, w, cx| s.close_palette(w, cx))),
                            ),
                    )
                    .child(
                        div().flex_shrink_0().child(
                            Input::new(&p.input)
                                .min_h(px(22.))
                                .max_h(px(22.))
                                .py_0()
                                .prefix(Icon::new(IconName::Search).size(px(18.))),
                        ),
                    )
                    .child(
                        div()
                            .min_h_0()
                            .relative()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .max_h(px(430.))
                            .child(list.min_h_0())
                            .vertical_scrollbar(&p.scroll),
                    )
                    .child(
                        self.muted("↑ ↓  Navigate      Enter  Open      Esc  Close")
                            .flex_shrink_0(),
                    ),
            )
            .into_any_element()
    }
}
