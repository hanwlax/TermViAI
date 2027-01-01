use super::*;

use termviai_gpui::monitor_presenter::{locations, metrics, process_memory};

#[derive(Clone)]
struct ProcessPreview {
    owner: WeakEntity<AppView>,
    host: Host,
    npu: u32,
    rows: Vec<(String, String)>,
    available: bool,
    count: usize,
    paused: bool,
    colors: &'static Colors,
}
impl Render for ProcessPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Self {
            owner,
            host,
            npu,
            rows,
            available,
            count,
            paused,
            colors,
        } = self.clone();
        div()
            .occlude()
            .w(px(280.))
            .p(px(16.))
            .rounded(px(12.))
            .bg(Colors::color(colors.elevated))
            .border_1()
            .border_color(Colors::color(colors.border_strong))
            .shadow_lg()
            .text_color(Colors::color(colors.text))
            .text_size(px(13.))
            .flex()
            .flex_col()
            .gap_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                "NPU {npu} · {}{}",
                if available {
                    format!("{count} processes")
                } else {
                    "Processes unavailable".into()
                },
                if paused { " · Paused" } else { "" }
            )))
            .children(rows.into_iter().enumerate().map(|(i, (summary, detail))| {
                div()
                    .id(("process-summary", i))
                    .font_family("JetBrains Mono")
                    .text_size(px(12.))
                    .truncate()
                    .tooltip(move |_, cx| {
                        cx.new(|_| gpui_component::tooltip::Tooltip::new(detail.clone()))
                            .into()
                    })
                    .child(summary)
            }))
            .when(available && count == 0, |d| {
                d.child("No running NPU processes")
            })
            .when(count > 5, |d| {
                d.child(format!("+ {} more processes", count - 5))
            })
            .child(
                div()
                    .id("inspect-preview")
                    .flex()
                    .justify_center()
                    .py_1()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .border_1()
                    .border_color(Colors::color(colors.border_strong))
                    .hover(move |d| d.bg(Colors::color(colors.hover)))
                    .child("Inspect processes")
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let _ = owner.update(cx, |s, cx| {
                            if let Some(id) = s
                                .monitor
                                .entries
                                .iter()
                                .position(|e| monitor::same_host(&host, &e.host))
                            {
                                s.inspect_npu(id, npu, cx);
                            }
                        });
                    }),
            )
    }
}
fn npu_grid(width: f32) -> Div {
    let columns = if width > 920. {
        4
    } else if width >= 430. {
        2
    } else {
        1
    };
    AppView::card_grid(width, columns).gap(px(10.))
}

fn gb(v: Option<f64>) -> String {
    v.map(|v| format!("{:.1}", v / 1024.)).unwrap_or("—".into())
}
fn percent(v: Option<f64>) -> String {
    v.map(|v| format!("{v:.0}%")).unwrap_or("—".into())
}
fn can_stop(e: &monitor::Entry, ps: &[monitor::Process]) -> bool {
    e.live()
        && e.snapshot.as_ref().is_some_and(|s| s.processes_available)
        && !ps.is_empty()
        && ps.iter().all(|p| p.controllable && !p.token.is_empty())
}
pub(super) fn sampling_icon(e: &monitor::Entry) -> &'static str {
    if !e.error.is_empty() {
        "termviai/reconnect.svg"
    } else if e.paused {
        "termviai/play.svg"
    } else {
        "termviai/pause.svg"
    }
}
impl AppView {
    pub(super) fn monitor_problem(&self, id: usize, cx: &mut Context<Self>) -> AnyElement {
        use termviai_gpui::monitor_presenter::{Issue, issue};
        let e = &self.monitor.entries[id];
        let problem = issue(e, &self.store);
        let host = e.host.clone();
        let mut actions = div().flex().flex_wrap().gap_2();
        if problem == Issue::MissingHost {
            actions = actions
                .child(
                    self.action_button("monitor-choose-host", "Choose host", IconName::Replace)
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.open_form(FormKind::MonitorReplace(host.clone()), w, cx)
                        })),
                )
                .child(
                    self.danger_button("monitor-remove-missing", "Remove monitor")
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.confirm = Some(Confirm::RemoveMonitor(id));
                            cx.notify();
                        })),
                );
        } else {
            if self.store.current_host(&host).is_some() {
                let replacement = host.clone();
                actions = actions
                    .child(self.button("monitor-replace-host", "Choose host").on_click(
                        cx.listener(move |s, _, w, cx| {
                            s.monitor_reason = None;
                            s.open_form(FormKind::MonitorReplace(replacement.clone()), w, cx)
                        }),
                    ))
                    .child(
                        self.action_button(
                            "monitor-open-host",
                            "Open terminal",
                            IconName::SquareTerminal,
                        )
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.monitor_reason = None;
                            s.open_monitor_terminal(host.clone(), w, cx)
                        })),
                    );
            }
            actions = actions.child(
                self.icon_label_button(
                    "monitor-retry-state",
                    if problem == Issue::Collector {
                        "Retry collection"
                    } else {
                        "Retry now"
                    },
                    IconName::Redo,
                )
                .when(e.busy(), |d| d.opacity(0.45).cursor_default())
                .on_click(cx.listener(move |s, _, _, cx| {
                    if s.monitor.entries.get(id).is_some_and(|e| !e.busy()) {
                        let result = s.monitor.set_paused(id, false);
                        s.notify_error(result, cx);
                    }
                })),
            );
            if !e.paused && !e.needs_attention() {
                actions = actions.child(
                    self.button("monitor-pause-retries", "Pause retries")
                        .h(px(26.))
                        .border_0()
                        .on_click(cx.listener(move |s, _, _, cx| {
                            let result = s.monitor.set_paused(id, true);
                            s.notify_error(result, cx);
                        })),
                );
            }
        }
        let mut copy = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(problem.title()),
            )
            .child(self.muted(problem.description()).text_size(px(13.)))
            .when(problem != Issue::MissingHost, |d| {
                d.child(self.muted(e.recovery_hint()))
            })
            .child(actions)
            .child(
                self.icon_label_button(
                    "monitor-technical-toggle",
                    "Technical details",
                    if self.monitor_technical {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    },
                )
                .border_0()
                .h(px(26.))
                .text_size(px(12.))
                .text_color(self.c(self.col().muted))
                .on_click(cx.listener(|s, _, _, cx| {
                    s.monitor_technical = !s.monitor_technical;
                    cx.notify();
                })),
            );
        if self.monitor_technical {
            copy = copy.child(
                div()
                    .p_3()
                    .rounded_md()
                    .bg(self.c(self.col().code_bg))
                    .font_family("JetBrains Mono")
                    .text_size(px(12.))
                    .text_color(self.c(self.col().muted))
                    .child(e.error.clone()),
            );
        }
        div()
            .w_full()
            .flex_shrink_0()
            .max_w(px(580.))
            .mx_auto()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_color(self.c(self.col().line))
            .bg(self.c(self.col().card))
            .flex()
            .items_start()
            .gap_4()
            .child(self.state_icon(
                match problem {
                    Issue::MissingHost => IconName::Replace,
                    Issue::Connection => IconName::ExternalLink,
                    _ => IconName::TriangleAlert,
                },
                true,
            ))
            .child(copy)
            .into_any_element()
    }

    fn monitor_color(&self, entry: &monitor::Entry) -> &'static str {
        if !entry.error.is_empty() {
            self.col().red
        } else if entry.live() {
            self.col().green
        } else {
            self.col().muted
        }
    }
    fn process_field(
        &self,
        key: SharedString,
        label: &'static str,
        value: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = w.use_keyed_state(key, cx, |w, cx| {
            InputState::new(w, cx)
                .auto_grow(1, usize::MAX)
                .placeholder("Unavailable")
                .default_value(value.to_owned())
        });
        // Keep the selection through monitor samples that report the same value.
        if state.read(cx).value().as_ref() != value {
            state.update(cx, |s, cx| s.set_value(value.to_owned(), w, cx));
        }

        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .child(self.section_label(label))
            .child(
                Input::new(&state)
                    .disabled(true)
                    .appearance(false)
                    .w_full()
                    .min_w_0()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.c(self.col().line))
                    .bg(self.c(self.col().code_bg))
                    .font_family("JetBrains Mono")
                    .text_size(px(12.)),
            )
    }
    fn monitor_bar(&self, value: Option<f64>) -> Div {
        self.metric_bar(value, false)
    }
    fn metric_bar(&self, value: Option<f64>, core: bool) -> Div {
        div()
            .h(px(6.))
            .rounded_full()
            .bg(self.c(self.col().line))
            .child(
                div()
                    .h_full()
                    .w(relative((value.unwrap_or(0.) / 100.).clamp(0., 1.) as f32))
                    .rounded_full()
                    .bg(if core {
                        self.theme.aqua()
                    } else {
                        self.c(self.col().accent)
                    }),
            )
    }
    pub(super) fn monitor_status(&self, e: &monitor::Entry) -> Div {
        div()
            .text_size(px(12.))
            .text_color(self.c(self.monitor_color(e)))
            .child(e.status().to_owned())
    }
    pub(super) fn toggle_monitor_sampling(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.monitor.entries.get(id) {
            let pause = !entry.paused && entry.error.is_empty();
            let result = self.monitor.set_paused(id, pause);
            self.notify_error(result, cx);
        }
    }
    fn monitor_action(&self, id: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let e = &self.monitor.entries[id];
        let label = if !e.error.is_empty() {
            "Retry"
        } else if e.paused {
            "Resume"
        } else {
            "Pause"
        };
        div()
            .id(("monitor-pause", id))
            .flex()
            .items_center()
            .justify_center()
            .size(px(28.))
            .rounded_md()
            .cursor_pointer()
            .hover(|d| d.bg(self.c(self.col().icon_hover)))
            .tooltip(move |_, cx| {
                cx.new(|_| gpui_component::tooltip::Tooltip::new(label))
                    .into()
            })
            .child(
                Icon::new(IconName::Redo)
                    .path(sampling_icon(e))
                    .size(px(16.)),
            )
            .on_click(cx.listener(move |s, _, _, cx| {
                cx.stop_propagation();
                s.toggle_monitor_sampling(id, cx);
            }))
    }
    fn monitor_stop_button(
        &self,
        key: impl Into<ElementId>,
        label: impl Into<SharedString>,
        id: usize,
        ps: Vec<monitor::Process>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let enabled = can_stop(&self.monitor.entries[id], &ps);
        self.ghost_button(key, label)
            .text_color(self.c(self.col().red))
            .when(!enabled, |d| d.opacity(0.45).cursor_default())
            .on_click(cx.listener(move |s, _, _, cx| {
                cx.stop_propagation();
                if enabled && s.monitor.entries.get(id).is_some_and(|e| can_stop(e, &ps)) {
                    s.confirm = Some(Confirm::Stop(id, ps.clone()));
                    cx.notify();
                }
            }))
    }
    pub(super) fn monitor_page(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let main = self.monitor_main(w, cx);
        #[cfg(all(feature = "ux-audit", target_os = "macos"))]
        let main = if self.preview_fixture {
            let preview = self.process_preview(0, 0, cx);
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(main)
                .child(
                    div()
                        .absolute()
                        .left(px(172.))
                        .top(px(352.))
                        .child(cx.new(|_| preview)),
                )
                .into_any_element()
        } else {
            main
        };
        div()
            .id("monitor-surface")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .on_drag_move::<super::monitor_panel::PanelResize>(cx.listener(
                |s, e: &DragMoveEvent<super::monitor_panel::PanelResize>, _, cx| {
                    if e.bounds.size.height > px(0.) {
                        s.monitor_terminal_ratio = ((e.bounds.bottom() - e.event.position.y)
                            / e.bounds.size.height)
                            .clamp(0.24, 0.75);
                        cx.notify();
                    }
                },
            ))
            .child(main)
            .when_some(self.monitor_active_terminal, |d, id| {
                d.child(self.monitor_panel(id, cx))
            })
            .into_any_element()
    }
    fn monitor_main(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let selected = self
            .monitor_detail
            .filter(|(id, _, _)| *id < self.monitor.entries.len());
        let scroll = if selected.is_some() {
            "monitor-detail"
        } else {
            "monitor-page"
        };
        let width = self.tool_content_width(w);
        let inspect = selected.is_some_and(|(_, card, _)| card.is_some());
        let beside = inspect && self.page_width(w) > 920.;
        let inspector_width = 370.;

        let resource_width = if beside {
            width - inspector_width
        } else {
            width
        };
        let mut header = self.tool_header(w).pb(px(20.));
        let mut body = self.tool_content(w);
        if !self.monitor.load_error.is_empty() {
            body = body.child(self.notice(
                "Monitor preferences could not be loaded",
                self.monitor.load_error.clone(),
            ));
        }
        if let Some((id, _, _)) = selected.filter(|_| !beside) {
            let e = &self.monitor.entries[id];
            let ps = e
                .snapshot
                .as_ref()
                .map(|s| s.processes(None, None))
                .unwrap_or_default();
            header = header
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .id("monitor-back")
                                .text_size(px(12.))
                                .text_color(self.c(self.col().accent))
                                .cursor_pointer()
                                .child("Monitor")
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.monitor_detail = None;
                                    s.monitor_reason = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Icon::new(IconName::ChevronRight)
                                .size(px(13.))
                                .text_color(self.c(self.col().muted)),
                        )
                        .child(self.muted(e.host.label.clone()).truncate()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .w_full()
                        .flex_wrap()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(self.status_dot(self.monitor_color(e)))
                                        .child(self.title(e.host.label.clone())),
                                )
                                .child(self.mono({
                                    let mut address = e.host.endpoint();
                                    if !e.host.username.is_empty() {
                                        address = format!("{}@{address}", e.host.username);
                                    }
                                    let group =
                                        self.store.group_path(self.store.host_group_id(&e.host));
                                    if !group.is_empty() {
                                        address.push_str(&format!(" · {group}"));
                                    }
                                    address
                                })),
                        )
                        .child(self.quick_terminal_button(id, cx))
                        .when(e.error.is_empty(), |d| d.child(self.monitor_action(id, cx)))
                        .when(!e.error.is_empty(), |d| {
                            d.child(
                                self.muted(
                                    termviai_gpui::monitor_presenter::issue(e, &self.store)
                                        .status(),
                                )
                                .text_color(self.c(self.col().red)),
                            )
                        })
                        .when(e.error.is_empty() && !ps.is_empty(), |d| {
                            d.child(self.monitor_stop_button(
                                "end-host",
                                "End all NPU processes",
                                id,
                                ps,
                                cx,
                            ))
                        }),
                );
            if let Some(snapshot) = e.snapshot.as_ref().filter(|_| e.error.is_empty()) {
                let total = metrics(&snapshot.dies.iter().collect::<Vec<_>>());
                let per_die = if snapshot
                    .dies
                    .iter()
                    .all(|d| d.total_mb == snapshot.dies.first().and_then(|x| x.total_mb))
                {
                    format!(
                        "{} GB / Die",
                        gb(snapshot.dies.first().and_then(|d| d.total_mb))
                    )
                } else {
                    format!("{} GB total", gb(total.total))
                };
                body = body.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(self.monitor_status(e))
                        .child(self.badge(format!(
                            "{} NPU · {} Die",
                            snapshot.cards().len(),
                            snapshot.dies.len()
                        )))
                        .child(self.badge(per_die))
                        .child(self.badge(if e.paused {
                            "Snapshot · paused".into()
                        } else {
                            format!("Every {}s", self.monitor.interval)
                        })),
                );
            }
            if !e.error.is_empty() {
                body = body.child(self.monitor_problem(id, cx));
            }
            if !e.results.is_empty() {
                body = body.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Last process action"),
                        )
                        .child(
                            div()
                                .relative()
                                .child(
                                    div()
                                        .id("monitor-stop-results")
                                        .max_h(px(150.))
                                        .overflow_y_scroll()
                                        .track_scroll(&self.scrollers["monitor-stop-results"])
                                        .children(e.results.iter().map(|r| {
                                            div()
                                                .text_size(px(13.))
                                                .font_family("JetBrains Mono")
                                                .child(format!("PID {} · {}", r.pid, r.status))
                                        })),
                                )
                                .vertical_scrollbar(&self.scrollers["monitor-stop-results"]),
                        ),
                );
            }
            if e.error.is_empty() {
                if let Some(snapshot) = &e.snapshot {
                    body = body
                        .when(snapshot.dies.is_empty(), |d| {
                            d.child(self.empty_state(
                                IconName::GalleryVerticalEnd,
                                "No NPU resources detected",
                                "This host's latest collection did not report any NPU devices.",
                            ))
                        })
                        .child(
                            npu_grid(resource_width).children(
                                snapshot
                                    .cards()
                                    .into_iter()
                                    .map(|npu| self.monitor_npu_card(id, npu, cx)),
                            ),
                        )
                        .child(self.muted("Hover a card to preview processes · Click to inspect"));
                } else {
                    body = body.child(self.empty_state(
                        IconName::LoaderCircle,
                        "Waiting for the first sample",
                        "Connecting to the host and collecting NPU resources.",
                    ));
                }
            }
            if !e.action_error.is_empty() {
                body = body
                    .child(self.notice("Process action needs attention", e.action_error.clone()));
            }
        } else {
            let entries = &self.monitor.entries;
            let collecting = entries
                .iter()
                .filter(|e| e.status() == "Collecting")
                .count();
            let paused = entries.iter().filter(|e| e.paused).count();
            let unavailable = entries
                .iter()
                .filter(|e| !e.paused && !e.error.is_empty())
                .count();
            let samples: Vec<_> = entries
                .iter()
                .filter(|e| !e.paused && e.error.is_empty())
                .filter_map(|e| e.snapshot.as_ref())
                .collect();
            let npus: usize = samples.iter().map(|s| s.cards().len()).sum();
            let totals = metrics(
                &samples
                    .iter()
                    .flat_map(|s| s.dies.iter())
                    .collect::<Vec<_>>(),
            );
            let hbm = totals
                .used
                .zip(totals.total)
                .and_then(|(used, total)| (total > 0.).then_some(100. * used / total));
            let summary = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(self.status_dot(if collecting > 0 {
                    self.col().green
                } else {
                    self.col().muted
                }))
                .child(
                    self.mono(format!("{collecting} Collecting"))
                        .text_size(px(11.)),
                )
                .when(!samples.is_empty(), |d| {
                    d.child(
                        self.mono(format!("· {npus} NPUs · Avg HBM {}", percent(hbm)))
                            .text_size(px(11.)),
                    )
                })
                .when(paused > 0, |d| {
                    d.child(
                        self.mono(format!("· {paused} paused"))
                            .text_color(self.c(self.col().amber)),
                    )
                })
                .when(unavailable > 0, |d| {
                    d.child(
                        self.mono(format!("· {unavailable} unavailable"))
                            .text_color(self.c(self.col().red)),
                    )
                })
                .w(px(width))
                .my_2()
                .child(div().flex_1())
                .child(
                    self.muted("● HBM")
                        .text_size(px(13.))
                        .text_color(self.c(self.col().accent)),
                )
                .child(
                    self.muted("● AICore")
                        .text_size(px(13.))
                        .text_color(self.theme.aqua()),
                );
            header = header.child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(width > 460., |d| d.w(px(width)))
                    .child(self.title("Monitor"))
                    .child(div().flex_1())
                    .child(self.interval_button().on_click(cx.listener(
                        |s, e: &ClickEvent, _, cx| {
                            s.menu = Some((MenuKind::MonitorInterval, e.position()));
                            cx.notify();
                        },
                    )))
                    .child(self.add_button("monitor-add", "Add hosts").on_click(
                        cx.listener(|s, _, w, cx| s.open_form(FormKind::Monitor, w, cx)),
                    )),
            );
            body = body.when(!entries.is_empty(), |d| {
                d.child(self.monitor_toolbar(cx).mt(px(2.)))
                    .child(summary.mt(px(8.)))
            });
            if let Some((id, _, _)) = selected.filter(|_| beside) {
                // Keep all inspector controls reachable on short screens, with independent scrolling for processes.
                body = body.child(
                    div()
                        .flex()
                        .items_start()
                        .gap(px(10.))
                        .w(px(width))
                        .flex_shrink_0()
                        .child(self.monitor_resource(id, width - inspector_width - 10., cx))
                        .child(
                            div()
                                .w(px(inspector_width))
                                .h(px(516.))
                                .flex_shrink_0()
                                .child(self.monitor_inspector(w, cx)),
                        ),
                );
                return self
                    .tool_page(scroll, header, body)
                    .flex_1()
                    .min_h_0()
                    .into_any_element();
            }
            let ids = self.monitor_filtered_ids(cx);
            if !entries.is_empty() && ids.is_empty() {
                body = body.child(self.muted("No matching hosts"));
            } else if !ids.is_empty() {
                body = match self.settings.monitor_view_mode {
                    MonitorViewMode::Grid => body.children(
                        ids.into_iter()
                            .map(|id| self.monitor_resource(id, width, cx)),
                    ),
                    MonitorViewMode::Table => body.child(self.monitor_table(&ids, width, cx)),
                };
            }
            if self.monitor.entries.is_empty() && self.monitor.load_error.is_empty() {
                body = body.child(
                    self.empty_state(
                        IconName::ChartPie,
                        "Keep an eye on your hosts",
                        "Add saved SSH hosts to view NPU memory, activity and processes.",
                    )
                    .child(
                        self.action_button("monitor-empty-add", "Add hosts", IconName::Plus)
                            .mt_3()
                            .on_click(
                                cx.listener(|s, _, w, cx| s.open_form(FormKind::Monitor, w, cx)),
                            ),
                    ),
                );
            }
        }
        div()
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .when(!beside, |d| d.flex_col())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(self.tool_page(scroll, header, body)),
            )
            .when(inspect, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .w(px(inspector_width))
                        .max_w_full()
                        .h_full()
                        .when(!beside, |d| {
                            d.w_full()
                                .h(relative(0.56))
                                .border_t_1()
                                .border_color(self.c(self.col().line))
                        })
                        .child(self.monitor_inspector(w, cx)),
                )
            })
            .into_any_element()
    }
    fn monitor_resource(&self, id: usize, width: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let entries = &self.monitor.entries;
        let e = &entries[id];
        div()
            .id(("monitor-resource", id))
            .w(px(width))
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p_4()
            .rounded(px(12.))
            .border_1()
            .border_color(self.c(self.col().line))
            .bg(self.c(self.col().card))
            .child(self.monitor_host_card(id, cx))
            .when_some(
                e.snapshot.as_ref().filter(|s| {
                    e.error.is_empty() && !s.dies.is_empty() && !Self::sample_expired(e)
                }),
                |d, s| {
                    d.child(
                        npu_grid(width - 34.).children(
                            s.cards()
                                .into_iter()
                                .map(|n| self.monitor_npu_card(id, n, cx)),
                        ),
                    )
                },
            )
    }
    fn sample_expired(e: &monitor::Entry) -> bool {
        e.snapshot.is_some()
            && !e.paused
            && e.error.is_empty()
            && e.updated
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(30))
    }
    fn monitor_host_card(&self, id: usize, cx: &mut Context<Self>) -> AnyElement {
        let e = &self.monitor.entries[id];
        let mut card = div()
            .id(("monitor-host", id))
            .group("monitor-host")
            .w_full()
            .min_w_0()
            .gap(px(10.))
            .rounded(px(10.))
            .flex()
            .flex_col()
            .justify_between()
            .cursor_pointer()
            .hover(|d| {
                d.bg(self.c(self.col().hover))
                    .border_color(self.c(self.col().border_strong))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .flex_wrap()
                    .child(self.tinted_icon(
                        Icon::new(IconName::SquareTerminal).path("termviai/server.svg"),
                        self.theme.aqua(),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(92.))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(14.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(e.host.label.clone()),
                            )
                            .child(
                                self.muted(
                                    if let Some(snapshot) = e
                                        .snapshot
                                        .as_ref()
                                        .filter(|s| !s.dies.is_empty() && e.error.is_empty())
                                    {
                                        let mut spec = format!(
                                            "{} NPU · {} Die",
                                            snapshot.cards().len(),
                                            snapshot.dies.len()
                                        );
                                        if let Some(capacity) = snapshot.dies[0].total_mb
                                            && snapshot
                                                .dies
                                                .iter()
                                                .all(|d| d.total_mb == Some(capacity))
                                        {
                                            spec += &format!(" · {} GB / Die", gb(Some(capacity)));
                                        }
                                        spec
                                    } else {
                                        Self::host_address(&e.host)
                                    },
                                )
                                .w_full()
                                .min_w_0()
                                .whitespace_nowrap()
                                .overflow_hidden(),
                            )
                            .id(("monitor-host-info", id))
                            .tooltip({
                                let address = Self::host_address(&e.host);
                                let group =
                                    self.store.group_path(self.store.host_group_id(&e.host));
                                move |_, cx| {
                                    cx.new(|_| {
                                        gpui_component::tooltip::Tooltip::new(format!(
                                            "{address} · {group}"
                                        ))
                                    })
                                    .into()
                                }
                            }),
                    )
                    .when(e.status() != "Collecting", |d| {
                        d.child(self.monitor_status(e))
                    })
                    .when_some(
                        e.snapshot
                            .as_ref()
                            .filter(|s| e.live() && !s.processes.is_empty()),
                        |d, s| {
                            d.child(
                                self.monitor_stop_button(
                                    ("end-host", id),
                                    "End all NPU processes",
                                    id,
                                    s.processes(None, None),
                                    cx,
                                )
                                .text_size(px(12.))
                                .px(px(11.))
                                .h(px(30.)),
                            )
                        },
                    )
                    .child(self.quick_terminal_button(id, cx))
                    .child(self.monitor_action(id, cx))
                    .child(
                        self.icon(("monitor-menu", id), IconName::Ellipsis)
                            .on_click(cx.listener(move |s, ev: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                s.menu = Some((MenuKind::Monitor(id), ev.position()));
                                cx.notify();
                            })),
                    ),
            );
        let expired = Self::sample_expired(e);
        if !e.error.is_empty() || expired {
            card = card
                .gap_3()
                .child(self.info_line(
                    if expired {
                        "Waiting for a fresh sample. Process actions are unavailable."
                    } else {
                        "Monitoring is temporarily disconnected."
                    },
                    self.c(self.col().amber),
                ))
                .child(
                    self.button(
                        ("retry-sampling", id),
                        if expired {
                            "Retry collection"
                        } else {
                            "Retry now"
                        },
                    )
                    .when(e.busy(), |d| d.opacity(0.45).cursor_default())
                    .on_click(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        if s.monitor.entries.get(id).is_some_and(|entry| !entry.busy()) {
                            let r = s.monitor.set_paused(id, false);
                            s.notify_error(r, cx);
                        }
                    })),
                );
        } else if !e.paused {
            card = card.gap_3();
            card = match &e.snapshot {
                None => card.child(self.empty_state(
                    IconName::LoaderCircle,
                    "Waiting for the first sample",
                    "Connecting to the host and collecting NPU resources.",
                )),
                Some(s) if s.dies.is_empty() => card.child(self.empty_state(
                    IconName::ChartPie,
                    "No NPU resources detected",
                    "The last sample did not report any NPU devices.",
                )),
                _ => card,
            };
        }
        let card = card.on_click(cx.listener(move |s, _, _, cx| {
            s.monitor_detail = Some((id, None, None));
            s.monitor_technical = false;
            s.monitor_reason = None;
            s.scrollers["monitor-detail"].set_offset(point(px(0.), px(0.)));
            cx.notify();
        }));
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(card)
            .into_any_element()
    }
    fn monitor_npu_card(&self, id: usize, npu: u32, cx: &mut Context<Self>) -> AnyElement {
        let e = &self.monitor.entries[id];
        let s = e.snapshot.as_ref().unwrap();
        let mut dies: Vec<_> = s.dies.iter().filter(|d| d.npu == npu).collect();
        dies.sort_by_key(|d| d.die);
        let preview = self.process_preview(id, npu, cx);
        let available = preview.available;
        let count = preview.count;
        let total = metrics(&dies);
        div()
            .id(("monitor-npu", npu as usize))
            .min_h(px(124.))
            .w_full()
            .min_w_0()
            .p_3()
            .rounded(px(9.))
            .border_1()
            .border_color(self.c(self.col().line))
            .bg(self.c(self.col().side))
            .when(
                self.monitor_detail
                    .is_some_and(|(host, card, _)| host == id && card == Some(npu)),
                |d| d.border_color(self.c(self.col().accent)),
            )
            .flex()
            .flex_col()
            .gap_2()
            .cursor_pointer()
            .hover(|d| d.bg(self.c(self.col().hover)))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(
                        self.mono(format!("NPU {npu}"))
                            .line_height(px(20.))
                            .text_size(px(13.))
                            .text_color(self.c(self.col().text))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(div().flex_1())
                    .child(
                        self.muted(if available {
                            format!("{count} procs")
                        } else {
                            "Unavailable".into()
                        })
                        .min_w_0()
                        .truncate(),
                    ),
            )
            .when(dies.len() > 1, |d| {
                d.child(self.mono(format!("{} / {} GB", gb(total.used), gb(total.total))))
            })
            .children(dies.into_iter().map(|d| {
                let memory = d
                    .used_mb
                    .zip(d.total_mb)
                    .and_then(|(u, t)| (t > 0.).then_some(u / t * 100.));
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .children([("HBM", memory), ("AICore", d.core)].map(|(label, val)| {
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(self.muted(label).w(px(42.)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(self.metric_bar(val, label == "AICore")),
                            )
                            .child(
                                div()
                                    .w(px(32.))
                                    .flex()
                                    .justify_end()
                                    .child(self.muted(percent(val))),
                            )
                    }))
                    .child(self.muted(format!(
                        "Die {} · {} / {} GB",
                        d.die,
                        gb(d.used_mb),
                        gb(d.total_mb)
                    )))
            }))
            .hoverable_tooltip(move |_, cx| cx.new(|_| preview.clone()).into())
            .on_click(cx.listener(move |s, _, _, cx| s.inspect_npu(id, npu, cx)))
            .into_any_element()
    }
    fn inspect_npu(&mut self, id: usize, npu: u32, cx: &mut Context<Self>) {
        self.expanded_process = None;
        self.monitor_detail = Some((id, Some(npu), None));
        self.monitor_reason = None;
        self.scrollers["monitor-process"].set_offset(point(px(0.), px(0.)));
        cx.notify();
    }
    fn process_preview(&self, id: usize, npu: u32, cx: &Context<Self>) -> ProcessPreview {
        let e = &self.monitor.entries[id];
        let s = e.snapshot.as_ref().unwrap();
        let ps = s.processes(Some(npu), None);
        let rows = ps
            .iter()
            .take(5)
            .map(|p| {
                let cwd = if p.cwd.is_empty() {
                    "Working directory unavailable"
                } else {
                    &p.cwd
                };
                (
                    format!(
                        "{} · PID {} · {} GB",
                        p.owner,
                        p.pid,
                        gb(process_memory(s, p.pid, npu, None))
                    ),
                    format!("{} · {cwd}", p.name),
                )
            })
            .collect();
        ProcessPreview {
            owner: cx.weak_entity(),
            host: e.host.clone(),
            npu,
            rows,
            available: s.processes_available,
            count: ps.len(),
            paused: e.paused,
            colors: self.theme.colors(),
        }
    }
    fn monitor_inspector(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let scope = self
            .monitor_detail
            .and_then(|(id, n, d)| n.map(|n| (id, n, d)));
        let Some((id, npu, die)) = scope else {
            return div().into_any_element();
        };
        let Some(e) = self.monitor.entries.get(id) else {
            return div().into_any_element();
        };
        let mut content = div().flex().flex_col().gap_3();
        let mut controls = div().flex().flex_col().gap_3();
        let title = format!("NPU {npu}");
        if let Some(snapshot) = &e.snapshot {
            let mut dies: Vec<_> = snapshot.dies.iter().filter(|d| d.npu == npu).collect();
            dies.sort_by_key(|d| d.die);
            let filters = std::iter::once(None).chain(dies.iter().map(|d| Some(d.die)));
            controls = controls.child(self.segments().children(filters.enumerate().map(
                |(i, filter)| {
                    self.segment(
                        ("monitor-die-filter", i),
                        filter.map(|d| format!("Die {d}")).unwrap_or("All".into()),
                        filter == die,
                    )
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.monitor_detail = Some((id, Some(npu), filter));
                        s.scrollers["monitor-process"].set_offset(point(px(0.), px(0.)));
                        cx.notify();
                    }))
                },
            )));
            let shown: Vec<_> = dies
                .into_iter()
                .filter(|d| die.is_none_or(|n| n == d.die))
                .collect();
            let m = metrics(&shown);
            controls = controls.child(self.mono(format!(
                "HBM {} / {} GB    AICore {}",
                gb(m.used),
                gb(m.total),
                percent(m.core)
            )));
            controls = controls.child(
                self.monitor_bar(
                    m.used
                        .zip(m.total)
                        .and_then(|(u, t)| (t > 0.).then_some(u / t * 100.)),
                )
                .h(px(4.))
                .mt(px(-4.)),
            );
            let ps = snapshot.processes(Some(npu), die);
            controls = controls.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(self.section_label(if snapshot.processes_available {
                        format!("PROCESSES ({})", ps.len())
                    } else {
                        "PROCESSES · UNAVAILABLE".into()
                    }))
                    .child(
                        self.monitor_stop_button(
                            "end-card",
                            die.map(|d| format!("End Die {d} tasks"))
                                .unwrap_or("End all card tasks".into()),
                            id,
                            ps.clone(),
                            cx,
                        )
                        .h(px(30.))
                        .px(px(11.))
                        .text_size(px(12.)),
                    ),
            );
            if !e.error.is_empty() {
                content = content.child(
                    self.notice("Collection is unavailable", e.recovery_hint())
                        .child(self.button("process-error-details", "Details").on_click(
                            cx.listener(move |s, _, w, cx| {
                                s.focus.focus(w);
                                s.monitor_reason = Some(id);
                                s.monitor_technical = true;
                                cx.notify();
                            }),
                        )),
                );
            }
            if !can_stop(e, &ps) && !ps.is_empty() {
                content = content.child(self.notice(
                    "Process actions unavailable",
                    if e.paused {
                        "Resume monitoring to enable process actions.".into()
                    } else if !e.live() {
                        "Waiting for a fresh sample before enabling process control.".into()
                    } else if !snapshot.stop_reason.is_empty() {
                        snapshot.stop_reason.clone()
                    } else {
                        "Process control is unavailable for this scope.".into()
                    },
                ));
            }
            if ps.is_empty() {
                content = content.child(if snapshot.processes_available && e.error.is_empty() {
                    self.empty_state(
                        IconName::GalleryVerticalEnd,
                        "No running NPU processes",
                        "This scope is idle. Processes will appear here when detected.",
                    )
                } else {
                    self.empty_state(
                        IconName::TriangleAlert,
                        "Process information unavailable",
                        "Wait for a fresh collection before checking running processes.",
                    )
                });
            }
            content = content
                .children(ps.into_iter().enumerate().map(|(i, p)| {
                    let expanded = self.expanded_process == Some((id, p.pid));
                    let location = locations(snapshot, p.pid);
                    div()
                        .p_3()
                        .rounded_lg()
                        .bg(self.c(self.col().card))
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(format!("PID {} · {} · {}", p.pid, p.owner, p.name)),
                                )
                                .child(
                                    self.monitor_stop_button(
                                        ("end-process", i),
                                        "End process",
                                        id,
                                        vec![p.clone()],
                                        cx,
                                    )
                                    .h(px(30.))
                                    .px(px(11.))
                                    .text_size(px(12.)),
                                ),
                        )
                        .child(self.muted(format!(
                            "HBM {} GB · selected scope · {location}",
                            gb(process_memory(snapshot, p.pid, npu, die))
                        )))
                        .child(
                            div()
                                .id(("inspect-command", i))
                                .flex()
                                .items_center()
                                .gap_1()
                                .px_3()
                                .h(px(56.))
                                .rounded(px(8.))
                                .cursor_pointer()
                                .focusable()
                                .tab_stop(true)
                                .bg(self.c(self.col().field))
                                .hover(|d| d.bg(self.c(self.col().hover)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            self.mono(if p.command.is_empty() {
                                                "Command unavailable".to_owned()
                                            } else {
                                                p.command.clone()
                                            })
                                            .truncate(),
                                        )
                                        .child(
                                            self.mono(if p.cwd.is_empty() {
                                                "Directory unavailable".to_owned()
                                            } else {
                                                p.cwd.clone()
                                            })
                                            .truncate(),
                                        ),
                                )
                                .child(
                                    Icon::new(if expanded {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .size(px(12.)),
                                )
                                .on_click(cx.listener({
                                    let pid = p.pid;
                                    move |s, _, _, cx| {
                                        s.expanded_process =
                                            if s.expanded_process == Some((id, pid)) {
                                                None
                                            } else {
                                                Some((id, pid))
                                            };
                                        cx.notify();
                                    }
                                })),
                        )
                        .when(expanded, |d| {
                            d.children(
                                [("WORKING DIRECTORY", &p.cwd), ("COMMAND", &p.command)].map(
                                    |(label, value)| {
                                        self.process_field(
                                            format!("process-field-{id}-{}-{label}", p.pid).into(),
                                            label,
                                            value,
                                            w,
                                            cx,
                                        )
                                    },
                                ),
                            )
                        })
                }))
                .child(self.muted("Ending a shared process affects every Die it occupies."));
        } else {
            content = content.child(self.empty_state(
                IconName::LoaderCircle,
                "No sample available",
                "Waiting for a fresh collection from this host.",
            ));
        }
        if !e.action_error.is_empty() {
            content = content
                .child(self.notice("Process action needs attention", e.action_error.clone()));
        }
        div()
            .id("monitor-inspector")
            .rounded(px(12.))
            .overflow_hidden()
            .relative()
            .w_full()
            .max_w_full()
            .h_full()
            .flex_shrink_0()
            .occlude()
            .bg(self.c(self.col().side))
            .border_1()
            .border_color(self.c(self.col().line))
            .flex()
            .flex_col()
            .child(
                div()
                    .px_4()
                    .h(px(56.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(16.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                self.muted(format!("{} · {}", e.host.label, e.status()))
                                    .min_w_0()
                                    .truncate(),
                            ),
                    )
                    .child(
                        self.close("close-monitor-overlay")
                            .size(px(28.))
                            .on_click(cx.listener(|s, _, _, cx| s.close_monitor_overlay(cx))),
                    ),
            )
            .when(e.snapshot.is_some(), |d| {
                d.child(
                    controls
                        .px_4()
                        .pb(px(11.))
                        .gap_2()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(self.c(self.col().line)),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(self.tool_scroll("monitor-process", content.px_4().pb_3())),
            )
            .into_any_element()
    }
    pub(super) fn close_monitor_overlay(&mut self, cx: &mut Context<Self>) {
        self.expanded_process = None;
        self.monitor_reason = None;
        if let Some((id, _, _)) = self.monitor_detail {
            self.monitor_detail = Some((id, None, None));
        }
        cx.notify();
    }
}

fn sample_order(a: Option<f64>, b: Option<f64>, ascending: bool) -> std::cmp::Ordering {
    match (a, b) {
        (Some(a), Some(b)) if ascending => a.total_cmp(&b),
        (Some(a), Some(b)) => b.total_cmp(&a),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        _ => std::cmp::Ordering::Equal,
    }
}

impl AppView {
    fn monitor_toolbar(&self, cx: &mut Context<Self>) -> Div {
        let group = self
            .monitor_group
            .as_ref()
            .map(|id| self.store.group_path(id))
            .unwrap_or_else(|| "All".into());
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                self.button("monitor-filter-group", "")
                    .h(px(30.))
                    .px(px(10.))
                    .gap(px(6.))
                    .text_size(px(12.))
                    .child(Icon::new(IconName::Folder).size(px(16.)))
                    .child(format!("Group · {group}"))
                    .child(Icon::new(IconName::ChevronDown).size(px(16.)))
                    .on_click(cx.listener(|s, e: &ClickEvent, _, cx| {
                        s.menu = Some((MenuKind::MonitorGroup, e.position()));
                        cx.notify();
                    })),
            )
            .child(
                self.button("monitor-sort", "")
                    .h(px(30.))
                    .px(px(10.))
                    .gap(px(6.))
                    .text_size(px(12.))
                    .child(Icon::new(IconName::SortDescending).size(px(16.)))
                    .child(self.settings.monitor_sort.label())
                    .child(Icon::new(IconName::ChevronDown).size(px(16.)))
                    .on_click(cx.listener(|s, e: &ClickEvent, _, cx| {
                        s.menu = Some((MenuKind::MonitorSort, e.position()));
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                div().w(px(210.)).ml_2().child(
                    Input::new(&self.monitor_search)
                        .min_h(px(36.))
                        .rounded(px(8.))
                        .prefix(Icon::new(IconName::Search).size(px(16.))),
                ),
            )
            .child(
                self.segments().children(
                    [
                        (MonitorViewMode::Grid, "Grid"),
                        (MonitorViewMode::Table, "Table"),
                    ]
                    .into_iter()
                    .map(|(mode, label)| {
                        self.segment(label, "", mode == self.settings.monitor_view_mode)
                            .gap_2()
                            .child(
                                (if mode == MonitorViewMode::Grid {
                                    Icon::new(IconName::LayoutDashboard)
                                } else {
                                    Icon::new(IconName::LayoutDashboard).path("termviai/table.svg")
                                })
                                .size(px(16.)),
                            )
                            .child(label)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.monitor_detail = None;
                                s.expanded_process = None;
                                let result = s.settings.set_monitor_mode(mode);
                                s.notify_error(result, cx);
                            }))
                    }),
                ),
            )
    }
    fn monitor_filtered_ids(&self, cx: &App) -> Vec<usize> {
        let query = self.monitor_search.read(cx).value().trim().to_lowercase();
        let sort = self.settings.monitor_sort;
        let mut rows: Vec<_> = self
            .monitor
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                self.monitor_group
                    .as_ref()
                    .is_none_or(|g| self.store.host_group_id(&e.host) == g)
                    && (e.host.label.to_lowercase().contains(&query)
                        || e.host.address.to_lowercase().contains(&query))
            })
            .map(|(id, e)| {
                let issue = if !e.error.is_empty() && !e.paused {
                    0
                } else if e.paused {
                    1
                } else {
                    2
                };
                let value = e.snapshot.as_ref().filter(|_| e.live()).and_then(|s| {
                    let m = metrics(&s.dies.iter().collect::<Vec<_>>());
                    match sort {
                        MonitorSort::CoreDesc => m.core,
                        MonitorSort::HbmAsc | MonitorSort::HbmDesc => m
                            .used
                            .zip(m.total)
                            .and_then(|(u, t)| (t > 0.).then_some(u / t)),
                        _ => None,
                    }
                });
                (id, issue, value)
            })
            .collect();
        match sort {
            MonitorSort::Default => {}
            MonitorSort::IssuesFirst => rows.sort_by_key(|r| r.1),
            _ => rows.sort_by(|a, b| sample_order(a.2, b.2, sort == MonitorSort::HbmAsc)),
        }
        rows.into_iter().map(|r| r.0).collect()
    }
    fn monitor_table(&self, ids: &[usize], width: f32, cx: &mut Context<Self>) -> AnyElement {
        let table_width = width.max(630.);
        let unit = (table_width - 122.) / 5.3;
        let cell = |width: f32| {
            div()
                .w(px(width))
                .flex_shrink_0()
                .min_w_0()
                .px_2()
                .truncate()
        };
        let host_cell = || div().flex_1().min_w(px(unit * 1.3)).px(px(14.));
        let metric = |width, val, core| {
            cell(width)
                .pl(px(10.))
                .pr(px(6.))
                .flex()
                .items_center()
                .gap_1()
                .child(div().flex_1().child(self.metric_bar(val, core)))
                .child(self.mono(percent(val)))
        };
        let header = div()
            .flex()
            .items_center()
            .h(px(50.))
            .bg(self.c(self.col().side))
            .text_size(px(11.))
            .text_color(self.c(self.col().muted))
            .child(host_cell().child("HOST"))
            .children(
                [
                    (unit, "GROUP"),
                    (unit, "SPEC"),
                    (unit, "HBM"),
                    (unit, "AICORE"),
                    (120., "ACTIONS"),
                ]
                .into_iter()
                .map(|(width, label)| cell(width).pl(px(10.)).child(label)),
            );
        div()
            .id("monitor-table-scroll")
            .w(px(width))
            .overflow_x_scroll()
            .child(
                div()
                    .w(px(table_width))
                    .rounded(px(10.))
                    .overflow_hidden()
                    .bg(self.c(self.col().card))
                    .border_1()
                    .border_color(self.c(self.col().line))
                    .child(header)
                    .children(ids.iter().copied().map(|id| {
                        let e = &self.monitor.entries[id];
                        let row = div()
                            .id(("monitor-row", id))
                            .h(px(50.))
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .border_t_1()
                            .border_color(self.c(self.col().line))
                            .hover(|d| d.bg(self.c(self.col().hover)))
                            .child(
                                host_cell()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.))
                                    .child(self.status_dot(self.monitor_color(e)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(div().truncate().child(e.host.label.clone()))
                                            .child(self.mono(e.host.address.clone()).truncate()),
                                    ),
                            )
                            .child(cell(unit).pl(px(3.)).when_some(
                                self.store.group(self.store.host_group_id(&e.host)),
                                |d, g| d.child(self.badge(g.name.clone())),
                            ));
                        let row = if let Some(sample) = e
                            .snapshot
                            .as_ref()
                            .filter(|_| !e.paused && e.error.is_empty())
                        {
                            let m = metrics(&sample.dies.iter().collect::<Vec<_>>());
                            row.child(cell(unit).pl(px(10.)).child(format!(
                                "{} NPU · {} Die",
                                sample.cards().len(),
                                sample.dies.len()
                            )))
                            .child(metric(
                                unit,
                                m.used
                                    .zip(m.total)
                                    .and_then(|(u, t)| (t > 0.).then_some(100. * u / t)),
                                false,
                            ))
                            .child(metric(unit, m.core, true))
                        } else {
                            row.child(cell(3. * unit).child(self.monitor_status(e)))
                        };
                        row.child(
                            cell(120.)
                                .flex()
                                .gap(px(6.))
                                .pr(px(14.))
                                .justify_end()
                                .child(self.quick_terminal_button(id, cx))
                                .child(self.monitor_action(id, cx))
                                .child(self.icon(("table-menu", id), IconName::Ellipsis).on_click(
                                    cx.listener(move |s, e: &ClickEvent, _, cx| {
                                        cx.stop_propagation();
                                        s.menu = Some((MenuKind::Monitor(id), e.position()));
                                        cx.notify();
                                    }),
                                )),
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.monitor_detail = Some((id, None, None));
                            s.monitor_reason = None;
                            s.monitor_technical = false;
                            s.scrollers["monitor-detail"].set_offset(point(px(0.), px(0.)));
                            cx.notify();
                        }))
                    })),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod order_tests {
    use super::sample_order;
    #[test]
    fn unknown_samples_follow_valid_zero_in_both_directions() {
        for (asc, expected) in [
            (true, [Some(0.), Some(95.), None]),
            (false, [Some(95.), Some(0.), None]),
        ] {
            let mut values = [None, Some(0.), Some(95.)];
            values.sort_by(|a, b| sample_order(*a, *b, asc));
            assert_eq!(values, expected);
        }
    }
}
