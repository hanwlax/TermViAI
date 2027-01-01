use super::*;
use gpui_component::{
    Icon, IconName,
    input::{Input as FindInput, InputEvent, InputState},
};

const MATCH_LIMIT: usize = 5000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hit {
    row: isize,
    start: usize,
    end: usize,
}

pub(super) struct FindState {
    input: Entity<InputState>,
    query: String,
    case_sensitive: bool,
    hits: Vec<Hit>,
    index: usize,
    revision: u64,
    scanned: Instant,
}

fn scan_row(
    line: &wezterm_term::Line,
    row: isize,
    needle: &str,
    case_sensitive: bool,
    hits: &mut Vec<Hit>,
    text: &mut String,
    columns: &mut Vec<(usize, usize, usize)>,
) {
    text.clear();
    columns.clear();
    for cell in line.visible_cells() {
        columns.push((
            text.len(),
            cell.cell_index(),
            cell.cell_index() + cell.width(),
        ));
        if case_sensitive {
            text.push_str(cell.str());
        } else {
            text.extend(cell.str().chars().flat_map(char::to_lowercase));
        }
    }
    for (offset, matched) in text.match_indices(needle) {
        let first = columns.partition_point(|(b, _, _)| *b <= offset) - 1;
        let last = columns.partition_point(|(b, _, _)| *b < offset + matched.len()) - 1;
        hits.push(Hit {
            row,
            start: columns[first].1,
            end: columns[last].2,
        });
        if hits.len() >= MATCH_LIMIT {
            break;
        }
    }
}
fn scan(screen: &wezterm_term::Screen, query: &str, case_sensitive: bool) -> Vec<Hit> {
    let mut hits = Vec::new();
    if query.is_empty() {
        return hits;
    }
    let needle = if case_sensitive {
        query.to_owned()
    } else {
        query.to_lowercase()
    };
    let mut text = String::new();
    let mut columns = Vec::new();
    let rows = screen.scrollback_rows();
    for first in (0..rows).step_by(128) {
        screen.with_phys_lines(first..(first + 128).min(rows), |lines| {
            for (i, line) in lines.iter().enumerate() {
                scan_row(
                    line,
                    screen.phys_to_stable_row_index(first + i),
                    &needle,
                    case_sensitive,
                    &mut hits,
                    &mut text,
                    &mut columns,
                );
                if hits.len() == MATCH_LIMIT {
                    break;
                }
            }
        });
        if hits.len() == MATCH_LIMIT {
            break;
        }
    }
    hits
}
impl TerminalView {
    #[cfg(all(feature = "ux-audit", target_os = "macos"))]
    pub(crate) fn fixture_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_find(w, cx);
        let f = self.find.as_mut().unwrap();
        f.input.update(cx, |i, cx| i.set_value("api", w, cx));
        f.query = "api".into();
        self.refresh_find(true);
    }
    pub(crate) fn open_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(f) = &self.find {
            f.input.focus_handle(cx).focus(w);
            return;
        }
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("Find in terminal"));
        cx.subscribe(&input, |s, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(f) = &mut s.find
            {
                let query = input.read(cx).value().to_string();
                if query != f.query {
                    f.query = query;
                    s.refresh_find(true);
                    cx.notify();
                }
            }
        })
        .detach();
        input.focus_handle(cx).focus(w);
        self.find = Some(FindState {
            input,
            query: String::new(),
            case_sensitive: false,
            hits: vec![],
            index: 0,
            revision: self.revision,
            scanned: Instant::now(),
        });
        cx.notify();
    }
    pub(crate) fn close_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.focus.focus(w);
        cx.notify();
    }
    pub(crate) fn find_focused(&self, w: &Window, cx: &App) -> bool {
        self.find
            .as_ref()
            .is_some_and(|f| f.input.focus_handle(cx).is_focused(w))
    }
    pub(crate) fn find_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.find_focused(w, cx) {
            return false;
        }
        if self
            .find
            .as_ref()
            .unwrap()
            .input
            .update(cx, |i, cx| i.marked_text_range(w, cx).is_some())
        {
            return false;
        }
        match e.keystroke.key.as_str() {
            "escape" => self.close_find(w, cx),
            "enter" => self.step_find(e.keystroke.modifiers.shift, cx),
            _ => return false,
        }
        true
    }
    fn center_hit(&mut self) {
        let Some(hit) = self.find.as_ref().and_then(|f| f.hits.get(f.index)) else {
            return;
        };
        let st = self.session.state.lock().unwrap();
        let screen = st.term.screen();
        let history = screen.phys_row(0);
        if let Some(phys) = screen.stable_row_to_phys(hit.row) {
            let first = phys.saturating_sub(screen.physical_rows / 2);
            self.target = history.saturating_sub(first) as f32;
            self.last_scroll = Instant::now();
        }
    }
    pub(super) fn poll_find(&mut self, revision: u64) -> bool {
        if self.find.as_ref().is_some_and(|f| {
            !f.query.is_empty()
                && f.revision != revision
                && f.scanned.elapsed() >= Duration::from_millis(150)
        }) {
            self.refresh_find(false);
            true
        } else {
            false
        }
    }
    fn refresh_find(&mut self, reset: bool) {
        let Some(f) = &mut self.find else { return };
        let old = f.hits.get(f.index).copied();
        {
            let st = self.session.state.lock().unwrap();
            f.revision = self.session.revision.load(Ordering::Acquire);
            f.hits = scan(st.term.screen(), &f.query, f.case_sensitive);
        }
        f.scanned = Instant::now();
        f.index = if reset {
            0
        } else {
            old.and_then(|h| f.hits.iter().position(|v| *v == h))
                .unwrap_or(f.index.min(f.hits.len().saturating_sub(1)))
        };
        if reset {
            self.center_hit();
        }
    }
    fn step_find(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(f) = &mut self.find else { return };
        if f.hits.is_empty() {
            return;
        }
        let n = f.hits.len();
        f.index = if back {
            (f.index + n - 1) % n
        } else {
            (f.index + 1) % n
        };
        self.center_hit();
        cx.notify();
    }
    pub(super) fn paint_hits(
        &self,
        row: isize,
        cols: usize,
        bounds: Bounds<Pixels>,
        y: Pixels,
        w: &mut Window,
    ) {
        let Some(f) = &self.find else { return };
        let start = f.hits.partition_point(|h| h.row < row);
        let colors = self.theme.colors();
        for (n, h) in f.hits[start..]
            .iter()
            .take_while(|h| h.row == row)
            .enumerate()
        {
            let end = h.end.min(cols);
            if h.start >= end {
                continue;
            }
            let color = if start + n == f.index {
                Colors::color(colors.amber).opacity(0.65)
            } else {
                Colors::color(colors.accent).opacity(0.24)
            };
            w.paint_quad(fill(
                Bounds::new(
                    point(bounds.left() + self.cell * h.start as f32, y),
                    size(self.cell * (end - h.start) as f32, self.line),
                ),
                color,
            ));
        }
    }
    pub(super) fn find_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(f) = &self.find else {
            return div().into_any_element();
        };
        let colors = self.theme.colors();
        let button = |id| {
            div()
                .id(id)
                .size(px(28.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_md()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                .hover(|d| d.bg(Colors::color(colors.hover)))
        };
        div()
            .id("terminal-find")
            .key_context("TermViAIFind")
            .occlude()
            .absolute()
            .top(px(-2.))
            .right(px(-2.))
            .max_w_full()
            .w(px(283.))
            .min_w_0()
            .h(px(52.))
            .px(px(6.))
            .gap_1()
            .flex()
            .items_center()
            .rounded(px(12.))
            .shadow_md()
            .bg(Colors::color(colors.elevated).opacity(0.96))
            .border_1()
            .border_color(Colors::color(colors.border_strong))
            .text_color(Colors::color(colors.text))
            .text_size(px(12.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(FindInput::new(&f.input).min_h(px(38.))),
            )
            .child(
                button("find-case")
                    .w(px(36.))
                    .h(px(30.))
                    .child("Aa")
                    .when(f.case_sensitive, |d| {
                        d.bg(Colors::color(colors.soft))
                            .text_color(Colors::color(colors.accent))
                    })
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(f) = &mut s.find {
                            f.case_sensitive = !f.case_sensitive;
                        }
                        s.refresh_find(true);
                        cx.notify();
                    })),
            )
            .child(div().child(format!(
                "{}/{}",
                if f.hits.is_empty() { 0 } else { f.index + 1 },
                f.hits.len()
            )))
            .children(
                [
                    (true, IconName::ChevronUp, "find-prev"),
                    (false, IconName::ChevronDown, "find-next"),
                ]
                .into_iter()
                .map(|(back, icon, id)| {
                    button(id)
                        .child(Icon::new(icon).size(px(16.)))
                        .on_click(cx.listener(move |s, _, _, cx| s.step_find(back, cx)))
                }),
            )
            .child(
                button("find-close")
                    .child(Icon::new(IconName::Close).size(px(16.)))
                    .on_click(cx.listener(|s, _, w, cx| s.close_find(w, cx))),
            )
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::{Hit, MATCH_LIMIT, scan, scan_row};
    use std::sync::Arc;
    use wezterm_term::{CellAttributes, Line, Terminal, TerminalConfiguration, TerminalSize};

    #[test]
    fn search_wrapped_history_across_alternate_screen_switches() {
        #[derive(Debug)]
        struct Config;
        impl TerminalConfiguration for Config {
            fn scrollback_size(&self) -> usize {
                128
            }
            fn color_palette(&self) -> wezterm_term::color::ColorPalette {
                Default::default()
            }
        }
        let mut term = Terminal::new(
            TerminalSize {
                rows: 3,
                cols: 16,
                ..Default::default()
            },
            Arc::new(Config),
            "TermViAI",
            "test",
            Box::new(Vec::new()),
        );
        // Evict five rows so the wrap falls inside the first 128-row scan batch.
        term.advance_bytes(b"row0");
        for row in 1..136 {
            term.advance_bytes(format!("\r\nrow{row}"));
        }
        let expected: Vec<_> = (5..136)
            .map(|row| Hit {
                row,
                start: 0,
                end: 3,
            })
            .collect();
        assert_eq!(scan(term.screen(), "row", true), expected);
        term.advance_bytes(b"\x1b[?1049h\x1b[Hrow0\r\nrow1\r\nrow2\r\nrow3");
        assert_eq!(scan(term.screen(), "row", true).len(), 3);
        assert!(scan(term.screen(), "row0", true).is_empty());
        term.advance_bytes(b"\x1b[?1049l");
        assert_eq!(scan(term.screen(), "row", true), expected);
    }

    #[test]
    fn match_ranges_use_display_columns_for_wide_and_combining_cells() {
        let line = Line::from_text("界Ae\u{301} 界a", &CellAttributes::default(), 0, None);
        let mut hits = vec![];
        let mut text = String::new();
        let mut cols = vec![];
        scan_row(&line, 12, "界a", false, &mut hits, &mut text, &mut cols);
        assert_eq!(
            hits,
            vec![
                Hit {
                    row: 12,
                    start: 0,
                    end: 3
                },
                Hit {
                    row: 12,
                    start: 5,
                    end: 8
                }
            ]
        );
        hits.clear();
        scan_row(
            &line,
            12,
            "Ae\u{301}",
            true,
            &mut hits,
            &mut text,
            &mut cols,
        );
        assert_eq!(
            hits,
            vec![Hit {
                row: 12,
                start: 2,
                end: 4
            }]
        );
    }
    #[test]
    fn repeated_hits_are_capped() {
        let line = Line::from_text(
            &"a".repeat(MATCH_LIMIT + 10),
            &CellAttributes::default(),
            0,
            None,
        );
        let mut hits = vec![];
        scan_row(
            &line,
            0,
            "a",
            true,
            &mut hits,
            &mut String::new(),
            &mut vec![],
        );
        assert_eq!(hits.len(), MATCH_LIMIT);
    }
}
