use gpui::{
    Font, FontFallbacks, Pixels, SharedString, TextRun, TextSystem, WindowTextSystem, WrappedLine,
    font,
};
use std::{
    borrow::Cow,
    sync::{LazyLock, OnceLock},
};

const SYMBOLS: &[u8] = include_bytes!("../../../assets/fonts/SymbolsNerdFontMono-Regular.ttf");
const SYMBOL_FAMILY: &str = "Symbols Nerd Font Mono";

pub(crate) fn register(system: &TextSystem) {
    system
        .add_fonts(vec![
            Cow::Borrowed(include_bytes!(
                "../../../assets/fonts/JetBrainsMono-Regular.ttf"
            )),
            Cow::Borrowed(include_bytes!(
                "../../../assets/fonts/JetBrainsMono-Bold.ttf"
            )),
            Cow::Borrowed(include_bytes!(
                "../../../assets/fonts/JetBrainsMono-Italic.ttf"
            )),
            Cow::Borrowed(include_bytes!(
                "../../../assets/fonts/JetBrainsMono-BoldItalic.ttf"
            )),
            Cow::Borrowed(include_bytes!("../../../assets/fonts/Roboto-Regular.ttf")),
            Cow::Borrowed(include_bytes!("../../../assets/fonts/Roboto-Medium.ttf")),
            Cow::Borrowed(include_bytes!("../../../assets/fonts/Roboto-Bold.ttf")),
            Cow::Borrowed(SYMBOLS),
        ])
        .expect("Bundled terminal fonts");
}

pub(crate) fn text_font(system: &TextSystem) -> Font {
    static FAMILY: OnceLock<&str> = OnceLock::new();
    let family = FAMILY.get_or_init(|| {
        let available = system.all_font_names();
        [
            "JetBrainsMono Nerd Font Mono",
            "JetBrainsMono NFM",
            "JetBrainsMonoNL Nerd Font Mono",
            "JetBrainsMonoNL NFM",
        ]
        .into_iter()
        .find(|name| {
            available
                .iter()
                .any(|family| family.eq_ignore_ascii_case(name))
        })
        .unwrap_or("JetBrains Mono")
    });
    let mut face = font(*family);
    face.fallbacks = Some(FontFallbacks::from_fonts(vec![
        SYMBOL_FAMILY.into(),
        "Microsoft YaHei UI".into(),
    ]));
    face
}

pub(crate) fn for_cell(base: &Font, text: &str) -> Font {
    static COVERAGE: LazyLock<ttf_parser::Face<'static>> =
        LazyLock::new(|| ttf_parser::Face::parse(SYMBOLS, 0).expect("Bundled Nerd Font"));
    let mut face = base.clone();
    // Prefer the bundled icon even if the primary font defines its own
    // glyph at the same private-use code point.
    if let Some(
        ch @ ('\u{e000}'..='\u{f8ff}' | '\u{f0000}'..='\u{ffffd}' | '\u{100000}'..='\u{10fffd}'),
    ) = text.chars().next()
        && COVERAGE.glyph_index(ch).is_some()
    {
        face.family = SYMBOL_FAMILY.into();
    }
    face
}

/// GPUI 0.2.2's single-line shaper coalesces equal decorations across font
/// changes. The unwrapped text shaper also compares font IDs.
pub(crate) fn shape_row(
    system: &WindowTextSystem,
    text: SharedString,
    size: Pixels,
    runs: &[TextRun],
) -> Option<WrappedLine> {
    system.shape_text(text, size, runs, None, None).ok()?.pop()
}
