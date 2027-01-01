use super::*;

const CARD_GAP: f32 = 12.;
const ASSET_CARD_MIN_WIDTH: f32 = 278.;
const SERVICE_CARD_MIN_WIDTH: f32 = 380.;

impl AppView {
    pub(super) fn host_address(h: &Host) -> String {
        let address = if h.port == 22 {
            h.address.clone()
        } else {
            h.endpoint()
        };
        if h.username.is_empty() {
            address
        } else {
            format!("{}@{address}", h.username)
        }
    }
    fn host_tiles(
        &self,
        query: &str,
        group: &str,
        available: f32,
        cx: &mut Context<Self>,
    ) -> (Div, usize) {
        let hosts: Vec<_> = self
            .store
            .hosts
            .iter()
            .filter(|h| self.matches_host(h, query, group))
            .collect();
        let host_count = hosts.len();
        let online: HashSet<_> = self
            .panes
            .values()
            .filter(|p| p.session.online())
            .filter_map(|p| p.host.as_ref().map(Host::chain_key))
            .collect();
        let columns =
            Self::card_columns(available, ASSET_CARD_MIN_WIDTH).min(host_count.max(1) as u16);
        let cards = hosts.into_iter().enumerate().map(|(i, h)| {
            let connect = h.clone();
            let context_host = h.clone();
            let menu = h.clone();
            let selected = self.host_selection.contains(h);
            let connected = online.contains(&h.chain_key());
            let auth = if !h.chain.is_empty() || !h.jump_host.is_empty() {
                Some("Jump")
            } else {
                h.authentication.map(|auth| match auth {
                    Authentication::Password => "Password",
                    Authentication::Key => "SSH Key",
                    Authentication::Identity => "Identity",
                })
            };
            self.asset_card(("host", i))
                .flex_col()
                .min_h(px(112.))
                .justify_start()
                .group("host-card")
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        s.menu = Some((MenuKind::Host(context_host.clone()), e.position));
                        cx.notify();
                    }),
                )
                .when(selected, |d| {
                    d.bg(self.c(self.col().soft))
                        .border_color(self.c(self.col().accent))
                })
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            self.tinted_icon(
                                Icon::new(IconName::SquareTerminal).path("termviai/server.svg"),
                                if self
                                    .monitor
                                    .entries
                                    .iter()
                                    .any(|e| monitor::same_host(h, &e.host))
                                {
                                    self.theme.aqua()
                                } else {
                                    self.c(self.col().accent)
                                },
                            ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(h.label.clone()),
                        )
                        .when(connected, |d| d.child(self.status_dot(self.col().green)))
                        .when(selected, |d| {
                            d.child(
                                Icon::new(IconName::CircleCheck)
                                    .size(px(16.))
                                    .text_color(self.c(self.col().accent)),
                            )
                        })
                        .child(self.icon(("host-menu", i), IconName::Ellipsis).on_click(
                            cx.listener(move |s, e: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                s.menu = Some((MenuKind::Host(menu.clone()), e.position()));
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            self.mono(if h.username.is_empty() {
                                h.address.clone()
                            } else {
                                format!("{}@{}", h.username, h.address)
                            })
                            .text_color(self.theme.secondary())
                            .truncate()
                            .flex_1()
                            .min_w_0(),
                        )
                        .when_some(auth, |d, label| d.child(self.badge(label).flex_shrink_0())),
                )
                .on_click(cx.listener(move |s, event: &ClickEvent, w, cx| {
                    if event.modifiers().control {
                        s.host_selection.toggle(connect.clone());
                        s.focus.focus(w);
                        cx.notify();
                    } else {
                        s.host_selection.clear();
                        s.connect(Some(connect.clone()), w, cx);
                    }
                }))
        });
        let grid = Self::card_grid(available, columns).children(cards);
        (grid, host_count)
    }

    pub(super) fn matches_host(&self, h: &Host, query: &str, group: &str) -> bool {
        self.store.host_in_group(h, group)
            && format!(
                "{} {} {} {}",
                h.label,
                h.address,
                h.username,
                self.store.group_path(&h.group_id)
            )
            .to_lowercase()
            .contains(query)
    }

    pub(super) fn page_width(&self, w: &Window) -> f32 {
        f32::from(w.viewport_size().width) - self.sidebar_width()
    }

    pub(super) fn tool_gutter(&self, w: &Window) -> f32 {
        let width = self.page_width(w);
        if width <= 660. {
            18.
        } else if width <= 920. {
            24.
        } else {
            36. + (width - 1320.).max(0.) / 2.
        }
    }

    pub(super) fn tool_content_width(&self, w: &Window) -> f32 {
        (self.page_width(w) - 2. * self.tool_gutter(w)).max(1.)
    }

    pub(super) fn tool_content(&self, w: &Window) -> Div {
        div()
            .w_full()
            .min_w_0()
            .px(px(self.tool_gutter(w)))
            .pb(px(36.))
            .flex()
            .flex_col()
            .gap_3()
    }
    pub(super) fn tool_header(&self, w: &Window) -> Div {
        let inset = if self.page_width(w) > 920. {
            28.
        } else {
            self.tool_gutter(w)
        };
        self.tool_content(w)
            .pt(px(inset))
            .pb(px(22.))
            .gap(px(22.))
            .items_start()
    }

    pub(super) fn page_title(&self, title: &'static str, action: impl IntoElement) -> Div {
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .min_h(px(36.))
            .child(self.title(title))
            .child(action)
    }

    pub(super) fn tool_page(&self, id: &'static str, header: Div, body: Div) -> Div {
        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header.flex_shrink_0())
            .child(div().flex_1().min_h_0().child(self.tool_scroll(id, body)))
    }

    pub(super) fn add_button(&self, id: &'static str, label: &'static str) -> Stateful<Div> {
        self.primary_button(id, "")
            .gap_2()
            .child(Icon::new(IconName::Plus).size(px(16.)))
            .child(label)
            .focusable()
            .tab_stop(true)
            .focus(|d| d.border_color(self.c(self.col().accent)))
    }

    pub(super) fn toolbar_button(
        &self,
        id: &'static str,
        label: &'static str,
        icon: IconName,
    ) -> Stateful<Div> {
        let colors = self.col();
        self.icon_label_button(id, label, icon)
            .min_w(px(96.))
            .hover(|d| d.bg(self.c(colors.hover)))
            .focusable()
            .tab_stop(true)
            .focus(|d| {
                d.shadow(vec![BoxShadow {
                    color: self.c(colors.accent),
                    offset: Point::default(),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                }])
            })
    }

    pub(super) fn tool_scroll(&self, id: &'static str, content: Div) -> Div {
        let scroll = &self.scrollers[id];
        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .child(
                div()
                    .id(id)
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(scroll)
                    .child(content),
            )
            .vertical_scrollbar(scroll)
    }

    pub(super) fn card_columns(available: f32, minimum: f32) -> u16 {
        (((available + CARD_GAP) / (minimum + CARD_GAP)).floor() as u16).max(1)
    }

    pub(super) fn card_grid(available: f32, columns: u16) -> Div {
        // Fractional tracks need a definite width during measurement inside the page scroller.
        div()
            .w(px(available))
            .flex_shrink_0()
            .grid()
            .grid_cols(columns)
            .gap(px(CARD_GAP))
            .items_start()
    }

    pub(super) fn tinted_icon(&self, icon: Icon, color: Hsla) -> Div {
        div()
            .size(px(36.))
            .flex_shrink_0()
            .rounded(px(10.))
            .bg(color.opacity(0.11))
            .flex()
            .items_center()
            .justify_center()
            .child(icon.size(px(19.)).text_color(color))
    }

    fn asset_tint(&self, index: usize) -> Hsla {
        match index % 3 {
            1 => self.theme.aqua(),
            2 => self.c(self.col().blue),
            _ => self.c(self.col().accent),
        }
    }

    // Derive the preview from the actual split tree, including nested ratios.
    fn layout_preview(layout: &SavedLayout, tint: Hsla, width: f32, height: f32) -> Div {
        let base = div().w(px(width)).h(px(height)).flex_shrink_0();
        match layout {
            SavedLayout::Split {
                axis,
                first_percent,
                first,
                second,
            } if width >= 8. && height >= 8. => {
                let horizontal = matches!(axis, SplitAxis::Horizontal);
                let length = if horizontal { width } else { height } - 3.;
                let part = (length * (*first_percent as f32) / 100.).clamp(2., length - 2.);
                let draw = |tree: &SavedLayout, n| {
                    if horizontal {
                        Self::layout_preview(tree, tint, n, height)
                    } else {
                        Self::layout_preview(tree, tint, width, n)
                    }
                };
                base.flex()
                    .when(!horizontal, |d| d.flex_col())
                    .gap(px(3.))
                    .child(draw(first, part))
                    .child(draw(second, length - part).opacity(0.7))
            }
            _ => base.rounded(px(2.)).bg(tint.opacity(0.65)),
        }
    }

    fn credential_card(
        &self,
        id: impl Into<ElementId>,
        icon: Icon,
        tint: Hsla,
        name: &str,
        detail: &str,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .w_full()
            .min_w_0()
            .min_h(px(76.))
            .p_4()
            .flex()
            .items_center()
            .gap_3()
            .bg(self.c(self.col().card))
            .border_1()
            .border_color(self.c(self.col().line))
            .rounded(px(12.))
            .cursor_pointer()
            .hover(|d| {
                d.bg(self.c(self.col().hover))
                    .border_color(self.c(self.col().border_strong))
            })
            .child(self.tinted_icon(icon, tint))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name.to_owned()),
                    )
                    .child(self.mono(detail.to_owned()).truncate()),
            )
            .child(
                div()
                    .id("credential-edit-affordance")
                    .size(px(28.))
                    .flex_shrink_0()
                    .rounded_md()
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|d| d.bg(self.c(self.col().icon_hover)))
                    .child(
                        Icon::new(IconName::Settings2)
                            .path("termviai/pencil.svg")
                            .size(px(16.))
                            .text_color(self.c(self.col().muted)),
                    ),
            )
    }

    fn search_bar(&self, input: &Entity<InputState>, w: &Window, cx: &mut Context<Self>) -> Div {
        let quick = self.page == Page::NewTab;
        let field = input.clone();
        let focused = input.focus_handle(cx).is_focused(w);
        let accent = self.c(self.col().accent);
        div()
            .w_full()
            .h(px(if quick { 50. } else { 38. }))
            .when(quick || self.tool_content_width(w) < 560., |d| {
                d.flex_shrink_0()
            })
            .when(!quick && self.tool_content_width(w) >= 560., |d| {
                d.flex_1().min_w_0()
            })
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(if quick { 11. } else { 8. }))
            .border_1()
            .border_color(self.c(self.col().border_strong))
            .bg(self.c(self.col().field))
            .pl(px(if quick { 16. } else { 11. }))
            .pr(px(6.))
            .when(focused, |d| {
                d.border_color(accent).shadow(vec![BoxShadow {
                    color: accent.opacity(0.12),
                    offset: Point::default(),
                    blur_radius: px(0.),
                    spread_radius: px(3.),
                }])
            })
            .child(
                Icon::new(IconName::Search)
                    .size(px(if quick { 20. } else { 18. }))
                    .text_color(self.c(self.col().muted)),
            )
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(input)
                        .appearance(false)
                        .px(px(if quick { 4. } else { 1. }))
                        .bordered(false)
                        .focus_bordered(false)
                        .text_size(px(if quick { 15. } else { 14. })),
                ),
            )
            .child(
                (if quick {
                    self.primary_button("quick-connect", "Quick Connect")
                        .child(Icon::new(IconName::ArrowRight).size(px(16.)))
                } else {
                    self.icon("quick-connect", IconName::ArrowRight)
                        .tooltip(|_, cx| {
                            cx.new(|_| {
                                gpui_component::tooltip::Tooltip::new("Quick Connect · user@host")
                            })
                            .into()
                        })
                })
                .on_click(cx.listener(move |s, _, w, cx| {
                    let text = field.read(cx).value().to_string();
                    if text.trim().is_empty() {
                        field.focus_handle(cx).focus(w);
                    } else {
                        s.quick_connect(&text, w, cx);
                    }
                })),
            )
    }

    fn selection_actions(&self, cx: &mut Context<Self>) -> Div {
        if self.host_selection.is_empty() {
            return self
                .muted("Ctrl + click to select hosts")
                .text_size(px(11.))
                .when(self.page == Page::NewTab, |d| {
                    d.mt(px(-16.)).text_size(px(10.5))
                })
                .when(self.page == Page::Hosts, |d| d.text_size(px(12.)));
        }
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                self.action_button(
                    "open-selected-hosts",
                    format!("Open {} in a tab", self.host_selection.len()),
                    IconName::LayoutDashboard,
                )
                .on_click(cx.listener(|s, _, w, cx| s.open_selected_hosts(w, cx))),
            )
            .child(
                self.ghost_button("clear-selected-hosts", "Clear")
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.host_selection.clear();
                        cx.notify();
                    })),
            )
    }
    fn select_host_group(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::NewTab {
            self.new_tab_group = id.to_owned();
            self.host_selection.clear();
        } else {
            self.group = id.to_owned();
            self.clear_page_search(w, cx);
        }
        cx.notify();
    }

    fn host_group_filters(&self, group: &str, management: bool, cx: &mut Context<Self>) -> Div {
        let in_group = !group.is_empty();
        let trail = self.store.group_trail(group);
        let children = if in_group {
            self.store.child_groups(group)
        } else {
            Vec::new()
        };
        let pills = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(if management { 8. } else { 4. }))
            .child(
                self.button(
                    "all-hosts-pill",
                    format!(
                        "{} · {}",
                        if management { "All hosts" } else { "All" },
                        self.store.hosts.len()
                    ),
                )
                .rounded(px(8.))
                .when(!management, |d| {
                    d.px(px(10.)).text_size(px(12.)).rounded(px(6.))
                })
                .h(px(if management { 36. } else { 30. }))
                .when(!in_group, |d| {
                    d.bg(self.c(self.col().soft))
                        .text_color(self.c(self.col().accent))
                        .border_color(self.c(self.col().border_strong))
                })
                .on_click(cx.listener(|s, _, w, cx| {
                    s.select_host_group("", w, cx);
                })),
            );
        if in_group && !trail.is_empty() {
            let mut path = pills;
            for g in trail {
                path = path
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .size(px(14.))
                            .text_color(self.c(self.col().muted)),
                    )
                    .child(self.host_group_pill(g, management, g.id == group, cx));
            }
            path.children(
                children
                    .into_iter()
                    .map(|g| self.host_group_pill(g, management, false, cx)),
            )
        } else {
            pills.children(
                self.store
                    .child_groups("")
                    .into_iter()
                    .map(|g| self.host_group_pill(g, management, false, cx)),
            )
        }
    }

    fn host_group_pill(
        &self,
        g: &HostGroup,
        management: bool,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = g.id.clone();
        let menu = g.clone();
        let count = self
            .store
            .hosts
            .iter()
            .filter(|h| self.store.host_in_group(h, &id))
            .count();
        div()
            .id(SharedString::from(format!("group-pill-{id}")))
            .group("group-card")
            .when(management, |d| {
                let target = g.clone();
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, event: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        s.menu = Some((MenuKind::Group(target.clone()), event.position));
                        cx.notify();
                    }),
                )
            })
            .max_w_full()
            .h(px(if management { 36. } else { 30. }))
            .flex()
            .items_center()
            .gap_1()
            .relative()
            .when(management, |d| {
                d.pl(px(14.))
                    .pr(px(14.))
                    .gap(px(6.))
                    .text_size(px(13.))
                    .when(selected, |d| d.mr(px(37.)))
            })
            .rounded(px(8.))
            .when(!management, |d| {
                d.px(px(10.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .rounded(px(6.))
            })
            .bg(gpui::transparent_black())
            .border_1()
            .border_color(gpui::transparent_black())
            .cursor_pointer()
            .hover(|d| {
                d.bg(self.c(self.col().hover))
                    .border_color(self.c(self.col().border_strong))
            })
            .when(selected, |d| {
                d.bg(self.c(self.col().soft))
                    .border_color(self.c(self.col().accent))
            })
            .when(management, |d| {
                d.child(
                    Icon::new(if selected {
                        IconName::FolderOpen
                    } else {
                        IconName::Folder
                    })
                    .size(px(16.)),
                )
            })
            .child(div().min_w_0().truncate().child(g.name.clone()))
            .child(format!("· {count}"))
            .when(management, |d| {
                d.child(
                    self.icon(
                        SharedString::from(format!("group-menu-{id}")),
                        IconName::Ellipsis,
                    )
                    .absolute()
                    .when(selected, |d| d.right(px(-38.)).top(px(3.)))
                    .when(!selected, |d| {
                        d.right(px(1.)).top(px(3.)).bg(self.c(self.col().hover))
                    })
                    .opacity(if selected { 1. } else { 0. })
                    .group_hover("group-card", |d| d.opacity(1.))
                    .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        s.menu = Some((MenuKind::Group(menu.clone()), e.position()));
                        cx.notify();
                    })),
                )
            })
            .on_click(cx.listener(move |s, _, w, cx| {
                s.select_host_group(&id, w, cx);
            }))
    }

    pub(super) fn hosts_page(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let query = self.hosts_search.read(cx).value().trim().to_lowercase();
        let group = self.group.clone();
        let in_group = !group.is_empty();
        let add = self
            .add_button("hosts-add", "Add")
            .child(Icon::new(IconName::ChevronDown).size(px(16.)))
            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                s.menu = Some((MenuKind::AddHost(group.clone()), e.position()));
                cx.notify();
            }));
        let (host_cards, host_count) =
            self.host_tiles(&query, &self.group, self.tool_content_width(w), cx);
        let header = self
            .tool_header(w)
            .pb(px(
                if self.store.hosts.is_empty() && self.store.groups.is_empty() {
                    0.
                } else {
                    20.
                },
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.title("Hosts"))
                    .child(div().flex_1())
                    .child(add),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .when(self.tool_content_width(w) < 560., |d| {
                        d.flex_col().items_start()
                    })
                    .child(self.search_bar(&self.hosts_search, w, cx))
                    .child(self.selection_actions(cx).flex_shrink_0()),
            );
        let mut body = self.tool_content(w).when(
            !self.store.hosts.is_empty() || !self.store.groups.is_empty(),
            |d| d.child(self.host_group_filters(&self.group, true, cx).mb_2()),
        );
        if host_count > 0 {
            body = body.child(host_cards);
        } else if self.load_error.is_empty() {
            let empty = if !query.is_empty() {
                self.empty_state(
                    IconName::Search,
                    format!("No hosts match “{query}”"),
                    "Try a host name, address or group.",
                )
                .child(
                    self.ghost_button("clear-host-search", "Clear search")
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.clear_page_search(w, cx);
                        })),
                )
            } else {
                self.empty_state(
                    IconName::SquareTerminal,
                    if in_group {
                        "No hosts in this group"
                    } else {
                        "Your first connection starts here"
                    },
                    if in_group {
                        "Add a host to this group to organize your connections."
                    } else {
                        "Save a host to reuse it in terminals, Monitor and Port Forwarding."
                    },
                )
                .child(
                    self.action_button("empty-add-host", "Add host", IconName::Plus)
                        .mt_3()
                        .on_click(
                            cx.listener(|s, _, w, cx| s.open_form(FormKind::Host(None), w, cx)),
                        ),
                )
            };
            body = body.child(empty);
        }
        self.tool_page("hosts-page", header, body)
            .into_any_element()
    }
    pub(super) fn reload_known_hosts(&mut self) {
        self.known_hosts = wezterm_ssh::known_hosts::load(&HostStore::known_hosts_path())
            .map_err(|e| format!("{e:#}"));
    }

    pub(super) fn known_hosts_page(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let header = self.tool_header(w).child(self.title("Known Hosts"));
        let body = self.tool_content(w);
        let body = match &self.known_hosts {
            Err(error) => body.child(self.info_line(
                format!("Could not read known hosts · {error}"),
                self.c(self.col().red),
            )),
            Ok(pins) if pins.is_empty() => body.child(self.empty_state(
                IconName::CircleCheck,
                "No trusted hosts yet",
                "Fingerprints appear here when you trust a host in a terminal.",
            )),
            Ok(pins) => {
                let available = self.tool_content_width(w);
                body.child(
                    div()
                        .w(px(available))
                        .flex()
                        .flex_col()
                        .rounded(px(12.))
                        .overflow_hidden()
                        .border_1()
                        .border_color(self.c(self.col().line))
                        .flex_shrink_0()
                        .children(pins.iter().enumerate().map(|(i, (endpoint, pin))| {
                            let endpoint = endpoint.clone();
                            let pin = pin.clone();
                            div()
                                .id(("trusted-host", i))
                                .when(i + 1 == pins.len(), |d| d.rounded_b(px(11.)))
                                .group("known-host-card")
                                .min_w_0()
                                .min_h(px(78.))
                                .px(px(14.))
                                .py_2()
                                .flex()
                                .items_center()
                                .gap_3()
                                .when(i == 0, |d| d.rounded_t(px(11.)))
                                .when(i > 0, |d| {
                                    d.border_t_1().border_color(self.c(self.col().line))
                                })
                                .bg(self.c(self.col().card))
                                .child(self.tinted_icon(
                                    Icon::new(IconName::CircleCheck).path("termviai/shield.svg"),
                                    self.theme.aqua(),
                                ))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div().truncate().font_weight(FontWeight::MEDIUM).child(
                                                endpoint
                                                    .rsplit_once(':')
                                                    .filter(|(_, p)| p.parse::<u16>().is_ok())
                                                    .map(|(host, port)| format!("{host} · {port}"))
                                                    .unwrap_or_else(|| endpoint.clone()),
                                            ),
                                        )
                                        .child(
                                            self.mono(pin.clone())
                                                .text_color(self.theme.secondary()),
                                        ),
                                )
                                .child(
                                    div()
                                        .id(("forget-host", i))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .rounded_md()
                                        .text_color(self.c(self.col().muted))
                                        .hover(|d| {
                                            d.bg(self.col().warning_fill())
                                                .text_color(self.c(self.col().red))
                                        })
                                        .child(
                                            Icon::new(IconName::Delete)
                                                .path("termviai/trash.svg")
                                                .size(px(16.)),
                                        )
                                        .size(px(28.))
                                        .focusable()
                                        .tab_stop(true)
                                        .focus(|d| d.opacity(1.))
                                        .tooltip(|_, cx| {
                                            cx.new(|_| {
                                                gpui_component::tooltip::Tooltip::new(
                                                    "Remove trusted host",
                                                )
                                            })
                                            .into()
                                        })
                                        .on_click(cx.listener({
                                            let pin = pin.clone();
                                            move |s, _, _, cx| {
                                                let result = wezterm_ssh::known_hosts::remove(
                                                    &HostStore::known_hosts_path(),
                                                    &endpoint,
                                                    &pin,
                                                );
                                                s.reload_known_hosts();
                                                s.notify_error(result, cx);
                                            }
                                        })),
                                )
                        })),
                )
            }
        };
        self.tool_page("known-hosts-page", header, body)
            .into_any_element()
    }

    pub(super) fn credential_note(&self) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(12.))
            .text_color(self.c(self.col().muted))
            .child(Icon::new(IconName::Info).size(px(14.)))
            .child("This macOS build can’t save passwords.")
    }

    fn empty_credentials(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let tile = |tint: Hsla, path: &'static str| {
            div()
                .absolute()
                .w(px(56.))
                .h(px(62.))
                .rounded(px(15.))
                .border_1()
                .border_color(tint.opacity(0.36))
                .bg(tint.opacity(0.16))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    svg()
                        .path(path)
                        .size(px(if path == "icons/user.svg" { 30. } else { 32. }))
                        .text_color(tint),
                )
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.))
            .min_h(px((f32::from(w.viewport_size().height)
                - style::BAR
                - 155.)
                .max(270.)))
            .child(
                div()
                    .relative()
                    .w(px(100.))
                    .h(px(78.))
                    .mb(px(10.))
                    .child(
                        tile(self.theme.aqua(), "icons/user.svg")
                            .top(px(3.))
                            .right(px(5.)),
                    )
                    .child(
                        tile(self.c(self.col().accent), "termviai/key.svg")
                            .left(px(6.))
                            .top(px(10.)),
                    ),
            )
            .child(
                div()
                    .text_size(px(21.))
                    .line_height(px(28.))
                    .font_weight(FontWeight::MEDIUM)
                    .child("No saved credentials"),
            )
            .child(
                div()
                    .text_color(self.theme.secondary())
                    .child("Add an SSH key or identity to reuse across hosts."),
            )
            .child(
                div()
                    .mt_3()
                    .flex()
                    .gap(px(10.))
                    .child(
                        self.primary_button("empty-add-key", "Add key")
                            .flex_row_reverse()
                            .child(
                                Icon::new(IconName::Plus)
                                    .path("termviai/key.svg")
                                    .size(px(16.)),
                            )
                            .on_click(
                                cx.listener(|s, _, w, cx| s.open_form(FormKind::Key(None), w, cx)),
                            ),
                    )
                    .child(
                        self.toolbar_button("empty-add-identity", "Add identity", IconName::User)
                            .on_click(cx.listener(|s, _, w, cx| {
                                s.open_form(FormKind::Identity(None), w, cx)
                            })),
                    ),
            )
            .when(cfg!(target_os = "macos"), |d| {
                d.child(self.credential_note().mt(px(10.)))
            })
    }

    pub(super) fn keychain_page(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let available = self.tool_content_width(w);
        let columns = Self::card_columns(available, ASSET_CARD_MIN_WIDTH);
        let adding_key = matches!(
            self.drawer.as_ref().map(|f| &f.kind),
            Some(FormKind::Key(None))
        );
        let adding_id = matches!(
            self.drawer.as_ref().map(|f| &f.kind),
            Some(FormKind::Identity(None))
        );
        let keys = self.store.keys.len() + usize::from(adding_key);
        let identities = self.store.identities.len() + usize::from(adding_id);
        let empty = keys + identities == 0 && self.load_error.is_empty();
        let add = if empty {
            self.toolbar_button("add-credential", "Add", IconName::Plus)
        } else {
            self.add_button("add-credential", "Add")
        };
        let header = self.tool_header(w).pb(px(12.)).child(
            self.page_title(
                "Keychain",
                add.child(Icon::new(IconName::ChevronDown).size(px(16.)))
                    .on_click(cx.listener(|s, e: &ClickEvent, _, cx| {
                        s.menu = Some((MenuKind::AddCredential, e.position()));
                        cx.notify();
                    })),
            ),
        );
        let section = |title, count: usize| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .mt_3()
                .child(self.section_title(title))
                .child(self.muted(count.to_string()))
        };
        let body = self
            .tool_content(w)
            .when(empty, |d| d.child(self.empty_credentials(w, cx)))
            .when(keys > 0, |d| {
                d.child(section("Keys", self.store.keys.len())).child(
                    Self::card_grid(available, columns.min(keys as u16))
                        .when(adding_key, |d| d.child(self.inline_credential(cx)))
                        .children(self.store.keys.iter().enumerate().map(|(i, k)| {
                            if self.drawer.as_ref().is_some_and(
                                |f| matches!(&f.kind,FormKind::Key(Some(item)) if item==k),
                            ) {
                                return self.inline_credential(cx);
                            }
                            let k = k.clone();
                            self.credential_card(
                                ("edit-key", i),
                                Icon::new(IconName::File).path("termviai/key.svg"),
                                self.c(self.col().accent),
                                &k.label,
                                &k.path,
                            )
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.open_form(FormKind::Key(Some(k.clone())), w, cx)
                            }))
                            .into_any_element()
                        })),
                )
            })
            .when(identities > 0, |d| {
                d.child(section("Identities", self.store.identities.len()))
                    .child(
                        Self::card_grid(available, columns.min(identities as u16))
                            .when(adding_id, |d| d.child(self.inline_credential(cx)))
                            .children(self.store.identities.iter().enumerate().map(|(i, v)| {
                                if self.drawer.as_ref().is_some_and(
                                    |f| matches!(&f.kind,FormKind::Identity(Some(item)) if item==v),
                                ) {
                                    return self.inline_credential(cx);
                                }
                                let v = v.clone();
                                self.credential_card(
                                    ("edit-identity", i),
                                    Icon::new(IconName::User),
                                    self.theme.aqua(),
                                    &v.label,
                                    &format!("Username · {}", v.username),
                                )
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    s.open_form(FormKind::Identity(Some(v.clone())), w, cx)
                                }))
                                .into_any_element()
                            })),
                    )
            })
            .when(
                cfg!(target_os = "macos")
                    && !empty
                    && !self
                        .drawer
                        .as_ref()
                        .is_some_and(|f| matches!(f.kind, FormKind::Identity(_))),
                |d| d.child(self.credential_note().mt(px(5.))),
            );
        self.tool_page("keychain-page", header, body)
            .into_any_element()
    }
    fn asset_card(&self, id: (&'static str, usize)) -> Stateful<Div> {
        let card = div()
            .id(id)
            .w_full()
            .min_w_0()
            .min_h(px(76.))
            .flex()
            .items_center()
            .gap_3()
            .p_4()
            .rounded(px(12.))
            .bg(self.c(self.col().card))
            .border_1()
            .border_color(self.c(self.col().line))
            .cursor_pointer()
            .hover(|d| {
                d.bg(self.c(self.col().hover))
                    .border_color(self.c(self.col().border_strong))
            });
        #[cfg(test)]
        let card = card.when(id.1 == 0, |d| {
            d.when_some(self.scrollers.get(id.0), |d, h| d.track_scroll(h))
        });
        card
    }

    pub(super) fn new_tab_page(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let query = self.new_tab_search.read(cx).value().trim().to_lowercase();
        let available = self.tool_content_width(w);
        let columns = Self::card_columns(available, ASSET_CARD_MIN_WIDTH);
        let groups: Vec<_> = self
            .workspaces
            .tab_groups
            .iter()
            .filter(|g| {
                g.name.to_lowercase().contains(&query)
                    || g.tabs.iter().any(|t| {
                        t.name.to_lowercase().contains(&query)
                            || t.layout.hosts().iter().any(|p| {
                                p.host.as_ref().is_some_and(|h| {
                                    self.matches_host(self.store.workspace_host(h), &query, "")
                                })
                            })
                    })
            })
            .collect();
        let saved: Vec<_> = self
            .workspaces
            .saved
            .iter()
            .filter(|ws| {
                ws.name.to_lowercase().contains(&query)
                    || ws
                        .layout
                        .hosts()
                        .into_iter()
                        .any(|h| self.matches_host(self.store.workspace_host(h), &query, ""))
            })
            .collect();
        let recent: Vec<_> = self
            .workspaces
            .recent
            .iter()
            .filter(|v| self.matches_host(self.store.workspace_host(&v.host), &query, ""))
            .collect();
        let recent_count = recent.len();
        let (host_cards, host_count) = self.host_tiles(&query, &self.new_tab_group, available, cx);
        let show_host_filters = !self.store.groups.is_empty() && !self.store.hosts.is_empty();
        let has_results =
            !groups.is_empty() || !saved.is_empty() || !recent.is_empty() || host_count > 0;
        let local = self
            .toolbar_button("local-terminal", "Local terminal", IconName::SquareTerminal)
            .on_click(cx.listener(|s, _, w, cx| s.connect(None, w, cx)));
        let header = self
            .tool_header(w)
            .pb(px(if has_results { 12. } else { 0. }))
            .child(self.page_title("New Tab", local))
            .child(self.search_bar(&self.new_tab_search, w, cx));
        let body = self
            .tool_content(w)
            .when(!groups.is_empty(), |d| {
                d.child(self.section_title("Tab groups").mt_3()).child(
                    Self::card_grid(available, columns.min(groups.len() as u16)).children(
                        groups.into_iter().enumerate().map(|(i, g)| {
                            let group = g.clone();
                            let menu = g.clone();
                            let count = g.tabs.len() + usize::from(g.new_tab_open);
                            self.asset_card(("saved-tab-group", i))
                                .child(self.tinted_icon(
                                    Icon::new(IconName::Folder).path("termviai/layers.svg"),
                                    self.asset_tint(i),
                                ))
                                .group("saved-group")
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .truncate()
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(g.name.clone()),
                                        )
                                        .child(self.muted(format!(
                                                "{count} {} · {} terminals",
                                                if count == 1 { "tab" } else { "tabs" },
                                                g.tabs
                                                    .iter()
                                                    .map(|t| t.layout.pane_count())
                                                    .sum::<usize>()
                                            ))),
                                )
                                .child(
                                    self.icon(("saved-group-menu", i), IconName::Ellipsis)
                                        .opacity(0.55)
                                        .group_hover("saved-group", |d| d.opacity(1.))
                                        .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                                            cx.stop_propagation();
                                            s.menu = Some((
                                                MenuKind::SavedGroup(menu.clone()),
                                                e.position(),
                                            ));
                                            cx.notify();
                                        })),
                                )
                                .on_click(
                                    cx.listener(move |s, _, w, cx| {
                                        s.open_saved_group(&group, w, cx)
                                    }),
                                )
                        }),
                    ),
                )
            })
            .when(!saved.is_empty(), |d| {
                let columns = columns.min(saved.len() as u16);
                let cards = saved.into_iter().enumerate().map(|(i, v)| {
                    let open = v.clone();
                    let remove = v.clone();
                    self.asset_card(("workspace", i))
                        .child(
                            div()
                                .w(px(52.))
                                .h(px(38.))
                                .p(px(3.))
                                .flex_shrink_0()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(self.asset_tint(i).opacity(0.6))
                                .child(Self::layout_preview(
                                    &v.layout,
                                    self.asset_tint(i),
                                    44.,
                                    30.,
                                )),
                        )
                        .group("workspace")
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(v.name.clone()),
                                )
                                .child(self.muted(format!("{} terminals", v.layout.pane_count()))),
                        )
                        .child(
                            self.icon(("saved-menu", i), IconName::Ellipsis)
                                .opacity(0.55)
                                .group_hover("workspace", |d| d.opacity(1.))
                                .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                                    cx.stop_propagation();
                                    s.menu = Some((MenuKind::Saved(remove.clone()), e.position()));
                                    cx.notify();
                                })),
                        )
                        .on_click(cx.listener(move |s, _, w, cx| s.restore(open.clone(), w, cx)))
                        .into_any_element()
                });
                d.child(self.section_title("Saved workspaces").mt_3())
                    .child(Self::card_grid(available, columns).children(cards))
            })
            .when(!recent.is_empty(), |d| {
                d.child(self.section_title("Recent connections").mt_3())
                    .child(
                        div()
                            .w(px(available))
                            .flex()
                            .flex_col()
                            .rounded(px(12.))
                            .border_1()
                            .border_color(self.c(self.col().line))
                            .overflow_hidden()
                            .flex_shrink_0()
                            .children(recent.into_iter().enumerate().map(|(i, v)| {
                                let host = self.store.workspace_host(&v.host).clone();
                                let remove = v.clone();
                                self.asset_card(("recent", i))
                                    .min_h(px(50.))
                                    .py(px(8.))
                                    .px(px(14.))
                                    .rounded(px(0.))
                                    .border_0()
                                    .when(i == 0, |d| d.rounded_t(px(11.)))
                                    .when(i > 0, |d| {
                                        d.border_t_1().border_color(self.c(self.col().line))
                                    })
                                    .child(
                                        svg()
                                            .path("termviai/clock.svg")
                                            .size(px(16.))
                                            .text_color(self.c(self.col().muted)),
                                    )
                                    .when(i + 1 == recent_count, |d| d.rounded_b(px(11.)))
                                    .group("recent")
                                    .child(
                                        div()
                                            .w(relative(0.24))
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(host.label.clone()),
                                    )
                                    .child(
                                        self.mono(Self::host_address(&host))
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_color(self.theme.secondary()),
                                    )
                                    .when_some(host.authentication, |d, auth| {
                                        d.child(self.badge(
                                            if !host.chain.is_empty() || !host.jump_host.is_empty()
                                            {
                                                "Jump"
                                            } else {
                                                match auth {
                                                    Authentication::Key => "SSH Key",
                                                    Authentication::Password => "Password",
                                                    Authentication::Identity => "Identity",
                                                }
                                            },
                                        ))
                                    })
                                    .child(
                                        self.close(("remove-recent", i))
                                            .size(px(28.))
                                            .opacity(0.55)
                                            .group_hover("recent", |d| d.opacity(1.))
                                            .tooltip(|_, cx| {
                                                cx.new(|_| {
                                                    gpui_component::tooltip::Tooltip::new(
                                                        "Remove from recent connections",
                                                    )
                                                })
                                                .into()
                                            })
                                            .on_click(cx.listener(move |s, _, w, cx| {
                                                cx.stop_propagation();
                                                s.clear_page_search(w, cx);
                                                let result = s.workspaces.remove_recent(&remove);
                                                s.notify_error(result, cx);
                                            })),
                                    )
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.connect(Some(host.clone()), w, cx)
                                    }))
                            })),
                    )
            })
            .when(
                host_count > 0 || show_host_filters && (has_results || query.is_empty()),
                |d| {
                    d.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .flex_wrap()
                            .gap_2()
                            .mt_2()
                            .child(self.section_title("Saved hosts"))
                            .when(!self.host_selection.is_empty(), |d| {
                                d.child(self.selection_actions(cx))
                            })
                            .child(
                                self.ghost_button("browse-hosts", "Browse hosts")
                                    .gap(px(6.))
                                    .text_size(px(12.))
                                    .px(px(10.))
                                    .h(px(30.))
                                    .text_color(self.c(self.col().accent))
                                    .child(Icon::new(IconName::ArrowRight).size(px(16.)))
                                    .on_click(cx.listener(|s, _, w, cx| {
                                        s.activate_tab(Page::Hosts, w, cx)
                                    })),
                            ),
                    )
                    .when(show_host_filters, |d| {
                        d.child(
                            self.host_group_filters(&self.new_tab_group, false, cx)
                                .when(
                                    self.host_selection.is_empty()
                                        && self.tool_content_width(w) > 660.,
                                    |d| d.child(self.selection_actions(cx).ml_auto()),
                                ),
                        )
                    })
                    .when(host_count > 0, |d| d.child(host_cards))
                    .when(host_count == 0 && (has_results || query.is_empty()), |d| {
                        d.child(self.muted("No saved hosts match this filter."))
                    })
                },
            )
            .when(
                !has_results && (!show_host_filters || !query.is_empty()),
                |d| {
                    if query.is_empty() {
                        d.child(
                            self.empty_state(
                                IconName::SquareTerminal,
                                "No saved connections yet",
                                "Start a local terminal or enter user@hostname above.",
                            )
                            .child(
                                self.toolbar_button(
                                    "empty-browse-hosts",
                                    "Browse hosts",
                                    IconName::Globe,
                                )
                                .mt_3()
                                .on_click(
                                    cx.listener(|s, _, w, cx| s.activate_tab(Page::Hosts, w, cx)),
                                ),
                            ),
                        )
                    } else {
                        d.child(
                            self.empty_state(
                                IconName::Search,
                                format!("No results for “{query}”"),
                                "Try a different workspace, host or address.",
                            )
                            .child(
                                self.ghost_button("clear-new-search", "Clear search")
                                    .mt_3()
                                    .on_click(cx.listener(|s, _, w, cx| {
                                        s.clear_page_search(w, cx);
                                        s.new_tab_search.focus_handle(cx).focus(w);
                                    })),
                            ),
                        )
                    }
                },
            );
        self.tool_page("new-tab-page", header, body)
            .into_any_element()
    }
    pub(super) fn forwarding_page(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let available = self.tool_content_width(w);
        let header =
            self.tool_header(w).pb(px(20.)).child(self.page_title(
                "Port Forwarding",
                self.add_button("forward-add", "Add Service").on_click(
                    cx.listener(|s, _, w, cx| s.open_form(FormKind::Forward(None), w, cx)),
                ),
            ));
        if self.forwarding.is_empty() && self.forwarding_error.is_empty() {
            // Use the whole scrollable content width even when there are no cards to measure.
            let empty = self
                .empty_state(
                    IconName::Globe,
                    "No forwarding services yet",
                    "Connect a remote port to a local service using a saved SSH host.",
                )
                .w(px(available))
                .child(
                    self.action_button("empty-add-service", "Add service", IconName::Plus)
                        .mt_3()
                        .on_click(
                            cx.listener(|s, _, w, cx| s.open_form(FormKind::Forward(None), w, cx)),
                        ),
                );
            return self
                .tool_page("forward-page", header, self.tool_content(w).child(empty))
                .into_any_element();
        }
        let filters = self.segments().children(
            [
                (ForwardFilter::All, "All services"),
                (ForwardFilter::Active, "Active"),
                (ForwardFilter::Attention, "Needs attention"),
                (ForwardFilter::Stopped, "Stopped"),
            ]
            .into_iter()
            .enumerate()
            .map(|(i, (filter, label))| {
                self.segment(("service-filter", i), label, self.forward_filter == filter)
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.forward_filter = filter;
                        cx.notify();
                    }))
            }),
        );
        let header = header.child(filters.w_full());
        let visible = self
            .forwarding
            .iter()
            .filter(|v| self.forward_filter.matches(v.state))
            .count();
        let columns =
            Self::card_columns(available, SERVICE_CARD_MIN_WIDTH).min(visible.max(1) as u16);
        let body = self
            .tool_content(w)
            .when(!self.forwarding.is_empty() && visible == 0, |d| {
                d.child(
                    self.muted("No matching services")
                        .w(px(available))
                        .text_center(),
                )
            })
            .when(!self.forwarding_error.is_empty(), |d| {
                d.child(
                    self.info_line(
                        format!("Forwarding needs attention · {}", self.forwarding_error),
                        self.c(self.col().red),
                    )
                    .w(px(available))
                    .mt(px(-4.))
                    .mb_2(),
                )
            })
            .child(
                Self::card_grid(available, columns).children(
                    self.forwarding
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| self.forward_filter.matches(v.state))
                        .map(|(i, v)| {
                            let id = v.rule.id.clone();
                            let menu = id.clone();
                            let active = v.state.active();
                            let failed = matches!(
                                v.state,
                                forwarding::State::Attention | forwarding::State::Failed
                            );
                            let color = if failed {
                                self.col().amber
                            } else if v.state == forwarding::State::Running {
                                self.col().green
                            } else {
                                self.col().muted
                            };
                            let info = div()
                                .w_full()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(10.))
                                        .child(
                                            self.tinted_icon(
                                                Icon::new(IconName::Replace)
                                                    .path("termviai/waypoints.svg"),
                                                self.c(if failed {
                                                    self.col().amber
                                                } else {
                                                    self.col().accent
                                                }),
                                            ),
                                        )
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
                                                        .child(v.rule.name.clone()),
                                                )
                                                .child(
                                                    self.muted(v.rule.host.label.clone())
                                                        .truncate(),
                                                ),
                                        )
                                        .child(
                                            self.icon(("edit-service", i), IconName::Ellipsis)
                                                .on_click(cx.listener(
                                                    move |s, e: &ClickEvent, _, cx| {
                                                        s.menu = Some((
                                                            MenuKind::Forward(menu.clone()),
                                                            e.position(),
                                                        ));
                                                        cx.notify();
                                                    },
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .p_3()
                                        .rounded(px(8.))
                                        .bg(self.c(self.col().code_bg))
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap(px(5.))
                                        .child(
                                            self.mono(format!(
                                                "{}:{}",
                                                v.rule.host.label, v.rule.remote_port
                                            ))
                                            .text_size(px(13.))
                                            .text_color(self.c(self.col().text))
                                            .min_w_0()
                                            .truncate(),
                                        )
                                        .child(
                                            Icon::new(IconName::ArrowRight)
                                                .size(px(16.))
                                                .text_color(self.c(self.col().accent)),
                                        )
                                        .child(
                                            self.mono(format!("127.0.0.1:{}", v.rule.local_port))
                                                .text_size(px(13.))
                                                .text_color(self.c(self.col().text)),
                                        ),
                                );
                            let controls = div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .flex_wrap()
                                .w_full()
                                .child(
                                    div()
                                        .flex()
                                        .gap_2()
                                        .items_center()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .size(px(7.))
                                                .flex_shrink_0()
                                                .rounded_full()
                                                .bg(self.c(color)),
                                        )
                                        .child(
                                            self.muted(v.status())
                                                .min_w_0()
                                                .text_color(self.c(color)),
                                        ),
                                )
                                .when(v.state == forwarding::State::Attention, |d| {
                                    let Some(host) = self.store.current_host(&v.rule.host).cloned()
                                    else {
                                        let rule = v.rule.clone();
                                        return d.child(
                                            self.ghost_button(
                                                ("service-choose-host", i),
                                                "Choose host",
                                            )
                                            .h(px(30.))
                                            .px_2()
                                            .on_click(
                                                cx.listener(move |s, _, w, cx| {
                                                    s.open_form(
                                                        FormKind::Forward(Some(rule.clone())),
                                                        w,
                                                        cx,
                                                    )
                                                }),
                                            ),
                                        );
                                    };
                                    d.child(
                                        self.ghost_button(("service-terminal", i), "Open terminal")
                                            .h(px(30.))
                                            .px_2()
                                            .on_click(cx.listener(move |s, _, w, cx| {
                                                s.connect(Some(host.clone()), w, cx)
                                            })),
                                    )
                                })
                                .child(
                                    self.button(
                                        ("service-toggle", i),
                                        if active {
                                            "Stop"
                                        } else if failed {
                                            "Retry"
                                        } else {
                                            "Start"
                                        },
                                    )
                                    .px(px(10.))
                                    .gap(px(6.))
                                    .text_size(px(12.))
                                    .h(px(30.))
                                    .flex_row_reverse()
                                    .child(
                                        Icon::new(IconName::Redo)
                                            .path(if active {
                                                "termviai/pause.svg"
                                            } else if failed {
                                                "termviai/reconnect.svg"
                                            } else {
                                                "termviai/play.svg"
                                            })
                                            .size(px(16.)),
                                    )
                                    .on_click(cx.listener(
                                        move |s, _, w, cx| {
                                            s.reload_host_store(w, cx);
                                            let r = if active {
                                                forwarding::manager().lock().unwrap().stop(&id)
                                            } else {
                                                forwarding::manager()
                                                    .lock()
                                                    .unwrap()
                                                    .start(&id, &s.store)
                                            };
                                            s.notify_error(r, cx);
                                        },
                                    )),
                                );
                            div()
                                .id(("service", i))
                                .min_h(px(172.))
                                .w_full()
                                .min_w_0()
                                .p_4()
                                .rounded(px(12.))
                                .bg(self.c(self.col().card))
                                .border_1()
                                .border_color(self.c(self.col().line))
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(info)
                                .child(controls)
                        }),
                ),
            );
        self.tool_page("forward-page", header, body)
            .into_any_element()
    }
    pub(super) fn can_retry_service(v: &forwarding::View) -> bool {
        !v.busy
            && matches!(
                v.state,
                forwarding::State::WaitingForNetwork
                    | forwarding::State::Retrying
                    | forwarding::State::Failed
                    | forwarding::State::Attention
            )
    }

    pub(super) fn retry_service(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.reload_host_store(w, cx);
        let Some(v) = self
            .forwarding
            .iter()
            .find(|v| v.rule.id == id && Self::can_retry_service(v))
        else {
            return;
        };
        let mut manager = forwarding::manager().lock().unwrap();
        let result = if matches!(
            v.state,
            forwarding::State::Failed | forwarding::State::Attention
        ) {
            manager.start(id, &self.store)
        } else {
            manager.retry_waiting(id, &self.store)
        };
        drop(manager);
        self.notify_error(result, cx);
    }

    pub(super) fn connection_details(
        &self,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut footer = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .border_t_1()
            .border_color(self.c(self.col().line))
            .px(px(24.))
            .py(px(14.))
            .child(
                self.ghost_button("dismiss-details", "Close details")
                    .px(px(15.))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.forward_detail = None;
                        s.monitor_reason = None;
                        cx.notify();
                    })),
            );
        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .pt_1()
            .px(px(24.))
            .pb(px(22.));
        let heading = |title: String, host: &Host, status: Div| {
            div()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(self.tinted_icon(
                            Icon::new(IconName::Replace).path("termviai/wifi-off.svg"),
                            self.c(self.col().amber),
                        ))
                        .child(status),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().font_weight(FontWeight::MEDIUM).child(title))
                        .child(self.mono(format!("{} · {}", Self::host_address(host), host.port))),
                )
        };
        let body = match self.page {
            Page::Forwarding => {
                let id = self.forward_detail.as_ref()?.clone();
                let v = self.forwarding.iter().find(|v| v.rule.id == id)?;
                let rule = v.rule.clone();
                let attention = matches!(
                    v.state,
                    forwarding::State::Attention | forwarding::State::Failed
                );
                if attention && let Some(host) = self.store.current_host(&rule.host).cloned() {
                    footer = footer.child(
                        self.icon_label_button(
                            "detail-terminal",
                            "Open terminal",
                            IconName::SquareTerminal,
                        )
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.forward_detail = None;
                            s.connect(Some(host.clone()), w, cx)
                        })),
                    );
                }
                if Self::can_retry_service(v) {
                    footer = footer.child(
                        self.primary_button("detail-retry", "Retry now")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.forward_detail = None;
                                s.retry_service(&id, w, cx);
                            })),
                    );
                }
                body.child(heading(
                    rule.name.clone(),
                    &rule.host,
                    self.badge(v.status()),
                ))
                .when(attention, |d| {
                    d.child(
                        self.info_line("This host needs your attention.", self.c(self.col().amber)),
                    )
                })
                .when_some(v.last_attempt, |d, t| {
                    d.child(div().text_color(self.theme.secondary()).child(format!(
                        "Last connection attempt · {}s ago",
                        t.elapsed().unwrap_or_default().as_secs()
                    )))
                })
                .when(
                    !v.last_failure.is_empty() && v.error != v.last_failure,
                    |d| d.child(self.muted(format!("Last failure · {}", v.last_failure))),
                )
                .when(!v.error.is_empty(), |d| {
                    d.child(
                        self.mono(v.error.clone())
                            .p_3()
                            .line_height(px(20.))
                            .rounded(px(8.))
                            .bg(self.c(self.col().field))
                            .text_color(self.c(self.col().red)),
                    )
                })
                .when(attention, |d| {
                    d.child(
                        self.icon_label_button("detail-host", "Choose host", IconName::Globe)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.forward_detail = None;
                                s.open_form(FormKind::Forward(Some(rule.clone())), w, cx)
                            })),
                    )
                })
            }
            Page::Monitor => {
                use termviai_gpui::monitor_presenter::{Issue, issue};
                let id = self.monitor_reason?;
                let e = self.monitor.entries.get(id)?;
                let host = e.host.clone();
                let problem = issue(e, &self.store);
                let failed = !e.error.is_empty();
                let missing = problem == Issue::MissingHost;
                if failed && !missing {
                    if self.store.current_host(&host).is_some() {
                        let open = host.clone();
                        footer = footer.child(
                            self.icon_label_button(
                                "monitor-open-host",
                                "Open terminal",
                                IconName::SquareTerminal,
                            )
                            .on_click(cx.listener(
                                move |s, _, w, cx| {
                                    s.monitor_reason = None;
                                    s.open_monitor_terminal(open.clone(), w, cx)
                                },
                            )),
                        );
                    }
                    footer = footer.child(
                        self.primary_button(
                            "monitor-retry-state",
                            if problem == Issue::Collector {
                                "Retry collection"
                            } else {
                                "Retry now"
                            },
                        )
                        .when(e.busy(), |d| d.opacity(0.45).cursor_default())
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if s.monitor.entries.get(id).is_some_and(|v| !v.busy()) {
                                s.monitor_reason = None;
                                let result = s.monitor.set_paused(id, false);
                                s.notify_error(result, cx)
                            }
                        })),
                    );
                }
                let mut head = div().flex().items_center().gap_2();
                if failed && !missing {
                    head = head.child(
                        self.ghost_button("monitor-technical-toggle", "Technical details")
                            .text_size(px(12.))
                            .h(px(28.))
                            .px_2()
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.monitor_technical = !s.monitor_technical;
                                cx.notify()
                            })),
                    );
                    if !e.paused && !e.needs_attention() {
                        head = head.child(
                            self.ghost_button("monitor-pause-retries", "Pause retries")
                                .h(px(28.))
                                .px_2()
                                .text_size(px(12.))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    let result = s.monitor.set_paused(id, true);
                                    s.notify_error(result, cx);
                                })),
                        );
                    }
                }
                body.child(heading(
                    host.label.clone(),
                    &host,
                    head.child(self.monitor_status(e)),
                ))
                .when(failed && !missing && self.monitor_technical, |d| {
                    d.child(
                        self.mono(format!("{}\n{}", e.recovery_hint(), e.error))
                            .p_3()
                            .bg(self.c(self.col().field)),
                    )
                })
                .when(failed && !missing, |d| {
                    d.child(self.info_line(problem.title(), self.c(self.col().amber)))
                })
                .when_some(e.updated, |d, t| {
                    d.child(
                        div()
                            .text_color(self.theme.secondary())
                            .child(format!("Last sample · {}s ago", t.elapsed().as_secs())),
                    )
                })
                .when(failed && missing, |d| d.child(self.monitor_problem(id, cx)))
                .when(failed && !missing, |d| {
                    d.child(
                        div()
                            .rounded(px(8.))
                            .bg(self.c(self.col().field))
                            .p_3()
                            .child(self.muted(problem.description()).line_height(px(20.))),
                    )
                    .child(
                        self.icon_label_button(
                            "monitor-replace-host",
                            "Choose host",
                            IconName::Globe,
                        )
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.monitor_reason = None;
                            s.open_form(FormKind::MonitorReplace(host.clone()), w, cx)
                        })),
                    )
                })
            }
            _ => return None,
        };
        Some(
            div()
                .absolute()
                .inset_0()
                .id("connection-details")
                .occlude()
                .bg(self.theme.scrim())
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(520.))
                        .max_h(w.viewport_size().height - px(40.))
                        .flex()
                        .flex_col()
                        .bg(self.c(self.col().elevated))
                        .border_1()
                        .border_color(self.c(self.col().border_strong))
                        .rounded(px(style::DIALOG_RADIUS))
                        .shadow_lg()
                        .child(
                            div()
                                .flex()
                                .flex_shrink_0()
                                .items_center()
                                .justify_between()
                                .px(px(24.))
                                .pt(px(20.))
                                .pb(px(16.))
                                .child(self.dialog_title("Connection details"))
                                .child(self.close("close-details").size(px(28.)).on_click(
                                    cx.listener(|s, _, _, cx| {
                                        s.forward_detail = None;
                                        s.monitor_reason = None;
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .id("details-scroll")
                                .min_h_0()
                                .overflow_y_scroll()
                                .child(body),
                        )
                        .child(footer),
                )
                .into_any_element(),
        )
    }
}
