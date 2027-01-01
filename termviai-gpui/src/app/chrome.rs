use super::*;

// Windows titlebar hit testing in GPUI uses the previous mouse hit-test state.
// Start a native system move from the actual press on these client-area elements
// instead. Do not put this handler on the whole bar: tabs and controls own input.
fn titlebar_drag_area(id: &'static str) -> Stateful<Div> {
    let area = div().id(id).h_full();
    #[cfg(windows)]
    return area.on_mouse_down(MouseButton::Left, |event, window, cx| {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::{
            Foundation::{HWND, LPARAM, WPARAM},
            UI::{
                Input::KeyboardAndMouse::ReleaseCapture,
                WindowsAndMessaging::{
                    HTCAPTION, PostMessageW, SC_MAXIMIZE, SC_MOVE, SC_RESTORE, WM_SYSCOMMAND,
                },
            },
        };
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return;
        };
        let command = if event.click_count == 2 {
            if window.is_maximized() {
                SC_RESTORE
            } else {
                SC_MAXIMIZE
            }
        } else {
            SC_MOVE | HTCAPTION
        };
        // Post, rather than send, to avoid reentering GPUI's input callback while
        // it holds the window state. Windows owns dragging, snapping and restore.
        unsafe {
            let _ = ReleaseCapture();
            if let Err(error) = PostMessageW(
                Some(HWND(handle.hwnd.get() as *mut std::ffi::c_void)),
                WM_SYSCOMMAND,
                WPARAM(command as usize),
                LPARAM(0),
            ) {
                log::error!("Could not start native titlebar action: {error}");
            }
        }
        window.prevent_default();
        cx.stop_propagation();
    });
    #[cfg(target_os = "macos")]
    return area.on_mouse_down(MouseButton::Left, |event, window, _| {
        if event.click_count == 2 {
            window.titlebar_double_click();
        }
    });
    #[cfg(not(any(windows, target_os = "macos")))]
    area.window_control_area(WindowControlArea::Drag)
}

#[cfg(windows)]
fn activate_window_control(area: WindowControlArea, window: &Window) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            PostMessageW, SC_MAXIMIZE, SC_MINIMIZE, SC_RESTORE, WM_CLOSE, WM_SYSCOMMAND,
        },
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let (message, command) = match area {
        WindowControlArea::Min => (WM_SYSCOMMAND, SC_MINIMIZE),
        WindowControlArea::Max => (
            WM_SYSCOMMAND,
            if window.is_maximized() {
                SC_RESTORE
            } else {
                SC_MAXIMIZE
            },
        ),
        // WM_CLOSE preserves on_window_should_close and its confirmation flow.
        WindowControlArea::Close => (WM_CLOSE, 0),
        WindowControlArea::Drag => return,
    };
    unsafe {
        if let Err(error) = PostMessageW(
            Some(HWND(handle.hwnd.get() as *mut std::ffi::c_void)),
            message,
            WPARAM(command as usize),
            LPARAM(0),
        ) {
            log::error!("Could not perform native window control action: {error}");
        }
    }
}

#[derive(Clone)]
enum MenuAction {
    RemoteList(usize, Point<Pixels>),
    Resume(usize, Ticket),
    CloseRemote(usize),
    EndRemote(usize),
    TakeOver(usize),
    Ordinary(usize),
    Disabled,
    SelectHost(Host),
    RemoveSaved(SavedWorkspace),
    RenameWorkspace(SavedWorkspace),
    SaveTabGroup(usize),
    RemoveGroupTemplate(SavedTabGroup),
    MoveTab(Drag, usize, bool),
    DockPane(Drag, usize, usize, Side),
    Detach(Drag),
    Member(usize, usize),
    EditService(forwarding::Rule),
    ServiceDetails(String),
    RetryService(String),
    DeleteService(String),
    AddKey,
    AddIdentity,
    MonitorPause(usize),
    MonitorReason(usize),
    MonitorRemove(usize),
    MonitorInterval(u64),
    MonitorGroup(Option<String>),
    MonitorSort(MonitorSort),
    EditHost(Host),
    Duplicate(Host),
    DeleteHost(Host),
    NewHost(String),
    Existing(String),
    NewGroup(String),
    DeleteGroup(HostGroup),
    Rename(usize),
    RenameTabGroup(usize),
    CloseTabGroup(usize),
    Save(usize),
    Reconnect(usize),
    Close(usize),
}
impl MenuAction {
    fn destructive(&self) -> bool {
        matches!(
            self,
            Self::DeleteService(_)
                | Self::DeleteHost(_)
                | Self::DeleteGroup(_)
                | Self::RemoveSaved(_)
                | Self::RemoveGroupTemplate(_)
                | Self::CloseTabGroup(_)
                | Self::MonitorRemove(_)
                | Self::Close(_)
                | Self::EndRemote(_)
        )
    }
}
#[derive(Clone)]
struct TabGroupDrag {
    owner: EntityId,
    number: usize,
    name: String,
    theme: Theme,
}

impl Render for TabGroupDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let colors = self.theme.colors();
        div()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(Colors::color(colors.card))
            .text_color(Colors::color(colors.text))
            .text_size(px(13.))
            .child(self.name.clone())
    }
}

impl AppView {
    pub(super) fn sidebar_width(&self) -> f32 {
        if self.sidebar { style::SIDEBAR } else { 0. }
    }

    pub(super) fn brand_width(&self) -> f32 {
        let reserve = if cfg!(target_os = "macos") { 116. } else { 36. };
        if self.sidebar {
            style::SIDEBAR - 8. + if cfg!(target_os = "macos") { 32. } else { 0. }
        } else {
            reserve
        }
    }
    fn settings_open(&self) -> bool {
        self.drawer
            .as_ref()
            .is_some_and(|f| matches!(f.kind, FormKind::Settings))
    }

    fn top_bar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let metrics = self.tab_rail.metrics;
        let offset = self.tab_rail.offset();
        let mut tabs = div()
            .id("tab-strip")
            .w(px(metrics.viewport))
            .flex_shrink_0()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(tab_strip::GAP))
            // Keep programmatic scroll offsets, but let our wheel handler own easing.
            // Overflow::Scroll also installs GPUI's immediate wheel handler.
            .overflow_hidden()
            .track_scroll(&self.tab_rail.scroll)
            .on_scroll_wheel(cx.listener(|s, e: &ScrollWheelEvent, _, cx| {
                if !s.tab_rail.metrics.overflow || e.modifiers.control {
                    return;
                }
                let delta = e.delta.pixel_delta(px(28.));
                let x = if delta.x.abs() > delta.y.abs() {
                    delta.x
                } else {
                    delta.y
                };
                s.scroll_tabs(-x / px(1.), matches!(e.delta, ScrollDelta::Lines(_)), cx);
                cx.stop_propagation();
            }))
            .on_drag_move::<Drag>(cx.listener(|s, e: &DragMoveEvent<Drag>, _, cx| {
                let drag = e.drag(cx).clone();
                s.track_tab_drag(&drag, e.event.position, cx);
            }))
            .on_drop(cx.listener(|s, d: &Drag, w, cx| {
                cx.stop_propagation();
                s.finish_tab_drop(d, w, cx);
            }));
        for t in self.group_tabs() {
            let id = t.id;
            let active = self.page == Page::Terminal(id) && !self.settings_open();
            let all =
                t.broadcast.enabled() && t.broadcast.member_count() == t.broadcast.pane_count();
            let status = self.pane_counts(&t.layout.panes()).status();
            let drag = Drag {
                pane: None,
                tab: id,
                label: t.name.clone(),
            };
            let owner = cx.entity();
            tabs = tabs.child(
                div()
                    .id(("tab", id))
                    .on_mouse_down(MouseButton::Left, preserve_input_focus)
                    .group("tab")
                    .relative()
                    .h(px(34.))
                    .text_size(px(13.))
                    .w(px(tab_strip::TAB_WIDTH))
                    .pl(px(10.))
                    .pr_1()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(transparent_black())
                    .text_color(self.c(self.col().muted))
                    .cursor_pointer()
                    .when(active, |d| {
                        d.bg(self.selection())
                            .border_color(self.c(self.col().accent).opacity(0.16))
                            .text_color(self.c(self.col().text))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .hover(|d| d.bg(self.c(self.col().hover)))
                    .when_else(
                        t.layout.panes().len() == 1
                            && self
                                .panes
                                .get(&t.layout.panes()[0])
                                .is_some_and(|p| p.host.is_none())
                            && status == PaneStatus::Online,
                        |d| d.child(Icon::new(IconName::SquareTerminal).size(px(16.))),
                        |d| d.child(self.status_dot(self.status_color(status))),
                    )
                    .child(
                        div()
                            .ml_1()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .child(Self::marquee_label(id, t.name.clone(), self.hovered_tab)),
                    )
                    .on_hover(cx.listener(move |s, hover, _, cx| {
                        if *hover {
                            s.hovered_tab = Some((id, Instant::now()));
                        } else if s.hovered_tab.is_some_and(|(tab, _)| tab == id) {
                            s.hovered_tab = None;
                        }
                        cx.notify();
                    }))
                    .when(t.layout.panes().len() > 1, |d| {
                        d.child(
                            div()
                                .id(("tab-bc", id))
                                .on_mouse_down(MouseButton::Left, preserve_input_focus)
                                .size(px(24.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_md()
                                .hover(|d| d.bg(self.c(self.col().icon_hover)))
                                .child(self.radio(all))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    cx.stop_propagation();
                                    s.broadcast_all(id, cx);
                                })),
                        )
                    })
                    .when(status == PaneStatus::Offline, |d| {
                        d.child(
                            div()
                                .id(("tab-reconnect", id))
                                .size(px(28.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_md()
                                .cursor_pointer()
                                .text_color(self.c(self.col().blue))
                                .hover(|d| d.bg(self.c(self.col().icon_hover)))
                                .child(
                                    svg()
                                        .path("termviai/reconnect.svg")
                                        .size(px(16.))
                                        .text_color(self.c(self.col().blue)),
                                )
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    cx.stop_propagation();
                                    s.reconnect(id, w, cx);
                                })),
                        )
                    })
                    .child(
                        self.icon(("tab-menu", id), IconName::Ellipsis)
                            .size(px(24.))
                            .absolute()
                            .right(px(if status == PaneStatus::Offline {
                                61.
                            } else {
                                32.
                            } + if t.layout.panes().len() > 1 { 28. } else { 0. }))
                            .bg(self.c(self.col().top))
                            .opacity(0.)
                            .group_hover("tab", |d| d.opacity(1.))
                            .on_click(cx.listener(move |s, e: &ClickEvent, _, cx| {
                                cx.stop_propagation();
                                s.menu = Some((MenuKind::Tab(id), e.position()));
                                cx.notify();
                            })),
                    )
                    .child(
                        self.close(("tab-close", id))
                            .size(px(24.))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                cx.stop_propagation();
                                s.request_close(Scope::Tab(id), w, cx);
                            })),
                    )
                    .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                        s.activate_tab(Page::Terminal(id), w, cx);
                        if e.click_count() == 2 {
                            s.open_form(FormKind::Rename(id), w, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |s, _, w, cx| {
                            cx.stop_propagation();
                            w.prevent_default();
                            s.request_close(Scope::Tab(id), w, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            s.menu = Some((MenuKind::Tab(id), e.position));
                            cx.notify();
                        }),
                    )
                    .on_drag(drag, move |d: &Drag, _, _, cx| {
                        owner.update(cx, |s, cx| {
                            s.clear_drag();
                            s.drag_source = Some(d.clone());
                            cx.notify();
                        });
                        cx.new(|_| d.clone())
                    })
                    .on_drop(cx.listener(|s, d: &Drag, w, cx| {
                        cx.stop_propagation();
                        s.finish_tab_drop(d, w, cx);
                    }))
                    .when(self.tab_join_target == Some(id), |d| {
                        d.border_1()
                            .border_color(self.c(self.col().accent))
                            .bg(self.c(self.col().soft))
                    })
                    .when_some(
                        self.tab_drop_target.filter(|(t, _)| *t == id),
                        |d, (_, after)| {
                            d.child(
                                div()
                                    .absolute()
                                    .top(px(4.))
                                    .bottom(px(4.))
                                    .w(px(2.))
                                    .rounded_full()
                                    .bg(self.c(self.col().accent))
                                    .when(after, |d| d.right_0())
                                    .when(!after, |d| d.left_0()),
                            )
                        },
                    ),
            );
        }
        if self.new_tab_open() {
            tabs = tabs.child(
                div()
                    .id("new-tab-title")
                    .w(px(tab_strip::TAB_WIDTH))
                    .flex_shrink_0()
                    .h(px(34.))
                    .text_size(px(13.))
                    .pl(px(10.))
                    .pr_1()
                    .flex()
                    .gap_3()
                    .items_center()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(transparent_black())
                    .text_color(self.c(self.col().muted))
                    .when(self.page == Page::NewTab && !self.settings_open(), |d| {
                        d.bg(self.selection())
                            .border_color(self.c(self.col().accent).opacity(0.16))
                            .text_color(self.c(self.col().text))
                            .font_weight(FontWeight::MEDIUM)
                    })
                    .hover(|d| d.bg(self.c(self.col().hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(|s, _, w, cx| s.activate_tab(Page::NewTab, w, cx)))
                    .gap_2()
                    .child(Icon::new(IconName::Plus).size(px(15.)))
                    .child(div().flex_1().min_w_0().truncate().child("New Tab"))
                    .child(
                        self.close("close-new-tab")
                            .on_click(cx.listener(|s, _, w, cx| {
                                cx.stop_propagation();
                                s.close_new_tab(w, cx);
                                s.focus_active_tab(w, cx);
                            })),
                    ),
            );
        }
        let rail = div()
            .h_full()
            .flex()
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .when(metrics.overflow, |d| {
                d.child(
                    self.icon("tabs-prev", IconName::ChevronLeft)
                        .on_mouse_down(MouseButton::Left, preserve_input_focus)
                        .w(px(26.))
                        .h(px(30.))
                        .opacity(if offset <= 0.5 { 0.28 } else { 1. })
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.scroll_tabs(-s.tab_rail.metrics.viewport * 0.8, true, cx)
                        })),
                )
            })
            .child(tabs)
            .when(metrics.overflow, |d| {
                d.child(
                    self.icon("tabs-next", IconName::ChevronRight)
                        .on_mouse_down(MouseButton::Left, preserve_input_focus)
                        .w(px(26.))
                        .h(px(30.))
                        .opacity(if offset >= metrics.max_offset() - 0.5 {
                            0.28
                        } else {
                            1.
                        })
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.scroll_tabs(s.tab_rail.metrics.viewport * 0.8, true, cx)
                        })),
                )
            });
        div()
            .h(px(style::BAR))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap_1()
            .pl_2()
            .bg(self.titlebar_fill())
            .when(cfg!(target_os = "macos"), |d| d.pr_2())
            .border_b_1()
            .border_color(self.c(self.col().line))
            .child(
                div()
                    .w(px(self.brand_width()))
                    .pl(px(if cfg!(target_os = "macos") { 88. } else { 8. }))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when(self.sidebar, |d| {
                        d.child(
                            titlebar_drag_area("brand-drag")
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(px(16.))
                                .font_weight(FontWeight::BOLD)
                                .child(
                                    div()
                                        .size(px(28.))
                                        .rounded(px(8.))
                                        .bg(self.c(self.col().soft))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(
                                            svg()
                                                .path("termviai/prompt.svg")
                                                .size(px(20.))
                                                .text_color(self.c(self.col().accent)),
                                        ),
                                )
                                .child("TermViAI"),
                        )
                    })
                    .child(
                        self.icon("sidebar-toggle", IconName::PanelLeft)
                            .on_mouse_down(MouseButton::Left, preserve_input_focus)
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.sidebar = !s.sidebar;
                                cx.notify();
                            })),
                    ),
            )
            .child(rail)
            .child(
                self.icon("new-tab", IconName::Plus)
                    .size(px(30.))
                    .on_drop(cx.listener(|s, d: &Drag, _, cx| {
                        s.detach_pane(d, cx);
                        cx.stop_propagation();
                    }))
                    .on_click(cx.listener(|s, _, w, cx| {
                        s.open_new_tab(w, cx);
                    })),
            )
            .child(
                titlebar_drag_area("titlebar-drag")
                    .flex_1()
                    .min_w(px(26.))
                    .relative()
                    .on_drag_move::<Drag>(cx.listener(|s, e: &DragMoveEvent<Drag>, _, cx| {
                        if !e.bounds.contains(&e.event.position) {
                            if s.tab_drop_target.is_some_and(|(t, _)| t == usize::MAX) {
                                s.tab_drop_target = None;
                                cx.notify();
                            }
                            return;
                        }
                        s.tab_join_target = None;
                        let next = s
                            .tab_drop_gap(e.drag(cx), usize::MAX, true)
                            .map(|_| (usize::MAX, true));
                        if s.tab_drop_target != next || s.drop_target.is_some() {
                            s.tab_drop_target = next;
                            s.drop_target = None;
                            cx.notify();
                        }
                    }))
                    .on_drop(cx.listener(|s, d: &Drag, _, cx| {
                        cx.stop_propagation();
                        s.drop_on_tab(d, usize::MAX, cx);
                    }))
                    .when(
                        self.tab_drop_target.is_some_and(|(t, _)| t == usize::MAX),
                        |d| {
                            d.child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .top(px(12.))
                                    .bottom(px(12.))
                                    .w(px(2.))
                                    .rounded_full()
                                    .bg(self.c(self.col().accent)),
                            )
                        },
                    ),
            )
            .child(
                div()
                    .id("all-tabs-toggle")
                    .w(px(if metrics.overflow { 56. } else { 28. }))
                    .h(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .rounded_md()
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(self.theme.secondary())
                    .when(self.tab_picker, |d| d.bg(self.selection()))
                    .hover(|d| d.bg(self.c(self.col().icon_hover)))
                    .child(Icon::new(IconName::ChevronDown).size(px(16.)))
                    .when(metrics.overflow, |d| {
                        d.child(
                            (self.group_tabs().count() + usize::from(self.new_tab_open()))
                                .to_string(),
                        )
                    })
                    .on_click(cx.listener(|s, _, w, cx| s.toggle_tab_picker(w, cx))),
            )
            .when(!cfg!(target_os = "macos"), |d| {
                d.child(self.window_controls(window))
            })
            .into_any_element()
    }
    fn window_controls(&self, window: &Window) -> impl IntoElement {
        div().flex().h_full().flex_shrink_0().children(
            [
                (
                    "window-minimize",
                    "icons/window-minimize.svg",
                    WindowControlArea::Min,
                ),
                (
                    "window-maximize",
                    if window.is_maximized() {
                        "icons/window-restore.svg"
                    } else {
                        "icons/window-maximize.svg"
                    },
                    WindowControlArea::Max,
                ),
                (
                    "window-close",
                    "icons/window-close.svg",
                    WindowControlArea::Close,
                ),
            ]
            .into_iter()
            .map(|(id, path, area)| {
                let close = id == "window-close";
                div()
                    .id(id)
                    .group("window-control")
                    .w(px(46.))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(self.c(self.col().muted))
                    .when(cfg!(not(windows)), |d| d.window_control_area(area))
                    .on_click(move |_, _window, cx| {
                        cx.stop_propagation();
                        #[cfg(windows)]
                        activate_window_control(area, _window);
                    })
                    .hover(|s| {
                        if close {
                            s.text_color(self.c(self.col().red))
                        } else {
                            s.bg(self.c(self.col().icon_hover))
                                .text_color(self.c(self.col().text))
                        }
                    })
                    .child(
                        svg()
                            .path(path)
                            .size(px(16.))
                            .text_color(self.c(self.col().muted))
                            .group_hover("window-control", |s| {
                                s.text_color(self.c(if close {
                                    self.col().red
                                } else {
                                    self.col().text
                                }))
                            }),
                    )
            }),
        )
    }
    fn marquee_label(index: usize, name: String, hovered: Option<(usize, Instant)>) -> AnyElement {
        let Some((_, start)) = hovered.filter(|(id, _)| *id == index) else {
            return div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(name)
                .into_any_element();
        };
        let text: SharedString = name.replace(['\r', '\n'], " ").into();
        canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                let style = w.text_style();
                let line = w.text_system().shape_line(
                    text.clone(),
                    style.font_size.to_pixels(w.rem_size()),
                    &[style.to_run(text.len())],
                    None,
                );
                let scrolling = line.width > bounds.size.width;
                let stride = line.width + px(28.);
                let offset = if scrolling {
                    w.request_animation_frame();
                    let elapsed = (start.elapsed().as_secs_f32() - 0.6).max(0.);
                    px((elapsed * 36.) % f32::from(stride))
                } else {
                    px(0.)
                };
                w.with_content_mask(Some(ContentMask { bounds }), |w| {
                    let left = bounds.left() - offset;
                    let mut paint = |x| {
                        let _ = line.paint(point(x, bounds.top()), bounds.size.height, w, cx);
                    };
                    paint(left);
                    if scrolling && left + stride < bounds.right() {
                        paint(left + stride);
                    }
                });
            },
        )
        .flex_1()
        .min_w_0()
        .h(px(21.))
        .into_any_element()
    }

    fn group_insertion_zone(&self, row: usize, after: bool, cx: &mut Context<Self>) -> Div {
        let gap = row + usize::from(after);
        let owner = cx.entity().entity_id();
        let previous = gap.checked_sub(1).map(|i| self.tab_groups[i].number);
        let next = self.tab_groups.get(gap).map(|g| g.number);
        let accepts = move |value: &dyn std::any::Any, _: &mut Window, _: &mut App| {
            value.downcast_ref::<TabGroupDrag>().is_some_and(|g| {
                g.owner == owner && Some(g.number) != previous && Some(g.number) != next
            })
        };
        // Centre the mark on the shared boundary from either half-row.
        let edge = if previous.is_some() && next.is_some() {
            px(-1.)
        } else {
            px(0.)
        };
        div()
            .absolute()
            .left_0()
            .right_0()
            .h(relative(0.5))
            .when(after, |d| d.bottom_0())
            .when(!after, |d| d.top_0())
            .group("tab-group-insertion")
            .cursor_default()
            .can_drop(accepts)
            .on_drop(cx.listener(move |s, group: &TabGroupDrag, _, cx| {
                s.move_tab_group(group.number, gap, cx);
            }))
            .child(
                div()
                    .absolute()
                    .left(px(4.))
                    .right(px(4.))
                    .h(px(2.))
                    .rounded_full()
                    .when(after, |d| d.bottom(edge))
                    .when(!after, |d| d.top(edge))
                    .cursor_default()
                    .can_drop(accepts)
                    .group_drag_over::<TabGroupDrag>("tab-group-insertion", |style| {
                        style.bg(self.c(self.col().accent))
                    }),
            )
    }

    fn group_overflow_hint(&self, scroll: &ScrollHandle) -> impl IntoElement + use<> {
        let scroll = scroll.clone();
        let side = self.c(self.col().side);
        let muted = self.c(self.col().muted);
        // Paint after layout so wheel, thumb drags and resizes all use the current offset.
        // The canvas has no hitbox, leaving the last visible row available for drag and drop.
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                if scroll.max_offset().height + scroll.offset().y <= px(1.) {
                    return;
                }
                window.paint_quad(fill(
                    bounds,
                    linear_gradient(
                        180.,
                        linear_color_stop(side.opacity(0.), 0.),
                        linear_color_stop(side, 1.),
                    ),
                ));
                let center = bounds.center();
                let mut arrow = PathBuilder::stroke(px(1.25));
                arrow.move_to(point(center.x - px(4.), center.y));
                arrow.line_to(point(center.x, center.y + px(3.)));
                arrow.line_to(point(center.x + px(4.), center.y));
                if let Ok(path) = arrow.build() {
                    window.paint_path(path, muted);
                }
            },
        )
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(16.))
    }

    fn sidebar_view(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        if !self.sidebar {
            return div().w_0().into_any_element();
        }
        let compact = f32::from(w.viewport_size().height) - style::BAR <= 560.;
        let row_h = if compact { 32. } else { 38. };
        let gap = if compact { 2. } else { 4. };
        let accent = self.c(self.col().accent);
        let marker = || {
            div()
                .absolute()
                .left_0()
                .top(px(3.))
                .bottom(px(3.))
                .w(px(3.))
                .rounded_full()
                .bg(accent)
        };
        let soft = self.selection();
        let terminal_page = matches!(
            self.page,
            Page::Terminal(_) | Page::NewTab | Page::EmptyTabGroup
        );
        let scroll = &self.scrollers["tab-groups"];
        let groups = div()
            .id("tab-groups")
            .size_full()
            .track_scroll(scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .children(self.tab_groups.iter().enumerate().map(|(id, group)| {
                let name = group.name.clone();
                let owner = cx.entity();
                let owner_id = owner.entity_id();
                let number = group.number;
                let group_drag = TabGroupDrag {
                    owner: owner_id,
                    number,
                    name: name.clone(),
                    theme: self.theme,
                };
                let count = self.tabs.iter().filter(|t| t.group == id).count()
                    + usize::from(group.new_tab_open);
                let row = div()
                    .id(("tab-group", id))
                    .relative()
                    .h(px(row_h))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .when_else(self.sidebar, |d| d.px(px(10.)), |d| d.px_1())
                    .rounded_md()
                    .border_1()
                    .border_color(transparent_black())
                    .cursor_pointer()
                    .when(
                        terminal_page && !self.settings_open() && self.active_tab_group == id,
                        |d| {
                            d.bg(soft)
                                .text_color(accent)
                                .font_weight(FontWeight::MEDIUM)
                                .border_color(accent.opacity(0.15))
                                .child(marker())
                        },
                    )
                    .hover(|d| d.bg(self.c(self.col().hover)))
                    .child(
                        div()
                            .size(px(18.))
                            .flex_shrink_0()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(if self.active_tab_group == id {
                                accent
                            } else {
                                self.theme.secondary()
                            })
                            .text_size(px(11.))
                            .line_height(px(16.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(number.to_string()),
                    )
                    .when(self.sidebar, |d| {
                        d.child(Self::marquee_label(
                            id,
                            if name == number.to_string() {
                                format!("Group {number}")
                            } else {
                                name
                            },
                            self.hovered_tab_group,
                        ))
                        .child(self.badge(count.to_string()).text_size(px(11.)))
                    })
                    .on_hover(cx.listener(move |s, hover, _, cx| {
                        if *hover {
                            s.hovered_tab_group = Some((id, Instant::now()));
                        } else if s.hovered_tab_group.is_some_and(|(index, _)| index == id) {
                            s.hovered_tab_group = None;
                        }
                        cx.notify();
                    }))
                    .on_click(cx.listener(move |s, _, w, cx| s.switch_tab_group(id, w, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            s.menu = Some((MenuKind::TabGroup(id), e.position));
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(MouseButton::Left, preserve_input_focus)
                    .on_drag(group_drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
                    .can_drop(move |value, _, cx| {
                        value
                            .downcast_ref::<Drag>()
                            .is_some_and(|drag| owner.read(cx).can_drop_on_group(drag, id))
                    })
                    .drag_over::<Drag>(move |style, _, _, _| style.bg(soft).border_color(accent))
                    .on_drop(cx.listener(move |s, drag: &Drag, w, cx| {
                        cx.stop_propagation();
                        s.drop_on_group(drag, id, w, cx);
                    }));
                div()
                    .relative()
                    .flex_shrink_0()
                    .py(px(gap / 2.))
                    .child(row)
                    .when(cx.has_active_drag(), |d| {
                        d.child(self.group_insertion_zone(id, false, cx))
                            .child(self.group_insertion_zone(id, true, cx))
                    })
                    .into_any_element()
            }));
        div()
            .w(px(self.sidebar_width()))
            .flex_shrink_0()
            .h_full()
            .px(px(if compact { 10. } else { 12. }))
            .py(px(if compact { 6. } else { 12. }))
            .flex()
            .flex_col()
            .gap(px(gap))
            .text_color(self.theme.secondary())
            .relative()
            .bg(self.c(self.col().side))
            .child(self.rail_fill())
            .border_r_1()
            .border_color(self.c(self.col().line))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(30.))
                    .pl_3()
                    .pr_2()
                    .flex_shrink_0()
                    .when(self.sidebar, |d| d.child(self.section_label("TAB GROUPS")))
                    .child(
                        self.icon("add-tab-group", IconName::Plus)
                            .tooltip(|_, cx| {
                                cx.new(|_| gpui_component::tooltip::Tooltip::new("New tab group"))
                                    .into()
                            })
                            .on_click(cx.listener(|s, _, w, cx| s.add_tab_group(w, cx))),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(groups)
                    .child(self.group_overflow_hint(scroll))
                    .child(
                        div().absolute().inset_0().child(
                            gpui_component::scroll::Scrollbar::vertical(scroll)
                                .id("tab-groups-scrollbar")
                                .scrollbar_show(gpui_component::scroll::ScrollbarShow::Scrolling),
                        ),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(self.c(self.col().line))
                    .when(self.sidebar, |d| {
                        d.mt(px(if compact { 3. } else { 8. }))
                            .pt(px(if compact { 4. } else { 10. }))
                            .flex()
                            .flex_col()
                            .gap(px(gap))
                            .child(
                                self.section_label("TOOLS")
                                    .pl_3()
                                    .h(px(30.))
                                    .flex()
                                    .items_center(),
                            )
                    }),
            )
            .children(
                [
                    (Page::Hosts, "Hosts", IconName::LayoutDashboard),
                    (Page::Keychain, "Keychain", IconName::Asterisk),
                    (Page::Monitor, "Monitor", IconName::ChartPie),
                    (Page::Forwarding, "Port Forwarding", IconName::Replace),
                    (Page::KnownHosts, "Known Hosts", IconName::CircleCheck),
                ]
                .into_iter()
                .enumerate()
                .filter(|(_, (page, _, _))| {
                    *page != Page::Monitor || self.settings.npu_monitor_enabled
                })
                .map(|(i, (page, label, icon))| {
                    div()
                        .id(("navigation", i))
                        .relative()
                        .h(px(row_h))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(11.))
                        .px(px(11.))
                        .rounded_md()
                        .cursor_pointer()
                        .when(self.page == page && !self.settings_open(), |d| {
                            d.bg(soft)
                                .child(marker())
                                .text_color(self.c(self.col().accent))
                        })
                        .hover(|d| d.bg(self.c(self.col().hover)))
                        .child(
                            Icon::new(icon)
                                .when_some(
                                    match page {
                                        Page::Hosts => Some("termviai/server.svg"),
                                        Page::Keychain => Some("termviai/key.svg"),
                                        Page::Forwarding => Some("termviai/waypoints.svg"),
                                        Page::Monitor => Some("termviai/pulse.svg"),
                                        Page::KnownHosts => Some("termviai/shield.svg"),
                                        _ => None,
                                    },
                                    |i, path| i.path(path),
                                )
                                .size(px(18.)),
                        )
                        .when(self.sidebar, |d| d.child(label))
                        .on_click(cx.listener(move |s, _, w, cx| s.activate_tab(page, w, cx)))
                }),
            )
            .child(
                div()
                    .h(px(1.))
                    .flex_shrink_0()
                    .my(px(if compact { 3. } else { 7. }))
                    .bg(self.c(self.col().line)),
            )
            .child(
                div()
                    .id("palette-nav")
                    .flex()
                    .items_center()
                    .h(px(row_h))
                    .pl(px(11.))
                    .pr_2()
                    .gap(px(4.))
                    .flex_shrink_0()
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|d| d.bg(self.c(self.col().hover)))
                    .child(
                        svg()
                            .path("termviai/prompt.svg")
                            .size(px(18.))
                            .flex_shrink_0()
                            .mr(px(7.))
                            .text_color(self.theme.secondary()),
                    )
                    .child("Commands")
                    .child(div().flex_1())
                    .children(self.palette_hint())
                    .on_mouse_down(MouseButton::Left, preserve_input_focus)
                    .on_click(cx.listener(|s, _, w, cx| s.open_palette(w, cx))),
            )
            .child(
                div()
                    .id("settings-nav")
                    .relative()
                    .h(px(row_h))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .px(px(11.))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|d| d.bg(self.c(self.col().hover)))
                    .when(self.settings_open(), |d| {
                        d.bg(soft).text_color(accent).child(marker())
                    })
                    .child(Icon::new(IconName::Settings).size(px(18.)))
                    .when(self.sidebar, |d| d.child("Settings"))
                    .on_click(cx.listener(|s, _, w, cx| s.open_form(FormKind::Settings, w, cx))),
            )
            .into_any_element()
    }
    fn menu_view(&self, w: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some((kind, pos)) = &self.menu else {
            return div().into_any_element();
        };
        let items: Vec<(&str, IconName, MenuAction)> = match kind {
            MenuKind::Pane(_, _) | MenuKind::Remote(_) => vec![],
            MenuKind::Saved(v) => vec![
                (
                    "Rename",
                    IconName::Settings2,
                    MenuAction::RenameWorkspace(v.clone()),
                ),
                (
                    "Delete",
                    IconName::Delete,
                    MenuAction::RemoveSaved(v.clone()),
                ),
            ],
            MenuKind::SavedGroup(g) => vec![(
                "Delete saved group",
                IconName::Delete,
                MenuAction::RemoveGroupTemplate(g.clone()),
            )],
            MenuKind::Forward(id) => {
                let Some(v) = self.forwarding.iter().find(|v| v.rule.id == *id) else {
                    return div().into_any_element();
                };
                let mut items = vec![
                    (
                        "Edit service",
                        IconName::Settings2,
                        MenuAction::EditService(v.rule.clone()),
                    ),
                    (
                        "Connection details",
                        IconName::Info,
                        MenuAction::ServiceDetails(id.clone()),
                    ),
                    (
                        "Delete service",
                        IconName::Delete,
                        MenuAction::DeleteService(id.clone()),
                    ),
                ];
                if Self::can_retry_service(v) {
                    items.insert(
                        2,
                        (
                            "Retry now",
                            IconName::Redo,
                            MenuAction::RetryService(id.clone()),
                        ),
                    );
                }
                items
            }
            MenuKind::AddCredential => vec![
                ("Add Key", IconName::File, MenuAction::AddKey),
                (
                    "Add Identity",
                    IconName::CircleUser,
                    MenuAction::AddIdentity,
                ),
            ],
            MenuKind::Monitor(id) => {
                let Some(e) = self.monitor.entries.get(*id) else {
                    return div().into_any_element();
                };
                vec![
                    (
                        if !e.error.is_empty() {
                            "Retry monitoring"
                        } else if e.paused {
                            "Resume sampling"
                        } else {
                            "Pause sampling"
                        },
                        IconName::Redo,
                        MenuAction::MonitorPause(*id),
                    ),
                    (
                        "View connection",
                        IconName::Info,
                        MenuAction::MonitorReason(*id),
                    ),
                    (
                        "Remove monitor",
                        IconName::Delete,
                        MenuAction::MonitorRemove(*id),
                    ),
                ]
            }
            MenuKind::MonitorGroup => {
                vec![("All", IconName::Folder, MenuAction::MonitorGroup(None))]
            }
            MenuKind::MonitorSort => MonitorSort::OPTIONS
                .into_iter()
                .map(|(sort, label)| (label, IconName::Settings2, MenuAction::MonitorSort(sort)))
                .collect(),
            MenuKind::MonitorInterval => vec![
                (
                    "2 seconds",
                    IconName::Settings2,
                    MenuAction::MonitorInterval(2),
                ),
                (
                    "5 seconds",
                    IconName::Settings2,
                    MenuAction::MonitorInterval(5),
                ),
                (
                    "10 seconds",
                    IconName::Settings2,
                    MenuAction::MonitorInterval(10),
                ),
            ],
            MenuKind::Host(h) => vec![
                (
                    if self.host_selection.contains(h) {
                        "Deselect host"
                    } else {
                        "Select host"
                    },
                    IconName::Check,
                    MenuAction::SelectHost(h.clone()),
                ),
                (
                    "Edit Host",
                    IconName::Settings2,
                    MenuAction::EditHost(h.clone()),
                ),
                (
                    "Duplicate Host",
                    IconName::Copy,
                    MenuAction::Duplicate(h.clone()),
                ),
                (
                    "Delete Host",
                    IconName::Delete,
                    MenuAction::DeleteHost(h.clone()),
                ),
            ],
            MenuKind::Group(g) => vec![
                (
                    "Add Host",
                    IconName::Plus,
                    MenuAction::NewHost(g.id.clone()),
                ),
                (
                    "Add Existing Hosts",
                    IconName::SquareTerminal,
                    MenuAction::Existing(g.id.clone()),
                ),
                (
                    "Add Group",
                    IconName::Folder,
                    MenuAction::NewGroup(g.id.clone()),
                ),
                (
                    "Delete Group",
                    IconName::Delete,
                    MenuAction::DeleteGroup(g.clone()),
                ),
            ],
            MenuKind::AddHost(g) => {
                let mut items = vec![
                    (
                        "New Host",
                        IconName::SquareTerminal,
                        MenuAction::NewHost(g.clone()),
                    ),
                    (
                        "New Group",
                        IconName::Folder,
                        MenuAction::NewGroup(g.clone()),
                    ),
                ];
                if !g.is_empty() {
                    items.push((
                        "Add Existing Hosts",
                        IconName::Plus,
                        MenuAction::Existing(g.clone()),
                    ));
                }
                items
            }
            MenuKind::TabGroup(id) => vec![
                (
                    "Save Group",
                    IconName::LayoutDashboard,
                    MenuAction::SaveTabGroup(*id),
                ),
                (
                    "Rename Group",
                    IconName::Settings2,
                    MenuAction::RenameTabGroup(*id),
                ),
                (
                    "Close Group",
                    IconName::Close,
                    MenuAction::CloseTabGroup(*id),
                ),
            ],
            MenuKind::Tab(id) => vec![
                ("Rename Tab", IconName::Settings2, MenuAction::Rename(*id)),
                (
                    "Save Workspace",
                    IconName::LayoutDashboard,
                    MenuAction::Save(*id),
                ),
            ],
        };
        let mut items: Vec<_> = items
            .into_iter()
            .map(|(label, icon, action)| (label.to_owned(), icon, action))
            .collect();
        if let MenuKind::Remote(id) = kind
            && let Some(p) = self.panes.get(id)
        {
            match p.session.remote.items() {
                None => items.push((
                    "Loading sessions…".into(),
                    IconName::Redo,
                    MenuAction::Disabled,
                )),
                Some(Err(_)) => items.push((
                    "Retry session list".into(),
                    IconName::Redo,
                    MenuAction::RemoteList(*id, *pos),
                )),
                Some(Ok(entries)) => {
                    if entries.is_empty() {
                        items.push((
                            "No sessions".into(),
                            IconName::SquareTerminal,
                            MenuAction::Disabled,
                        ));
                    }
                    for (ticket, attached) in entries {
                        let name = ticket.short_id();
                        if attached {
                            items.push((
                                format!("Attached · {name}"),
                                IconName::Check,
                                MenuAction::Disabled,
                            ));
                        } else {
                            items.push((
                                format!("Resume · {name}"),
                                IconName::Redo,
                                MenuAction::Resume(*id, ticket),
                            ));
                        }
                    }
                }
            }
        }
        if matches!(kind, MenuKind::MonitorGroup) {
            for group in self
                .monitor
                .entries
                .iter()
                .map(|e| self.store.host_group_id(&e.host))
                .filter(|id| !id.is_empty())
                .collect::<std::collections::BTreeSet<_>>()
            {
                items.push((
                    self.store.group_path(group),
                    IconName::Folder,
                    MenuAction::MonitorGroup(Some(group.to_owned())),
                ));
            }
        }
        if let MenuKind::Tab(id) | MenuKind::Pane(id, _) = kind
            && let Some(tab) = self.tabs.iter().find(|t| t.id == *id)
        {
            if matches!(kind, MenuKind::Tab(_)) && self.pane_counts(&tab.layout.panes()).offline > 0
            {
                items.push((
                    "Reconnect Offline".into(),
                    IconName::Redo,
                    MenuAction::Reconnect(*id),
                ));
            }
            let pane = if let MenuKind::Pane(_, p) = kind {
                Some(*p)
            } else {
                None
            };
            let drag = Drag {
                tab: *id,
                pane,
                label: tab.name.clone(),
            };
            if let Some(pane) = pane {
                if let Some(p) = self.panes.get(&pane) {
                    let link = &p.session.remote;
                    if link.available() && p.session.online() {
                        items.push((
                            "Remote sessions".into(),
                            IconName::SquareTerminal,
                            MenuAction::RemoteList(pane, *pos),
                        ));
                        if link.ticket().is_some() {
                            items.push((
                                "Detach session".into(),
                                IconName::ExternalLink,
                                MenuAction::CloseRemote(pane),
                            ));
                            items.push((
                                "End remote session".into(),
                                IconName::Delete,
                                MenuAction::EndRemote(pane),
                            ));
                        }
                    } else if (link.ticket().is_some()
                        || link.allow_plain.load(std::sync::atomic::Ordering::Acquire))
                        && p.session.state.lock().unwrap().ended
                    {
                        if link.busy.load(std::sync::atomic::Ordering::Acquire) {
                            items.push((
                                "Take over session".into(),
                                IconName::Redo,
                                MenuAction::TakeOver(pane),
                            ));
                        }
                        items.push((
                            "Open ordinary SSH".into(),
                            IconName::Plus,
                            MenuAction::Ordinary(pane),
                        ));
                    }
                }
                let members = tab.layout.visual_panes();
                if members.len() > 1 {
                    items.push((
                        "Detach to new tab".into(),
                        IconName::ExternalLink,
                        MenuAction::Detach(drag.clone()),
                    ));
                    for target in members.into_iter().filter(|p| *p != pane) {
                        items.push((
                            format!("Place before {}", self.pane_label(target)),
                            IconName::ArrowLeft,
                            MenuAction::DockPane(drag.clone(), *id, target, Side::Left),
                        ));
                    }
                }
                for dest in self.group_tabs().filter(|t| t.id != *id) {
                    if let Some(target) = dest.layout.visual_panes().last() {
                        items.push((
                            format!("Join {}", dest.name),
                            IconName::PanelRight,
                            MenuAction::DockPane(drag.clone(), dest.id, *target, Side::Right),
                        ));
                    }
                }
                items.push((
                    (if tab.broadcast.enabled() && tab.broadcast.is_member(pane) {
                        "Leave broadcast"
                    } else {
                        "Receive broadcast"
                    })
                    .into(),
                    IconName::Check,
                    MenuAction::Member(*id, pane),
                ));
            } else {
                let siblings: Vec<_> = self.group_tabs().map(|t| t.id).collect();
                if let Some(index) = siblings.iter().position(|t| t == id) {
                    if index > 0 {
                        items.insert(
                            0,
                            (
                                "Move tab left".into(),
                                IconName::ArrowLeft,
                                MenuAction::MoveTab(drag.clone(), siblings[index - 1], false),
                            ),
                        );
                    }
                    if let Some(next) = siblings.get(index + 1) {
                        items.insert(
                            0,
                            (
                                "Move tab right".into(),
                                IconName::ArrowRight,
                                MenuAction::MoveTab(drag.clone(), *next, true),
                            ),
                        );
                    }
                }
                items.push(("Close Tab".into(), IconName::Close, MenuAction::Close(*id)));
            }
        }
        if matches!(kind, MenuKind::Pane(..) | MenuKind::Tab(_)) {
            items.sort_by_key(|(_, _, action)| match action {
                MenuAction::MoveTab(..) => 1,
                action if action.destructive() => 2,
                _ => 0,
            });
        }
        let interval_menu = matches!(kind, MenuKind::MonitorInterval);
        let separates_destructive = items.iter().any(|(_, _, action)| action.destructive());
        let height = items.len() as f32 * 34.
            + 14.
            + if interval_menu {
                42.
            } else if separates_destructive {
                5.
            } else {
                0.
            };
        let left = pos.x.min(w.viewport_size().width - px(248.)).max(px(8.));
        let top = if pos.y + px(height + 13.) <= w.viewport_size().height {
            pos.y
        } else {
            (pos.y - px(height + 5.)).max(px(8.))
        };
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("menu-dismiss")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_any_mouse_down(cx.listener(|s, event: &MouseDownEvent, window, cx| {
                        if matches!(event.button, MouseButton::Left | MouseButton::Right) {
                            window.prevent_default();
                            cx.stop_propagation();
                            s.menu = None;
                            cx.notify();
                        }
                    })),
            )
            .child(
                div()
                    .id("action-menu-panel").max_h(w.viewport_size().height-px(16.)).overflow_y_scroll()
                    .occlude()
                    .absolute()
                    .left(left)
                    .top(top)
                    .w(px(240.)).text_size(px(14.))
                    .p(px(6.))
                    .rounded(px(12.))
                    .bg(self.popup_fill())
                    .border_1()
                    .border_color(self.c(self.col().border_strong))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .when(interval_menu, |d| d.child(self.muted("Sampling interval · All hosts").px_3().py_3()))
                    .children(
                        items
                            .into_iter()
                            .enumerate()
                            .map(|(i, (label, icon, action))| {
                                let selected = matches!(&action, MenuAction::MonitorInterval(v) if *v == self.monitor.interval);
                                let disabled = matches!(&action,MenuAction::Disabled) || matches!(&action, MenuAction::SaveTabGroup(id) if !self.group_has_terminals(*id));
                                div()
                                    .id(("menu-action", i)).flex_shrink_0()
                                    .when(action.destructive(),|d|d.mt(px(5.)))
                                    .h(px(34.))
                                    .px_3()
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .when(disabled, |d| d.opacity(0.45))
                                    .when(!disabled, |d| d.cursor_pointer().hover(|d| d.bg(if action.destructive() {self.col().warning_fill()}else{self.c(self.col().icon_hover)})))
                                    .when(action.destructive(), |d| d.border_t_1().border_color(self.c(self.col().line)).text_color(self.c(self.col().danger_text)))
                                    .child(match &action {
                                        action if action.destructive() => Icon::new(IconName::Delete).path("termviai/trash.svg"),
                                        MenuAction::Rename(_) | MenuAction::RenameTabGroup(_) | MenuAction::RenameWorkspace(_) |
                                        MenuAction::EditHost(_) | MenuAction::EditService(_) => Icon::new(IconName::Settings2).path("termviai/pencil.svg"),
                                        MenuAction::MonitorInterval(_) => Icon::new(IconName::Info).path("termviai/clock.svg"),
                                        MenuAction::Member(..) => Icon::new(IconName::Check).path("termviai/broadcast.svg"),
                                        MenuAction::NewHost(_) | MenuAction::NewGroup(_) | MenuAction::Existing(_) | MenuAction::AddIdentity | MenuAction::AddKey => Icon::new(IconName::Plus),
                                        MenuAction::Disabled | MenuAction::Duplicate(_) => Icon::new(icon),
                                        _ => Icon::new(IconName::ChevronRight),
                                    }.size(px(16.)))
                                    .when(selected, |d| d.bg(self.c(self.col().soft)).text_color(self.c(self.col().accent)))
                                    .child(label)
                                    .when(interval_menu, |d| d.child(div().flex_1()))
                                    .when(selected, |d| d.child(Icon::new(IconName::Check).size(px(15.))))
                                    .when(!disabled, |d| d.on_click(cx.listener(move |s, _, w, cx| {
                                        cx.stop_propagation();
                                        s.menu = None;
                                        if matches!(&action, MenuAction::RemoveSaved(_) | MenuAction::RemoveGroupTemplate(_) | MenuAction::Duplicate(_) | MenuAction::DeleteHost(_) | MenuAction::DeleteGroup(_)) {
                                            s.clear_page_search(w,cx);
                                        }
                                        match &action {
                                            MenuAction::Disabled=>{},
                                            MenuAction::RemoteList(id,point)=>{
                                                if let Some(p)=s.panes.get(id){
                                                    p.session.remote.refresh();
                                                    s.menu=Some((MenuKind::Remote(*id),*point));
                                                }
                                            }
                                            MenuAction::CloseRemote(id)=>s.close_pane(*id,w,cx),
                                            MenuAction::EndRemote(id)=>{
                                                if let Some(p)=s.panes.get(id){s.confirm=Some(Confirm::EndRemote(*id,p.session.clone()));}
                                            }
                                            MenuAction::TakeOver(id)=>s.restart_with_control(*id,true,w,cx),
                                            MenuAction::Resume(id,ticket)=>s.open_remote(*id,Intent::Resume(ticket.clone(),false),w,cx),
                                            MenuAction::Ordinary(id)=>s.open_remote(*id,Intent::Plain,w,cx),
                                            MenuAction::SelectHost(h)=>{s.host_selection.toggle(h.clone());s.focus.focus(w);}
                                            MenuAction::RemoveSaved(v)=>{let r=s.workspaces.remove_saved(v);s.notify_error(r,cx);}
                                            MenuAction::RenameWorkspace(v) => s.open_form(FormKind::RenameWorkspace(v.clone()), w, cx),
                                            MenuAction::RemoveGroupTemplate(v) => {
                                                let r = s.workspaces.remove_tab_group(v);
                                                s.notify_error(r,cx);
                                            }
                                            MenuAction::SaveTabGroup(id) => {
                                                let r = s.save_tab_group(*id);
                                                s.notify_error(r,cx);
                                            }
                                            MenuAction::MoveTab(drag,id,after)=>{s.tab_drop_target=Some((*id,*after));s.drop_on_tab(drag,*id,cx);s.focus_active_tab(w,cx);}
                                            MenuAction::DockPane(drag,tab,pane,side)=>{s.dock(drag,*tab,*pane,*side,cx);s.focus_active_tab(w,cx);}
                                            MenuAction::Detach(drag)=>{s.detach_pane(drag,cx);s.focus_active_tab(w,cx);}
                                            MenuAction::Member(tab,pane)=>s.member(*tab,*pane,cx),
                                            MenuAction::EditService(rule)=>s.open_form(FormKind::Forward(Some(rule.clone())),w,cx),
                                            MenuAction::RetryService(id) => s.retry_service(id,w,cx),
                                            MenuAction::ServiceDetails(id)=>{s.focus.focus(w);s.forward_detail=Some(id.clone())},
                                            MenuAction::DeleteService(id)=>s.confirm=Some(Confirm::Forward(id.clone())),
                                            MenuAction::AddKey => s.open_form(FormKind::Key(None), w, cx),
                                            MenuAction::AddIdentity => s.open_form(FormKind::Identity(None), w, cx),
                                            MenuAction::MonitorPause(id) => s.toggle_monitor_sampling(*id, cx),
                                            MenuAction::MonitorReason(id) => {
                                                s.focus.focus(w);s.monitor_reason = Some(*id);
                                            }
                                            MenuAction::MonitorRemove(id) => {
                                                s.confirm = Some(Confirm::RemoveMonitor(*id));
                                            }
                                            MenuAction::MonitorGroup(g) => s.monitor_group = g.clone(),
                                            MenuAction::MonitorSort(sort) => { let result = s.settings.set_monitor_sort(*sort); s.notify_error(result,cx); }
                                            MenuAction::MonitorInterval(seconds) => {
                                                let previous = s.monitor.interval;
                                                s.monitor.interval = *seconds;
                                                let r = s.monitor.save();
                                                if r.is_err() { s.monitor.interval = previous; }
                                                s.notify_error(r, cx);
                                            }
                                            MenuAction::EditHost(h) => {
                                                s.open_form(FormKind::Host(Some(h.clone())), w, cx)
                                            }
                                            MenuAction::Duplicate(h) => {
                                                let r = s.change_store(w, cx, |store| {
                                                    store.duplicate_host(h).map(|_| ())
                                                });
                                                s.notify_error(r, cx);
                                            }
                                            MenuAction::DeleteHost(h) => {
                                                s.confirm = Some(Confirm::Host(h.clone()))
                                            }
                                            MenuAction::NewHost(g) => {
                                                s.open_form(FormKind::Host(None), w, cx);
                                                s.pick_host_group(g, w, cx);
                                            }
                                            MenuAction::Existing(g) => {
                                                s.open_form(FormKind::Existing(g.clone()), w, cx)
                                            }
                                            MenuAction::NewGroup(g) => {
                                                s.open_form(FormKind::Group(g.clone()), w, cx)
                                            }
                                            MenuAction::DeleteGroup(g) => {
                                                s.confirm = Some(Confirm::Group(g.clone()))
                                            }
                                            MenuAction::CloseTabGroup(id) => {
                                                s.request_close(Scope::Group(s.tab_groups[*id].number),w,cx);
                                            }
                                            MenuAction::RenameTabGroup(id) => {
                                                s.open_form(FormKind::RenameTabGroup(*id), w, cx);
                                            }
                                            MenuAction::Rename(id) => {
                                                s.open_form(FormKind::Rename(*id), w, cx)
                                            }
                                            MenuAction::Save(id) => {
                                                let r = s.save_workspace(*id);
                                                s.notify_error(r, cx);
                                            }
                                            MenuAction::Reconnect(id) => s.reconnect(*id, w, cx),
                                            MenuAction::Close(id) => {
                                                s.request_close(Scope::Tab(*id), w, cx);
                                            }
                                        }
                                        cx.notify();
                                    })))
                            }),
                    )
                    ,
            )
            .into_any_element()
    }
    fn pending_close_view(&self, plan: &ClosePlan, cx: &mut Context<Self>) -> AnyElement {
        // Dismiss only the progress indicator. The outstanding transport acknowledgement
        // must still be handled by poll_closing, including timeout and failure paths.
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(self.theme.scrim())
            .child(
                div()
                    .w(px(460.))
                    .px(px(24.))
                    .pt(px(20.))
                    .pb(px(28.))
                    .rounded(px(style::DIALOG_RADIUS))
                    .bg(self.popup_fill())
                    .border_1()
                    .border_color(self.c(self.col().border_strong))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(self.dialog_title(plan.prompt().0))
                            .child(self.close("hide-close-progress").size(px(28.)).on_click(
                                cx.listener(|s, _, _, cx| {
                                    s.show_close_progress = false;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(self.info_line(
                        "Waiting for remote session to end…",
                        self.c(self.col().blue),
                    )),
            )
            .into_any_element()
    }
    fn confirm_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(action) = &self.confirm else {
            return div().into_any_element();
        };
        let (title, target, message, button) = match action {
            Confirm::Close(plan) => {
                let (title, mut message, button) = plan.prompt();
                let target = match plan.scope {
                    Scope::Pane(id) => {
                        if !plan.has_live() {
                            message="Running work on this terminal may be interrupted. Other panes will stay connected.".into();
                        }
                        self.panes
                            .get(&id)
                            .and_then(|p| p.host.as_ref())
                            .map_or_else(|| "Local terminal".into(), |h| h.label.clone())
                    }
                    Scope::Tab(id) => {
                        if !plan.has_live() && self.page == Page::NewTab {
                            message =
                                "Running work may be interrupted. New Tab will stay open.".into();
                        }
                        self.tabs
                            .iter()
                            .find(|t| t.id == id)
                            .map(|t| {
                                let count = t.layout.panes().len();
                                if count == 1 {
                                    t.name.clone()
                                } else {
                                    format!("{} · {count} terminals", t.name)
                                }
                            })
                            .unwrap_or_default()
                    }
                    Scope::Group(n) => self
                        .tab_groups
                        .iter()
                        .enumerate()
                        .find(|(_, g)| g.number == n)
                        .map(|(i, g)| {
                            let count = self.tabs.iter().filter(|t| t.group == i).count()
                                + usize::from(g.new_tab_open);
                            format!(
                                "{} · {count} {}",
                                g.name,
                                if count == 1 { "tab" } else { "tabs" }
                            )
                        })
                        .unwrap_or_default(),
                };
                (title, target, message, button)
            }
            Confirm::EndRemote(_, session) => (
                "End remote session",
                session
                    .host
                    .as_ref()
                    .map(|h| format!("{} · {}", h.label, Self::host_address(h)))
                    .unwrap_or_default(),
                "Closing the remote PTY can interrupt running work and cannot be undone.".into(),
                "End session",
            ),
            Confirm::Host(h) => (
                "Delete Host",
                h.label.clone(),
                "Open terminals will remain connected.".into(),
                "Delete",
            ),
            Confirm::Group(g) => (
                "Delete Group",
                g.name.clone(),
                "Hosts and child groups will move to the parent group.".into(),
                "Delete",
            ),
            Confirm::Key(k) => (
                "Delete Key",
                k.label.clone(),
                "The key file will not be deleted.".into(),
                "Delete",
            ),
            Confirm::Identity(i) => (
                "Delete Identity",
                i.label.clone(),
                "Remove this identity from Keychain?".into(),
                "Delete",
            ),
            Confirm::Forward(id) => (
                "Delete Service",
                self.forwarding
                    .iter()
                    .find(|v| v.rule.id == *id)
                    .map(|v| v.rule.name.clone())
                    .unwrap_or_default(),
                "Stop the tunnel and remove this service?".into(),
                "Delete",
            ),
            Confirm::Quit => (
                "Close TermViAI",
                "Exit TermViAI?".into(),
                "Persistent sessions will stay on the server. Other terminals will close.".into(),
                "Close",
            ),
            Confirm::RemoveMonitor(id) => (
                "Remove monitor",
                self.monitor
                    .entries
                    .get(*id)
                    .map(|e| e.host.label.clone())
                    .unwrap_or_default(),
                "Saved host and terminal connections are kept.".into(),
                "Remove",
            ),
            Confirm::Stop(id, processes) => {
                let name = self
                    .monitor
                    .entries
                    .get(*id)
                    .map(|e| e.host.label.as_str())
                    .unwrap_or("Host");
                let target = match processes.first() {
                    Some(p) if processes.iter().all(|q| q.npu == p.npu) => {
                        format!("{name} · NPU {}", p.npu)
                    }
                    _ => format!("{name} · {} processes", processes.len()),
                };
                ("End processes",target,"After 3 seconds, listed processes still using the NPU will be force stopped (SIGKILL).".into(),"End processes")
            }
        };
        div()
            .id("confirm-overlay")
            .occlude()
            .absolute()
            .inset_0()
            .bg(self.theme.scrim())
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(if matches!(action, Confirm::Stop(..)) {
                        540.
                    } else {
                        460.
                    }))
                    .max_h(relative(0.92))
                    .pt(px(20.))
                    .rounded(px(style::DIALOG_RADIUS))
                    .bg(self.c(self.col().elevated))
                    .border_1()
                    .border_color(self.c(self.col().border_strong))
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .px(px(24.))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(self.dialog_title(title))
                            .child(self.close("dismiss-confirm").size(px(28.)).on_click(
                                cx.listener(|s, _, _, cx| {
                                    s.confirm = None;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .px(px(24.))
                            .pt_1()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(self.tinted_icon(
                                Icon::new(IconName::TriangleAlert),
                                self.c(self.col().amber),
                            ))
                            .child(
                                self.section_title(target.clone())
                                    .min_w_0()
                                    .truncate()
                                    .id("confirm-target")
                                    .tooltip(move |_, cx| {
                                        cx.new(|_| {
                                            gpui_component::tooltip::Tooltip::new(target.clone())
                                        })
                                        .into()
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .px(px(24.))
                            .text_color(self.theme.secondary())
                            .child(message),
                    )
                    .when(matches!(action, Confirm::Stop(_, _)), |d| {
                        if let Confirm::Stop(_, processes) = action {
                            d.child(
                                div()
                                    .id("stop-process-list")
                                    .mx(px(24.))
                                    .max_h(px(226.))
                                    .p_3()
                                    .rounded(px(8.))
                                    .bg(self.c(self.col().field))
                                    .min_h_0()
                                    .relative()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scrollers["stop-process-list"])
                                    .vertical_scrollbar(&self.scrollers["stop-process-list"])
                                    .flex()
                                    .flex_col()
                                    .gap(px(18.))
                                    .children(processes.iter().map(|p| {
                                        let command = if p.command.is_empty() {
                                            p.name.clone()
                                        } else if p.name.is_empty()
                                            || p.command.split_whitespace().next()
                                                == Some(p.name.as_str())
                                        {
                                            p.command.clone()
                                        } else {
                                            format!("{} · {}", p.name, p.command)
                                        };
                                        div()
                                            .flex()
                                            .flex_shrink_0()
                                            .flex_col()
                                            .font_family("JetBrains Mono")
                                            .text_size(px(13.))
                                            .line_height(px(18.))
                                            .child(format!("PID {} · {}", p.pid, command))
                                            .child(self.muted(format!(
                                                "Working directory: {}",
                                                if p.cwd.is_empty() {
                                                    "Unavailable"
                                                } else {
                                                    &p.cwd
                                                }
                                            )))
                                    })),
                            )
                        } else {
                            d
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .mt_2()
                            .py(px(14.))
                            .px(px(24.))
                            .border_t_1()
                            .border_color(self.c(self.col().line))
                            .flex_wrap()
                            .child(self.ghost_button("cancel-confirm", "Cancel").on_click(
                                cx.listener(|s, _, _, cx| {
                                    s.confirm = None;
                                    cx.notify();
                                }),
                            ))
                            .when(
                                matches!(action, Confirm::Close(plan) if plan.has_live()),
                                |d| {
                                    d.child(self.button("keep-confirm", "Keep sessions").on_click(
                                        cx.listener(|s, _, w, cx| s.keep_sessions(w, cx)),
                                    ))
                                },
                            )
                            .when(!button.is_empty(), |d| {
                                d.child(
                                    self.danger_button("accept-confirm", button).on_click(
                                        cx.listener(|s, _, w, cx| s.confirm_action(w, cx)),
                                    ),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }
}
impl Render for AppView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.drag_source.is_some() && !cx.has_active_drag() {
            self.clear_drag();
        }
        self.prepare_tabs(w, cx);
        self.prepare_auth(w, cx);
        let terminal_tab = if let Page::Terminal(tab) = self.page {
            self.tabs.iter().find(|t| t.id == tab)
        } else {
            None
        };
        let visible = terminal_tab
            .map(|t| {
                t.zoom
                    .map(|id| vec![id])
                    .unwrap_or_else(|| t.layout.panes())
            })
            .unwrap_or_default();
        for (&id, p) in &self.panes {
            let visible = !self.settings_open()
                && (visible.contains(&id)
                    || (self.page == Page::Monitor && self.monitor_active_terminal == Some(id)));
            let broadcast = terminal_tab
                .is_some_and(|t| visible && t.broadcast.enabled() && t.broadcast.is_member(id));
            p.view
                .update(cx, |view, cx| view.set_broadcast_cursor(broadcast, cx));
            let error = if !p.error.is_empty() {
                p.error.clone()
            } else {
                p.session.state.lock().unwrap().error.clone()
            };
            p.notices
                .update(cx, |n, cx| n.appearance(self.theme, error, visible, cx));
        }
        let page = match self.page {
            Page::Hosts => self.hosts_page(w, cx),
            Page::Keychain => self.keychain_page(w, cx),
            Page::KnownHosts => self.known_hosts_page(w, cx),
            Page::NewTab => self.new_tab_page(w, cx),
            Page::EmptyTabGroup => self
                .empty_state(
                    IconName::GalleryVerticalEnd,
                    "No tabs in this group",
                    "Open a terminal or drag a tab from another group.",
                )
                .mt(px(28.))
                .child(
                    self.action_button("open-group-terminal", "Open terminal", IconName::Plus)
                        .mt_3()
                        .on_click(cx.listener(|s, _, w, cx| s.open_new_tab(w, cx))),
                )
                .into_any_element(),
            Page::Terminal(id) => self.terminal_page(id, w, cx),
            Page::Monitor => self.monitor_page(w, cx),
            Page::Forwarding => self.forwarding_page(w, cx),
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(self.c(self.col().bg))
            .text_color(self.c(self.col().text))
            .font_family("Roboto")
            .line_height(px(20.))
            .text_size(px(14.))
            .track_focus(&self.focus)
            .key_context("TermViAI")
            .capture_key_down(cx.listener(|s, e: &KeyDownEvent, w, cx| {
                let k = &e.keystroke;
                if s.show_close_progress && !s.closing.is_empty() && s.confirm.is_none() {
                    if k.key == "escape" {
                        s.show_close_progress = false;
                        cx.notify();
                    }
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if s.drawer.is_none()
                    && s.confirm.is_none()
                    && s.menu.is_none()
                    && s.palette.is_none()
                    && ((s.page == Page::Forwarding
                        && s.forward_detail
                            .as_ref()
                            .is_some_and(|id| s.forwarding.iter().any(|v| &v.rule.id == id)))
                        || (s.page == Page::Monitor
                            && s.monitor_reason
                                .is_some_and(|id| id < s.monitor.entries.len())))
                {
                    if k.key == "escape" {
                        s.forward_detail = None;
                        s.monitor_reason = None;
                        cx.notify();
                    }
                    cx.stop_propagation();
                    return;
                }
                if s.palette.is_some() {
                    if s.palette_key(e, w, cx) {
                        s.shortcut_keys_down.insert(k.key.clone());
                        cx.stop_propagation();
                    }
                    return;
                }
                if s.drawer.is_none()
                    && s.menu.is_none()
                    && s.confirm.is_none()
                    && !s.tab_picker
                    && matches!(k.key.as_str(), "enter" | "escape")
                    && let Some(p) = s.focused.and_then(|id| s.panes.get(&id))
                    && p.view.read(cx).find_focused(w, cx)
                {
                    if p.view.update(cx, |v, cx| v.find_key(e, w, cx)) {
                        s.shortcut_keys_down.insert(k.key.clone());
                        cx.stop_propagation();
                    }
                    return;
                }
                if s.shortcut_editor_key(e, w, cx) {
                    cx.stop_propagation();
                    return;
                }
                if k.key == "enter" && s.confirm.is_none() && s.menu.is_none() && !s.tab_picker {
                    if k.modifiers == Modifiers::control()
                        && s.drawer.as_ref().is_some_and(|f| {
                            f.shortcut_editor.is_none() && f.chain_editor.is_none()
                        })
                    {
                        if !e.is_held {
                            s.save_form(w, cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    if !k.modifiers.modified()
                        && s.drawer.is_none()
                        && let Page::Terminal(tab) = s.page
                        && let Some(id) = s.focused
                        && s.tabs
                            .iter()
                            .any(|t| t.id == tab && t.layout.panes().contains(&id))
                        && let Some(p) = s.panes.get(&id)
                        && (p.view.focus_handle(cx).is_focused(w) || s.focus.is_focused(w))
                        && matches!(p.session.auth.phase(), Phase::Failed | Phase::Closed)
                    {
                        if !e.is_held {
                            s.reconnect_pane(id, w, cx);
                            s.panes[&id].view.focus_handle(cx).focus(w);
                            s.show_toast("Reconnecting…", cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                }
                if k.modifiers.modified() || !s.shortcut_keys_down.is_empty() {
                    let mapped = KeybindingKeystroke::new_with_mapper(
                        k.clone(),
                        false,
                        cx.keyboard_mapper().as_ref(),
                    );
                    if !e.is_held {
                        s.shortcut_keys_down.remove(mapped.key());
                    }
                    let terminal_focused = s
                        .focused
                        .and_then(|id| s.panes.get(&id))
                        .is_some_and(|p| p.view.focus_handle(cx).is_focused(w));
                    if let Some(action) = s
                        .settings
                        .keyboard_shortcuts
                        .resolve(&mapped.unparse(), terminal_focused)
                        && s.handle_shortcut(action, e.is_held, w, cx)
                    {
                        s.shortcut_keys_down.insert(mapped.key().to_owned());
                        cx.stop_propagation();
                        return;
                    }
                }
                if s.confirm.is_none()
                    && s.menu.is_none()
                    && !k.modifiers.modified()
                    && s.host_group_key(&k.key, w, cx)
                {
                    cx.stop_propagation();
                    return;
                }
                if k.key == "enter"
                    && s.confirm.is_none()
                    && s.menu.is_none()
                    && s.drawer.as_ref().is_some_and(|f| {
                        matches!(
                            f.kind,
                            FormKind::Group(_)
                                | FormKind::Rename(_)
                                | FormKind::RenameTabGroup(_)
                                | FormKind::RenameWorkspace(_)
                        )
                    })
                {
                    s.save_form(w, cx);
                    cx.stop_propagation();
                    return;
                }
                if s.picker_key(&k.key, w, cx) {
                    cx.stop_propagation();
                    return;
                }
                if k.modifiers.control
                    && !k.modifiers.alt
                    && !k.modifiers.platform
                    && k.key == "tab"
                    && s.drawer.is_none()
                    && s.confirm.is_none()
                {
                    s.cycle_tab(k.modifiers.shift, w, cx);
                    cx.stop_propagation();
                    return;
                }
                if matches!(s.page, Page::Hosts | Page::NewTab)
                    && !s.host_selection.is_empty()
                    && s.menu.is_none()
                    && s.confirm.is_none()
                    && s.drawer.is_none()
                    && !k.modifiers.alt
                    && !k.modifiers.platform
                    && (k.key == "enter" || k.key == "escape")
                {
                    cx.stop_propagation();
                    if k.key == "enter" {
                        s.open_selected_hosts(w, cx);
                    } else {
                        s.host_selection.clear();
                        cx.notify();
                    }
                } else if k.key == "escape"
                    && (s.menu.is_some()
                        || s.confirm.is_some()
                        || s.drawer.is_some()
                        || (s.page == Page::Monitor
                            && !s
                                .monitor_active_terminal
                                .and_then(|id| s.panes.get(&id))
                                .is_some_and(|p| p.view.focus_handle(cx).is_focused(w))
                            && (s.monitor_reason.is_some()
                                || s.monitor_detail.is_some_and(|(_, n, _)| n.is_some())))
                        || s.drag_source.is_some())
                {
                    cx.stop_propagation();
                    if s.menu.is_none()
                        && s.confirm.is_none()
                        && s.drawer.is_none()
                        && s.page == Page::Monitor
                    {
                        s.close_monitor_overlay(cx);
                    }
                    if s.menu.take().is_some() || s.confirm.take().is_some() {
                        cx.notify();
                        return;
                    }
                    if let Some(form) = s.drawer.as_mut().filter(|f| f.credentials_expanded) {
                        form.credentials_expanded = false;
                    } else if s.drawer.is_some() {
                        s.close_form(w, cx);
                    }
                    s.clear_drag();
                    cx.notify();
                } else if k.modifiers == Modifiers::control() && k.key == "t" {
                    s.open_new_tab(w, cx);
                    cx.stop_propagation();
                } else if k.modifiers == Modifiers::control() && k.key == "s" && s.drawer.is_none()
                {
                    if let Page::Terminal(id) = s.page {
                        let r = s.save_workspace(id);
                        s.notify_error(r, cx);
                        cx.stop_propagation();
                    }
                }
            }))
            .capture_key_up(cx.listener(|s, e: &KeyUpEvent, _, cx| {
                if !s.shortcut_keys_down.is_empty() {
                    let mapped = KeybindingKeystroke::new_with_mapper(
                        e.keystroke.clone(),
                        false,
                        cx.keyboard_mapper().as_ref(),
                    );
                    if s.shortcut_keys_down.remove(mapped.key()) {
                        cx.stop_propagation();
                    }
                }
            }))
            .child(self.top_bar(w, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .child(self.sidebar_view(w, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .relative()
                            .flex()
                            .flex_col()
                            .when(!self.settings_open(), |d| d.child(page))
                            .when(self.settings_open(), |d| d.child(self.drawer_view(w, cx))),
                    ),
            )
            .when(!self.settings_open(), |d| {
                d.children(self.connection_details(w, cx))
            })
            .children(self.shortcut_modal(cx))
            .when(!self.settings_open() && self.drawer.is_some(), |d| {
                d.child(self.drawer_view(w, cx))
            })
            .when(!self.load_error.is_empty(), |d| {
                d.child(self.notice("Saved data could not be loaded", self.load_error.clone()))
            })
            .when(!self.error.is_empty(), |d| {
                d.child(
                    self.notice("Action could not be completed", self.error.clone())
                        .child(
                            self.close("dismiss-error")
                                .on_click(cx.listener(|s, _, _, cx| {
                                    s.error.clear();
                                    cx.notify();
                                })),
                        ),
                )
            })
            .when_some(self.drag_source.as_ref(), |d, drag| {
                let hint = if let Some(id) = self.tab_join_target {
                    format!(
                        "Join {}",
                        self.tabs
                            .iter()
                            .find(|t| t.id == id)
                            .map(|t| t.name.as_str())
                            .unwrap_or("tab")
                    )
                } else if self.tab_drop_target.is_some() {
                    if drag.pane.is_some() {
                        "Detach to a new tab".into()
                    } else {
                        "Move tab here".into()
                    }
                } else if let Some((_, _, side)) = self.drop_target {
                    format!(
                        "Split {}",
                        match side {
                            Side::Left => "left",
                            Side::Right => "right",
                            Side::Top => "above",
                            Side::Bottom => "below",
                        }
                    )
                } else if drag.pane.is_some() {
                    "Pane edge to split · Tab edge to detach · Tab center to join".into()
                } else {
                    "Tab edge to reorder · Sidebar group to move".into()
                };
                d.child(
                    div()
                        .absolute()
                        .top(px(40.))
                        .left(px(self.sidebar_width() + 12.))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(self.c(self.col().card))
                        .text_size(px(12.))
                        .child(hint),
                )
            })
            .when_some(self.toast.as_ref(), |d, (_, msg, icon)| {
                d.child(
                    div()
                        .absolute()
                        .bottom(px(24.))
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(
                            div()
                                .max_w(relative(0.78))
                                .px(px(19.))
                                .py_3()
                                .rounded(px(10.))
                                .border_1()
                                .border_color(self.c(self.col().border_strong))
                                .bg(self.popup_fill())
                                .shadow_md()
                                .text_size(px(14.))
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    Icon::new(icon.clone())
                                        .size(px(16.))
                                        .text_color(self.c(self.col().blue)),
                                )
                                .child(div().min_w_0().child(msg.clone())),
                        ),
                )
            })
            .child(self.tab_picker_view(w, cx))
            .child(self.menu_view(w, cx))
            .child(self.confirm_view(cx))
            .child(self.palette_view(cx))
            .when(self.show_close_progress && self.confirm.is_none(), |d| {
                d.when_some(self.closing.last(), |d, (plan, _)| {
                    d.child(self.pending_close_view(plan, cx))
                })
            })
    }
}
