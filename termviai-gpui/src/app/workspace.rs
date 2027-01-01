use super::*;
use anyhow::{Context as _, ensure};
impl AppView {
    pub(super) fn prepare_auth(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let ids: Vec<_> = self.panes.keys().copied().collect();
        for id in ids {
            let v = self.panes[&id].session.auth_view();
            if matches!(v.phase, Phase::Waiting | Phase::Challenge)
                && self.panes[&id]
                    .form
                    .as_ref()
                    .is_none_or(|f| f.auth_hop != v.hop)
            {
                let f = self.make_form(FormKind::Auth(id), w, cx);
                self.panes.get_mut(&id).unwrap().form = Some(f);
            }
            if v.phase == Phase::Challenge {
                let replace = self.panes[&id]
                    .form
                    .as_ref()
                    .is_some_and(|f| f.challenge_stamp != v.revision);
                if replace {
                    let fields = v
                        .prompts
                        .iter()
                        .map(|(label, echo)| {
                            cx.new(|cx| {
                                InputState::new(w, cx)
                                    .placeholder(label.clone())
                                    .masked(!echo)
                            })
                        })
                        .collect();
                    let f = self.panes.get_mut(&id).unwrap().form.as_mut().unwrap();
                    f.challenges = fields;
                    f.challenge_stamp = v.revision;
                }
            }
        }
    }
    fn submit_auth(&mut self, id: usize, cx: &mut Context<Self>) {
        let result = (|| -> anyhow::Result<()> {
            let p = self.panes.get(&id).context("Terminal closed")?;
            let f = p.form.clone().context("Authentication page closed")?;
            let control = p.session.auth.clone();
            let view = control.view();
            ensure!(
                view.hop == f.auth_hop && matches!(view.phase, Phase::Waiting | Phase::Challenge),
                "Authentication request changed"
            );
            let phase = view.phase;
            if phase == Phase::Challenge {
                let answers = f
                    .challenges
                    .iter()
                    .map(|f| f.read(cx).value().to_string())
                    .collect();
                ensure!(
                    f.challenge_stamp == view.revision,
                    "Authentication prompt changed"
                );
                control.respond(view.revision, authentication::Command::Answers(answers))?;
                return Ok(());
            }
            let original = p
                .session
                .route
                .get(view.hop)
                .cloned()
                .context("SSH node unavailable")?;
            let original = self
                .store
                .current_host(&original)
                .cloned()
                .unwrap_or(original);
            let mut chosen = original.clone();
            chosen.authentication = Some(f.mode);
            let mut secret = String::new();
            match f.mode {
                Authentication::Password => {
                    chosen.username = self.input(&f, "user", cx);
                    let password = self.input(&f, "password", cx);
                    ensure!(!password.is_empty(), "Enter a password");
                    secret = format!("session-auth-{}", new_credential_id());
                    wezterm_ssh::credentials::save(&secret, &password, false)?;
                    chosen.session_credential = secret.clone();
                }
                Authentication::Key => {
                    chosen.key_username = self.input(&f, "key_user", cx);
                    if f.keychain {
                        chosen.key_label = f.key.clone();
                        chosen.identity_file.clear();
                    } else {
                        chosen.key_label.clear();
                        chosen.identity_file = self.input(&f, "path", cx);
                    }
                }
                Authentication::Identity => chosen.identity_id = f.identity.clone(),
            }
            let pending = Pending {
                attempted: false,
                original: original.clone(),
                selected: chosen.clone(),
                mode: f.mode,
                secret,
                saved: self.store.hosts.contains(&original),
            };
            chosen.resolve_identity(&self.store)?;
            chosen.validate()?;
            let candidate = session::candidate(
                format!("{:?}", f.mode),
                Ok(chosen),
                self.settings.keepalive(),
            );
            ensure!(
                candidate.error.is_none(),
                "{}",
                candidate
                    .error
                    .as_deref()
                    .unwrap_or("Invalid authentication")
            );
            control.respond(view.revision, authentication::Command::Retry(candidate))?;
            let p = self.panes.get_mut(&id).unwrap();
            p.pending.insert(view.hop, pending);
            p.error.clear();
            Ok(())
        })();
        if let Err(e) = result {
            if let Some(p) = self.panes.get_mut(&id) {
                if let Some(f) = &mut p.form {
                    f.error = format!("{e:#}");
                } else {
                    p.error = format!("{e:#}");
                }
            }
        }
        cx.notify();
    }
    fn auth_card(&self, view: &authentication::View, content: Div, footer: Div) -> Div {
        // Keep space around a single prompt. Expanded logs, fingerprints and
        // credential fields already provide their own vertical separation.
        let dense = matches!(view.phase, Phase::Waiting | Phase::Verify) || view.retry_hop;
        let footer = footer.mt(px(if view.phase == Phase::Waiting {
            16.
        } else if view.phase == Phase::Verify {
            16.
        } else if dense {
            8.
        } else {
            14.
        }));
        #[cfg(test)]
        let footer = footer
            .id("auth-footer")
            .when_some(self.scrollers.get("measure-auth-footer"), |row, handle| {
                row.track_scroll(handle)
            });
        // Let the wrapped text establish the body height before placing the footer.
        div()
            .flex_1()
            .min_w_0()
            .max_w(px(520.))
            .p(px(16.))
            .rounded(px(12.))
            .bg(self.c(self.col().card))
            .border_1()
            .border_color(self.c(if view.host_key_changed {
                self.col().danger_border
            } else {
                self.col().line
            }))
            .child(content)
            .when(matches!(view.phase, Phase::Trying | Phase::Opening), |d| {
                d.pb(px(30.))
            })
            .when(
                matches!(
                    view.phase,
                    Phase::Verify
                        | Phase::Waiting
                        | Phase::Challenge
                        | Phase::Failed
                        | Phase::Closed
                ),
                |d| d.child(footer),
            )
    }
    pub(super) fn auth_view(&self, id: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = &self.panes[&id];
        let view = p.session.auth_view();
        let busy = p
            .session
            .remote
            .busy
            .load(std::sync::atomic::Ordering::Acquire)
            && p.session.remote.ticket().is_some()
            && matches!(view.phase, Phase::Failed | Phase::Closed);
        let title = match view.phase {
            _ if busy => "Session in use",
            Phase::Failed | Phase::Closed if p.session.remote.ticket().is_some() => {
                "Connection interrupted"
            }
            Phase::Verify if view.host_key_changed => "SSH host key changed",
            Phase::Verify => "Verify SSH host",
            Phase::Challenge => "Additional authentication",
            Phase::Waiting if !view.error.is_empty() => "Authentication failed",
            Phase::Waiting => "Choose authentication",
            Phase::Failed | Phase::Closed => "Connection unavailable",
            Phase::Opening => "Opening shell…",
            _ if view.authenticated => "Opening shell…",
            _ => "Connecting…",
        };
        let checking = matches!(view.phase, Phase::Trying | Phase::Opening);
        let verified = view.phase == Phase::Verify && !view.host_key_changed;
        let glyph = if checking {
            Icon::new(IconName::LoaderCircle)
        } else if verified {
            Icon::new(IconName::CircleCheck).path("termviai/shield.svg")
        } else {
            Icon::new(IconName::TriangleAlert)
        };
        let status = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.))
            .pt(px(if view.phase == Phase::Verify || p.show_auth_logs {
                18.
            } else {
                18.
            }))
            .border_t_1()
            .border_color(self.c(self.col().line))
            .child(self.tinted_icon(
                glyph,
                self.c(if checking || verified {
                    self.col().accent
                } else {
                    self.col().amber
                }),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(self.section_title(title))
                    .when_some(p.session.route.get(view.hop), |d, h| {
                        let endpoint = if h.username.is_empty() {
                            h.endpoint()
                        } else {
                            format!("{}@{}", h.username, h.endpoint())
                        };
                        d.child(self.muted(format!(
                            "Hop {} of {} · {endpoint}",
                            view.hop + 1,
                            p.session.route.len()
                        )))
                    }),
            );
        let mut content = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.route_progress(p, &view))
            .child(
                status.when(p.show_auth_logs && view.phase != Phase::Verify, |d| {
                    d.mb(px(-4.))
                }),
            )
            .when(view.phase == Phase::Trying, |d| {
                d.child(if view.label.is_empty() {
                    "Opening secure connection…".to_owned()
                } else {
                    format!("Trying {}", view.label)
                })
            });
        if !p.error.is_empty() {
            content = content.child(self.notice("Connection error", p.error.clone()));
        }
        if view.phase == Phase::Waiting {
            if let Some(f) = &p.form {
                content = content.child(self.form_content(f, Some(id), cx));
            }
        }
        if view.phase == Phase::Verify {
            content = content
                .child(self.info_line(
                    "Compare the fingerprint with one from a trusted source.",
                    self.c(if view.host_key_changed {
                        self.col().red
                    } else {
                        self.col().blue
                    }),
                ))
                .child(
                    div()
                        .w_full()
                        .max_w(px(520.))
                        .min_w_0()
                        .p_3()
                        .rounded_md()
                        .bg(self.c(self.col().code_bg))
                        .border_1()
                        .border_color(self.c(self.col().line))
                        .when(view.host_key_changed, |d| {
                            d.bg(self.col().warning_fill())
                                .border_color(self.c(self.col().danger_border))
                        })
                        .flex()
                        .flex_col()
                        .gap_0()
                        .py(px(10.))
                        .children(view.error.lines().map(|line| {
                            self.mono(line.to_owned())
                                .min_w_0()
                                .text_color(self.c(self.col().text))
                        })),
                );
        } else if busy {
            content = content.child(self.info_line(
                "Another client is attached to this session.",
                self.c(self.col().amber),
            ));
        } else if !view.error.is_empty() {
            let label = if p.host.is_some() {
                "SSH connection error"
            } else {
                "Local terminal error"
            };
            content = content.child(
                self.info_line(format!("{label} · {}", view.error), self.c(self.col().red))
                    .when(view.phase == Phase::Waiting, |d| d.mt(px(-4.))),
            );
        }
        if view.phase == Phase::Challenge {
            if let Some(f) = &p.form {
                for (i, field) in f.challenges.iter().enumerate() {
                    content = content.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(self.muted(
                                view.prompts.get(i).map(|v| v.0.clone()).unwrap_or_default(),
                            ))
                            .child(Input::new(field).min_h(px(38.)).when(
                                view.prompts.get(i).is_some_and(|(_, echo)| !*echo),
                                |input| input.suffix(self.reveal_control(field)),
                            )),
                    );
                }
            }
        }
        let (logs_label, logs_icon) = if p.show_auth_logs {
            ("Hide logs", IconName::ChevronUp)
        } else {
            ("Show logs", IconName::ChevronDown)
        };
        content = content.child(
            div().flex().justify_center().child(
                self.ghost_button(("hop-logs", id), logs_label)
                    .w_full()
                    .h(px(30.))
                    .gap(px(6.))
                    .text_size(px(12.))
                    .flex_row_reverse()
                    .child(Icon::new(logs_icon).size(px(16.)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(p) = s.panes.get_mut(&id) {
                            p.show_auth_logs = !p.show_auth_logs;
                        }
                        cx.notify();
                    })),
            ),
        );
        if p.show_auth_logs {
            content = content.child(
                div()
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.c(self.col().line))
                    .bg(self.c(self.col().code_bg))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .when(view.logs.is_empty(), |d| {
                        d.child(self.mono("No connection events recorded yet."))
                    })
                    .children(
                        view.logs
                            .iter()
                            .map(|l| self.mono(l.clone()).text_size(px(11.5))),
                    ),
            );
        }
        let mut footer = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap_2()
            .flex_shrink_0();
        match view.phase {
            Phase::Verify => {
                let control = p.session.auth.clone();
                let revision = view.revision;
                let reject = p.session.auth.clone();
                footer = footer.child(self.ghost_button(("reject-host", id), "Cancel").on_click(
                    cx.listener(move |s, _, _, cx| {
                        s.notify_error(reject.answer_host(revision, false), cx);
                    }),
                ));
                let action = if view.host_key_changed {
                    "Replace key & Connect"
                } else {
                    "Trust & Connect"
                };
                footer = footer.child(
                    (if view.host_key_changed {
                        self.danger_button(("trust-host", id), action)
                    } else {
                        self.primary_button(("trust-host", id), action)
                    })
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let r = control.answer_host(revision, true);
                        s.notify_error(r, cx);
                    })),
                );
            }
            Phase::Waiting | Phase::Challenge => {
                footer = footer.child(
                    self.primary_button(
                        ("retry-auth", id),
                        if view.phase == Phase::Challenge {
                            "Continue"
                        } else {
                            "Connect & Save"
                        },
                    )
                    .on_click(cx.listener(move |s, _, _, cx| s.submit_auth(id, cx))),
                )
            }
            _ if busy => {
                footer = footer
                    .child(
                        self.button(("plain-ssh", id), "Open ordinary SSH")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.open_remote(id, Intent::Plain, w, cx)
                            })),
                    )
                    .child(
                        self.primary_button(("take-over", id), "Take over session")
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.restart_with_control(id, true, w, cx)
                            })),
                    );
            }
            Phase::Failed if view.retry_hop => {
                footer = footer.child(
                    self.primary_button(("retry-hop", id), "Retry node")
                        .on_click(cx.listener(move |s, _, w, cx| s.reconnect_pane(id, w, cx))),
                );
            }
            Phase::Failed | Phase::Closed => {
                footer = footer.child(
                    self.primary_button(("retry-session", id), "Reconnect")
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.reconnect_pane(id, w, cx);
                            s.focused = Some(id);
                            s.panes[&id].view.focus_handle(cx).focus(w);
                            cx.notify();
                        })),
                )
            }
            _ => {}
        }
        let card_row = div()
            .min_w_0()
            .flex()
            .items_start()
            .pt(px(26.))
            .justify_center()
            .child(self.auth_card(&view, content, footer));
        #[cfg(test)]
        let card_row = card_row
            .id(("auth-card-row", id))
            .when_some(self.scrollers.get("measure-auth-card"), |row, handle| {
                row.track_scroll(handle)
            });
        div()
            .track_focus(&p.view.focus_handle(cx))
            .relative()
            .size_full()
            .bg(self.c(self.col().bg))
            .child(
                div()
                    .id(("auth-scroll", id))
                    .absolute()
                    .inset_0()
                    .track_scroll(&p.auth_scroll)
                    .vertical_scrollbar(&p.auth_scroll)
                    .overflow_y_scroll()
                    .p_4()
                    .grid()
                    .grid_cols(1)
                    .child(card_row),
            )
            .into_any_element()
    }
    pub(super) fn toggle_zoom(
        &mut self,
        tab_id: usize,
        pane: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) else {
            return;
        };
        let members = tab.layout.panes();
        if members.len() < 2 || !members.contains(&pane) {
            return;
        }
        tab.zoom = if tab.zoom == Some(pane) {
            None
        } else {
            Some(pane)
        };
        tab.last_focused = Some(pane);
        self.focused = Some(pane);
        self.panes[&pane].view.focus_handle(cx).focus(w);
        cx.notify();
    }
    pub(super) fn terminal_page(
        &self,
        tab_id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(t) = self.tabs.iter().find(|t| t.id == tab_id) else {
            return div().into_any_element();
        };
        let mut layout = t.layout.clone();
        if let Some(drag) = &self.drag_source {
            if let Some(source) = drag.pane {
                if drag.tab == tab_id {
                    if let Some(removed) = layout.clone().remove(source) {
                        layout = removed;
                    }
                }
            }
        }
        if let Some(zoom) = t.zoom {
            layout = Layout::Pane(zoom);
        }
        let ids = t.layout.visual_panes();
        let count = ids.len();
        let counts = self.pane_counts(&ids);
        let status = counts.status();
        let reconnect = |cx: &Context<Self>| {
            self.button("reconnect-offline", "Reconnect offline")
                .h(px(28.))
                .on_click(cx.listener(move |s, _, w, cx| s.reconnect(tab_id, w, cx)))
        };
        let mut page = div().flex_1().min_h_0().min_w_0().flex().flex_col().child(
            div()
                .flex_1()
                .min_h_0()
                .p(px(6.))
                .child(self.layout_view(&layout, tab_id, vec![], cx)),
        );
        if count > 1 {
            let selected = if t.broadcast.enabled() {
                t.broadcast.member_count()
            } else {
                0
            };
            let all = selected == count;
            let fraction = t.tray_fraction(Instant::now());
            if t.tray_motion
                .is_some_and(|(start, _)| start.elapsed() < Duration::from_millis(180))
            {
                window.request_animation_frame();
            }
            if fraction > 0. {
                let members = div()
                    .id(("broadcast-members", tab_id))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .overflow_x_scroll()
                    .children(ids.iter().map(|id| {
                        let id = *id;
                        let p = &self.panes[&id];
                        let on = t.broadcast.enabled() && t.broadcast.is_member(id);
                        let status = p.session.status();
                        let label = p
                            .host
                            .as_ref()
                            .map(|h| {
                                if h.label.is_empty() {
                                    h.address.clone()
                                } else {
                                    h.label.clone()
                                }
                            })
                            .unwrap_or("Local".into());
                        div()
                            .id(("broadcast-member", id))
                            .on_mouse_down(MouseButton::Left, preserve_input_focus)
                            .h(px(30.))
                            .min_w(px(68.))
                            .max_w(px(190.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(10.))
                            .rounded_md()
                            .border_1()
                            .border_color(if on {
                                self.c(self.col().amber)
                            } else {
                                self.c(self.col().line)
                            })
                            .bg(if on {
                                self.col().warning_fill()
                            } else {
                                gpui::transparent_black()
                            })
                            .text_size(px(12.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(self.c(if on {
                                self.col().text
                            } else {
                                self.col().muted
                            }))
                            .cursor_pointer()
                            .hover(|d| {
                                d.bg(self.c(self.col().icon_hover))
                                    .border_color(self.c(self.col().muted))
                            })
                            .child(
                                Icon::new(if on {
                                    IconName::CircleCheck
                                } else {
                                    IconName::SquareTerminal
                                })
                                .size(px(16.))
                                .flex_shrink_0()
                                .text_color(self.c(if on {
                                    self.col().amber
                                } else {
                                    self.col().muted
                                })),
                            )
                            .child(div().min_w_0().truncate().child(label))
                            .when(status != PaneStatus::Online, |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(11.))
                                        .text_color(self.c(self.status_color(status)))
                                        .child(if status == PaneStatus::Offline {
                                            "Offline"
                                        } else {
                                            "Connecting"
                                        }),
                                )
                            })
                            .on_click(cx.listener(move |s, _, _, cx| s.member(tab_id, id, cx)))
                    }));
                page = page.child(
                    div()
                        .h(px(49. * fraction))
                        .flex_shrink_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .h(px(49.))
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .px(px(14.))
                                .bg(self.c(self.col().top))
                                .border_t_1()
                                .border_color(self.c(self.col().line))
                                .child(self.muted("Send to").flex_shrink_0())
                                .child(members)
                                .child(
                                    div()
                                        .id(("broadcast-select-all", tab_id))
                                        .on_mouse_down(MouseButton::Left, preserve_input_focus)
                                        .flex_shrink_0()
                                        .h(px(30.))
                                        .px(px(11.))
                                        .flex()
                                        .items_center()
                                        .rounded_md()
                                        .cursor_pointer()
                                        .text_size(px(12.))
                                        .text_color(self.c(self.col().muted))
                                        .hover(|d| d.bg(self.c(self.col().icon_hover)))
                                        .child(if all { "Clear selection" } else { "Select all" })
                                        .on_click(cx.listener(move |s, _, _, cx| {
                                            s.broadcast_all(tab_id, cx)
                                        })),
                                ),
                        ),
                );
            }
            return page
                .child(
                    div()
                        .h(px(34.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px_2()
                        .bg(self.c(self.col().top))
                        .border_t_1()
                        .border_color(self.c(self.col().line))
                        .child(
                            div()
                                .id(("broadcast-power", tab_id))
                                .on_mouse_down(MouseButton::Left, preserve_input_focus)
                                .size(px(28.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_md()
                                .cursor_pointer()
                                .hover(|d| d.bg(self.c(self.col().icon_hover)))
                                .child(self.radio(all))
                                .on_click(
                                    cx.listener(move |s, _, _, cx| s.broadcast_all(tab_id, cx)),
                                ),
                        )
                        .child(
                            div()
                                .id(("broadcast-expand", tab_id))
                                .on_mouse_down(MouseButton::Left, preserve_input_focus)
                                .min_w_0()
                                .h(px(30.))
                                .bg(self.c(self.col().card))
                                .border_1()
                                .border_color(self.c(self.col().line))
                                .px(px(10.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .rounded_full()
                                .text_size(px(12.))
                                .cursor_pointer()
                                .hover(|d| d.bg(self.c(self.col().icon_hover)))
                                .child(div().min_w_0().truncate().child(if selected == 0 {
                                    "Broadcast off".into()
                                } else {
                                    format!("Broadcast to {selected} terminals")
                                }))
                                .child(
                                    Icon::new(if t.tray {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronUp
                                    })
                                    .size(px(16.))
                                    .text_color(self.c(self.col().muted)),
                                )
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    if let Some(t) = s.tabs.iter_mut().find(|t| t.id == tab_id) {
                                        t.toggle_tray();
                                    }
                                    cx.notify();
                                })),
                        )
                        .when_some(t.zoom, |d, pane| {
                            d.child(
                                self.button(
                                    "restore-zoom",
                                    format!("Zoomed (1/{count}) · Restore"),
                                )
                                .h(px(30.))
                                .px(px(10.))
                                .gap(px(6.))
                                .text_size(px(12.))
                                .bg(self.selection())
                                .text_color(self.c(self.col().accent))
                                .flex_row_reverse()
                                .child(Icon::new(IconName::Minimize).size(px(16.)))
                                .on_mouse_down(MouseButton::Left, preserve_input_focus)
                                .on_click(cx.listener(
                                    move |s, _, w, cx| s.toggle_zoom(tab_id, pane, w, cx),
                                )),
                            )
                        })
                        .child(div().flex_1())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.))
                                .child(self.status_dot(self.status_color(status)))
                                .child(self.muted(counts.label())),
                        )
                        .when(counts.offline > 0, |d| d.child(reconnect(cx))),
                )
                .into_any_element();
        }
        page.child(
            div()
                .min_h(px(34.))
                .bg(self.c(self.col().top))
                .border_t_1()
                .border_color(self.c(self.col().line))
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_3()
                .px_3()
                .child(div().flex_1())
                .child(self.status_dot(self.status_color(status)))
                .child(
                    self.muted(match status {
                        PaneStatus::Online
                            if ids
                                .first()
                                .and_then(|id| self.panes.get(id))
                                .is_some_and(|p| p.host.is_none()) =>
                        {
                            "Local · PTY"
                        }
                        PaneStatus::Online => "Connected · SSH",
                        PaneStatus::Connecting => "Connecting…",
                        PaneStatus::Offline => "Offline",
                    })
                    .when(status != PaneStatus::Online, |d| {
                        d.text_color(self.c(self.status_color(status)))
                    }),
                )
                .when(counts.offline > 0, |d| d.child(reconnect(cx))),
        )
        .into_any_element()
    }

    fn split_handle(&self, horizontal: bool, drag: ResizeDrag) -> Stateful<Div> {
        div()
            .id(SharedString::from(format!(
                "divider-{}-{:?}-{:?}",
                drag.tab,
                drag.path,
                drag.quad.map(|(_, grip)| grip)
            )))
            .group("split-divider")
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .when(horizontal, |d| {
                d.py(px(4.)).cursor(CursorStyle::ResizeLeftRight)
            })
            .when(!horizontal, |d| {
                d.px(px(4.)).cursor(CursorStyle::ResizeUpDown)
            })
            .bg(self.c(self.col().top))
            .child(
                div()
                    .rounded_full()
                    .when(horizontal, |d| d.w(px(2.)).h_full())
                    .when(!horizontal, |d| d.h(px(2.)).w_full())
                    .group_hover("split-divider", |d| d.bg(self.c(self.col().accent)))
                    .group_drag_over::<ResizeDrag>("split-divider", |d| {
                        d.bg(self.c(self.col().accent))
                    }),
            )
            .on_drag(drag, |value, _, _, cx| cx.new(|_| value.clone()))
    }

    fn layout_view(
        &self,
        layout: &Layout,
        tab: usize,
        path: Vec<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match layout {
            Layout::Pane(id) => self.pane_view(*id, tab, cx),
            Layout::Split {
                axis,
                ratio,
                first,
                second,
            } => {
                let horizontal = *axis == SplitAxis::Horizontal;
                let mut a = path.clone();
                a.push(false);
                let mut b = path.clone();
                b.push(true);
                const GUTTER: f32 = 6.;
                const SNAP: f32 = 5.;
                let quad = layout.quad_split();
                let drag = |quad| ResizeDrag {
                    tab,
                    path: path.clone(),
                    quad,
                };
                let mut gutter = div()
                    .flex_shrink_0()
                    .flex()
                    .when(horizontal, |d| d.w(px(GUTTER)).h_full().flex_col())
                    .when(!horizontal, |d| d.h(px(GUTTER)).w_full());
                if let Some(q) = quad.filter(|q| q.aligned()) {
                    let ratio = q.branches[0];
                    gutter = gutter
                        .child(
                            div()
                                .flex_shrink_0()
                                .when(horizontal, |d| d.h(relative(ratio)).w_full())
                                .when(!horizontal, |d| d.w(relative(ratio)).h_full())
                                .child(self.split_handle(
                                    horizontal,
                                    drag(Some((q, QuadGrip::Segment(0)))),
                                )),
                        )
                        .child(div().flex_1().min_h_0().min_w_0().child(
                            self.split_handle(horizontal, drag(Some((q, QuadGrip::Segment(1))))),
                        ));
                } else {
                    gutter = gutter.child(self.split_handle(horizontal, drag(None)));
                }
                let p = path.clone();
                let mut split = div()
                    .id(SharedString::from(format!("split-{tab}-{path:?}")))
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .relative()
                    .flex()
                    .when(!horizontal, |d| d.flex_col())
                    .on_drag_move::<ResizeDrag>(cx.listener(
                        move |s, e: &DragMoveEvent<ResizeDrag>, _, cx| {
                            let drag = e.drag(cx);
                            if drag.tab != tab || drag.path != p {
                                return;
                            }
                            let Some(t) = s.tabs.iter_mut().find(|t| t.id == tab) else {
                                return;
                            };
                            let size = e.bounds.size;
                            if size.width <= px(GUTTER) || size.height <= px(GUTTER) {
                                return;
                            }
                            let point = e.event.position - e.bounds.origin;
                            let position = [
                                (point.x - px(GUTTER / 2.)) / size.width,
                                (point.y - px(GUTTER / 2.)) / size.height,
                            ];
                            let snap = [px(SNAP) / size.width, px(SNAP) / size.height];
                            if let Some((start, grip)) = drag.quad {
                                if let Some(node) = t.layout.at_mut(&p) {
                                    start.resize(node, grip, position, snap);
                                }
                            } else {
                                let axis = usize::from(!horizontal);
                                t.layout.resize_divider(&p, position[axis], snap[axis]);
                            }
                            cx.notify();
                        },
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .min_h_0()
                            .flex_shrink_0()
                            .when(horizontal, |d| d.w(relative(*ratio)).h_full())
                            .when(!horizontal, |d| d.h(relative(*ratio)).w_full())
                            .child(self.layout_view(first, tab, a, cx)),
                    )
                    .child(gutter)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(self.layout_view(second, tab, b, cx)),
                    );
                if let Some(q) = quad {
                    // Paint the intersection last so all four quadrants share its hit target.
                    for (i, &branch) in q.branches.iter().enumerate() {
                        if i == 1 && q.aligned() {
                            break;
                        }
                        let (x, y) = if horizontal {
                            (q.spine, branch)
                        } else {
                            (branch, q.spine)
                        };
                        let grip = if q.aligned() {
                            QuadGrip::Center
                        } else {
                            QuadGrip::Junction(i)
                        };
                        split = split.child(
                            div()
                                .id(("resize-junction", i))
                                .absolute()
                                .left(relative(x))
                                .top(relative(y))
                                .ml(px(-3.))
                                .mt(px(-3.))
                                .size(px(GUTTER + 6.))
                                .occlude()
                                .cursor(CursorStyle::Crosshair)
                                .group("resize-junction")
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .size(px(6.))
                                        .rounded_full()
                                        .group_hover("resize-junction", |d| {
                                            d.bg(self.c(self.col().accent))
                                        }),
                                )
                                .on_drag(drag(Some((q, grip))), |value, _, _, cx| {
                                    cx.new(|_| value.clone())
                                }),
                        );
                    }
                }
                split.into_any_element()
            }
        }
    }
    fn pane_view(&self, id: usize, tab: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(p) = self.panes.get(&id) else {
            return div().into_any_element();
        };
        let t = self.tabs.iter().find(|t| t.id == tab).unwrap();
        let group = t.layout.panes().len() > 1;
        let on = t.broadcast.enabled() && t.broadcast.is_member(id);
        let label = p
            .host
            .as_ref()
            .map(|h| h.label.clone())
            .unwrap_or("Local terminal".into());
        let drag = Drag {
            pane: Some(id),
            tab,
            label: label.clone(),
        };
        let state = p.session.auth_view();
        let has_terminal = p.session.online() || p.session.state.lock().unwrap().bytes > 0;
        let owner = cx.entity();
        let header = div()
            .id(("pane-header", id))
            .h(px(36.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_2()
            .pl_2()
            .pr(px(6.))
            .bg(self.c(if self.focused == Some(id) {
                self.col().soft
            } else {
                self.col().side
            }))
            .rounded_t(px(7.))
            .border_b_1()
            .border_color(self.c(self.col().line).opacity(0.55))
            .child(
                div()
                    .id(("pane-drag", id))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor(CursorStyle::PointingHand)
                    .child(
                        div()
                            .id(("pane-actions", id))
                            .size(px(18.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_md()
                            .hover(|d| d.bg(self.c(self.col().hover)))
                            .child(
                                Icon::new(IconName::EllipsisVertical)
                                    .path("termviai/grip.svg")
                                    .size(px(15.)),
                            )
                            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                s.menu = Some((MenuKind::Pane(tab, id), e.position()));
                                cx.notify();
                            })),
                    )
                    .child(self.status_dot(self.status_color(p.session.status())))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label),
                    )
                    .when_some(p.session.remote.ticket(), |d, ticket| {
                        let status = if p
                            .session
                            .remote
                            .expired
                            .load(std::sync::atomic::Ordering::Acquire)
                        {
                            "Ended"
                        } else {
                            "Persistent"
                        };
                        d.child(
                            self.muted(status)
                                .min_w_0()
                                .truncate()
                                .id(("remote-id", id))
                                .tooltip(move |_, cx| {
                                    cx.new(|_| {
                                        gpui_component::tooltip::Tooltip::new(format!(
                                            "{status} · {}",
                                            ticket.short_id()
                                        ))
                                    })
                                    .into()
                                }),
                        )
                    })
                    .when_some(p.host.as_ref(), |d, h| {
                        d.child(self.mono(h.address.clone()).min_w_0().truncate())
                    })
                    .on_mouse_down(MouseButton::Left, preserve_input_focus)
                    .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                        if e.click_count() == 2 && group {
                            cx.stop_propagation();
                            s.toggle_zoom(tab, id, w, cx);
                        }
                    }))
                    .on_drag(drag, move |d: &Drag, _, _, cx| {
                        owner.update(cx, |s, cx| {
                            s.clear_drag();
                            s.drag_source = Some(d.clone());
                            cx.notify();
                        });
                        cx.new(|_| d.clone())
                    }),
            )
            .child(p.notices.clone())
            .when(has_terminal, |d| {
                d.child(
                    self.icon(("pane-find", id), IconName::Search)
                        .on_mouse_down(MouseButton::Left, preserve_input_focus)
                        .on_click(cx.listener(move |s, _, w, cx| {
                            cx.stop_propagation();
                            s.focused = Some(id);
                            if let Some(p) = s.panes.get(&id) {
                                p.view.update(cx, |v, cx| v.open_find(w, cx));
                            }
                        })),
                )
            })
            .when(group, |d| {
                d.child(
                    div()
                        .id(("pane-bc", id))
                        .on_mouse_down(MouseButton::Left, preserve_input_focus)
                        .size(px(28.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_md()
                        .hover(|d| d.bg(self.c(self.col().icon_hover)))
                        .when(on, |d| d.bg(self.col().warning_fill()))
                        .child(self.radio(on))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            s.member(tab, id, cx);
                        })),
                )
            })
            .when(group, |d| {
                d.child(
                    self.icon(
                        ("zoom", id),
                        if t.zoom.is_some() {
                            IconName::Minimize
                        } else {
                            IconName::Maximize
                        },
                    )
                    .on_mouse_down(MouseButton::Left, preserve_input_focus)
                    .on_click(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.toggle_zoom(tab, id, w, cx);
                    })),
                )
            })
            .child(
                self.icon(("pane-menu", id), IconName::Ellipsis)
                    .on_mouse_down(MouseButton::Left, preserve_input_focus)
                    .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        s.menu = Some((MenuKind::Pane(tab, id), e.position()));
                        cx.notify();
                    })),
            )
            .child(
                self.close(("close-pane", id))
                    .size(px(28.))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.request_close(Scope::Pane(id), w, cx);
                    })),
            )
            .on_click(cx.listener(move |s, _, w, cx| {
                s.focused = Some(id);
                s.panes[&id].view.focus_handle(cx).focus(w);
                cx.notify();
            }));
        let content = if !has_terminal && !matches!(state.phase, Phase::Connected) {
            self.auth_view(id, cx)
        } else {
            p.view.clone().into_any_element()
        };
        div()
            .id(("pane", id))
            .group("pane")
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .border_1()
            .rounded(px(8.))
            .bg(self.c(self.col().terminal))
            .border_color(if self.focused == Some(id) {
                self.c(self.col().accent)
            } else {
                self.c(self.col().line)
            })
            .child(header)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .when(has_terminal, |d| d.px(px(14.)).py(px(12.)))
                    .child(content),
            )
            .on_drag_move::<Drag>(cx.listener(move |s, e: &DragMoveEvent<Drag>, _, cx| {
                let d = e.drag(cx);
                let source = s.dock_source(d);
                if source.is_none() || source == Some(id) || !e.bounds.contains(&e.event.position) {
                    if s.drop_target.is_some_and(|(t, p, _)| t == tab && p == id) {
                        s.drop_target = None;
                        cx.notify();
                    }
                    return;
                }
                s.tab_join_target = None;
                s.tab_drop_target = None;
                let u = (e.event.position.x - e.bounds.left()) / e.bounds.size.width;
                let v = (e.event.position.y - e.bounds.top()) / e.bounds.size.height;
                let side = if u.min(1. - u) <= v.min(1. - v) {
                    if u < 0.5 { Side::Left } else { Side::Right }
                } else if v < 0.5 {
                    Side::Top
                } else {
                    Side::Bottom
                };
                if s.drop_target != Some((tab, id, side)) {
                    s.drop_target = Some((tab, id, side));
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |s, d: &Drag, w, cx| {
                if let Some((target_tab, target, side)) = s.drop_target {
                    if target_tab == tab && target == id {
                        cx.stop_propagation();
                        s.dock(d, target_tab, target, side, cx);
                        s.focus_active_tab(w, cx);
                    }
                }
            }))
            .when_some(
                self.drop_target.filter(|(t, p, _)| *t == tab && *p == id),
                |d, (_, _, side)| {
                    d.child(
                        div()
                            .absolute()
                            .bg(self.c(self.col().accent).opacity(0.22))
                            .border_2()
                            .border_color(self.c(self.col().accent))
                            .when(matches!(side, Side::Left | Side::Right), |d| {
                                d.top(px(36.)).bottom_0().w(relative(0.5))
                            })
                            .when(matches!(side, Side::Top | Side::Bottom), |d| {
                                d.left_0().right_0().h(relative(0.5))
                            })
                            .when(side == Side::Left, |d| d.left_0())
                            .when(side == Side::Right, |d| d.right_0())
                            .when(side == Side::Top, |d| d.top_0())
                            .when(side == Side::Bottom, |d| d.bottom_0())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(self.badge(match side {
                                Side::Left => "Split left",
                                Side::Right => "Split right",
                                Side::Top => "Split up",
                                Side::Bottom => "Split down",
                            })),
                    )
                },
            )
            .into_any_element()
    }
}
