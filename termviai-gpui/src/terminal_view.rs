mod find;
pub(crate) mod fonts;
use gpui::{prelude::*, *};
use std::{
    ops::Range,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
use termviai_gpui::{
    session::{Input, Session},
    terminal_ime::{ImeEpoch, Preedit},
    terminal_selection::{
        Selection, cell_at, double_click_range, drag_end, edge_velocity, fit_rows, grid_columns,
        line_text_range, selected_columns, selected_text,
    },
    theme::{Colors, Theme},
};
use wezterm_term::{
    CellAttributes, Intensity, KeyCode, KeyModifiers, Underline,
    color::{ColorAttribute, ColorPalette, SrgbaTuple},
};

pub enum TerminalEvent {
    Input(usize, Input),
    Focused(usize),
}
pub struct TerminalView {
    pub session: Arc<Session>,
    focus: FocusHandle,
    broadcast_cursor: bool,
    bounds: Bounds<Pixels>,
    cell: Pixels,
    line: Pixels,
    pub font_size: f32,
    font: Font,
    theme: Theme,
    revision: u64,
    follow: u64,
    scroll: f32,
    target: f32,
    last_scroll: Instant,
    edge: bool,
    thumb_drag: Option<f32>,
    find: Option<find::FindState>,
    selection: Selection,
    local_insert_down: bool,
    selection_press: Point<Pixels>,
    selection_pointer: Option<Point<Pixels>>,
    selection_tick: Instant,
    top: isize,
    last_bottom: isize,
    preedit: Preedit,
    ime_epoch: ImeEpoch,
}
impl EventEmitter<TerminalEvent> for TerminalView {}
impl TerminalView {
    pub fn new(
        session: Arc<Session>,
        font_size: f32,
        theme: Theme,
        ime_epoch: ImeEpoch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        cx.on_focus(&focus, window, |s, _, cx| {
            s.session.state.lock().unwrap().term.focus_changed(true);
            cx.emit(TerminalEvent::Focused(s.session.id));
            cx.notify();
        })
        .detach();
        cx.on_blur(&focus, window, |s, _, cx| {
            s.preedit.clear();
            s.selection.dragging = false;
            s.selection_pointer = None;
            s.thumb_drag = None;
            s.session.state.lock().unwrap().term.focus_changed(false);
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(window, |s, w, cx| {
            if !w.is_window_active() {
                s.selection.dragging = false;
                s.selection_pointer = None;
                s.thumb_drag = None;
                cx.notify();
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                if this
                    .update(cx, |s, cx| {
                        let ime_ended = s.preedit.reconcile(&s.ime_epoch);
                        let revision = s.session.revision.load(Ordering::Acquire);
                        let follow = s.session.follow.load(Ordering::Acquire);
                        let followed = follow != s.follow;
                        if follow != s.follow {
                            s.follow = follow;
                            s.scroll = 0.;
                            s.target = 0.;
                            s.selection.clear();
                            s.selection_pointer = None;
                        }
                        let now = Instant::now();
                        let elapsed = now.duration_since(s.selection_tick).as_secs_f32().min(0.05);
                        s.selection_tick = now;
                        if s.selection.dragging {
                            if let Some(p) = s.selection_pointer {
                                let speed = if s.selection.has_extended()
                                    || p.y < s.bounds.top()
                                    || p.y > s.bounds.bottom()
                                {
                                    edge_velocity(
                                        f32::from(p.y - s.bounds.top()),
                                        f32::from(s.bounds.size.height),
                                        f32::from(s.line),
                                    )
                                } else {
                                    0.
                                };
                                let target =
                                    (s.target + speed * elapsed).clamp(0., s.history() as f32);
                                if target != s.target {
                                    s.target = target;
                                    s.last_scroll = now;
                                }
                            }
                        }
                        let delta = s.target - s.scroll;
                        if delta.abs() > 0.01 {
                            s.scroll += delta * 0.3;
                        } else {
                            s.scroll = s.target;
                        }
                        let find_changed = s.poll_find(revision);
                        if find_changed
                            || ime_ended
                            || revision != s.revision
                            || delta.abs() > 0.01
                            || s.last_scroll.elapsed() < Duration::from_millis(1500)
                            || followed
                        {
                            s.revision = revision;
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self {
            session,
            focus,
            broadcast_cursor: false,
            bounds: Bounds::default(),
            cell: px(8.),
            line: px(24.),
            font_size,
            font: fonts::text_font(cx.text_system()),
            theme,
            revision: 0,
            follow: 0,
            scroll: 0.,
            target: 0.,
            last_scroll: Instant::now() - Duration::from_secs(5),
            edge: false,
            thumb_drag: None,
            find: None,
            selection: Selection::default(),
            local_insert_down: false,
            selection_press: Point::default(),
            selection_pointer: None,
            selection_tick: Instant::now(),
            top: 0,
            last_bottom: 0,
            preedit: Preedit::default(),
            ime_epoch,
        }
    }
    pub fn appearance(&mut self, size: f32, theme: Theme, cx: &mut Context<Self>) {
        self.font_size = size;
        self.theme = theme;
        self.session.theme(theme);
        cx.notify();
    }
    pub(crate) fn set_broadcast_cursor(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.broadcast_cursor != visible {
            self.broadcast_cursor = visible;
            cx.notify();
        }
    }
    fn emit(&mut self, input: Input, cx: &mut Context<Self>) {
        if !matches!(input, Input::KeyUp(_, _)) {
            self.scroll = 0.;
            self.target = 0.;
            self.selection.clear();
            self.selection_pointer = None;
        }
        cx.emit(TerminalEvent::Input(self.session.id, input));
        cx.notify();
    }
    fn coord(&self, p: Point<Pixels>) -> (isize, usize) {
        let fractional = if self.scroll.fract() > 0. {
            1. - self.scroll.fract()
        } else {
            0.
        };
        cell_at(
            self.top,
            f32::from(p.x - self.bounds.left()),
            f32::from(p.y - self.bounds.top()),
            f32::from(self.cell),
            f32::from(self.line),
            f32::from(self.bounds.size.width),
            f32::from(self.bounds.size.height),
            fractional,
        )
    }
    fn extend_selection(&mut self, p: Point<Pixels>) {
        self.selection_pointer = Some(p);
        let Some((anchor, _)) = self.selection.range else {
            return;
        };
        let delta = p - self.selection_press;
        let dx = f32::from(delta.x);
        let dy = f32::from(delta.y);
        if !self.selection.has_extended() && dx.hypot(dy) < f32::from(self.cell) / 4. {
            return;
        }
        let column = (p.x - self.bounds.left()) / self.cell;
        let cols = grid_columns(f32::from(self.bounds.size.width), f32::from(self.cell));
        self.selection
            .extend(drag_end(anchor, self.coord(p), column, cols));
    }
    fn finish_selection(&mut self, p: Point<Pixels>, cx: &mut App) {
        if self.selection.dragging {
            self.extend_selection(p);
            self.target = self.scroll;
            if self.selection.finish() {
                self.copy(cx);
            }
        }
        self.selection_pointer = None;
        self.thumb_drag = None;
    }
    pub(crate) fn copy(&self, cx: &mut App) {
        if let Some(range) = self.selection.visible_range() {
            let st = self.session.state.lock().unwrap();
            if let Some(text) = selected_text(st.term.screen(), range) {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        }
    }
    pub(crate) fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx
            .read_from_clipboard()
            .and_then(|c| c.text())
            .filter(|t| !t.is_empty())
        {
            self.emit(Input::Paste(text), cx);
        }
    }
    fn key(&mut self, e: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.preedit.reconcile(&self.ime_epoch) {
            cx.notify();
        }
        if !self.preedit.text.is_empty() {
            return;
        }
        let k = &e.keystroke;
        // Selection tools can synthesize Ctrl+Insert on mouse release. Forwarding
        // it as CSI 2;5~ also resets scrollback and broadcasts the keystroke.
        if k.key == "insert" {
            if !e.is_held {
                self.local_insert_down = is_selection_copy(k, &self.selection);
                if self.local_insert_down {
                    self.copy(cx);
                }
            }
            if self.local_insert_down {
                cx.stop_propagation();
                return;
            }
        }
        if k.modifiers.control && ["+", "=", "-"].contains(&k.key.as_str()) {
            self.font_size = (self.font_size + if k.key == "-" { -1. } else { 1. }).clamp(8., 64.);
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if let Some(key) = key_code(k) {
            self.emit(Input::Key(key, modifiers(k.modifiers)), cx);
            cx.stop_propagation();
        }
    }
    fn mouse(&mut self, e: &MouseDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(w);
        cx.emit(TerminalEvent::Focused(self.session.id));
        if e.position.x > self.bounds.right() - px(10.) && self.history() > 0 {
            let h = self.history() as f32;
            let rows = (self.bounds.size.height / self.line).round().max(2.);
            let thumb = (self.bounds.size.height * rows / (h + rows)).max(px(28.));
            let top =
                self.bounds.top() + (self.bounds.size.height - thumb) * (1. - self.scroll / h);
            self.thumb_drag = Some(if e.position.y >= top && e.position.y <= top + thumb {
                f32::from(e.position.y - top)
            } else {
                f32::from(thumb) / 2.
            });
            self.drag_scroll(e.position);
            cx.notify();
            cx.stop_propagation();
            return;
        }
        let (row, col) = self.coord(e.position);
        if e.modifiers.control {
            let st = self.session.state.lock().unwrap();
            let sc = st.term.screen();
            let lines = sc.lines_in_phys_range(sc.stable_range(&(row..row + 1)));
            if let Some(line) = lines.first() {
                if let Some(cell) = line
                    .visible_cells()
                    .find(|c| c.cell_index() <= col && col < c.cell_index() + c.width())
                {
                    if let Some(link) = cell.attrs().hyperlink() {
                        let url = link.uri();
                        if url.starts_with("https://") || url.starts_with("http://") {
                            cx.open_url(url);
                            cx.stop_propagation();
                            return;
                        }
                    }
                }
                let text = line.as_str();
                let mut column = 0;
                for word in text.split_inclusive(char::is_whitespace) {
                    let width = wezterm_term::unicode_column_width(word, None);
                    if col >= column && col < column + width {
                        let url = word.trim();
                        if url.starts_with("https://") || url.starts_with("http://") {
                            cx.open_url(url);
                            cx.stop_propagation();
                            return;
                        }
                    }
                    column += width;
                }
            }
        }
        if !e.modifiers.shift && self.session.state.lock().unwrap().term.is_mouse_grabbed() {
            self.send_mouse(
                e.position,
                wezterm_term::MouseEventKind::Press,
                wezterm_term::MouseButton::Left,
                e.modifiers,
            );
            return;
        }
        if e.click_count == 2 || e.click_count == 3 {
            self.selection.clear();
            self.selection.range = {
                let state = self.session.state.lock().unwrap();
                if e.click_count == 3 {
                    line_text_range(state.term.screen(), row)
                } else {
                    double_click_range(
                        state.term.screen(),
                        (row, col),
                        &config::configuration().selection_word_boundary,
                    )
                }
            };
            self.selection_pointer = None;
            self.copy(cx);
            cx.notify();
            cx.stop_propagation();
            return;
        }
        self.selection.begin((row, col));
        self.selection_press = e.position;
        self.selection_pointer = Some(e.position);
        self.selection_tick = Instant::now();
        cx.notify();
    }
    fn send_mouse(
        &self,
        pos: Point<Pixels>,
        kind: wezterm_term::MouseEventKind,
        button: wezterm_term::MouseButton,
        mods: Modifiers,
    ) {
        let _ = self
            .session
            .state
            .lock()
            .unwrap()
            .term
            .mouse_event(wezterm_term::MouseEvent {
                kind,
                x: ((pos.x - self.bounds.left()) / self.cell).max(0.) as usize,
                y: ((pos.y - self.bounds.top()) / self.line).max(0.) as i64,
                x_pixel_offset: 0,
                y_pixel_offset: 0,
                button,
                modifiers: modifiers(mods),
            });
    }
    #[cfg(all(test, windows))]
    pub(crate) fn pointer_test_state(&self) -> (Bounds<Pixels>, f32, bool) {
        (
            self.bounds,
            self.scroll,
            self.selection.dragging || self.thumb_drag.is_some(),
        )
    }

    fn history(&self) -> usize {
        self.session.state.lock().unwrap().term.screen().phys_row(0)
    }
    fn drag_scroll(&mut self, pos: Point<Pixels>) {
        let h = self.history() as f32;
        let rows = (self.bounds.size.height / self.line).round().max(2.);
        let thumb = (self.bounds.size.height * rows / (h + rows)).max(px(28.));
        let y = ((pos.y - self.bounds.top() - px(self.thumb_drag.unwrap_or(0.)))
            / (self.bounds.size.height - thumb).max(px(1.)))
        .clamp(0., 1.);
        self.target = (1. - y) * h;
        self.scroll = self.target;
        self.last_scroll = Instant::now();
    }
    fn paint(&mut self, bounds: Bounds<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        // Element move handlers are hit-tested. Capture an active drag at window
        // level so leaving this pane cannot freeze the endpoint or affect a sibling.
        // A release can be lost while a pane is hidden or Windows transfers capture.
        // A new left press starts a distinct gesture, including on sibling controls.
        let view = cx.entity().downgrade();
        w.on_mouse_event(move |e: &MouseDownEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                let _ = view.update(cx, |s, cx| {
                    if s.selection.dragging || s.thumb_drag.is_some() {
                        s.selection.dragging = false;
                        s.selection_pointer = None;
                        s.thumb_drag = None;
                        cx.notify();
                    }
                });
            }
        });
        let view = cx.entity().downgrade();
        w.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture {
                let _ = view.update(cx, |s, cx| {
                    if s.selection.dragging || s.thumb_drag.is_some() {
                        if e.pressed_button != Some(MouseButton::Left) {
                            s.selection.dragging = false;
                            s.selection_pointer = None;
                            s.thumb_drag = None;
                            cx.notify();
                            return;
                        } else if s.thumb_drag.is_some() {
                            s.drag_scroll(e.position);
                        } else {
                            s.extend_selection(e.position);
                        }
                        cx.notify();
                        cx.stop_propagation();
                    }
                });
            }
        });
        let view = cx.entity().downgrade();
        w.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && e.button == MouseButton::Left {
                let _ = view.update(cx, |s, cx| {
                    if s.selection.dragging || s.thumb_drag.is_some() {
                        s.finish_selection(e.position, cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                });
            }
        });
        let view = cx.entity().downgrade();
        w.on_mouse_event(move |e: &ScrollWheelEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && !e.modifiers.control {
                let _ = view.update(cx, |s, cx| {
                    if s.selection.dragging {
                        s.extend_selection(e.position);
                        s.target = (s.target + e.delta.pixel_delta(s.line).y / s.line)
                            .clamp(0., s.history() as f32);
                        s.last_scroll = Instant::now();
                        cx.notify();
                        cx.stop_propagation();
                    }
                });
            }
        });
        let font = self.font.clone();
        let sample = "00000000";
        let run = TextRun {
            len: sample.len(),
            font: font.clone(),
            color: transparent_black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let width = w
            .text_system()
            .shape_line(sample.into(), px(self.font_size), &[run], None)
            .width
            / sample.len() as f32;
        self.cell = if f32::from(width).is_finite() && width > px(0.) {
            width
        } else {
            px(self.font_size * 0.6)
        };
        let (rows, line) = fit_rows(
            f32::from(bounds.size.height),
            (self.font_size * 1.375).ceil(),
        );
        self.line = px(line);
        self.bounds = bounds;
        let cols = grid_columns(f32::from(bounds.size.width), f32::from(self.cell));
        self.session.resize(
            rows,
            cols,
            f32::from(bounds.size.width) as usize,
            f32::from(bounds.size.height) as usize,
            (96. * w.scale_factor()) as u32,
        );
        let (lines, palette, cursor, top, history, alt, connected) = {
            let st = self.session.state.lock().unwrap();
            let term = &st.term;
            let sc = term.screen();
            let history = sc.phys_row(0);
            let bottom = sc.phys_to_stable_row_index(history);
            if self.target > 0. && bottom > self.last_bottom {
                let added = (bottom - self.last_bottom) as f32;
                self.target += added;
                self.scroll += added;
            }
            self.last_bottom = bottom;
            self.target = self.target.clamp(0., history as f32);
            self.scroll = self.scroll.clamp(0., history as f32);
            let start = history.saturating_sub(self.scroll.ceil() as usize);
            (
                sc.lines_in_phys_range(start..start + rows + usize::from(self.scroll.fract() > 0.)),
                term.palette(),
                term.cursor_pos(),
                sc.phys_to_stable_row_index(start),
                history,
                term.is_alt_screen_active(),
                st.connected,
            )
        };
        self.top = top;
        if self.selection.dragging {
            if let Some(p) = self.selection_pointer {
                self.extend_selection(p);
            }
        }
        let fractional = if self.scroll.fract() > 0. {
            1. - self.scroll.fract()
        } else {
            0.
        };
        let focused = self.focus.is_focused(w);
        let show_cursor = self.scroll < 0.01
            && cursor.visibility == termwiz::surface::CursorVisibility::Visible
            && (focused || (self.broadcast_cursor && connected));
        let selection = self.selection.visible_range();
        w.with_content_mask(Some(ContentMask { bounds }), |w| {
            for (r, line) in lines.iter().enumerate() {
                let y = bounds.top() + self.line * (r as f32 - fractional);
                let cursor_columns = (show_cursor
                    && cursor.y >= 0
                    && r == cursor.y as usize + self.scroll.ceil() as usize
                    && cursor.x < cols)
                    .then(|| {
                        line.visible_cells()
                            .find(|cell| {
                                cell.cell_index() <= cursor.x
                                    && cursor.x < cell.cell_index() + cell.width()
                            })
                            .map(|cell| {
                                cell.cell_index()..(cell.cell_index() + cell.width()).min(cols)
                            })
                            .unwrap_or(cursor.x..cursor.x + 1)
                    });
                let selected = selected_columns(selection, top + r as isize, cols);
                let mut backgrounds: Vec<(usize, usize, wezterm_term::color::SrgbaTuple)> =
                    Vec::new();
                let mut text = String::new();
                let mut runs: Vec<TextRun> = Vec::new();
                let mut starts = Vec::new();
                for cell in line.visible_cells() {
                    let col = cell.cell_index();
                    if col >= cols {
                        break;
                    }
                    let attrs = cell.attrs();
                    let is_selected = selected
                        .as_ref()
                        .is_some_and(|range| col < range.end && col + cell.width() > range.start);
                    let block_cursor = focused
                        && cursor_columns
                            .as_ref()
                            .is_some_and(|range| range.contains(&col));
                    let CellColors { fg, bg, underline } =
                        resolve_cell_colors(attrs, &palette, is_selected, block_cursor);
                    let end = (col + cell.width()).min(cols);
                    if let Some((_, previous_end, previous_bg)) = backgrounds.last_mut()
                        && *previous_bg == bg
                        && *previous_end == col
                    {
                        *previous_end = end;
                    } else {
                        backgrounds.push((col, end, bg));
                    }
                    let s = cell.str();
                    let mut f = fonts::for_cell(&font, s);
                    if attrs.intensity() == wezterm_term::Intensity::Bold {
                        f.weight = FontWeight::BOLD;
                    }
                    if attrs.italic() {
                        f.style = FontStyle::Italic;
                    }
                    starts.push((text.len(), col));
                    text.push_str(s);
                    let run = TextRun {
                        len: s.len(),
                        font: f,
                        color: rgba_color(fg),
                        background_color: None,
                        underline,
                        strikethrough: if attrs.strikethrough() {
                            Some(StrikethroughStyle {
                                color: None,
                                thickness: px(1.),
                            })
                        } else {
                            None
                        },
                    };
                    if let Some(previous) = runs.last_mut()
                        && previous.font == run.font
                        && previous.color == run.color
                        && previous.underline == run.underline
                        && previous.strikethrough == run.strikethrough
                    {
                        previous.len += run.len;
                    } else {
                        runs.push(run);
                    }
                }
                for (start, end, bg) in backgrounds {
                    w.paint_quad(fill(
                        Bounds::new(
                            point(bounds.left() + self.cell * start as f32, y),
                            size(self.cell * (end - start) as f32, self.line),
                        ),
                        rgba_color(bg),
                    ));
                }
                self.paint_hits(top + r as isize, cols, bounds, y, w);
                if let Some(range) = &selected {
                    w.paint_quad(fill(
                        Bounds::new(
                            point(bounds.left() + self.cell * range.start as f32, y),
                            size(self.cell * range.len() as f32, self.line),
                        ),
                        rgba_color(palette.selection_bg),
                    ));
                }
                let cursor_bounds = cursor_columns.map(|range| {
                    Bounds::new(
                        point(bounds.left() + self.cell * range.start as f32, y),
                        size(self.cell * range.len() as f32, self.line),
                    )
                });
                if focused && let Some(bounds) = cursor_bounds {
                    // Paint behind the glyph, with contrasting cursor foreground,
                    // so the block does not hide text when moving within a line.
                    w.paint_quad(fill(bounds, rgba_color(palette.cursor_bg)));
                }
                let Some(mut shaped) =
                    fonts::shape_row(w.text_system(), text.into(), px(self.font_size), &runs)
                else {
                    continue;
                };
                let natural_layout = &shaped.unwrapped_layout;
                let mut layout = LineLayout {
                    font_size: natural_layout.font_size,
                    width: self.cell * cols as f32,
                    ascent: natural_layout.ascent,
                    descent: natural_layout.descent,
                    runs: natural_layout.runs.clone(),
                    len: natural_layout.len,
                };
                let mut origins = vec![None; starts.len()];
                for run in &mut layout.runs {
                    for glyph in &mut run.glyphs {
                        if let Some(i) = starts
                            .partition_point(|(b, _)| *b <= glyph.index)
                            .checked_sub(1)
                        {
                            let natural = glyph.position.x;
                            let origin = *origins[i].get_or_insert(natural);
                            glyph.position.x = self.cell * starts[i].1 as f32 + natural - origin;
                        }
                    }
                }
                *shaped = Arc::new(WrappedLineLayout {
                    unwrapped_layout: Arc::new(layout),
                    ..Default::default()
                });
                let _ = shaped.paint(
                    point(bounds.left(), y),
                    self.line,
                    TextAlign::Left,
                    None,
                    w,
                    cx,
                );
                if !focused && let Some(bounds) = cursor_bounds {
                    w.paint_quad(outline(
                        bounds,
                        rgba_color(palette.cursor_bg),
                        BorderStyle::Solid,
                    ));
                }
            }
            if focused && show_cursor && !self.preedit.text.is_empty() {
                let origin = point(
                    bounds.left() + self.cell * cursor.x as f32,
                    bounds.top() + self.line * cursor.y as f32,
                );
                let run = TextRun {
                    len: self.preedit.text.len(),
                    font: font.clone(),
                    color: Colors::color(self.theme.colors().text),
                    background_color: Some(Colors::color(self.theme.colors().soft)),
                    underline: Some(UnderlineStyle {
                        color: None,
                        thickness: px(1.),
                        wavy: false,
                    }),
                    strikethrough: None,
                };
                let text = w.text_system().shape_line(
                    self.preedit.text.clone().into(),
                    px(self.font_size),
                    &[run],
                    None,
                );
                let _ = text.paint_background(origin, self.line, w, cx);
                let _ = text.paint(origin, self.line, w, cx);
            }
            let elapsed = self.last_scroll.elapsed().as_secs_f32();
            let opacity = if self.edge || self.thumb_drag.is_some() {
                1.
            } else {
                ((1.5 - elapsed) / 0.4).clamp(0., 1.)
            };
            if history > 0 && !alt && opacity > 0. {
                let h = (bounds.size.height * rows as f32 / (history + rows) as f32).max(px(28.));
                let y = (bounds.size.height - h) * (1. - self.scroll / history as f32);
                let mut c = Colors::color(self.theme.colors().muted);
                c.a = opacity * 0.65;
                w.paint_quad(
                    fill(
                        Bounds::new(
                            point(bounds.right() - px(7.), bounds.top() + y),
                            size(px(5.), h),
                        ),
                        c,
                    )
                    .corner_radii(px(3.)),
                );
            }
        });
        w.handle_input(
            &self.focus,
            ElementInputHandler::new(bounds, cx.entity()),
            cx,
        );
    }
}
struct CellColors {
    fg: SrgbaTuple,
    bg: SrgbaTuple,
    underline: Option<UnderlineStyle>,
}

fn resolve_cell_colors(
    attrs: &CellAttributes,
    palette: &ColorPalette,
    selected: bool,
    block_cursor: bool,
) -> CellColors {
    let mut fg = palette.resolve_fg(attrs.foreground());
    let mut bg = palette.resolve_bg(attrs.background());
    if attrs.reverse() {
        std::mem::swap(&mut fg, &mut bg);
    }
    let apply_intensity = |color: SrgbaTuple, background: SrgbaTuple| {
        if attrs.intensity() == Intensity::Half {
            background.interpolate(color, 0.45)
        } else {
            color
        }
    };
    fg = if attrs.invisible() {
        bg
    } else {
        apply_intensity(fg, bg)
    };
    if selected {
        bg = palette.selection_bg;
        fg = palette.selection_fg;
    }
    if block_cursor {
        fg = palette.cursor_fg;
    }
    let style = attrs.underline();
    let underline = (style != Underline::None).then(|| UnderlineStyle {
        color: match attrs.underline_color() {
            _ if attrs.invisible() => Some(rgba_color(if block_cursor {
                palette.cursor_bg
            } else {
                bg
            })),
            ColorAttribute::Default => None,
            color => Some(rgba_color(apply_intensity(palette.resolve_fg(color), bg))),
        },
        thickness: px(1.),
        wavy: style == Underline::Curly,
    });
    CellColors { fg, bg, underline }
}

fn rgba_color(c: SrgbaTuple) -> Hsla {
    Rgba {
        r: c.0,
        g: c.1,
        b: c.2,
        a: c.3,
    }
    .into()
}
fn modifiers(m: Modifiers) -> KeyModifiers {
    let mut r = KeyModifiers::NONE;
    if m.control {
        r |= KeyModifiers::CTRL;
    }
    if m.shift {
        r |= KeyModifiers::SHIFT;
    }
    if m.alt {
        r |= KeyModifiers::ALT;
    }
    if m.platform {
        r |= KeyModifiers::SUPER;
    }
    r
}
fn is_selection_copy(k: &Keystroke, selection: &Selection) -> bool {
    k.key == "insert" && k.modifiers == Modifiers::control() && selection.visible_range().is_some()
}

fn key_code(k: &Keystroke) -> Option<KeyCode> {
    Some(match k.key.as_str() {
        "enter" => KeyCode::Enter,
        "backspace" => KeyCode::Backspace,
        "tab" => KeyCode::Tab,
        "escape" => KeyCode::Escape,
        "delete" => KeyCode::Delete,
        "insert" => KeyCode::Insert,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        "up" => KeyCode::UpArrow,
        "down" => KeyCode::DownArrow,
        "left" => KeyCode::LeftArrow,
        "right" => KeyCode::RightArrow,
        s if s.starts_with('f') && s[1..].parse::<u8>().is_ok() => {
            KeyCode::Function(s[1..].parse().ok()?)
        }
        s if (k.modifiers.control || k.modifiers.alt) && s.chars().count() == 1 => {
            KeyCode::Char(s.chars().next()?)
        }
        _ => return None,
    })
}
impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.preedit.reconcile(&self.ime_epoch);
        let entity = cx.entity();
        let terminal = div()
            .id("terminal")
            .size_full()
            .overflow_hidden()
            .track_focus(&self.focus)
            .key_context(termviai_gpui::terminal_keys::CONTEXT)
            .bg(Colors::color(self.theme.colors().terminal))
            .cursor(
                if self.thumb_drag.is_some() || (self.edge && self.history() > 0) {
                    CursorStyle::PointingHand
                } else {
                    CursorStyle::IBeam
                },
            )
            .on_key_down(cx.listener(Self::key))
            .on_key_up(cx.listener(|s, e: &KeyUpEvent, _, cx| {
                // Ctrl may already be up when Insert is released.
                if e.keystroke.key == "insert" && std::mem::take(&mut s.local_insert_down) {
                    cx.stop_propagation();
                    return;
                }
                if let Some(key) = key_code(&e.keystroke) {
                    if s.session.online() {
                        s.emit(Input::KeyUp(key, modifiers(e.keystroke.modifiers)), cx);
                    }
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|s, _, w, cx| {
                    s.focus.focus(w);
                    s.paste(cx);
                    w.prevent_default();
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                let edge = e.position.x > s.bounds.right() - px(12.);
                if s.edge != edge {
                    s.edge = edge;
                    cx.notify();
                }
                if s.thumb_drag.is_some() {
                    s.drag_scroll(e.position);
                    cx.notify();
                } else if s.selection.dragging {
                    s.extend_selection(e.position);
                    cx.notify();
                } else if s.session.state.lock().unwrap().term.is_mouse_grabbed() {
                    s.send_mouse(
                        e.position,
                        wezterm_term::MouseEventKind::Move,
                        wezterm_term::MouseButton::None,
                        e.modifiers,
                    );
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, _, cx| {
                    if !s.selection.dragging && s.thumb_drag.is_none() {
                        s.send_mouse(
                            e.position,
                            wezterm_term::MouseEventKind::Release,
                            wezterm_term::MouseButton::Left,
                            e.modifiers,
                        );
                    }
                    s.finish_selection(e.position, cx);
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, _, cx| {
                    if s.selection.dragging || s.thumb_drag.is_some() {
                        s.finish_selection(e.position, cx);
                        cx.notify();
                        cx.stop_propagation();
                    }
                }),
            )
            .on_hover(cx.listener(|s, hover, _, cx| {
                if !hover {
                    s.edge = false;
                    cx.notify();
                }
            }))
            .on_scroll_wheel(cx.listener(|s, e: &ScrollWheelEvent, _, cx| {
                if e.modifiers.control {
                    s.font_size = (s.font_size
                        + if e.delta.pixel_delta(s.line).y > px(0.) {
                            1.
                        } else {
                            -1.
                        })
                    .clamp(8., 64.);
                } else if s.session.state.lock().unwrap().term.is_mouse_grabbed()
                    && !e.modifiers.shift
                    && !s.selection.dragging
                {
                    let button = if e.delta.pixel_delta(s.line).y > px(0.) {
                        wezterm_term::MouseButton::WheelUp(3)
                    } else {
                        wezterm_term::MouseButton::WheelDown(3)
                    };
                    s.send_mouse(
                        e.position,
                        wezterm_term::MouseEventKind::Press,
                        button,
                        e.modifiers,
                    );
                } else {
                    if s.selection.dragging {
                        s.extend_selection(e.position);
                    }
                    s.target = (s.target + e.delta.pixel_delta(s.line).y / s.line)
                        .clamp(0., s.history() as f32);
                    s.last_scroll = Instant::now();
                }
                cx.notify();
                cx.stop_propagation();
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| entity.update(cx, |s, cx| s.paint(bounds, w, cx)),
                )
                .size_full(),
            );
        div()
            .relative()
            .size_full()
            .child(terminal)
            .when(self.find.is_some(), |d| d.child(self.find_bar(cx)))
    }
}
impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let v: Vec<u16> = self.preedit.text.encode_utf16().collect();
        let r = r.start.min(v.len())..r.end.min(v.len());
        *actual = Some(r.clone());
        Some(String::from_utf16_lossy(&v[r]))
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.preedit.selection.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        (!self.preedit.text.is_empty()).then(|| 0..self.preedit.text.encode_utf16().count())
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.preedit.clear();
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(text) = self.preedit.commit(text) {
            self.emit(Input::Text(text), cx);
        } else {
            cx.notify();
        }
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        range: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preedit.mark(text, range, &self.ime_epoch);
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let c = self.session.state.lock().unwrap().term.cursor_pos();
        Some(Bounds::new(
            point(
                self.bounds.left() + self.cell * c.x as f32,
                self.bounds.top() + self.line * c.y as f32,
            ),
            size(self.cell, self.line),
        ))
    }
    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
    }
}

#[cfg(test)]
mod input_tests {
    use super::{Keystroke, Selection, is_selection_copy};

    #[test]
    fn ctrl_insert_copies_only_with_a_visible_local_selection() {
        let copy = Keystroke::parse("ctrl-insert").unwrap();
        let mut selection = Selection::default();
        assert!(!is_selection_copy(&copy, &selection));
        selection.begin((4, 3));
        assert!(!is_selection_copy(&copy, &selection));
        selection.extend((4, 8));
        assert!(is_selection_copy(&copy, &selection));
        assert!(selection.finish());
        assert!(is_selection_copy(&copy, &selection));
        for chord in [
            "insert",
            "shift-insert",
            "ctrl-shift-insert",
            "ctrl-c",
            "pageup",
        ] {
            assert!(!is_selection_copy(
                &Keystroke::parse(chord).unwrap(),
                &selection
            ));
        }
        selection.clear();
        assert!(!is_selection_copy(&copy, &selection));
        // Double/triple click selections have no drag history.
        selection.range = Some(((4, 3), (4, 3)));
        assert!(is_selection_copy(&copy, &selection));
    }
}

#[cfg(test)]
mod sgr_tests {
    use super::{CellAttributes, ColorPalette, SrgbaTuple, Theme, resolve_cell_colors, rgba_color};
    use std::sync::Arc;

    #[derive(Debug)]
    struct Config;
    impl wezterm_term::TerminalConfiguration for Config {
        fn color_palette(&self) -> ColorPalette {
            ColorPalette::default()
        }
    }

    fn cell(sgr: &str) -> CellAttributes {
        let mut term = wezterm_term::Terminal::new(
            Default::default(),
            Arc::new(Config),
            "test",
            "1",
            Box::new(Vec::new()),
        );
        term.advance_bytes(format!("\x1b[{sgr}mX"));
        term.screen_mut().get_cell(0, 0).unwrap().attrs().clone()
    }

    #[test]
    fn prediction_is_faint_and_italic_on_each_theme() {
        let attrs = cell("97;2;3");
        assert!(attrs.italic());
        for theme in Theme::ALL {
            let p = theme.terminal_palette();
            let fg = p.colors.0[15];
            let colors = resolve_cell_colors(&attrs, &p, false, false);
            assert_eq!(colors.fg, p.background.interpolate(fg, 0.45));
            let (dark, light) = if theme == Theme::Light {
                (fg, p.background)
            } else {
                (p.background, fg)
            };
            assert!(dark.0 + 0.25 < colors.fg.0 && colors.fg.0 < light.0 - 0.25);
            for (sgr, index) in [("2;31", 1), ("2;32", 2)] {
                let colors = resolve_cell_colors(&cell(sgr), &p, false, false);
                assert_eq!(colors.fg, p.background.interpolate(p.colors.0[index], 0.45));
            }
        }
    }

    #[test]
    fn reverse_precedes_dim_and_selection_and_cursor_have_priority() {
        let attrs = cell("31;44;7;2");
        for theme in Theme::ALL {
            let p = theme.terminal_palette();
            let colors = resolve_cell_colors(&attrs, &p, false, false);
            assert_eq!(colors.bg, p.colors.0[1]);
            assert_eq!(colors.fg, colors.bg.interpolate(p.colors.0[4], 0.45));
            let selected = resolve_cell_colors(&attrs, &p, true, false);
            assert_eq!((selected.fg, selected.bg), (p.selection_fg, p.selection_bg));
            for selected in [false, true] {
                assert_eq!(
                    resolve_cell_colors(&attrs, &p, selected, true).fg,
                    p.cursor_fg
                );
            }
        }
    }

    #[test]
    fn underline_uses_its_own_style_color_and_resets() {
        let red = SrgbaTuple::from((248, 113, 113));
        for theme in Theme::ALL {
            let p = theme.terminal_palette();
            let style = |sgr| resolve_cell_colors(&cell(sgr), &p, false, false).underline;
            let curly = style("4:3;58;2;248;113;113").unwrap();
            assert!(curly.wavy);
            assert_eq!(curly.color, Some(rgba_color(red)));
            let indexed = style("4;58;5;214").unwrap();
            assert!(!indexed.wavy);
            assert_eq!(indexed.color, Some(rgba_color(p.colors.0[214])));
            assert_eq!(
                style("2;4;58;5;214").unwrap().color,
                Some(rgba_color(p.background.interpolate(p.colors.0[214], 0.45)))
            );
            assert_eq!(style("4;58;5;214;59").unwrap().color, None);
            assert!(style("4;58;5;214;24").is_none());
            let hidden = cell("4:3;58;5;214;8");
            for (selected, cursor, bg) in [
                (false, false, p.background),
                (true, false, p.selection_bg),
                (false, true, p.cursor_bg),
            ] {
                let colors = resolve_cell_colors(&hidden, &p, selected, cursor);
                assert_eq!(colors.underline.unwrap().color, Some(rgba_color(bg)));
            }
        }
    }

    #[test]
    fn dark_themes_separate_gray_white_and_bright_white() {
        for theme in [Theme::Ink, Theme::Navy] {
            let p = theme.terminal_palette();
            let brightness = |i: usize| {
                let c = p.colors.0[i];
                0.2126 * c.0 + 0.7152 * c.1 + 0.0722 * c.2
            };
            assert!(brightness(8) + 0.3 < brightness(7));
            assert!(brightness(7) + 0.12 < brightness(15));
        }
        for theme in Theme::ALL {
            assert_eq!(
                theme.terminal_palette().colors.0[16..],
                ColorPalette::default().colors.0[16..]
            );
        }
    }
}
