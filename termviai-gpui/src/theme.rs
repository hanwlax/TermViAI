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
            Self::Ink => "Ink",
            Self::Navy => "Navy",
            Self::Light => "Light",
        }
    }
    pub fn colors(self) -> &'static Colors {
        match self {
            Self::Ink => &Colors {
                bg: "#11141b",
                top: "#171a23",
                side: "#171a23",
                card: "#1b1f2a",
                hover: "#282e3c",
                elevated: "#202531",
                field: "#0d1017",
                code_bg: "#0d1017",
                terminal: "#0d1017",
                line: "#2c3240",
                border_strong: "#414959",
                text: "#eff2fa",
                muted: "#96a2b8",
                accent: "#b6a7ff",
                soft: "#302b4a",
                cta_bg: "#b6a7ff",
                cta_text: "#211743",
                danger_text: "#ff949c",
                danger_bg: "#bb354c",
                green: "#65dbb1",
                amber: "#ffca7c",
                red: "#ff949c",
                blue: "#86c5ff",
                purple: "#b6a7ff",
                icon_hover: "#282e3c",
                input_selection: "#302b4a",
                cta_hover: "#a99aee",
                cta_pressed: "#9e90e1",
                danger_hover: "#a83044",
                danger_border: "#bb354c",
            },
            Self::Navy => &Colors {
                bg: "#0c1828",
                top: "#102033",
                side: "#102033",
                card: "#15283e",
                hover: "#213b55",
                elevated: "#1b3049",
                field: "#091420",
                code_bg: "#091420",
                terminal: "#091420",
                line: "#283e55",
                border_strong: "#405d79",
                text: "#edf5ff",
                muted: "#99b1cc",
                accent: "#84ccff",
                soft: "#1b3a58",
                cta_bg: "#84ccff",
                cta_text: "#09253e",
                danger_text: "#ff989a",
                danger_bg: "#bb354c",
                green: "#69e5b6",
                amber: "#ffce88",
                red: "#ff989a",
                blue: "#b4b5ff",
                purple: "#84ccff",
                icon_hover: "#213b55",
                input_selection: "#1b3a58",
                cta_hover: "#79bdee",
                cta_pressed: "#70b1e0",
                danger_hover: "#a83044",
                danger_border: "#bb354c",
            },
            Self::Light => &Colors {
                bg: "#fafbfe",
                top: "#eff2f8",
                side: "#eff2f8",
                card: "#ffffff",
                hover: "#e8edf6",
                elevated: "#ffffff",
                field: "#ffffff",
                code_bg: "#ffffff",
                terminal: "#ffffff",
                line: "#d9deea",
                border_strong: "#b2bdd1",
                text: "#161e32",
                muted: "#586680",
                accent: "#6045bf",
                soft: "#e9e5ff",
                cta_bg: "#6147c7",
                cta_text: "#ffffff",
                danger_text: "#b32643",
                danger_bg: "#bb2948",
                green: "#087254",
                amber: "#8d5104",
                red: "#b32643",
                blue: "#215ca5",
                purple: "#6045bf",
                icon_hover: "#e8edf6",
                input_selection: "#e9e5ff",
                cta_hover: "#6f58cc",
                cta_pressed: "#7a64d0",
                danger_hover: "#a82541",
                danger_border: "#bb2948",
            },
        }
    }

    pub fn secondary(self) -> gpui::Hsla {
        Colors::color(match self {
            Self::Ink => "#b1bbcd",
            Self::Navy => "#b8cbe1",
            Self::Light => "#43506a",
        })
    }
    pub fn aqua(self) -> gpui::Hsla {
        Colors::color(match self {
            Self::Ink => "#63d5dc",
            Self::Navy => "#6ce4e4",
            Self::Light => "#096972",
        })
    }
    pub fn scrim(self) -> gpui::Hsla {
        Colors::color(if self == Self::Light {
            "#15203861"
        } else {
            "#0306119c"
        })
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
                p.cursor_bg = rgb(c.accent);
                p.cursor_fg = rgb(c.cta_text);
                p.cursor_border = rgb(c.accent);
                p.selection_bg = rgb(c.input_selection);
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
    pub fn warning_fill(&self) -> gpui::Hsla {
        Self::color(self.danger_text).opacity(0.09)
    }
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
            let white = luminance(gpui::rgb(0xffffff));
            for fill in [c.danger_bg, c.danger_hover] {
                assert!((white + 0.05) / (luminance(rgb(fill)) + 0.05) >= 4.5);
            }
            for (text, rest) in [
                (c.muted, c.field),
                (c.text, c.card),
                (c.danger_text, c.card),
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
