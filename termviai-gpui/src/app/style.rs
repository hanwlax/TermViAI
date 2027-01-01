//! Shared window-local surfaces. Tint the fill, never the text or child views.
use super::*;
use termviai_gpui::terminal_keys::{ROWS, Shortcut, display_keys};

pub(super) const BAR: f32 = 48.;
pub(super) const SIDEBAR: f32 = 212.;
pub(super) const DIALOG_RADIUS: f32 = 16.;

fn gradient(angle: f32, start: Hsla, end: Hsla) -> Background {
    linear_gradient(
        angle,
        linear_color_stop(start, 0.),
        linear_color_stop(end, 1.),
    )
}

impl AppView {
    pub(super) fn glass(&self) -> Background {
        let fg = self.c(self.col().text);
        gradient(180., fg.opacity(0.075), fg.opacity(0.035))
    }

    pub(super) fn titlebar_fill(&self) -> Background {
        let base = self.c(self.col().top);
        linear_gradient(
            100.,
            linear_color_stop(base.blend(self.c(self.col().accent).opacity(0.09)), 0.),
            linear_color_stop(base, 0.65),
        )
    }

    // GPUI gradients have two stops. Meet at the neutral rail colour to
    // keep the tools and the middle of a long group list low contrast.
    pub(super) fn rail_fill(&self) -> Div {
        let base = self.c(self.col().side);
        let tint = self.c(self.col().accent);
        div()
            .absolute()
            .inset_0()
            .child(div().w_full().h(relative(0.42)).bg(gradient(
                180.,
                base.blend(tint.opacity(0.065)),
                base,
            )))
            .child(div().w_full().h(relative(0.58)).bg(gradient(
                180.,
                base,
                base.blend(tint.opacity(0.03)),
            )))
    }

    pub(super) fn selection(&self) -> Background {
        let (start, end) = if self.theme == Theme::Light {
            (0.12, 0.065)
        } else {
            (0.18, 0.085)
        };
        let tint = self.c(self.col().accent);
        gradient(105., tint.opacity(start), tint.opacity(end))
    }

    pub(super) fn popup_fill(&self) -> Background {
        let base = self.c(self.col().elevated);
        gradient(
            135.,
            base.blend(self.c(self.col().accent).opacity(0.06))
                .opacity(0.96),
            base.opacity(0.96),
        )
    }

    pub(super) fn section_title(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(16.))
            .line_height(px(24.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(text.into())
    }

    pub(super) fn dialog_title(&self, text: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(19.))
            .line_height(px(26.))
            .font_weight(FontWeight::MEDIUM)
            .child(text.into())
    }

    pub(super) fn keycap(&self, text: impl Into<SharedString>) -> Div {
        div()
            .flex()
            .items_center()
            .justify_center()
            .h(px(26.))
            .min_w(px(25.))
            .px(px(7.))
            .rounded(px(6.))
            .border_1()
            .border_color(self.c(self.col().text).opacity(0.15))
            .bg(self.glass())
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(self.c(self.col().text))
            .whitespace_nowrap()
            .child(text.into())
    }

    pub(super) fn palette_hint(&self) -> Option<Div> {
        let slot = ROWS
            .iter()
            .flat_map(|r| r.slots)
            .find(|s| s.action == Shortcut::CommandPalette)?;
        let keys = display_keys(self.settings.keyboard_shortcuts.binding(slot))
            .join(" ")
            .replace("Shift", "⇧");
        Some(
            self.keycap(keys)
                .min_w_0()
                .overflow_hidden()
                .px(px(3.))
                .h(px(22.))
                .text_color(self.theme.secondary()),
        )
    }
}
