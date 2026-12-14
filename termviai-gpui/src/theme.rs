//! Window-local appearance. Preview never rewrites preferences or terminal content.
use serde::{Deserialize, Serialize};
use wezterm_term::color::ColorPalette;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    Navy = 1,
    Light = 2,
    #[default]
    #[serde(other)]
    Ink = 0,
}

pub struct Colors {
    pub bg: &'static str,
    pub top: &'static str,
    pub side: &'static str,
    pub card: &'static str,
    pub hover: &'static str,
    pub elevated: &'static str,
    pub field: &'static str,
    pub code_bg: &'static str,
    pub terminal: &'static str,
    pub line: &'static str,
    pub border_strong: &'static str,
    pub text: &'static str,
    pub muted: &'static str,
    pub accent: &'static str,
    pub soft: &'static str,
    pub cta_bg: &'static str,
    pub cta_hover: &'static str,
    pub cta_pressed: &'static str,
    pub cta_text: &'static str,
    pub danger_text: &'static str,
    pub danger_bg: &'static str,
    pub danger_hover: &'static str,
    pub danger_border: &'static str,
    pub green: &'static str,
    pub amber: &'static str,
    pub red: &'static str,
    pub blue: &'static str,
    pub purple: &'static str,
    pub icon_hover: &'static str,
    pub input_selection: &'static str,
}

impl Theme {
    pub const ALL: [Self; 3] = [Self::Ink, Self::Navy, Self::Light];
    pub fn label(self) -> &'static str {
        match self {
            Self::Ink => "曜石 · 电光冰蓝",
            Self::Navy => "深海 · 极光冰蓝",
            Self::Light => "瓷白 · 鸢尾紫",
        }
    }
    pub fn colors(self) -> &'static Colors {
        match self {
            Self::Ink => &Colors {
                bg: "#0d0f14",
                top: "#0d0f14",
                side: "#11131a",
                card: "#161922",
                hover: "#1c202b",
                elevated: "#191d27",
                field: "#0f1117",
                code_bg: "#090b10",
                terminal: "#0f1117",
                line: "#ffffff12",
                border_strong: "#ffffff21",
                text: "#edf0f7",
                muted: "#7f879a",
                accent: "#5e9eff",
                soft: "#5e9eff1f",
                cta_bg: "#f3f5f9",
                cta_hover: "#ffffff",
                cta_pressed: "#dce1eb",
                cta_text: "#0d0f14",
                danger_text: "#f87171",
                danger_bg: "#f871711a",
                danger_hover: "#f871712e",
                danger_border: "#f8717147",
                green: "#34d399",
                amber: "#f59e0b",
                red: "#f87171",
                blue: "#7cb3ff",
                purple: "#a78bfa",
                icon_hover: "#ffffff14",
                input_selection: "#5e9eff47",
            },
            Self::Navy => &Colors {
                bg: "#08111c",
                top: "#08111c",
                side: "#0c1726",
                card: "#112033",
                hover: "#182b42",
                elevated: "#14253a",
                field: "#091320",
                code_bg: "#060d17",
                terminal: "#08111b",
                line: "#8cc2ff1a",
                border_strong: "#8cc2ff2e",
                text: "#eef6ff",
                muted: "#839cb8",
                accent: "#6ab0ff",
                soft: "#6ab0ff22",
                cta_bg: "#e8f3ff",
                cta_hover: "#ffffff",
                cta_pressed: "#cde2fa",
                cta_text: "#08111c",
                danger_text: "#ff8594",
                danger_bg: "#ff85941c",
                danger_hover: "#ff859430",
                danger_border: "#ff85944a",
                green: "#4ce0b3",
                amber: "#f6b73c",
                red: "#ff8594",
                blue: "#7ec2ff",
                purple: "#b79eff",
                icon_hover: "#8cc2ff1f",
                input_selection: "#6ab0ff4d",
            },
            Self::Light => &Colors {
                bg: "#f5f6f9",
                top: "#f5f6f9",
                side: "#eceff4",
                card: "#ffffff",
                hover: "#eef1f6",
                elevated: "#ffffff",
                field: "#f9fafc",
                code_bg: "#f1f3f8",
                terminal: "#ffffff",
                line: "#0f172a14",
                border_strong: "#0f172a24",
                text: "#151b26",
                muted: "#5d677a",
                accent: "#6d4aff",
                soft: "#6d4aff16",
                cta_bg: "#181d29",
                cta_hover: "#272e40",
                cta_pressed: "#0f131c",
                cta_text: "#ffffff",
                danger_text: "#bf2640",
                danger_bg: "#c8284312",
                danger_hover: "#c8284322",
                danger_border: "#c8284340",
                green: "#158057",
                amber: "#b86b00",
                red: "#c82843",
                blue: "#2563eb",
                purple: "#6d4aff",
                icon_hover: "#0f172a10",
                input_selection: "#6d4aff33",
            },
        }
    }

    /// Existing chrome colors are semantic keys; translate all surfaces at paint time.
    pub fn resolve(self, color: &str) -> &str {
        let c = self.colors();
        match color {
            "#1c1d2b" => c.bg,
            "#171823" => c.top,
            "#232435" => c.side,
            "#292a3c" | "#2c2d41" => c.card,
            "#37394f" => c.field,
            "#52546e" | "#414256" => c.hover,
            "#5a5c76" => c.icon_hover,
            "#353648" | "#36374a" | "#38394c" | "#3b3e52" | "#45445c" => c.line,
            "#f1f2fa" | "#f1efff" => c.text,
            "#9ca2ba" | "#b4b8cd" | "#b5b8cc" | "#b8bdd2" | "#53566c" => c.muted,
            "#aaa7cb" | "#8d86d7" | "#a6a0ff" => c.accent,
            "#474159" | "#575078" | "#34314f" | "#302d47" | "#514b73" | "#4a436c" => c.soft,
            "#b5a2d8" => c.accent,
            "#b8b2ff" | "#7568df" => c.purple,
            "#89b4fa" => c.blue,
            "#59b79e" => c.green,
            "#285d53" => {
                if self == Self::Light {
                    "#dff3e8"
                } else {
                    "#163b30"
                }
            }
            "#ed8193" | "#b84e64" | "#b65370" | "#f5a6b8" => c.red,
            "#59333f" | "#3b2b3c" => c.danger_bg,
            "#ad4f60" => c.danger_border,
            "#fff2f3" => "#ffffff",
            "#080911" | "#090a12" | "#12131e" => c.code_bg,
            "#343648" | "#414357" | "#45485e" => c.hover,
            _ => color,
        }
    }

    pub fn terminal_palette(self) -> ColorPalette {
        static PALETTES: std::sync::OnceLock<[ColorPalette; 3]> = std::sync::OnceLock::new();
        PALETTES.get_or_init(|| {
            Self::ALL.map(|theme| {
                let c = theme.colors();
                let rgb = |s: &str| {
                    let color: gpui::Rgba = Colors::color(s).into();
                    wezterm_term::color::SrgbaTuple(color.r, color.g, color.b, color.a)
                };
                let mut p = ColorPalette::default();
                p.background = rgb(c.terminal);
                p.foreground = rgb(c.text);
                p.cursor_bg = rgb(c.text);
                p.cursor_fg = rgb(c.terminal);
                p.cursor_border = rgb(c.accent);
                p.selection_bg =
                    rgb(c.terminal).interpolate(rgb(c.accent), rgb(c.input_selection).3 as f64);
                p.selection_fg = rgb(c.text);
                p.scrollbar_thumb = rgb(c.muted);
                p.split = rgb(c.line);
                let ansi = match theme {
                    Self::Ink => [
                        "#1c2029", c.red, c.green, c.amber, c.blue, c.purple, "#67d4dc", "#c8cfd9",
                        "#5e6678", "#fca5a5", "#6ee7b7", "#fcd34d", "#a5ccff", "#c4b5fd",
                        "#99e9f0", "#ffffff",
                    ],
                    Self::Navy => [
                        "#111f30", c.red, c.green, c.amber, c.blue, c.purple, "#69dce3", "#c6d8ec",
                        "#566a82", "#ffabb4", "#84f0ce", "#f9d478", "#add4ff", "#d0bafa",
                        "#a0eef2", "#ffffff",
                    ],
                    Self::Light => [
                        "#303744", c.red, c.green, c.amber, c.blue, c.purple, "#197078", "#596375",
                        "#8a93a5", "#a62039", "#146044", "#755100", "#1d5390", "#6040ad",
                        "#145d65", "#1b2230",
                    ],
                };
                for (index, value) in ansi.iter().enumerate() {
                    p.colors.0[index] = rgb(value);
                }
                p
            })
        })[self as usize]
            .clone()
    }
}

impl Colors {
    pub fn color(value: &str) -> gpui::Hsla {
        let hex = value.trim_start_matches('#');
        let value = u32::from_str_radix(hex, 16).expect("invalid theme color");
        match hex.len() {
            6 => gpui::rgb(value).into(),
            8 => gpui::rgba(value).into(),
            _ => panic!("expected RRGGBB or RRGGBBAA"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_chain_text_contrasts_with_the_drawer_at_rest_and_on_hover() {
        fn luminance(color: gpui::Rgba) -> f32 {
            let linear = |v: f32| {
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
        }
        for theme in Theme::ALL {
            let c = theme.colors();
            let rgb = |s: &str| Colors::color(s).to_rgb();
            for (text, rest) in [
                (c.muted, c.field),
                (c.text, c.card),
                (c.danger_text, c.danger_bg),
            ] {
                for background in [rest, c.hover] {
                    let a = luminance(rgb(text));
                    let b = luminance(rgb(c.side).blend(rgb(background)));
                    let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                    assert!(
                        ratio >= 4.5,
                        "{theme:?}: {text} on {background} gives {ratio}:1"
                    );
                }
            }
        }
    }
}
