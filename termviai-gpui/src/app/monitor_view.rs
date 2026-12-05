use super::*;
use gpui_component::tooltip::Tooltip;
use termviai_gpui::monitor_presenter::{locations, metrics, process_memory};

// Leaves about 200 px for the HBM bar after labels, values and padding.
const NPU_CARD_MIN_WIDTH: f32 = 408.;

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
    fn monitor_problem(&self, id: usize, cx: &mut Context<Self>) -> AnyElement {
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
            if problem == Issue::Attention {
                actions = actions.child(
                    self.action_button(
                        "monitor-open-host",
                        "Open terminal",
                        IconName::SquareTerminal,
                    )
                    .on_click(cx.listener(move |s, _, w, cx| s.connect(Some(host.clone()), w, cx))),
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
            .gap_3()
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
            .mt(px(42.))
            .p_6()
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
    fn command_block(&self, command: &str) -> Div {
        let command = if command.is_empty() {
            "Command unavailable"
        } else {
            command
        };
        let mut start = 0;
        let highlights = command
            .split_inclusive(char::is_whitespace)
            .filter_map(|part| {
                let offset = start;
                start += part.len();
                let word = part.trim_end();
                word.starts_with('-').then(|| {
                    (
                        offset..offset + word.len(),
                        HighlightStyle {
                            color: Some(self.c(self.col().accent)),
                            ..Default::default()
                        },
                    )
                })
            });
        div()
            .min_w_0()
            .p_3()
            .rounded(px(8.))
            .bg(self.c(self.col().code_bg))
            .border_1()
            .border_color(self.c(self.col().line))
            .font_family("JetBrains Mono")
            .text_size(px(11.5))
            .child(StyledText::new(command.to_owned()).with_highlights(highlights))
    }
    fn monitor_bar(&self, value: Option<f64>) -> Div {
        div()
            .h(px(5.))
            .rounded_full()
            .bg(self.c(self.col().line))
            .child(
                div()
                    .h_full()
                    .w(relative((value.unwrap_or(0.) / 100.).clamp(0., 1.) as f32))
                    .rounded_full()
                    .bg(self.c(match value {
                        Some(v) if v >= 80. => self.col().red,
                        Some(v) if v >= 60. => self.col().amber,
                        _ => self.col().accent,
                    })),
            )
    }
    fn monitor_status(&self, e: &monitor::Entry) -> Div {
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
        self.button(("monitor-pause", id), "")
            .child(
                Icon::new(IconName::Redo)
                    .path(sampling_icon(e))
                    .size(px(15.)),
            )
            .child(label)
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
        self.danger_button(key, label)
            .when(!enabled, |d| d.opacity(0.45).cursor_default())
            .on_click(cx.listener(move |s, _, _, cx| {
                cx.stop_propagation();
                if enabled && s.monitor.entries.get(id).is_some_and(|e| can_stop(e, &ps)) {
                    s.confirm = Some(Confirm::Stop(id, ps.clone()));
                    cx.notify();
                }
            }))
    }
    pub(super) fn monitor_page(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let main = self.monitor_main(w, cx);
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
    fn monitor_main(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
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
        let beside = inspect && width >= 850.;
        let inspector_width = (width * 0.45).clamp(330., 490.);

        let resource_width = if beside {
            width - inspector_width
        } else {
            width
        };
        let mut header = self.tool_header(w);
        let mut body = self.tool_content(w);
        if !self.monitor.load_error.is_empty() {
            body = body.child(self.notice(
                "Monitor preferences could not be loaded",
                self.monitor.load_error.clone(),
            ));
        }
        if let Some((id, _, _)) = selected {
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
                            Self::card_grid(Self::card_columns(resource_width, NPU_CARD_MIN_WIDTH))
                                .children(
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
                .px_2()
                .py(px(2.))
                .rounded(px(7.))
                .bg(self.c(self.col().card))
                .border_1()
                .border_color(self.c(self.col().line));
            header = header.child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(self.title("Monitor"))
                    .child(summary)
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
            body = body.child(self.monitor_toolbar(cx));
            let ids = self.monitor_filtered_ids(cx);
            if !entries.is_empty() && ids.is_empty() {
                body = body.child(self.muted("No matching hosts"));
            } else if !ids.is_empty() {
                body = match self.settings.monitor_view_mode {
                    MonitorViewMode::Grid => body.child(
                        Self::card_grid(Self::card_columns(width, 280.).min(3))
                            .children(ids.into_iter().map(|id| self.monitor_host_card(id, cx))),
                    ),
                    MonitorViewMode::Table => body.child(self.monitor_table(&ids, cx)),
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
                        .when(!beside, |d| d.absolute().top_0().right_0().shadow_lg())
                        .child(self.monitor_inspector(cx)),
                )
            })
            .into_any_element()
    }
    fn monitor_host_card(&self, id: usize, cx: &mut Context<Self>) -> AnyElement {
        let e = &self.monitor.entries[id];
        let mut card = div()
            .id(("monitor-host", id))
            .group("monitor-host")
            .w_full()
            .min_w_0()
            .h(px(104.))
            .p_3()
            .rounded(px(10.))
            .bg(self.c(self.col().card))
            .border_1()
            .border_color(self.c(self.col().line))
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
                    .gap_2()
                    .child(self.status_dot(self.monitor_color(e)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(e.host.label.clone()),
                    )
                    .when_some(
                        e.snapshot.as_ref().filter(|_| e.error.is_empty()),
                        |d, s| {
                            d.child(self.badge(format!(
                                "{} NPU · {} Die",
                                s.cards().len(),
                                s.dies.len()
                            )))
                        },
                    )
                    .child(self.quick_terminal_button(id, cx))
                    .child(
                        self.icon(("monitor-menu", id), IconName::Ellipsis)
                            .on_click(cx.listener(move |s, ev: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                s.menu = Some((MenuKind::Monitor(id), ev.position()));
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .flex()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(self.mono(e.host.address.clone()).min_w_0().truncate())
                    .when_some(
                        self.store.group(self.store.host_group_id(&e.host)),
                        |d, g| d.child(self.badge(g.name.clone()).min_w_0().truncate()),
                    )
                    .when(e.status() != "Collecting", |d| {
                        d.child(self.monitor_status(e))
                    }),
            );
        if let Some(s) = e.snapshot.as_ref().filter(|_| e.error.is_empty()) {
            let m = metrics(&s.dies.iter().collect::<Vec<_>>());
            let mem = m
                .used
                .zip(m.total)
                .and_then(|(u, t)| (t > 0.).then_some(u / t * 100.));
            card = card.child(
                div()
                    .flex()
                    .gap_5()
                    .children([("HBM", mem), ("AICore", m.core)].into_iter().map(
                        |(label, val)| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .flex()
                                        .justify_between()
                                        .items_center()
                                        .child(self.muted(label))
                                        .child(
                                            div()
                                                .font_family("JetBrains Mono")
                                                .text_size(px(14.))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(percent(val)),
                                        ),
                                )
                                .child(self.monitor_bar(val))
                        },
                    )),
            );
        } else {
            card = card.child(
                div().flex().items_center().gap_2().child(
                    self.muted(if e.error.is_empty() {
                        "Waiting for resource data"
                    } else {
                        "HBM and AICore data unavailable"
                    })
                    .flex_1(),
                ),
            );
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
            .when(self.monitor_reason == Some(id), |d| {
                d.child(
                    div()
                        .rounded_lg()
                        .p_3()
                        .bg(self.c(self.col().card))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child("SSH connection")
                        .child(self.mono(e.host.endpoint()))
                        .child(self.muted(e.status().to_owned()))
                        .when(!e.error.is_empty(), |d| {
                            d.child(self.monitor_problem(id, cx))
                        })
                        .child(
                            self.button(("close-connection", id), "Close details")
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.monitor_reason = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .into_any_element()
    }
    fn monitor_npu_card(&self, id: usize, npu: u32, cx: &mut Context<Self>) -> AnyElement {
        let e = &self.monitor.entries[id];
        let s = e.snapshot.as_ref().unwrap();
        let mut dies: Vec<_> = s.dies.iter().filter(|d| d.npu == npu).collect();
        dies.sort_by_key(|d| d.die);
        let ps = s.processes(Some(npu), None);
        let peek_rows: Vec<_> = ps
            .iter()
            .take(5)
            .map(|p| {
                format!(
                    "{} · PID {} · {}\n{} GB · {}",
                    p.name,
                    p.pid,
                    p.owner,
                    gb(process_memory(s, p.pid, npu, None)),
                    if p.cwd.is_empty() {
                        "Working directory unavailable"
                    } else {
                        &p.cwd
                    }
                )
            })
            .collect();
        let total = metrics(&dies);
        let available = s.processes_available;
        let count = ps.len();
        let paused = e.paused;
        let colors = self.theme.colors();
        div()
            .id(("monitor-npu", npu as usize))
            .w_full()
            .min_w_0()
            .p_4()
            .rounded_lg()
            .border_1()
            .border_color(self.c(self.col().line))
            .bg(self.c(self.col().card))
            .when(
                self.monitor_detail
                    .is_some_and(|(host, card, _)| host == id && card == Some(npu)),
                |d| d.border_color(self.c(self.col().accent)),
            )
            .flex()
            .flex_col()
            .gap_3()
            .cursor_pointer()
            .hover(|d| d.bg(self.c(self.col().hover)))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .pb_2()
                    .border_b_1()
                    .border_color(self.c(self.col().line))
                    .items_center()
                    .child(
                        self.mono(format!("NPU {npu}"))
                            .text_color(self.c(self.col().text))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(self.badge(if available {
                        format!("{count} procs")
                    } else {
                        "Procs unavailable".into()
                    }))
                    .child(div().flex_1())
                    .child(self.mono(format!("{} / {} GB", gb(total.used), gb(total.total)))),
            )
            .children(dies.into_iter().map(|d| {
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(self.mono(format!("Die {}", d.die)).w(px(54.)))
                    .child(
                        div().flex_1().min_w_0().child(
                            self.monitor_bar(
                                d.used_mb
                                    .zip(d.total_mb)
                                    .and_then(|(u, t)| (t > 0.).then_some(u / t * 100.)),
                            ),
                        ),
                    )
                    .child(self.mono(format!("{} GB", gb(d.used_mb))).w(px(67.)))
                    .child(self.mono(percent(d.core)).w(px(44.)))
            }))
            .tooltip(move |w, cx| {
                Tooltip::element({
                    let rows = peek_rows.clone();
                    move |_, _| {
                        div()
                            .w(px(310.))
                            .p_3()
                            .bg(Colors::color(colors.elevated))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(Colors::color(colors.border_strong))
                            .shadow_lg()
                            .text_color(Colors::color(colors.text))
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(format!(
                                "NPU {npu} · {}{}",
                                if available {
                                    format!("{count} processes")
                                } else {
                                    "Processes unavailable".into()
                                },
                                if paused { " · Paused" } else { "" }
                            ))
                            .children(rows.iter().map(|r| {
                                div()
                                    .font_family("JetBrains Mono")
                                    .text_size(px(12.))
                                    .child(r.clone())
                            }))
                            .when(available && count == 0, |d| {
                                d.child("No running NPU processes")
                            })
                            .when(count > 5, |d| {
                                d.child(format!("+ {} more processes", count - 5))
                            })
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(Colors::color(colors.muted))
                                    .child("Click to inspect command and process actions"),
                            )
                    }
                })
                .build(w, cx)
            })
            .on_click(cx.listener(move |s, _, _, cx| {
                s.expanded_process = None;
                s.monitor_detail = Some((id, Some(npu), None));
                s.monitor_reason = None;
                s.scrollers["monitor-process"].set_offset(point(px(0.), px(0.)));
                cx.notify();
            }))
            .into_any_element()
    }
    fn monitor_inspector(&self, cx: &mut Context<Self>) -> AnyElement {
        let scope = self
            .monitor_detail
            .and_then(|(id, n, d)| n.map(|n| (id, n, d)));
        let id = if let Some(id) = self.monitor_reason {
            id
        } else if let Some((id, _, _)) = scope {
            id
        } else {
            return div().into_any_element();
        };
        let Some(e) = self.monitor.entries.get(id) else {
            return div().into_any_element();
        };
        let reason = self.monitor_reason.is_some();
        let mut content = div().flex().flex_col().gap_4();
        let mut controls = div().flex().flex_col().gap_4();
        let title = if reason {
            "Connection details".into()
        } else {
            format!("NPU {}", scope.unwrap().1)
        };
        if reason {
            content = content.child(self.monitor_problem(id, cx));
        } else if let Some(snapshot) = &e.snapshot {
            let (_, npu, die) = scope.unwrap();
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
                .h(px(4.)),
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
                        ),
                    ),
            );
            if !e.error.is_empty() {
                content = content.child(
                    self.notice("Collection is unavailable", e.recovery_hint())
                        .child(self.button("process-error-details", "Details").on_click(
                            cx.listener(move |s, _, _, cx| {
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
                    div()
                        .p_4()
                        .rounded_lg()
                        .bg(self.c(self.col().card))
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child(p.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .flex_wrap()
                                                .gap_1()
                                                .child(self.badge(format!("PID {}", p.pid)))
                                                .child(self.muted(p.owner.clone())),
                                        ),
                                )
                                .child(self.monitor_stop_button(
                                    ("end-process", i),
                                    "End process",
                                    id,
                                    vec![p.clone()],
                                    cx,
                                )),
                        )
                        .child(self.mono(format!(
                            "HBM {} GB · selected scope",
                            gb(process_memory(snapshot, p.pid, npu, die))
                        )))
                        .child(
                            self.ghost_button(("inspect-command", i), "COMMAND & DIRECTORY")
                                .justify_start()
                                .px_0()
                                .text_size(px(11.))
                                .child(
                                    Icon::new(if self.expanded_process == Some((id, p.pid)) {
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
                        .when(self.expanded_process == Some((id, p.pid)), |d| {
                            d.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_1()
                                    .child(self.mono(format!(
                                        "Working directory: {}",
                                        if p.cwd.is_empty() {
                                            "Unavailable"
                                        } else {
                                            &p.cwd
                                        }
                                    )))
                                    .when(!p.cwd.is_empty(), |d| {
                                        d.child(self.process_copy(
                                            id,
                                            p.pid,
                                            "cwd",
                                            p.cwd.clone(),
                                            cx,
                                        ))
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(self.muted("COMMAND"))
                                    .when(!p.command.is_empty(), |d| {
                                        d.child(self.process_copy(
                                            id,
                                            p.pid,
                                            "command",
                                            p.command.clone(),
                                            cx,
                                        ))
                                    }),
                            )
                            .child(self.command_block(&p.command))
                        })
                        .child(self.mono(locations(snapshot, p.pid)))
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
            .relative()
            .w_full()
            .max_w_full()
            .h_full()
            .flex_shrink_0()
            .occlude()
            .bg(self.c(self.col().side))
            .border_l_1()
            .border_color(self.c(self.col().border_strong))
            .flex()
            .flex_col()
            .child(
                div()
                    .px_5()
                    .py_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(18.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(self.muted(format!("{} · {}", e.host.label, e.status()))),
                    )
                    .child(
                        self.close("close-monitor-overlay")
                            .on_click(cx.listener(|s, _, _, cx| s.close_monitor_overlay(cx))),
                    ),
            )
            .when(!reason && e.snapshot.is_some(), |d| {
                d.child(
                    controls
                        .px_5()
                        .pb_3()
                        .gap_2()
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(self.c(self.col().line)),
                )
            })
            .child(
                div()
                    .id("monitor-process-scroll")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scrollers["monitor-process"])
                    .vertical_scrollbar(&self.scrollers["monitor-process"])
                    .px_5()
                    .py_4()
                    .child(content),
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
            .child(div().w(px(210.)).child(Input::new(&self.monitor_search)))
            .child(
                self.button("monitor-filter-group", format!("Group · {group}"))
                    .child(Icon::new(IconName::ChevronDown).size(px(13.)))
                    .on_click(cx.listener(|s, e: &ClickEvent, _, cx| {
                        s.menu = Some((MenuKind::MonitorGroup, e.position()));
                        cx.notify();
                    })),
            )
            .child(
                self.button(
                    "monitor-sort",
                    format!("Sort · {}", self.settings.monitor_sort.label()),
                )
                .child(Icon::new(IconName::ChevronDown).size(px(13.)))
                .on_click(cx.listener(|s, e: &ClickEvent, _, cx| {
                    s.menu = Some((MenuKind::MonitorSort, e.position()));
                    cx.notify();
                })),
            )
            .child(div().flex_1())
            .child(
                self.segments().children(
                    [
                        (MonitorViewMode::Grid, "Grid"),
                        (MonitorViewMode::Table, "Table"),
                    ]
                    .into_iter()
                    .map(|(mode, label)| {
                        self.segment(label, label, mode == self.settings.monitor_view_mode)
                            .on_click(cx.listener(move |s, _, _, cx| {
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
    fn monitor_table(&self, ids: &[usize], cx: &mut Context<Self>) -> AnyElement {
        let cell = |width: f32| {
            div()
                .w(px(width))
                .flex_shrink_0()
                .min_w_0()
                .px_2()
                .truncate()
        };
        let host_cell = || div().flex_1().min_w(px(190.)).px_2();
        let metric = |width, val| {
            cell(width)
                .flex()
                .items_center()
                .gap_1()
                .child(div().flex_1().child(self.monitor_bar(val)))
                .child(self.mono(percent(val)))
        };
        let header = div()
            .flex()
            .items_center()
            .h(px(32.))
            .bg(self.c(self.col().side))
            .text_size(px(11.))
            .text_color(self.c(self.col().muted))
            .child(host_cell().child("HOST"))
            .children(
                [
                    (110., "GROUP"),
                    (124., "SPEC"),
                    (148., "HBM"),
                    (136., "AICORE"),
                    (78., "ACTIONS"),
                ]
                .into_iter()
                .map(|(width, label)| cell(width).child(label)),
            );
        div()
            .id("monitor-table-scroll")
            .w_full()
            .overflow_x_scroll()
            .child(
                div()
                    .min_w(px(790.))
                    .w_full()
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
                            .h(px(40.))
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
                                    .gap_2()
                                    .child(self.status_dot(self.monitor_color(e)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(div().truncate().child(e.host.label.clone()))
                                            .child(self.mono(e.host.address.clone()).truncate()),
                                    ),
                            )
                            .child(cell(110.).when_some(
                                self.store.group(self.store.host_group_id(&e.host)),
                                |d, g| d.child(self.badge(g.name.clone())),
                            ));
                        let row = if let Some(sample) = e
                            .snapshot
                            .as_ref()
                            .filter(|_| !e.paused && e.error.is_empty())
                        {
                            let m = metrics(&sample.dies.iter().collect::<Vec<_>>());
                            row.child(cell(124.).child(format!(
                                "{} NPU · {} Die",
                                sample.cards().len(),
                                sample.dies.len()
                            )))
                            .child(metric(
                                148.,
                                m.used
                                    .zip(m.total)
                                    .and_then(|(u, t)| (t > 0.).then_some(100. * u / t)),
                            ))
                            .child(metric(136., m.core))
                        } else {
                            row.child(cell(408.).child(self.monitor_status(e)))
                        };
                        row.child(
                            cell(78.)
                                .flex()
                                .justify_end()
                                .child(self.quick_terminal_button(id, cx))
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
    fn process_copy(
        &self,
        id: usize,
        pid: u32,
        kind: &'static str,
        text: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = format!("monitor-copy-{id}-{pid}-{kind}");
        let copied = self
            .copied_hint
            .as_ref()
            .is_some_and(|(k, t)| k == &key && t.elapsed() < Duration::from_millis(1500));
        self.icon(
            SharedString::from(key.clone()),
            if copied {
                IconName::Check
            } else {
                IconName::Copy
            },
        )
        .size(px(22.))
        .when(copied, |d| d.text_color(self.c(self.col().green)))
        .on_mouse_down(MouseButton::Left, preserve_input_focus)
        .on_click(cx.listener(move |s, _, _, cx| {
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            s.copied_hint = Some((key.clone(), Instant::now()));
            s.show_toast(
                if kind == "cwd" {
                    "Working directory copied"
                } else {
                    "Command copied"
                },
                cx,
            );
        }))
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
