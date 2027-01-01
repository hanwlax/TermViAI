//! Shared empty and error states. All surfaces use the active TermViAI palette.
use super::*;
impl AppView {
    pub(super) fn interval_button(&self) -> Stateful<Div> {
        self.button(
            "monitor-interval",
            format!("Every {}s", self.monitor.interval),
        )
        .flex_row_reverse()
        .child(
            Icon::new(IconName::Info)
                .path("termviai/clock.svg")
                .size(px(16.)),
        )
    }

    pub(super) fn state_icon(&self, icon: IconName, error: bool) -> Div {
        let path = match icon {
            IconName::SquareTerminal => Some("termviai/server.svg"),
            IconName::File => Some("termviai/key.svg"),
            IconName::GalleryVerticalEnd => Some("termviai/layers.svg"),
            IconName::Globe => Some("termviai/waypoints.svg"),
            IconName::CircleCheck => Some("termviai/shield.svg"),
            IconName::ChartPie => Some("termviai/pulse.svg"),
            IconName::Replace => Some("termviai/link-off.svg"),
            IconName::ExternalLink => Some("termviai/wifi-off.svg"),
            _ => None,
        };
        let color = self.c(if error {
            self.col().red
        } else {
            self.col().accent
        });
        let size = if matches!(icon, IconName::ChartPie | IconName::Globe) {
            19.
        } else {
            21.
        };
        let glyph = if let Some(path) = path {
            svg()
                .path(path)
                .size(px(size))
                .text_color(color)
                .into_any_element()
        } else {
            Icon::new(icon)
                .size(px(size))
                .text_color(color)
                .into_any_element()
        };
        div()
            .size(px(40.))
            .flex_shrink_0()
            .rounded_lg()
            .bg(self.c(self.col().soft))
            .when(error, |d| {
                d.bg(self.col().warning_fill())
                    .border_1()
                    .border_color(self.c(self.col().danger_border))
            })
            .flex()
            .items_center()
            .justify_center()
            .child(glyph)
    }
    pub(super) fn empty_state(
        &self,
        icon: IconName,
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
    ) -> Div {
        div()
            .w_full()
            .flex_shrink_0()
            .py_8()
            .min_h(px(300.))
            .justify_center()
            .flex()
            .flex_col()
            .items_center()
            .gap_2()
            .child(
                self.state_icon(icon, false)
                    .size(px(54.))
                    .rounded(px(16.))
                    .mb(px(10.)),
            )
            .child(
                div()
                    .text_size(px(16.))
                    .line_height(px(24.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_center()
                    .child(title.into()),
            )
            .child(
                self.muted(description)
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(self.theme.secondary())
                    .max_w(px(440.))
                    .text_center(),
            )
    }
    pub(super) fn compact_state(&self, icon: IconName, title: &str, description: &str) -> Div {
        div()
            .w_full()
            .flex_shrink_0()
            .py_4()
            .border_b_1()
            .border_color(self.c(self.col().line))
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(self.state_icon(icon, false).size(px(34.)))
            .child(
                div()
                    .flex_1()
                    .min_w(px(120.))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(title.to_owned()),
                    )
                    .child(self.muted(description.to_owned())),
            )
    }
    pub(super) fn info_line(&self, text: impl Into<SharedString>, color: Hsla) -> Div {
        div()
            .py_3()
            .px(px(14.))
            .rounded(px(8.))
            .bg(color.opacity(0.09))
            .text_color(color)
            .flex()
            .items_start()
            .gap(px(10.))
            .child(
                Icon::new(
                    if color == self.c(self.col().red) || color == self.c(self.col().amber) {
                        IconName::TriangleAlert
                    } else {
                        IconName::Info
                    },
                )
                .size(px(18.))
                .flex_shrink_0(),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .child(text.into()),
            )
    }
    pub(super) fn notice(&self, title: &str, description: impl Into<SharedString>) -> Div {
        div()
            .w_full()
            .flex_shrink_0()
            .p_3()
            .rounded_lg()
            .bg(self.col().warning_fill())
            .border_1()
            .border_color(self.c(self.col().danger_border))
            .flex()
            .items_start()
            .gap_3()
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size(px(16.))
                    .text_color(self.c(self.col().red)),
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
                            .text_size(px(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(title.to_owned()),
                    )
                    .child(self.muted(description)),
            )
    }
    pub(super) fn action_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        icon: IconName,
    ) -> Stateful<Div> {
        self.primary_button(id, "")
            .gap_2()
            .child(
                match icon {
                    IconName::LayoutDashboard => Icon::new(icon).path("termviai/stack.svg"),
                    _ => Icon::new(icon),
                }
                .size(px(16.)),
            )
            .child(label.into())
    }

    pub(super) fn icon_label_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        icon: IconName,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .px(px(14.))
            .h(px(36.))
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .flex_shrink_0()
            .rounded_md()
            .bg(self.glass())
            .border_1()
            .border_color(self.c(self.col().text).opacity(0.15))
            .cursor_pointer()
            .child(
                match icon {
                    IconName::Undo2 => Icon::new(icon).path("termviai/reconnect.svg"),
                    IconName::Globe => Icon::new(icon).path("termviai/server.svg"),
                    _ => Icon::new(icon),
                }
                .size(px(16.)),
            )
            .child(label.into())
    }
}
