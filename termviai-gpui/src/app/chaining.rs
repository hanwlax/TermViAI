use super::*;

#[derive(Clone)]
pub(super) struct ChainEditor {
    pub(super) chain: Vec<String>,
    pub(super) picks: Option<Vec<String>>,
    pub(super) legacy: String,
}

impl AppView {
    fn chain_target(&self, f: &Form, ids: &[String], cx: &App) -> Host {
        let mut h = match &f.kind {
            FormKind::Host(Some(original)) => {
                let mut h = original.clone();
                h.chain_id = original.chain_key();
                h
            }
            _ => Host {
                chain_id: "unsaved-host".into(),
                ..Default::default()
            },
        };
        h.chain = ids.to_vec();
        h.jump_host.clear();
        h.label = self.input(f, "label", cx);
        if h.label.trim().is_empty() {
            h.label = self.input(f, "address", cx);
        }
        if h.label.trim().is_empty() {
            h.label = "Destination host".into();
        }
        h
    }

    pub(super) fn chain_section(&self, f: &Form, cx: &mut Context<Self>) -> AnyElement {
        let mut target = self.chain_target(f, &f.chain, cx);
        target.jump_host.clone_from(&f.legacy_jump);
        let c = self.col();
        let (background, border, icon, summary, badge) = match self.store.chain_hops(&target) {
            Ok(hops) if hops.is_empty() && f.legacy_jump.is_empty() => (
                c.card,
                c.line,
                c.muted,
                self.muted("Direct connection"),
                None,
            ),
            Ok(hops) => {
                let (summary, badge) = if f.legacy_jump.is_empty() {
                    let n = hops.len();
                    let names = hops
                        .iter()
                        .map(|(host, _)| host.label.as_str())
                        .collect::<Vec<_>>()
                        .join(" → ");
                    (
                        format!("This device → {names} → {}", target.label),
                        format!("{n} {}", if n == 1 { "hop" } else { "hops" }),
                    )
                } else {
                    (f.legacy_jump.clone(), "OpenSSH".into())
                };
                (
                    c.card,
                    c.line,
                    c.accent,
                    self.mono(summary)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(self.c(c.text)),
                    Some(self.badge(badge)),
                )
            }
            Err(_) => (
                c.card,
                c.danger_border,
                c.danger_text,
                self.muted("Chain needs attention")
                    .text_color(self.c(c.danger_text)),
                Some(
                    self.badge("Check")
                        .bg(transparent_black())
                        .border_color(self.c(c.danger_border))
                        .text_color(self.c(c.danger_text)),
                ),
            ),
        };
        div()
            .id("open-chain")
            .w_full()
            .min_w_0()
            .h(px(76.))
            .px_4()
            .rounded(px(12.))
            .bg(self.c(background))
            .border_1()
            .border_color(self.c(border))
            .flex()
            .items_center()
            .gap_3()
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(|d| d.bg(self.c(c.hover)).border_color(self.c(c.border_strong)))
            .focus(|d| d.border_color(self.c(c.accent)))
            .child(self.tinted_icon(
                Icon::new(IconName::SquareTerminal).path("termviai/waypoints.svg"),
                self.c(icon),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).child("Host Chaining"))
                    .child(
                        summary
                            .w_full()
                            .min_w_0()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_size(px(12.))
                            .line_height(px(18.)),
                    ),
            )
            .children(badge.map(|b| b.flex_shrink_0()))
            .child(
                Icon::new(IconName::ChevronRight)
                    .size(px(14.))
                    .text_color(self.c(c.muted)),
            )
            .on_click(cx.listener(|s, _, _, cx| {
                s.edit_chain_form(
                    |f| {
                        f.chain_editor = Some(ChainEditor {
                            chain: f.chain.clone(),
                            picks: None,
                            legacy: f.legacy_jump.clone(),
                        });
                    },
                    cx,
                )
            }))
            .into_any_element()
    }

    pub(super) fn edit_chain_form(&mut self, edit: impl FnOnce(&mut Form), cx: &mut Context<Self>) {
        if let Some(f) = &mut self.drawer {
            edit(f);
        }
        cx.notify();
    }

    pub(super) fn accept_chain_editor(&mut self, cx: &mut Context<Self>) {
        self.edit_chain_form(
            |f| {
                let Some(mut editor) = f.chain_editor.take() else {
                    return;
                };
                if let Some(mut picks) = editor.picks.take() {
                    picks.append(&mut editor.chain);
                    editor.chain = picks;
                    editor.legacy.clear();
                    f.chain_editor = Some(editor);
                } else {
                    f.chain = editor.chain;
                    f.legacy_jump = editor.legacy;
                }
            },
            cx,
        );
    }

    pub(super) fn chain_editor_view(
        &self,
        f: &Form,
        editor: &ChainEditor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = self.chain_target(f, &editor.chain, cx);
        let library = self.store.chain_index();
        let mut body = div().flex().flex_col().gap_2();
        if let Some(picks) = &editor.picks {
            body = body
                .gap_4()
                .child(div().id("host-picker-search").child(self.picker_search(f)));
            let query = self.input(f, "search", cx).trim().to_lowercase();
            let mut choices = self.picker_list(300.);
            let mut count = 0;
            for (index, host) in self.store.hosts.iter().enumerate() {
                if !self.matches_host(host, &query, "") {
                    continue;
                }
                count += 1;
                let key = host.chain_key();
                let selected = picks.iter().position(|k| k == &key);
                let mut preview = target.clone();
                preview.chain = picks.clone();
                if selected.is_none() {
                    preview.chain.push(key.clone());
                }
                preview.chain.extend_from_slice(&editor.chain);
                let checked = library.hops(&preview);
                let enabled = selected.is_some() || checked.is_ok();
                let detail = if let Err(e) = checked {
                    e.to_string()
                } else if let Some(pos) = selected {
                    format!("Selected · {}", pos + 1)
                } else {
                    let inherited = library
                        .hops(host)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|(h, _)| h.label.as_str())
                        .collect::<Vec<_>>()
                        .join(" → ");
                    if inherited.is_empty() {
                        host.endpoint()
                    } else {
                        format!("Inherits {inherited}")
                    }
                };
                choices = choices.child(
                    self.host_choice(("chain-host", index), host, detail, selected.is_some())
                        .when(!enabled, |d| d.opacity(0.55).cursor_default())
                        .when(enabled, |d| {
                            d.focusable().tab_stop(true).on_click(cx.listener(
                                move |s, _, _, cx| {
                                    s.edit_chain_form(
                                        |f| {
                                            if let Some(picks) = f
                                                .chain_editor
                                                .as_mut()
                                                .and_then(|e| e.picks.as_mut())
                                            {
                                                if let Some(pos) =
                                                    picks.iter().position(|k| k == &key)
                                                {
                                                    picks.remove(pos);
                                                } else {
                                                    picks.push(key.clone());
                                                }
                                            }
                                        },
                                        cx,
                                    )
                                },
                            ))
                        }),
                );
            }
            body = if count > 0 {
                body.child(choices)
            } else {
                body.child(self.muted("No available hosts match"))
            };
            let mut preview = target.clone();
            preview.chain = picks.iter().chain(&editor.chain).cloned().collect();
            if let Ok(hops) = library.hops(&preview) {
                let names = std::iter::once("Local")
                    .chain(hops.iter().map(|(h, _)| h.label.as_str()))
                    .chain(std::iter::once(target.label.as_str()))
                    .collect::<Vec<_>>()
                    .join(" → ");
                body = body.child(self.muted(names));
            }
        } else {
            body = body.child(self.muted("Select saved hosts in connection order."));
            if !editor.legacy.is_empty() {
                body = body.child(self.muted(format!(
                    "Current OpenSSH hop: {} · Adding a saved host replaces this hop.",
                    editor.legacy
                )));
            }
            match library.hops(&target) {
                Ok(hops) => {
                    let labels = std::iter::once("This device")
                        .chain(hops.iter().map(|(host, _)| host.label.as_str()))
                        .chain(std::iter::once(target.label.as_str()))
                        .collect::<Vec<_>>();
                    body = body.child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap_2()
                            .py_2()
                            .children(labels.iter().copied().enumerate().map(|(i, name)| {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .max_w_full()
                                    .when(i > 0, |d| {
                                        d.child(Icon::new(IconName::ChevronRight).size(px(14.)))
                                    })
                                    .child(
                                        Icon::new(if i == 0 {
                                            IconName::SquareTerminal
                                        } else {
                                            IconName::Replace
                                        })
                                        .when(i > 0, |icon| {
                                            icon.path(if i + 1 < labels.len() {
                                                "termviai/waypoints.svg"
                                            } else {
                                                "termviai/server.svg"
                                            })
                                        })
                                        .size(px(14.)),
                                    )
                                    .child(self.muted(name.to_owned()).min_w_0().truncate())
                            })),
                    );
                    for (index, (host, owner)) in hops.into_iter().enumerate() {
                        let key = host.chain_key();
                        let row = self.chain_row(
                            host,
                            owner
                                .map(|p| format!("Inherited from {}", p.label))
                                .unwrap_or_else(|| "Selected host".into()),
                        );
                        body = body.child(row.when(owner.is_none(), |d| {
                            d.child(
                                self.close(("remove-chain-hop", index))
                                    .size(px(28.))
                                    .on_click(cx.listener(move |s, _, _, cx| {
                                        s.edit_chain_form(
                                            |f| {
                                                if let Some(e) = &mut f.chain_editor {
                                                    e.chain.retain(|k| k != &key)
                                                }
                                            },
                                            cx,
                                        )
                                    })),
                            )
                        }));
                    }
                }
                Err(err) => {
                    body = body.child(
                        self.muted(err.to_string())
                            .text_color(self.c(self.col().red)),
                    )
                }
            }
            body = body.child(
                self.chain_row(&target, "Destination".into())
                    .mt(px(-7.))
                    .mb(px(7.)),
            );
            body = body.child(
                self.button("chain-add", "Add a Host")
                    .flex_row_reverse()
                    .child(Icon::new(IconName::Plus).size(px(16.)))
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.edit_chain_form(
                            |f| {
                                if let Some(e) = &mut f.chain_editor {
                                    e.picks = Some(vec![])
                                }
                            },
                            cx,
                        )
                    })),
            );
        }
        body.into_any_element()
    }

    fn chain_row(&self, host: &Host, detail: String) -> Div {
        div()
            .flex()
            .items_center()
            .gap_3()
            .rounded_md()
            .bg(self.c(self.col().card))
            .border_1()
            .border_color(self.c(self.col().line))
            .px(px(14.))
            .py_2()
            .child(self.tinted_icon(
                Icon::new(IconName::SquareTerminal).path("termviai/server.svg"),
                self.c(self.col().accent),
            ))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().truncate().child(host.label.clone()))
                    .child(
                        self.muted(format!("{detail} · {}", host.endpoint()))
                            .truncate(),
                    ),
            )
    }
}

#[cfg(windows)]
pub(super) fn ui_animation_enabled() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        let mut enabled = 1i32;
        // SPI_GETCLIENTAREAANIMATION writes one Win32 BOOL into the supplied buffer.
        unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some(std::ptr::addr_of_mut!(enabled).cast()),
                Default::default(),
            )
        }
        .is_err()
            || enabled != 0
    })
}

#[cfg(not(windows))]
pub(super) fn ui_animation_enabled() -> bool {
    true
}

impl AppView {
    pub(super) fn route_progress(&self, pane: &Pane, view: &authentication::View) -> AnyElement {
        let colors = self.col();
        // Long routes use a vertical rail so every node stays readable in a split pane.
        let vertical = pane.session.route.len() > 4;
        let mut row = div()
            .flex()
            .w_full()
            .when(vertical, |d| d.flex_col().py_2())
            .when(!vertical, |d| d.flex_wrap().items_center().gap_2());
        let active = view.hop + 1;
        let failed_hop = matches!(view.phase, Phase::Failed | Phase::Closed)
            || (view.phase == Phase::Waiting && !view.error.is_empty());
        let hop_color = |index| {
            if index == active && failed_hop {
                colors.red
            } else if index < active || (index == active && view.authenticated) {
                colors.green
            } else if index == active {
                colors.accent
            } else {
                colors.muted
            }
        };
        let names = std::iter::once("Local").chain(pane.session.route.iter().map(|h| {
            if h.label.is_empty() {
                h.address.as_str()
            } else {
                h.label.as_str()
            }
        }));
        for (index, name) in names.enumerate() {
            let current = index == active;
            let completed = index < active || (current && view.authenticated);
            let failed = current && failed_hop;
            let connecting = current && matches!(view.phase, Phase::Trying | Phase::Opening);
            let moving = connecting && !completed && ui_animation_enabled();
            let fill = self.c(hop_color(index));
            let status = if index == 0 {
                "This device"
            } else if failed {
                "Failed"
            } else if completed {
                "Connected"
            } else if connecting {
                "Connecting"
            } else if current {
                "Authenticate"
            } else {
                "Waiting"
            };
            if !vertical {
                let icon = if index == 0 {
                    Icon::new(IconName::SquareTerminal)
                } else if index < pane.session.route.len() {
                    Icon::new(IconName::Replace).path("termviai/waypoints.svg")
                } else {
                    Icon::new(IconName::SquareTerminal).path("termviai/server.svg")
                };
                let text = if index == 0 { "This device" } else { name };
                let tip = format!("{text} · {status}");
                row = row.child(
                    div()
                        .id(("route-hop", index))
                        .max_w_full()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(index > 0, |d| {
                            d.child(
                                Icon::new(IconName::ChevronRight)
                                    .size(px(14.))
                                    .text_color(self.c(colors.muted)),
                            )
                        })
                        .child(icon.size(px(14.)).text_color(fill))
                        .child(
                            self.muted(text.to_owned())
                                .text_color(if current {
                                    fill
                                } else {
                                    self.theme.secondary()
                                })
                                .min_w_0()
                                .truncate(),
                        )
                        .tooltip(move |_, cx| {
                            cx.new(|_| gpui_component::tooltip::Tooltip::new(tip.clone()))
                                .into()
                        }),
                );
                continue;
            }
            // Both halves of a link take their color from the destination hop.
            let half = |destination: usize, packet: bool| {
                let rail = div()
                    .relative()
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .when(vertical, |d| d.w(px(6.)))
                    .when(!vertical, |d| d.h(px(6.)));
                if destination == 0 || destination > pane.session.route.len() {
                    return rail;
                }
                let color = if destination <= active {
                    self.c(hop_color(destination)).opacity(0.6)
                } else {
                    self.c(colors.line)
                };
                rail.child(
                    div()
                        .bg(color)
                        .when(vertical, |d| d.w(px(2.)).h_full())
                        .when(!vertical, |d| d.h(px(2.)).w_full()),
                )
                .when(packet, |d| {
                    d.child(
                        div()
                            .absolute()
                            .size(px(6.))
                            .rounded_full()
                            .bg(fill)
                            .with_animation(
                                ("chain-packet", index),
                                Animation::new(Duration::from_millis(1100)).repeat(),
                                move |dot, t| {
                                    if vertical {
                                        dot.left_0().top(relative(t))
                                    } else {
                                        dot.top_0().left(relative(t))
                                    }
                                },
                            ),
                    )
                })
            };
            let mark = if index == 0 {
                IconName::SquareTerminal
            } else if failed {
                IconName::Close
            } else if completed {
                IconName::Check
            } else {
                IconName::Globe
            };
            let circle = div()
                .relative()
                .size(px(30.))
                .flex_shrink_0()
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(self.c(colors.card))
                .border_1()
                .border_color(fill)
                .child(Icon::new(mark).size(px(14.)).text_color(fill))
                .when(moving, |d| {
                    d.child(
                        div()
                            .absolute()
                            .rounded_full()
                            .border_1()
                            .border_color(fill)
                            .with_animation(
                                ("chain-pulse", index),
                                Animation::new(Duration::from_millis(1100)).repeat(),
                                |ring, t| ring.inset(px(-4. * t)).opacity(1. - t),
                            ),
                    )
                });
            let track = div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .when(vertical, |d| d.flex_col().w(px(30.)).h_full())
                .when(!vertical, |d| d.w_full())
                .child(half(index, moving))
                .child(circle)
                .child(half(index + 1, false));
            let labels = div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .when(vertical, |d| d.flex_1())
                .when(!vertical, |d| {
                    d.w_full().items_center().px_2().text_center()
                })
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(name.to_owned()),
                )
                .child(self.muted(status));
            row = row.child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .when(vertical, |d| d.h(px(48.)).gap_3())
                    .when(!vertical, |d| d.flex_col().flex_1())
                    .child(track)
                    .child(labels),
            );
        }
        row.into_any_element()
    }
}
