use super::*;
use gpui_component::tooltip::Tooltip;

#[derive(Clone)]
pub(super) struct PanelResize;
impl Render for PanelResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}
impl AppView {
    pub(super) fn quick_terminal_button(&self, id: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let host = self.monitor.entries[id].host.clone();
        self.icon(("monitor-terminal", id), IconName::SquareTerminal)
            .on_mouse_down(MouseButton::Left, preserve_input_focus)
            .tooltip(|w, cx| Tooltip::new("Open quick terminal").build(w, cx))
            .on_click(cx.listener(move |s, _, w, cx| {
                cx.stop_propagation();
                s.open_monitor_terminal(host.clone(), w, cx);
            }))
    }
    pub(super) fn open_monitor_terminal(
        &mut self,
        host: Host,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reload_host_store(w, cx);
        let Some(host) = self.store.current_host(&host).cloned() else {
            self.fail("This monitored host was removed. Choose a current host.");
            cx.notify();
            return;
        };
        let existing = self.monitor_terminals.iter().copied().find(|id| {
            !self.panes[id].config_changed
                && self.panes[id]
                    .host
                    .as_ref()
                    .is_some_and(|h| monitor::same_host(h, &host))
        });
        if let Some(id) = existing {
            self.reconnect_pane(id, w, cx);
        }
        let id = existing.unwrap_or_else(|| {
            let id = self.spawn_pane(Some(host), w, cx);
            self.monitor_terminals.push(id);
            id
        });
        self.select_monitor_terminal(id, w, cx);
    }
    fn select_monitor_terminal(&mut self, id: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.monitor_active_terminal = Some(id);
        self.focused = Some(id);
        self.panes[&id].view.focus_handle(cx).focus(w);
        cx.notify();
    }
    fn unlink_monitor_terminal(&mut self, id: usize) {
        self.monitor_terminals.retain(|v| *v != id);
        if self.monitor_active_terminal == Some(id) {
            self.monitor_active_terminal = self.monitor_terminals.last().copied();
        }
    }
    pub(super) fn remove_monitor_terminal(
        &mut self,
        id: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unlink_monitor_terminal(id);
        self.panes.remove(&id);
        if let Some(next) = self.monitor_active_terminal {
            self.select_monitor_terminal(next, w, cx);
        } else {
            self.focused = None;
            self.focus.focus(w);
        }
        cx.notify();
    }
    pub(super) fn promote_monitor_terminal(
        &mut self,
        id: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unlink_monitor_terminal(id);
        self.focused = Some(id);
        self.open_panes_tab(vec![id], cx);
        self.panes[&id].view.focus_handle(cx).focus(w);
        self.show_toast("Moved to tab", cx);
    }
    fn monitor_close(
        &self,
        element: impl Into<ElementId>,
        id: usize,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.close(element)
            .on_mouse_down(MouseButton::Left, preserve_input_focus)
            .on_click(cx.listener(move |s, _, w, cx| {
                cx.stop_propagation();
                s.request_close(Scope::Pane(id), w, cx);
            }))
    }
    pub(super) fn monitor_panel(&self, id: usize, cx: &mut Context<Self>) -> Div {
        let pane = &self.panes[&id];
        let tabs = div()
            .id("monitor-panel-tabs")
            .flex_1()
            .min_w_0()
            .flex()
            .overflow_x_scroll()
            .children(self.monitor_terminals.iter().copied().map(|pid| {
                let p = &self.panes[&pid];
                div()
                    .id(("quick-session", pid))
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .pl(px(2.))
                    .pr_2()
                    .gap(px(10.))
                    .cursor_pointer()
                    .when(id == pid, |d| d.bg(self.c(self.col().soft)))
                    .on_mouse_down(MouseButton::Left, preserve_input_focus)
                    .child(
                        Icon::new(IconName::SquareTerminal)
                            .size(px(16.))
                            .text_color(self.c(self.status_color(p.session.status()))),
                    )
                    .child(self.pane_label(pid))
                    .child(self.monitor_close(("close-quick-session", pid), pid, cx))
                    .on_click(cx.listener(move |s, _, w, cx| s.select_monitor_terminal(pid, w, cx)))
            }));
        let header = div()
            .relative()
            .flex()
            .pl_2()
            .pr(px(6.))
            .gap_2()
            .h(px(36.))
            .flex_shrink_0()
            .items_center()
            .bg(self.c(self.col().side))
            .border_b_1()
            .border_color(self.c(self.col().line))
            .child(tabs)
            .child(pane.notices.clone())
            .child(
                self.button("promote-quick-session", "Open as Tab")
                    .h(px(30.))
                    .px(px(10.))
                    .text_size(px(12.))
                    .on_mouse_down(MouseButton::Left, preserve_input_focus)
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.promote_monitor_terminal(id, w, cx)),
                    ),
            )
            .child(
                self.monitor_close("close-monitor-panel", id, cx)
                    .size(px(28.)),
            );
        let has_terminal = pane.session.online()
            || pane.session.state.lock().unwrap().bytes > 0
            || pane.session.auth.phase() == Phase::Connected;
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .h(relative(self.monitor_terminal_ratio))
            .mb(px(10.))
            .bg(self.c(self.col().terminal))
            .border_1()
            .border_color(self.c(self.col().border_strong))
            .rounded(px(12.))
            .overflow_hidden()
            .flex_shrink_0()
            .child(header)
            .child(
                div()
                    .id("resize-monitor-panel")
                    .absolute()
                    .top_0()
                    .left_0()
                    .h(px(5.))
                    .w_full()
                    .flex_shrink_0()
                    .cursor(CursorStyle::ResizeUpDown)
                    .hover(|d| d.bg(self.c(self.col().accent)))
                    .on_drag(PanelResize, |_, _, _, cx| cx.new(|_| PanelResize)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .bg(self.c(self.col().terminal))
                    .when(has_terminal, |d| {
                        d.px(px(14.)).py(px(12.)).child(pane.view.clone())
                    })
                    .when(!has_terminal, |d| d.child(self.auth_view(id, cx))),
            )
    }
}
