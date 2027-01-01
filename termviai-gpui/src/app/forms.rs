use super::*;
use anyhow::{Context as _, ensure};
use gpui_component::{
    Disableable,
    button::{Button, ButtonVariants},
    switch::Switch,
};
fn picker_offers_host(
    kind: &FormKind,
    store: &HostStore,
    monitor: &monitor::Monitor,
    host: &Host,
) -> bool {
    match kind {
        FormKind::Existing(target) => store.host_group_id(host) != target,
        FormKind::Monitor => monitor.can_select(host, None),
        FormKind::MonitorReplace(old) => monitor.can_select(host, Some(old)),
        _ => false,
    }
}

fn picker_hosts<'a>(
    kind: &FormKind,
    store: &'a HostStore,
    monitor: &monitor::Monitor,
    query: &str,
) -> (Vec<(String, &'a Host)>, Vec<&'a Host>) {
    let query = query.trim().to_lowercase();
    let mut available = Vec::new();
    let mut monitored = Vec::new();
    for host in &store.hosts {
        let path = store.group_path(store.host_group_id(host));
        if !format!("{} {} {} {path}", host.label, host.address, host.username)
            .to_lowercase()
            .contains(&query)
        {
            continue;
        }
        if picker_offers_host(kind, store, monitor, host) {
            available.push((path, host));
        } else if !matches!(kind, FormKind::Existing(_)) {
            monitored.push(host);
        }
    }
    // The empty path sorts first. Use the original path to break ties between case variants.
    available.sort_by_cached_key(|(path, h)| {
        (
            path.to_lowercase(),
            path.clone(),
            h.label.to_lowercase(),
            &h.label,
        )
    });
    (available, monitored)
}

fn picker_endpoint(host: &Host) -> String {
    if host.username.is_empty() {
        host.endpoint()
    } else {
        format!("{}@{}", host.username, host.endpoint())
    }
}

fn forward_host_detail(host: &Host, store: &HostStore) -> String {
    let path = store.group_path(store.host_group_id(host));
    if path.is_empty() {
        host.endpoint()
    } else {
        format!("{} · {path}", host.endpoint())
    }
}

impl Form {
    fn saved_host_password_ref(&self, cx: &App) -> Option<&str> {
        let FormKind::Host(Some(host)) = &self.kind else {
            return None;
        };
        let id = host.own_credential_ref();
        (self.mode == Authentication::Password
            && !id.is_empty()
            && self.fields["password"].read(cx).text().len() == 0)
            .then_some(id)
    }

    pub(super) fn hide_password_preview(&mut self, w: &mut Window, cx: &App) {
        if let Some((preview, _)) = self.password_preview.take()
            && preview.focus_handle(cx).is_focused(w)
        {
            self.fields["password"].focus_handle(cx).focus(w);
        }
    }

    fn picker_selection_index(&self, host: &Host) -> Option<usize> {
        self.selected.iter().position(|picked| match self.kind {
            FormKind::Existing(_) => picked == host,
            _ => monitor::same_host(picked, host),
        })
    }
}

impl AppView {
    fn validate_form_fields(&self, f: &Form, cx: &Context<Self>) -> BTreeMap<&'static str, String> {
        let mut errors = BTreeMap::new();
        let required: Vec<(&'static str, &'static str)> = match &f.kind {
            FormKind::Host(_) => vec![("address", "Enter an IP address or hostname.")],
            FormKind::Key(_) => vec![
                ("label", "Enter a key name."),
                ("path", "Enter a private key path."),
            ],
            FormKind::Identity(old) => {
                if old.is_none() {
                    vec![
                        ("label", "Enter an identity name."),
                        ("user", "Enter a username."),
                        ("password", "Enter a password."),
                    ]
                } else {
                    vec![
                        ("label", "Enter an identity name."),
                        ("user", "Enter a username."),
                    ]
                }
            }
            FormKind::Group(_)
            | FormKind::RenameWorkspace(_)
            | FormKind::RenameTabGroup(_)
            | FormKind::Rename(_)
            | FormKind::Forward(_) => {
                vec![("label", "Enter a name.")]
            }
            _ => vec![],
        };
        for (key, message) in required {
            let value = self.input(f, key, cx);
            if (key == "password" && value.is_empty())
                || (key != "password" && value.trim().is_empty())
            {
                errors.insert(key, message.into());
            }
        }
        for key in ["port", "remote", "local"] {
            if f.fields.contains_key(key)
                && self
                    .input(f, key, cx)
                    .parse::<u16>()
                    .ok()
                    .filter(|p| *p > 0)
                    .is_none()
            {
                errors.insert(key, "Enter a port from 1 to 65535.".into());
            }
        }
        errors
    }
    pub(super) fn picker_search(&self, f: &Form) -> impl IntoElement + use<> {
        Input::new(&f.fields["search"])
            .min_h(px(22.))
            .max_h(px(22.))
            .py_0()
            .prefix(Icon::new(IconName::Search).size(px(18.)))
            .rounded(px(8.))
            .bg(self.c(self.col().field))
    }

    pub(super) fn host_choice(
        &self,
        id: impl Into<ElementId>,
        host: &Host,
        detail: String,
        selected: bool,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_3()
            .px(px(14.))
            .py_2()
            .border_t_1()
            .border_color(self.c(self.col().line))
            .bg(self.c(if selected {
                self.col().soft
            } else {
                self.col().card
            }))
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(|d| d.bg(self.c(self.col().hover)))
            .focus(|d| d.border_color(self.c(self.col().accent)))
            .child(self.tinted_icon(
                Icon::new(IconName::SquareTerminal).path("termviai/server.svg"),
                self.c(self.col().accent),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(host.label.clone()),
                    )
                    .child(self.muted(detail).truncate()),
            )
            .when(selected, |d| {
                d.child(
                    Icon::new(IconName::Check)
                        .size(px(16.))
                        .text_color(self.c(self.col().accent)),
                )
            })
    }
    pub(super) fn picker_list(&self, height: f32) -> Stateful<Div> {
        div()
            .id("host-choices")
            .w_full()
            .max_h(px(height))
            .flex_shrink_0()
            .border_1()
            .rounded(px(12.))
            .border_color(self.c(self.col().line))
            .flex()
            .flex_col()
            .overflow_y_scroll()
    }
    fn grouped_host_picker(&self, f: &Form, cx: &mut Context<Self>) -> AnyElement {
        let existing = matches!(f.kind, FormKind::Existing(_));
        let replacing = matches!(f.kind, FormKind::MonitorReplace(_));
        let query = self.input(f, "search", cx);
        let (available, added) = picker_hosts(&f.kind, &self.store, &self.monitor, &query);
        let mut body = div()
            .flex()
            .flex_col()
            .gap_4()
            .when(existing || replacing, |d| {
                d.child(self.info_line(
                    if existing {
                        "Selecting hosts moves them out of their current group."
                    } else {
                        "Only this monitor’s host reference will change."
                    },
                    self.c(self.col().blue),
                ))
            })
            .child(div().id("host-picker-search").child(self.picker_search(f)));
        if self.store.hosts.is_empty() {
            body = body.child(
                self.empty_state(
                    IconName::SquareTerminal,
                    "No saved hosts yet",
                    "Add an SSH host in Hosts to get started.",
                )
                .child(
                    self.action_button("picker-create-host", "Add host", IconName::Plus)
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.page = Page::Hosts;
                            s.open_form(FormKind::Host(None), w, cx);
                        })),
                ),
            );
        } else if available.is_empty() {
            body = body.child(if query.trim().is_empty() {
                self.empty_state(
                    IconName::CircleCheck,
                    if existing {
                        "All hosts are already in this group"
                    } else {
                        "All hosts are already monitored"
                    },
                    "Newly saved hosts will appear here.",
                )
            } else {
                self.empty_state(
                    IconName::Search,
                    "No available hosts match",
                    "Try a host name, address, username or group.",
                )
                .child(
                    self.button("picker-clear-search", "Clear search")
                        .on_click(cx.listener(|s, _, w, cx| {
                            if let Some(input) = s
                                .drawer
                                .as_ref()
                                .and_then(|f| f.fields.get("search"))
                                .cloned()
                            {
                                input.update(cx, |i, cx| i.set_value("", w, cx));
                            }
                        })),
                )
            });
        }
        let mut choices = self.picker_list(300.);
        let has_choices = !available.is_empty();
        for (i, (path, h)) in available.into_iter().enumerate() {
            let host = h.clone();
            let selected = f.picker_selection_index(h).is_some();
            let group = if path.is_empty() { "Ungrouped" } else { &path };
            choices = choices.child(
                self.host_choice(
                    ("grouped-host-choice", i),
                    h,
                    format!("{} · {group}", picker_endpoint(h)),
                    selected,
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    let Some(f) = s.drawer.as_ref() else { return };
                    if !s.store.hosts.contains(&host)
                        || !picker_offers_host(&f.kind, &s.store, &s.monitor, &host)
                    {
                        return;
                    }
                    s.edit_form(
                        None,
                        |f| {
                            if matches!(f.kind, FormKind::MonitorReplace(_)) {
                                f.selected = vec![host.clone()];
                            } else if let Some(i) = f.picker_selection_index(&host) {
                                f.selected.remove(i);
                            } else {
                                f.selected.push(host.clone());
                            }
                        },
                        cx,
                    );
                })),
            );
        }
        if has_choices {
            body = body.child(choices);
        }
        if !added.is_empty() {
            body = body.child(
                div().flex().justify_center().child(
                    self.icon_label_button(
                        "monitor-added-disclosure",
                        format!("Already in Monitor · {}", added.len()),
                        if f.show_added {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        },
                    )
                    .bg(transparent_black())
                    .w_full()
                    .h(px(30.))
                    .text_size(px(12.))
                    .border_0()
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.edit_form(None, |f| f.show_added = !f.show_added, cx)
                    })),
                ),
            );
            if f.show_added {
                body = body.children(added.iter().map(|h| {
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .py_2()
                        .child(
                            Icon::new(IconName::Check)
                                .size(px(15.))
                                .text_color(self.c(self.col().green)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(self.muted(h.label.clone()))
                                .child(self.mono(picker_endpoint(h))),
                        )
                        .child(self.muted("Added"))
                }));
            }
        }
        body.into_any_element()
    }

    pub(super) fn make_form(&self, kind: FormKind, w: &mut Window, cx: &mut Context<Self>) -> Form {
        let mut f = Form {
            shortcut_editor: None,
            kind: kind.clone(),
            fields: BTreeMap::new(),
            password_preview: None,
            mode: Authentication::Password,
            keychain: false,
            credentials_expanded: false,
            key: String::new(),
            identity: String::new(),
            group: self.group.clone(),
            chain: Vec::new(),
            legacy_jump: String::new(),
            chain_editor: None,
            auth_hop: 0,
            group_list_open: false,
            highlighted_group: None,
            selected: vec![],
            error: String::new(),
            theme: self.theme,
            local_shell: self.settings.local_shell,
            confirm: self.settings.confirm_close(),
            bell: self.settings.bell(),
            npu_monitor_enabled: self.settings.npu_monitor_enabled,
            network: false,
            retry: true,
            challenges: vec![],
            challenge_stamp: 0,
            show_added: false,
            field_errors: BTreeMap::new(),
        };
        let mut fields: Vec<(&'static str, String, &'static str, bool)> = vec![];
        match &kind {
            FormKind::Host(original) => {
                let h = original.clone().unwrap_or_else(|| Host {
                    port: 22,
                    group_id: self.group.clone(),
                    ..Host::default()
                });
                f.chain = h.chain.clone();
                f.legacy_jump = h.jump_host.clone();
                f.mode = h.authentication_mode();
                f.key = h.key_label.clone();
                f.keychain = !h.key_label.is_empty();
                f.identity = h.identity_id.clone();
                f.group = self.store.host_group_id(&h).to_owned();
                fields = vec![
                    ("label", h.label.clone(), "Host label", false),
                    (
                        "group",
                        self.store.group_path(&f.group),
                        "Search or enter a group name",
                        false,
                    ),
                    (
                        "address",
                        h.address.clone(),
                        "Hostname or IP address",
                        false,
                    ),
                    ("port", h.port.to_string(), "22", false),
                    ("user", h.username.clone(), "Username", false),
                    (
                        "password",
                        String::new(),
                        if h.own_credential_ref().is_empty() {
                            "Password"
                        } else {
                            "••••••••"
                        },
                        true,
                    ),
                    (
                        "key_user",
                        if h.key_username.is_empty() {
                            h.username
                        } else {
                            h.key_username
                        },
                        "Username",
                        false,
                    ),
                    ("path", h.identity_file, "Private key path", false),
                    ("search", String::new(), "Search hosts", false),
                ];
            }
            FormKind::Auth(id) => {
                let session = &self.panes[id].session;
                f.auth_hop = session.auth_view().hop;
                let h = session.route.get(f.auth_hop).cloned().unwrap_or_default();
                f.mode = h.authentication_mode();
                fields = vec![
                    ("user", h.username, "Username", false),
                    ("password", String::new(), "Password", true),
                    ("key_user", h.key_username, "Username", false),
                    ("path", h.identity_file, "Private key path", false),
                    ("search", String::new(), "Search hosts", false),
                ];
                f.key = h.key_label;
                f.identity = h.identity_id;
                f.keychain = true;
            }
            FormKind::Key(k) => {
                fields = vec![
                    (
                        "label",
                        k.as_ref().map(|k| k.label.clone()).unwrap_or_default(),
                        "Key name",
                        false,
                    ),
                    (
                        "path",
                        k.as_ref().map(|k| k.path.clone()).unwrap_or_default(),
                        "Private key path",
                        false,
                    ),
                ];
            }
            FormKind::Identity(i) => {
                fields = vec![
                    (
                        "label",
                        i.as_ref().map(|i| i.label.clone()).unwrap_or_default(),
                        "Identity name",
                        false,
                    ),
                    (
                        "user",
                        i.as_ref().map(|i| i.username.clone()).unwrap_or_default(),
                        "Username",
                        false,
                    ),
                    (
                        "password",
                        String::new(),
                        if i.is_some() {
                            "••••••••"
                        } else {
                            "Password"
                        },
                        true,
                    ),
                ];
            }
            FormKind::Group(parent) => {
                f.group = parent.clone();
                fields.push(("label", String::new(), "Group name", false));
            }
            FormKind::RenameWorkspace(entry) => {
                fields.push(("label", entry.name.clone(), "Workspace name", false))
            }
            FormKind::RenameTabGroup(id) => fields.push((
                "label",
                self.tab_groups[*id].name.clone(),
                "Group name",
                false,
            )),
            FormKind::Settings => {
                fields = vec![
                    (
                        "size",
                        self.settings.terminal_font_size.unwrap_or(12.).to_string(),
                        "Font size (pt)",
                        false,
                    ),
                    (
                        "keepalive",
                        self.settings.keepalive().to_string(),
                        "Seconds · 0 disables",
                        false,
                    ),
                ]
            }
            FormKind::Rename(id) => fields.push((
                "label",
                self.tabs
                    .iter()
                    .find(|t| t.id == *id)
                    .map(|t| t.name.clone())
                    .unwrap_or_default(),
                "Tab name",
                false,
            )),
            FormKind::Existing(group) => {
                f.group = group.clone();
                fields.push(("search", String::new(), "Search hosts", false));
            }
            FormKind::Monitor | FormKind::MonitorReplace(_) => {
                fields.push(("search", String::new(), "Search hosts", false))
            }
            FormKind::Forward(original) => {
                let r = original.clone();
                if let Some(r) = &r {
                    f.selected = self
                        .store
                        .current_host(&r.host)
                        .cloned()
                        .into_iter()
                        .collect();
                    f.network = r.network;
                    f.retry = r.retry;
                }
                fields = vec![
                    (
                        "label",
                        r.as_ref().map(|r| r.name.clone()).unwrap_or_default(),
                        "Service name",
                        false,
                    ),
                    (
                        "remote",
                        r.as_ref()
                            .map(|r| r.remote_port)
                            .unwrap_or(18080)
                            .to_string(),
                        "Remote port",
                        false,
                    ),
                    (
                        "local",
                        r.as_ref().map(|r| r.local_port).unwrap_or(8787).to_string(),
                        "Local port",
                        false,
                    ),
                    ("search", String::new(), "Search all saved hosts", false),
                ];
            }
        }
        for (key, value, placeholder, masked) in fields {
            let input = cx.new(|cx| {
                let mut s = InputState::new(w, cx)
                    .placeholder(placeholder)
                    .masked(masked);
                s.set_value(value, w, cx);
                s
            });
            if key == "group" {
                use gpui_component::input::InputEvent;
                cx.subscribe_in(&input, w, |s, field, event: &InputEvent, w, cx| {
                    let Some(f) = &mut s.drawer else { return };
                    if f.fields.get("group") != Some(&field) {
                        return;
                    }
                    match event {
                        InputEvent::Focus => f.group_list_open = true,
                        InputEvent::Blur => f.group_list_open = false,
                        InputEvent::Change => {
                            // Setting a picked path writes to the same editable input.
                            if !f.group.is_empty()
                                && field.read(cx).value().as_str() == s.store.group_path(&f.group)
                            {
                                return;
                            }
                            f.group.clear();
                            f.group_list_open = field.focus_handle(cx).is_focused(w);
                        }
                        _ => return,
                    }
                    f.highlighted_group = None;
                    s.scrollers["group-picker"].set_offset(point(px(0.), px(0.)));
                    cx.notify();
                })
                .detach();
            }
            cx.observe(&input, |_, _, cx| cx.notify()).detach();
            f.fields.insert(key, input);
        }
        f
    }
    pub(super) fn open_form(&mut self, kind: FormKind, w: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            &kind,
            FormKind::Host(Some(_)) | FormKind::RenameWorkspace(_) | FormKind::Existing(_)
        ) {
            self.host_selection.clear();
        } else {
            self.clear_page_search(w, cx);
        }
        self.menu = None;
        if matches!(kind, FormKind::RenameTabGroup(_)) {
            self.sidebar = true;
        }
        self.scrollers["drawer-scroll"].set_offset(point(px(0.), px(0.)));
        self.drawer = Some(self.make_form(kind, w, cx));
        if let Some(f) = &self.drawer {
            if let Some(first) = f
                .fields
                .get("label")
                .or_else(|| f.fields.get("search"))
                .or_else(|| f.fields.values().next())
            {
                first.focus_handle(cx).focus(w);
            }
        }
        cx.notify();
    }
    pub(super) fn close_form(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = &mut self.drawer {
            if let Some(editor) = &mut f.chain_editor {
                if editor.picks.take().is_none() {
                    f.chain_editor = None;
                }
                cx.notify();
                return;
            }
        }
        if self
            .drawer
            .as_ref()
            .is_some_and(|f| matches!(f.kind, FormKind::Settings))
        {
            self.apply_theme(self.settings.theme, w, cx);
        }
        self.drawer = None;
        cx.notify();
    }
    fn edit_form(
        &mut self,
        pane: Option<usize>,
        change: impl FnOnce(&mut Form),
        cx: &mut Context<Self>,
    ) {
        let f = if let Some(id) = pane {
            self.panes.get_mut(&id).and_then(|p| p.form.as_mut())
        } else {
            self.drawer.as_mut()
        };
        if let Some(f) = f {
            change(f);
        }
        cx.notify();
    }
    fn setting_toggle(
        &self,
        label: &'static str,
        checked: bool,
        set: fn(&mut Form, bool),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(label)
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .min_h(px(52.))
            .gap_2()
            .cursor_pointer()
            .child(div().flex_1().min_w_0().child(label))
            .child(Switch::new(SharedString::from(format!("toggle-{label}"))).checked(checked))
            .on_click(cx.listener(move |s, _, _, cx| s.edit_form(None, |f| set(f, !checked), cx)))
    }
    fn settings_section(&self, title: &'static str, body: Div) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.section_title(title))
            .child(body)
    }
    fn settings_box(&self) -> Div {
        div()
            .w_full()
            .flex()
            .flex_col()
            .px_4()
            .py_4()
            .border_1()
            .rounded(px(12.))
            .border_color(self.c(self.col().line))
            .bg(self.c(self.col().card))
    }
    fn setting_number(
        &self,
        f: &Form,
        key: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let field = &f.fields[key];
        let raw = self.input(f, key, cx);
        let (value, step, min, max) = if key == "size" {
            (
                raw.parse::<f64>().ok().filter(|v| v.is_finite()),
                0.5,
                6.,
                48.,
            )
        } else {
            (raw.parse::<u64>().ok().map(|v| v as f64), 1., 0., 86400.)
        };
        let increment = |increase: bool| {
            let next = value.map(|v| (v + if increase { step } else { -step }).clamp(min, max));
            let direction = if increase { "Increase" } else { "Decrease" };
            let key_id = SharedString::from(format!("{key}-{direction}"));
            let field = field.clone();
            Button::new(key_id)
                .ghost()
                .size(px(28.))
                .icon(if increase {
                    IconName::Plus
                } else {
                    IconName::Minus
                })
                .tooltip(format!("{direction} {label}"))
                .disabled(next.is_none() || next == value)
                .on_click(move |_, w, cx| {
                    if let Some(value) = next {
                        field.update(cx, |i, cx| i.set_value(value.to_string(), w, cx));
                    }
                })
        };
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .min_h(px(52.))
            .justify_between()
            .gap_2()
            .child(label)
            .child(
                div()
                    .id(SharedString::from(format!("stepper-{key}")))
                    .w(px(104.))
                    .h(px(32.))
                    .child(
                        Input::new(field)
                            .rounded(px(8.))
                            .bg(self.c(self.col().field))
                            .prefix(increment(false))
                            .suffix(increment(true))
                            .gap_0()
                            .py_0()
                            .text_size(px(12.)),
                    ),
            )
    }

    // Keep the standard reveal-on-press gesture and mask again on an outside release.
    pub(super) fn reveal_control(&self, field: &Entity<InputState>) -> Div {
        let press = field.clone();
        let release = field.clone();
        let outside = field.clone();
        div().w(px(28.)).flex_shrink_0().child(
            self.icon("toggle-mask", IconName::Eye)
                .relative()
                .left(px(1.))
                .on_mouse_down(MouseButton::Left, move |_, w, cx| {
                    w.prevent_default();
                    press.update(cx, |s, cx| s.set_masked(false, w, cx));
                })
                .on_mouse_up(MouseButton::Left, move |_, w, cx| {
                    release.update(cx, |s, cx| s.set_masked(true, w, cx))
                })
                .on_mouse_up_out(MouseButton::Left, move |_, w, cx| {
                    outside.update(cx, |s, cx| s.set_masked(true, w, cx))
                }),
        )
    }
    fn field(&self, f: &Form, key: &str, label: &str) -> AnyElement {
        let Some(input) = f.fields.get(key) else {
            return div().into_any_element();
        };
        let input = Input::new(input)
            .when(
                matches!(key, "address" | "port" | "local" | "remote" | "path"),
                |i| i.font_family("JetBrains Mono"),
            )
            .when(key == "password", |i| i.suffix(self.reveal_control(input)));
        self.labeled_input(f, key, label, input)
    }

    fn labeled_input(&self, f: &Form, key: &str, label: &str, input: Input) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(label.to_owned()),
            )
            .child(
                input
                    .min_h(px(38.))
                    .rounded(px(8.))
                    .text_size(px(14.))
                    .bg(self.c(self.col().field))
                    .when(f.field_errors.contains_key(key), |i| {
                        i.border_color(self.c(self.col().red))
                    }),
            )
            .when_some(
                f.field_errors
                    .get(key)
                    .filter(|_| key != "port" || !matches!(f.kind, FormKind::Host(_))),
                |d, message| {
                    d.child(
                        self.muted(message.clone())
                            .text_color(self.c(self.col().red)),
                    )
                },
            )
            .into_any_element()
    }

    fn password_field(&self, f: &Form, cx: &mut Context<Self>) -> AnyElement {
        if f.saved_host_password_ref(cx).is_none() {
            return self.field(f, "password", "Password");
        }
        let (input, label, icon, tip) = match &f.password_preview {
            Some((preview, _)) => (
                Input::new(preview).disabled(true),
                "Saved password (read-only)",
                IconName::EyeOff,
                "Hide password",
            ),
            None => (
                Input::new(&f.fields["password"]),
                "Password",
                IconName::Eye,
                "Show saved password",
            ),
        };
        let toggle = Button::new("show-host-password")
            .icon(icon)
            .size(px(28.))
            .ghost()
            .tooltip(tip)
            .on_click(cx.listener(|s, _, w, cx| s.toggle_host_password(w, cx)));
        self.labeled_input(f, "password", label, input.suffix(toggle))
    }

    pub(super) fn toggle_host_password(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = &mut self.drawer else { return };
        if f.password_preview.is_some() {
            f.hide_password_preview(w, cx);
        } else if let Some(id) = f.saved_host_password_ref(cx) {
            match wezterm_ssh::credentials::load(id) {
                Ok(Some(password)) => {
                    let preview = cx.new(|cx| InputState::new(w, cx).default_value(password));
                    preview.focus_handle(cx).focus(w);
                    f.password_preview = Some((preview, Instant::now()));
                }
                Ok(None) => {
                    self.show_toast("Saved password unavailable. Enter a new password.", cx)
                }
                Err(_) => self.show_toast("Could not read the saved password.", cx),
            }
        }
        cx.notify();
    }

    fn authentication_fields(
        &self,
        f: &Form,
        pane: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(if pane.is_some() { 16. } else { 18. }))
                    .text_color(self.theme.secondary())
                    .child("Authentication"),
            )
            .child(
                self.segments().children(
                    [
                        (Authentication::Password, "Password"),
                        (Authentication::Key, "SSH Key"),
                        (Authentication::Identity, "Identity"),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (mode, label))| {
                        self.segment(("auth-mode", i), label, f.mode == mode)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.edit_form(
                                    pane,
                                    |f| {
                                        f.password_preview = None;
                                        f.mode = mode;
                                        f.credentials_expanded = false;
                                    },
                                    cx,
                                )
                            }))
                    }),
                ),
            );
        match f.mode {
            Authentication::Password => {
                body = body
                    .child(self.field(f, "user", "Username"))
                    .child(self.password_field(f, cx))
                    .when(cfg!(target_os = "macos") && pane.is_none(), |d| {
                        d.child(self.info_line(
                            "Password storage is unavailable on this build.",
                            self.c(self.col().blue),
                        ))
                    });
            }
            Authentication::Key => {
                body = body.child(self.field(f, "key_user", "Username")).child(
                    self.segments().children(
                        [(false, "Key path"), (true, "Keychain")]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (keychain, label))| {
                                self.segment(("key-source", i), label, f.keychain == keychain)
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.edit_form(
                                            pane,
                                            |f| {
                                                f.keychain = keychain;
                                                f.credentials_expanded = false;
                                            },
                                            cx,
                                        )
                                    }))
                            }),
                    ),
                );
                if f.keychain {
                    body = body.child(self.credential_picker(f, pane, false, cx));
                } else {
                    body = body.child(self.field(f, "path", "Private key path"));
                }
            }
            Authentication::Identity => {
                body = body.child(self.credential_picker(f, pane, true, cx));
            }
        }
        body.into_any_element()
    }
    pub(super) fn choice(
        &self,
        id: &str,
        title: &str,
        detail: &str,
        selected: bool,
    ) -> Stateful<Div> {
        self.choice_with_colors(id, title, detail, selected, self.col())
    }

    fn choice_with_colors(
        &self,
        id: &str,
        title: &str,
        detail: &str,
        selected: bool,
        colors: &Colors,
    ) -> Stateful<Div> {
        div()
            .id(SharedString::from(id.to_owned()))
            .flex()
            .gap_3()
            .items_center()
            .p_3()
            .rounded_md()
            .border_1()
            .border_color(Colors::color(if selected {
                colors.accent
            } else {
                colors.line
            }))
            .cursor_pointer()
            .hover(|d| d.bg(Colors::color(colors.hover)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(title.to_owned())
                    .when(!detail.is_empty(), |d| {
                        d.child(self.muted(detail.to_owned()).truncate())
                    }),
            )
            .when(selected, |d| {
                d.child(
                    Icon::new(IconName::Check)
                        .size(px(16.))
                        .text_color(Colors::color(colors.accent)),
                )
            })
    }
    fn credential_picker(
        &self,
        f: &Form,
        pane: Option<usize>,
        identity: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, selected) = if identity {
            if self.store.identities.is_empty() {
                return self
                    .compact_state(
                        IconName::CircleUser,
                        "No saved identities",
                        "Add an identity in Keychain to use it here.",
                    )
                    .into_any_element();
            }
            (
                "identity-picker",
                self.store
                    .identities
                    .iter()
                    .find(|v| v.id == f.identity)
                    .map(|v| format!("{} · {}", v.label, v.username))
                    .unwrap_or_else(|| "Choose identity".into()),
            )
        } else {
            if self.store.keys.is_empty() {
                return self
                    .compact_state(
                        IconName::File,
                        "No saved keys",
                        "Add a private key path in Keychain to use it here.",
                    )
                    .into_any_element();
            }
            (
                "key-picker",
                self.store
                    .keys
                    .iter()
                    .find(|k| k.matches_label(&f.key))
                    .map(|k| format!("{} · {}", k.label, k.path))
                    .unwrap_or_else(|| "Choose key".into()),
            )
        };
        let toggle = div()
            .id("credential-selection")
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .h(px(38.))
            .px_3()
            .rounded(px(8.))
            .border_1()
            .border_color(self.c(self.col().border_strong))
            .bg(self.c(self.col().field))
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .focus(|d| d.border_color(self.c(self.col().accent)))
            .child(div().flex_1().min_w_0().truncate().child(selected))
            .child(
                Icon::new(if f.credentials_expanded {
                    IconName::ChevronUp
                } else {
                    IconName::ChevronDown
                })
                .size(px(16.)),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                s.edit_form(
                    pane,
                    |f| f.credentials_expanded = !f.credentials_expanded,
                    cx,
                )
            }));
        let control = div().flex().flex_col().gap_1().child(toggle);
        if !f.credentials_expanded {
            return control.into_any_element();
        }
        let choices = div()
            .id(id)
            .max_h(px(220.))
            .relative()
            .overflow_y_scroll()
            .track_scroll(&self.scrollers[id])
            .vertical_scrollbar(&self.scrollers[id])
            .flex()
            .flex_col()
            .gap_1();
        control
            .child(if identity {
                choices.children(self.store.identities.iter().map(|v| {
                    let key = v.id.clone();
                    self.choice(&key, &v.label, &v.username, f.identity == key)
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.edit_form(
                                pane,
                                |f| {
                                    f.identity = key.clone();
                                    f.credentials_expanded = false;
                                },
                                cx,
                            )
                        }))
                }))
            } else {
                choices.children(self.store.keys.iter().map(|v| {
                    let label = v.label.clone();
                    self.choice(&label, &label, &v.path, v.matches_label(&f.key))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.edit_form(
                                pane,
                                |f| {
                                    f.key = label.clone();
                                    f.credentials_expanded = false;
                                },
                                cx,
                            )
                        }))
                }))
            })
            .into_any_element()
    }
    pub(super) fn form_content(
        &self,
        f: &Form,
        pane: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut body = div().flex().flex_col().gap_4();
        match &f.kind {
            FormKind::Host(_) => {
                body = body
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(self.field(f, "label", "Label")),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("Group"),
                                    )
                                    .child(self.group_picker(f, cx)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .child(self.field(f, "address", "Address")),
                            )
                            .child(
                                div()
                                    .w(px(100.))
                                    .flex_shrink_0()
                                    .child(self.field(f, "port", "Port")),
                            ),
                    )
                    .when_some(f.field_errors.get("port"), |d, message| {
                        d.child(self.info_line(message.clone(), self.c(self.col().red)))
                    })
                    .child(self.chain_section(f, cx))
                    .child(self.authentication_fields(f, pane, cx));
            }
            FormKind::Auth(_) => body = body.child(self.authentication_fields(f, pane, cx)),
            FormKind::Key(_) => {
                body = body.child(self.field(f, "label", "Name")).child(self.field(
                    f,
                    "path",
                    "Private key path",
                ))
            }
            FormKind::Identity(_) => {
                body = body
                    .gap_3()
                    .child(self.field(f, "label", "Name"))
                    .child(self.field(f, "user", "Username"))
                    .child(self.field(f, "password", "Password"))
            }
            FormKind::Group(_)
            | FormKind::RenameWorkspace(_)
            | FormKind::RenameTabGroup(_)
            | FormKind::Rename(_) => body = body.child(self.field(f, "label", "Name")),
            FormKind::Settings => {
                let themes =
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .children(Theme::ALL.into_iter().map(|theme| {
                            let preview = theme.colors();
                            let selected = f.theme == theme;
                            div()
                                .id(theme.label())
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .p(px(10.))
                                .rounded(px(12.))
                                .border_1()
                                .border_color(self.c(if selected {
                                    self.col().accent
                                } else {
                                    self.col().line
                                }))
                                .when(selected, |d| d.bg(self.selection()))
                                .cursor_pointer()
                                .hover(|d| d.border_color(self.c(self.col().accent)))
                                .child(
                                    div()
                                        .h(px(68.))
                                        .w_full()
                                        .rounded(px(7.))
                                        .overflow_hidden()
                                        .flex()
                                        .bg(Colors::color(preview.bg))
                                        .child(
                                            div()
                                                .w(relative(0.24))
                                                .h_full()
                                                .bg(Colors::color(preview.side))
                                                .p_1()
                                                .child(
                                                    div()
                                                        .mt_2()
                                                        .h(px(9.))
                                                        .rounded_sm()
                                                        .bg(Colors::color(preview.soft)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .p_3()
                                                .flex()
                                                .flex_col()
                                                .gap_2()
                                                .children(
                                                    [
                                                        (0.62, preview.text),
                                                        (0.84, preview.muted),
                                                        (0.41, preview.accent),
                                                    ]
                                                    .map(|(width, color)| {
                                                        div()
                                                            .h(px(6.))
                                                            .rounded_sm()
                                                            .w(relative(width))
                                                            .bg(Colors::color(color))
                                                    }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .px_1()
                                        .child(theme.label())
                                        .when(selected, |d| {
                                            d.child(
                                                Icon::new(IconName::CircleCheck)
                                                    .size(px(16.))
                                                    .text_color(self.c(self.col().accent)),
                                            )
                                        }),
                                )
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    if let Some(f) = &mut s.drawer {
                                        f.theme = theme;
                                    }
                                    s.apply_theme(theme, w, cx);
                                }))
                        }));
                let terminal = self
                    .settings_box()
                    .when(!cfg!(windows), |d| {
                        d.child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .min_h(px(52.))
                                .child("Default local shell")
                                .child(self.keycap("/bin/sh")),
                        )
                    })
                    .when(cfg!(windows), |section| {
                        section.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child("Default local shell")
                                .child(
                                    self.segments().children(
                                        [
                                            LocalShell::PowerShell5,
                                            LocalShell::PowerShell7,
                                            LocalShell::Cmd,
                                        ]
                                        .into_iter()
                                        .map(|shell| {
                                            self.segment(
                                                shell.label(),
                                                shell.label(),
                                                f.local_shell == shell,
                                            )
                                            .flex_1()
                                            .on_click(
                                                cx.listener(move |s, _, _, cx| {
                                                    s.edit_form(None, |f| f.local_shell = shell, cx)
                                                }),
                                            )
                                        }),
                                    ),
                                ),
                        )
                    })
                    .child(
                        self.setting_number(f, "size", "Font size (pt)", cx)
                            .min_h(px(57.))
                            .border_t_1()
                            .border_color(self.c(self.col().line)),
                    )
                    .child(
                        self.setting_toggle(
                            "Confirm before closing terminals",
                            f.confirm,
                            |f, on| f.confirm = on,
                            cx,
                        )
                        .border_t_1()
                        .border_color(self.c(self.col().line)),
                    )
                    .child(
                        self.setting_toggle("Terminal bell sound", f.bell, |f, on| f.bell = on, cx)
                            .border_t_1()
                            .border_color(self.c(self.col().line)),
                    );
                let shortcuts = div()
                    .id("open-shortcuts")
                    .py_4()
                    .focusable()
                    .tab_stop(true)
                    .w_full()
                    .min_h(px(48.))
                    .px_4()
                    .flex()
                    .items_center()
                    .gap_3()
                    .rounded_lg()
                    .bg(self.c(self.col().card))
                    .border_1()
                    .border_color(self.c(self.col().line))
                    .cursor_pointer()
                    .hover(|d| d.bg(self.c(self.col().hover)))
                    .focus(|d| d.border_color(self.c(self.col().accent)))
                    .child(
                        self.tinted_icon(Icon::new(IconName::Settings2), self.c(self.col().accent)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("Keyboard shortcuts"),
                            )
                            .child(self.muted("Navigation, terminal panes and clipboard")),
                    )
                    .child(Icon::new(IconName::ChevronRight).size(px(16.)))
                    .on_click(cx.listener(|s, _, w, cx| s.open_shortcuts(w, cx)));
                let connection = self
                    .settings_box()
                    .child(self.setting_number(
                        f,
                        "keepalive",
                        "SSH keepalive interval (seconds)",
                        cx,
                    ))
                    .child(self.muted("0 disables keepalive").pt_1());
                let monitoring = self.settings_box().child(self.setting_toggle(
                    "Enable NPU Monitor",
                    f.npu_monitor_enabled,
                    |f, on| f.npu_monitor_enabled = on,
                    cx,
                ));
                // Flex bases allow both columns to grow, then stack at narrow widths.
                let sections = div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .gap(px(18.))
                    .child(
                        self.settings_section("Terminal", terminal)
                            .flex_basis(px(406.))
                            .flex_grow()
                            .min_w_0(),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(24.))
                            .flex_basis(px(406.))
                            .flex_grow()
                            .min_w_0()
                            .child(self.settings_section("Connection", connection))
                            .child(self.settings_section("Monitoring", monitoring)),
                    );
                body = body
                    .gap(px(24.))
                    .child(self.settings_section("Appearance", themes))
                    .child(sections)
                    .child(shortcuts.mt(px(-4.)));
            }
            FormKind::Existing(_) | FormKind::Monitor | FormKind::MonitorReplace(_) => {
                body = body.child(self.grouped_host_picker(f, cx));
            }
            FormKind::Forward(_) => {
                body = body
                    .child(self.field(f, "label", "Service name"))
                    .child(
                        div()
                            .flex()
                            .gap(px(10.))
                            .child(div().flex_1().child(self.field(f, "remote", "Remote port")))
                            .child(div().flex_1().child(self.field(f, "local", "Local port"))),
                    )
                    .child(
                        self.mono(format!(
                            "{}:{} → This computer · 127.0.0.1:{}",
                            f.selected
                                .first()
                                .and_then(|h| self.store.current_host(h))
                                .map(|h| h.label.as_str())
                                .unwrap_or("Remote host"),
                            self.input(f, "remote", cx),
                            self.input(f, "local", cx)
                        ))
                        .p_3()
                        .rounded(px(8.))
                        .bg(self.c(self.col().field)),
                    );
                body = body
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(self.setting_toggle(
                                "Allow network access to remote port",
                                f.network,
                                |f, v| f.network = v,
                                cx,
                            ))
                            .child(self.setting_toggle(
                                "Automatically reconnect",
                                f.retry,
                                |f, v| f.retry = v,
                                cx,
                            )),
                    )
                    .child(div().id("host-picker-search").child(self.picker_search(f)));
                let query = self.input(f, "search", cx).to_lowercase();
                body = body.child(
                    self.picker_list(150.).children(
                        self.store
                            .hosts
                            .iter()
                            .filter(|h| {
                                format!("{} {}", h.label, h.address)
                                    .to_lowercase()
                                    .contains(&query)
                            })
                            .enumerate()
                            .map(|(i, h)| {
                                let host = h.clone();
                                let selected = f
                                    .selected
                                    .iter()
                                    .any(|snapshot| self.store.current_host(snapshot) == Some(h));
                                self.host_choice(
                                    ("select-host", i),
                                    h,
                                    forward_host_detail(h, &self.store),
                                    selected,
                                )
                                .on_click(cx.listener(
                                    move |s, _, _, cx| {
                                        s.edit_form(
                                            None,
                                            |f| {
                                                f.selected = vec![host.clone()];
                                            },
                                            cx,
                                        )
                                    },
                                ))
                            }),
                    ),
                );
            }
        }
        if !f.error.is_empty() {
            body = body.child(self.notice(
                if matches!(f.kind, FormKind::Auth(_)) {
                    "Authentication needs attention"
                } else {
                    "Could not save changes"
                },
                f.error.clone(),
            ));
        }
        body.into_any_element()
    }
    fn matching_groups(&self, f: &Form, cx: &App) -> Vec<(String, String)> {
        let query = if f.group.is_empty() {
            f.fields["group"].read(cx).value().trim().to_lowercase()
        } else {
            String::new()
        };
        let mut options: Vec<_> = self
            .store
            .groups
            .iter()
            .map(|g| (g.id.clone(), self.store.group_path(&g.id)))
            .filter(|(_, path)| path.to_lowercase().contains(&query))
            .collect();
        options.sort_by_cached_key(|(_, path)| path.to_lowercase());
        options
    }

    pub(super) fn pick_host_group(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = &mut self.drawer {
            let path = self.store.group_path(id);
            f.group = id.to_owned();
            f.fields["group"].update(cx, |input, cx| input.set_value(path, w, cx));
            f.group_list_open = false;
            f.highlighted_group = None;
            cx.notify();
        }
    }

    pub(super) fn host_group_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(f) = &self.drawer else { return false };
        let Some(input) = f.fields.get("group") else {
            return false;
        };
        if !input.focus_handle(cx).is_focused(w) {
            return false;
        }
        match key {
            "up" | "down" => {
                let count = self.matching_groups(f, cx).len();
                let next = match (count, f.highlighted_group, key) {
                    (0, _, _) => None,
                    (_, Some(i), "up") => Some(i.saturating_sub(1)),
                    (_, Some(i), _) => Some((i + 1).min(count - 1)),
                    (_, None, "up") => Some(count - 1),
                    _ => Some(0),
                };
                if let Some(i) = next {
                    self.scrollers["group-picker"].scroll_to_item(i);
                }
                self.edit_form(
                    None,
                    |f| {
                        f.group_list_open = true;
                        f.highlighted_group = next;
                    },
                    cx,
                );
            }
            "escape" | "enter" if f.group_list_open => {
                if key == "enter"
                    && let Some(index) = f.highlighted_group
                    && let Some((id, _)) = self.matching_groups(f, cx).get(index)
                {
                    self.pick_host_group(id, w, cx);
                } else {
                    self.edit_form(
                        None,
                        |f| {
                            f.group_list_open = false;
                            f.highlighted_group = None;
                        },
                        cx,
                    );
                }
            }
            _ => return false,
        }
        true
    }

    fn group_picker(&self, f: &Form, cx: &mut Context<Self>) -> AnyElement {
        let field = &f.fields["group"];
        let toggle = self
            .icon("host-group-toggle", IconName::ChevronDown)
            .relative()
            .left(px(7.))
            .on_mouse_down(MouseButton::Left, preserve_input_focus)
            .on_click(cx.listener(|s, _, w, cx| {
                cx.stop_propagation();
                if let Some(f) = &mut s.drawer {
                    f.group_list_open = !f.group_list_open;
                    f.highlighted_group = None;
                    f.fields["group"].focus_handle(cx).focus(w);
                    cx.notify();
                }
            }));
        let input = Input::new(field)
            .min_h(px(38.))
            .rounded(px(8.))
            .suffix(div().w(px(28.)).flex_shrink_0().child(toggle))
            .bg(self.c(self.col().field));
        div()
            .id("host-group-combobox")
            .key_context("TermViAIHostGroup")
            .relative()
            .child(input)
            .on_click(cx.listener(|s, _, _, cx| {
                if let Some(f) = &mut s.drawer
                    && !f.group_list_open
                {
                    f.group_list_open = true;
                    cx.notify();
                }
            }))
            .when(f.group_list_open, |d| {
                let groups = self.matching_groups(f, cx);
                let empty = groups.is_empty();
                let list = div()
                    .id("group-picker")
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scrollers["group-picker"])
                    .flex()
                    .flex_col()
                    .children(groups.into_iter().enumerate().map(|(index, (id, path))| {
                        div()
                            .id(("group-option", index))
                            .flex_shrink_0()
                            .h(px(30.))
                            .px_2()
                            .flex()
                            .items_center()
                            .gap_2()
                            .rounded_md()
                            .cursor_pointer()
                            .when(f.highlighted_group == Some(index), |d| {
                                d.bg(self.c(self.col().soft))
                            })
                            .hover(|d| d.bg(self.c(self.col().hover)))
                            .child(div().flex_1().truncate().child(path))
                            .when(f.group == id, |d| {
                                d.child(Icon::new(IconName::Check).size(px(14.)))
                            })
                            .on_mouse_down(MouseButton::Left, preserve_input_focus)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                cx.stop_propagation();
                                s.pick_host_group(&id, w, cx);
                            }))
                    }))
                    .when(empty, |d| {
                        d.child(
                            self.muted(if field.read(cx).value().trim().is_empty() {
                                "Type a name to create a group."
                            } else {
                                "Save to create this group."
                            })
                            .px_2()
                            .py_1(),
                        )
                    });
                // Group shares the first row with Label. Open the list below the field.
                d.child(deferred(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(relative(1.))
                        .occlude()
                        .bg(self.c(self.col().card))
                        .rounded_md()
                        .border_1()
                        .border_color(self.c(self.col().line))
                        .shadow_md()
                        .p_1()
                        .child(list)
                        .vertical_scrollbar(&self.scrollers["group-picker"]),
                ))
            })
            .into_any_element()
    }

    pub(super) fn inline_credential(&self, cx: &mut Context<Self>) -> AnyElement {
        let f = self.drawer.as_ref().unwrap();
        let (title, delete) = match &f.kind {
            FormKind::Key(key) => ("Key", key.clone().map(Confirm::Key)),
            FormKind::Identity(identity) => ("Identity", identity.clone().map(Confirm::Identity)),
            _ => return div().into_any_element(),
        };
        div()
            .w_full()
            .min_w_0()
            .rounded_lg()
            .border_1()
            .border_color(self.c(self.col().accent))
            .bg(self.selection())
            .p_4()
            .flex()
            .flex_col()
            .gap(px(if matches!(f.kind, FormKind::Identity(_)) {
                11.
            } else {
                10.
            }))
            .child(self.section_title(format!(
                "{} {title}",
                if delete.is_some() { "Edit" } else { "Add" }
            )))
            .child(self.form_content(f, None, cx))
            .when(
                cfg!(target_os = "macos") && matches!(f.kind, FormKind::Identity(_)),
                |d| d.child(div().mt(px(19.)).mb(px(1.)).child(self.credential_note())),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .when_some(delete, |d, action| {
                        d.child(
                            self.ghost_button("delete-credential", "Delete")
                                .text_color(self.c(self.col().red))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.confirm = Some(action.clone());
                                    cx.notify();
                                })),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        self.ghost_button("cancel-credential", "Cancel")
                            .on_click(cx.listener(|s, _, w, cx| s.close_form(w, cx))),
                    )
                    .child(
                        self.primary_button("save-credential", "Save")
                            .on_click(cx.listener(|s, _, w, cx| s.save_form(w, cx))),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn drawer_view(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(f) = &self.drawer else {
            return div().into_any_element();
        };
        if matches!(f.kind, FormKind::Key(_) | FormKind::Identity(_)) {
            return div().into_any_element();
        }
        if matches!(f.kind, FormKind::Settings) {
            if let Some(editor) = &f.shortcut_editor {
                return self.shortcut_page(editor, window, cx);
            }
            let header = self.tool_header(window).pb(px(24.)).child(
                self.page_title(
                    "Settings",
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            self.ghost_button("cancel", "Cancel")
                                .on_click(cx.listener(|s, _, w, cx| s.close_form(w, cx))),
                        )
                        .child(
                            self.primary_button("save", "Save")
                                .on_click(cx.listener(|s, _, w, cx| s.save_form(w, cx))),
                        ),
                ),
            );
            let body = self
                .tool_content(window)
                .child(self.form_content(f, None, cx));
            return self
                .tool_page("drawer-scroll", header, body)
                .into_any_element();
        }
        let group_title;
        let title = match &f.kind {
            FormKind::Host(_) if f.chain_editor.as_ref().is_some_and(|e| e.picks.is_some()) => {
                "Add a Host"
            }
            FormKind::Host(_) if f.chain_editor.is_some() => "Host Chaining",
            FormKind::Host(Some(_)) => "Edit Host",
            FormKind::Host(None) => "Add Host",
            FormKind::Key(Some(_)) => "Edit Key",
            FormKind::Key(None) => "Add Key",
            FormKind::Identity(Some(_)) => "Edit Identity",
            FormKind::Identity(None) => "Add Identity",
            FormKind::Group(_) => "Add Group",
            FormKind::RenameTabGroup(_) => "Rename Tab Group",
            FormKind::RenameWorkspace(_) => "Rename Workspace",
            FormKind::Settings => "Settings",
            FormKind::Rename(_) => "Rename Tab",
            FormKind::Existing(id) => {
                group_title = self.store.group(id).map(|g| format!("Add to {}", g.name));
                group_title.as_deref().unwrap_or("Add Existing Hosts")
            }
            FormKind::Monitor => "Add to Monitor",
            FormKind::MonitorReplace(_) => "Choose current host",
            FormKind::Forward(Some(_)) => "Edit Service",
            FormKind::Forward(None) => "Add Service",
            _ => "Authentication",
        };
        let host_picker = matches!(
            f.kind,
            FormKind::Existing(_) | FormKind::Monitor | FormKind::MonitorReplace(_)
        );
        let selected_count = f
            .selected
            .iter()
            .filter(|h| {
                self.store.hosts.contains(h)
                    && picker_offers_host(&f.kind, &self.store, &self.monitor, h)
            })
            .count();
        let save_enabled = (!host_picker || selected_count > 0)
            && !f
                .chain_editor
                .as_ref()
                .and_then(|e| e.picks.as_ref())
                .is_some_and(Vec::is_empty);
        let save_label = if let Some(picks) = f.chain_editor.as_ref().and_then(|e| e.picks.as_ref())
        {
            format!(
                "Add {} {}",
                picks.len(),
                if picks.len() == 1 { "host" } else { "hosts" }
            )
        } else if matches!(f.kind, FormKind::MonitorReplace(_)) {
            "Use host".to_owned()
        } else if host_picker {
            format!(
                "Add {selected_count} {}",
                if selected_count == 1 { "host" } else { "hosts" }
            )
        } else {
            "Save".to_owned()
        };
        let delete = match &f.kind {
            FormKind::Key(Some(k)) => Some(Confirm::Key(k.clone())),
            FormKind::Identity(Some(i)) => Some(Confirm::Identity(i.clone())),
            FormKind::Host(Some(h)) if f.chain_editor.is_none() => Some(Confirm::Host(h.clone())),
            FormKind::Forward(Some(r)) => Some(Confirm::Forward(r.id.clone())),
            _ => None,
        };
        let (width, height): (f32, f32) = match f.kind {
            FormKind::Group(_)
            | FormKind::RenameTabGroup(_)
            | FormKind::RenameWorkspace(_)
            | FormKind::Rename(_) => (400., 223.),
            FormKind::Host(_) if f.chain_editor.is_none() => {
                let fields = match f.mode {
                    Authentication::Identity => 527.,
                    Authentication::Password => 685.,
                    Authentication::Key => 677.,
                };
                (
                    560.,
                    fields + if f.field_errors.is_empty() { 0. } else { 60. },
                )
            }
            FormKind::Forward(_) => (552., 685.),
            FormKind::Host(_) if f.chain_editor.as_ref().is_some_and(|e| e.picks.is_none()) => {
                (520., 400.)
            }
            FormKind::Host(_) => (552., 497.),
            FormKind::Existing(_) => (552., 494.),
            FormKind::Monitor => (552., 543.),
            FormKind::MonitorReplace(_) => (552., 557.),
            _ => (552., 620.),
        };
        let panel = div()
            .id("drawer-panel")
            .relative()
            .flex_shrink_0()
            .occlude()
            .w(px(width.min(f32::from(window.viewport_size().width) - 40.)))
            .h(px(
                height.min(f32::from(window.viewport_size().height) - 40.)
            ))
            .bg(self.c(self.col().elevated))
            .rounded(px(style::DIALOG_RADIUS))
            .border_1()
            .border_color(self.c(self.col().border_strong))
            .shadow_lg()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(24.))
                    .pt(px(20.))
                    .pb(px(16.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(title.to_owned()),
                    )
                    .child(
                        self.close("close-drawer")
                            .size(px(28.))
                            .on_click(cx.listener(|s, _, w, cx| s.close_form(w, cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        div()
                            .id("drawer-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scrollers["drawer-scroll"])
                            .child(div().px(px(24.)).pt_1().pb_5().child(
                                if let Some(editor) = &f.chain_editor {
                                    self.chain_editor_view(f, editor, cx)
                                } else {
                                    self.form_content(f, None, cx)
                                },
                            )),
                    )
                    // Keep the scrollbar overlay out of the measured scroll content.
                    .vertical_scrollbar(&self.scrollers["drawer-scroll"]),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(24.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(self.c(self.col().line))
                    .flex_shrink_0()
                    .when_some(delete, |d, action| {
                        d.child(
                            self.ghost_button("delete-item", "Delete")
                                .text_color(self.c(self.col().red))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.confirm = Some(action.clone());
                                    cx.notify();
                                })),
                        )
                    })
                    .when(
                        f.chain_editor.as_ref().is_some_and(|e| {
                            e.picks.is_none() && (!e.chain.is_empty() || !e.legacy.is_empty())
                        }),
                        |d| {
                            d.child(
                                self.ghost_button("clear-chain", "Clear chain")
                                    .text_color(self.c(self.col().red))
                                    .on_click(cx.listener(|s, _, _, cx| {
                                        s.edit_chain_form(
                                            |f| {
                                                if let Some(e) = &mut f.chain_editor {
                                                    e.chain.clear();
                                                    e.legacy.clear();
                                                }
                                            },
                                            cx,
                                        )
                                    })),
                            )
                        },
                    )
                    .when(host_picker, |d| {
                        d.child(self.muted(format!("{selected_count} selected")))
                    })
                    .child(div().flex_1())
                    .child(
                        self.ghost_button("cancel", "Cancel")
                            .on_click(cx.listener(|s, _, w, cx| s.close_form(w, cx))),
                    )
                    .child(
                        self.primary_button("save", save_label)
                            .when(!save_enabled, |d| d.opacity(0.45).cursor_default())
                            .on_click(cx.listener(move |s, _, w, cx| {
                                if save_enabled {
                                    s.save_form(w, cx);
                                }
                            })),
                    ),
            );
        // Offscreen comparisons use the final, settled frame.
        let panel = if !cfg!(feature = "ux-audit") && super::chaining::ui_animation_enabled() {
            panel
                .with_animation(
                    "inspector-open",
                    Animation::new(Duration::from_millis(160)).with_easing(ease_out_quint()),
                    |panel, progress| panel.top(px(8. * (1. - progress))),
                )
                .into_any_element()
        } else {
            panel.into_any_element()
        };
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_center()
            .child(
                div()
                    .id("form-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(self.theme.scrim())
                    .on_click(cx.listener(|s, _, w, cx| s.close_form(w, cx))),
            )
            .overflow_hidden()
            .child(panel)
            .into_any_element()
    }
    fn rename_saved_workspace(&mut self, id: &str, name: &str) -> anyhow::Result<()> {
        self.workspaces.rename_saved(id, name)?;
        for tab in self
            .tabs
            .iter_mut()
            .filter(|t| t.saved.as_deref() == Some(id))
        {
            tab.name = name.trim().to_owned();
            tab.custom_name = true;
        }
        Ok(())
    }

    pub(super) fn save_form(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self
            .drawer
            .as_ref()
            .is_some_and(|f| f.chain_editor.is_some())
        {
            self.accept_chain_editor(cx);
            return;
        }
        let Some(f) = self.drawer.clone() else { return };
        if matches!(
            f.kind,
            FormKind::Existing(_) | FormKind::Monitor | FormKind::MonitorReplace(_)
        ) && f.selected.is_empty()
        {
            return;
        }
        let errors = self.validate_form_fields(&f, cx);
        if let Some(form) = &mut self.drawer {
            form.field_errors = errors.clone();
            form.error.clear();
        }
        if let Some(key) = errors.keys().next() {
            if let Some(input) = f.fields.get(key) {
                input.focus_handle(cx).focus(w);
            }
            cx.notify();
            return;
        }
        let result = (|| -> anyhow::Result<()> {
            match &f.kind {
                FormKind::Host(original) => {
                    let mut h = original.clone().unwrap_or_default();
                    h.label = self.input(&f, "label", cx);
                    h.address = self.input(&f, "address", cx);
                    h.chain = f.chain.clone();
                    h.jump_host = f.legacy_jump.clone();
                    h.chain_id = original
                        .as_ref()
                        .map(Host::chain_key)
                        .unwrap_or_else(new_credential_id);
                    h.port = self
                        .input(&f, "port", cx)
                        .parse()
                        .context("Port must be 1–65535")?;
                    h.authentication = Some(f.mode);
                    // Each editor section owns only its own credential slot.
                    match f.mode {
                        Authentication::Password => h.username = self.input(&f, "user", cx),
                        Authentication::Key => {
                            h.key_username = self.input(&f, "key_user", cx);
                            if f.keychain {
                                h.key_label = f.key.clone();
                                h.identity_file.clear();
                            } else {
                                h.key_label.clear();
                                h.identity_file = self.input(&f, "path", cx);
                            }
                        }
                        Authentication::Identity => h.identity_id = f.identity.clone(),
                    }
                    h.validate()?;
                    if f.mode != Authentication::Password {
                        let mut check = h.clone();
                        check.resolve_identity(&self.store)?;
                    }
                    let password = self.input(&f, "password", cx);
                    let created = if f.mode == Authentication::Password && !password.is_empty() {
                        let id = new_credential_id();
                        wezterm_ssh::credentials::save(&id, &password, true)?;
                        h.credential_id = id.clone();
                        h.session_credential.clear();
                        Some(id)
                    } else {
                        None
                    };
                    let group_text = self.input(&f, "group", cx);
                    let selected =
                        !f.group.is_empty() && self.store.group_path(&f.group) == group_text;
                    let result = self.change_store(w, cx, |s| {
                        if selected {
                            ensure!(
                                s.group(&f.group).is_some(),
                                "Group changed or deleted; choose it again"
                            );
                            h.group_id = f.group.clone();
                            h.group = s.group_path(&f.group);
                        } else {
                            s.assign_host_group(&mut h, &group_text, original.as_ref())?;
                        }
                        if let Some(original) = original {
                            if original.chain_id.is_empty()
                                && s.hosts
                                    .iter()
                                    .filter(|entry| entry.chain_key() == h.chain_id)
                                    .take(2)
                                    .count()
                                    > 1
                            {
                                h.chain_id = new_credential_id();
                            }
                        }
                        let chain_key = h.chain_key();
                        if let Some(original) = original {
                            let i = s
                                .hosts
                                .iter()
                                .position(|x| x == original)
                                .context("Host changed; reopen Edit Host")?;
                            s.hosts[i] = h;
                        } else {
                            s.hosts.push(h);
                        }
                        s.validate_chain_dependents(&chain_key)
                    });
                    if result.is_err() {
                        if let Some(id) = created {
                            let _ = wezterm_ssh::credentials::delete(&id);
                        }
                    }
                    result?;
                }
                FormKind::Key(original) => {
                    let label = self.input(&f, "label", cx);
                    let path = self.input(&f, "path", cx);
                    self.change_store(w, cx, |s| s.save_key(original.as_ref(), &label, &path))?;
                }
                FormKind::Identity(original) => {
                    let label = self.input(&f, "label", cx);
                    let username = self.input(&f, "user", cx);
                    let password = self.input(&f, "password", cx);
                    ensure!(
                        !label.trim().is_empty() && !username.trim().is_empty(),
                        "Enter a name and username"
                    );
                    ensure!(
                        original.is_some() || !password.is_empty(),
                        "Enter a password"
                    );
                    let mut i = original.clone().unwrap_or_else(|| Identity {
                        id: new_credential_id(),
                        ..Identity::default()
                    });
                    i.label = label;
                    i.username = username;
                    if !password.is_empty() {
                        i.credential_revision = i.credential_revision.wrapping_add(1);
                    }
                    // Persistent identity updates share their established credential reference.
                    let old = if !password.is_empty() {
                        wezterm_ssh::credentials::load(&i.id)?
                    } else {
                        None
                    };
                    if !password.is_empty() {
                        wezterm_ssh::credentials::save(&i.id, &password, true)?;
                    }
                    let result = self.change_store(w, cx, |s| {
                        if let Some(old) = original {
                            let n = s
                                .identities
                                .iter()
                                .position(|x| x == old)
                                .context("Identity changed; reopen it")?;
                            s.identities[n] = i.clone();
                        } else {
                            s.identities.push(i.clone());
                        }
                        Ok(())
                    });
                    if result.is_err() && !password.is_empty() {
                        if let Some(old) = old {
                            let _ = wezterm_ssh::credentials::save(&i.id, &old, true);
                        } else {
                            let _ = wezterm_ssh::credentials::delete(&i.id);
                        }
                    }
                    result?;
                }
                FormKind::Group(parent) => {
                    let name = self.input(&f, "label", cx);
                    self.change_store(w, cx, |s| s.add_group(&name, parent).map(|_| ()))?;
                }
                FormKind::RenameWorkspace(entry) => {
                    let name = self.input(&f, "label", cx);
                    self.rename_saved_workspace(&entry.id, &name)?;
                }
                FormKind::RenameTabGroup(id) => {
                    let name = self.input(&f, "label", cx);
                    let name = name.trim();
                    ensure!(name.chars().count() <= 24, "Use at most 24 characters");
                    ensure!(
                        !self
                            .tab_groups
                            .iter()
                            .enumerate()
                            .any(|(other, group)| { other != *id && group.name == name }),
                        "A tab group with this name already exists"
                    );
                    let group = &mut self.tab_groups[*id];
                    if let Some(saved_id) = &group.saved_id {
                        if self
                            .workspaces
                            .tab_groups
                            .iter()
                            .any(|saved| &saved.id == saved_id)
                        {
                            self.workspaces.rename_tab_group(saved_id, name)?;
                        } else {
                            group.saved_id = None;
                        }
                    }
                    group.name = name.to_owned();
                }
                FormKind::Existing(group) => {
                    ensure!(
                        !group.is_empty(),
                        "Choose a group before adding existing hosts"
                    );
                    self.change_store(w, cx, |s| s.move_hosts_to_group(&f.selected, group))?;
                }
                FormKind::Settings => {
                    let mut s = self.settings.clone();
                    s.terminal_font_size = Some(
                        self.input(&f, "size", cx)
                            .parse()
                            .context("Enter a font size")?,
                    );
                    s.ssh_keepalive_interval_seconds = Some(
                        self.input(&f, "keepalive", cx)
                            .parse()
                            .context("Enter a keepalive interval")?,
                    );
                    s.theme = f.theme;
                    s.local_shell = f.local_shell;
                    s.confirm_close_tabs = Some(f.confirm);
                    s.audible_bell = Some(f.bell);
                    s.npu_monitor_enabled = f.npu_monitor_enabled;
                    s.save()?;
                    if self.settings.npu_monitor_enabled && !s.npu_monitor_enabled {
                        self.monitor.suspend();
                        self.monitor_detail = None;
                        self.monitor_reason = None;
                        self.monitor_technical = false;
                    }
                    self.settings = s;
                    if self.page == Page::Monitor && !self.settings.npu_monitor_enabled {
                        self.activate_tab(Page::Hosts, w, cx);
                    }
                    for p in self.panes.values() {
                        p.view.update(cx, |v, cx| {
                            v.appearance(self.settings.font_size(), self.theme, cx)
                        });
                    }
                }
                FormKind::Rename(id) => {
                    let name = self.input(&f, "label", cx);
                    ensure!(!name.trim().is_empty(), "Enter a tab name");
                    let t = self
                        .tabs
                        .iter_mut()
                        .find(|t| t.id == *id)
                        .context("Tab closed")?;
                    if let Some(saved_id) = t.saved.clone().filter(|id| {
                        self.workspaces
                            .saved
                            .iter()
                            .any(|workspace| workspace.id == *id)
                    }) {
                        self.rename_saved_workspace(&saved_id, &name)?;
                    } else {
                        t.saved = None;
                        t.name = name.trim().to_owned();
                        t.custom_name = true;
                    }
                }
                FormKind::Monitor => {
                    self.reload_host_store(w, cx);
                    ensure!(!f.selected.is_empty(), "Choose at least one host");
                    let selected = f
                        .selected
                        .iter()
                        .map(|h| self.store.current_host(h).cloned())
                        .collect::<Option<Vec<_>>>()
                        .context("A selected host was removed. Choose a current host.")?;
                    let old_len = self.monitor.entries.len();
                    for host in selected {
                        self.monitor.add(host);
                    }
                    if let Err(e) = self.monitor.save() {
                        self.monitor.entries.truncate(old_len);
                        return Err(e);
                    }
                }
                FormKind::MonitorReplace(original) => {
                    self.reload_host_store(w, cx);
                    let host = f
                        .selected
                        .first()
                        .and_then(|h| self.store.current_host(h))
                        .context("Choose a current host")?;
                    self.monitor.replace_host(original, host.clone())?;
                    self.monitor_reason = None;
                    self.monitor_technical = false;
                }
                FormKind::Forward(old) => {
                    let host = f
                        .selected
                        .first()
                        .and_then(|h| self.store.current_host(h))
                        .cloned()
                        .context("Choose a current host")?;
                    let mut r = old
                        .clone()
                        .unwrap_or_else(|| forwarding::Rule::new(host.clone()));
                    r.host = host;
                    r.name = self.input(&f, "label", cx);
                    r.remote_port = self
                        .input(&f, "remote", cx)
                        .parse()
                        .context("Enter a valid remote port")?;
                    r.local_port = self
                        .input(&f, "local", cx)
                        .parse()
                        .context("Enter a valid local port")?;
                    r.network = f.network;
                    r.retry = f.retry;
                    forwarding::manager().lock().unwrap().save(r)?;
                }
                FormKind::Auth(_) => {}
            }
            Ok(())
        })();
        match result {
            Ok(()) => self.drawer = None,
            Err(e) => {
                if let Some(f) = &mut self.drawer {
                    f.error = format!("{e:#}");
                }
            }
        }
        let _ = w;
        cx.notify();
    }
}

#[cfg(test)]
mod host_picker_tests {
    use super::{
        FormKind, Host, HostStore, forward_host_detail, monitor, picker_endpoint, picker_hosts,
    };

    #[test]
    fn existing_picker_excludes_target_and_searches_sorted_source_groups() {
        let mut store = HostStore::default();
        let target = store.add_group("HiDevLab", "").unwrap();
        let cloud = store.add_group("HW Cloud", "").unwrap();
        let nested = store.add_group("West", &cloud).unwrap();
        let blue = store.add_group("blue-c-4", "").unwrap();
        for (name, group, endpoint) in [
            ("zeta", blue.as_str(), "192.0.2.4"),
            ("hidden", target.as_str(), "192.0.2.5"),
            ("worker", nested.as_str(), "ops@[2001:db8::1]:2222"),
            ("Zulu", "", "172.30.250.2"),
            ("alpha", blue.as_str(), "192.0.2.6"),
        ] {
            let mut host = Host::quick_connect(endpoint).unwrap();
            host.label = name.into();
            host.group_id = group.into();
            store.hosts.push(host);
        }
        let mut monitor = monitor::Monitor::default();
        monitor.add(store.hosts[3].clone());
        let kind = FormKind::Existing(target.clone());
        for (query, expected) in [
            ("", vec!["Zulu", "alpha", "zeta", "worker"]),
            ("OPS", vec!["worker"]),
            ("cloud / west", vec!["worker"]),
            ("172.30", vec!["Zulu"]),
            ("ZETA", vec!["zeta"]),
            ("HiDevLab", vec![]),
        ] {
            let (choices, hidden) = picker_hosts(&kind, &store, &monitor, query);
            assert!(hidden.is_empty());
            assert_eq!(
                choices
                    .iter()
                    .map(|(_, h)| h.label.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
        }
        let plain = &store.hosts[3];
        let worker = &store.hosts[2];
        assert_eq!(picker_endpoint(plain), "172.30.250.2:22");
        assert_eq!(picker_endpoint(worker), "ops@[2001:db8::1]:2222");
        assert_eq!(forward_host_detail(plain, &store), plain.endpoint());
        assert_eq!(
            forward_host_detail(worker, &store),
            "[2001:db8::1]:2222 · HW Cloud / West"
        );
        let (choices, added) = picker_hosts(&FormKind::Monitor, &store, &monitor, "");
        assert_eq!(added, vec![plain]);
        assert!(choices.iter().any(|(_, h)| h.label == "hidden"));
        let picks = [plain.clone(), worker.clone()];
        store.move_hosts_to_group(&picks, &target).unwrap();
        let (remaining, _) = picker_hosts(&kind, &store, &monitor, "");
        assert_eq!(remaining.len(), 2);
        assert!(remaining.iter().all(|(path, _)| path == "blue-c-4"));
    }
}
