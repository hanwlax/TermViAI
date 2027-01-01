use super::*;
use gpui_component::{
    Disableable,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use termviai_gpui::terminal_keys::{ROWS, ShortcutMap, ShortcutRow, Slot, display_keys};

#[derive(Clone)]
pub(super) struct Editor {
    draft: ShortcutMap,
    search: Entity<InputState>,
    recorder: FocusHandle,
    edit: Option<Edit>,
    status: String,
}

#[derive(Clone)]
struct Edit {
    slot: &'static Slot,
    recording: bool,
    pending: Option<String>,
    error: String,
}

#[cfg(all(feature = "ux-audit", target_os = "macos"))]
impl Editor {
    pub(super) fn fixture(&mut self, conflict: bool) {
        let mut e = Edit::new(
            &ROWS
                .iter()
                .find(|r| r.title == "Split right")
                .unwrap_or(&ROWS[0])
                .slots[0],
        );
        e.recording = !conflict;
        if conflict {
            e.pending = Some("ctrl-shift-e".into());
            e.error = "Ctrl + Shift + E is already assigned to Split down.".into();
        }
        self.edit = Some(e);
    }
}
impl Edit {
    fn new(slot: &'static Slot) -> Self {
        Self {
            slot,
            recording: false,
            pending: None,
            error: String::new(),
        }
    }
}

fn search_text(s: &str) -> String {
    s.to_lowercase().replace([' ', '+', '-'], "")
}

impl AppView {
    fn editor_mut(&mut self) -> Option<&mut Editor> {
        self.drawer.as_mut()?.shortcut_editor.as_mut()
    }

    pub(super) fn open_shortcuts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match Settings::load() {
            Ok(current) => self.settings.keyboard_shortcuts = current.keyboard_shortcuts,
            Err(error) => {
                self.error = error.to_string();
                cx.notify();
                return;
            }
        }
        let search =
            cx.new(|cx| InputState::new(w, cx).placeholder("Find an action or key combination"));
        cx.subscribe(
            &search,
            |s, _, event: &gpui_component::input::InputEvent, cx| {
                if matches!(event, gpui_component::input::InputEvent::Change)
                    && let Some(editor) = s.editor_mut()
                {
                    editor.edit = None;
                    cx.notify();
                }
            },
        )
        .detach();
        let recorder = cx.focus_handle();
        cx.on_blur(&recorder, w, |s, _, cx| {
            if let Some(edit) = s.editor_mut().and_then(|e| e.edit.as_mut()) {
                edit.recording = false;
                cx.notify();
            }
        })
        .detach();
        search.focus_handle(cx).focus(w);
        if let Some(f) = self.drawer.as_mut() {
            f.shortcut_editor = Some(Editor {
                draft: self.settings.keyboard_shortcuts.clone(),
                search,
                recorder,
                edit: None,
                status: String::new(),
            });
        }
        self.scrollers["shortcut-settings"].set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    fn leave_shortcuts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = self.drawer.as_mut() {
            form.shortcut_editor = None;
        }
        self.focus.focus(w);
        cx.notify();
    }

    pub(super) fn shortcut_editor_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.confirm.is_some() || self.menu.is_some() {
            return false;
        }
        if self
            .drawer
            .as_ref()
            .and_then(|f| f.shortcut_editor.as_ref())
            .is_none()
        {
            return false;
        }
        let key = &event.keystroke;
        let mapped =
            KeybindingKeystroke::new_with_mapper(key.clone(), false, cx.keyboard_mapper().as_ref());
        // Windows repeats key-down until release. A rejected Ctrl+T must never open
        // a new tab while the user is still holding the recorded combination.
        if event.is_held && self.shortcut_keys_down.contains(mapped.key()) {
            return true;
        }
        let editor = self.editor_mut().unwrap();
        if key.key == "escape" && !key.modifiers.modified() {
            if event.is_held {
                return true;
            }
            if editor.edit.take().is_some() {
                editor.search.focus_handle(cx).focus(w);
                cx.notify();
            } else {
                self.leave_shortcuts(w, cx);
            }
            return true;
        }
        let Some(edit) = &mut editor.edit else {
            return false;
        };
        if !edit.recording || !editor.recorder.is_focused(w) {
            return false;
        }
        if event.is_held {
            return true;
        }
        let chord = mapped.unparse();
        edit.error = editor
            .draft
            .check(edit.slot, &chord)
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default();
        edit.pending = Some(chord);
        edit.recording = false;
        self.shortcut_keys_down.insert(mapped.key().to_owned());
        cx.notify();
        true
    }

    fn save_shortcuts(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self
            .drawer
            .as_mut()
            .and_then(|f| f.shortcut_editor.as_mut())
        else {
            return;
        };
        if editor.edit.is_none() {
            editor.status = match self.settings.save_shortcuts(&editor.draft) {
                Ok(()) => "Changes saved".into(),
                Err(e) => format!("Could not save changes. {e}"),
            };
            cx.notify();
        }
    }

    pub(super) fn shortcut_page(
        &self,
        editor: &Editor,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let query = search_text(&editor.search.read(cx).value());
        let changed = self.settings.keyboard_shortcuts != editor.draft;
        let header = self
            .tool_header(window)
            .child(
                self.page_title(
                    "Keyboard shortcuts",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .child(
                            self.ghost_button("shortcuts-cancel", "Cancel")
                                .on_click(cx.listener(|s, _, w, cx| s.leave_shortcuts(w, cx))),
                        )
                        .child(
                            Button::new("shortcuts-save")
                                .primary()
                                .w(px(111.))
                                .h(px(36.))
                                .px_2()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child("Save changes"),
                                )
                                .disabled(!changed || editor.edit.is_some())
                                .on_click(cx.listener(|s, _, _, cx| s.save_shortcuts(cx))),
                        ),
                ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&editor.search)
                                .min_h(px(38.))
                                .rounded(px(8.))
                                .prefix(Icon::new(IconName::Search).size(px(18.))),
                        ),
                    )
                    .child(
                        self.toolbar_button("shortcuts-reset", "Restore defaults", IconName::Undo2)
                            .on_click(cx.listener(|s, _, _, cx| {
                                if let Some(e) = s.editor_mut() {
                                    e.draft = ShortcutMap::default();
                                    e.edit = None;
                                    e.status.clear();
                                }
                                cx.notify();
                            })),
                    ),
            );
        let mut body = self.tool_content(window).pt(px(2.)).gap(px(24.));
        let mut found = false;
        for section in ["Navigation", "Terminal panes", "Terminal clipboard"] {
            let mut rows = div().w_full().flex().flex_col();
            let mut count = 0;
            for row in ROWS.iter().filter(|r| r.section == section) {
                if !search_text(row.title).contains(&query)
                    && !row.slots.iter().any(|s| {
                        let chord = editor.draft.binding(s);
                        search_text(chord).contains(&query)
                            || search_text(&display_keys(chord).join("")).contains(&query)
                    })
                {
                    continue;
                }
                let item = div()
                    .w_full()
                    .flex_shrink_0()
                    .when(count > 0, |d| {
                        d.border_t_1().border_color(self.c(self.col().line))
                    })
                    .child(self.shortcut_row(row, editor, cx));

                rows = rows.child(item);
                count += 1;
            }
            if count > 0 {
                found = true;
                let group = div()
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(self.section_title(section))
                    .child(rows);
                body = body.child(if section == "Terminal clipboard" {
                    group.w_full().child(self.muted("Selecting terminal text copies it automatically. Right-click a terminal to paste. In other text fields, use Ctrl+C to copy."))
                } else {
                    group
                });
            }
        }
        let status = if !editor.status.is_empty() {
            editor.status.as_str()
        } else if changed {
            "Unsaved changes"
        } else {
            ""
        };
        let body = body.when(!found, |d| d.child(self.muted("No matching shortcuts.")));
        self.tool_page(
            "shortcut-settings",
            header.when(!status.is_empty(), |d| {
                d.child(self.muted(status.to_owned()))
            }),
            body,
        )
        .into_any_element()
    }
    pub(super) fn shortcut_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let editor = self.drawer.as_ref()?.shortcut_editor.as_ref()?;
        let edit = editor.edit.as_ref()?;
        let row = ROWS
            .iter()
            .find(|r| r.slots.iter().any(|s| s.id == edit.slot.id))?;
        Some(
            div()
                .absolute()
                .inset_0()
                .id("shortcut-overlay")
                .occlude()
                .flex()
                .items_center()
                .justify_center()
                .bg(self.theme.scrim())
                .child(
                    div()
                        .w(px(420.))
                        .pt(px(18.))
                        .px(px(24.))
                        .rounded(px(style::DIALOG_RADIUS))
                        .border_1()
                        .border_color(self.c(self.col().line))
                        .bg(self.c(self.col().elevated))
                        .shadow_lg()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(
                            div()
                                .flex()
                                .justify_between()
                                .items_center()
                                .child(self.dialog_title(row.title))
                                .child(self.close("close-shortcut-modal").size(px(28.)).on_click(
                                    cx.listener(|s, _, w, cx| {
                                        if let Some(editor) = s.editor_mut() {
                                            editor.edit = None;
                                            editor.search.focus_handle(cx).focus(w);
                                        }
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(self.shortcut_edit(row, editor, edit, cx))
                        .when(!editor.status.is_empty(), |d| {
                            d.child(
                                self.muted(editor.status.clone())
                                    .text_color(self.c(self.col().red)),
                            )
                        }),
                )
                .into_any_element(),
        )
    }

    fn shortcut_row(
        &self,
        row: &'static ShortcutRow,
        editor: &Editor,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let first = &row.slots[0];
        let custom = row
            .slots
            .iter()
            .any(|s| editor.draft.binding(s) != s.default);
        let tokens = if row.slots.len() == 1 {
            display_keys(editor.draft.binding(first))
        } else if custom {
            vec!["Custom bindings".to_owned()]
        } else {
            row.summary.split(" + ").map(str::to_owned).collect()
        };
        let selected = editor
            .edit
            .as_ref()
            .is_some_and(|e| row.slots.iter().any(|s| s.id == e.slot.id));
        div()
            .id(first.id)
            .group(first.id)
            .focusable()
            .tab_stop(true)
            .min_h(px(49.))
            .px_4()
            .py_2()
            .cursor_pointer()
            .border_1()
            .border_color(gpui::transparent_black())
            .hover(|d| d.bg(self.c(self.col().hover)))
            .focus(|d| d.border_color(self.c(self.col().accent)))
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().min_w_0().child(row.title))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .children(tokens.into_iter().map(|key| self.keycap(key))),
            )
            .child(
                Icon::new(IconName::ChevronRight)
                    .size(px(16.))
                    .text_color(self.theme.secondary()),
            )
            .when(selected, |b| b.bg(self.c(self.col().hover)))
            .on_click(cx.listener(move |s, _, _, cx| {
                if let Some(e) = s.editor_mut() {
                    e.edit = if selected {
                        None
                    } else {
                        Some(Edit::new(first))
                    };
                    e.status.clear();
                }
                cx.notify();
            }))
    }

    fn shortcut_edit(
        &self,
        row: &'static ShortcutRow,
        editor: &Editor,
        edit: &Edit,
        cx: &mut Context<Self>,
    ) -> Div {
        let slot = edit.slot;
        let owner = cx.entity().downgrade();
        let target = Button::new("shortcut-position")
            .label(slot.label())
            .icon(IconName::ChevronDown)
            .dropdown_menu(move |mut menu, _, _| {
                for choice in row.slots {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(choice.label())
                            .checked(choice.id == slot.id)
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |s, cx| {
                                    if let Some(e) = s.editor_mut() {
                                        e.edit = Some(Edit::new(choice));
                                    }
                                    cx.notify();
                                });
                            }),
                    );
                }
                menu
            });
        let key = edit
            .pending
            .as_deref()
            .unwrap_or_else(|| editor.draft.binding(slot));
        let label = if edit.recording {
            "Press a combination…".to_owned()
        } else {
            display_keys(key).join(" + ")
        };
        let note = if !edit.error.is_empty() {
            edit.error.as_str()
        } else if edit.recording {
            "Press Esc to cancel recording."
        } else {
            "Select the key combination to record a replacement."
        };
        let can_apply = edit.pending.is_some() && edit.error.is_empty() && !edit.recording;
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .when(row.slots.len() > 1, |d| d.child(target))
                    .child(
                        div()
                            .w_full()
                            .track_focus(&editor.recorder)
                            .key_context("TermViAIShortcutRecorder")
                            .child(
                                Button::new("record-shortcut")
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .px_3()
                                    .h(px(48.))
                                    .border_1()
                                    .rounded(px(8.))
                                    .cursor_pointer()
                                    .border_color(self.c(self.col().border_strong))
                                    .bg(self.c(self.col().code_bg))
                                    .child(
                                        div()
                                            .font_family("JetBrains Mono")
                                            .text_size(px(13.))
                                            .w(px(344.))
                                            .truncate()
                                            .child(label),
                                    )
                                    .when(edit.recording, |b| {
                                        b.border_color(self.c(self.col().accent))
                                    })
                                    .on_click(cx.listener(|s, _, w, cx| {
                                        if let Some(e) = s.editor_mut()
                                            && let Some(edit) = &mut e.edit
                                        {
                                            edit.recording = true;
                                            edit.pending = None;
                                            edit.error.clear();
                                            e.recorder.focus(w);
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .child(if edit.error.is_empty() {
                self.muted(note.to_owned())
            } else {
                self.info_line(note.to_owned(), self.c(self.col().red))
            })
            .child(
                div()
                    .flex()
                    .justify_end()
                    .items_center()
                    .gap_2()
                    .mt(px(16.))
                    .mx(px(-24.))
                    .px(px(24.))
                    .py(px(14.))
                    .border_t_1()
                    .border_color(self.c(self.col().line))
                    .child(
                        self.ghost_button("cancel-shortcut", "Cancel")
                            .on_click(cx.listener(|s, _, w, cx| {
                                if let Some(e) = s.editor_mut() {
                                    e.edit = None;
                                    e.search.focus_handle(cx).focus(w);
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("apply-shortcut")
                            .primary()
                            .w(px(64.))
                            .h(px(36.))
                            .text_size(px(13.))
                            .px_2()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("Apply"),
                            )
                            .disabled(!can_apply)
                            .on_click(cx.listener(|s, _, w, cx| {
                                if let Some(e) = s.editor_mut()
                                    && let Some(edit) = &e.edit
                                    && let Some(key) = &edit.pending
                                {
                                    match e.draft.assign(edit.slot, key) {
                                        Ok(()) => {
                                            e.edit = None;
                                            e.status.clear();
                                            e.search.focus_handle(cx).focus(w);
                                        }
                                        Err(err) => e.status = err.to_string(),
                                    }
                                }
                                cx.notify();
                            })),
                    ),
            )
    }
}
