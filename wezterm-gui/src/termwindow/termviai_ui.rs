//! Native TermViAI application chrome and local SSH library.
#[path = "termviai_auth.rs"]
mod auth_ui;
#[path = "termviai_forwarding.rs"]
mod forwarding_ui;
#[path = "termviai_monitor.rs"]
mod monitor_ui;
use super::box_model::*;
use super::render::corners::*;
use super::termviai_broadcast::{group_broadcasting, pane_broadcasting, toggle_participant};
use super::termviai_icons::Icon;
use super::termviai_layout::{
    pane_dividers, workspace_outline, BROADCAST_STATUS_HEIGHT, BROADCAST_TRAY_HEIGHT,
};
use super::termviai_motion::{frame_interval, Tween};
use super::termviai_theme::Theme;
use super::termviai_workspace::WorkspaceUi;
use super::{TermWindow, TermWindowNotif};
use crate::hosts::{
    new_credential_id, Authentication, Host, HostGroup, HostStore, Identity, KeyFile,
};
use crate::utilsprites::RenderMetrics;
use crate::workspaces::{SavedLayout, WorkspaceStore};
use anyhow::Context;
use config::{Dimension, DimensionContext};
use mux::localpane::LocalPane;
use mux::Mux;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use window::{
    Clipboard, CursorIcon, KeyCode, KeyEvent, Modifiers, MouseEvent, MouseEventKind, MousePress,
    WindowOps, WindowState,
};

const BG: &str = "#1c1d2b";
const SIDE: &str = "#232435";
const TOP: &str = "#171823";
const CARD: &str = "#292a3c";
const FIELD: &str = "#37394f";
const INK: &str = "#f1f2fa";
const MUTED: &str = "#9ca2ba";
const ACCENT: &str = "#aaa7cb";
const SIGNAL_BG: &str = "#414256";
const ICON_HOVER_BG: &str = "#5a5c76";
const SIGNAL_INK: &str = "#b5a2d8";
const RECONNECT: &str = "#89b4fa";
const SIDEBAR_WIDTH: f32 = 176.;
const MIN_WINDOW_WIDTH: usize = 720;
const MIN_WINDOW_HEIGHT: usize = 480;

pub(super) fn minimum_window_size() -> (usize, usize) {
    (MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT)
}

pub fn sidebar_width(config: &config::ConfigHandle, dpi: f32) -> f32 {
    if config.termviai_ui {
        SIDEBAR_WIDTH * dpi / 96.
    } else {
        0.
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Forwarding,
    Monitor,
    Hosts,
    Keys,
    NewTab,
    Terminal,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Action {
    Authenticate(usize, auth_ui::Command),
    Forward(forwarding_ui::Command),
    Monitor(monitor_ui::Command),
    ToggleSidebar,
    Hosts,
    Keys,
    Settings,
    Theme(Theme),
    ToggleCloseConfirmation,
    ToggleBellSound,
    TabMenu(usize),
    NewTab,
    AddTab,
    CloseNewTab,
    TabBroadcast(usize),
    ToggleTray,
    PrevMember,
    NextMember,
    RenameTab(usize),
    SaveWorkspace(usize),
    OpenSaved(String),
    RemoveSaved(String, u64),
    ConnectRecent(usize),
    RemoveRecent(usize, u64),
    DismissMenu,
    ConfirmDismiss,
    ConfirmCard,
    ConfirmCancel,
    ConfirmAccept,
    AddHost,
    AddGroup,
    AddHostMenu,
    GroupMenu(String),
    NewGroupHost,
    ExistingGroupHosts,
    DeleteGroup,
    PickHost(usize),
    AcceptHostPicker,
    CancelHostPicker,
    AddKey,
    EditKey(usize),
    DeleteKey,
    AddIdentity,
    EditIdentity(usize),
    DeleteIdentity,
    AuthMode(Authentication),
    KeySource(bool),
    AuthPicker,
    CloseAuthPicker,
    UseIdentity(usize),
    RevealPassword,
    Cancel,
    Save,
    Connect(usize),
    QuickConnect,
    HostMenu(usize),
    Field(usize),
    Search,
    Group(String),
    UseKey(usize),
    Tab(usize),
    CloseTab(usize),
    PrevTab,
    NextTab,
    PrevGroup,
    NextGroup,
    Minimize,
    Maximize,
    Close,
    Drag,
    Drawer,
    BroadcastAll,
    BroadcastNone,
    Member(usize),
    // Separate interaction identity from the tray member button for the same pane.
    PaneBroadcast(usize),
    ReconnectPane(usize),
    ReconnectGroup(usize),
    RemovePane(usize),
    FocusPane(usize),
    PaneError(usize),
    EditMenuHost,
    DuplicateHost,
    DeleteHost,
}
#[derive(Clone, Default)]
struct Input {
    value: String,
    cursor: usize,
    anchor: Option<usize>,
}
impl Input {
    fn new(value: String) -> Self {
        Self {
            cursor: value.chars().count(),
            value,
            anchor: None,
        }
    }
    fn selection(&self) -> Option<std::ops::Range<usize>> {
        self.anchor
            .filter(|a| *a != self.cursor)
            .map(|a| a.min(self.cursor)..a.max(self.cursor))
    }
    fn selected_text(&self) -> Option<String> {
        self.selection()
            .map(|r| self.value.chars().skip(r.start).take(r.len()).collect())
    }
    fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.value.chars().count();
    }
    fn move_to(&mut self, position: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = position.min(self.value.chars().count());
    }
    fn remove_selection(&mut self) -> bool {
        let range = self.selection();
        self.anchor = None;
        if let Some(range) = range {
            let mut chars: Vec<char> = self.value.chars().collect();
            self.cursor = range.start;
            chars.drain(range);
            self.value = chars.into_iter().collect();
            true
        } else {
            false
        }
    }
    fn insert(&mut self, text: &str) {
        self.remove_selection();
        let mut chars: Vec<char> = self.value.chars().collect();
        let added: Vec<char> = text
            .chars()
            .filter(|c| !c.is_control())
            .take(4096usize.saturating_sub(chars.len()))
            .collect();
        let n = added.len();
        chars.splice(self.cursor..self.cursor, added);
        self.cursor += n;
        self.value = chars.into_iter().collect();
    }
    fn delete(&mut self, back: bool) {
        if self.remove_selection() {
            return;
        }
        let mut chars: Vec<char> = self.value.chars().collect();
        if back && self.cursor > 0 {
            self.cursor -= 1;
            chars.remove(self.cursor);
        } else if !back && self.cursor < chars.len() {
            chars.remove(self.cursor);
        }
        self.value = chars.into_iter().collect();
    }
    fn display(&self, _focused: bool, capacity: usize) -> String {
        self.value.chars().take(capacity).collect()
    }
}

#[derive(Clone)]
struct InputPaint {
    masked: bool,
    input: Input,
    focused: bool,
}
impl InputPaint {
    fn rendered_value(&self) -> String {
        if self.masked {
            "•".repeat(self.input.value.chars().count())
        } else {
            self.input.value.clone()
        }
    }
}
struct InputHit {
    action: Action,
    x: f32,
    start: usize,
    positions: Vec<f32>,
}
impl InputHit {
    fn position(&self, x: f32) -> usize {
        let offset = x - self.x;
        self.start
            + self
                .positions
                .windows(2)
                .position(|pair| offset < (pair[0] + pair[1]) / 2.)
                .unwrap_or(self.positions.len().saturating_sub(1))
    }
}

// Shape with the same font and advances as the field renderer; no guessed
// eight-pixel character widths and no visible cursor glyph in the text.
fn text_positions(
    font: &wezterm_font::LoadedFont,
    text: &str,
    scale: f32,
) -> anyhow::Result<Vec<f32>> {
    let chars: Vec<usize> = text
        .char_indices()
        .map(|(byte, _)| byte)
        .chain(std::iter::once(text.len()))
        .collect();
    let glyphs = font.shape(
        text,
        || {},
        crate::customglyph::BlockKey::filter_out_synthetic,
        None,
        wezterm_bidi::Direction::LeftToRight,
        None,
        None,
    )?;
    let mut advances = std::collections::BTreeMap::<usize, f32>::new();
    for glyph in glyphs {
        *advances.entry(glyph.cluster as usize).or_default() +=
            glyph.x_advance.get() as f32 / scale;
    }
    let clusters: Vec<_> = advances.into_iter().collect();
    let mut positions = vec![0.; chars.len()];
    let mut x = 0.;
    for (index, (byte, advance)) in clusters.iter().enumerate() {
        let end = clusters.get(index + 1).map(|c| c.0).unwrap_or(text.len());
        let first = chars.partition_point(|b| b < byte);
        let last = chars.partition_point(|b| *b < end);
        for n in first..=last {
            positions[n] = x + advance * (n - first) as f32 / (last - first).max(1) as f32;
        }
        x += advance;
    }
    Ok(positions)
}
#[derive(Default)]
struct AuthForm {
    theme: Option<Theme>,
    theme_focus: bool,
    confirm_close_tabs: bool,
    audible_bell: bool,
    original_key: Option<KeyFile>,
    editing_identity: bool,
    original_identity: Option<Identity>,
    selected_identity: String,
    selected_key: String,
    mode: Authentication,
    keychain_key: bool,
    picker_open: bool,
    picker_scroll: usize,
    reveal: bool,
    confirm_delete: bool,
}

struct Form {
    new_group_parent: Option<String>,
    host_group_target: Option<(String, String)>,
    auth: AuthForm,
    fields: Vec<Input>,
    focus: usize,
    key: bool,
    original: Option<Host>,
    rename_tab: Option<usize>,
    settings: bool,
    first_row: usize,
    reveal_focus: bool,
}
// Use logical pixels so drawing and hit testing agree at every Windows DPI.
struct DrawerLayout {
    x: f32,
    width: f32,
    height: f32,
    rows: usize,
    footer: f32,
}
impl DrawerLayout {
    fn delete_y(&self) -> f32 {
        self.height - 148.
    }
    fn body_height(&self, form: &Form) -> f32 {
        if form.has_delete() {
            (self.delete_y() - 12. - 148.).max(78.)
        } else if form.settings {
            (self.footer + 8. - 148.).max(70.)
        } else if form.is_host() {
            (self.footer + 32. - 148.).max(70.)
        } else {
            self.rows as f32 * 70.
        }
    }
    fn new(width: f32, height: f32) -> Self {
        let drawer_width = 400_f32.min(width.max(0.));
        let footer = (height - 120.).max(210.);
        Self {
            x: width - drawer_width,
            width: drawer_width,
            height,
            rows: ((footer - 148.) / 70.).floor().max(1.) as usize,
            footer,
        }
    }
    fn for_form(width: f32, height: f32, host: bool) -> Self {
        let mut layout = Self::new(width, height);
        if host {
            layout.width = 440_f32.min(width.max(0.));
            layout.x = width - layout.width;
        }
        layout
    }
    fn capture_hits(&self, hits: &mut Vec<Hit>, width: f32) {
        // One outside click only dismisses the form, never activates a host below it.
        hits.retain(|hit| hit.y < 52.);
        hits.push(Hit {
            x: 0.,
            y: 52.,
            w: width,
            h: (self.height - 52.).max(0.),
            action: Action::Cancel,
        });
        hits.push(Hit {
            x: self.x,
            y: 52.,
            w: self.width,
            h: (self.height - 52.).max(0.),
            action: Action::Drawer,
        });
    }
}
impl Form {
    fn has_delete(&self) -> bool {
        self.auth.original_key.is_some() || self.auth.original_identity.is_some()
    }
    fn is_host(&self) -> bool {
        !self.key
            && !self.settings
            && self.rename_tab.is_none()
            && !self.auth.editing_identity
            && self.new_group_parent.is_none()
    }
    fn password_index(&self) -> Option<usize> {
        if self.auth.editing_identity {
            Some(2)
        } else if self.is_host() && self.auth.mode == Authentication::Password {
            Some(4)
        } else {
            None
        }
    }
    fn masked_password(&self) -> bool {
        self.password_index() == Some(self.focus) && !self.auth.reveal
    }

    fn visible_rows(&mut self, count: usize) -> std::ops::Range<usize> {
        let count = count.max(1);
        let max = self.fields.len().saturating_sub(count);
        if self.reveal_focus {
            if self.focus < self.first_row {
                self.first_row = self.focus;
            } else if self.focus >= self.first_row + count {
                self.first_row = self.focus + 1 - count;
            }
            self.reveal_focus = false;
        }
        self.first_row = self.first_row.min(max);
        self.first_row..(self.first_row + count).min(self.fields.len())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormRow {
    ThemeChoice(Theme),
    SettingsSection(bool),
    ThemeHint,
    CloseConfirmation,
    BellSound,
    Field(usize),
    Endpoint,
    AuthMode,
    KeySource,
    KeyInput,
    KeyPicker,
    Picker,
    KeyDetail,
    IdentitySummary,
    Hint,
    Gap,
}
impl FormRow {
    fn height(&self) -> f32 {
        match self {
            Self::ThemeChoice(_) => 60.,
            Self::SettingsSection(_) => 32.,
            Self::ThemeHint => 38.,
            Self::CloseConfirmation | Self::BellSound => 78.,
            Self::Field(_) | Self::Endpoint | Self::Picker => 78.,
            Self::AuthMode => 100.,
            Self::KeySource => 62.,
            Self::KeyInput | Self::KeyPicker => 54.,
            Self::KeyDetail => 38.,
            Self::IdentitySummary => 96.,
            Self::Hint => 30.,
            Self::Gap => 18.,
        }
    }
    fn contains_field(&self, index: usize) -> bool {
        matches!(self, Self::Field(i) if *i == index)
            || (*self == Self::Endpoint && matches!(index, 1 | 2))
            || (*self == Self::KeyInput && index == 5)
            || (*self == Self::CloseConfirmation && index == 2)
            || (*self == Self::BellSound && index == 3)
    }
}
impl Form {
    fn set_auth_mode(&mut self, mode: Authentication) {
        self.auth.mode = mode;
        self.auth.picker_open = false;
        self.auth.reveal = false;
        self.reveal_focus = false;
        if !self.focusable_fields().contains(&self.focus) {
            self.focus = match mode {
                Authentication::Password => 3,
                Authentication::Key => 7,
                Authentication::Identity => 6,
            };
        }
    }
    fn focusable_fields(&self) -> Vec<usize> {
        if !self.is_host() {
            return (0..self.fields.len()).collect();
        }
        let mut fields = vec![0, 1, 2];
        match self.auth.mode {
            Authentication::Password => fields.extend([3, 4]),
            Authentication::Key => {
                fields.push(7);
                if !self.auth.keychain_key {
                    fields.push(5);
                }
            }
            Authentication::Identity => {}
        }
        fields.push(6);
        fields
    }
    fn has_saved_password(&self) -> bool {
        self.auth.original_identity.is_some()
            || self
                .original
                .as_ref()
                .is_some_and(|h| !h.own_credential_ref().is_empty())
    }
    fn drawer_rows(&self, _store: &HostStore) -> Vec<FormRow> {
        if self.settings {
            let mut rows = vec![FormRow::SettingsSection(true)];
            rows.extend(Theme::ALL.map(FormRow::ThemeChoice));
            rows.extend([
                FormRow::ThemeHint,
                FormRow::SettingsSection(false),
                FormRow::Field(0),
                FormRow::Field(1),
                FormRow::CloseConfirmation,
                FormRow::BellSound,
            ]);
            return rows;
        }
        if !self.is_host() {
            return (0..self.fields.len()).map(FormRow::Field).collect();
        }
        let mut rows = vec![FormRow::Field(0), FormRow::Endpoint, FormRow::AuthMode];
        match self.auth.mode {
            Authentication::Password => rows.extend([
                FormRow::Field(3),
                FormRow::Field(4),
                FormRow::Hint,
                FormRow::Gap,
            ]),
            Authentication::Key => {
                rows.extend([FormRow::Field(7), FormRow::KeySource]);
                if self.auth.keychain_key {
                    rows.extend([FormRow::KeyPicker, FormRow::KeyDetail]);
                } else {
                    rows.extend([FormRow::KeyInput, FormRow::Gap]);
                }
            }
            Authentication::Identity => {
                rows.extend([FormRow::Picker, FormRow::IdentitySummary, FormRow::Hint])
            }
        }
        rows.push(FormRow::Field(6));
        rows
    }
    fn visible_drawer_rows(&mut self, rows: &[FormRow], height: f32) -> std::ops::Range<usize> {
        if !self.is_host() && !self.settings {
            return self.visible_rows((height / 78.).floor().max(1.) as usize);
        }
        let mut last_start = rows.len();
        let mut used = 0.;
        while last_start > 0 && used + rows[last_start - 1].height() <= height {
            last_start -= 1;
            used += rows[last_start].height();
        }
        self.first_row = self.first_row.min(last_start);
        if self.reveal_focus {
            if let Some(focus_row) = rows.iter().position(|row| row.contains_field(self.focus)) {
                if focus_row < self.first_row {
                    self.first_row = focus_row;
                }
                while rows[self.first_row..=focus_row]
                    .iter()
                    .map(FormRow::height)
                    .sum::<f32>()
                    > height
                {
                    self.first_row += 1;
                }
            }
            self.reveal_focus = false;
        }
        let mut end = self.first_row;
        let mut used = 0.;
        while end < rows.len() && used + rows[end].height() <= height {
            used += rows[end].height();
            end += 1;
        }
        self.first_row..end
    }
}

fn draw_form_field(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    x: f32,
    y: f32,
    width: f32,
    index: usize,
    label: &str,
    form: &Form,
    interactive: bool,
    hover: &Option<Action>,
) {
    let y = if label.is_empty() {
        y - 24.
    } else {
        tile(tiles, x, y, width, 20., label, SIDE, MUTED, false);
        y
    };
    let focused = form.focus == index;
    let password = form.password_index() == Some(index);
    if focused {
        tile(
            tiles,
            x - 1.,
            y + 23.,
            width + 2.,
            42.,
            "",
            ACCENT,
            INK,
            true,
        );
    }
    let input = &form.fields[index];
    let placeholder = if password {
        if form.has_saved_password() {
            "••••••••"
        } else {
            "Enter password"
        }
    } else if form.new_group_parent.is_some() && index == 0 {
        "e.g. Production"
    } else if form.is_host() && index == 5 {
        "C:\\Users\\you\\.ssh\\id_ed25519"
    } else if form.is_host() && index == 6 {
        "e.g. Development"
    } else {
        ""
    };
    button(
        tiles,
        hits,
        x,
        y + 24.,
        width,
        40.,
        placeholder,
        FIELD,
        Action::Field(index),
        hover,
    );
    let t = tiles.last_mut().unwrap();
    t.input = Some(InputPaint {
        masked: password && !form.auth.reveal,
        input: input.clone(),
        focused: focused && interactive,
    });
    if password {
        t.right_inset = 38.;
        if !input.value.is_empty() {
            button(
                tiles,
                hits,
                x + width - 40.,
                y + 27.,
                36.,
                34.,
                "",
                FIELD,
                Action::RevealPassword,
                hover,
            );
            let t = tiles.last_mut().unwrap();
            t.icon = Some(if form.auth.reveal {
                Icon::EyeOff
            } else {
                Icon::Eye
            });
            t.icon_size = 16.;
        }
    }
}

fn draw_auth_row(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    x: f32,
    y: f32,
    width: f32,
    row: FormRow,
    form: &Form,
    store: &HostStore,
    hover: &Option<Action>,
) -> Option<(f32, f32, f32, f32)> {
    match row {
        FormRow::AuthMode => {
            tile(tiles, x, y + 2., width, 1., "", FIELD, MUTED, false);
            tile(
                tiles,
                x,
                y + 20.,
                width,
                20.,
                "Authentication",
                SIDE,
                MUTED,
                false,
            );
            tile(tiles, x, y + 44., width, 48., "", TOP, INK, true);
            let step = (width - 8.) / 3.;
            for (i, (mode, label, icon)) in [
                (Authentication::Password, "Password", Icon::Lock),
                (Authentication::Key, "SSH Key", Icon::Key),
                (Authentication::Identity, "Identity", Icon::Identity),
            ]
            .iter()
            .copied()
            .enumerate()
            {
                let active = form.auth.mode == mode;
                button(
                    tiles,
                    hits,
                    x + 4. + i as f32 * step,
                    y + 48.,
                    step - 2.,
                    40.,
                    label,
                    if active { "#474159" } else { TOP },
                    Action::AuthMode(mode),
                    hover,
                );
                let t = tiles.last_mut().unwrap();
                t.icon = Some(icon);
                t.icon_size = 15.;
                t.fg = if active { SIGNAL_INK } else { MUTED };
            }
        }
        FormRow::KeySource => {
            tile(tiles, x, y, width, 20., "Private key", SIDE, MUTED, false);
            for (i, (keychain, label)) in [(false, "File path"), (true, "Keychain")]
                .iter()
                .copied()
                .enumerate()
            {
                button(
                    tiles,
                    hits,
                    x + i as f32 * 130.,
                    y + 24.,
                    126.,
                    34.,
                    label,
                    SIDE,
                    Action::KeySource(keychain),
                    hover,
                );
                let t = tiles.last_mut().unwrap();
                t.icon = Some(if keychain == form.auth.keychain_key {
                    Icon::RadioChecked
                } else {
                    Icon::Radio
                });
                t.icon_size = 15.;
                t.fg = if keychain == form.auth.keychain_key {
                    SIGNAL_INK
                } else {
                    MUTED
                };
            }
        }
        FormRow::Picker | FormRow::KeyPicker => {
            let identity = form.auth.mode == Authentication::Identity;
            let label = if identity {
                "Identity from Keychain"
            } else {
                "Private key"
            };
            let y = if identity {
                tile(tiles, x, y, width, 20., label, SIDE, MUTED, false);
                y
            } else {
                y - 24.
            };
            let text = if identity {
                store
                    .identities
                    .iter()
                    .find(|i| i.id == form.auth.selected_identity)
                    .map(|i| i.label.as_str())
                    .unwrap_or(if form.auth.selected_identity.is_empty() {
                        "Select an identity…"
                    } else {
                        "Identity unavailable"
                    })
            } else {
                store
                    .keys
                    .iter()
                    .find(|k| k.label == form.auth.selected_key)
                    .map(|k| k.label.as_str())
                    .unwrap_or(if form.auth.selected_key.is_empty() {
                        "Select a key…"
                    } else {
                        "Key unavailable"
                    })
            };
            button(
                tiles,
                hits,
                x,
                y + 24.,
                width,
                40.,
                text,
                FIELD,
                Action::AuthPicker,
                hover,
            );
            tiles.last_mut().unwrap().right_inset = 28.;
            tile(
                tiles,
                x + width - 32.,
                y + 32.,
                24.,
                24.,
                "",
                FIELD,
                MUTED,
                false,
            );
            let t = tiles.last_mut().unwrap();
            t.icon = Some(Icon::ChevronDown);
            t.icon_size = 14.;
            t.transparent = true;
            return Some((x, y + 24., width, 40.));
        }
        FormRow::IdentitySummary => {
            if let Some(identity) = store
                .identities
                .iter()
                .find(|i| i.id == form.auth.selected_identity)
            {
                tile(tiles, x, y, width, 84., "", SIDE, INK, true);
                let t = tiles.last_mut().unwrap();
                t.outline_width = 1.;
                t.fg = FIELD;
                for (n, (label, value)) in [
                    ("Username", identity.username.as_str()),
                    ("Password", "••••••••"),
                ]
                .iter()
                .copied()
                .enumerate()
                {
                    tile(
                        tiles,
                        x + 2.,
                        y + 8. + n as f32 * 32.,
                        110.,
                        28.,
                        label,
                        SIDE,
                        MUTED,
                        false,
                    );
                    tile(
                        tiles,
                        x + 120.,
                        y + 8. + n as f32 * 32.,
                        width - 134.,
                        28.,
                        value,
                        SIDE,
                        INK,
                        false,
                    );
                }
            }
        }
        FormRow::Hint => {
            let hint = if form.auth.mode == Authentication::Identity {
                "Uses this identity's username and password."
            } else if form.has_saved_password() {
                "Leave unchanged to keep the saved password."
            } else {
                "Password is saved with this host."
            };
            tile(tiles, x, y, width, 24., hint, SIDE, MUTED, false);
        }
        FormRow::KeyDetail => {
            if let Some(key) = store
                .keys
                .iter()
                .find(|k| k.label == form.auth.selected_key)
            {
                tile(tiles, x, y, width, 28., &key.path, SIDE, MUTED, false);
            }
        }
        _ => {}
    }
    None
}

fn draw_auth_picker(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    anchor: (f32, f32, f32, f32),
    bottom: f32,
    form: &mut Form,
    store: &HostStore,
    hover: &Option<Action>,
) {
    let (x, y, width, height) = anchor;
    let identity = form.auth.mode == Authentication::Identity;
    let count = if identity {
        store.identities.len()
    } else {
        store.keys.len()
    };
    let capacity = (((bottom - y - height - 8.).max(y - 148.) - 8.) / 40.)
        .floor()
        .clamp(1., 6.) as usize;
    let visible = count.max(1).min(capacity);
    let popup_height = visible as f32 * 40. + 8.;
    let top = if y + height + 4. + popup_height <= bottom {
        y + height + 4.
    } else {
        (y - popup_height - 4.).max(148.)
    };
    let start = tiles.len();
    hits.push(Hit {
        x: x - 24.,
        y: 52.,
        w: width + 48.,
        h: bottom,
        action: Action::CloseAuthPicker,
    });
    tile(tiles, x, top, width, popup_height, "", CARD, INK, true);
    form.auth.picker_scroll = form.auth.picker_scroll.min(count.saturating_sub(visible));
    if count == 0 {
        tile(
            tiles,
            x + 4.,
            top + 4.,
            width - 8.,
            40.,
            if identity {
                "No identities in Keychain"
            } else {
                "No keys in Keychain"
            },
            CARD,
            MUTED,
            false,
        );
    }
    for (row, i) in (form.auth.picker_scroll..count).take(visible).enumerate() {
        let (text, selected, action) = if identity {
            let item = &store.identities[i];
            (
                format!("{} · {}", item.label, item.username),
                item.id == form.auth.selected_identity,
                Action::UseIdentity(i),
            )
        } else {
            let item = &store.keys[i];
            (
                item.label.clone(),
                item.label == form.auth.selected_key,
                Action::UseKey(i),
            )
        };
        button(
            tiles,
            hits,
            x + 4.,
            top + 4. + row as f32 * 40.,
            width - 8.,
            38.,
            text,
            if selected { "#474159" } else { CARD },
            action,
            hover,
        );
        if selected {
            tiles.last_mut().unwrap().fg = SIGNAL_INK;
        }
    }
    if count > visible {
        let track = popup_height - 12.;
        let thumb = (track * visible as f32 / count as f32).max(12.);
        let sy =
            top + 6. + (track - thumb) * form.auth.picker_scroll as f32 / (count - visible) as f32;
        tile(tiles, x + width - 5., sy, 2., thumb, "", MUTED, MUTED, true);
    }
    for t in &mut tiles[start..] {
        t.zindex = 44;
    }
}

#[derive(Clone)]
enum HostLibraryRow {
    Heading(&'static str, usize),
    Groups(Vec<crate::hosts::HostGroup>),
    Hosts(Vec<(usize, Host)>),
    Empty,
}
impl HostLibraryRow {
    fn height(&self) -> f32 {
        match self {
            Self::Heading(..) => 36.,
            Self::Groups(_) => 90.,
            Self::Hosts(_) => 100.,
            Self::Empty => 140.,
        }
    }
}
fn host_library_rows(
    store: &HostStore,
    group: &str,
    query: &str,
    columns: usize,
) -> Vec<HostLibraryRow> {
    let mut rows = vec![];
    let columns = columns.max(1);
    if query.is_empty() {
        let groups: Vec<_> = store.child_groups(group).into_iter().cloned().collect();
        if !groups.is_empty() {
            rows.push(HostLibraryRow::Heading("Groups", groups.len()));
            rows.extend(
                groups
                    .chunks(columns)
                    .map(|chunk| HostLibraryRow::Groups(chunk.to_vec())),
            );
        }
    }
    let query = query.to_lowercase();
    let hosts: Vec<_> = store
        .hosts
        .iter()
        .enumerate()
        .filter(|(_, h)| {
            store.host_in_group(h, group)
                && format!(
                    "{} {} {} {}",
                    h.label,
                    h.address,
                    h.username,
                    store.group_path(store.host_group_id(h))
                )
                .to_lowercase()
                .contains(&query)
        })
        .map(|(i, h)| (i, h.clone()))
        .collect();
    rows.push(HostLibraryRow::Heading(
        if query.is_empty() {
            "Hosts"
        } else {
            "Search results"
        },
        hosts.len(),
    ));
    rows.extend(
        hosts
            .chunks(columns)
            .map(|chunk| HostLibraryRow::Hosts(chunk.to_vec())),
    );
    if hosts.is_empty() {
        rows.push(HostLibraryRow::Empty);
    }
    rows
}
fn host_library_visible(
    rows: &[HostLibraryRow],
    first: usize,
    height: f32,
) -> (std::ops::Range<usize>, usize) {
    let mut max = rows.len();
    let mut used = 0.;
    while max > 0 && used + rows[max - 1].height() <= height {
        max -= 1;
        used += rows[max].height();
    }
    let start = first.min(max.min(rows.len().saturating_sub(1)));
    let mut end = start;
    used = 0.;
    while end < rows.len() && used + rows[end].height() <= height {
        used += rows[end].height();
        end += 1;
    }
    (start..end, max)
}

fn draw_group_breadcrumbs(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    ui: &mut TermviaiUi,
    x: f32,
    y: f32,
    width: f32,
    hover: &Option<Action>,
) {
    let trail = ui.store.group_trail(&ui.group);
    if trail.is_empty() {
        tile(tiles, x - 12., y, width, 30., "All Hosts", BG, INK, false);
        return;
    }
    let root_width = tray_label_width("All Hosts") + 12.;
    let root_end = root_width - 6.;
    button(
        tiles,
        hits,
        x - 6.,
        y,
        root_width,
        30.,
        "All Hosts",
        BG,
        Action::Group(String::new()),
        hover,
    );
    let t = tiles.last_mut().unwrap();
    t.fg = RECONNECT;
    t.text_padding = 6.;
    let widths: Vec<f32> = trail
        .iter()
        .map(|g| (tray_label_width(&g.name) + 34.).clamp(48., 200.))
        .collect();
    let overflow = widths.iter().sum::<f32>() > width - root_end;
    let budget = (width - root_end - if overflow { 64. } else { 0. }).max(60.);
    let mut max_start = trail.len();
    let mut used = 0.;
    while max_start > 0 && used + widths[max_start - 1].min(budget) <= budget {
        max_start -= 1;
        used += widths[max_start].min(budget);
    }
    ui.group_scroll = ui.group_scroll.min(max_start);
    let mut offset = root_end;
    let mut end = ui.group_scroll;
    for (i, group) in trail.iter().enumerate().skip(ui.group_scroll) {
        let w = widths[i].min(budget);
        if offset - root_end + w > budget {
            break;
        }
        tile(tiles, x + offset, y, 22., 30., "", BG, "#b4b8cd", false);
        tiles.last_mut().unwrap().icon = Some(Icon::ChevronRight);
        tiles.last_mut().unwrap().icon_size = 18.;
        let label = tray_label(&group.name, (w - 34.).max(16.));
        if group.id == ui.group {
            tile(
                tiles,
                x + offset + 22.,
                y,
                w - 22.,
                30.,
                label,
                BG,
                INK,
                false,
            );
        } else {
            button(
                tiles,
                hits,
                x + offset + 22.,
                y,
                w - 22.,
                30.,
                label,
                BG,
                Action::Group(group.id.clone()),
                hover,
            );
            let t = tiles.last_mut().unwrap();
            t.fg = RECONNECT;
        }
        tiles.last_mut().unwrap().text_padding = 6.;
        offset += w;
        end = i + 1;
    }
    if overflow {
        if ui.group_scroll > 0 {
            button(
                tiles,
                hits,
                x + width - 60.,
                y,
                28.,
                30.,
                "",
                CARD,
                Action::PrevGroup,
                hover,
            );
        }
        if end < trail.len() {
            button(
                tiles,
                hits,
                x + width - 28.,
                y,
                28.,
                30.,
                "",
                CARD,
                Action::NextGroup,
                hover,
            );
        }
    }
}

fn draw_host_library(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    ui: &mut TermviaiUi,
    x: f32,
    y: f32,
    width: f32,
    bottom: f32,
    columns: usize,
    hover: &Option<Action>,
) {
    if !ui.group.is_empty() && ui.store.group(&ui.group).is_none() {
        ui.navigate_group(String::new());
    }
    draw_group_breadcrumbs(
        tiles,
        hits,
        ui,
        x,
        y,
        width - if ui.group.is_empty() { 0. } else { 40. },
        hover,
    );
    if !ui.group.is_empty() {
        button(
            tiles,
            hits,
            x + width - 30.,
            y,
            30.,
            30.,
            "",
            BG,
            Action::GroupMenu(ui.group.clone()),
            hover,
        );
        let t = tiles.last_mut().unwrap();
        t.transparent = true;
        t.fg = MUTED;
    }
    let top = y + 48.;
    let rows = host_library_rows(&ui.store, &ui.group, &ui.query.value, columns);
    let (visible, max) = host_library_visible(&rows, ui.scroll, bottom - top);
    ui.scroll = visible.start;
    ui.max_scroll = max;
    let cardw = (width - 12. * (columns - 1) as f32) / columns as f32;
    let mut cy = top;
    for row in &rows[visible] {
        match row {
            HostLibraryRow::Heading(label, count) => tile(
                tiles,
                x - 12.,
                cy,
                width,
                24.,
                format!("{label}  {count}"),
                BG,
                MUTED,
                false,
            ),
            HostLibraryRow::Groups(groups) => {
                for (column, group) in groups.iter().enumerate() {
                    let gx = x + column as f32 * (cardw + 12.);
                    button(
                        tiles,
                        hits,
                        gx,
                        cy,
                        cardw,
                        78.,
                        "",
                        CARD,
                        Action::Group(group.id.clone()),
                        hover,
                    );
                    tile(
                        tiles,
                        gx + 12.,
                        cy + 24.,
                        28.,
                        28.,
                        "",
                        CARD,
                        SIGNAL_INK,
                        false,
                    );
                    let t = tiles.last_mut().unwrap();
                    t.icon = Some(Icon::Folder);
                    t.icon_size = 24.;
                    t.transparent = true;
                    let count = ui
                        .store
                        .hosts
                        .iter()
                        .filter(|h| ui.store.host_in_group(h, &group.id))
                        .count();
                    let subgroups = ui.store.child_groups(&group.id).len();
                    tile(
                        tiles,
                        gx + 40.,
                        cy + 14.,
                        cardw - 80.,
                        24.,
                        &group.name,
                        CARD,
                        INK,
                        false,
                    );
                    tiles.last_mut().unwrap().transparent = true;
                    tile(
                        tiles,
                        gx + 40.,
                        cy + 40.,
                        cardw - 80.,
                        24.,
                        if subgroups > 0 {
                            format!(
                                "{count} {} · {subgroups} {}",
                                if count == 1 { "host" } else { "hosts" },
                                if subgroups == 1 { "group" } else { "groups" }
                            )
                        } else {
                            format!("{count} {}", if count == 1 { "host" } else { "hosts" })
                        },
                        CARD,
                        MUTED,
                        false,
                    );
                    tiles.last_mut().unwrap().transparent = true;
                    button(
                        tiles,
                        hits,
                        gx + cardw - 36.,
                        cy + 24.,
                        30.,
                        30.,
                        "",
                        CARD,
                        Action::GroupMenu(group.id.clone()),
                        hover,
                    );
                    let t = tiles.last_mut().unwrap();
                    t.transparent = true;
                    t.fg = MUTED;
                }
            }
            HostLibraryRow::Hosts(hosts) => {
                for (column, (index, host)) in hosts.iter().enumerate() {
                    let hx = x + column as f32 * (cardw + 12.);
                    button(
                        tiles,
                        hits,
                        hx,
                        cy,
                        cardw,
                        88.,
                        "",
                        CARD,
                        Action::Connect(*index),
                        hover,
                    );
                    tile(tiles, hx + 12., cy + 29., 28., 28., "", CARD, MUTED, false);
                    let t = tiles.last_mut().unwrap();
                    t.icon = Some(Icon::Hosts);
                    t.icon_size = 23.;
                    t.transparent = true;
                    for (line, text) in [
                        host.label.clone(),
                        host.endpoint(),
                        format!(
                            "ssh · {}",
                            if host.username.is_empty() {
                                "default user"
                            } else {
                                &host.username
                            }
                        ),
                    ]
                    .iter()
                    .enumerate()
                    {
                        tile(
                            tiles,
                            hx + 40.,
                            cy + 9. + line as f32 * 23.,
                            cardw - 78.,
                            24.,
                            text,
                            CARD,
                            if line == 0 { INK } else { MUTED },
                            false,
                        );
                        tiles.last_mut().unwrap().transparent = true;
                    }
                    button(
                        tiles,
                        hits,
                        hx + cardw - 34.,
                        cy + 29.,
                        26.,
                        30.,
                        "",
                        CARD,
                        Action::HostMenu(*index),
                        hover,
                    );
                    tiles.last_mut().unwrap().transparent = true;
                }
            }
            HostLibraryRow::Empty => {
                let text = if !ui.query.value.is_empty() {
                    "No matching hosts"
                } else if !ui.group.is_empty() {
                    "No hosts in this group"
                } else {
                    "Add your first SSH host to get started."
                };
                tile(tiles, x, cy + 12., width, 36., text, BG, MUTED, false);
                if !ui.group.is_empty() && ui.query.value.is_empty() {
                    tile(
                        tiles,
                        x,
                        cy + 44.,
                        width,
                        28.,
                        "Create a host or add one from your library.",
                        BG,
                        MUTED,
                        false,
                    );
                    button(
                        tiles,
                        hits,
                        x,
                        cy + 84.,
                        130.,
                        38.,
                        "New Host",
                        FIELD,
                        Action::NewGroupHost,
                        hover,
                    );
                    button(
                        tiles,
                        hits,
                        x + 142.,
                        cy + 84.,
                        (width - 142.).min(220.),
                        38.,
                        "Add Existing Hosts",
                        FIELD,
                        Action::ExistingGroupHosts,
                        hover,
                    );
                }
            }
        }
        cy += row.height();
    }
}

fn draw_new_group(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    form: &Form,
    store: &HostStore,
    width: f32,
    height: f32,
    error: &str,
    interactive: bool,
    progress: f32,
    hover: &Option<Action>,
) {
    let w = 440_f32.min(width - 32.);
    let h = if error.is_empty() { 278_f32 } else { 328_f32 }.min(height - 84.);
    let x = (width - w) / 2.;
    let y = 52. + (height - 52. - h) / 2. + 10. * (1. - progress);
    let fw = w - 48.;
    hits.retain(|hit| hit.y < 52.);
    hits.push(Hit {
        x: 0.,
        y: 52.,
        w: width,
        h: height - 52.,
        action: Action::Cancel,
    });
    hits.push(Hit {
        x,
        y,
        w,
        h,
        action: Action::Drawer,
    });
    tile(tiles, 0., 52., width, height - 52., "", TOP, INK, false);
    tiles.last_mut().unwrap().opacity = 0.78 * progress;
    tile(tiles, x, y, w, h, "", SIDE, INK, true);
    tile(
        tiles,
        x + 12.,
        y + 20.,
        fw,
        32.,
        "New Group",
        SIDE,
        INK,
        false,
    );
    tiles.last_mut().unwrap().icon = Some(Icon::FolderPlus);
    button(
        tiles,
        hits,
        x + w - 48.,
        y + 20.,
        24.,
        28.,
        "",
        SIDE,
        Action::Cancel,
        hover,
    );
    let t = tiles.last_mut().unwrap();
    t.icon = Some(Icon::Close);
    t.transparent = true;
    t.fg = MUTED;
    let parent = form.new_group_parent.as_deref().unwrap_or("");
    let full = if parent.is_empty() {
        "All Hosts".into()
    } else {
        format!("All Hosts / {}", store.group_path(parent))
    };
    tile(
        tiles,
        x + 12.,
        y + 62.,
        fw + 24.,
        24.,
        tray_label(&full, fw),
        SIDE,
        MUTED,
        false,
    );
    draw_form_field(
        tiles,
        hits,
        x + 24.,
        y + 104.,
        fw,
        0,
        "Name",
        form,
        interactive,
        hover,
    );
    if !error.is_empty() {
        for (i, line) in dialog_lines(error, (fw / 8.) as usize)
            .into_iter()
            .take(2)
            .enumerate()
        {
            tile(
                tiles,
                x + 12.,
                y + 186. + i as f32 * 22.,
                fw + 24.,
                22.,
                line,
                SIDE,
                "#ed8193",
                false,
            );
        }
    }
    button(
        tiles,
        hits,
        x + w - 224.,
        y + h - 62.,
        94.,
        38.,
        "Cancel",
        FIELD,
        Action::Cancel,
        hover,
    );
    tiles.last_mut().unwrap().icon = None;
    button(
        tiles,
        hits,
        x + w - 120.,
        y + h - 62.,
        96.,
        38.,
        "Save",
        FIELD,
        Action::Save,
        hover,
    );
    tiles.last_mut().unwrap().icon = None;
}

fn draw_group_actions(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    menu: &GroupMenu,
    width: f32,
    height: f32,
    hover: &Option<Action>,
) {
    let w = 228_f32.min(width - 16.);
    let h = if menu.add_only { 92. } else { 144. };
    let x = (menu.x - w).clamp(8., (width - w - 8.).max(8.));
    let y = menu.y.min(height - h - 8.).max(52.);
    hits.clear();
    hits.push(Hit {
        x: 0.,
        y: 0.,
        w: width,
        h: height,
        action: Action::DismissMenu,
    });
    hits.push(Hit {
        x,
        y,
        w,
        h,
        action: Action::Drawer,
    });
    let start = tiles.len();
    tile(tiles, x, y, w, h, "", SIDE, INK, true);
    button(
        tiles,
        hits,
        x + 6.,
        y + 6.,
        w - 12.,
        36.,
        "New Host",
        SIDE,
        Action::NewGroupHost,
        hover,
    );
    button(
        tiles,
        hits,
        x + 6.,
        y + 46.,
        w - 12.,
        36.,
        "Add Existing Hosts",
        SIDE,
        Action::ExistingGroupHosts,
        hover,
    );
    if !menu.add_only {
        tile(
            tiles,
            x + 12.,
            y + 89.,
            w - 24.,
            1.,
            "",
            FIELD,
            MUTED,
            false,
        );
        button(
            tiles,
            hits,
            x + 6.,
            y + 100.,
            w - 12.,
            36.,
            "Delete Group",
            SIDE,
            Action::DeleteGroup,
            hover,
        );
        tiles.last_mut().unwrap().fg = "#ed8193";
    }
    for t in &mut tiles[start..] {
        t.zindex = 60;
    }
}

fn draw_host_picker(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    picker: &mut HostPicker,
    store: &HostStore,
    width: f32,
    height: f32,
    error: &str,
    hover: &Option<Action>,
) {
    let w = 440_f32.min(width - 32.);
    let h = (260. + picker.candidates.len().min(6) as f32 * 64.).min(height - 84.);
    let x = (width - w) / 2.;
    let y = 52. + (height - 52. - h) / 2.;
    let inner = w - 48.;
    let footer = y + h - 62.;
    let list_top = y + 148.;
    let list_bottom = footer - if error.is_empty() { 14. } else { 58. };
    let rows = ((list_bottom - list_top) / 64.).floor().max(1.) as usize;
    picker.scroll = picker
        .scroll
        .min(picker.candidates.len().saturating_sub(rows));
    let start = tiles.len();
    hits.clear();
    hits.push(Hit {
        x: 0.,
        y: 52.,
        w: width,
        h: height - 52.,
        action: Action::CancelHostPicker,
    });
    hits.push(Hit {
        x,
        y,
        w,
        h,
        action: Action::Drawer,
    });
    tile(tiles, 0., 52., width, height - 52., "", TOP, INK, false);
    tiles.last_mut().unwrap().opacity = 0.78;
    tile(tiles, x, y, w, h, "", SIDE, INK, true);
    tile(
        tiles,
        x + 12.,
        y + 20.,
        inner,
        32.,
        "Add Existing Hosts",
        SIDE,
        INK,
        false,
    );
    tiles.last_mut().unwrap().icon = Some(Icon::ListPlus);
    button(
        tiles,
        hits,
        x + w - 48.,
        y + 20.,
        24.,
        28.,
        "",
        SIDE,
        Action::CancelHostPicker,
        hover,
    );
    let t = tiles.last_mut().unwrap();
    t.transparent = true;
    t.fg = MUTED;
    let path = if picker.target.is_empty() {
        "All Hosts".into()
    } else {
        format!("All Hosts / {}", store.group_path(&picker.target))
    };
    tile(
        tiles,
        x + 12.,
        y + 62.,
        inner + 24.,
        24.,
        tray_label(&format!("To · {path}"), inner),
        SIDE,
        MUTED,
        false,
    );
    for (i, text) in ["Hosts in another group will be moved", "to this group."]
        .iter()
        .enumerate()
    {
        tile(
            tiles,
            x + 12.,
            y + 96. + i as f32 * 20.,
            inner + 24.,
            22.,
            *text,
            SIDE,
            MUTED,
            false,
        );
    }
    if picker.candidates.is_empty() {
        tile(
            tiles,
            x + 12.,
            list_top,
            inner + 24.,
            32.,
            "All hosts are already in this group.",
            SIDE,
            MUTED,
            false,
        );
    }
    for (row, (index, (host, path))) in picker
        .candidates
        .iter()
        .enumerate()
        .skip(picker.scroll)
        .take(rows)
        .enumerate()
    {
        let cy = list_top + row as f32 * 64.;
        let selected = picker.selected.contains(&index);
        button(
            tiles,
            hits,
            x + 24.,
            cy,
            inner,
            56.,
            "",
            if picker.focus == index { FIELD } else { CARD },
            Action::PickHost(index),
            hover,
        );
        let t = tiles.last_mut().unwrap();
        t.icon = None;
        tile(
            tiles,
            x + 34.,
            cy + 17.,
            22.,
            22.,
            "",
            CARD,
            if selected { SIGNAL_INK } else { MUTED },
            false,
        );
        let t = tiles.last_mut().unwrap();
        t.transparent = true;
        t.icon = Some(if selected {
            Icon::CheckboxChecked
        } else {
            Icon::Checkbox
        });
        tile(
            tiles,
            x + 58.,
            cy + 4.,
            inner - 44.,
            24.,
            &host.label,
            CARD,
            INK,
            false,
        );
        tiles.last_mut().unwrap().transparent = true;
        let path = if path.is_empty() { "Ungrouped" } else { path };
        tile(
            tiles,
            x + 58.,
            cy + 29.,
            inner - 44.,
            22.,
            format!("{path} · {}", host.endpoint()),
            CARD,
            MUTED,
            false,
        );
        tiles.last_mut().unwrap().transparent = true;
    }
    if picker.candidates.len() > rows {
        let track = rows as f32 * 64. - 8.;
        let thumb = (track * rows as f32 / picker.candidates.len() as f32).max(12.);
        let offset =
            (track - thumb) * picker.scroll as f32 / (picker.candidates.len() - rows) as f32;
        tile(
            tiles,
            x + w - 16.,
            list_top + offset,
            3.,
            thumb,
            "",
            MUTED,
            MUTED,
            true,
        );
    }
    if !error.is_empty() {
        for (i, line) in dialog_lines(error, (inner / 8.) as usize)
            .into_iter()
            .take(2)
            .enumerate()
        {
            tile(
                tiles,
                x + 12.,
                footer - 50. + i as f32 * 22.,
                inner + 24.,
                22.,
                line,
                SIDE,
                "#ed8193",
                false,
            );
        }
    }
    button(
        tiles,
        hits,
        x + w - 252.,
        footer,
        94.,
        38.,
        "Cancel",
        FIELD,
        Action::CancelHostPicker,
        hover,
    );
    tiles.last_mut().unwrap().icon = None;
    let label = if picker.selected.is_empty() {
        "Add Hosts".into()
    } else {
        format!("Add Hosts ({})", picker.selected.len())
    };
    if picker.selected.is_empty() {
        tile(
            tiles,
            x + w - 148.,
            footer,
            124.,
            38.,
            label,
            FIELD,
            MUTED,
            true,
        );
        tiles.last_mut().unwrap().content_centered = true;
    } else {
        button(
            tiles,
            hits,
            x + w - 148.,
            footer,
            124.,
            38.,
            label,
            FIELD,
            Action::AcceptHostPicker,
            hover,
        );
        tiles.last_mut().unwrap().icon = None;
    }
    // Keyboard focus remains visible on the two footer controls.
    if picker.focus >= picker.candidates.len() {
        let focus_x = if picker.focus == picker.candidates.len() {
            x + w - 252.
        } else {
            x + w - 148.
        };
        tile(
            tiles,
            focus_x,
            footer + 36.,
            if picker.focus == picker.candidates.len() {
                94.
            } else {
                124.
            },
            2.,
            "",
            ACCENT,
            ACCENT,
            false,
        );
    }
    for t in &mut tiles[start..] {
        t.zindex = 68;
    }
}

fn draw_group_delete(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    prompt: &super::termviai_confirm::ClosePrompt,
    width: f32,
    height: f32,
    progress: f32,
    focused_confirm: bool,
    hover: &Option<Action>,
) {
    let w = 440_f32.min(width - 32.);
    let h = 348_f32.min(height - 84.);
    let x = (width - w) / 2.;
    let y = 52. + (height - 52. - h) / 2. + 10. * (1. - progress);
    let start = tiles.len();
    hits.clear();
    hits.push(Hit {
        x: 0.,
        y: 0.,
        w: width,
        h: height,
        action: Action::ConfirmDismiss,
    });
    hits.push(Hit {
        x,
        y,
        w,
        h,
        action: Action::ConfirmCard,
    });
    tile(tiles, 0., 52., width, height - 52., "", TOP, INK, false);
    tiles.last_mut().unwrap().opacity = 0.78;
    tile(tiles, x, y, w, h, "", SIDE, INK, true);
    tile(
        tiles,
        x + 12.,
        y + 20.,
        w - 72.,
        32.,
        "Delete Group",
        SIDE,
        INK,
        false,
    );
    tiles.last_mut().unwrap().icon = Some(Icon::Trash);
    button(
        tiles,
        hits,
        x + w - 48.,
        y + 20.,
        24.,
        28.,
        "",
        SIDE,
        Action::ConfirmCancel,
        hover,
    );
    let t = tiles.last_mut().unwrap();
    t.icon = Some(Icon::Close);
    t.transparent = true;
    t.fg = MUTED;
    tile(
        tiles,
        x + 12.,
        y + 70.,
        w - 24.,
        28.,
        format!("Delete {}?", prompt.summary),
        SIDE,
        INK,
        false,
    );
    tile(
        tiles,
        x + 24.,
        y + 112.,
        w - 48.,
        132.,
        "",
        CARD,
        MUTED,
        true,
    );
    for (i, line) in prompt
        .detail
        .lines()
        .flat_map(|line| dialog_lines(line, ((w - 72.) / 8.) as usize))
        .take(5)
        .enumerate()
    {
        tile(
            tiles,
            x + 26.,
            y + 120. + i as f32 * 23.,
            w - 52.,
            24.,
            line,
            CARD,
            if i == 0 { INK } else { MUTED },
            false,
        );
    }
    let fy = y + h - 62.;
    for (bx, bw, label, action, focused) in [
        (
            x + w - 270.,
            94.,
            "Cancel",
            Action::ConfirmCancel,
            !focused_confirm,
        ),
        (
            x + w - 166.,
            142.,
            "Delete Group",
            Action::ConfirmAccept,
            focused_confirm,
        ),
    ] {
        if focused {
            tile(tiles, bx - 2., fy - 2., bw + 4., 42., "", ACCENT, INK, true);
        }
        button(tiles, hits, bx, fy, bw, 38., label, FIELD, action, hover);
    }
    for t in &mut tiles[start..] {
        t.zindex = 72;
        t.opacity *= progress;
    }
}

fn hit_action(hits: &[Hit], x: f32, y: f32) -> Option<Action> {
    hits.iter()
        .rev()
        .find(|h| x >= h.x && x < h.x + h.w && y >= h.y && y < h.y + h.h)
        .map(|h| h.action.clone())
}
#[derive(Clone)]
struct Hit {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: Action,
}
struct Tile {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: String,
    bg: &'static str,
    fg: &'static str,
    rounded: bool,
    icon: Option<Icon>,
    icon_size: f32,
    corner_radius: f32,
    outline_width: f32,
    action: Option<Action>,
    right_inset: f32,
    text_padding: f32,
    text_size: Option<u16>,
    text_bold: bool,
    text_centered: bool,
    content_centered: bool,
    text_right_aligned: bool,
    border_color: Option<&'static str>,
    opacity: f32,
    transparent: bool,
    zindex: i8,
    input: Option<InputPaint>,
}

type HoverKey = (Action, [u32; 4]);

impl Tile {
    fn hover_key(&self) -> Option<HoverKey> {
        self.action.clone().map(|action| {
            (
                action,
                [
                    self.x.to_bits(),
                    self.y.to_bits(),
                    self.w.to_bits(),
                    self.h.to_bits(),
                ],
            )
        })
    }

    fn hovered_by(&self, hit: Option<&Hit>) -> bool {
        let Some(hit) = hit else {
            return false;
        };
        // Only actual child controls retain the container's visual hover.
        // Matching IDs alone would also light up a separate breadcrumb/menu.
        if hit.x < self.x
            || hit.y < self.y
            || hit.x + hit.w > self.x + self.w
            || hit.y + hit.h > self.y + self.h
        {
            return false;
        }
        match (&self.action, &hit.action) {
            (Some(parent), child) if parent == child => true,
            (
                Some(Action::Tab(parent)),
                Action::CloseTab(child)
                | Action::TabBroadcast(child)
                | Action::ReconnectGroup(child)
                | Action::TabMenu(child),
            ) => parent == child,
            (Some(Action::NewTab), Action::CloseNewTab) => !self.text.is_empty(),
            (Some(Action::Group(parent)), Action::GroupMenu(child)) => parent == child,
            (Some(Action::Connect(parent)), Action::HostMenu(child)) => parent == child,
            (
                Some(Action::Monitor(monitor_ui::Command::Host(a))),
                Action::Monitor(
                    monitor_ui::Command::Menu(b)
                    | monitor_ui::Command::Pause(b)
                    | monitor_ui::Command::Retry(b),
                ),
            ) => a == b,
            (
                Some(Action::Forward(forwarding_ui::Command::Details(a))),
                Action::Forward(
                    forwarding_ui::Command::Menu(b)
                    | forwarding_ui::Command::Start(b)
                    | forwarding_ui::Command::Stop(b),
                ),
            ) => a == b,
            (Some(Action::OpenSaved(parent)), Action::RemoveSaved(child, _)) => parent == child,
            (Some(Action::ConnectRecent(parent)), Action::RemoveRecent(child, _)) => {
                parent == child
            }
            _ => false,
        }
    }
}

struct GroupMenu {
    group: Option<HostGroup>,
    add_only: bool,
    x: f32,
    y: f32,
}

struct HostPicker {
    target: String,
    candidates: Vec<(Host, String)>,
    selected: HashSet<usize>,
    scroll: usize,
    focus: usize,
}

pub struct TermviaiUi {
    auth: auth_ui::AuthUi,
    monitor: monitor_ui::MonitorUi,
    forward: forwarding_ui::ForwardUi,
    pub page: Page,
    store: HostStore,
    query: Input,
    search_focus: bool,
    group: String,
    group_scroll: usize,
    form: Option<Form>,
    closing_form: Option<Form>,
    drawer_motion: Tween,
    page_motion: Tween,
    sidebar_expanded: bool,
    sidebar_motion: Tween,
    sidebar_layout_pixels: usize,
    dock_motion: Tween,
    dock_preview: Option<super::termviai_dock::Rect>,
    painted_page: Page,
    hover_motion: HashMap<HoverKey, Tween>,
    pub(super) error: String,
    pub(super) terminal_errors: HashMap<usize, String>,
    pub(super) tab_drag: Option<super::termviai_tab_drag::TabDrag>,
    hits: Vec<Hit>,
    input_hits: Vec<InputHit>,
    input_drag: Option<Action>,
    host_menu: Option<(Host, f32, f32)>,
    group_menu: Option<GroupMenu>,
    host_picker: Option<HostPicker>,
    scroll: usize,
    max_scroll: usize,
    tab_scroll: usize,
    generation: u64,
    hover: Option<Action>,
    hover_started: Instant,
    pressed: Option<Action>,
    pub(super) connecting: bool,
    pub(super) workspace: WorkspaceUi,
    pub(super) new_tab_open: bool,
    tab_menu: Option<(usize, f32, f32)>,
    tray_expanded: bool,
    pub(super) tray_grouped: bool,
    tray_motion: Tween,
    broadcast_tab: Option<usize>,
    notice: Option<(String, Instant)>,
    pane_scroll: usize,
    confirm_keys: CloseKeyLatch,
}
impl TermviaiUi {
    pub(super) fn preview_theme(&self) -> Option<Theme> {
        self.form
            .as_ref()
            .filter(|f| f.settings)
            .and_then(|f| f.auth.theme)
    }
    pub fn new() -> Self {
        let (store, error) = match HostStore::load() {
            Ok(s) => (s, String::new()),
            Err(e) => (HostStore::default(), format!("{e:#}")),
        };
        Self::with_store(store, error)
    }
    fn with_store(store: HostStore, error: String) -> Self {
        Self {
            auth: auth_ui::AuthUi::default(),
            monitor: monitor_ui::MonitorUi::default(),
            forward: forwarding_ui::ForwardUi::default(),
            page: Page::Hosts,
            store,
            query: Input::default(),
            search_focus: true,
            group: String::new(),
            group_scroll: 0,
            form: None,
            closing_form: None,
            drawer_motion: Tween::new(0.),
            page_motion: Tween::new(1.),
            sidebar_expanded: true,
            sidebar_motion: Tween::new(1.),
            sidebar_layout_pixels: usize::MAX,
            dock_motion: Tween::new(1.),
            dock_preview: None,
            painted_page: Page::Hosts,
            hover_motion: HashMap::new(),
            error,
            terminal_errors: HashMap::new(),
            tab_drag: None,
            hits: vec![],
            input_hits: vec![],
            input_drag: None,
            host_menu: None,
            group_menu: None,
            host_picker: None,
            scroll: 0,
            max_scroll: 0,
            tab_scroll: 0,
            generation: 0,
            hover: None,
            hover_started: Instant::now(),
            pressed: None,
            connecting: false,
            workspace: WorkspaceUi::default(),
            new_tab_open: false,
            tab_menu: None,
            tray_expanded: false,
            tray_grouped: false,
            tray_motion: Tween::new(0.),
            broadcast_tab: None,
            notice: None,
            pane_scroll: 0,
            confirm_keys: CloseKeyLatch::default(),
        }
    }
    pub(super) fn broadcast_tray_animating(&self, now: Instant) -> bool {
        self.page == Page::Terminal && self.tray_motion.is_active(now)
    }
    fn sidebar_width(&self, now: Instant) -> f32 {
        SIDEBAR_WIDTH * self.sidebar_motion.value(now)
    }
    fn toggle_sidebar(&mut self, now: Instant) {
        self.sidebar_expanded = !self.sidebar_expanded;
        self.sidebar_motion.set_target(
            if self.sidebar_expanded { 1. } else { 0. },
            now,
            Duration::from_millis(220),
        );
    }
    pub(super) fn broadcast_tray_height(&self) -> f32 {
        if self.page == Page::Terminal {
            BROADCAST_STATUS_HEIGHT
                + if self.tray_grouped {
                    BROADCAST_TRAY_HEIGHT * self.tray_motion.value(Instant::now())
                } else {
                    0.
                }
        } else {
            0.
        }
    }
    pub(super) fn show_notice(&mut self, text: String) {
        self.notice = Some((text, Instant::now() + Duration::from_secs(3)));
    }
    fn open_rename(&mut self, tab_id: usize, name: String) {
        self.discard_form();
        self.form = Some(Form {
            fields: vec![Input::new(name)],
            focus: 0,
            key: false,
            original: None,
            rename_tab: Some(tab_id),
            settings: false,
            first_row: 0,
            reveal_focus: true,
            new_group_parent: None,
            host_group_target: None,
            auth: AuthForm::default(),
        });
        self.form.as_mut().unwrap().fields[0].select_all();
        self.drawer_motion
            .set_target(1., Instant::now(), Duration::from_millis(220));
        self.tab_menu = None;
        self.error.clear();
    }
    fn open_settings(&mut self, size: f64, ssh_keepalive_interval: u64) {
        self.discard_form();
        self.form = Some(Form {
            fields: vec![
                Input::new(format!("{size:.1}")),
                Input::new(ssh_keepalive_interval.to_string()),
            ],
            focus: 0,
            key: false,
            original: None,
            rename_tab: None,
            settings: true,
            first_row: 0,
            reveal_focus: false,
            new_group_parent: None,
            host_group_target: None,
            auth: AuthForm {
                theme: Some(Theme::default()),
                theme_focus: true,
                confirm_close_tabs: true,
                audible_bell: true,
                ..AuthForm::default()
            },
        });
        self.form.as_mut().unwrap().fields[0].select_all();
        self.drawer_motion
            .set_target(1., Instant::now(), Duration::from_millis(220));
        self.tab_menu = None;
        self.error.clear();
    }
    fn reload(&mut self) {
        match HostStore::load() {
            Ok(s) => {
                self.store = s;
                self.error.clear();
            }
            Err(e) => self.error = format!("{e:#}"),
        }
    }
    fn discard_form(&mut self) {
        self.input_drag = None;
        self.input_hits.clear();
        self.host_picker = None;
        self.group_menu = None;
        self.form = None;
        self.closing_form = None;
        self.drawer_motion = Tween::new(0.);
        self.generation += 1;
    }
    fn close_form(&mut self) {
        self.input_drag = None;
        if let Some(form) = self.form.take() {
            self.closing_form = Some(form);
            self.drawer_motion
                .set_target(0., Instant::now(), Duration::from_millis(180));
        }
        self.generation += 1;
        self.error.clear();
    }
    fn input(&mut self) -> Option<&mut Input> {
        if self.page == Page::Terminal && self.form.is_none() && self.auth.active() {
            return self.auth.input();
        }
        if self.page == Page::Forwarding && self.form.is_none() {
            return self.forward.input();
        }
        if self.closing_form.is_some() {
            return None;
        }
        if let Some(f) = &mut self.form {
            if f.auth.picker_open
                || (f.settings && f.auth.theme_focus)
                || !f.focusable_fields().contains(&f.focus)
            {
                return None;
            }
            f.reveal_focus = true;
            Some(&mut f.fields[f.focus])
        } else if self.search_focus {
            Some(&mut self.query)
        } else {
            None
        }
    }
    fn open_host_menu(&mut self, index: usize) -> anyhow::Result<()> {
        let host = self
            .store
            .hosts
            .get(index)
            .context("Host no longer exists")?
            .clone();
        let anchor = self
            .hits
            .iter()
            .find(|hit| hit.action == Action::HostMenu(index))
            .context("Host actions button is no longer visible")?;
        self.host_menu = Some((host, anchor.x, anchor.y + anchor.h + 6.));
        self.group_menu = None;
        self.tab_menu = None;
        self.hover = None;
        self.pressed = None;
        Ok(())
    }

    fn open_group_menu(&mut self, id: &str, add_only: bool) -> anyhow::Result<()> {
        if add_only && id.is_empty() {
            self.open_form(false, None);
            return Ok(());
        }
        let action = if add_only {
            Action::AddHostMenu
        } else {
            Action::GroupMenu(id.into())
        };
        let anchor = self
            .hits
            .iter()
            .find(|h| h.action == action)
            .context("The group actions button is no longer visible.")?;
        let group = if id.is_empty() {
            None
        } else {
            Some(
                self.store
                    .group(id)
                    .context("This group no longer exists.")?
                    .clone(),
            )
        };
        self.group_menu = Some(GroupMenu {
            group,
            add_only,
            x: anchor.x + anchor.w,
            y: anchor.y + anchor.h + 6.,
        });
        self.host_menu = None;
        self.tab_menu = None;
        self.hover = None;
        self.pressed = None;
        Ok(())
    }

    fn menu_group(&self) -> anyhow::Result<String> {
        let menu = self.group_menu.as_ref().context("Reopen the group menu.")?;
        Ok(menu
            .group
            .as_ref()
            .map(|g| g.id.clone())
            .unwrap_or_default())
    }

    fn open_existing_hosts(&mut self, target: String) -> anyhow::Result<()> {
        anyhow::ensure!(!target.is_empty(), "Choose a group to add existing hosts.");
        let store = HostStore::load()?;
        anyhow::ensure!(store.group(&target).is_some(), "The group was deleted.");
        self.store = store;
        let candidates = self
            .store
            .hosts
            .iter()
            .filter(|h| self.store.host_group_id(h) != target)
            .map(|h| {
                (
                    h.clone(),
                    self.store.group_path(self.store.host_group_id(h)),
                )
            })
            .collect();
        self.group_menu = None;
        self.host_menu = None;
        self.search_focus = false;
        self.error.clear();
        self.host_picker = Some(HostPicker {
            target,
            candidates,
            selected: HashSet::new(),
            scroll: 0,
            focus: 0,
        });
        Ok(())
    }

    fn save_host_picker_at(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        let picker = self
            .host_picker
            .as_ref()
            .context("No Host selection is open.")?;
        let target = picker.target.clone();
        anyhow::ensure!(!target.is_empty(), "Choose a group to add existing hosts.");
        let selected: Vec<_> = picker
            .candidates
            .iter()
            .enumerate()
            .filter(|(i, _)| picker.selected.contains(i))
            .map(|(_, (h, _))| h.clone())
            .collect();
        let mut store = HostStore::load_from(path)?;
        store.move_hosts_to_group(&selected, &target)?;
        store.save_to(path)?;
        self.store = store;
        self.host_picker = None;
        self.navigate_group(target);
        self.generation += 1;
        Ok(())
    }

    fn delete_group_at(&mut self, group: &HostGroup, path: &std::path::Path) -> anyhow::Result<()> {
        let mut store = HostStore::load_from(path)?;
        store.remove_group(group)?;
        store.save_to(path)?;
        self.store = store;
        let target = if self.group == group.id {
            group.parent_id.clone()
        } else {
            self.group.clone()
        };
        self.navigate_group(target);
        self.generation += 1;
        Ok(())
    }

    fn delete_host_at(&mut self, host: &Host, path: &std::path::Path) -> anyhow::Result<()> {
        let mut store = HostStore::load_from(path)?;
        store.remove_host(host)?;
        store.save_to(path)?;
        self.store = store;
        self.host_menu = None;
        self.group_menu = None;
        self.scroll = 0;
        self.error.clear();
        self.generation += 1;
        Ok(())
    }

    fn open_form(&mut self, key: bool, host: Option<Host>) {
        self.input_drag = None;
        self.input_hits.clear();
        self.host_menu = None;
        self.group_menu = None;
        self.host_picker = None;
        let mut h = host.clone().unwrap_or(Host {
            port: 22,
            ..Default::default()
        });
        if !key {
            let group = if host.is_some() {
                self.store.host_group_id(&h)
            } else {
                &self.group
            };
            h.group = self.store.group_path(group);
        }
        let values = if key {
            vec![String::new(), String::new()]
        } else {
            vec![
                h.label,
                h.address,
                h.port.to_string(),
                h.username.clone(),
                String::new(),
                h.identity_file,
                h.group,
                if h.key_username.is_empty() {
                    h.username
                } else {
                    h.key_username
                },
            ]
        };
        self.closing_form = None;
        self.drawer_motion
            .set_target(1., Instant::now(), Duration::from_millis(220));
        self.form = Some(Form {
            fields: values.into_iter().map(Input::new).collect(),
            focus: 0,
            key,
            original: host,
            rename_tab: None,
            settings: false,
            first_row: 0,
            reveal_focus: true,
            new_group_parent: None,
            host_group_target: None,
            auth: AuthForm::default(),
        });
        if let Some(form) = &mut self.form {
            if !key && form.original.is_none() {
                form.host_group_target =
                    Some((self.group.clone(), self.store.group_path(&self.group)));
            }
            if let Some(host) = &form.original {
                form.auth.selected_identity = host.identity_id.clone();
                form.auth.selected_key = self
                    .store
                    .keys
                    .iter()
                    .find(|key| key.matches_label(&host.key_label))
                    .map(|key| key.label.clone())
                    .unwrap_or_else(|| host.key_label.clone());
                form.auth.mode = host.authentication_mode();
                form.auth.keychain_key = !host.key_label.is_empty();
            }
        }
        self.error.clear();
        self.generation += 1;
    }
    fn open_group_host(&mut self, target: String) -> anyhow::Result<()> {
        anyhow::ensure!(
            target.is_empty() || self.store.group(&target).is_some(),
            "The group was deleted."
        );
        let path = self.store.group_path(&target);
        // The menu's destination belongs to the form, not library navigation.
        self.open_form(false, None);
        let form = self.form.as_mut().unwrap();
        form.fields[6] = Input::new(path.clone());
        form.host_group_target = Some((target, path));
        Ok(())
    }

    fn open_group(&mut self) {
        let parent = self.group.clone();
        self.open_form(true, None);
        let f = self.form.as_mut().unwrap();
        f.key = false;
        f.new_group_parent = Some(parent);
        f.fields = vec![Input::default()];
    }

    fn navigate_group(&mut self, id: String) {
        self.group = id;
        self.group_scroll = usize::MAX;
        self.query = Input::default();
        self.search_focus = false;
        self.scroll = 0;
        self.host_menu = None;
        self.group_menu = None;
        self.error.clear();
    }

    fn open_key(&mut self, key: Option<KeyFile>) {
        self.open_form(true, None);
        if let Some(key) = key {
            let form = self.form.as_mut().unwrap();
            form.fields = vec![Input::new(key.label.clone()), Input::new(key.path.clone())];
            form.auth.original_key = Some(key);
        }
    }

    fn delete_key_at(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        let original = self
            .form
            .as_ref()
            .and_then(|f| f.auth.original_key.as_ref())
            .context("No key open")?;
        let mut store = HostStore::load_from(path)?;
        store.remove_key(original)?;
        store.save_to(path)?;
        self.store = store;
        self.close_form();
        self.error.clear();
        self.generation += 1;
        Ok(())
    }

    fn open_identity(&mut self, identity: Option<Identity>) {
        self.open_form(true, None);
        let f = self.form.as_mut().unwrap();
        f.key = false;
        f.auth.editing_identity = true;
        f.fields = vec![
            Input::new(
                identity
                    .as_ref()
                    .map(|i| i.label.clone())
                    .unwrap_or_default(),
            ),
            Input::new(
                identity
                    .as_ref()
                    .map(|i| i.username.clone())
                    .unwrap_or_default(),
            ),
            Input::default(),
        ];
        f.auth.original_identity = identity;
    }
    fn save_form(&mut self) -> anyhow::Result<()> {
        self.save_form_at(&HostStore::path())
    }
    fn save_form_at(&mut self, path: &std::path::Path) -> anyhow::Result<()> {
        let f = self.form.as_ref().context("No form")?;
        anyhow::ensure!(
            f.rename_tab.is_none() && !f.settings,
            "Use the form-specific save action."
        );
        // Validate a fresh snapshot before touching credentials or the library.
        let mut store = HostStore::load_from(path)?;
        if let Some(parent) = &f.new_group_parent {
            let id = store.add_group(&f.fields[0].value, parent)?;
            store.save_to(path)?;
            self.store = store;
            self.navigate_group(id);
            self.close_form();
            return Ok(());
        }
        let mut pending_password: Option<(String, String, bool)> = None;
        if f.auth.editing_identity {
            let label = f.fields[0].value.trim().to_string();
            let username = f.fields[1].value.trim().to_string();
            anyhow::ensure!(
                !label.is_empty() && !username.is_empty() && !label.chars().any(char::is_control),
                "Enter an identity name and username."
            );
            anyhow::ensure!(
                !username
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control()),
                "Username cannot contain spaces or control characters."
            );
            let id = f
                .auth
                .original_identity
                .as_ref()
                .map(|i| i.id.clone())
                .unwrap_or_else(new_credential_id);
            anyhow::ensure!(
                !store
                    .identities
                    .iter()
                    .any(|i| i.label == label && i.id != id),
                "An identity with this name already exists."
            );
            let identity = Identity {
                credential_revision: f
                    .auth
                    .original_identity
                    .as_ref()
                    .map_or(0, |i| i.credential_revision)
                    + u64::from(!f.fields[2].value.is_empty()),
                id: id.clone(),
                label,
                username,
            };
            if let Some(original) = &f.auth.original_identity {
                let index = store
                    .identities
                    .iter()
                    .position(|i| i == original)
                    .context("This identity changed. Reopen it and try again.")?;
                store.identities[index] = identity;
            } else {
                anyhow::ensure!(
                    !f.fields[2].value.is_empty(),
                    "Enter a password for this identity."
                );
                store.identities.push(identity);
            }
            if !f.fields[2].value.is_empty() {
                pending_password = Some((id, f.fields[2].value.clone(), true));
            }
        } else if f.key {
            store.save_key(
                f.auth.original_key.as_ref(),
                &f.fields[0].value,
                &f.fields[1].value,
            )?;
        } else {
            let v: Vec<String> = f.fields.iter().map(|v| v.value.clone()).collect();
            let mut host = Host {
                chain_id: f
                    .original
                    .as_ref()
                    .map(Host::chain_key)
                    .unwrap_or_else(new_credential_id),
                label: v[0].clone(),
                address: v[1].clone(),
                port: v[2]
                    .trim()
                    .parse()
                    .context("Port must be between 1 and 65535.")?,

                authentication: Some(f.auth.mode),
                ..f.original.clone().unwrap_or_default()
            };
            // The existing three-tab editor retains its drafts. Persist the
            // configured slots independently; selecting another tab no longer
            // discards the credentials needed by the terminal fallback chain.
            if f.original
                .as_ref()
                .is_some_and(|h| h.own_credential_ref().is_empty())
            {
                host.credential_id.clear();
                host.session_credential.clear();
            }
            if !v[3].trim().is_empty() || f.auth.mode == Authentication::Password {
                if host.key_username.is_empty()
                    && (!host.key_label.is_empty() || !host.identity_file.is_empty())
                {
                    host.key_username = host.username.clone();
                }
                host.username = v[3].trim().into();
            }
            if !v[7].trim().is_empty() {
                host.key_username = v[7].trim().into();
            }
            if !f.auth.selected_identity.is_empty() {
                host.identity_id = f.auth.selected_identity.clone();
            }
            if f.auth.keychain_key && !f.auth.selected_key.is_empty() {
                host.key_label = f.auth.selected_key.clone();
                host.identity_file.clear();
            } else if !f.auth.keychain_key && !v[5].trim().is_empty() {
                host.identity_file = v[5].trim().into();
                host.key_label.clear();
            }
            if !v[4].is_empty() {
                anyhow::ensure!(
                    !host.username.is_empty(),
                    "Enter a username for the manual password."
                );
                let id = new_credential_id();
                host.credential_id = id.clone();
                host.session_credential.clear();
                pending_password = Some((id, v[4].clone(), true));
            } else if f.auth.mode == Authentication::Password {
                if let Some(original) = &f.original {
                    let reference = original.own_credential_ref();
                    if !reference.is_empty() && !original.session_credential.is_empty() {
                        let password = wezterm_ssh::credentials::load(reference)?.context(
                            "The temporary password has expired. Enter it again to save it.",
                        )?;
                        let id = new_credential_id();
                        host.credential_id = id.clone();
                        host.session_credential.clear();
                        pending_password = Some((id, password, true));
                    }
                }
            }
            match f.auth.mode {
                Authentication::Password => {
                    anyhow::ensure!(!host.own_credential_ref().is_empty(), "Enter a password.")
                }
                Authentication::Key => {
                    if f.auth.keychain_key {
                        anyhow::ensure!(
                            !f.auth.selected_key.is_empty(),
                            "Select a key from Keychain."
                        );
                    } else {
                        anyhow::ensure!(!v[5].trim().is_empty(), "Enter a private key file path.");
                    }
                }
                Authentication::Identity => anyhow::ensure!(
                    !f.auth.selected_identity.is_empty(),
                    "Select an identity from Keychain."
                ),
            }
            if f.auth.mode != Authentication::Identity {
                let username = if f.auth.mode == Authentication::Key {
                    &host.key_username
                } else {
                    &host.username
                };
                anyhow::ensure!(!username.trim().is_empty(), "Enter a username.");
            }
            if let Some((id, initial_path)) = &f.host_group_target {
                if v[6].trim() == initial_path {
                    anyhow::ensure!(
                        id.is_empty() || store.group(id).is_some(),
                        "The destination group was deleted. Reopen New Host."
                    );
                    host.group_id = id.clone();
                    host.group = store.group_path(id);
                } else {
                    store.assign_host_group(&mut host, &v[6], None)?;
                }
            } else {
                store.assign_host_group(&mut host, &v[6], f.original.as_ref())?;
            }
            // Validate the selected editor mode without mutating the saved fallback slots.
            let mut resolved = host.clone();
            resolved.resolve_identity(&store)?;
            resolved.validate()?;
            let mut metadata = host.clone();
            metadata.identity_file.clear();
            metadata.validate()?;
            if let Some(original) = &f.original {
                let idx = store
                    .hosts
                    .iter()
                    .position(|h| h == original)
                    .context("This host changed in another window. Reopen it and try again.")?;
                store.hosts[idx] = host;
            } else {
                store.hosts.push(host);
            }
        }
        // Roll back the credential if metadata could not be committed.
        let previous = if let Some((id, password, persistent)) = &pending_password {
            let old = wezterm_ssh::credentials::load(id)?;
            wezterm_ssh::credentials::save(id, password, *persistent)?;
            old
        } else {
            None
        };
        if let Err(error) = store.save_to(path) {
            if let Some((id, _, persistent)) = &pending_password {
                if let Some(old) = previous {
                    let _ = wezterm_ssh::credentials::save(id, &old, *persistent);
                } else {
                    let _ = wezterm_ssh::credentials::delete(id);
                }
            }
            return Err(error);
        }
        if let Some(original) = &f.original {
            let old = original.own_credential_ref();
            if !old.is_empty() && !store.hosts.iter().any(|h| h.own_credential_ref() == old) {
                // No saved host owns the replaced credential any longer.
                wezterm_ssh::credentials::delete(old)?;
            }
        }
        self.store = store;
        self.query = Input::default();
        self.scroll = 0;
        self.close_form();
        self.error.clear();
        self.generation += 1;
        Ok(())
    }
}

fn paint_terminal_scrollbars(
    tiles: &mut Vec<Tile>,
    bars: Vec<super::termviai_scrollbar::Visual>,
    theme: Theme,
) {
    let (normal, strong) = match theme {
        Theme::Ink => ("#636b7a", "#99a3b4"),
        Theme::Navy => ("#60768e", "#9bb0c7"),
        Theme::Light => ("#8e96a5", "#657083"),
    };
    for bar in bars {
        if bar.opacity <= 0. {
            continue;
        }
        let g = bar.geometry;
        if bar.emphasis {
            tile(tiles, g.x, g.y, 14., g.height, "", normal, INK, true);
            let t = tiles.last_mut().unwrap();
            t.opacity = bar.opacity * 0.09;
            t.corner_radius = 8.;
            t.zindex = 32;
        }
        tile(
            tiles,
            g.x + 14. - (4. - (bar.width - 4.) / 3.) - bar.width,
            g.thumb_y,
            bar.width,
            g.thumb_height,
            "",
            if bar.emphasis { strong } else { normal },
            INK,
            true,
        );
        let t = tiles.last_mut().unwrap();
        t.opacity = bar.opacity;
        t.corner_radius = 8.;
        t.zindex = 33;
        if let Some(label) = bar.label {
            // A small drag-only position cue, clamped within the pane track.
            let width = 124_f32.min(g.x - g.left - 12.);
            if width < 96. || g.height < 28. {
                continue;
            }
            tile(
                tiles,
                (g.x - width - 8.).max(g.left + 4.),
                g.thumb_y.min(g.y + g.height - 28.).max(g.y),
                width,
                26.,
                label,
                CARD,
                MUTED,
                true,
            );
            let t = tiles.last_mut().unwrap();
            t.text_size = Some(11);
            t.text_centered = true;
            t.corner_radius = 5.;
            t.border_color = Some("#353648");
            t.zindex = 34;
        }
    }
}

fn tile(
    tiles: &mut Vec<Tile>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: impl Into<String>,
    bg: &'static str,
    fg: &'static str,
    rounded: bool,
) {
    if w > 0. && h > 0. {
        tiles.push(Tile {
            x,
            y,
            w,
            h,
            text: text.into(),
            bg,
            fg,
            rounded,
            icon: None,
            icon_size: 18.,
            corner_radius: 9.,
            outline_width: 0.,
            action: None,
            right_inset: 0.,
            text_padding: 12.,
            text_size: None,
            text_bold: false,
            text_centered: false,
            content_centered: false,
            text_right_aligned: false,
            border_color: None,
            opacity: 1.,
            transparent: false,
            zindex: 30,
            input: None,
        });
    }
}
fn button(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    text: impl Into<String>,
    bg: &'static str,
    action: Action,
    hover: &Option<Action>,
) {
    let text = text.into();
    let icon = match &action {
        Action::Forward(forwarding_ui::Command::Open | forwarding_ui::Command::FromTab(_)) => {
            Some(Icon::Link)
        }
        Action::Monitor(monitor_ui::Command::Open) => Some(Icon::Activity),
        Action::Monitor(monitor_ui::Command::Add) => Some(Icon::Plus),
        Action::ToggleSidebar => Some(Icon::Menu),
        Action::Hosts => Some(Icon::Hosts),
        Action::Keys | Action::AddKey | Action::UseKey(_) => Some(Icon::Key),
        Action::Settings => Some(Icon::Settings),

        Action::UseIdentity(_) => Some(Icon::Identity),
        Action::AddTab => Some(Icon::Plus),
        Action::NewTab | Action::Tab(_) | Action::FocusPane(_) => Some(Icon::Terminal),
        Action::AddHost | Action::AddHostMenu | Action::NewGroupHost | Action::AddIdentity => {
            Some(Icon::Plus)
        }
        Action::CloseTab(_)
        | Action::CloseNewTab
        | Action::Close
        | Action::RemovePane(_)
        | Action::RemoveRecent(..)
        | Action::RemoveSaved(..) => Some(Icon::Close),
        Action::PrevTab | Action::PrevGroup => Some(Icon::ChevronLeft),
        Action::NextTab | Action::NextGroup => Some(Icon::ChevronRight),
        Action::Minimize => Some(Icon::Minimize),
        Action::Maximize => Some(Icon::Maximize),
        Action::HostMenu(_) | Action::GroupMenu(_) | Action::TabMenu(_) => Some(Icon::More),
        Action::ExistingGroupHosts => Some(Icon::ListPlus),
        Action::CancelHostPicker => Some(Icon::Close),
        Action::PickHost(_) => Some(Icon::Checkbox),
        Action::AcceptHostPicker => Some(Icon::Check),
        Action::AddGroup => Some(Icon::FolderPlus),
        Action::DeleteHost | Action::DeleteGroup | Action::DeleteKey | Action::DeleteIdentity => {
            Some(Icon::Trash)
        }
        Action::Search => Some(Icon::Search),
        Action::QuickConnect => Some(Icon::ArrowRight),
        Action::Save => Some(Icon::Check),
        Action::Cancel if text.is_empty() => Some(Icon::ArrowRight),
        Action::TabBroadcast(_) => Some(Icon::Broadcast),
        Action::ReconnectPane(_) | Action::ReconnectGroup(_) => Some(Icon::Refresh),
        Action::ToggleTray => Some(Icon::ChevronDown),
        Action::RenameTab(_) | Action::EditMenuHost => Some(Icon::Edit),
        Action::DuplicateHost => Some(Icon::Copy),
        Action::SaveWorkspace(_) => Some(Icon::Check),
        Action::OpenSaved(_) => Some(Icon::Grid),
        Action::ConnectRecent(_) => Some(Icon::Hosts),
        Action::PrevMember => Some(Icon::ChevronLeft),
        Action::NextMember => Some(Icon::ChevronRight),
        Action::Member(_) | Action::PaneBroadcast(_) => Some(if text == "member" {
            Icon::CheckboxChecked
        } else {
            Icon::Checkbox
        }),
        _ => None,
    };
    let text = if matches!(action, Action::Member(_) | Action::PaneBroadcast(_)) {
        String::new()
    } else {
        text
    };
    tile(tiles, x, y, w, h, text, bg, INK, true);
    if w > 0. && h > 0. {
        let t = tiles.last_mut().unwrap();
        t.icon = icon;
        t.action = Some(action.clone());
        t.content_centered = centered_button_action(&action);
        if matches!(action, Action::Tab(_)) {
            t.right_inset = 32.;
        }
    }
    let _ = hover; // Motion is sampled once per frame for all matching controls.
    hits.push(Hit { x, y, w, h, action });
}
fn workspace_shortcut_row(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    cx: f32,
    y: f32,
    cw: f32,
    label: String,
    detail: String,
    action: Action,
    remove: Option<Action>,
    hover: &Option<Action>,
) {
    let show_remove = hover.as_ref() == Some(&action) || hover == &remove;
    let trailing = if remove.is_some() { 36. } else { 0. };
    button(tiles, hits, cx, y, cw, 40., label, CARD, action, hover);
    tiles.last_mut().unwrap().right_inset = trailing;
    if cw > 400. {
        tiles.last_mut().unwrap().right_inset = 182. + trailing;
        tile(
            tiles,
            cx + cw - 182. - trailing,
            y,
            174.,
            40.,
            detail,
            CARD,
            MUTED,
            false,
        );
        tiles.last_mut().unwrap().transparent = true;
    }
    if let Some(remove) = remove {
        button(
            tiles,
            hits,
            cx + cw - 32.,
            y + 6.,
            24.,
            28.,
            "",
            CARD,
            remove,
            hover,
        );
        let close = tiles.last_mut().unwrap();
        close.transparent = true;
        close.fg = MUTED;
        close.icon_size = 18.;
        close.opacity = if show_remove { 1. } else { 0. };
    }
}

// Navigation, editable fields, cards and menu rows retain their leading edge.
fn centered_button_action(action: &Action) -> bool {
    matches!(
        action,
        Action::Save
            | Action::Cancel
            | Action::ConfirmAccept
            | Action::ConfirmCancel
            | Action::AddHost
            | Action::AddHostMenu
            | Action::AddGroup
            | Action::AddKey
            | Action::AddIdentity
            | Action::DeleteKey
            | Action::DeleteIdentity
            | Action::AuthMode(_)
            | Action::KeySource(_)
            | Action::AcceptHostPicker
            | Action::CancelHostPicker
            | Action::BroadcastAll
            | Action::BroadcastNone
            | Action::Monitor(
                monitor_ui::Command::Add
                    | monitor_ui::Command::AcceptAdd
                    | monitor_ui::Command::Filter(_)
                    | monitor_ui::Command::Pause(_)
                    | monitor_ui::Command::Retry(_)
                    | monitor_ui::Command::Interval
                    | monitor_ui::Command::SetInterval(_)
                    | monitor_ui::Command::Close
                    | monitor_ui::Command::StopScope
                    | monitor_ui::Command::StopHost
                    | monitor_ui::Command::StopPid(_)
                    | monitor_ui::Command::CancelStop
                    | monitor_ui::Command::AcceptStop
                    | monitor_ui::Command::AcceptRemove
            )
    )
}

// Center the combined icon and shaped label, keeping a separate clipping gutter.
// Do not shift text independently of its icon, or center a truncated long label
// beyond the usable content box. Coordinates remain logical pixels until paint.
fn centered_button_content(t: &Tile, advance: f32, scale: f32) -> (f32, f32, f32) {
    let available = (t.w - 2. * t.text_padding - t.right_inset).max(0.);
    let icon = if t.icon.is_some() {
        t.icon_size.min(t.h - 4.).min(t.w - 4.).max(1.)
    } else {
        0.
    };
    let leading = if icon > 0. { icon + 8. } else { 0. };
    let gutter = (2. / scale).min((available - leading).max(0.));
    let label = advance.max(0.).min((available - leading - gutter).max(0.));
    let left = t.x + t.text_padding + ((available - leading - label) / 2.).max(0.);
    (left, left + leading, label + gutter)
}

// A full opaque layout preview replaces the old workspace while lifting a
// pane. It deliberately does not resize or reflow any running terminal.
fn paint_pane_drag_layout(
    tiles: &mut Vec<Tile>,
    bounds: super::termviai_dock::Rect,
    panes: &[super::termviai_tab_drag::PaneDragPreview],
) {
    let start = tiles.len();
    tile(
        tiles, bounds.x, bounds.y, bounds.w, bounds.h, "", BG, INK, false,
    );
    for pane in panes {
        let r = pane.frame;
        tile(tiles, r.x, r.y, r.w, r.h, "", BG, INK, true);
        tiles.last_mut().unwrap().border_color =
            Some(if pane.incoming { "#59b79e" } else { "#353648" });
        tile(
            tiles,
            r.x + 1.,
            r.y + 1.,
            (r.w - 2.).max(1.),
            32_f32.min((r.h - 2.).max(1.)),
            &pane.title,
            CARD,
            INK,
            true,
        );
        tiles.last_mut().unwrap().icon = Some(Icon::Terminal);
    }
    for t in &mut tiles[start..] {
        t.zindex = 48;
    }
}

fn action_hint(
    action: &Action,
    broadcast: Option<&termviai_broadcast::BroadcastState<usize>>,
) -> Option<&'static str> {
    Some(match action {
        Action::Member(id) | Action::PaneBroadcast(id) => match broadcast {
            Some(state) if pane_broadcasting(state, *id) => {
                "Broadcast ON · Click to use independent input"
            }
            Some(state) if state.enabled() => "Independent input · Click to join broadcast",
            Some(state) if state.is_member(*id) => {
                "Broadcast OFF · Selected for the next broadcast"
            }
            _ => "Broadcast OFF · Click to select this session",
        },
        Action::TabBroadcast(_) => {
            "Select all sessions for broadcast / Turn all off when fully selected"
        }
        Action::ReconnectPane(_) => "Reconnect this SSH session",
        Action::ReconnectGroup(_) => "Reconnect offline SSH sessions in this tab",
        Action::FocusPane(_) => "Drag to the left, right, top or bottom of another session",
        Action::Tab(_) => "Drag to reorder tabs",
        _ => return None,
    })
}

// Measure with the same shaped font as the renderer. Prefer Unicode line-break
// opportunities; emergency breaks must preserve entire grapheme clusters.
fn wrap_text(
    font: &wezterm_font::LoadedFont,
    text: &str,
    width: f32,
    scale: f32,
) -> anyhow::Result<Vec<String>> {
    use unicode_segmentation::UnicodeSegmentation;
    let mut lines = Vec::new();
    if text.is_empty() {
        return Ok(lines);
    }
    let available = (width - 2. / scale).max(0.);
    for paragraph in text.split('\n') {
        let paragraph = paragraph.strip_suffix('\r').unwrap_or(paragraph);
        if paragraph.is_empty() {
            lines.push(String::new());
            continue;
        }
        let positions = text_positions(font, paragraph, scale)?;
        let mut char_offset = 0;
        let mut boundaries = vec![(0, 0.)];
        for (byte, grapheme) in paragraph.grapheme_indices(true) {
            char_offset += grapheme.chars().count();
            boundaries.push((byte + grapheme.len(), positions[char_offset]));
        }
        let mut preferred = HashSet::new();
        let mut byte = 0;
        for word in textwrap::WordSeparator::new().find_words(paragraph) {
            byte += word.word.len();
            preferred.insert(byte);
            byte += word.whitespace.len();
            preferred.insert(byte);
        }
        let mut start = 0;
        while start + 1 < boundaries.len() {
            let mut fit = start;
            while fit + 1 < boundaries.len()
                && boundaries[fit + 1].1 - boundaries[start].1 <= available
            {
                fit += 1;
            }
            let mut end = fit.max(start + 1);
            if end + 1 < boundaries.len() {
                if let Some(word_end) = (start + 1..=end)
                    .rev()
                    .find(|i| preferred.contains(&boundaries[*i].0))
                {
                    end = word_end;
                }
            }
            // Isolated line shaping can differ slightly at the new boundaries.
            // Verify it rather than relying on paragraph kerning at the edge.
            loop {
                let line = paragraph[boundaries[start].0..boundaries[end].0].trim_end();
                let measured = *text_positions(font, line, scale)?.last().unwrap_or(&0.);
                if measured <= available || end == start + 1 {
                    lines.push(line.to_owned());
                    break;
                }
                end = (start + 1..end)
                    .rev()
                    .find(|i| preferred.contains(&boundaries[*i].0))
                    .unwrap_or(end - 1);
            }
            start = end;
            while start + 1 < boundaries.len()
                && paragraph[boundaries[start].0..boundaries[start + 1].0]
                    .chars()
                    .all(char::is_whitespace)
            {
                start += 1;
            }
        }
    }
    Ok(lines)
}

#[derive(Default)]
struct TextWrapCache {
    entries: HashMap<(usize, u32, u32, String), Vec<String>>,
}
impl TextWrapCache {
    fn wrap(
        &mut self,
        font: &wezterm_font::LoadedFont,
        text: &str,
        width: f32,
        scale: f32,
    ) -> anyhow::Result<Vec<String>> {
        let key = (font.id(), width.to_bits(), scale.to_bits(), text.to_owned());
        if let Some(lines) = self.entries.get(&key) {
            return Ok(lines.clone());
        }
        let lines = wrap_text(font, text, width, scale)?;
        if self.entries.len() >= 64 {
            self.entries.clear();
        }
        self.entries.insert(key, lines.clone());
        Ok(lines)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PaneHeaderControls {
    broadcast_x: f32,
    remove_x: Option<f32>,
    label_right_inset: f32,
    error_x: Option<f32>,
}

fn pane_header_controls(x: f32, width: f32, grouped: bool, has_error: bool) -> PaneHeaderControls {
    // On narrow panes prioritize the error and reconnect controls. Closing is
    // still available through the group when there isn't room for three buttons.
    let show_remove = grouped && (!has_error || width >= 104.);
    let broadcast_x = x + width - if show_remove { 66. } else { 34. };
    PaneHeaderControls {
        broadcast_x,
        remove_x: show_remove.then_some(x + width - 34.),
        label_right_inset: (if show_remove { 72. } else { 40. }) + if has_error { 28. } else { 0. },
        error_x: has_error.then_some(broadcast_x - 28.),
    }
}

/// The expanded member strip reserves its right edge for select-all / clear.
struct TrayLayout {
    members_x: f32,
    members_width: f32,
    selection_x: f32,
}
impl TrayLayout {
    fn new(width: f32, content_left: f32) -> Self {
        let members_x = content_left + 12.;
        let selection_x = (width - 140.).max(members_x);
        Self {
            members_x,
            members_width: (selection_x - 12. - members_x).max(0.),
            selection_x,
        }
    }
}

struct TrayMembers {
    start: usize,
    chips: Vec<(usize, f32, f32)>,
    pager_x: Option<f32>,
    has_next: bool,
}

impl TrayMembers {
    fn new(widths: &[f32], x: f32, width: f32, requested: usize) -> Self {
        let total = widths.iter().sum::<f32>() + widths.len().saturating_sub(1) as f32 * 6.;
        let overflow = widths.len() > 1 && total > width;
        let budget = width - if overflow { 68. } else { 0. };
        let mut result = Self {
            start: 0,
            chips: vec![],
            pager_x: None,
            has_next: false,
        };
        if widths.is_empty() || budget < 68. {
            return result;
        }
        // Clamp to a full final page after a resize, tab change or pane close.
        let mut last_start = widths.len() - 1;
        let mut used = widths[last_start].min(budget);
        while last_start > 0 && used + 6. + widths[last_start - 1] <= budget {
            last_start -= 1;
            used += 6. + widths[last_start];
        }
        result.start = if overflow {
            requested.min(last_start)
        } else {
            0
        };
        let mut offset = 0.;
        for (index, desired) in widths.iter().enumerate().skip(result.start) {
            let chip_width = desired.min(budget);
            if offset + chip_width > budget {
                break;
            }
            result.chips.push((index, x + offset, chip_width));
            offset += chip_width + 6.;
        }
        if overflow {
            result.pager_x = Some(x + width - 60.);
            result.has_next = result.start + result.chips.len() < widths.len();
        }
        result
    }
}

fn tray_label_width(label: &str) -> f32 {
    label
        .chars()
        .map(|c| if c.is_ascii() { 7. } else { 14. })
        .sum()
}

fn tray_label(label: &str, width: f32) -> String {
    if tray_label_width(label) <= width {
        return label.into();
    }
    let mut text = String::new();
    for ch in label.chars() {
        if tray_label_width(&text) + tray_label_width(&ch.to_string()) + 14. > width {
            break;
        }
        text.push(ch);
    }
    text.push('…');
    text
}

fn shield_tray(hits: &mut Vec<Hit>, width: f32, height: f32, reserved: f32, content_left: f32) {
    if reserved > 0. && width > content_left {
        hits.push(Hit {
            x: content_left,
            y: height - reserved,
            w: width - content_left,
            h: reserved,
            action: Action::Drawer,
        });
    }
}

#[derive(Debug, PartialEq)]
enum CloseKeyAction {
    Cancel,
    Accept,
    Focus(bool),
}

#[derive(Default)]
struct CloseKeyLatch {
    pending: Option<(KeyCode, CloseKeyAction)>,
}

impl CloseKeyLatch {
    fn event(
        &mut self,
        key: &KeyCode,
        mods: Modifiers,
        down: bool,
        focus: bool,
    ) -> Option<CloseKeyAction> {
        if down {
            if self.pending.is_none() {
                match close_key_action(key, mods, focus) {
                    Some(action @ (CloseKeyAction::Accept | CloseKeyAction::Cancel)) => {
                        self.pending = Some((key.clone(), action));
                    }
                    action => return action,
                }
            }
            None
        } else if self
            .pending
            .as_ref()
            .map(|(held, _)| held == key)
            .unwrap_or(false)
        {
            self.pending.take().map(|(_, action)| action)
        } else {
            None
        }
    }
}

fn close_key_action(
    key: &KeyCode,
    mods: Modifiers,
    focused_confirm: bool,
) -> Option<CloseKeyAction> {
    match key {
        KeyCode::Char('\u{1b}') => Some(CloseKeyAction::Cancel),
        KeyCode::Char('\t')
            if !mods.intersects(Modifiers::CTRL | Modifiers::ALT | Modifiers::SUPER) =>
        {
            Some(CloseKeyAction::Focus(!focused_confirm))
        }
        KeyCode::LeftArrow if mods.is_empty() => Some(CloseKeyAction::Focus(false)),
        KeyCode::RightArrow if mods.is_empty() => Some(CloseKeyAction::Focus(true)),
        KeyCode::Char('\r' | ' ')
            if !mods.intersects(Modifiers::CTRL | Modifiers::ALT | Modifiers::SUPER) =>
        {
            Some(if focused_confirm {
                CloseKeyAction::Accept
            } else {
                CloseKeyAction::Cancel
            })
        }
        _ => None,
    }
}

struct CloseDialogLayout {
    card: super::termviai_dock::Rect,
    cancel: super::termviai_dock::Rect,
    accept: super::termviai_dock::Rect,
    padding: f32,
}

impl CloseDialogLayout {
    fn group_delete(width: f32, height: f32, progress: f32) -> Self {
        use super::termviai_dock::Rect;
        let w = 440_f32.min(width - 32.);
        let h = 348_f32.min(height - 84.);
        let x = (width - w) / 2.;
        let y = 52. + (height - 52. - h) / 2. + 10. * (1. - progress);
        Self {
            card: Rect { x, y, w, h },
            padding: 24.,
            cancel: Rect {
                x: x + w - 270.,
                y: y + h - 62.,
                w: 94.,
                h: 38.,
            },
            accept: Rect {
                x: x + w - 166.,
                y: y + h - 62.,
                w: 142.,
                h: 38.,
            },
        }
    }
    fn new(width: f32, height: f32, progress: f32) -> Self {
        use super::termviai_dock::Rect;
        let w = (width - 32.).clamp(1., 480.);
        let h = (height - 32.).clamp(1., 286.);
        let x = (width - w) / 2.;
        let y = (height - h) / 2. + 10. * (1. - progress);
        let padding = if h < 180. {
            12.
        } else if w >= 380. {
            24.
        } else {
            16.
        };
        let inner = (w - padding * 2. - 12.).max(2.);
        let accept_width = (inner * 0.58).min(152.);
        let cancel_width = (inner - accept_width).min(112.);
        let button_height = if h < 180. { 32. } else { 38. };
        let button_y = y + h - padding - button_height;
        Self {
            card: Rect { x, y, w, h },
            cancel: Rect {
                x: x + w - padding - accept_width - 12. - cancel_width,
                y: button_y,
                w: cancel_width,
                h: button_height,
            },
            accept: Rect {
                x: x + w - padding - accept_width,
                y: button_y,
                w: accept_width,
                h: button_height,
            },
            padding,
        }
    }

    fn hits(&self, width: f32, height: f32) -> Vec<Hit> {
        let mut hits = vec![Hit {
            x: 0.,
            y: 0.,
            w: width,
            h: height,
            action: Action::ConfirmDismiss,
        }];
        for (rect, action) in [
            (self.card, Action::ConfirmCard),
            (self.cancel, Action::ConfirmCancel),
            (self.accept, Action::ConfirmAccept),
        ] {
            hits.push(Hit {
                x: rect.x,
                y: rect.y,
                w: rect.w,
                h: rect.h,
                action,
            });
        }
        hits
    }
}

fn dialog_lines(text: &str, columns: usize) -> Vec<String> {
    let mut lines = vec![];
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && line.chars().count() + word.chars().count() + 1 > columns {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn paint_close_dialog(
    tiles: &mut Vec<Tile>,
    hits: &mut Vec<Hit>,
    width: f32,
    height: f32,
    prompt: &super::termviai_confirm::ClosePrompt,
    progress: f32,
    focused_confirm: bool,
    hover: &Option<Action>,
) {
    if matches!(
        prompt.target,
        super::termviai_confirm::CloseTarget::DeleteGroup(_)
    ) {
        draw_group_delete(
            tiles,
            hits,
            prompt,
            width,
            height,
            progress,
            focused_confirm,
            hover,
        );
        return;
    }
    let layout = CloseDialogLayout::new(width, height, progress);
    let deleting_host = matches!(
        prompt.target,
        super::termviai_confirm::CloseTarget::DeleteHost(_)
            | super::termviai_confirm::CloseTarget::DeleteGroup(_)
    );
    let r = layout.card;
    let p = layout.padding;
    tile(tiles, 0., 0., width, height, "", "#090a12", INK, false);
    let dim = tiles.last_mut().unwrap();
    dim.opacity = 0.64 * progress;
    dim.zindex = 70;
    // Soft inset shadow and a quiet outline separate the card from live sessions.
    for (spread, opacity) in [(10., 0.12), (5., 0.18)] {
        tile(
            tiles,
            r.x - spread,
            r.y + 6. - spread,
            r.w + spread * 2.,
            r.h + spread * 2.,
            "",
            "#080911",
            INK,
            true,
        );
        let t = tiles.last_mut().unwrap();
        t.opacity = opacity * progress;
        t.corner_radius = 20.;
        t.zindex = 71;
    }
    let start = tiles.len();
    tile(tiles, r.x, r.y, r.w, r.h, "", "#45445c", INK, true);
    tiles.last_mut().unwrap().corner_radius = 16.;
    tile(
        tiles,
        r.x + 1.,
        r.y + 1.,
        r.w - 2.,
        r.h - 2.,
        "",
        SIDE,
        INK,
        true,
    );
    tiles.last_mut().unwrap().corner_radius = 15.;
    if r.h >= 180. {
        tile(
            tiles,
            r.x + p,
            r.y + p,
            44.,
            44.,
            "",
            "#3b2b3c",
            "#f5a6b8",
            true,
        );
        let icon = tiles.last_mut().unwrap();
        icon.icon = Some(if deleting_host {
            Icon::Trash
        } else {
            Icon::Power
        });
        icon.icon_size = 24.;
        icon.corner_radius = 12.;
        tile(
            tiles,
            r.x + p + 56.,
            r.y + p - 2.,
            r.w - p * 2. - 56.,
            28.,
            &prompt.title,
            SIDE,
            INK,
            false,
        );
    } else if r.h >= 90. {
        tile(
            tiles,
            r.x + p - 12.,
            r.y + p,
            r.w - p * 2. + 24.,
            24.,
            &prompt.title,
            SIDE,
            INK,
            false,
        );
    }
    if r.h >= 180. {
        tile(
            tiles,
            r.x + p + 56.,
            r.y + p + 25.,
            r.w - p * 2. - 56.,
            20.,
            if deleting_host {
                "REMOVE FROM HOSTS"
            } else {
                "CONFIRM DISCONNECT"
            },
            SIDE,
            MUTED,
            false,
        );
    }
    if r.h >= 210. {
        for (line, text) in
            dialog_lines(&prompt.detail, ((r.w - p * 2. - 24.) / 8.).max(1.) as usize)
                .into_iter()
                .take(2)
                .enumerate()
        {
            tile(
                tiles,
                r.x + p - 12.,
                r.y + 80. + line as f32 * 22.,
                r.w - p * 2. + 24.,
                22.,
                text,
                SIDE,
                "#b8bdd2",
                false,
            );
        }
    }
    if r.h >= 260. {
        tile(
            tiles,
            r.x + p,
            r.y + 138.,
            r.w - p * 2.,
            42.,
            &prompt.summary,
            "#2c2d41",
            INK,
            true,
        );
        tiles.last_mut().unwrap().icon = Some(Icon::Hosts);
    }
    if r.h >= 180. {
        tile(
            tiles,
            r.x + p,
            layout.cancel.y - 16.,
            r.w - p * 2.,
            1.,
            "",
            "#36374a",
            INK,
            false,
        );
    }
    let focus = if focused_confirm {
        layout.accept
    } else {
        layout.cancel
    };
    tile(
        tiles,
        focus.x - 2.,
        focus.y - 2.,
        focus.w + 4.,
        focus.h + 4.,
        "",
        ACCENT,
        INK,
        true,
    );
    button(
        tiles,
        hits,
        layout.cancel.x,
        layout.cancel.y,
        layout.cancel.w,
        layout.cancel.h,
        "Cancel",
        FIELD,
        Action::ConfirmCancel,
        hover,
    );
    button(
        tiles,
        hits,
        layout.accept.x,
        layout.accept.y,
        layout.accept.w,
        layout.accept.h,
        if r.w < 260. && prompt.confirm_label != "Closing…" {
            if deleting_host {
                "Delete"
            } else {
                "Close"
            }
        } else {
            &prompt.confirm_label
        },
        "#b65370",
        Action::ConfirmAccept,
        hover,
    );
    for t in &mut tiles[start..] {
        t.zindex = 72;
        t.opacity = progress;
    }
    *hits = layout.hits(width, height);
}

fn mix_color(
    a: window::color::LinearRgba,
    b: window::color::LinearRgba,
    amount: f32,
) -> window::color::LinearRgba {
    window::color::LinearRgba(
        a.0 + (b.0 - a.0) * amount,
        a.1 + (b.1 - a.1) * amount,
        a.2 + (b.2 - a.2) * amount,
        a.3 + (b.3 - a.3) * amount,
    )
}

fn is_monitor_danger(action: Option<&Action>) -> bool {
    matches!(
        action,
        Some(Action::Monitor(
            monitor_ui::Command::StopHost
                | monitor_ui::Command::StopScope
                | monitor_ui::Command::StopPid(_)
                | monitor_ui::Command::AcceptStop
        ))
    )
}

fn color(s: &str) -> window::color::LinearRgba {
    s.parse::<window::color::SrgbaTuple>()
        .expect("valid TermViAI palette color")
        .to_linear()
}

impl TermWindow {
    pub(super) fn termviai_tab_strip(&self) -> Vec<(usize, super::termviai_dock::Rect)> {
        self.termviai_ui
            .hits
            .iter()
            .filter_map(|hit| {
                if let Action::Tab(id) = hit.action {
                    Some((
                        id,
                        super::termviai_dock::Rect {
                            x: hit.x,
                            y: hit.y,
                            w: hit.w,
                            h: hit.h,
                        },
                    ))
                } else {
                    None
                }
            })
            .collect()
    }

    pub(super) fn termviai_sidebar_pixel_width(&self, dpi: f32) -> f32 {
        if self.config.termviai_ui {
            self.termviai_ui.sidebar_width(Instant::now()) * dpi / 96.
        } else {
            0.
        }
    }

    fn termviai_sync_sidebar_layout(&mut self, now: Instant) {
        if !self.config.termviai_ui {
            return;
        }
        let pixels = (self.termviai_ui.sidebar_width(now) * self.dimensions.dpi as f32 / 96.)
            .round() as usize;
        if self.termviai_ui.sidebar_layout_pixels != pixels {
            self.termviai_ui.sidebar_layout_pixels = pixels;
            if let Some(window) = self.window.clone() {
                self.apply_dimensions(&self.dimensions.clone(), None, &window, false);
            }
        }
    }

    pub(super) fn termviai_confirmation_input_active(&self) -> bool {
        self.config.termviai_ui
            && (self.termviai_confirm.is_active()
                || self.termviai_ui.confirm_keys.pending.is_some())
    }
    pub(super) fn termviai_input_generation(&self) -> u64 {
        self.termviai_ui.generation
    }
    pub(super) fn termviai_scrollbars_allowed(&self) -> bool {
        self.config.termviai_ui
            && !self.termviai_ui_input_active()
            && self.get_modal().is_none()
            && self.termviai_ui.tab_drag.is_none()
            && !self.termviai_pane_geometry_in_motion()
    }

    pub fn termviai_library_active(&self) -> bool {
        self.config.termviai_ui && self.termviai_ui.page != Page::Terminal
    }

    pub(super) fn termviai_ui_input_active(&self) -> bool {
        self.config.termviai_ui
            && (self.termviai_confirmation_input_active()
                || self.termviai_library_active()
                || self.termviai_ui.form.is_some()
                || self.termviai_ui.closing_form.is_some()
                || self.termviai_ui.tab_menu.is_some()
                || self.termviai_ui.host_menu.is_some()
                || self.termviai_ui.group_menu.is_some()
                || self.termviai_ui.host_picker.is_some()
                || (self.termviai_ui.page == Page::Terminal && self.termviai_ui.auth.active()))
    }

    fn termviai_save_form(&mut self) -> anyhow::Result<()> {
        if let Some((size_value, keepalive_value, confirm_close_tabs, audible_bell)) = self
            .termviai_ui
            .form
            .as_ref()
            .filter(|form| form.settings)
            .map(|form| {
                (
                    form.fields[0].value.clone(),
                    form.fields[1].value.clone(),
                    form.auth.confirm_close_tabs,
                    form.auth.audible_bell,
                )
            })
        {
            let size: f64 = size_value
                .trim()
                .parse()
                .context("Enter a font size in points.")?;
            let keepalive: u64 = keepalive_value
                .trim()
                .parse()
                .context("Enter the SSH keepalive interval in seconds.")?;
            self.termviai_set_preferences(
                size,
                keepalive,
                self.termviai_theme(),
                confirm_close_tabs,
                audible_bell,
            )?;
            self.termviai_ui.close_form();
            return Ok(());
        }
        if let Some((id, name)) = self
            .termviai_ui
            .form
            .as_ref()
            .and_then(|f| f.rename_tab.map(|id| (id, f.fields[0].value.clone())))
        {
            self.termviai_rename_tab(id, &name)?;
            self.termviai_ui.close_form();
            Ok(())
        } else {
            self.termviai_ui.save_form()
        }
    }

    fn termviai_connect(&mut self, mut host: Host) -> anyhow::Result<()> {
        host.validate()?;
        self.termviai_open_workspace(SavedLayout::Pane { host }, None, None, None)?;
        self.termviai_ui.new_tab_open = false;
        self.termviai_ui.discard_form();
        Ok(())
    }

    pub(super) fn reset_termviai_interaction(&mut self) {
        self.termviai_scrollbar_cancel();
        self.cancel_termviai_tab_drag();
        self.termviai_ui.input_drag = None;
        self.termviai_ui.host_menu = None;
        self.termviai_ui.group_menu = None;
        self.termviai_ui.pressed = None;
        self.termviai_ui.hover = None;
        self.termviai_ui.tab_menu = None;
        self.termviai_ui.confirm_keys.pending = None;
    }

    pub(super) fn termviai_prepare_close_confirmation(&mut self) {
        self.reset_termviai_interaction();
        self.termviai_ui.generation += 1;
        self.window_drag_position = None;
        self.current_mouse_capture = None;
        self.current_mouse_buttons.clear();
        self.dragging = None;
        self.last_mouse_click = None;
        self.dead_key_status = window::DeadKeyStatus::None;
    }

    pub(super) fn termviai_delete_host(&mut self, host: &Host) -> anyhow::Result<()> {
        self.termviai_ui.delete_host_at(host, &HostStore::path())
    }

    pub(super) fn termviai_delete_group(&mut self, group: &HostGroup) -> anyhow::Result<()> {
        self.termviai_ui.delete_group_at(group, &HostStore::path())
    }

    pub(super) fn termviai_group_delete_detail(&self, group: &HostGroup) -> String {
        let store = &self.termviai_ui.store;
        let hosts = store
            .hosts
            .iter()
            .filter(|h| store.host_group_id(h) == group.id)
            .count();
        let groups = store.child_groups(&group.id).len();
        let parent = if group.parent_id.is_empty() {
            "All Hosts".into()
        } else {
            tray_label(&store.group_path(&group.parent_id), 180.)
        };
        format!("Keep all hosts and subgroups.\n{hosts} direct hosts and {groups} subgroups move to {parent}.\nActive connections stay connected.")
    }

    fn termviai_action(&mut self, action: Action) -> anyhow::Result<()> {
        self.termviai_ui.generation += 1;
        match action {
            Action::Authenticate(id, command) => self.termviai_auth_action(id, command)?,
            Action::Forward(command) => {
                if let Err(e) = self.forwarding_action(command) {
                    self.termviai_ui.forward.error = format!("{e:#}");
                }
            }
            Action::Monitor(command) => {
                if matches!(
                    command,
                    monitor_ui::Command::Open
                        | monitor_ui::Command::Add
                        | monitor_ui::Command::Retry(_)
                ) {
                    self.termviai_ui.reload();
                }
                if command == monitor_ui::Command::Open {
                    self.termviai_ui.discard_form();
                    self.termviai_ui.page = Page::Monitor;
                }
                if matches!(
                    command,
                    monitor_ui::Command::Open | monitor_ui::Command::Add
                ) {
                    self.termviai_ui.query = Input::default();
                }
                let ui = &mut self.termviai_ui;
                if let Err(error) = ui.monitor.handle(command, &ui.store) {
                    ui.monitor.error = format!("{error:#}");
                }
                ui.search_focus = ui.monitor.dialog == Some(monitor_ui::Dialog::Picker)
                    && (ui.monitor.focus.is_none() || ui.monitor.focus == Some(Action::Search));
            }
            Action::ToggleSidebar => {
                let now = Instant::now();
                self.termviai_ui.toggle_sidebar(now);
                self.termviai_sync_sidebar_layout(now);
            }
            Action::ConfirmAccept => self.termviai_accept_close()?,
            Action::ConfirmCancel | Action::ConfirmDismiss => self.termviai_cancel_close(),
            Action::ConfirmCard => {}
            Action::Hosts | Action::Keys => {
                self.termviai_ui.page = if action == Action::Hosts {
                    Page::Hosts
                } else {
                    Page::Keys
                };
                self.termviai_ui.discard_form();
                self.termviai_ui.group.clear();
                self.termviai_ui.scroll = 0;
                self.termviai_ui.query = Input::default();
                self.termviai_ui.search_focus = true;
                self.termviai_ui.reload();
            }
            Action::NewTab | Action::AddTab => {
                self.termviai_ui.discard_form();
                self.termviai_ui.new_tab_open = true;
                self.termviai_ui.page = Page::NewTab;
                self.termviai_ui.query = Input::default();
                self.termviai_ui.search_focus = true;
                self.termviai_ui.scroll = 0;
                self.termviai_ui.workspace.data = WorkspaceStore::load()?;
                self.termviai_ui.tab_scroll = usize::MAX;
            }
            Action::CloseNewTab => {
                self.termviai_ui.new_tab_open = false;
                self.termviai_ui.page = if Mux::get()
                    .get_active_tab_for_window(self.mux_window_id)
                    .is_some()
                {
                    Page::Terminal
                } else {
                    Page::Hosts
                };
            }
            Action::RenameTab(id) => {
                let tab = Mux::get().get_tab(id).context("This tab closed.")?;
                let name = self.termviai_tab_label(&tab);
                self.termviai_ui.open_rename(id, name);
            }
            Action::SaveWorkspace(id) => {
                self.termviai_ui.tab_menu = None;
                self.termviai_save_workspace(id)?;
            }
            Action::DismissMenu => {
                self.termviai_ui.tab_menu = None;
                self.termviai_ui.host_menu = None;
                self.termviai_ui.group_menu = None;
            }
            Action::EditMenuHost => {
                if let Some((host, _, _)) = self.termviai_ui.host_menu.take() {
                    self.termviai_ui.open_form(false, Some(host));
                }
            }
            Action::DuplicateHost => {
                if let Some((host, _, _)) = self.termviai_ui.host_menu.take() {
                    let mut store = HostStore::load()?;
                    store.duplicate_host(&host)?;
                    store.save()?;
                    self.termviai_ui.store = store;
                }
            }
            Action::DeleteHost => {
                if let Some((host, _, _)) = self.termviai_ui.host_menu.take() {
                    self.termviai_ui.error.clear();
                    self.termviai_request_close(super::termviai_confirm::CloseTarget::DeleteHost(
                        host,
                    ));
                }
            }
            Action::OpenSaved(id) => {
                let group = self
                    .termviai_ui
                    .workspace
                    .data
                    .saved
                    .iter()
                    .find(|g| g.id == id)
                    .context("This workspace changed. Reopen New Tab.")?
                    .clone();
                self.termviai_open_workspace(group.layout, Some(group.name), Some(id), None)?;
                self.termviai_ui.new_tab_open = false;
            }
            Action::RemoveSaved(id, stamp) => {
                let entry = self
                    .termviai_ui
                    .workspace
                    .data
                    .saved
                    .iter()
                    .find(|entry| entry.id == id && entry.updated_at_ms == stamp)
                    .context("This workspace changed. Reopen New Tab.")?
                    .clone();
                self.termviai_ui.workspace.data.remove_saved(&entry)?;
                self.termviai_ui
                    .workspace
                    .saved_ids
                    .retain(|_, saved| saved != &id);
                for other in crate::frontend::front_end().gui_windows() {
                    let id = id.clone();
                    other
                        .window
                        .notify(super::TermWindowNotif::Apply(Box::new(move |window| {
                            window
                                .termviai_ui
                                .workspace
                                .saved_ids
                                .retain(|_, saved| saved != &id);
                            match crate::workspaces::WorkspaceStore::load() {
                                Ok(data) => window.termviai_ui.workspace.data = data,
                                Err(error) => window.termviai_ui.error = format!("{error:#}"),
                            }
                            if let Some(window) = &window.window {
                                window.invalidate();
                            }
                        })));
                }
            }
            Action::ConnectRecent(index) => {
                let host = self
                    .termviai_ui
                    .workspace
                    .data
                    .recent
                    .get(index)
                    .context("This recent connection changed.")?
                    .host
                    .clone();
                self.termviai_connect(host)?;
            }
            Action::RemoveRecent(index, stamp) => {
                let entry = self
                    .termviai_ui
                    .workspace
                    .data
                    .recent
                    .get(index)
                    .filter(|entry| entry.last_connected_ms == stamp)
                    .context("This recent connection changed. Please select it again.")?
                    .clone();
                self.termviai_ui.workspace.data.remove_recent(&entry)?;
            }
            Action::ToggleTray => {
                self.termviai_ui.tray_expanded = !self.termviai_ui.tray_expanded;
                self.termviai_ui.tray_motion.set_target(
                    if self.termviai_ui.tray_expanded {
                        1.
                    } else {
                        0.
                    },
                    Instant::now(),
                    Duration::from_millis(200),
                );
                self.termviai_sync_terminal_layout();
            }
            Action::PrevMember => {
                self.termviai_ui.pane_scroll = self.termviai_ui.pane_scroll.saturating_sub(1)
            }
            Action::NextMember => self.termviai_ui.pane_scroll += 1,
            Action::TabBroadcast(id) => {
                self.termviai_sync_broadcast();
                self.termviai_broadcast.toggle_group(id);
                self.termviai_ui.error.clear();
            }
            Action::Settings => {
                let size = self.termviai_global_font_size();
                let keepalive = self.termviai_ssh_keepalive_interval();
                let theme = self.termviai_fonts.theme();
                self.termviai_ui.open_settings(size, keepalive);
                self.termviai_ui.form.as_mut().unwrap().auth.theme = Some(theme);
                self.termviai_ui
                    .form
                    .as_mut()
                    .unwrap()
                    .auth
                    .confirm_close_tabs = self.termviai_fonts.confirm_close_tabs();
                self.termviai_ui.form.as_mut().unwrap().auth.audible_bell = self
                    .termviai_fonts
                    .audible_bell(true, &self.config.audible_bell);
            }
            Action::ToggleBellSound => {
                if let Some(form) = self.termviai_ui.form.as_mut().filter(|f| f.settings) {
                    form.auth.audible_bell = !form.auth.audible_bell;
                    form.auth.theme_focus = false;
                    form.focus = 3;
                    form.reveal_focus = true;
                }
            }
            Action::ToggleCloseConfirmation => {
                if let Some(form) = self.termviai_ui.form.as_mut().filter(|f| f.settings) {
                    form.auth.confirm_close_tabs = !form.auth.confirm_close_tabs;
                    form.auth.theme_focus = false;
                    form.focus = 2;
                    form.reveal_focus = true;
                }
            }
            Action::Theme(theme) => {
                if let Some(form) = self.termviai_ui.form.as_mut().filter(|f| f.settings) {
                    form.auth.theme = Some(theme);
                    form.auth.theme_focus = true;
                    form.reveal_focus = false;
                }
            }
            Action::TabMenu(id) => {
                if let Some(hit) = self
                    .termviai_ui
                    .hits
                    .iter()
                    .find(|h| h.action == Action::Tab(id))
                {
                    self.termviai_ui.tab_menu = Some((id, hit.x, hit.y + hit.h + 7.));
                }
            }

            Action::AddHost => self.termviai_ui.open_form(false, None),
            Action::AddHostMenu => {
                let group = self.termviai_ui.group.clone();
                self.termviai_ui.open_group_menu(&group, true)?;
            }
            Action::GroupMenu(id) => self.termviai_ui.open_group_menu(&id, false)?,
            Action::NewGroupHost | Action::ExistingGroupHosts => {
                let target = if self.termviai_ui.group_menu.is_some() {
                    self.termviai_ui.menu_group()?
                } else {
                    self.termviai_ui.group.clone()
                };
                if action == Action::ExistingGroupHosts {
                    self.termviai_ui.open_existing_hosts(target)?;
                } else {
                    let store = HostStore::load()?;
                    anyhow::ensure!(
                        target.is_empty() || store.group(&target).is_some(),
                        "The group was deleted."
                    );
                    self.termviai_ui.store = store;
                    self.termviai_ui.open_group_host(target)?;
                }
            }
            Action::DeleteGroup => {
                let group = self
                    .termviai_ui
                    .group_menu
                    .as_ref()
                    .and_then(|m| m.group.clone())
                    .context("Reopen the group menu.")?;
                self.termviai_request_close(super::termviai_confirm::CloseTarget::DeleteGroup(
                    group,
                ));
            }
            Action::PickHost(index) => {
                if let Some(picker) = &mut self.termviai_ui.host_picker {
                    if index < picker.candidates.len() {
                        if !picker.selected.remove(&index) {
                            picker.selected.insert(index);
                        }
                        picker.focus = index;
                    }
                }
            }
            Action::AcceptHostPicker => self.termviai_ui.save_host_picker_at(&HostStore::path())?,
            Action::CancelHostPicker => {
                self.termviai_ui.host_picker = None;
                self.termviai_ui.error.clear();
            }
            Action::AddGroup => self.termviai_ui.open_group(),
            Action::AddKey => self.termviai_ui.open_key(None),
            Action::EditKey(index) => {
                let key = self
                    .termviai_ui
                    .store
                    .keys
                    .get(index)
                    .context("Key no longer exists")?
                    .clone();
                self.termviai_ui.open_key(Some(key));
            }
            Action::DeleteKey => {
                let form = self.termviai_ui.form.as_mut().context("No key open")?;
                if !form.auth.confirm_delete {
                    form.auth.confirm_delete = true;
                } else {
                    self.termviai_ui.delete_key_at(&HostStore::path())?;
                }
            }
            Action::AddIdentity => self.termviai_ui.open_identity(None),
            Action::EditIdentity(index) => {
                let identity = self
                    .termviai_ui
                    .store
                    .identities
                    .get(index)
                    .context("Identity no longer exists")?
                    .clone();
                self.termviai_ui.open_identity(Some(identity));
            }
            Action::AuthMode(mode) => {
                self.termviai_ui.error.clear();
                if let Some(f) = &mut self.termviai_ui.form {
                    f.set_auth_mode(mode);
                }
            }
            Action::KeySource(keychain) => {
                self.termviai_ui.error.clear();
                if let Some(f) = &mut self.termviai_ui.form {
                    f.auth.keychain_key = keychain;
                    f.auth.picker_open = false;
                    f.reveal_focus = false;
                    if !f.focusable_fields().contains(&f.focus) {
                        f.focus = 7;
                    }
                }
            }
            Action::AuthPicker => {
                if let Some(f) = &mut self.termviai_ui.form {
                    f.auth.picker_open = !f.auth.picker_open;
                    f.auth.picker_scroll = 0;
                }
            }
            Action::CloseAuthPicker => {
                if let Some(f) = &mut self.termviai_ui.form {
                    f.auth.picker_open = false;
                }
            }
            Action::UseIdentity(index) => {
                self.termviai_ui.error.clear();
                let id = self
                    .termviai_ui
                    .store
                    .identities
                    .get(index)
                    .context("Identity no longer exists")?
                    .id
                    .clone();
                if let Some(f) = &mut self.termviai_ui.form {
                    f.auth.selected_identity = id;
                    f.auth.picker_open = false;
                }
            }
            Action::RevealPassword => {
                if let Some(f) = &mut self.termviai_ui.form {
                    f.auth.reveal = !f.auth.reveal;
                }
            }
            Action::DeleteIdentity => {
                let f = self.termviai_ui.form.as_mut().context("No identity open")?;
                if !f.auth.confirm_delete {
                    f.auth.confirm_delete = true;
                } else if let Some(original) = &f.auth.original_identity {
                    let mut store = HostStore::load()?;
                    anyhow::ensure!(
                        !store.hosts.iter().any(|h| h.identity_id == original.id),
                        "This identity is used by a Host. Change that host's authentication first."
                    );
                    let index = store
                        .identities
                        .iter()
                        .position(|i| i == original)
                        .context("This identity changed. Reopen it.")?;
                    store.identities.remove(index);
                    store.save()?;
                    wezterm_ssh::credentials::delete(&original.id)?;
                    self.termviai_ui.store = store;
                    self.termviai_ui.close_form();
                }
            }

            Action::Cancel => {
                self.termviai_ui.close_form();
                self.termviai_ui.error.clear();
            }
            Action::Save => self.termviai_save_form()?,
            Action::HostMenu(i) => self.termviai_ui.open_host_menu(i)?,
            Action::Connect(i) => {
                let h = self
                    .termviai_ui
                    .store
                    .hosts
                    .get(i)
                    .context("Host no longer exists")?
                    .clone();
                self.termviai_connect(h)?;
            }
            Action::QuickConnect => {
                let h = Host::quick_connect(&self.termviai_ui.query.value)?;
                self.termviai_connect(h)?;
            }
            Action::Field(i) => {
                if let Some(f) = &mut self.termviai_ui.form {
                    f.auth.theme_focus = false;
                    f.focus = i;
                    f.reveal_focus = true;
                }
            }
            Action::Search => self.termviai_ui.search_focus = true,
            Action::Group(g) => {
                self.termviai_ui.navigate_group(g);
            }
            Action::UseKey(i) => {
                self.termviai_ui.error.clear();
                let label = self
                    .termviai_ui
                    .store
                    .keys
                    .get(i)
                    .context("Key no longer exists")?
                    .label
                    .clone();
                if let Some(f) = &mut self.termviai_ui.form {
                    f.auth.selected_key = label;
                    f.auth.picker_open = false;
                }
            }
            Action::Tab(id) | Action::CloseTab(id) => {
                let mux = Mux::get();
                let index = mux
                    .get_window(self.mux_window_id)
                    .and_then(|w| w.iter_tabs().position(|t| t.tab_id() == id));
                if let Some(i) = index {
                    if matches!(action, Action::CloseTab(_)) {
                        self.termviai_ui.tab_menu = None;
                        self.close_specific_tab(i, true);
                    } else {
                        self.termviai_ui.page = Page::Terminal;
                        self.termviai_ui.discard_form();
                        self.activate_tab(i as isize)?;
                    }
                }
            }
            Action::PrevTab => {
                self.termviai_ui.tab_scroll = self.termviai_ui.tab_scroll.saturating_sub(1)
            }
            Action::NextTab => self.termviai_ui.tab_scroll += 1,
            Action::PrevGroup => {
                self.termviai_ui.group_scroll = self.termviai_ui.group_scroll.saturating_sub(1)
            }
            Action::NextGroup => {
                self.termviai_ui.group_scroll = self.termviai_ui.group_scroll.saturating_add(1)
            }
            Action::Minimize => {
                if let Some(w) = &self.window {
                    w.hide();
                }
            }
            Action::Maximize => {
                if let Some(w) = &self.window {
                    if self.window_state.contains(WindowState::MAXIMIZED) {
                        w.restore();
                    } else {
                        w.maximize();
                    }
                }
            }
            Action::Close => {
                if let Some(w) = self.window.clone() {
                    self.close_requested(&w);
                }
            }
            Action::BroadcastAll
            | Action::BroadcastNone
            | Action::Member(_)
            | Action::PaneBroadcast(_) => {
                self.termviai_sync_broadcast();
                let mux = Mux::get();
                let tab = mux
                    .get_active_tab_for_window(self.mux_window_id)
                    .context("No active tab")?;
                if let Some(state) = self.termviai_broadcast.tabs.get_mut(&tab.tab_id()) {
                    match action {
                        Action::BroadcastAll => {
                            state.select_all();
                            state.set_enabled(true);
                        }
                        Action::BroadcastNone => state.select_none(),
                        Action::Member(id) | Action::PaneBroadcast(id) => {
                            toggle_participant(state, id)?;
                        }
                        _ => unreachable!(),
                    }
                }
                self.termviai_ui.error.clear();
            }
            Action::FocusPane(id) => {
                let mux = Mux::get();
                let tab = mux
                    .get_active_tab_for_window(self.mux_window_id)
                    .context("No active tab")?;
                if tab.contains_pane(id) {
                    if let Some(pane) = mux.get_pane(id) {
                        tab.set_zoomed(false);
                        tab.set_active_pane(&pane);
                    }
                }
            }
            Action::ReconnectPane(id) => self.termviai_reconnect_pane(id),
            Action::ReconnectGroup(id) => self.termviai_reconnect_group(id),
            Action::RemovePane(id) => self.close_specific_pane(id, true),
            Action::PaneError(id) => {
                self.termviai_broadcast.pane_errors.remove(&id);
                self.termviai_ui.workspace.reconnect_errors.remove(&id);
                if let Some((_, _, tab)) = Mux::get().resolve_pane_id(id) {
                    self.termviai_ui.terminal_errors.remove(&tab);
                }
            }
            Action::Drag | Action::Drawer => {}
        }
        self.update_title();
        Ok(())
    }

    pub fn termviai_mouse(&mut self, event: &MouseEvent, context: &dyn WindowOps) -> bool {
        if self.config.termviai_ui && self.termviai_confirm.is_active() {
            context.set_cursor(Some(CursorIcon::Default));
            if self.termviai_confirm.closing {
                return true;
            }
            let scale = self.dimensions.dpi as f32 / 96.;
            let width = self.dimensions.pixel_width as f32 / scale;
            let height = (self.dimensions.pixel_height as f32
                - self.get_os_border().top.get() as f32)
                / scale;
            let x = event.coords.x as f32 / scale;
            let y = (event.coords.y as f32 - self.get_os_border().top.get() as f32) / scale;
            // Recompute instead of trusting hits from the previous animation frame.
            let layout = CloseDialogLayout::new(
                width,
                height,
                self.termviai_confirm.motion.value(Instant::now()),
            );
            let group_delete = self.termviai_confirm.prompt.as_ref().is_some_and(|p| {
                matches!(
                    p.target,
                    super::termviai_confirm::CloseTarget::DeleteGroup(_)
                )
            });
            let layout = if group_delete {
                CloseDialogLayout::group_delete(
                    width,
                    height,
                    self.termviai_confirm.motion.value(Instant::now()),
                )
            } else {
                layout
            };
            let mut dialog_hits = layout.hits(width, height);
            if group_delete {
                dialog_hits.push(Hit {
                    x: layout.card.x + layout.card.w - 48.,
                    y: layout.card.y + 20.,
                    w: 24.,
                    h: 28.,
                    action: Action::ConfirmCancel,
                });
            }
            let over = hit_action(&dialog_hits, x, y);
            match event.kind {
                MouseEventKind::Move => {
                    if self.termviai_ui.hover != over {
                        self.termviai_ui.hover = over.clone();
                        context.invalidate();
                    }
                    if matches!(over, Some(Action::ConfirmCancel | Action::ConfirmAccept)) {
                        context.set_cursor(Some(CursorIcon::Pointer));
                    }
                }
                MouseEventKind::Press(MousePress::Left) => {
                    if matches!(over, Some(Action::ConfirmCancel | Action::ConfirmAccept)) {
                        self.termviai_confirm.focused_confirm = over == Some(Action::ConfirmAccept);
                    }
                    self.termviai_ui.pressed = over;
                    context.invalidate();
                }
                MouseEventKind::Release(MousePress::Left) => {
                    let pressed = self.termviai_ui.pressed.take();
                    if pressed == over {
                        if let Some(action) = over {
                            if let Err(error) = self.termviai_action(action) {
                                self.termviai_ui.error = format!("{error:#}");
                            }
                        }
                    }
                    context.invalidate();
                }
                _ => {}
            }
            return true;
        }
        // An existing terminal selection or UI drag owns its release event,
        // even when the pointer moves across the sidebar or application tabs.
        if self.window_drag_position.is_some()
            || (!self.termviai_library_active()
                && (self.current_mouse_capture.is_some() || self.dragging.is_some()))
        {
            return false;
        }
        if !self.config.termviai_ui || self.get_modal().is_some() {
            if self.termviai_ui.tab_drag.is_some() {
                self.reset_termviai_interaction();
            }
            return false;
        }
        let scale = self.dimensions.dpi as f32 / 96.;
        let x = event.coords.x as f32 / scale;
        let y = (event.coords.y as f32 - self.get_os_border().top.get() as f32) / scale;
        let over = hit_action(&self.termviai_ui.hits, x, y);
        let capture = (self.termviai_ui_input_active()
            && !(self.termviai_ui.page == Page::Terminal
                && self.termviai_ui.form.is_none()
                && self.termviai_ui.auth.active()
                && self.termviai_ui.tab_menu.is_none()))
            || over.is_some()
            || x < self.termviai_ui.sidebar_width(Instant::now())
            || y < 52.
            || self.termviai_ui.pressed.is_some()
            || self.termviai_ui.input_drag.is_some()
            || self.termviai_ui.tab_drag.is_some();
        if !capture {
            if matches!(event.kind, MouseEventKind::Move) && self.termviai_ui.hover.take().is_some()
            {
                context.invalidate();
            }
            return false;
        }
        self.current_mouse_event = Some(event.clone());
        if self.termviai_ui.page == Page::Forwarding
            && self.termviai_ui.form.is_none()
            && self.termviai_ui.forward.scrollbar_mouse(
                &event.kind,
                x,
                y,
                event.mouse_buttons.contains(window::MouseButtons::LEFT),
            )
        {
            context.invalidate();
            return true;
        }
        if self.termviai_ui.page == Page::Monitor
            && self.termviai_ui.form.is_none()
            && self.termviai_ui.monitor.scrollbar_mouse(
                &event.kind,
                x,
                y,
                event.mouse_buttons.contains(window::MouseButtons::LEFT),
            )
        {
            self.termviai_ui.pressed = None;
            self.termviai_ui.hover = None;
            context.set_cursor(Some(CursorIcon::Default));
            context.invalidate();
            return true;
        }
        if matches!(
            event.kind,
            MouseEventKind::Move | MouseEventKind::Release(MousePress::Left)
        ) {
            if let Some(action) = self.termviai_ui.input_drag.clone() {
                if event.mouse_buttons.contains(window::MouseButtons::LEFT)
                    || matches!(event.kind, MouseEventKind::Release(MousePress::Left))
                {
                    let position = self
                        .termviai_ui
                        .input_hits
                        .iter()
                        .find(|hit| hit.action == action)
                        .map(|hit| {
                            let position = hit.position(x);
                            if x > hit.x + hit.positions.last().copied().unwrap_or(0.) + 4. {
                                position + 1
                            } else if x < hit.x - 4. {
                                position.saturating_sub(1)
                            } else {
                                position
                            }
                        });
                    if let (Some(position), Some(input)) = (position, self.termviai_ui.input()) {
                        input.move_to(position, true);
                        self.termviai_ui.generation += 1;
                    }
                }
                if !event.mouse_buttons.contains(window::MouseButtons::LEFT)
                    || matches!(event.kind, MouseEventKind::Release(MousePress::Left))
                {
                    self.termviai_ui.input_drag = None;
                }
                context.set_cursor(Some(CursorIcon::Text));
                context.invalidate();
                return true;
            }
        }
        if matches!(event.kind, MouseEventKind::Press(MousePress::Left))
            && matches!(
                over,
                Some(
                    Action::Field(_)
                        | Action::Search
                        | Action::Forward(forwarding_ui::Command::Field(_))
                        | Action::Authenticate(_, auth_ui::Command::Field(_))
                )
            )
        {
            let action = over.clone().unwrap();
            let position = self
                .termviai_ui
                .input_hits
                .iter()
                .find(|hit| hit.action == action)
                .map(|hit| hit.position(x))
                .unwrap_or(0);
            let _ = self.termviai_action(action.clone());
            if let Some(input) = self.termviai_ui.input() {
                input.move_to(position, event.modifiers.contains(Modifiers::SHIFT));
                input.anchor.get_or_insert(input.cursor);
            }
            self.termviai_ui.input_drag = Some(action);
            self.termviai_ui.pressed = None;
            context.set_cursor(Some(CursorIcon::Text));
            context.invalidate();
            return true;
        }
        match event.kind {
            MouseEventKind::Move => {
                if self.termviai_ui.tab_drag.is_some() {
                    if !event.mouse_buttons.contains(window::MouseButtons::LEFT) {
                        self.reset_termviai_interaction();
                        context.set_cursor(Some(CursorIcon::Default));
                    } else {
                        self.update_termviai_tab_drag(x, y);
                        context.set_cursor(Some(CursorIcon::Grabbing));
                    }
                    return true;
                }
                // Windows performs caption hit testing before the next button press.
                if over == Some(Action::Drag) {
                    context.set_window_drag_position(event.screen_coords);
                }
                if self.termviai_ui.hover != over {
                    self.termviai_ui.hover = over.clone();
                    self.termviai_ui.hover_started = Instant::now();
                    context.invalidate();
                }
                context.set_cursor(Some(
                    if matches!(
                        over,
                        Some(
                            Action::Field(_)
                                | Action::Search
                                | Action::Forward(forwarding_ui::Command::Field(_))
                                | Action::Authenticate(_, auth_ui::Command::Field(_))
                        )
                    ) {
                        CursorIcon::Text
                    } else if over.is_some()
                        && !matches!(over, Some(Action::Drag | Action::Drawer | Action::Cancel))
                    {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    },
                ));
            }
            MouseEventKind::Press(MousePress::Right) => {
                if let Some(
                    Action::Tab(id)
                    | Action::CloseTab(id)
                    | Action::TabBroadcast(id)
                    | Action::ReconnectGroup(id),
                ) = over
                {
                    self.termviai_ui.tab_menu = Some((id, x, y));
                    self.termviai_ui.pressed = None;
                    self.termviai_ui.generation += 1;
                    context.invalidate();
                }
            }
            MouseEventKind::Press(MousePress::Left) => {
                if over == Some(Action::Drag) {
                    if !self
                        .window_state
                        .intersects(WindowState::MAXIMIZED | WindowState::FULL_SCREEN)
                    {
                        self.window_drag_position = Some(event.clone());
                    }
                    context.request_drag_move();
                } else {
                    if let Some(Action::Tab(id)) = &over {
                        self.begin_termviai_tab_drag(*id, x, y);
                    } else if let Some(Action::FocusPane(id)) = &over {
                        self.begin_termviai_pane_drag(*id, x, y);
                    }
                    self.termviai_ui.pressed = over;
                    context.invalidate();
                }
            }
            MouseEventKind::Release(MousePress::Left) => {
                if self.termviai_ui.tab_drag.is_some() {
                    context.set_cursor(Some(if matches!(over, Some(Action::Tab(_))) {
                        CursorIcon::Pointer
                    } else {
                        CursorIcon::Default
                    }));
                    self.update_termviai_tab_drag(x, y);
                    match self.finish_termviai_tab_drag() {
                        Ok(false) => {}
                        result => {
                            if let Err(error) = result {
                                self.termviai_ui.error = format!("{error:#}");
                            }
                            self.termviai_ui.pressed = None;
                            self.termviai_ui.hover = None;
                            context.invalidate();
                            return true;
                        }
                    }
                }
                let pressed = self.termviai_ui.pressed.take();
                if pressed == over {
                    if let Some(a) = over {
                        if let Err(e) = self.termviai_action(a) {
                            self.termviai_ui.error = format!("{e:#}");
                        }
                    }
                }
                context.invalidate();
            }
            MouseEventKind::VertWheel(amount) => {
                if self.termviai_ui.page == Page::Terminal
                    && self.termviai_ui.form.is_none()
                    && self
                        .termviai_ui
                        .auth
                        .scroll_at(x, y, -(amount as f32) * 28.)
                {
                    context.invalidate();
                    return true;
                }
                if self.termviai_ui.page == Page::Forwarding && self.termviai_ui.form.is_none() {
                    self.termviai_ui.forward.scroll_by(-(amount as f32) * 24.);
                    context.invalidate();
                    return true;
                }
                if self.termviai_ui.page == Page::Monitor && self.termviai_ui.form.is_none() {
                    let m = &mut self.termviai_ui.monitor;
                    let step = amount.unsigned_abs().max(1) as usize;
                    m.scroll_by(if amount > 0 {
                        -(step as isize)
                    } else {
                        step as isize
                    });
                    context.invalidate();
                    return true;
                }
                if let Some(picker) = &mut self.termviai_ui.host_picker {
                    let step = amount.unsigned_abs().max(1) as usize;
                    picker.scroll = if amount > 0 {
                        picker.scroll.saturating_sub(step)
                    } else {
                        picker.scroll.saturating_add(step)
                    };
                    context.invalidate();
                    return true;
                }
                if self.termviai_ui.tab_drag.is_some() && y < 52. {
                    let step = amount.unsigned_abs().max(1) as usize;
                    self.termviai_ui.tab_scroll = if amount > 0 {
                        self.termviai_ui.tab_scroll.saturating_sub(step)
                    } else {
                        self.termviai_ui.tab_scroll.saturating_add(step)
                    };
                    context.invalidate();
                    return true;
                }
                if self.termviai_ui.closing_form.is_some() {
                    return true;
                }
                if self.termviai_ui.page == Page::Terminal
                    && self.termviai_ui.form.is_none()
                    && self.termviai_ui.broadcast_tray_height() > 0.
                    && y >= (self.dimensions.pixel_height as f32 / scale
                        - self.termviai_ui.broadcast_tray_height())
                {
                    let step = amount.unsigned_abs().max(1) as usize;
                    self.termviai_ui.pane_scroll = if amount > 0 {
                        self.termviai_ui.pane_scroll.saturating_sub(step)
                    } else {
                        self.termviai_ui.pane_scroll.saturating_add(step)
                    };
                    context.invalidate();
                    return true;
                }
                let layout = DrawerLayout::for_form(
                    self.dimensions.pixel_width as f32 / scale,
                    (self.dimensions.pixel_height as f32 - self.get_os_border().top.get() as f32)
                        / scale,
                    self.termviai_ui.form.as_ref().is_some_and(Form::is_host),
                );
                if let Some(form) = &mut self.termviai_ui.form {
                    if form.auth.picker_open {
                        form.auth.picker_scroll = if amount > 0 {
                            form.auth
                                .picker_scroll
                                .saturating_sub(amount.unsigned_abs() as usize)
                        } else {
                            form.auth
                                .picker_scroll
                                .saturating_add(amount.unsigned_abs() as usize)
                        };
                        context.invalidate();
                        return true;
                    }
                    if x >= layout.x
                        + (1. - self.termviai_ui.drawer_motion.value(Instant::now())) * layout.width
                        && y >= 148.
                        && y < layout.footer + 32.
                    {
                        let step = amount.unsigned_abs().max(1) as usize;
                        form.first_row = if amount > 0 {
                            form.first_row.saturating_sub(step)
                        } else {
                            form.first_row.saturating_add(step)
                        };
                        form.reveal_focus = false;
                        context.invalidate();
                    }
                } else if self.termviai_library_active() {
                    let step = amount.unsigned_abs().max(1) as usize;
                    self.termviai_ui.scroll = if amount > 0 {
                        self.termviai_ui.scroll.saturating_sub(step)
                    } else {
                        (self.termviai_ui.scroll + step).min(self.termviai_ui.max_scroll)
                    };
                    context.invalidate();
                }
            }
            _ => {}
        }
        true
    }

    pub fn termviai_key(&mut self, event: &KeyEvent, context: &dyn WindowOps) -> bool {
        if self.termviai_confirmation_input_active() {
            let action = self.termviai_ui.confirm_keys.event(
                &event.key,
                event.modifiers,
                event.key_is_down,
                self.termviai_confirm.focused_confirm,
            );
            // Execute on release: key repeats and the matching release never
            // reach a restored SSH session or an editor behind the dialog.
            if self.termviai_confirm.closing || !self.termviai_confirm.is_active() {
                return true;
            }
            match action {
                Some(CloseKeyAction::Cancel) => self.termviai_cancel_close(),
                Some(CloseKeyAction::Focus(focus)) => self.termviai_confirm.focused_confirm = focus,
                Some(CloseKeyAction::Accept) => {
                    if let Err(error) = self.termviai_accept_close() {
                        self.termviai_ui.error = format!("{error:#}");
                    }
                }
                None => {}
            }
            context.invalidate();
            return true;
        }
        if !self.config.termviai_ui || self.get_modal().is_some() {
            if self.termviai_ui.tab_drag.is_some() {
                self.reset_termviai_interaction();
            }
            return false;
        }
        if self.termviai_ui.tab_drag.is_some() {
            if event.key_is_down && event.key == KeyCode::Char('\u{1b}') {
                self.reset_termviai_interaction();
                context.invalidate();
            }
            return true;
        }
        if event.key_is_down
            && event.modifiers.contains(Modifiers::CTRL | Modifiers::SHIFT)
            && matches!(event.key, KeyCode::Char('h' | 'H'))
        {
            if let Err(e) = self.termviai_action(Action::Hosts) {
                self.termviai_ui.error = e.to_string();
            }
            context.invalidate();
            return true;
        }
        if self.termviai_ui.page == Page::Forwarding
            && self.termviai_ui.form.is_none()
            && self.forwarding_key(event, context)
        {
            return true;
        }
        if self.termviai_ui.page == Page::Monitor
            && self.termviai_ui.form.is_none()
            && self.termviai_monitor_key(event, context)
        {
            return true;
        }
        if let Some(picker) = &mut self.termviai_ui.host_picker {
            if !event.key_is_down {
                return true;
            }
            let count = picker.candidates.len();
            let mut action = None;
            match event.key {
                KeyCode::Char('\u{1b}') => action = Some(Action::CancelHostPicker),
                KeyCode::Char('\t') => {
                    picker.focus = if event.modifiers.contains(Modifiers::SHIFT) {
                        (picker.focus + count + 1) % (count + 2)
                    } else {
                        (picker.focus + 1) % (count + 2)
                    };
                    if picker.focus < count {
                        picker.scroll = picker.focus;
                    }
                }
                KeyCode::UpArrow => {
                    picker.focus = picker.focus.saturating_sub(1);
                    picker.scroll = picker.focus.min(count.saturating_sub(1));
                }
                KeyCode::DownArrow => {
                    picker.focus = (picker.focus + 1).min(count + 1);
                    if picker.focus < count {
                        picker.scroll = picker.focus;
                    }
                }
                KeyCode::Char(' ' | '\r') => {
                    action = Some(if picker.focus < count {
                        Action::PickHost(picker.focus)
                    } else if picker.focus == count {
                        Action::CancelHostPicker
                    } else {
                        Action::AcceptHostPicker
                    })
                }
                _ => {}
            }
            if let Some(action) = action {
                if let Err(e) = self.termviai_action(action) {
                    self.termviai_ui.error = format!("{e:#}");
                }
            }
            context.invalidate();
            return true;
        }
        if self.termviai_ui.tab_menu.is_some()
            || self.termviai_ui.host_menu.is_some()
            || self.termviai_ui.group_menu.is_some()
        {
            if event.key_is_down && event.key == KeyCode::Char('\u{1b}') {
                self.termviai_ui.tab_menu = None;
                self.termviai_ui.host_menu = None;
                self.termviai_ui.group_menu = None;
                context.invalidate();
            }
            return true;
        }
        if self.termviai_ui.page == Page::Terminal
            && self.termviai_ui.form.is_none()
            && event.modifiers.contains(Modifiers::CTRL)
            && matches!(event.key, KeyCode::Char('s' | 'S'))
        {
            if event.key_is_down {
                if let Some(tab) = Mux::get().get_active_tab_for_window(self.mux_window_id) {
                    if let Err(error) = self.termviai_save_workspace(tab.tab_id()) {
                        self.termviai_ui.error = format!("{error:#}");
                    }
                }
                context.invalidate();
            }
            return true;
        }
        if self.termviai_auth_key(event, context) {
            return true;
        }
        if !self.termviai_ui_input_active() {
            return false;
        }
        if !event.key_is_down || self.termviai_ui.closing_form.is_some() {
            return true;
        }
        if let Some(form) = self.termviai_ui.form.as_mut().filter(|f| f.settings) {
            if !form.auth.theme_focus
                && matches!(form.focus, 2 | 3)
                && matches!(event.key, KeyCode::Char(' ' | '\r'))
            {
                if form.focus == 2 {
                    form.auth.confirm_close_tabs = !form.auth.confirm_close_tabs;
                } else {
                    form.auth.audible_bell = !form.auth.audible_bell;
                }
                context.invalidate();
                return true;
            }
            if form.auth.theme_focus
                && matches!(
                    event.key,
                    KeyCode::LeftArrow
                        | KeyCode::RightArrow
                        | KeyCode::UpArrow
                        | KeyCode::DownArrow
                )
            {
                let current = form.auth.theme.unwrap_or_default() as usize;
                let previous = matches!(event.key, KeyCode::LeftArrow | KeyCode::UpArrow);
                form.auth.theme = Some(Theme::ALL[(current + if previous { 2 } else { 1 }) % 3]);
                form.first_row = 0;
                form.reveal_focus = false;
                context.invalidate();
                return true;
            }
            if event.key == KeyCode::Char('\t') {
                let backwards = event.modifiers.contains(Modifiers::SHIFT);
                if form.auth.theme_focus {
                    form.auth.theme_focus = false;
                    form.focus = if backwards { 3 } else { 0 };
                    form.reveal_focus = true;
                } else if (backwards && form.focus == 0) || (!backwards && form.focus == 3) {
                    form.auth.theme_focus = true;
                    form.first_row = 0;
                    form.reveal_focus = false;
                } else {
                    form.focus = if backwards {
                        form.focus - 1
                    } else {
                        form.focus + 1
                    };
                    form.reveal_focus = true;
                }
                context.invalidate();
                return true;
            }
        }
        if self
            .termviai_ui
            .form
            .as_ref()
            .is_some_and(|f| f.auth.picker_open)
        {
            let ui = &mut self.termviai_ui;
            let f = ui.form.as_mut().unwrap();
            match event.key {
                KeyCode::Char('\u{1b}' | '\r' | '\t') => f.auth.picker_open = false,
                KeyCode::UpArrow | KeyCode::DownArrow => {
                    let identity = f.auth.mode == Authentication::Identity;
                    let entries: Vec<&str> = if identity {
                        ui.store.identities.iter().map(|i| i.id.as_str()).collect()
                    } else {
                        ui.store.keys.iter().map(|k| k.label.as_str()).collect()
                    };
                    let selected = if identity {
                        &mut f.auth.selected_identity
                    } else {
                        &mut f.auth.selected_key
                    };
                    if !entries.is_empty() {
                        let current = entries.iter().position(|id| *id == selected.as_str());
                        let next = match (current, &event.key) {
                            (Some(i), KeyCode::UpArrow) => i.saturating_sub(1),
                            (Some(i), _) => (i + 1).min(entries.len() - 1),
                            (None, _) => 0,
                        };
                        *selected = entries[next].to_owned();
                        f.auth.picker_scroll = next;
                        ui.error.clear();
                    }
                }
                _ => {}
            }
            ui.generation += 1;
            context.invalidate();
            return true;
        }
        let ctrl = event.modifiers.contains(Modifiers::CTRL);
        if ctrl && matches!(event.key, KeyCode::Char('c' | 'C' | 'x' | 'X')) {
            if self
                .termviai_ui
                .form
                .as_ref()
                .is_some_and(Form::masked_password)
                || (self.termviai_ui.page == Page::Terminal
                    && self.termviai_ui.auth.active()
                    && self.termviai_ui.auth.masked())
            {
                return true;
            }
            if let Some(text) = self
                .termviai_ui
                .input()
                .and_then(|input| input.selected_text())
            {
                if let Some(window) = &self.window {
                    window.set_clipboard(Clipboard::Clipboard, text);
                    if matches!(event.key, KeyCode::Char('x' | 'X')) {
                        if let Some(input) = self.termviai_ui.input() {
                            input.remove_selection();
                        }
                        self.termviai_ui.generation += 1;
                    }
                }
            }
            context.invalidate();
            return true;
        }
        if ctrl && matches!(event.key, KeyCode::Char('v' | 'V')) {
            let generation = self.termviai_ui.generation;
            if let Some(w) = self.window.clone() {
                let future = w.get_clipboard(Clipboard::Clipboard);
                promise::spawn::spawn(async move {
                    if let Ok(text) = future.await {
                        w.notify(TermWindowNotif::Apply(Box::new(move |tw| {
                            if tw.termviai_ui_input_active()
                                && tw.termviai_ui.generation == generation
                            {
                                if let Some(input) = tw.termviai_ui.input() {
                                    input.insert(&text);
                                }
                                tw.termviai_ui.scroll = 0;
                                if let Some(w) = &tw.window {
                                    w.invalidate();
                                }
                            }
                        })));
                    }
                })
                .detach();
            }
            return true;
        }
        self.termviai_ui.generation += 1;
        match &event.key {
            KeyCode::Char('\u{1b}') => {
                if self.termviai_ui.form.is_some() {
                    self.termviai_ui.close_form();
                    self.termviai_ui.error.clear();
                } else {
                    self.termviai_ui.page = if Mux::get()
                        .get_active_tab_for_window(self.mux_window_id)
                        .is_some()
                    {
                        Page::Terminal
                    } else {
                        Page::Hosts
                    };
                }
            }
            KeyCode::Char('\r') => {
                let result = if self.termviai_ui.form.is_some() {
                    self.termviai_save_form()
                } else if self.termviai_ui.page == Page::NewTab {
                    let action = self
                        .termviai_ui
                        .hits
                        .iter()
                        .find(|h| {
                            matches!(h.action, Action::OpenSaved(_) | Action::ConnectRecent(_))
                        })
                        .map(|h| h.action.clone())
                        .unwrap_or(Action::QuickConnect);
                    self.termviai_action(action)
                } else if self.termviai_ui.page == Page::Hosts {
                    self.termviai_action(Action::QuickConnect)
                } else {
                    Ok(())
                };
                if let Err(e) = result {
                    self.termviai_ui.error = format!("{e:#}");
                }
            }
            KeyCode::Char('\t') => {
                if let Some(f) = &mut self.termviai_ui.form {
                    let fields = f.focusable_fields();
                    let index = fields.iter().position(|i| *i == f.focus).unwrap_or(0);
                    let next = if event.modifiers.contains(Modifiers::SHIFT) {
                        (index + fields.len() - 1) % fields.len()
                    } else {
                        (index + 1) % fields.len()
                    };
                    f.focus = fields[next];
                    f.reveal_focus = true;
                }
            }
            KeyCode::Char('f' | 'F') if ctrl && self.termviai_ui.form.is_none() => {
                self.termviai_ui.search_focus = true;
                self.termviai_ui.query.select_all();
            }
            KeyCode::Char('a' | 'A') if ctrl => {
                if let Some(i) = self.termviai_ui.input() {
                    i.select_all();
                }
            }
            KeyCode::Char('\u{8}') => {
                if let Some(i) = self.termviai_ui.input() {
                    i.delete(true);
                }
            }
            KeyCode::Char('\u{7f}') => {
                if let Some(i) = self.termviai_ui.input() {
                    i.delete(false);
                }
            }
            KeyCode::LeftArrow => {
                if let Some(i) = self.termviai_ui.input() {
                    let extend = event.modifiers.contains(Modifiers::SHIFT);
                    let position = if !extend {
                        i.selection()
                            .map(|r| r.start)
                            .unwrap_or(i.cursor.saturating_sub(1))
                    } else {
                        i.cursor.saturating_sub(1)
                    };
                    i.move_to(position, extend);
                }
            }
            KeyCode::RightArrow => {
                if let Some(i) = self.termviai_ui.input() {
                    let extend = event.modifiers.contains(Modifiers::SHIFT);
                    let position = if !extend {
                        i.selection().map(|r| r.end).unwrap_or(i.cursor + 1)
                    } else {
                        i.cursor + 1
                    };
                    i.move_to(position, extend);
                }
            }
            KeyCode::Home => {
                if let Some(i) = self.termviai_ui.input() {
                    i.move_to(0, event.modifiers.contains(Modifiers::SHIFT));
                }
            }
            KeyCode::End => {
                if let Some(i) = self.termviai_ui.input() {
                    i.move_to(
                        i.value.chars().count(),
                        event.modifiers.contains(Modifiers::SHIFT),
                    );
                }
            }
            KeyCode::Char(c)
                if !ctrl && !event.modifiers.contains(Modifiers::ALT) && !c.is_control() =>
            {
                if let Some(i) = self.termviai_ui.input() {
                    i.insert(&c.to_string());
                }
            }
            KeyCode::Composed(text) => {
                if let Some(i) = self.termviai_ui.input() {
                    i.insert(text);
                }
            }
            _ => {}
        }
        self.termviai_ui.scroll = 0;
        context.invalidate();
        true
    }

    pub fn paint_termviai(&mut self) -> anyhow::Result<()> {
        if !self.config.termviai_ui {
            return Ok(());
        }
        self.termviai_auth_tick();
        let ui_layout = ::window::resize_diagnostics::Span::new("ui_layout");
        let now = Instant::now();
        let keepalive = self.termviai_ssh_keepalive_interval();
        self.termviai_ui
            .monitor
            .tick(&self.termviai_ui.store, keepalive);
        if self.termviai_ui.monitor.active() {
            self.update_next_frame_time(Some(now + Duration::from_millis(200)));
        }
        self.termviai_ui.forward.refresh();
        if self
            .termviai_ui
            .forward
            .views
            .iter()
            .any(|v| v.state.active() || v.busy)
        {
            self.update_next_frame_time(Some(now + Duration::from_millis(200)));
        }
        if self.termviai_ui.page == Page::Forwarding
            && (self.termviai_ui.forward.scroll.active()
                || self.termviai_ui.forward.drawer_scroll.active())
        {
            self.update_next_frame_time(Some(now + frame_interval(self.config.max_fps as u64)));
        }
        let theme = self.termviai_theme();
        self.termviai_sync_sidebar_layout(now);
        let was_confirming = self.termviai_confirm.is_active();
        self.termviai_confirm.settle(now);
        if was_confirming && !self.termviai_confirm.is_active() {
            self.termviai_ui.pressed = None;
            self.termviai_ui.hover = None;
        }
        let confirmation = self.termviai_confirm.prompt.clone();
        let confirmation_progress = self.termviai_confirm.motion.value(now);
        let confirmation_focus = self.termviai_confirm.focused_confirm;
        let scale = self.dimensions.dpi as f32 / 96.;
        let ui_font = self.fonts.ui_font(14, false)?;
        let w = self.dimensions.pixel_width as f32 / scale;
        let border = self.get_os_border();
        let top = border.top.get() as f32;
        let h = (self.dimensions.pixel_height as f32 - top) / scale;
        let pointer = self.current_mouse_event.as_ref().map(|event| {
            (
                event.coords.x as f32 / scale,
                (event.coords.y as f32 - top) / scale,
            )
        });
        self.termviai_sync_broadcast();
        let active_tab = Mux::get().get_active_tab_for_window(self.mux_window_id);
        let mut pane_list = active_tab
            .as_ref()
            .map(|tab| tab.iter_panes_ignoring_zoom())
            .unwrap_or_default();
        // The split tree can traverse entire columns first. Present broadcast
        // members in screen reading order, including after pane rearrangement.
        pane_list.sort_by_key(|pane| (pane.top, pane.left));
        let disconnected_panes: HashSet<usize> = pane_list
            .iter()
            .filter_map(|positioned| {
                positioned
                    .pane
                    .downcast_ref::<LocalPane>()
                    .is_some_and(LocalPane::is_reconnectable_ssh)
                    .then_some(positioned.pane.pane_id())
            })
            .collect();
        if active_tab.is_none()
            && self.termviai_ui.page == Page::Terminal
            && !self.termviai_ui.connecting
        {
            self.termviai_ui.page = Page::Hosts;
        }
        let headers = self.termviai_pane_headers();
        let auth_areas: Vec<_> = if headers.is_empty() {
            active_tab
                .as_ref()
                .and_then(|t| t.get_active_pane())
                .map(|p| {
                    (
                        p.pane_id(),
                        true,
                        super::termviai_dock::Rect {
                            x: self.termviai_ui.sidebar_width(now),
                            y: 52.,
                            w: (self.dimensions.pixel_width as f32 / scale
                                - self.termviai_ui.sidebar_width(now))
                            .max(1.),
                            h: ((self.dimensions.pixel_height as f32 - top) / scale
                                - 52.
                                - self.termviai_ui.broadcast_tray_height())
                            .max(1.),
                        },
                    )
                })
                .into_iter()
                .collect()
        } else {
            headers
                .iter()
                .map(|h| {
                    let top = (h.rect.y + h.rect.h).max(h.frame.y);
                    (
                        h.pane_id,
                        h.is_active,
                        super::termviai_dock::Rect {
                            x: h.frame.x + 1.,
                            y: top,
                            w: (h.frame.w - 2.).max(1.),
                            h: (h.frame.y + h.frame.h - top).max(1.),
                        },
                    )
                })
                .collect()
        };
        let labels: HashMap<usize, String> = pane_list
            .iter()
            .map(|p| (p.pane.pane_id(), self.termviai_pane_label(p.pane.pane_id())))
            .collect();
        let mux = Mux::get();
        let current_tabs = mux
            .get_window(self.mux_window_id)
            .map(|win| win.iter_tabs().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        let active_id = active_tab.as_ref().map(|t| t.tab_id());
        let disconnected_groups: HashSet<usize> = current_tabs
            .iter()
            .filter_map(|tab| {
                super::termviai_workspace::group_needs_reconnect(
                    tab.iter_panes_ignoring_zoom().iter().map(|p| {
                        p.pane
                            .downcast_ref::<LocalPane>()
                            .is_some_and(LocalPane::is_reconnectable_ssh)
                    }),
                )
                .then_some(tab.tab_id())
            })
            .collect();
        self.termviai_ui
            .workspace
            .reconnect_errors
            .retain(|id, _| mux.get_pane(*id).is_some());
        let mut tabs: Vec<(usize, String, bool, usize)> = current_tabs
            .iter()
            .map(|t| {
                (
                    t.tab_id(),
                    self.termviai_tab_label(t),
                    active_id == Some(t.tab_id()),
                    t.iter_panes_ignoring_zoom().len(),
                )
            })
            .collect();
        if self.termviai_ui.new_tab_open {
            tabs.push((
                usize::MAX,
                "New Tab".into(),
                self.termviai_ui.page == Page::NewTab,
                0,
            ));
        }
        let group_states: HashMap<usize, bool> = self
            .termviai_broadcast
            .tabs
            .iter()
            .map(|(id, state)| (*id, group_broadcasting(state)))
            .collect();
        let broadcast = active_tab
            .as_ref()
            .and_then(|tab| self.termviai_broadcast.tabs.get(&tab.tab_id()))
            .cloned();
        // Store terminal notices with their owning tab, never in a global banner.
        self.termviai_ui
            .terminal_errors
            .retain(|id, _| current_tabs.iter().any(|t| t.tab_id() == *id));
        if self.termviai_ui.page == Page::Terminal
            && self.termviai_ui.form.is_none()
            && !self.termviai_ui.error.is_empty()
        {
            if let Some(id) = active_id {
                let error = std::mem::take(&mut self.termviai_ui.error);
                self.termviai_ui.terminal_errors.insert(id, error);
            }
        }
        let mut pane_errors = self.termviai_broadcast.pane_errors.clone();
        for (id, error) in &self.termviai_ui.workspace.reconnect_errors {
            pane_errors
                .entry(*id)
                .and_modify(|message| {
                    message.push('\n');
                    message.push_str(error);
                })
                .or_insert_with(|| error.clone());
        }
        if let Some(tab) = &active_tab {
            if let (Some(pane), Some(error)) = (
                tab.get_active_pane(),
                self.termviai_ui.terminal_errors.get(&tab.tab_id()),
            ) {
                pane_errors
                    .entry(pane.pane_id())
                    .and_modify(|message| {
                        message.push('\n');
                        message.push_str(error);
                    })
                    .or_insert_with(|| error.clone());
            }
        }
        let scrollbars = self.termviai_scrollbar_visuals();
        let drag_visuals = self.termviai_tab_drag_visuals();
        let mut tiles = vec![];
        let mut hits = vec![];
        let ui = &mut self.termviai_ui;
        let content_left = ui.sidebar_width(now);
        let sidebar_shift = content_left - SIDEBAR_WIDTH;
        if ui.painted_page != ui.page {
            ui.painted_page = ui.page;
            ui.page_motion = Tween::new(0.);
            ui.page_motion
                .set_target(1., now, Duration::from_millis(160));
        }
        if !ui.drawer_motion.is_active(now) && ui.form.is_none() {
            ui.closing_form = None;
        }
        let drawer_progress = ui.drawer_motion.value(now);
        let page_progress = ui.page_motion.value(now);
        let hover = ui.hover.clone();
        tile(&mut tiles, 0., 0., w, 52., "", TOP, INK, false);
        hits.push(Hit {
            x: 0.,
            y: 0.,
            w,
            h: 52.,
            action: Action::Drag,
        });
        button(
            &mut tiles,
            &mut hits,
            14.,
            9.,
            38.,
            34.,
            "",
            TOP,
            Action::ToggleSidebar,
            &hover,
        );
        tile(&mut tiles, 58., 9., 110., 34., "TermViAI", TOP, INK, false);
        tiles.last_mut().unwrap().text_bold = true;
        let available = (w - SIDEBAR_WIDTH - 170.).max(100.);
        let visible = ((available - 66.) / 240.).floor().max(1.) as usize;
        ui.tab_scroll = ui.tab_scroll.min(tabs.len().saturating_sub(visible));
        let mut tx = SIDEBAR_WIDTH;
        for (id, title, active, pane_count) in tabs.iter().skip(ui.tab_scroll).take(visible) {
            let tw = ((available - 66.) / visible as f32).min(250.).max(70.);
            let label = title.clone();
            button(
                &mut tiles,
                &mut hits,
                tx,
                8.,
                tw - 8.,
                36.,
                label,
                if *active && (ui.page == Page::Terminal || *id == usize::MAX) {
                    FIELD
                } else {
                    TOP
                },
                if *id == usize::MAX {
                    Action::NewTab
                } else {
                    Action::Tab(*id)
                },
                &hover,
            );
            let selected_tab = *active && (ui.page == Page::Terminal || *id == usize::MAX);
            let reconnect = disconnected_groups.contains(id);
            let controls = if *id == usize::MAX {
                1
            } else if *pane_count > 1 {
                3 + usize::from(reconnect)
            } else {
                2 + usize::from(reconnect)
            };
            let t = tiles.last_mut().unwrap();
            t.right_inset = controls as f32 * 30. + 6.;
            if selected_tab {
                t.bg = CARD;
            }
            t.icon = (*pane_count > 1 && tw > 160.).then_some(Icon::Grid);
            if tw < t.right_inset + 52. {
                t.text.clear();
                t.icon = None;
            }
            if selected_tab {
                tile(
                    &mut tiles,
                    tx + 10.,
                    42.,
                    (tw - 28.).max(1.),
                    2.,
                    "",
                    ACCENT,
                    INK,
                    false,
                );
            }
            if *id != usize::MAX {
                button(
                    &mut tiles,
                    &mut hits,
                    tx + tw - 66.,
                    12.,
                    26.,
                    28.,
                    "",
                    TOP,
                    Action::TabMenu(*id),
                    &hover,
                );
                let t = tiles.last_mut().unwrap();
                t.transparent = true;
                t.fg = MUTED;
                t.icon_size = 18.;
                t.corner_radius = 7.;
                if *pane_count > 1 {
                    button(
                        &mut tiles,
                        &mut hits,
                        tx + tw - if reconnect { 126. } else { 96. },
                        12.,
                        26.,
                        28.,
                        "",
                        TOP,
                        Action::TabBroadcast(*id),
                        &hover,
                    );
                    let t = tiles.last_mut().unwrap();
                    t.transparent = true;
                    t.fg = if group_states.get(id) == Some(&true) {
                        SIGNAL_INK
                    } else {
                        MUTED
                    };
                    t.icon_size = 18.;
                    t.corner_radius = 7.;
                }
            }
            if reconnect && *id != usize::MAX {
                button(
                    &mut tiles,
                    &mut hits,
                    tx + tw - 96.,
                    12.,
                    26.,
                    28.,
                    "",
                    TOP,
                    Action::ReconnectGroup(*id),
                    &hover,
                );
                let t = tiles.last_mut().unwrap();
                t.transparent = true;
                t.fg = RECONNECT;
                t.icon_size = 16.;
                t.corner_radius = 7.;
            }
            button(
                &mut tiles,
                &mut hits,
                tx + tw - 36.,
                12.,
                24.,
                28.,
                "",
                TOP,
                if *id == usize::MAX {
                    Action::CloseNewTab
                } else {
                    Action::CloseTab(*id)
                },
                &hover,
            );
            let close = tiles.last_mut().unwrap();
            close.transparent = true;
            close.fg = MUTED;
            close.icon_size = 18.;
            tx += tw;
        }
        button(
            &mut tiles,
            &mut hits,
            tx,
            10.,
            32.,
            32.,
            "",
            TOP,
            Action::AddTab,
            &hover,
        );
        if tabs.len() > visible {
            button(
                &mut tiles,
                &mut hits,
                tx + 34.,
                10.,
                22.,
                32.,
                "",
                TOP,
                Action::PrevTab,
                &hover,
            );
            button(
                &mut tiles,
                &mut hits,
                tx + 58.,
                10.,
                22.,
                32.,
                "",
                TOP,
                Action::NextTab,
                &hover,
            );
        }
        for (x, label, a) in [
            (w - 126., "", Action::Minimize),
            (w - 84., "", Action::Maximize),
            (w - 42., "", Action::Close),
        ] {
            button(
                &mut tiles, &mut hits, x, 0., 42., 52., label, TOP, a, &hover,
            );
        }
        let sidebar_tile_start = tiles.len();
        let sidebar_hit_start = hits.len();
        tile(
            &mut tiles,
            0.,
            52.,
            SIDEBAR_WIDTH,
            h - 52.,
            "",
            SIDE,
            INK,
            false,
        );
        tile(
            &mut tiles,
            SIDEBAR_WIDTH - 1.,
            52.,
            1.,
            h - 52.,
            "",
            FIELD,
            INK,
            false,
        );
        button(
            &mut tiles,
            &mut hits,
            12.,
            66.,
            SIDEBAR_WIDTH - 24.,
            40.,
            "Hosts",
            if ui.page == Page::Hosts {
                "#34314f"
            } else {
                SIDE
            },
            Action::Hosts,
            &hover,
        );
        button(
            &mut tiles,
            &mut hits,
            12.,
            114.,
            SIDEBAR_WIDTH - 24.,
            40.,
            "Keychain",
            if ui.page == Page::Keys {
                "#34314f"
            } else {
                SIDE
            },
            Action::Keys,
            &hover,
        );
        button(
            &mut tiles,
            &mut hits,
            12.,
            162.,
            SIDEBAR_WIDTH - 24.,
            40.,
            "Monitor",
            SIDE,
            Action::Monitor(monitor_ui::Command::Open),
            &hover,
        );
        button(
            &mut tiles,
            &mut hits,
            12.,
            258.,
            SIDEBAR_WIDTH - 24.,
            40.,
            "Settings",
            SIDE,
            Action::Settings,
            &hover,
        );
        button(
            &mut tiles,
            &mut hits,
            12.,
            210.,
            SIDEBAR_WIDTH - 24.,
            40.,
            "Port Forwarding",
            SIDE,
            Action::Forward(forwarding_ui::Command::Open),
            &hover,
        );
        if ui.page != Page::Terminal {
            tile(
                &mut tiles,
                22.,
                h - 80.,
                SIDEBAR_WIDTH - 32.,
                24.,
                "LOCAL WORKSPACE",
                SIDE,
                MUTED,
                false,
            );
            tile(
                &mut tiles,
                22.,
                h - 52.,
                SIDEBAR_WIDTH - 32.,
                24.,
                "SSH · stored on this device",
                SIDE,
                MUTED,
                false,
            );
        }
        for tile in &mut tiles[sidebar_tile_start..] {
            if matches!(tile.action, Some(Action::Hosts)) && ui.page == Page::Hosts
                || matches!(tile.action, Some(Action::Keys)) && ui.page == Page::Keys
                || matches!(
                    tile.action,
                    Some(Action::Monitor(monitor_ui::Command::Open))
                ) && ui.page == Page::Monitor
                || matches!(
                    tile.action,
                    Some(Action::Forward(forwarding_ui::Command::Open))
                ) && ui.page == Page::Forwarding
                || matches!(tile.action, Some(Action::Settings))
                    && ui.form.as_ref().is_some_and(|f| f.settings)
            {
                tile.bg = "#34314f";
                tile.fg = ACCENT;
            }
            tile.x += sidebar_shift;
        }
        for hit in &mut hits[sidebar_hit_start..] {
            hit.x += sidebar_shift;
        }
        if ui.page == Page::Terminal {
            auth_ui::draw(ui, &mut tiles, &mut hits, &auth_areas, &hover);
            if ui.connecting {
                tile(
                    &mut tiles,
                    content_left + 16.,
                    58.,
                    (w - content_left - 32.).max(1.),
                    32.,
                    "Opening SSH connections…",
                    CARD,
                    INK,
                    true,
                );
            }
            let workspace_bounds = workspace_outline(&headers);
            for header in &headers {
                if let Some(outer) = workspace_bounds {
                    for line in pane_dividers(header.frame, outer) {
                        tile(
                            &mut tiles, line.x, line.y, line.w, line.h, "", "#3b3e52", INK, false,
                        );
                    }
                }
                let rect = header.rect;
                button(
                    &mut tiles,
                    &mut hits,
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    labels
                        .get(&header.pane_id)
                        .cloned()
                        .unwrap_or_else(|| "Terminal".into()),
                    BG,
                    Action::FocusPane(header.pane_id),
                    &hover,
                );
                let t = tiles.last_mut().unwrap();
                let grouped = pane_list.len() > 1;
                let has_error = pane_errors.contains_key(&header.pane_id);
                let controls = pane_header_controls(rect.x, rect.w, grouped, has_error);
                t.right_inset = controls.label_right_inset;
                t.bg = SIDE;
                t.fg = INK;
                t.icon = Some(Icon::Terminal);
                t.icon_size = 18.;
                t.rounded = false;
                if rect.w < controls.label_right_inset + 52. || rect.h < 24. {
                    t.text.clear();
                    t.icon = None;
                }
                tile(
                    &mut tiles,
                    rect.x,
                    rect.y + rect.h - 1.,
                    rect.w,
                    1.,
                    "",
                    "#3b3e52",
                    INK,
                    false,
                );
                if header.is_active {
                    tile(
                        &mut tiles, rect.x, rect.y, rect.w, 2., "", ACCENT, INK, false,
                    );
                }
                if rect.h >= 20. && rect.w >= 76. {
                    let disconnected = disconnected_panes.contains(&header.pane_id);
                    let member = broadcast
                        .as_ref()
                        .map(|s| s.is_member(header.pane_id))
                        .unwrap_or(false);
                    let broadcasting = !disconnected
                        && broadcast
                            .as_ref()
                            .map(|s| pane_broadcasting(s, header.pane_id))
                            .unwrap_or(false);
                    if disconnected {
                        button(
                            &mut tiles,
                            &mut hits,
                            controls.broadcast_x,
                            rect.y + (rect.h - 28.).max(0.) / 2.,
                            28.,
                            rect.h.min(28.),
                            "",
                            BG,
                            Action::ReconnectPane(header.pane_id),
                            &hover,
                        );
                        let t = tiles.last_mut().unwrap();
                        t.icon = Some(Icon::Refresh);
                        t.icon_size = 16.;
                        t.transparent = true;
                        t.fg = RECONNECT;
                        if ui.workspace.reconnecting.contains(&header.pane_id) {
                            t.opacity = 0.55;
                        }
                    } else {
                        button(
                            &mut tiles,
                            &mut hits,
                            controls.broadcast_x,
                            rect.y + (rect.h - 28.).max(0.) / 2.,
                            28.,
                            rect.h.min(28.),
                            if member { "member" } else { "solo" },
                            BG,
                            Action::PaneBroadcast(header.pane_id),
                            &hover,
                        );
                        let t = tiles.last_mut().unwrap();
                        t.icon = Some(Icon::Broadcast);
                        t.corner_radius = 7.;
                        t.transparent = true;
                        t.fg = if broadcasting { SIGNAL_INK } else { MUTED };
                    }
                    if let Some(remove_x) = controls.remove_x {
                        button(
                            &mut tiles,
                            &mut hits,
                            remove_x,
                            rect.y + (rect.h - 28.).max(0.) / 2.,
                            28.,
                            rect.h.min(28.),
                            "",
                            BG,
                            Action::RemovePane(header.pane_id),
                            &hover,
                        );
                        let t = tiles.last_mut().unwrap();
                        t.fg = MUTED;
                        t.transparent = true;
                    }
                }
                if has_error && rect.w >= 76. && rect.h >= 20. {
                    // Keep the alert in the pane chrome, clear of terminal text and controls.
                    let alert_x = controls.error_x.unwrap();
                    button(
                        &mut tiles,
                        &mut hits,
                        alert_x,
                        rect.y + (rect.h - 24.).max(0.) / 2.,
                        24.,
                        24.,
                        "",
                        "#ad4f60",
                        Action::PaneError(header.pane_id),
                        &hover,
                    );
                    let t = tiles.last_mut().unwrap();
                    t.icon = Some(Icon::Alert);
                    t.icon_size = 16.;
                    t.corner_radius = 12.;
                    t.fg = "#fff2f3";
                    t.zindex = 34;
                }
            }
            if let Some(outer) = workspace_bounds {
                tile(
                    &mut tiles, outer.x, outer.y, outer.w, outer.h, "", "#3b3e52", INK, true,
                );
                let t = tiles.last_mut().unwrap();
                t.outline_width = 1.;
                t.corner_radius = 5.;
                t.zindex = 31;
            }
            let progress = if ui.tray_grouped {
                ui.tray_motion.value(now)
            } else {
                0.
            };
            let bar_top = h - BROADCAST_STATUS_HEIGHT;
            let tray_top = bar_top - BROADCAST_TRAY_HEIGHT * progress;
            let layout = TrayLayout::new(w, content_left);
            shield_tray(&mut hits, w, h, ui.broadcast_tray_height(), content_left);
            let start = tiles.len();
            tile(
                &mut tiles,
                content_left,
                tray_top,
                (w - content_left).max(1.),
                h - tray_top,
                "",
                BG,
                INK,
                false,
            );
            if ui.broadcast_tab != active_id {
                ui.broadcast_tab = active_id;
                ui.pane_scroll = 0;
            }
            // Controls appear only when their full height fits the animated strip.
            // The reserved terminal area tracks the animation on every frame.
            if progress * BROADCAST_TRAY_HEIGHT >= 40. {
                if let Some(state) = &broadcast {
                    let labels: Vec<_> = pane_list
                        .iter()
                        .map(|p| {
                            labels
                                .get(&p.pane.pane_id())
                                .cloned()
                                .unwrap_or_else(|| "Terminal".into())
                        })
                        .collect();
                    let widths: Vec<_> = labels
                        .iter()
                        .map(|label| (tray_label_width(label) + 54.).clamp(68., 164.))
                        .collect();
                    let members = TrayMembers::new(
                        &widths,
                        layout.members_x,
                        layout.members_width,
                        ui.pane_scroll,
                    );
                    ui.pane_scroll = members.start;
                    for (index, x, width) in &members.chips {
                        let id = pane_list[*index].pane.pane_id();
                        let selected = pane_broadcasting(state, id);
                        button(
                            &mut tiles,
                            &mut hits,
                            *x,
                            tray_top + 8.,
                            *width,
                            32.,
                            tray_label(&labels[*index], *width - 52.),
                            BG,
                            Action::Member(id),
                            &hover,
                        );
                        let t = tiles.last_mut().unwrap();
                        t.text = tray_label(&labels[*index], *width - 52.);
                        t.icon = Some(if selected {
                            Icon::CheckboxChecked
                        } else {
                            Icon::Checkbox
                        });
                        t.icon_size = 16.;
                        t.corner_radius = 7.;
                        t.fg = if disconnected_panes.contains(&id) {
                            "#ed8193"
                        } else if selected {
                            ACCENT
                        } else {
                            MUTED
                        };
                    }
                    if let Some(x) = members.pager_x {
                        for (x, action, icon, available) in [
                            (x, Action::PrevMember, Icon::ChevronLeft, members.start > 0),
                            (
                                x + 32.,
                                Action::NextMember,
                                Icon::ChevronRight,
                                members.has_next,
                            ),
                        ] {
                            if available {
                                button(
                                    &mut tiles,
                                    &mut hits,
                                    x,
                                    tray_top + 8.,
                                    28.,
                                    32.,
                                    "",
                                    BG,
                                    action,
                                    &hover,
                                );
                            } else {
                                tile(&mut tiles, x, tray_top + 8., 28., 32., "", BG, MUTED, true);
                            }
                            tiles.last_mut().unwrap().icon = Some(icon);
                        }
                    }
                    let all = group_broadcasting(state);
                    button(
                        &mut tiles,
                        &mut hits,
                        layout.selection_x,
                        tray_top + 8.,
                        128.,
                        32.,
                        if all { "Clear all" } else { "Select all" },
                        BG,
                        if all {
                            Action::BroadcastNone
                        } else {
                            Action::BroadcastAll
                        },
                        &hover,
                    );
                    let t = tiles.last_mut().unwrap();
                    t.fg = MUTED;
                    t.icon = Some(if all { Icon::Checkbox } else { Icon::Check });
                    t.icon_size = 16.;
                }
            }
            let selected = broadcast
                .as_ref()
                .map(|s| if s.enabled() { s.member_count() } else { 0 })
                .unwrap_or(0);
            if ui.tray_grouped {
                button(
                    &mut tiles,
                    &mut hits,
                    content_left + 8.,
                    bar_top + 3.,
                    192.,
                    28.,
                    format!("Broadcast · {}/{}", selected, pane_list.len()),
                    BG,
                    Action::ToggleTray,
                    &hover,
                );
                let t = tiles.last_mut().unwrap();
                t.icon = Some(Icon::Broadcast);
                t.icon_size = 16.;
                t.right_inset = 28.;
                t.fg = if selected > 0 { ACCENT } else { MUTED };
                tile(
                    &mut tiles,
                    content_left + 174.,
                    bar_top + 7.,
                    18.,
                    20.,
                    "",
                    BG,
                    MUTED,
                    false,
                );
                let t = tiles.last_mut().unwrap();
                t.transparent = true;
                t.icon = Some(if ui.tray_expanded {
                    Icon::ChevronDown
                } else {
                    Icon::ChevronUp
                });
                t.icon_size = 14.;
            } else {
                let summary = pane_list
                    .first()
                    .and_then(|p| ui.workspace.hosts.get(&p.pane.pane_id()))
                    .map(|host| format!("SSH · {}@{}", host.username, host.address))
                    .unwrap_or_else(|| "Terminal".into());
                tile(
                    &mut tiles,
                    content_left + 12.,
                    bar_top + 3.,
                    (w - content_left - 188.).max(1.),
                    28.,
                    summary,
                    BG,
                    MUTED,
                    false,
                );
            }
            let offline = pane_list
                .iter()
                .filter(|p| disconnected_panes.contains(&p.pane.pane_id()))
                .count();
            if w - content_left >= 390. {
                if offline > 0 {
                    if let Some(id) = active_id {
                        button(
                            &mut tiles,
                            &mut hits,
                            w - 204.,
                            bar_top + 3.,
                            192.,
                            28.,
                            format!("{} offline · Reconnect", offline),
                            BG,
                            Action::ReconnectGroup(id),
                            &hover,
                        );
                        tiles.last_mut().unwrap().fg = RECONNECT;
                        tiles.last_mut().unwrap().icon = None;
                    }
                } else {
                    tile(
                        &mut tiles,
                        w - 156.,
                        bar_top + 3.,
                        144.,
                        28.,
                        if ui.tray_grouped {
                            format!("{} connected", pane_list.len())
                        } else {
                            "Connected".into()
                        },
                        BG,
                        MUTED,
                        false,
                    );
                }
            }
            if offline == 0 && w - content_left >= 390. {
                tile(
                    &mut tiles,
                    w - 168.,
                    bar_top + 14.,
                    6.,
                    6.,
                    "",
                    "#59b79e",
                    INK,
                    true,
                );
                tiles.last_mut().unwrap().corner_radius = 3.;
            }
            for t in &mut tiles[start..] {
                t.zindex = 32;
            }
        }

        if ui.page == Page::NewTab {
            tile(
                &mut tiles,
                content_left,
                52.,
                w - content_left,
                h - 52.,
                "",
                BG,
                INK,
                false,
            );
            let cw = (w - content_left - 48.).clamp(1., 720.);
            let cx = content_left + ((w - content_left - cw) / 2.).max(12.);
            tile(&mut tiles, cx, 72., cw, 34., "New Tab", BG, INK, false);
            let query = if ui.query.value.is_empty() {
                "Search hosts or workspaces…".into()
            } else {
                ui.query
                    .display(ui.search_focus, ((cw - 52.) / 8.).max(1.) as usize)
            };
            button(
                &mut tiles,
                &mut hits,
                cx,
                118.,
                cw,
                42.,
                query,
                FIELD,
                Action::Search,
                &hover,
            );
            tiles.last_mut().unwrap().input = Some(InputPaint {
                masked: false,
                input: ui.query.clone(),
                focused: ui.search_focus && ui.form.is_none(),
            });
            let q = ui.query.value.to_lowercase();
            let mut entries: Vec<(String, String, Option<Action>)> = vec![];
            let matches = |name: &str, layout: &SavedLayout| {
                name.to_lowercase().contains(&q)
                    || layout.hosts().iter().any(|h| {
                        format!("{} {}", h.label, h.address)
                            .to_lowercase()
                            .contains(&q)
                    })
            };
            let groups: Vec<_> = ui
                .workspace
                .data
                .saved
                .iter()
                .filter(|g| matches(&g.name, &g.layout))
                .collect();
            if !groups.is_empty() {
                entries.push(("Saved workspaces".into(), String::new(), None));
            }
            for g in groups {
                entries.push((
                    g.name.clone(),
                    format!("{} connections", g.layout.pane_count()),
                    Some(Action::OpenSaved(g.id.clone())),
                ));
            }
            let recents: Vec<_> = ui
                .workspace
                .data
                .recent
                .iter()
                .enumerate()
                .filter(|(_, r)| {
                    format!("{} {} {}", r.host.label, r.host.address, r.host.username)
                        .to_lowercase()
                        .contains(&q)
                })
                .collect();
            if !recents.is_empty() {
                entries.push(("Recent connections".into(), String::new(), None));
            }
            for (i, recent) in recents {
                entries.push((
                    recent.host.label.clone(),
                    recent.host.endpoint(),
                    Some(Action::ConnectRecent(i)),
                ));
            }
            let visible = ((h - 206.) / 48.).floor().max(1.) as usize;
            ui.max_scroll = entries.len().saturating_sub(visible);
            ui.scroll = ui.scroll.min(ui.max_scroll);
            if entries.is_empty() {
                tile(
                    &mut tiles,
                    cx,
                    202.,
                    cw,
                    36.,
                    "Your next workspace starts here",
                    BG,
                    INK,
                    false,
                );
                tile(
                    &mut tiles,
                    cx,
                    246.,
                    cw,
                    28.,
                    "Connect to a host, or save a group with Ctrl+S.",
                    BG,
                    MUTED,
                    false,
                );
                button(
                    &mut tiles,
                    &mut hits,
                    cx,
                    298.,
                    156.,
                    40.,
                    "Browse Hosts",
                    SIGNAL_BG,
                    Action::Hosts,
                    &hover,
                );
            }
            for (row, (label, detail, action)) in entries
                .into_iter()
                .skip(ui.scroll)
                .take(visible)
                .enumerate()
            {
                let y = 184. + row as f32 * 48.;
                if let Some(action) = action {
                    let remove = match &action {
                        Action::ConnectRecent(index) => Some(Action::RemoveRecent(
                            *index,
                            ui.workspace.data.recent[*index].last_connected_ms,
                        )),
                        Action::OpenSaved(id) => ui
                            .workspace
                            .data
                            .saved
                            .iter()
                            .find(|entry| &entry.id == id)
                            .map(|entry| Action::RemoveSaved(id.clone(), entry.updated_at_ms)),
                        _ => None,
                    };
                    workspace_shortcut_row(
                        &mut tiles, &mut hits, cx, y, cw, label, detail, action, remove, &hover,
                    );
                } else {
                    tile(&mut tiles, cx, y, cw, 40., label, BG, MUTED, false);
                }
            }
            if !ui.error.is_empty() {
                tile(
                    &mut tiles,
                    cx,
                    h - 44.,
                    cw,
                    32.,
                    ui.error.clone(),
                    "#59333f",
                    INK,
                    true,
                );
            }
        }
        if matches!(ui.page, Page::Hosts | Page::Keys) {
            tile(
                &mut tiles,
                content_left,
                52.,
                w - content_left,
                h - 52.,
                "",
                BG,
                INK,
                false,
            );
            let cx = content_left + 24.;
            let cw = (w - cx - 24.).max(1.);
            tile(
                &mut tiles,
                content_left,
                52.,
                w - content_left,
                124.,
                "",
                if ui.page == Page::Hosts { BG } else { SIDE },
                INK,
                false,
            );
            let query = if ui.query.value.is_empty() {
                if ui.page == Page::Hosts {
                    ui.store
                        .group(&ui.group)
                        .map(|g| format!("Search in {}…", g.name))
                        .unwrap_or_else(|| "Search all hosts…".into())
                } else {
                    "Find a key or identity…".into()
                }
            } else {
                ui.query.display(
                    ui.search_focus && ui.form.is_none(),
                    ((cw - 160.) / 8.).max(4.) as usize,
                )
            };
            button(
                &mut tiles,
                &mut hits,
                cx,
                if ui.page == Page::Hosts { 122. } else { 68. },
                cw,
                42.,
                query,
                FIELD,
                Action::Search,
                &hover,
            );
            tiles.last_mut().unwrap().input = Some(InputPaint {
                masked: false,
                input: ui.query.clone(),
                focused: ui.search_focus && ui.form.is_none(),
            });
            if ui.query.value.is_empty() {
                tiles.last_mut().unwrap().fg = MUTED;
            }
            if ui.page == Page::Hosts {
                tile(
                    &mut tiles,
                    cx - 12.,
                    68.,
                    (cw - 304.).max(48.),
                    38.,
                    "Hosts",
                    BG,
                    INK,
                    false,
                );
                tiles.last_mut().unwrap().text_bold = true;
                button(
                    &mut tiles,
                    &mut hits,
                    cx + cw - 292.,
                    68.,
                    144.,
                    38.,
                    "Add Host",
                    FIELD,
                    if ui.group.is_empty() {
                        Action::AddHost
                    } else {
                        Action::AddHostMenu
                    },
                    &hover,
                );
                if !ui.group.is_empty() {
                    tiles.last_mut().unwrap().right_inset = 24.;
                    tile(
                        &mut tiles,
                        cx + cw - 174.,
                        78.,
                        18.,
                        18.,
                        "",
                        FIELD,
                        MUTED,
                        false,
                    );
                    let t = tiles.last_mut().unwrap();
                    t.icon = Some(Icon::ChevronDown);
                    t.icon_size = 14.;
                    t.transparent = true;
                }
                button(
                    &mut tiles,
                    &mut hits,
                    cx + cw - 136.,
                    68.,
                    136.,
                    38.,
                    "New Group",
                    FIELD,
                    Action::AddGroup,
                    &hover,
                );
            } else {
                button(
                    &mut tiles,
                    &mut hits,
                    cx,
                    130.,
                    134_f32.min(cw),
                    34.,
                    "Add Key",
                    CARD,
                    Action::AddKey,
                    &hover,
                );
            }
            if ui.page == Page::Keys {
                button(
                    &mut tiles,
                    &mut hits,
                    cx + 144.,
                    130.,
                    (cw - 144.).min(154.).max(1.),
                    34.,
                    "Add Identity",
                    CARD,
                    Action::AddIdentity,
                    &hover,
                );
                tiles.last_mut().unwrap().icon = Some(Icon::Identity);
            }
            let query = ui.query.value.to_lowercase();
            let mut y = 194.;
            if !ui.error.is_empty() && ui.form.is_none() {
                tile(
                    &mut tiles,
                    cx,
                    y,
                    cw,
                    44.,
                    ui.error.clone(),
                    "#59333f",
                    INK,
                    true,
                );
                y += 56.;
            }
            let columns = if ui.page == Page::Hosts {
                ((cw + 12.) / 227.).floor().max(1.) as usize
            } else {
                ((cw + 16.) / 270.).floor().max(1.) as usize
            };
            let cardw = (cw - 16. * (columns - 1) as f32) / columns as f32;
            if ui.page == Page::Hosts {
                draw_host_library(
                    &mut tiles,
                    &mut hits,
                    ui,
                    cx,
                    y,
                    cw,
                    h - 20.,
                    columns,
                    &hover,
                );
                // Fit the root breadcrumb surface to the rendered font, leaving
                // its text origin and the rest of the trail in place.
                let root_action = Action::Group(String::new());
                if let Some(root) = tiles
                    .iter_mut()
                    .find(|t| t.action.as_ref() == Some(&root_action))
                {
                    root.w = text_positions(&ui_font, "All Hosts", scale)?
                        .last()
                        .copied()
                        .unwrap_or(0.)
                        + root.text_padding * 2.;
                    if let Some(hit) = hits.iter_mut().find(|h| h.action == root_action) {
                        hit.w = root.w;
                    }
                }
            } else {
                let keys: Vec<_> = ui
                    .store
                    .keys
                    .iter()
                    .enumerate()
                    .filter(|(_, k)| {
                        format!("{} {}", k.label, k.path)
                            .to_lowercase()
                            .contains(&query)
                    })
                    .collect();
                let identities: Vec<_> = ui
                    .store
                    .identities
                    .iter()
                    .enumerate()
                    .filter(|(_, i)| {
                        format!("{} {}", i.label, i.username)
                            .to_lowercase()
                            .contains(&query)
                    })
                    .collect();
                let key_rows = ((keys.len() + columns - 1) / columns).max(1);
                let identity_rows = ((identities.len() + columns - 1) / columns).max(1);
                let total_rows = key_rows + identity_rows + 2;
                let visible_rows = ((h - y - 20.) / 88.).floor().max(1.) as usize;
                ui.max_scroll = total_rows.saturating_sub(visible_rows);
                ui.scroll = ui.scroll.min(ui.max_scroll);
                for row in ui.scroll..(ui.scroll + visible_rows).min(total_rows) {
                    let cy = y + (row - ui.scroll) as f32 * 88.;
                    if row == 0 || row == key_rows + 1 {
                        tile(
                            &mut tiles,
                            cx,
                            cy + 20.,
                            cw,
                            32.,
                            if row == 0 { "Keys" } else { "Identities" },
                            BG,
                            INK,
                            false,
                        );
                        continue;
                    }
                    let is_key = row <= key_rows;
                    let item_row = if is_key { row - 1 } else { row - key_rows - 2 };
                    if (is_key && keys.is_empty()) || (!is_key && identities.is_empty()) {
                        tile(
                            &mut tiles,
                            cx,
                            cy,
                            cw,
                            48.,
                            if is_key {
                                "Add a private key file to use with your hosts."
                            } else {
                                "Save a username and password to reuse across hosts."
                            },
                            BG,
                            MUTED,
                            false,
                        );
                        continue;
                    }
                    for col in 0..columns {
                        let index = item_row * columns + col;
                        let (label, detail, icon, action) = if is_key {
                            match keys.get(index) {
                                Some((id, k)) => (
                                    k.label.clone(),
                                    k.path.clone(),
                                    Icon::Key,
                                    Some(Action::EditKey(*id)),
                                ),
                                None => continue,
                            }
                        } else {
                            match identities.get(index) {
                                Some((id, i)) => (
                                    i.label.clone(),
                                    format!("{} · Password", i.username),
                                    Icon::Identity,
                                    Some(Action::EditIdentity(*id)),
                                ),
                                None => continue,
                            }
                        };
                        let x = cx + col as f32 * (cardw + 16.);
                        if let Some(action) = action {
                            button(
                                &mut tiles, &mut hits, x, cy, cardw, 72., "", CARD, action, &hover,
                            );
                        } else {
                            tile(&mut tiles, x, cy, cardw, 72., "", CARD, INK, true);
                        }
                        tile(
                            &mut tiles,
                            x + 12.,
                            cy + 13.,
                            46.,
                            46.,
                            "",
                            SIGNAL_BG,
                            INK,
                            true,
                        );
                        tiles.last_mut().unwrap().icon = Some(icon);
                        tile(
                            &mut tiles,
                            x + 60.,
                            cy + 9.,
                            cardw - 72.,
                            25.,
                            label,
                            CARD,
                            INK,
                            false,
                        );
                        tiles.last_mut().unwrap().transparent = true;
                        tile(
                            &mut tiles,
                            x + 60.,
                            cy + 37.,
                            cardw - 72.,
                            22.,
                            detail,
                            CARD,
                            MUTED,
                            false,
                        );
                        tiles.last_mut().unwrap().transparent = true;
                    }
                }
            }
            if ui.max_scroll > 0 {
                tile(
                    &mut tiles,
                    w - 7.,
                    184.,
                    4.,
                    (h - 208.).max(20.),
                    "",
                    SIDE,
                    MUTED,
                    true,
                );
                let sy = 184. + (h - 268.).max(0.) * (ui.scroll as f32 / ui.max_scroll as f32);
                tile(&mut tiles, w - 7., sy, 4., 60., "", MUTED, MUTED, true);
            }
        }
        if ui.page == Page::Forwarding {
            forwarding_ui::draw(
                ui,
                &mut tiles,
                &mut hits,
                content_left,
                w,
                h,
                &hover,
                &self.fonts,
                scale,
            )?;
        }
        if ui.page == Page::Monitor {
            monitor_ui::draw(
                ui,
                &mut tiles,
                &mut hits,
                content_left,
                w,
                h,
                &hover,
                &self.fonts,
                scale,
            )?;
        }
        // A separate renderer layer is required: backgrounds and glyphs are
        // batched independently within each layer, so draw order alone cannot
        // cover the library text behind the drawer.
        if ui.page != Page::Terminal {
            for t in &mut tiles {
                if t.x >= content_left && t.y >= 184. {
                    t.opacity *= page_progress;
                    t.y += 8. * (1. - page_progress);
                }
            }
            for hit in &mut hits {
                if hit.x >= content_left && hit.y >= 184. {
                    hit.y += 8. * (1. - page_progress);
                }
            }
        }
        if ui.form.is_some() || ui.closing_form.is_some() {
            tile(&mut tiles, 0., 52., w, h - 52., "", "#080911", INK, false);
            let dim = tiles.last_mut().unwrap();
            dim.opacity = 0.4 * drawer_progress;
            dim.zindex = 35;
        }
        let drawer_start = tiles.len();
        let interactive_drawer = ui.form.is_some();
        let is_host = ui
            .form
            .as_ref()
            .or(ui.closing_form.as_ref())
            .is_some_and(Form::is_host);
        let drawer_offset = (1. - drawer_progress) * DrawerLayout::for_form(w, h, is_host).width;
        if let Some(form) = ui.form.as_mut().or(ui.closing_form.as_mut()) {
            if form.new_group_parent.is_some() {
                draw_new_group(
                    &mut tiles,
                    &mut hits,
                    form,
                    &ui.store,
                    w,
                    h,
                    &ui.error,
                    interactive_drawer,
                    drawer_progress,
                    &hover,
                );
                for t in &mut tiles[drawer_start..] {
                    t.zindex = 40;
                }
                if !interactive_drawer {
                    hits.retain(|hit| hit.y < 52.);
                    hits.push(Hit {
                        x: 0.,
                        y: 52.,
                        w,
                        h: h - 52.,
                        action: Action::Drawer,
                    });
                }
            } else {
                let layout = DrawerLayout::for_form(w, h, form.is_host());
                let animated = DrawerLayout {
                    x: layout.x + drawer_offset,
                    ..DrawerLayout::for_form(w, h, form.is_host())
                };
                animated.capture_hits(&mut hits, w);
                let drawer_hit_start = hits.len();
                tile(
                    &mut tiles,
                    layout.x - 2.,
                    52.,
                    2.,
                    h - 52.,
                    "",
                    TOP,
                    INK,
                    false,
                );
                tile(
                    &mut tiles,
                    layout.x,
                    52.,
                    layout.width,
                    h - 52.,
                    "",
                    SIDE,
                    INK,
                    false,
                );
                let inset = if form.is_host() { 24. } else { 20. };
                let fx = layout.x + inset;
                let fw = (layout.width - inset * 2.).max(1.);
                let title = if form.auth.editing_identity {
                    if form.auth.original_identity.is_some() {
                        "Edit Identity"
                    } else {
                        "Add Identity"
                    }
                } else if form.settings {
                    "Settings"
                } else if form.rename_tab.is_some() {
                    "Rename tab"
                } else if form.key {
                    if form.auth.original_key.is_some() {
                        "Edit Key"
                    } else {
                        "Add Key"
                    }
                } else if form.original.is_some() {
                    "Edit Host"
                } else {
                    "New Host"
                };
                tile(&mut tiles, fx, 70., fw - 44., 38., title, SIDE, INK, false);
                tiles.last_mut().unwrap().text_bold = true;
                button(
                    &mut tiles,
                    &mut hits,
                    fx + fw - 36.,
                    72.,
                    36.,
                    34.,
                    "",
                    SIDE,
                    Action::Cancel,
                    &hover,
                );
                tile(
                    &mut tiles,
                    fx,
                    110.,
                    fw,
                    26.,
                    if form.auth.editing_identity {
                        "Username & password · Windows protected"
                    } else if form.settings {
                        "Appearance, terminal & SSH"
                    } else if form.rename_tab.is_some() {
                        "A stable name for this tab or group"
                    } else if form.key {
                        "Use a local SSH private key"
                    } else {
                        "SSH connection · saved locally"
                    },
                    SIDE,
                    MUTED,
                    false,
                );
                if let Some((id, _)) = &form.host_group_target {
                    let path = if id.is_empty() {
                        "All Hosts".into()
                    } else {
                        format!("All Hosts / {}", ui.store.group_path(id))
                    };
                    tiles.last_mut().unwrap().text =
                        tray_label(&format!("Group · {path}"), fw - 24.);
                }
                let labels = if form.auth.editing_identity {
                    vec!["Label", "Username", "Password"]
                } else if form.settings {
                    vec![
                        "Global font size · 6–48 pt",
                        "SSH keepalive interval · seconds · 0 disables",
                    ]
                } else if form.rename_tab.is_some() {
                    vec!["Tab name"]
                } else if form.key {
                    vec!["Name", "Private key file path"]
                } else {
                    vec![
                        "Label",
                        "Address",
                        "Port",
                        "Username",
                        "Password",
                        "Private key file path",
                        "Group (optional)",
                        "Username",
                    ]
                };
                let rows = form.drawer_rows(&ui.store);
                let body_height = layout.body_height(form);
                let visible = form.visible_drawer_rows(&rows, body_height);
                let mut row_y = 148.;
                let mut picker_anchor = None;
                for row in &rows[visible] {
                    let y = row_y;
                    row_y += row.height();
                    match *row {
                        FormRow::SettingsSection(appearance) => {
                            tile(
                                &mut tiles,
                                fx,
                                y,
                                fw,
                                24.,
                                if appearance {
                                    "Appearance"
                                } else {
                                    "Terminal & SSH"
                                },
                                SIDE,
                                MUTED,
                                false,
                            );
                        }
                        FormRow::CloseConfirmation | FormRow::BellSound => {
                            let bell = *row == FormRow::BellSound;
                            let selected = if bell {
                                form.auth.audible_bell
                            } else {
                                form.auth.confirm_close_tabs
                            };
                            button(
                                &mut tiles,
                                &mut hits,
                                fx,
                                y,
                                fw,
                                40.,
                                if bell {
                                    "Terminal bell sound"
                                } else {
                                    "Confirm before closing tabs"
                                },
                                FIELD,
                                if bell {
                                    Action::ToggleBellSound
                                } else {
                                    Action::ToggleCloseConfirmation
                                },
                                &hover,
                            );
                            let control = tiles.last_mut().unwrap();
                            control.icon = Some(if selected {
                                Icon::CheckboxChecked
                            } else {
                                Icon::Checkbox
                            });
                            control.content_centered = false;
                            if !form.auth.theme_focus && form.focus == if bell { 3 } else { 2 } {
                                control.border_color = Some(ACCENT);
                            }
                            tile(
                                &mut tiles,
                                fx,
                                y + 44.,
                                fw,
                                26.,
                                if bell {
                                    "Sound on invalid input or failed completion."
                                } else {
                                    "Ask before disconnecting a tab or tab group."
                                },
                                SIDE,
                                MUTED,
                                false,
                            );
                        }
                        FormRow::ThemeHint => {
                            tile(
                                &mut tiles,
                                fx,
                                y,
                                fw,
                                28.,
                                "Preview instantly. Save to keep this theme.",
                                SIDE,
                                MUTED,
                                false,
                            );
                        }
                        FormRow::ThemeChoice(choice) => {
                            let selected = form.auth.theme == Some(choice);
                            button(
                                &mut tiles,
                                &mut hits,
                                fx,
                                y,
                                fw,
                                52.,
                                choice.label(),
                                if selected { "#474159" } else { CARD },
                                Action::Theme(choice),
                                &hover,
                            );
                            let t = tiles.last_mut().unwrap();
                            t.text_padding = 78.;
                            t.right_inset = 24.;
                            let c = choice.colors();
                            tile(
                                &mut tiles,
                                fx + 12.,
                                y + 9.,
                                54.,
                                34.,
                                "",
                                c.bg,
                                c.text,
                                true,
                            );
                            tile(
                                &mut tiles,
                                fx + 14.,
                                y + 11.,
                                50.,
                                6.,
                                "",
                                c.top,
                                c.text,
                                false,
                            );
                            tile(
                                &mut tiles,
                                fx + 14.,
                                y + 17.,
                                9.,
                                24.,
                                "",
                                c.side,
                                c.text,
                                false,
                            );
                            tile(
                                &mut tiles,
                                fx + 27.,
                                y + 21.,
                                32.,
                                16.,
                                "",
                                c.card,
                                c.text,
                                true,
                            );
                            tile(
                                &mut tiles,
                                fx + 27.,
                                y + 21.,
                                32.,
                                2.,
                                "",
                                c.accent,
                                c.text,
                                false,
                            );
                            if selected {
                                tile(
                                    &mut tiles,
                                    fx + fw - 30.,
                                    y + 14.,
                                    20.,
                                    24.,
                                    "",
                                    "#474159",
                                    SIGNAL_INK,
                                    false,
                                );
                                let t = tiles.last_mut().unwrap();
                                t.icon = Some(Icon::Check);
                                t.transparent = true;
                            }
                        }
                        FormRow::Field(i) => draw_form_field(
                            &mut tiles,
                            &mut hits,
                            fx,
                            y,
                            fw,
                            i,
                            labels[i],
                            form,
                            interactive_drawer,
                            &hover,
                        ),
                        FormRow::KeyInput => draw_form_field(
                            &mut tiles,
                            &mut hits,
                            fx,
                            y,
                            fw,
                            5,
                            "",
                            form,
                            interactive_drawer,
                            &hover,
                        ),
                        FormRow::Endpoint => {
                            draw_form_field(
                                &mut tiles,
                                &mut hits,
                                fx,
                                y,
                                fw - 94.,
                                1,
                                "Address",
                                form,
                                interactive_drawer,
                                &hover,
                            );
                            draw_form_field(
                                &mut tiles,
                                &mut hits,
                                fx + fw - 82.,
                                y,
                                82.,
                                2,
                                "Port",
                                form,
                                interactive_drawer,
                                &hover,
                            );
                        }
                        _ => {
                            if let Some(anchor) = draw_auth_row(
                                &mut tiles, &mut hits, fx, y, fw, *row, form, &ui.store, &hover,
                            ) {
                                picker_anchor = Some(anchor);
                            }
                        }
                    }
                }
                let content_height: f32 = rows.iter().map(FormRow::height).sum();
                if content_height > body_height {
                    let thumb = (body_height * body_height / content_height).max(16.);
                    let skipped: f32 = rows[..form.first_row].iter().map(FormRow::height).sum();
                    let sy = 148.
                        + (body_height - thumb)
                            * (skipped / (content_height - body_height)).min(1.);
                    tile(
                        &mut tiles,
                        w - 7.,
                        148.,
                        3.,
                        body_height,
                        "",
                        FIELD,
                        MUTED,
                        true,
                    );
                    tile(&mut tiles, w - 7., sy, 3., thumb, "", MUTED, MUTED, true);
                }
                if form.has_delete() {
                    button(
                        &mut tiles,
                        &mut hits,
                        fx,
                        layout.delete_y(),
                        fw,
                        30.,
                        match (form.key, form.auth.confirm_delete) {
                            (true, false) => "Delete key",
                            (true, true) => "Confirm delete key",
                            (false, false) => "Delete identity",
                            (false, true) => "Confirm delete identity",
                        },
                        CARD,
                        if form.key {
                            Action::DeleteKey
                        } else {
                            Action::DeleteIdentity
                        },
                        &hover,
                    );
                    tiles.last_mut().unwrap().fg = "#ed8193";
                }
                if !ui.error.is_empty() {
                    tile(
                        &mut tiles,
                        fx,
                        h - 88.,
                        fw,
                        30.,
                        ui.error.clone(),
                        "#59333f",
                        INK,
                        true,
                    );
                }
                tile(&mut tiles, fx, h - 100., fw, 1., "", FIELD, MUTED, false);
                let bw = ((fw - 12.) / 2.).max(1.);
                button(
                    &mut tiles,
                    &mut hits,
                    fx,
                    h - 52.,
                    bw,
                    40.,
                    "Cancel",
                    FIELD,
                    Action::Cancel,
                    &hover,
                );
                button(
                    &mut tiles,
                    &mut hits,
                    fx + bw + 12.,
                    h - 52.,
                    bw,
                    40.,
                    "Save",
                    FIELD,
                    Action::Save,
                    &hover,
                );
                if form.auth.picker_open {
                    if let Some(anchor) = picker_anchor {
                        draw_auth_picker(
                            &mut tiles,
                            &mut hits,
                            anchor,
                            h - 60.,
                            form,
                            &ui.store,
                            &hover,
                        );
                    } else {
                        form.auth.picker_open = false;
                    }
                }
                for t in &mut tiles[drawer_start..] {
                    t.x += drawer_offset;
                    t.zindex = t.zindex.max(40);
                }
                for hit in &mut hits[drawer_hit_start..] {
                    hit.x += drawer_offset;
                }
                if !interactive_drawer {
                    // Closing visuals own the click until the next settled frame.
                    hits.truncate(drawer_hit_start);
                }
            }
        }
        if let Some(menu) = &ui.group_menu {
            draw_group_actions(&mut tiles, &mut hits, menu, w, h, &hover);
        }
        if let Some(picker) = &mut ui.host_picker {
            draw_host_picker(
                &mut tiles, &mut hits, picker, &ui.store, w, h, &ui.error, &hover,
            );
        }
        if let Some((_, mx, my)) = &ui.host_menu {
            let x = mx.min(w - 208.).max(8.);
            let y = my.min(h - 144.).max(52.);
            hits.push(Hit {
                x: 0.,
                y: 0.,
                w,
                h,
                action: Action::DismissMenu,
            });
            let start = tiles.len();
            tile(&mut tiles, x, y, 200., 136., "", SIDE, INK, true);
            button(
                &mut tiles,
                &mut hits,
                x + 6.,
                y + 6.,
                188.,
                36.,
                "Edit Host",
                SIDE,
                Action::EditMenuHost,
                &hover,
            );
            button(
                &mut tiles,
                &mut hits,
                x + 6.,
                y + 46.,
                188.,
                36.,
                "Duplicate Host",
                SIDE,
                Action::DuplicateHost,
                &hover,
            );
            tile(
                &mut tiles,
                x + 12.,
                y + 87.,
                176.,
                1.,
                "",
                FIELD,
                MUTED,
                false,
            );
            button(
                &mut tiles,
                &mut hits,
                x + 6.,
                y + 94.,
                188.,
                36.,
                "Delete Host",
                SIDE,
                Action::DeleteHost,
                &hover,
            );
            tiles.last_mut().unwrap().fg = "#ed8193";
            for tile in &mut tiles[start..] {
                tile.zindex = 60;
            }
        }
        if let Some((id, mx, my)) = ui.tab_menu {
            let mut actions = vec![
                ("Rename tab", Action::RenameTab(id)),
                ("Save workspace", Action::SaveWorkspace(id)),
            ];
            if Mux::get()
                .get_tab(id)
                .and_then(|t| t.get_active_pane())
                .is_some_and(|p| !p.is_dead() && ui.workspace.hosts.contains_key(&p.domain_id()))
            {
                actions.push((
                    "Add port forwarding",
                    Action::Forward(forwarding_ui::Command::FromTab(id)),
                ));
            }
            if disconnected_groups.contains(&id) {
                actions.push(("Reconnect offline", Action::ReconnectGroup(id)));
            }
            actions.push(("Close tab", Action::CloseTab(id)));
            let height = actions.len() as f32 * 38. + 12.;
            let x = mx.min(w - 220.).max(8.);
            let y = my.min(h - height - 8.).max(52.);
            hits.clear();
            hits.push(Hit {
                x: 0.,
                y: 0.,
                w,
                h,
                action: Action::DismissMenu,
            });
            let start = tiles.len();
            tile(&mut tiles, x, y, 212., height, "", CARD, INK, true);
            tile(&mut tiles, x, y, 212., height, "", "#3b3e52", INK, true);
            tiles.last_mut().unwrap().outline_width = 1.;
            for (row, (label, action)) in actions.into_iter().enumerate() {
                let danger = matches!(action, Action::CloseTab(_));
                button(
                    &mut tiles,
                    &mut hits,
                    x + 6.,
                    y + 6. + row as f32 * 38.,
                    200.,
                    34.,
                    label,
                    CARD,
                    action,
                    &hover,
                );
                if danger {
                    tiles.last_mut().unwrap().fg = "#ed8193";
                }
            }
            for t in &mut tiles[start..] {
                t.zindex = 60;
            }
        }
        let mut notice_due = None;
        if let Some((text, until)) = &ui.notice {
            if now < *until {
                let width =
                    (text.chars().count() as f32 * 8. + 30.).min((w - content_left - 30.).max(1.));
                tile(
                    &mut tiles,
                    content_left + 16.,
                    64.,
                    width,
                    34.,
                    text.clone(),
                    "#285d53",
                    INK,
                    true,
                );
                tiles.last_mut().unwrap().zindex = 65;
                notice_due = Some(*until);
            } else {
                ui.notice = None;
            }
        }
        let preview = drag_visuals.as_ref().and_then(|d| d.preview);
        if ui.dock_preview != preview {
            ui.dock_preview = preview;
            ui.dock_motion = Tween::new(0.);
            ui.dock_motion
                .set_target(1., now, Duration::from_millis(100));
        }
        if let Some(drag) = drag_visuals {
            if let Some((bounds, panes)) = &drag.layout {
                paint_pane_drag_layout(&mut tiles, *bounds, panes);
            }
            if let Some(x) = drag.insertion_x {
                tile(&mut tiles, x - 2., 7., 3., 38., "", "#a6a0ff", INK, false);
                if let Some(t) = tiles.last_mut() {
                    t.zindex = 52;
                }
            }
            if let Some(rect) = drag.preview {
                tile(
                    &mut tiles,
                    rect.x + 5.,
                    rect.y + 5.,
                    (rect.w - 10.).max(1.),
                    (rect.h - 10.).max(1.),
                    "",
                    "#59b79e",
                    INK,
                    true,
                );
                if let Some(t) = tiles.last_mut() {
                    t.zindex = 50;
                    t.opacity = 0.28 * ui.dock_motion.value(now);
                }
                tile(
                    &mut tiles,
                    rect.x + 12.,
                    rect.y + if drag.layout.is_some() { 42. } else { 12. },
                    (rect.w - 24.).clamp(1., 240.),
                    32.,
                    "Release to place session",
                    "#285d53",
                    INK,
                    true,
                );
                if let Some(t) = tiles.last_mut() {
                    t.zindex = 51;
                    t.icon = Some(Icon::Plus);
                }
            }
            let label_width = 210_f32.min(w - 16.);
            tile(
                &mut tiles,
                (drag.pointer.0 + 14.).min(w - label_width - 8.).max(8.),
                (drag.pointer.1 + 16.).min(h - 46.).max(8.),
                label_width,
                38.,
                drag.title,
                FIELD,
                INK,
                true,
            );
            let t = tiles.last_mut().unwrap();
            t.icon = Some(Icon::Terminal);
            t.opacity = 0.94;
            t.zindex = 55;
        }
        let mut hint_due = None;
        if confirmation.is_none()
            && ui.pressed.is_none()
            && ui.host_menu.is_none()
            && ui.group_menu.is_none()
            && ui.host_picker.is_none()
            && ui.tab_menu.is_none()
            && ui.form.is_none()
            && ui.closing_form.is_none()
        {
            if let Some(Action::Monitor(monitor_ui::Command::Npu(n))) = &hover {
                let due = ui.hover_started + Duration::from_millis(220);
                if now >= due {
                    if let Some(hit) = hits.iter().find(|h| Some(&h.action) == hover.as_ref()) {
                        monitor_ui::draw_preview(&ui.monitor, *n, hit, &mut tiles, w, h);
                    }
                } else {
                    hint_due = Some(due);
                }
            } else if let Some((action, hint)) = hover.as_ref().and_then(|action| {
                let hint = match action {
                    Action::Forward(forwarding_ui::Command::Details(id))
                        if ui.forward.panel.is_none() && ui.forward.menu.is_none() =>
                    {
                        ui.forward
                            .views
                            .iter()
                            .find(|v| &v.rule.id == id)
                            .and_then(|v| {
                                let available = tiles
                                    .iter()
                                    .find(|t| t.text == v.rule.name)
                                    .map(|t| t.w)
                                    .unwrap_or(f32::MAX);
                                let measured = text_positions(&ui_font, &v.rule.name, scale)
                                    .ok()?
                                    .last()
                                    .copied()
                                    .unwrap_or(0.);
                                (measured > available).then(|| v.rule.name.clone())
                            })
                    }
                    Action::PaneError(id) => pane_errors
                        .get(id)
                        .map(|error| format!("{error}\nClick to dismiss")),
                    _ => action_hint(action, broadcast.as_ref()).map(str::to_owned),
                };
                hint.map(|hint| (action, hint))
            }) {
                let due = ui.hover_started + Duration::from_millis(400);
                if now >= due {
                    if let Some(hit) = hits.iter().find(|h| &h.action == action) {
                        let mut natural_width = 0_f32;
                        for line in hint.lines() {
                            natural_width = natural_width
                                .max(*text_positions(&ui_font, line, scale)?.last().unwrap_or(&0.));
                        }
                        let width = (natural_width + 40.).min(480.).min(w - 16.);
                        let mut lines = if natural_width + 40. <= width {
                            hint.lines().map(str::to_owned).collect::<Vec<_>>()
                        } else {
                            wrap_text(&ui_font, &hint, width - 40., scale)?
                        };
                        let max_lines = ((h - 48.) / 22.).max(1.) as usize;
                        if lines.len() > max_lines {
                            lines.truncate(max_lines);
                            if let Some(line) = lines.last_mut() {
                                line.push('…');
                            }
                        }
                        let height = lines.len() as f32 * 22. + 16.;
                        let x = hit.x.min(w - width - 8.).max(8.);
                        let y = (hit.y + hit.h + 8.).min(h - height - 8.).max(8.);
                        tile(&mut tiles, x, y, width, height, "", FIELD, INK, true);
                        tiles.last_mut().unwrap().zindex = 60;
                        for (index, line) in lines.iter().enumerate() {
                            tile(
                                &mut tiles,
                                x + 4.,
                                y + 8. + index as f32 * 22.,
                                width - 8.,
                                22.,
                                line,
                                FIELD,
                                INK,
                                false,
                            );
                            tiles.last_mut().unwrap().zindex = 61;
                        }
                    }
                } else {
                    hint_due = Some(due);
                }
            }
        }

        if let Some(prompt) = &confirmation {
            paint_close_dialog(
                &mut tiles,
                &mut hits,
                w,
                h,
                prompt,
                confirmation_progress,
                confirmation_focus,
                &hover,
            );
        }
        paint_terminal_scrollbars(&mut tiles, scrollbars, theme);
        ui.hits = hits;
        let hover_hits = &ui.hits;
        let hovered_hit = pointer
            .and_then(|(x, y)| {
                hover_hits
                    .iter()
                    .rev()
                    .find(|hit| x >= hit.x && x < hit.x + hit.w && y >= hit.y && y < hit.y + hit.h)
            })
            .filter(|hit| hover.as_ref() == Some(&hit.action));
        let mut moving = (ui.page == Page::Monitor && ui.monitor.scrolling(now))
            || ui.sidebar_motion.is_active(now)
            || ui.drawer_motion.is_active(now)
            || ui.page_motion.is_active(now)
            || (ui.dock_preview.is_some() && ui.dock_motion.is_active(now))
            || ui.tray_motion.is_active(now)
            || self.termviai_confirm.motion.is_active(now);
        let mut visible_actions = std::collections::HashSet::new();
        for t in &mut tiles {
            if let Some(action) = &t.action {
                let key = t.hover_key().unwrap();
                visible_actions.insert(key.clone());
                let motion = ui.hover_motion.entry(key).or_insert_with(|| Tween::new(0.));
                let target = if t.hovered_by(hovered_hit) { 1. } else { 0. };
                if is_monitor_danger(Some(action)) {
                    motion.set_target_smooth(target, now, Duration::from_millis(220));
                } else {
                    motion.set_target(target, now, Duration::from_millis(120));
                }
                moving |= motion.is_active(now);
                if matches!(action, Action::Maximize)
                    && self.window_state.contains(WindowState::MAXIMIZED)
                {
                    t.icon = Some(Icon::Restore);
                }
            }
        }
        ui.hover_motion
            .retain(|action, _| visible_actions.contains(action));
        let hover_colors: HashMap<_, _> = ui
            .hover_motion
            .iter()
            .map(|(a, t)| (a.clone(), t.value(now)))
            .collect();
        if let Some(due) = notice_due {
            self.update_next_frame_time(Some(due));
        }
        if let Some(due) = hint_due {
            self.update_next_frame_time(Some(due));
        }
        if moving {
            self.update_next_frame_time(Some(now + frame_interval(self.config.max_fps as u64)));
        }
        let font = self.fonts.ui_font(14, false)?;
        let gl_state = self
            .render_state
            .as_ref()
            .context("Renderer not initialized")?;
        let mut input_hits = Vec::new();
        let color = |value: &str| color(theme.resolve(value));
        drop(ui_layout);
        let _elements = ::window::resize_diagnostics::Span::new("ui_elements");
        for mut t in tiles {
            let font = if t.text_size.is_some() || t.text_bold {
                self.fonts.ui_font(t.text_size.unwrap_or(14), t.text_bold)?
            } else {
                font.clone()
            };
            let metrics = RenderMetrics::with_font_metrics(&font.metrics());
            let hover = t
                .hover_key()
                .as_ref()
                .and_then(|key| hover_colors.get(key))
                .copied()
                .unwrap_or(0.);
            let pressed = t.action.is_some() && t.action == self.termviai_ui.pressed;
            let monitor_danger = is_monitor_danger(t.action.as_ref());
            let mut bg = mix_color(
                color(t.bg),
                color(
                    if matches!(
                        t.action,
                        Some(
                            Action::Close
                                | Action::ConfirmAccept
                                | Action::RemovePane(_)
                                | Action::Monitor(
                                    monitor_ui::Command::StopHost
                                        | monitor_ui::Command::StopScope
                                        | monitor_ui::Command::StopPid(_)
                                        | monitor_ui::Command::AcceptStop
                                )
                        )
                    ) {
                        "#b84e64"
                    } else {
                        "#52546e"
                    },
                ),
                hover * 0.58,
            );
            if matches!(
                t.action,
                Some(
                    Action::Authenticate(
                        _,
                        auth_ui::Command::Continue
                            | auth_ui::Command::Trust
                            | auth_ui::Command::SaveAgain
                    ) | Action::Save
                        | Action::AcceptHostPicker
                        | Action::Monitor(monitor_ui::Command::AcceptAdd)
                        | Action::Forward(forwarding_ui::Command::Save)
                )
            ) {
                bg = mix_color(color(t.bg), color("#474159"), hover);
            }
            if pressed {
                bg = mix_color(bg, color(ACCENT), 0.28);
            }
            if monitor_danger {
                bg = mix_color(
                    color(t.bg),
                    color("#ed8193"),
                    if pressed { 0.18 } else { hover * 0.10 },
                );
            }
            // Editing fields keep a stable surface during hover and selection
            // drags, so the text selection remains distinct from the field.
            if t.input.as_ref().map_or(false, |paint| paint.focused) {
                bg = color(t.bg);
            }
            if t.transparent {
                // Header broadcast controls are bare icons at rest. Only the
                // hovered control gains a subdued surface; color carries state.
                bg = if matches!(
                    t.action,
                    Some(
                        Action::Forward(
                            forwarding_ui::Command::Menu(_)
                                | forwarding_ui::Command::Start(_)
                                | forwarding_ui::Command::Stop(_)
                                | forwarding_ui::Command::Details(_)
                                | forwarding_ui::Command::StartAll
                                | forwarding_ui::Command::StopAll
                                | forwarding_ui::Command::ChangeSource
                        ) | Action::GroupMenu(_)
                            | Action::HostMenu(_)
                            | Action::TabBroadcast(_)
                            | Action::TabMenu(_)
                            | Action::ReconnectGroup(_)
                            | Action::Monitor(
                                monitor_ui::Command::Menu(_)
                                    | monitor_ui::Command::Pause(_)
                                    | monitor_ui::Command::Retry(_)
                            )
                    )
                ) {
                    color(ICON_HOVER_BG).mul_alpha(if pressed { 1. } else { hover })
                } else if t.icon == Some(Icon::Broadcast) {
                    color(SIGNAL_BG).mul_alpha(if pressed { 0.95 } else { hover * 0.8 })
                } else {
                    bg.mul_alpha(0.)
                };
            }
            bg = bg.mul_alpha(t.opacity);
            let close_icon = t.text.is_empty()
                && t.icon == Some(Icon::Close)
                && matches!(
                    t.action,
                    Some(
                        Action::CloseTab(_)
                            | Action::CloseNewTab
                            | Action::RemovePane(_)
                            | Action::RemoveRecent(..)
                            | Action::RemoveSaved(..)
                            | Action::CancelHostPicker
                            | Action::Cancel
                            | Action::ConfirmCancel
                            | Action::Monitor(monitor_ui::Command::Close)
                            | Action::Forward(forwarding_ui::Command::Close)
                    )
                );
            let fg = if close_icon {
                mix_color(
                    color(t.fg),
                    color("#ed8193"),
                    if pressed { 1. } else { hover },
                )
            } else if monitor_danger {
                mix_color(
                    color(t.fg),
                    color("#ed8193"),
                    if pressed { 1. } else { hover },
                )
            } else if matches!(t.action, Some(Action::GroupMenu(_))) {
                mix_color(color(t.fg), color(INK), hover)
            } else {
                color(t.fg)
            }
            .mul_alpha(t.opacity);
            if t.outline_width > 0. {
                let layer = gl_state
                    .layer_for_zindex(t.zindex)
                    .context("pane outline layer")?;
                let mut layers = layer.quad_allocator();
                self.rounded_rectangle_outline(
                    &mut layers,
                    0,
                    euclid::rect(t.x * scale, t.y * scale + top, t.w * scale, t.h * scale),
                    t.corner_radius * scale,
                    t.outline_width * scale,
                    bg,
                )?;
                continue;
            }
            let transparent = color(TOP).mul_alpha(0.);
            let mut parts = vec![(
                t.x,
                t.y,
                t.w,
                t.h,
                ElementContent::Children(vec![]),
                bg,
                t.rounded,
            )];
            if let Some(paint) = &t.input {
                let input = &paint.input;
                let left = if t.icon.is_some() {
                    if t.text_size.is_some() {
                        t.text_padding + t.icon_size + 8.
                    } else {
                        38.
                    }
                } else {
                    t.text_padding
                };
                let available = (t.w - left - 12. - t.right_inset - 2.).max(1.);
                let display_value = paint.rendered_value();
                let positions = text_positions(&font, &display_value, scale)?;
                let cursor = input.cursor.min(positions.len() - 1);
                let start = if paint.focused {
                    positions
                        .iter()
                        .position(|x| positions[cursor] - *x <= available)
                        .unwrap_or(cursor)
                } else {
                    0
                };
                let end = positions
                    .iter()
                    .enumerate()
                    .skip(start)
                    .take_while(|(_, x)| **x - positions[start] <= available)
                    .last()
                    .map(|(index, _)| index)
                    .unwrap_or(start);
                if !input.value.is_empty() || (paint.focused && t.text != "••••••••")
                {
                    t.text = display_value
                        .chars()
                        .skip(start)
                        .take(end - start)
                        .collect();
                }
                let text_x = t.x + left;
                let text_height = metrics.cell_size.height as f32 / scale;
                let text_y = t.y + (t.h - text_height).max(0.) / 2.;
                if paint.focused {
                    if let Some(selection) = input.selection() {
                        let a = selection.start.clamp(start, end);
                        let b = selection.end.clamp(start, end);
                        if a < b {
                            parts.push((
                                text_x + positions[a] - positions[start],
                                text_y,
                                positions[b] - positions[a],
                                text_height,
                                ElementContent::Children(vec![]),
                                color(theme.colors().input_selection),
                                false,
                            ));
                        }
                    }
                    let caret_x =
                        ((text_x + positions[cursor] - positions[start]) * scale).round() / scale;
                    parts.push((
                        caret_x,
                        text_y,
                        1. / scale,
                        text_height,
                        ElementContent::Children(vec![]),
                        color(INK),
                        false,
                    ));
                    if let Some(window) = &self.window {
                        window.set_text_cursor_position(window::Rect::new(
                            window::Point::new(
                                (caret_x * scale) as isize,
                                ((text_y + text_height) * scale + top) as isize,
                            ),
                            window::Size::new(1, (text_height * scale) as isize),
                        ));
                    }
                }
                if let Some(action) = &t.action {
                    input_hits.push(InputHit {
                        action: action.clone(),
                        x: text_x,
                        start,
                        positions: positions[start..=end]
                            .iter()
                            .map(|x| x - positions[start])
                            .collect(),
                    });
                }
            }
            let centered = if t.content_centered && t.input.is_none() && !t.text.is_empty() {
                let window = self.window.as_ref().unwrap().clone();
                let glyphs = self.ui_text_cache.borrow_mut().shape(
                    &font,
                    &t.text,
                    self.shape_generation,
                    move || window.notify(TermWindowNotif::InvalidateShapeCache),
                )?;
                let advance = glyphs
                    .iter()
                    .map(|g| g.x_advance.get() as f32 / scale)
                    .sum();
                Some(centered_button_content(&t, advance, scale))
            } else {
                None
            };
            if let Some(icon) = t.icon {
                let size = t.icon_size.min(t.h - 4.).min(t.w - 4.).max(1.);
                let ix = if let Some((icon_x, _, _)) = centered {
                    icon_x
                } else if t.text.is_empty() && t.input.is_none() {
                    t.x + (t.w - size) / 2.
                } else {
                    t.x + if t.text_size.is_some() {
                        t.text_padding
                    } else {
                        12.
                    }
                };
                parts.push((
                    ix,
                    t.y + (t.h - size) / 2.,
                    size,
                    size,
                    icon.content(size * scale),
                    transparent,
                    false,
                ));
            }
            if !t.text.is_empty() {
                let left = if t.icon.is_some() {
                    if t.text_size.is_some() {
                        t.text_padding + t.icon_size + 8.
                    } else {
                        38.
                    }
                } else {
                    t.text_padding
                };
                let text_width = (t.w - left - t.text_padding - t.right_inset).max(0.);
                if text_width > 0. {
                    let text_height = metrics.cell_size.height as f32 / scale;
                    let aligned = t.text_centered || t.text_right_aligned;
                    let content_width = if let Some((_, _, width)) = centered {
                        width
                    } else if aligned {
                        // The glyph renderer clips ink touching the right bound.
                        // Keep a physical-pixel gutter beyond the shaped advance.
                        (text_positions(&font, &t.text, scale)?
                            .last()
                            .copied()
                            .unwrap_or(0.)
                            + 2. / scale)
                            .min(text_width)
                    } else {
                        text_width
                    };
                    parts.push((
                        if let Some((_, text_x, _)) = centered {
                            text_x
                        } else {
                            t.x + left
                                + if t.text_right_aligned {
                                    text_width - content_width
                                } else if t.text_centered {
                                    (text_width - content_width) / 2.
                                } else {
                                    0.
                                }
                        },
                        t.y + (t.h - text_height).max(0.) / 2.,
                        content_width,
                        text_height,
                        ElementContent::Text(t.text),
                        transparent,
                        false,
                    ));
                }
            }
            for (x, y, width, height, content, bg, rounded) in parts {
                if x >= w || x + width <= 0. || y >= h || y + height <= 0. {
                    continue;
                }
                let tw = width * scale;
                let th = height * scale;
                let mut e = Element::new(&font, content)
                    .min_width(Some(Dimension::Pixels(tw)))
                    .max_width(Some(Dimension::Pixels(tw)))
                    .min_height(Some(Dimension::Pixels(th)))
                    .colors(ElementColors {
                        border: BorderColor::new(bg.into()),
                        bg: bg.into(),
                        text: fg.into(),
                    });
                if rounded {
                    let corner = (height / 2.).min(width / 2.).min(t.corner_radius) * scale;
                    let p = |poly| SizedPoly {
                        width: Dimension::Pixels(corner),
                        height: Dimension::Pixels(corner),
                        poly,
                    };
                    e = e.border_corners(Some(Corners {
                        top_left: p(TOP_LEFT_ROUNDED_CORNER),
                        top_right: p(TOP_RIGHT_ROUNDED_CORNER),
                        bottom_left: p(BOTTOM_LEFT_ROUNDED_CORNER),
                        bottom_right: p(BOTTOM_RIGHT_ROUNDED_CORNER),
                    }));
                }
                let computed = self.compute_element(
                    &LayoutContext {
                        width: DimensionContext {
                            dpi: self.dimensions.dpi as f32,
                            pixel_max: (self.dimensions.pixel_width as f32)
                                .max((x + width) * scale),
                            pixel_cell: metrics.cell_size.width as f32,
                        },
                        height: DimensionContext {
                            dpi: self.dimensions.dpi as f32,
                            pixel_max: self.dimensions.pixel_height as f32,
                            pixel_cell: metrics.cell_size.height as f32,
                        },
                        bounds: euclid::rect(x * scale, y * scale + top, tw, th),
                        metrics: &metrics,
                        gl_state,
                        zindex: t.zindex,
                    },
                    &e,
                )?;
                self.render_element_with_pixel_snap(&computed, gl_state, None, true)?;
            }
            if let Some(border) = if t.transparent { None } else { t.border_color } {
                let layer = gl_state
                    .layer_for_zindex(t.zindex)
                    .context("UI border layer")?;
                self.rounded_rectangle_outline(
                    &mut layer.quad_allocator(),
                    0,
                    euclid::rect(t.x * scale, t.y * scale + top, t.w * scale, t.h * scale),
                    t.corner_radius * scale,
                    scale,
                    if monitor_danger {
                        mix_color(
                            color(border),
                            color("#ed8193"),
                            if pressed { 0.7 } else { hover * 0.45 },
                        )
                        .mul_alpha(t.opacity)
                    } else {
                        color(border).mul_alpha(t.opacity)
                    },
                )?;
            }
        }
        self.termviai_ui.input_hits = input_hits;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifted_pane_preview_covers_the_old_workspace_and_draws_only_projected_frames() {
        use super::super::termviai_dock::Rect;
        use super::super::termviai_tab_drag::PaneDragPreview;
        let bounds = Rect {
            x: 180.,
            y: 64.,
            w: 800.,
            h: 600.,
        };
        let frames = vec![
            PaneDragPreview {
                frame: Rect {
                    x: 180.,
                    y: 64.,
                    w: 399.,
                    h: 299.,
                },
                title: "209".into(),
                incoming: false,
            },
            PaneDragPreview {
                frame: Rect {
                    x: 180.,
                    y: 364.,
                    w: 399.,
                    h: 300.,
                },
                title: "216".into(),
                incoming: false,
            },
            PaneDragPreview {
                frame: Rect {
                    x: 580.,
                    y: 64.,
                    w: 400.,
                    h: 600.,
                },
                title: "217".into(),
                incoming: false,
            },
        ];
        let mut tiles = vec![];
        paint_pane_drag_layout(&mut tiles, bounds, &frames);
        assert_eq!(
            (tiles[0].x, tiles[0].y, tiles[0].w, tiles[0].h),
            (180., 64., 800., 600.)
        );
        assert_eq!(tiles[0].opacity, 1.);
        assert!(!tiles[0].transparent);
        assert!(tiles.iter().all(|t| t.action.is_none() && t.zindex == 48));
        assert!(!tiles.iter().any(|t| t.text == "212"));
        for pane in &frames {
            assert_eq!(tiles.iter().filter(|t| t.text == pane.title).count(), 1);
            assert!(tiles.iter().any(|t| t.x == pane.frame.x
                && t.y == pane.frame.y
                && t.w == pane.frame.w
                && t.h == pane.frame.h
                && t.border_color.is_some()));
        }
    }

    #[test]
    fn button_content_centers_icon_and_shaped_label_as_one_group() {
        for dpi in [96, 120, 144] {
            let scale = dpi as f32 / 96.;
            let fonts = wezterm_font::FontConfiguration::new(
                Some(config::ConfigHandle::default_config()),
                dpi,
            )
            .unwrap();
            for (action, label, width, size) in [
                (Action::Cancel, "Cancel", 94., 14),
                (Action::Save, "Save", 100., 14),
                (Action::AddHost, "Add Host", 132., 14),
                (Action::AddIdentity, "Add Identity", 154., 14),
                (
                    Action::Monitor(monitor_ui::Command::StopScope),
                    "End all card tasks",
                    166.,
                    12,
                ),
                (Action::Save, "保存", 100., 14),
                (Action::Save, "Long button label", 66., 14),
            ] {
                let mut tiles = vec![];
                let mut hits = vec![];
                button(
                    &mut tiles,
                    &mut hits,
                    20.,
                    30.,
                    width,
                    36.,
                    label,
                    CARD,
                    action.clone(),
                    &None,
                );
                let t = &mut tiles[0];
                t.text_size = Some(size);
                assert!(t.content_centered);
                let advance = *text_positions(&fonts.ui_font(size, false).unwrap(), label, scale)
                    .unwrap()
                    .last()
                    .unwrap();
                let (icon_x, text_x, text_w) = centered_button_content(t, advance, scale);
                let left = if t.icon.is_some() { icon_x } else { text_x };
                let visible_advance = advance.min((text_w - 2. / scale).max(0.));
                let right = text_x + visible_advance;
                assert!(
                    ((left - t.x) - (t.x + t.w - right)).abs() < 0.01,
                    "unbalanced: {} at {} DPI",
                    label,
                    dpi
                );
                if t.icon.is_some() {
                    assert!((text_x - icon_x - t.icon_size - 8.).abs() < 0.001);
                }
                assert!(text_x + text_w <= t.x + t.w);
                assert_eq!(hit_action(&hits, 21., 31.), Some(action));
                assert_eq!(hits[0].w, width);
            }
        }
    }

    #[test]
    fn navigation_tabs_fields_and_menu_rows_keep_leading_alignment() {
        for action in [
            Action::Hosts,
            Action::Keys,
            Action::Settings,
            Action::Monitor(monitor_ui::Command::Open),
            Action::Monitor(monitor_ui::Command::Home),
            Action::Tab(0),
            Action::NewTab,
            Action::FocusPane(0),
            Action::ConnectRecent(0),
            Action::Group("group".into()),
            Action::Field(0),
            Action::Search,
            Action::UseIdentity(0),
            Action::EditMenuHost,
            Action::DuplicateHost,
        ] {
            assert!(
                !centered_button_action(&action),
                "unexpected alignment: {:?}",
                action
            );
        }
    }

    #[test]
    fn workspace_shortcuts_reveal_close_only_on_their_own_row() {
        for (open, remove) in [
            (Action::ConnectRecent(0), Action::RemoveRecent(0, 123)),
            (
                Action::OpenSaved("saved".into()),
                Action::RemoveSaved("saved".into(), 123),
            ),
        ] {
            for hover in [
                None,
                Some(open.clone()),
                Some(remove.clone()),
                Some(Action::ConnectRecent(99)),
            ] {
                let mut tiles = vec![];
                let mut hits = vec![];
                workspace_shortcut_row(
                    &mut tiles,
                    &mut hits,
                    20.,
                    200.,
                    500.,
                    "Name".into(),
                    "Detail".into(),
                    open.clone(),
                    Some(remove.clone()),
                    &hover,
                );
                let close = tiles
                    .iter()
                    .find(|tile| tile.action.as_ref() == Some(&remove))
                    .unwrap();
                let revealed = hover.as_ref() == Some(&open) || hover.as_ref() == Some(&remove);
                assert_eq!(close.opacity, if revealed { 1. } else { 0. });
                assert!(close.transparent && close.icon == Some(Icon::Close));
                assert_eq!(hit_action(&hits, 500., 215.), Some(remove.clone()));
                assert_eq!(hit_action(&hits, 200., 215.), Some(open.clone()));
                assert!(tiles[0].hovered_by(hits.iter().find(|h| h.action == remove)));
                assert!(!close.hovered_by(hits.iter().find(|h| h.action == open)));
            }
        }
    }

    #[test]
    fn recent_remove_retains_only_its_own_row_hover() {
        let mut tiles = vec![];
        let mut hits = vec![];
        for (x, y, w, h, action) in [
            (20., 200., 500., 40., Action::ConnectRecent(0)),
            (488., 206., 24., 28., Action::RemoveRecent(0, 123)),
            (20., 248., 500., 40., Action::ConnectRecent(1)),
            (488., 254., 24., 28., Action::RemoveRecent(1, 124)),
        ] {
            button(&mut tiles, &mut hits, x, y, w, h, "", CARD, action, &None);
        }
        assert_eq!(
            hit_action(&hits, 500., 215.),
            Some(Action::RemoveRecent(0, 123))
        );
        assert!(tiles[0].hovered_by(Some(&hits[1])));
        assert!(!tiles[2].hovered_by(Some(&hits[1])));
        assert!(!tiles[1].hovered_by(Some(&hits[0])));
    }

    #[test]
    fn key_edit_persists_references_and_rejects_stale_changes() {
        let dir = tempfile::tempdir().unwrap();
        let library = dir.path().join("hosts.json");
        let key_path = dir.path().join("private-key");
        let new_path = dir.path().join("replacement-key");
        std::fs::write(&key_path, "synthetic test key").unwrap();
        std::fs::write(&new_path, "synthetic replacement").unwrap();
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        ui.open_key(None);
        let form = ui.form.as_mut().unwrap();
        form.fields[0] = Input::new("original".into());
        form.fields[1] = Input::new(key_path.to_string_lossy().into_owned());
        ui.save_form_at(&library).unwrap();
        let original = ui.store.keys[0].clone();
        let snapshot = Host {
            label: "test".into(),
            address: "example.org".into(),
            port: 22,
            username: "user".into(),
            authentication: Some(Authentication::Key),
            key_label: "original".into(),
            ..Default::default()
        };
        ui.store.hosts.push(snapshot.clone());
        ui.store.save_to(&library).unwrap();
        ui.open_key(Some(original.clone()));
        let form = ui.form.as_mut().unwrap();
        assert_eq!(form.fields[1].value, original.path);
        form.fields[0] = Input::new("renamed".into());
        form.fields[1] = Input::new(new_path.to_string_lossy().into_owned());
        ui.save_form_at(&library).unwrap();
        let saved = HostStore::load_from(&library).unwrap();
        assert_eq!(saved.hosts[0].key_label, "renamed");
        let mut recent_or_workspace = snapshot;
        recent_or_workspace.resolve_identity(&saved).unwrap();
        assert_eq!(
            recent_or_workspace.identity_file,
            new_path.to_string_lossy()
        );
        // Old names cannot accidentally select a newly created, different key.
        ui.open_key(None);
        let form = ui.form.as_mut().unwrap();
        form.fields[0] = Input::new("original".into());
        form.fields[1] = Input::new(original.path.clone());
        assert!(ui.save_form_at(&library).is_err());
        ui.open_key(Some(original));
        assert!(ui.save_form_at(&library).is_err());
        assert!(ui.delete_key_at(&library).is_err());
        ui.open_key(Some(saved.keys[0].clone()));
        assert!(ui.delete_key_at(&library).is_err());
        let mut unlinked = saved;
        unlinked.hosts.clear();
        unlinked.save_to(&library).unwrap();
        ui.delete_key_at(&library).unwrap();
        assert!(HostStore::load_from(&library).unwrap().keys.is_empty());
        assert!(key_path.is_file() && new_path.is_file());
    }

    #[test]
    fn key_and_identity_delete_controls_clear_fields_and_footer() {
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        for key in [false, true] {
            if key {
                ui.open_key(Some(KeyFile::default()));
            } else {
                ui.open_identity(Some(Identity::default()));
            }
            let form = ui.form.as_mut().unwrap();
            for height in [400., 480., 600., 720., 900.] {
                let layout = DrawerLayout::new(1000., height);
                let rows = form.drawer_rows(&HostStore::default());
                for focus in 0..form.fields.len() {
                    form.focus = focus;
                    form.reveal_focus = true;
                    let visible = form.visible_drawer_rows(&rows, layout.body_height(form));
                    assert!(visible.contains(&focus));
                    let bottom = 148. + rows[visible].iter().map(FormRow::height).sum::<f32>();
                    assert!(bottom + 12. <= layout.delete_y());
                    assert!(layout.delete_y() + 30. + 12. <= height - 100.);
                }
            }
        }
        let mut tiles = vec![];
        let mut hits = vec![];
        for action in [Action::EditKey(0), Action::EditIdentity(0)] {
            button(
                &mut tiles, &mut hits, 0., 0., 200., 72., "", CARD, action, &None,
            );
            assert!(tiles.last().unwrap().icon.is_none());
        }
    }

    #[test]
    fn tab_children_keep_parent_hover_without_linking_other_controls() {
        let mut tiles = vec![];
        let mut hits = vec![];
        for (x, width, label, action) in [
            (0., 200., "SSH", Action::Tab(1)),
            (140., 28., "", Action::TabBroadcast(1)),
            (170., 24., "", Action::CloseTab(1)),
            (210., 200., "New Tab", Action::NewTab),
            (380., 24., "", Action::CloseNewTab),
            (420., 32., "", Action::AddTab),
        ] {
            button(
                &mut tiles, &mut hits, x, 8., width, 36., label, TOP, action, &None,
            );
        }
        for index in [1, 2] {
            assert!(tiles[0].hovered_by(Some(&hits[index])));
            assert!(tiles[index].hovered_by(Some(&hits[index])));
            assert!(!tiles[3].hovered_by(Some(&hits[index])));
        }
        assert!(tiles[3].hovered_by(Some(&hits[4])));
        assert!(!tiles[5].hovered_by(Some(&hits[4])));
        assert!(!tiles[3].hovered_by(Some(&hits[5])));
        assert_ne!(tiles[3].hover_key(), tiles[5].hover_key());
        // Press feedback and release activation are action-based: these must differ.
        assert_ne!(tiles[3].action, tiles[5].action);
        assert_eq!(hit_action(&hits, 440., 20.), Some(Action::AddTab));
        assert_eq!(hit_action(&hits, 240., 20.), Some(Action::NewTab));
        assert!(!tiles[1].hovered_by(Some(&hits[0])));
        assert!(!tiles[2].hovered_by(Some(&hits[0])));
        assert!(!tiles[0].hovered_by(None));
        // A matching action outside the tab (such as an open menu) isn't a child.
        let outside = Hit {
            x: 140.,
            y: 100.,
            w: 28.,
            h: 36.,
            action: Action::TabBroadcast(1),
        };
        assert!(!tiles[0].hovered_by(Some(&outside)));
    }

    #[test]
    fn group_cards_have_separate_body_and_menu_hits_and_picker_is_modal() {
        let mut store = HostStore::default();
        let id = store.add_group("Group", "").unwrap();
        let mut ui = TermviaiUi::with_store(store, String::new());
        let mut tiles = vec![];
        let mut hits = vec![];
        draw_host_library(
            &mut tiles, &mut hits, &mut ui, 24., 194., 460., 700., 2, &None,
        );
        for action in [Action::GroupMenu(id.clone()), Action::Group(id.clone())] {
            let h = hits.iter().find(|h| h.action == action).unwrap();
            assert_eq!(
                hit_action(&hits, h.x + h.w / 2., h.y + h.h / 2.),
                Some(action)
            );
        }
        assert!(!tiles.iter().any(|t| t.icon == Some(Icon::ChevronRight)));
        let body = tiles
            .iter()
            .find(|t| t.action == Some(Action::Group(id.clone())))
            .unwrap();
        let menu = hits
            .iter()
            .find(|h| h.action == Action::GroupMenu(id.clone()))
            .unwrap();
        assert!(body.hovered_by(Some(menu)));
        let outside = Hit {
            x: menu.x,
            y: 194.,
            w: menu.w,
            h: menu.h,
            action: menu.action.clone(),
        };
        assert!(!body.hovered_by(Some(&outside)));
        ui.hits = hits;
        ui.open_group_menu(&id, false).unwrap();
        assert_eq!(ui.menu_group().unwrap(), id);
        draw_group_actions(
            &mut tiles,
            &mut ui.hits,
            ui.group_menu.as_ref().unwrap(),
            720.,
            700.,
            &None,
        );
        let item = ui
            .hits
            .iter()
            .find(|h| h.action == Action::NewGroupHost)
            .unwrap();
        assert_eq!(
            hit_action(&ui.hits, item.x + 10., item.y + 10.),
            Some(Action::NewGroupHost)
        );
        assert!(!ui.hits.iter().any(|h| matches!(h.action, Action::Group(_))));

        let mut picker = HostPicker {
            target: id,
            candidates: (0..20)
                .map(|n| {
                    (
                        Host {
                            label: format!("Host {n}"),
                            address: "example.org".into(),
                            ..Default::default()
                        },
                        "Original".into(),
                    )
                })
                .collect(),
            selected: HashSet::new(),
            scroll: usize::MAX,
            focus: 19,
        };
        for (w, h) in [(720., 480.), (1280., 800.)] {
            let mut hits = vec![];
            let mut tiles = vec![];
            draw_host_picker(
                &mut tiles,
                &mut hits,
                &mut picker,
                &ui.store,
                w,
                h,
                "",
                &None,
            );
            assert!(hits.iter().any(|h| h.action == Action::PickHost(19)));
            assert!(!hits.iter().any(|h| h.action == Action::AcceptHostPicker));
            assert_eq!(hit_action(&hits, 1., 60.), Some(Action::CancelHostPicker));
            assert!(hits
                .iter()
                .all(|hit| hit.x >= 0. && hit.y >= 0. && hit.x + hit.w <= w && hit.y + hit.h <= h));
            picker.scroll = usize::MAX;
        }
    }

    #[test]
    fn all_hosts_add_opens_form_and_existing_host_picker_cannot_ungroup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let mut store = HostStore::default();
        let id = store.add_group("Original", "").unwrap();
        let host = Host {
            label: "Keep membership".into(),
            address: "example.org".into(),
            group_id: id,
            group: "Original".into(),
            ..Default::default()
        };
        store.hosts.push(host.clone());
        store.save_to(&path).unwrap();
        let before = std::fs::read(&path).unwrap();
        let mut ui = TermviaiUi::with_store(store, String::new());
        ui.open_group_menu("", true).unwrap();
        assert!(ui.form.as_ref().unwrap().is_host());
        assert!(ui.group_menu.is_none());
        assert!(ui.open_existing_hosts(String::new()).is_err());
        assert!(ui.host_picker.is_none());
        ui.host_picker = Some(HostPicker {
            target: String::new(),
            candidates: vec![(host, "Original".into())],
            selected: std::iter::once(0).collect(),
            scroll: 0,
            focus: 0,
        });
        assert!(ui.save_host_picker_at(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn host_picker_save_is_atomic_and_deleted_destination_is_not_recreated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let mut store = HostStore::default();
        let id = store.add_group("Target", "").unwrap();
        let host = Host {
            label: "one".into(),
            address: "example.org".into(),
            port: 22,
            ..Default::default()
        };
        store.hosts.push(host.clone());
        store.save_to(&path).unwrap();
        let mut ui = TermviaiUi::with_store(store, String::new());
        ui.host_picker = Some(HostPicker {
            target: id.clone(),
            candidates: vec![(host.clone(), String::new())],
            selected: std::iter::once(0).collect(),
            scroll: 0,
            focus: 0,
        });
        ui.save_host_picker_at(&path).unwrap();
        assert_eq!(ui.group, id);
        assert!(ui.host_picker.is_none());
        assert_eq!(HostStore::load_from(&path).unwrap().hosts[0].group_id, id);
        ui.host_picker = Some(HostPicker {
            target: id.clone(),
            candidates: vec![(host, String::new())],
            selected: std::iter::once(0).collect(),
            scroll: 0,
            focus: 0,
        });
        let before = std::fs::read(&path).unwrap();
        assert!(ui.save_host_picker_at(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let group = ui.store.group(&id).unwrap().clone();
        ui.delete_group_at(&group, &path).unwrap();
        assert!(ui.group.is_empty());
        assert_eq!(HostStore::load_from(&path).unwrap().hosts.len(), 1);
    }

    #[test]
    fn group_menu_new_host_preserves_location_and_saves_to_its_target() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let mut store = HostStore::default();
        let target = store.add_group("Target", "").unwrap();
        let other = store.add_group("Other", "").unwrap();
        store.save_to(&path).unwrap();
        let mut ui = TermviaiUi::with_store(store, String::new());
        let key = tempfile::NamedTempFile::new().unwrap();
        for origin in [String::new(), other] {
            ui.navigate_group(origin.clone());
            ui.query = Input::new("Target".into());
            ui.open_group_host(target.clone()).unwrap();
            assert_eq!(ui.group, origin);
            assert_eq!(ui.query.value, "Target");
            assert_eq!(ui.form.as_ref().unwrap().fields[6].value, "Target");
            ui.close_form();
            assert_eq!(ui.group, origin);
            ui.open_group_host(target.clone()).unwrap();
            let form = ui.form.as_mut().unwrap();
            form.set_auth_mode(Authentication::Key);
            form.fields[0] = Input::new(format!("Host {origin}"));
            form.fields[1] = Input::new("example.org".into());
            form.fields[7] = Input::new("root".into());
            form.fields[5] = Input::new(key.path().to_string_lossy().into_owned());
            ui.save_form_at(&path).unwrap();
            assert_eq!(ui.group, origin);
        }
        let saved = HostStore::load_from(&path).unwrap();
        assert_eq!(saved.hosts.len(), 2);
        assert!(saved.hosts.iter().all(|host| host.group_id == target));
    }

    #[test]
    fn new_host_does_not_recreate_a_deleted_destination_group() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let mut store = HostStore::default();
        let group = store.add_group("Target", "").unwrap();
        store.save_to(&path).unwrap();
        let mut ui = TermviaiUi::with_store(store, String::new());
        ui.navigate_group(group);
        ui.open_form(false, None);
        let key = tempfile::NamedTempFile::new().unwrap();
        let f = ui.form.as_mut().unwrap();
        f.set_auth_mode(Authentication::Key);
        f.fields[0] = Input::new("New Host".into());
        f.fields[1] = Input::new("example.org".into());
        f.fields[7] = Input::new("root".into());
        f.fields[5] = Input::new(key.path().to_string_lossy().into_owned());
        HostStore::default().save_to(&path).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(ui
            .save_form_at(&path)
            .unwrap_err()
            .to_string()
            .contains("destination group was deleted"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn group_delete_buttons_match_confirmation_hit_testing_during_animation() {
        let prompt = super::super::termviai_confirm::ClosePrompt::group_test_prompt();
        for progress in [0.25, 1.] {
            let mut tiles = vec![];
            let mut hits = vec![];
            draw_group_delete(
                &mut tiles, &mut hits, &prompt, 720., 480., progress, false, &None,
            );
            let layout = CloseDialogLayout::group_delete(720., 480., progress);
            for (rect, action) in [
                (layout.cancel, Action::ConfirmCancel),
                (layout.accept, Action::ConfirmAccept),
            ] {
                assert_eq!(
                    hit_action(&hits, rect.x + rect.w / 2., rect.y + rect.h / 2.),
                    Some(action.clone())
                );
                let button = tiles
                    .iter()
                    .find(|t| t.action == Some(action.clone()) && !t.text.is_empty())
                    .unwrap();
                assert_eq!(button.bg, FIELD);
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn new_group_persists_at_captured_parent_and_new_host_inherits_location() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let mut store = HostStore::default();
        let parent = store.add_group("PortForwarding", "").unwrap();
        store.save_to(&path).unwrap();
        let mut ui = TermviaiUi::with_store(store, String::new());
        ui.navigate_group(parent.clone());
        ui.open_group();
        assert!(!ui.form.as_ref().unwrap().is_host());
        assert_eq!(ui.form.as_ref().unwrap().focusable_fields(), vec![0]);
        ui.form.as_mut().unwrap().fields[0] = Input::new("218".into());
        ui.save_form_at(&path).unwrap();
        let child = ui.store.child_groups(&parent)[0].id.clone();
        assert_eq!(ui.group, child);
        ui.navigate_group(parent.clone());
        ui.open_group();
        ui.form.as_mut().unwrap().fields[0] = Input::new("218".into());
        let before = std::fs::read(&path).unwrap();
        assert!(ui.save_form_at(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        ui.close_form();
        ui.navigate_group(child.clone());
        ui.open_form(false, None);
        assert_eq!(
            ui.form.as_ref().unwrap().fields[6].value,
            "PortForwarding / 218"
        );
        let key = tempfile::NamedTempFile::new().unwrap();
        let f = ui.form.as_mut().unwrap();
        f.set_auth_mode(Authentication::Key);
        f.fields[0] = Input::new("nested host".into());
        f.fields[1] = Input::new("example.org".into());
        f.fields[7] = Input::new("root".into());
        f.fields[5] = Input::new(key.path().to_string_lossy().into_owned());
        ui.save_form_at(&path).unwrap();
        assert_eq!(ui.group, child);
        let loaded = HostStore::load_from(&path).unwrap();
        assert_eq!(loaded.hosts[0].group_id, child);
        assert!(loaded.host_in_group(&loaded.hosts[0], &parent));
        let copy = ui.store.duplicate_host(&loaded.hosts[0]).unwrap();
        assert_eq!(copy.group_id, child);
        // The parent was removed in another window before a group form saves.
        ui.open_group();
        ui.form.as_mut().unwrap().fields[0] = Input::new("new".into());
        HostStore::default().save_to(&path).unwrap();
        assert!(ui.save_form_at(&path).is_err());
        assert!(HostStore::load_from(&path).unwrap().groups.is_empty());
    }

    #[test]
    fn group_navigation_scopes_search_and_all_library_rows_remain_reachable() {
        let mut store = HostStore::default();
        let parent = store.add_group("PortForwarding", "").unwrap();
        for n in 0..21 {
            let id = store.add_group(&format!("Group {n}"), &parent).unwrap();
            store.hosts.push(Host {
                label: format!("Host {n}"),
                address: "example.org".into(),
                port: 22,
                group_id: id,
                ..Default::default()
            });
        }
        store.hosts.push(Host {
            label: "outside".into(),
            ..Default::default()
        });
        let rows = host_library_rows(&store, &parent, "", 2);
        assert!(matches!(rows.last(), Some(HostLibraryRow::Hosts(_))));
        for height in [180., 240., 600.] {
            let mut seen = HashSet::new();
            for start in 0..rows.len() + 2 {
                let (visible, _) = host_library_visible(&rows, start, height);
                assert!(!visible.is_empty());
                assert!(
                    rows[visible.clone()]
                        .iter()
                        .map(HostLibraryRow::height)
                        .sum::<f32>()
                        <= height
                );
                seen.extend(visible);
            }
            assert_eq!(seen.len(), rows.len());
        }
        let filtered = host_library_rows(&store, &parent, "Host 20", 2);
        assert!(!filtered
            .iter()
            .any(|r| matches!(r, HostLibraryRow::Groups(_))));
        let matches: Vec<_> = filtered
            .iter()
            .filter_map(|r| {
                if let HostLibraryRow::Hosts(h) = r {
                    Some(h)
                } else {
                    None
                }
            })
            .flatten()
            .collect();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].0, 20); // Actions keep the original store index after filtering.
        assert!(host_library_rows(&store, &parent, "outside", 2)
            .iter()
            .any(|r| matches!(r, HostLibraryRow::Empty)));
        let mut ui = TermviaiUi::with_store(store, String::new());
        ui.query = Input::new("old query".into());
        ui.scroll = 19;
        ui.navigate_group(parent);
        assert!(ui.query.value.is_empty());
        assert_eq!(ui.scroll, 0);
    }

    #[test]
    fn group_breadcrumbs_and_create_card_have_bounded_independent_hit_targets() {
        let mut store = HostStore::default();
        let mut parent = String::new();
        for n in 0..12 {
            parent = store
                .add_group(&format!("Nested group {n}"), &parent)
                .unwrap();
        }
        let mut ui = TermviaiUi::with_store(store, String::new());
        ui.navigate_group(parent);
        for width in [452., 800.] {
            let mut tiles = vec![];
            let mut hits = vec![];
            draw_group_breadcrumbs(&mut tiles, &mut hits, &mut ui, 24., 194., width, &None);
            assert!(hits
                .iter()
                .any(|h| h.action == Action::Group(String::new())));
            assert!(hits.iter().any(|h| h.action == Action::PrevGroup));
            assert!(hits.iter().all(|h| h.x >= 0. && h.x + h.w <= width + 24.));
            assert!(tiles.iter().any(|t| t.text.contains("Nested group 11")));
        }
        ui.open_group();
        let f = ui.form.as_ref().unwrap();
        let mut tiles = vec![];
        let mut hits = vec![];
        draw_new_group(
            &mut tiles, &mut hits, f, &ui.store, 720., 480., "", true, 1., &None,
        );
        assert!(tiles
            .iter()
            .all(|t| t.x >= 0. && t.y >= 52. && t.x + t.w <= 720. && t.y + t.h <= 480.));
        assert_eq!(hit_action(&hits, 8., 100.), Some(Action::Cancel));
        let card = hits.iter().find(|h| h.action == Action::Drawer).unwrap();
        assert_eq!(
            hit_action(&hits, card.x + 2., card.y + 2.),
            Some(Action::Drawer)
        );
        let save = tiles
            .iter()
            .find(|t| t.action == Some(Action::Save))
            .unwrap();
        let cancel = tiles
            .iter()
            .find(|t| t.action == Some(Action::Cancel) && t.text == "Cancel")
            .unwrap();
        assert_eq!(save.bg, cancel.bg);
        assert!(save.y > 280.);
    }

    #[test]
    fn host_password_is_persistent_and_unchanged_save_preserves_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        ui.open_form(false, None);
        let f = ui.form.as_mut().unwrap();
        f.fields[1] = Input::new("example.invalid".into());
        f.fields[3] = Input::new("test-user".into());
        f.fields[4] = Input::new("synthetic-only password".into());
        ui.save_form_at(&path).unwrap();
        let first = ui.store.hosts[0].clone();
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = wezterm_ssh::credentials::delete(&self.0);
            }
        }
        let _cleanup = Cleanup(first.credential_id.clone());
        assert!(!first.credential_id.is_empty());
        assert!(first.session_credential.is_empty());
        assert_eq!(
            wezterm_ssh::credentials::load(first.credential_ref())
                .unwrap()
                .as_deref(),
            Some("synthetic-only password")
        );
        assert!(!std::fs::read_to_string(&path)
            .unwrap()
            .contains("synthetic-only password"));
        ui.open_form(false, Some(first.clone()));
        assert!(ui.form.as_ref().unwrap().has_saved_password());
        assert!(ui.form.as_ref().unwrap().fields[4].value.is_empty());
        ui.save_form_at(&path).unwrap();
        assert_eq!(ui.store.hosts[0].credential_id, first.credential_id);
        ui.open_form(false, Some(ui.store.hosts[0].clone()));
        ui.form.as_mut().unwrap().fields[4] = Input::new("replacement secret".into());
        ui.save_form_at(&path).unwrap();
        let _replacement = Cleanup(ui.store.hosts[0].credential_id.clone());
        assert!(wezterm_ssh::credentials::load(first.credential_ref())
            .unwrap()
            .is_none());
        assert_eq!(
            wezterm_ssh::credentials::load(ui.store.hosts[0].credential_ref())
                .unwrap()
                .as_deref(),
            Some("replacement secret")
        );
    }

    #[cfg(windows)]
    #[test]
    fn legacy_temporary_password_migrates_or_reports_expiry_without_losing_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let id = format!("session-{}", new_credential_id());
        wezterm_ssh::credentials::save(&id, "legacy test password", false).unwrap();
        let host = Host {
            address: "example.invalid".into(),
            port: 22,
            username: "test-user".into(),
            session_credential: id.clone(),
            ..Default::default()
        };
        let store = HostStore {
            hosts: vec![host.clone()],
            ..Default::default()
        };
        store.save_to(&path).unwrap();
        let mut ui = TermviaiUi::with_store(store, String::new());
        ui.open_form(false, Some(host.clone()));
        ui.save_form_at(&path).unwrap();
        let persistent = ui.store.hosts[0].credential_id.clone();
        assert!(!persistent.is_empty());
        assert!(ui.store.hosts[0].session_credential.is_empty());
        assert_eq!(
            wezterm_ssh::credentials::load(&persistent)
                .unwrap()
                .as_deref(),
            Some("legacy test password")
        );
        wezterm_ssh::credentials::delete(&persistent).unwrap();
        assert!(wezterm_ssh::credentials::load(&id).unwrap().is_none());
        ui.store.hosts[0] = host.clone();
        ui.store.save_to(&path).unwrap();
        let before = std::fs::read(&path).unwrap();
        ui.open_form(false, Some(host));
        assert!(ui
            .save_form_at(&path)
            .unwrap_err()
            .to_string()
            .contains("Enter it again"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    #[test]
    fn authentication_modes_keep_drafts_but_only_expose_active_fields() {
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        ui.open_form(false, None);
        let f = ui.form.as_mut().unwrap();
        assert_eq!(f.auth.mode, Authentication::Password);
        f.fields[3] = Input::new("password-user".into());
        f.fields[4] = Input::new("draft-password".into());
        f.fields[5] = Input::new("draft-key".into());
        f.fields[7] = Input::new("key-user".into());
        f.set_auth_mode(Authentication::Key);
        assert_eq!(f.password_index(), None);
        assert_eq!(f.focusable_fields(), vec![0, 1, 2, 7, 5, 6]);
        f.auth.keychain_key = true;
        assert!(!f.focusable_fields().contains(&5));
        f.set_auth_mode(Authentication::Identity);
        assert_eq!(f.focusable_fields(), vec![0, 1, 2, 6]);
        f.set_auth_mode(Authentication::Password);
        assert_eq!(f.fields[3].value, "password-user");
        assert_eq!(f.fields[4].value, "draft-password");
        assert_eq!(f.fields[7].value, "key-user");
        assert_eq!(f.fields[5].value, "draft-key");
    }

    #[test]
    fn exclusive_auth_layout_scrolls_and_picker_stays_within_drawer() {
        let store = HostStore {
            keys: (0..20)
                .map(|i| KeyFile {
                    label: format!("Key {i}"),
                    path: format!("key-{i}"),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let mut ui = TermviaiUi::with_store(store, String::new());
        ui.open_form(false, None);
        let f = ui.form.as_mut().unwrap();
        for mode in [
            Authentication::Password,
            Authentication::Key,
            Authentication::Identity,
        ] {
            f.set_auth_mode(mode);
            let rows = f.drawer_rows(&ui.store);
            for height in [480., 720., 1080.] {
                let layout = DrawerLayout::for_form(1280., height, true);
                let available = layout.footer + 32. - 148.;
                let mut seen = std::collections::HashSet::new();
                for start in 0..rows.len() + 2 {
                    f.first_row = start;
                    f.reveal_focus = false;
                    let visible = f.visible_drawer_rows(&rows, available);
                    assert!(!visible.is_empty());
                    assert!(
                        rows[visible.clone()]
                            .iter()
                            .map(FormRow::height)
                            .sum::<f32>()
                            <= available
                    );
                    seen.extend(visible);
                }
                assert_eq!(seen.len(), rows.len());
            }
            f.focus = 6;
            f.reveal_focus = true;
            f.first_row = 0;
            let range = f.visible_drawer_rows(&rows, 240.);
            assert!(rows[range].iter().any(|r| r.contains_field(6)));
        }
        f.set_auth_mode(Authentication::Key);
        f.auth.keychain_key = true;
        for y in [180., 360.] {
            let mut tiles = vec![];
            let mut hits = vec![];
            f.auth.picker_scroll = 19;
            draw_auth_picker(
                &mut tiles,
                &mut hits,
                (300., y, 392., 40.),
                420.,
                f,
                &ui.store,
                &None,
            );
            assert!(tiles.iter().all(|t| t.y >= 148. && t.y + t.h <= 420.));
            assert!(hits.iter().any(|h| h.action == Action::UseKey(19)));
        }
    }

    #[cfg(windows)]
    #[test]
    fn saving_keeps_all_authentication_drafts_and_selected_key_source() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let key = tempfile::NamedTempFile::new().unwrap();
        let store = HostStore {
            keys: vec![KeyFile {
                label: "Selected key".into(),
                path: key.path().to_string_lossy().into_owned(),
                ..Default::default()
            }],
            identities: vec![Identity {
                id: "test-identity-ref".into(),
                label: "Ops".into(),
                username: "deploy".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        store.save_to(&path).unwrap();
        let mut ui = TermviaiUi::with_store(store, String::new());
        ui.open_form(false, None);
        let f = ui.form.as_mut().unwrap();
        f.fields[1] = Input::new("example.invalid".into());
        f.fields[3] = Input::new("manual".into());
        f.fields[4] = Input::new("inactive-secret".into());
        f.fields[5] = Input::new("invalid-unused-path".into());
        f.fields[7] = Input::new("key-user".into());
        f.auth.selected_identity = "test-identity-ref".into();
        f.auth.selected_key = "Selected key".into();
        f.auth.keychain_key = true;
        f.set_auth_mode(Authentication::Key);
        ui.save_form_at(&path).unwrap();
        let host = ui.store.hosts[0].clone();
        assert_eq!(host.authentication, Some(Authentication::Key));
        assert_eq!(host.username, "manual");
        assert_eq!(host.key_username, "key-user");
        assert_eq!(host.identity_id, "test-identity-ref");
        assert!(!host.credential_ref().is_empty() && host.identity_file.is_empty());
        assert_eq!(
            wezterm_ssh::credentials::load(host.credential_ref())
                .unwrap()
                .as_deref(),
            Some("inactive-secret")
        );
        assert_eq!(host.key_label, "Selected key");
        ui.open_form(false, Some(host));
        let f = ui.form.as_mut().unwrap();
        f.set_auth_mode(Authentication::Identity);
        f.auth.selected_identity = "test-identity-ref".into();
        f.fields[4] = Input::new("another-inactive-secret".into());
        ui.save_form_at(&path).unwrap();
        let host = &ui.store.hosts[0];
        assert_eq!(host.authentication, Some(Authentication::Identity));
        assert!(
            host.username == "manual"
                && host.key_label == "Selected key"
                && host.identity_file.is_empty()
                && !host.credential_ref().is_empty()
        );
        assert_eq!(host.identity_id, "test-identity-ref");
        assert_eq!(
            wezterm_ssh::credentials::load(host.credential_ref())
                .unwrap()
                .as_deref(),
            Some("another-inactive-secret")
        );
        wezterm_ssh::credentials::delete(host.credential_ref()).unwrap();
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(!json.contains("inactive-secret") && !json.contains("invalid-unused-path"));
    }

    #[cfg(windows)]
    #[test]
    fn identity_edit_preserves_blank_password_and_host_uses_reference() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        ui.open_identity(None);
        let f = ui.form.as_mut().unwrap();
        f.fields[0] = Input::new("Test identity".into());
        f.fields[1] = Input::new("deploy".into());
        f.fields[2] = Input::new("synthetic identity secret".into());
        ui.save_form_at(&path).unwrap();
        let original = ui.store.identities[0].clone();
        struct Cleanup(String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = wezterm_ssh::credentials::delete(&self.0);
            }
        }
        let _cleanup = Cleanup(original.id.clone());
        ui.open_identity(Some(original.clone()));
        ui.form.as_mut().unwrap().fields[0] = Input::new("Renamed identity".into());
        ui.save_form_at(&path).unwrap();
        assert_eq!(
            wezterm_ssh::credentials::load(&original.id)
                .unwrap()
                .as_deref(),
            Some("synthetic identity secret")
        );
        ui.open_form(false, None);
        let f = ui.form.as_mut().unwrap();
        f.fields[1] = Input::new("example.invalid".into());
        f.auth.selected_identity = original.id.clone();
        f.set_auth_mode(Authentication::Identity);
        ui.save_form_at(&path).unwrap();
        assert!(ui.store.hosts[0].username.is_empty());
        assert_eq!(ui.store.hosts[0].identity_id, original.id);
        let json = std::fs::read_to_string(&path).unwrap();
        assert!(!json.contains("synthetic identity secret"));
        let saved = HostStore::load_from(&path).unwrap();
        assert!(saved.hosts[0].credential_ref().is_empty());
        let mut resolved = saved.hosts[0].clone();
        resolved.resolve_identity(&saved).unwrap();
        assert_eq!(resolved.credential_ref(), original.id);
        assert_eq!(resolved.username, "deploy");

        // Switching away from an identity must not delete its shared password.
        ui.open_form(false, Some(ui.store.hosts[0].clone()));
        let f = ui.form.as_mut().unwrap();
        f.set_auth_mode(Authentication::Password);
        f.fields[3] = Input::new("manual-user".into());
        f.fields[4] = Input::new("manual secret".into());
        ui.save_form_at(&path).unwrap();
        let host = &ui.store.hosts[0];
        let _manual_cleanup = Cleanup(host.credential_id.clone());
        assert_eq!(host.identity_id, original.id);
        assert!(host.key_label.is_empty());
        assert_eq!(host.username, "manual-user");
        assert_eq!(
            wezterm_ssh::credentials::load(host.credential_ref())
                .unwrap()
                .as_deref(),
            Some("manual secret")
        );
        assert_eq!(
            wezterm_ssh::credentials::load(&original.id)
                .unwrap()
                .as_deref(),
            Some("synthetic identity secret")
        );
    }

    #[test]
    fn password_fields_mask_unicode_and_identity_edit_never_prefills_secrets() {
        let paint = InputPaint {
            masked: true,
            input: Input::new("密碼ab".into()),
            focused: true,
        };
        assert_eq!(paint.rendered_value(), "••••");
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        ui.open_identity(Some(Identity {
            id: "opaque".into(),
            label: "Ops".into(),
            username: "root".into(),
            ..Default::default()
        }));
        let form = ui.form.as_ref().unwrap();
        assert_eq!(form.password_index(), Some(2));
        assert!(form.fields[2].value.is_empty());
        assert!(!form.auth.reveal);
        assert_eq!(form.fields[1].value, "root");
    }

    #[test]
    fn deleting_host_persists_only_the_confirmed_entry_and_rejects_stale_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hosts.json");
        let host = Host {
            label: "Original".into(),
            address: "example.org".into(),
            port: 22,
            credential_id: "shared-ref".into(),
            ..Default::default()
        };
        let mut store = HostStore {
            groups: vec![],
            hosts: vec![host.clone()],
            keys: vec![KeyFile {
                label: "key".into(),
                path: "key.pem".into(),
                ..Default::default()
            }],
            identities: vec![Identity {
                id: "identity".into(),
                label: "Ops".into(),
                username: "root".into(),
                ..Default::default()
            }],
        };
        let copy = store.duplicate_host(&host).unwrap();
        store.save_to(&path).unwrap();
        let mut ui = TermviaiUi::with_store(store, String::new());
        // Concurrent additions must survive; the captured entry can move index.
        let mut fresh = HostStore::load_from(&path).unwrap();
        fresh.hosts.reverse();
        fresh.hosts.push(Host {
            label: "New".into(),
            address: "new.example.org".into(),
            ..Default::default()
        });
        fresh.save_to(&path).unwrap();
        ui.delete_host_at(&host, &path).unwrap();
        let loaded = HostStore::load_from(&path).unwrap();
        assert_eq!(loaded.hosts.len(), 2);
        assert_eq!(loaded.hosts[0], copy);
        assert_eq!(loaded.hosts[1].label, "New");
        assert_eq!(loaded.keys.len(), 1);
        assert_eq!(loaded.identities.len(), 1);
        assert_eq!(loaded.hosts[0].credential_id, "shared-ref");
        let before = std::fs::read(&path).unwrap();
        assert!(ui.delete_host_at(&host, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let mut stale = copy.clone();
        stale.address = "changed.example.org".into();
        assert!(ui.delete_host_at(&stale, &path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::write(&path, "broken").unwrap();
        assert!(ui.delete_host_at(&copy, &path).is_err());
        assert_eq!(ui.store.hosts, loaded.hosts);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "broken");
    }

    #[test]
    fn host_actions_open_a_menu_below_the_button_without_editing() {
        let host = Host {
            label: "Production".into(),
            address: "192.0.2.1".into(),
            port: 22,
            ..Default::default()
        };
        let mut ui = TermviaiUi::with_store(
            HostStore {
                hosts: vec![host.clone()],
                ..Default::default()
            },
            String::new(),
        );
        ui.hits.push(Hit {
            x: 300.,
            y: 100.,
            w: 28.,
            h: 28.,
            action: Action::HostMenu(0),
        });
        ui.hover = Some(Action::HostMenu(0));
        ui.open_host_menu(0).unwrap();
        assert_eq!(ui.host_menu, Some((host, 300., 134.)));
        assert!(ui.form.is_none());
        assert!(ui.hover.is_none());
        assert!(ui.open_host_menu(1).is_err());
    }

    #[test]
    fn input_range_selection_copies_replaces_and_deletes_unicode() {
        let mut input = Input::new("ab开发cd".into());
        input.move_to(4, false);
        input.move_to(2, true);
        assert_eq!(input.selected_text().as_deref(), Some("开发"));
        input.insert("xy");
        assert_eq!(input.value, "abxycd");
        assert_eq!(input.cursor, 4);
        assert!(input.selection().is_none());
        input.move_to(2, false);
        input.move_to(4, true);
        input.delete(false);
        assert_eq!(input.value, "abcd");
        assert_eq!(input.cursor, 2);
        input.select_all();
        assert_eq!(input.selected_text().as_deref(), Some("abcd"));
        assert!(input.remove_selection());
        assert_eq!(input.value, "");
        input.insert("123213");
        assert_eq!(input.display(true, 20), "123213");
        assert!(!input.display(true, 20).contains('│'));
    }

    #[test]
    fn proportional_input_hit_testing_uses_glyph_midpoints() {
        let hit = InputHit {
            action: Action::Field(1),
            x: 100.,
            start: 2,
            positions: vec![0., 4., 14., 20.],
        };
        assert_eq!(hit.position(90.), 2);
        assert_eq!(hit.position(101.), 2);
        assert_eq!(hit.position(103.), 3);
        assert_eq!(hit.position(110.), 4);
        assert_eq!(hit.position(121.), 5);
    }

    #[test]
    fn measured_wrapping_preserves_words_and_uses_proportional_widths() {
        for dpi in [96, 120, 144] {
            let fonts = wezterm_font::FontConfiguration::new(
                Some(config::ConfigHandle::default_config()),
                dpi,
            )
            .unwrap();
            let scale = dpi as f32 / 96.;
            let font = fonts.ui_font(12, false).unwrap();
            let note = "Running tasks will be interrupted. Shared processes are ended once and affect all of their Dies.";
            for width in [240., 512.] {
                let lines = wrap_text(&font, note, width, scale).unwrap();
                assert_eq!(lines.join(" "), note);
                assert!(lines
                    .iter()
                    .any(|line| line.split_whitespace().any(|w| w == "once")));
                for line in &lines {
                    assert!(*text_positions(&font, line, scale).unwrap().last().unwrap() <= width);
                }
            }
            let wide = wrap_text(&font, &"W".repeat(100), 120., scale).unwrap();
            let narrow = wrap_text(&font, &"i".repeat(100), 120., scale).unwrap();
            assert!(wide.len() > narrow.len());
            assert_eq!(wide.concat(), "W".repeat(100));
            assert_eq!(
                wrap_text(&font, "first\n\nlast", 512., scale).unwrap(),
                vec!["first", "", "last"]
            );
        }
    }

    #[test]
    fn emergency_wrap_preserves_graphemes_and_long_commands() {
        use unicode_segmentation::UnicodeSegmentation;
        let fonts =
            wezterm_font::FontConfiguration::new(Some(config::ConfigHandle::default_config()), 96)
                .unwrap();
        let font = fonts.ui_font(13, false).unwrap();
        let cluster = "e\u{301}";
        let text = cluster.repeat(20);
        let lines = wrap_text(&font, &text, 15., 1.).unwrap();
        assert_eq!(lines.concat(), text);
        assert!(lines
            .iter()
            .all(|s| s.graphemes(true).all(|g| g == cluster)));
        let command = format!(
            "python /workspace/{} --tokens 800000",
            "long-path/".repeat(200)
        );
        let lines = wrap_text(&font, &command, 480., 1.).unwrap();
        assert_eq!(lines.concat().replace(' ', ""), command.replace(' ', ""));
        for line in lines {
            assert!(*text_positions(&font, &line, 1.).unwrap().last().unwrap() <= 480.);
        }
        assert_eq!(
            wrap_text(&font, "ABC", 0., 1.).unwrap(),
            vec!["A", "B", "C"]
        );
        assert!(wrap_text(&font, "", 480., 1.).unwrap().is_empty());
    }

    #[test]
    fn grouped_pane_header_places_remove_after_broadcast() {
        let grouped = pane_header_controls(100., 500., true, false);
        assert_eq!(grouped.broadcast_x, 534.);
        assert_eq!(grouped.remove_x, Some(566.));
        assert_eq!(grouped.label_right_inset, 72.);
        assert_eq!(grouped.remove_x.unwrap() - (grouped.broadcast_x + 28.), 4.);

        let single = pane_header_controls(100., 500., false, false);
        assert_eq!(single.broadcast_x, 566.);
        assert_eq!(single.remove_x, None);
        assert_eq!(single.label_right_inset, 40.);
        for width in [76., 100., 104., 240., 500.] {
            for grouped in [false, true] {
                let c = pane_header_controls(100., width, grouped, true);
                assert!(c.error_x.unwrap() >= 100.);
                assert!(c.error_x.unwrap() + 24. <= c.broadcast_x);
                assert!(c.broadcast_x + 28. <= 100. + width);
                if let Some(remove) = c.remove_x {
                    assert!(c.broadcast_x + 28. <= remove);
                }
            }
        }
    }
    #[test]
    fn close_dialog_shields_background_and_tracks_animated_card() {
        for (width, height) in [
            (240., 120.),
            (240., 180.),
            (320., 240.),
            (900., 600.),
            (1866., 1065.),
        ] {
            for progress in [0., 0.5, 1.] {
                let layout = CloseDialogLayout::new(width, height, progress);
                let r = layout.card;
                assert!(r.x >= 0. && r.y >= 0. && r.x + r.w <= width && r.y + r.h <= height);
                assert!(layout.cancel.x >= r.x && layout.accept.x + layout.accept.w <= r.x + r.w);
                assert!(layout.cancel.x + layout.cancel.w < layout.accept.x);
                let hits = layout.hits(width, height);
                assert_eq!(hit_action(&hits, 2., 2.), Some(Action::ConfirmDismiss));
                assert_eq!(
                    hit_action(&hits, r.x + 5., r.y + 5.),
                    Some(Action::ConfirmCard)
                );
                assert_eq!(
                    hit_action(&hits, layout.cancel.x + 4., layout.cancel.y + 4.),
                    Some(Action::ConfirmCancel)
                );
                assert_eq!(
                    hit_action(&hits, layout.accept.x + 4., layout.accept.y + 4.),
                    Some(Action::ConfirmAccept)
                );
            }
        }
    }

    #[test]
    fn held_confirmation_keys_only_execute_on_the_matching_release() {
        for (key, focus, expected) in [
            (KeyCode::Char('\r'), true, CloseKeyAction::Accept),
            (KeyCode::Char('\u{1b}'), false, CloseKeyAction::Cancel),
        ] {
            let mut latch = CloseKeyLatch::default();
            for _ in 0..8 {
                assert_eq!(latch.event(&key, Modifiers::NONE, true, focus), None);
                assert!(latch.pending.is_some());
            }
            assert_eq!(
                latch.event(&KeyCode::Char('x'), Modifiers::NONE, false, focus),
                None
            );
            assert!(latch.pending.is_some());
            assert_eq!(
                latch.event(&key, Modifiers::NONE, false, focus),
                Some(expected)
            );
            assert!(latch.pending.is_none());
            assert_eq!(latch.event(&key, Modifiers::NONE, false, focus), None);
        }
    }

    #[test]
    fn close_confirmation_requires_explicit_focus_for_destructive_enter() {
        assert_eq!(
            close_key_action(&KeyCode::Char('\r'), Modifiers::NONE, false),
            Some(CloseKeyAction::Cancel)
        );
        assert_eq!(
            close_key_action(&KeyCode::Char('\t'), Modifiers::NONE, false),
            Some(CloseKeyAction::Focus(true))
        );
        assert_eq!(
            close_key_action(&KeyCode::Char('\r'), Modifiers::NONE, true),
            Some(CloseKeyAction::Accept)
        );
        assert_eq!(
            close_key_action(&KeyCode::Char('\u{1b}'), Modifiers::NONE, true),
            Some(CloseKeyAction::Cancel)
        );
        for (key, mods) in [
            (KeyCode::Char('y'), Modifiers::NONE),
            (KeyCode::Char('s'), Modifiers::CTRL),
            (KeyCode::Char('\r'), Modifiers::CTRL),
            (KeyCode::Composed("确认".into()), Modifiers::NONE),
        ] {
            assert_eq!(close_key_action(&key, mods, true), None);
        }
    }

    #[test]
    fn tray_clusters_remain_separate_on_narrow_windows() {
        for content_left in [0., SIDEBAR_WIDTH] {
            for width in (320..=1920).step_by(5) {
                let width = width as f32;
                let layout = TrayLayout::new(width, content_left);
                assert!(layout.selection_x >= content_left);
                assert!(layout.selection_x + 128. <= width);
                assert!(layout.members_x + layout.members_width <= layout.selection_x);
                let members = TrayMembers::new(
                    &[72., 164., 88., 72., 120.],
                    layout.members_x,
                    layout.members_width,
                    20,
                );
                for (_, x, width) in &members.chips {
                    assert!(*width >= 68.);
                    assert!(*x >= layout.members_x);
                    assert!(*x + *width <= layout.members_x + layout.members_width);
                    if let Some(pager) = members.pager_x {
                        assert!(*x + *width < pager);
                    }
                }
                assert!(members.pager_x.is_none() || !members.chips.is_empty());
            }
        }
    }

    #[test]
    fn termviai_window_minimum_keeps_the_responsive_toolbar_usable() {
        let (width, height) = minimum_window_size();
        assert_eq!((width, height), (720, 480));
        for content_left in [0., SIDEBAR_WIDTH] {
            let layout = TrayLayout::new(width as f32, content_left);
            assert!(layout.members_width >= 68.);
            assert!(layout.members_x + layout.members_width < layout.selection_x);
        }
    }

    #[test]
    fn tray_member_paging_reaches_every_host_and_clamps_after_resize() {
        let widths = [72., 164., 88., 72., 120.];
        let mut seen = std::collections::HashSet::new();
        for requested in 0..20 {
            let members = TrayMembers::new(&widths, 430., 224., requested);
            seen.extend(members.chips.iter().map(|(index, _, _)| *index));
            assert_eq!(
                members.has_next,
                members.start + members.chips.len() < widths.len()
            );
        }
        assert_eq!(seen.len(), widths.len());
        let wider = TrayMembers::new(&widths, 430., 800., usize::MAX);
        assert_eq!(wider.start, 0);
        assert_eq!(wider.chips.len(), widths.len());
        assert!(wider.pager_x.is_none());
        let closed = TrayMembers::new(&widths[..1], 430., 224., usize::MAX);
        assert_eq!(closed.start, 0);
        assert_eq!(closed.chips.len(), 1);
        let long_single = TrayMembers::new(&[164.], 430., 136., usize::MAX);
        assert_eq!(long_single.chips, vec![(0, 430., 136.)]);
        assert!(long_single.pager_x.is_none());
        assert!(TrayMembers::new(&[], 430., 224., 4).chips.is_empty());
        assert!(TrayMembers::new(&widths, 430., 100., 4).pager_x.is_none());
    }

    #[test]
    fn tray_transition_shields_reserved_space_and_drawer_takes_priority() {
        for reserved in [76., 0.] {
            let mut hits = vec![];
            shield_tray(&mut hits, 1200., 720., reserved, SIDEBAR_WIDTH);
            for y in [645., 680., 719.] {
                assert_eq!(
                    hit_action(&hits, 900., y),
                    if reserved > 0. {
                        Some(Action::Drawer)
                    } else {
                        None
                    }
                );
            }
            let drawer = DrawerLayout::new(1200., 720.);
            drawer.capture_hits(&mut hits, 1200.);
            assert_eq!(hit_action(&hits, 750., 680.), Some(Action::Cancel));
            assert_eq!(hit_action(&hits, 900., 680.), Some(Action::Drawer));
        }
    }

    #[test]
    fn sidebar_toggle_preserves_page_and_animates_both_directions() {
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        ui.page = Page::Keys;
        let start = Instant::now();

        ui.toggle_sidebar(start);
        assert!(ui.page == Page::Keys);
        assert!(!ui.sidebar_expanded);
        assert!(ui.sidebar_motion.is_active(start));
        assert_eq!(ui.sidebar_width(start + Duration::from_millis(300)), 0.);

        let reopen = start + Duration::from_millis(300);
        ui.toggle_sidebar(reopen);
        assert!(ui.page == Page::Keys);
        assert!(ui.sidebar_expanded);
        assert!(ui.sidebar_motion.is_active(reopen));
        assert_eq!(
            ui.sidebar_width(reopen + Duration::from_millis(300)),
            SIDEBAR_WIDTH
        );
    }

    #[test]
    fn appearance_preview_reverts_on_close_and_all_settings_are_reachable() {
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        assert_eq!(ui.preview_theme(), None);
        ui.open_settings(13., 30);
        for theme in Theme::ALL {
            ui.form.as_mut().unwrap().auth.theme = Some(theme);
            assert_eq!(ui.preview_theme(), Some(theme));
        }
        let form = ui.form.as_mut().unwrap();
        let rows = form.drawer_rows(&HostStore::default());
        for height in [480., 600., 720., 1080.] {
            let layout = DrawerLayout::new(720., height);
            let mut seen = std::collections::HashSet::new();
            for first in 0..rows.len() {
                form.first_row = first;
                form.reveal_focus = false;
                let visible = form.visible_drawer_rows(&rows, layout.body_height(form));
                let used: f32 = rows[visible.clone()].iter().map(FormRow::height).sum();
                assert!(used <= layout.body_height(form));
                seen.extend(visible);
            }
            assert_eq!(seen.len(), rows.len());
        }
        ui.close_form();
        assert!(ui.closing_form.is_some());
        assert_eq!(ui.preview_theme(), None);
    }

    #[test]
    fn broadcast_starts_collapsed_and_reserves_only_the_status_strip() {
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        assert!(!ui.tray_expanded);
        assert_eq!(ui.broadcast_tray_height(), 0.);
        ui.page = Page::Terminal;
        assert_eq!(ui.broadcast_tray_height(), BROADCAST_STATUS_HEIGHT);
        ui.tray_motion = Tween::new(1.);
        assert_eq!(ui.broadcast_tray_height(), BROADCAST_STATUS_HEIGHT);
        ui.tray_grouped = true;
        assert_eq!(
            ui.broadcast_tray_height(),
            BROADCAST_STATUS_HEIGHT + BROADCAST_TRAY_HEIGHT
        );
        ui.page = Page::Hosts;
        assert_eq!(ui.broadcast_tray_height(), 0.);
    }

    #[test]
    fn settings_drawer_keeps_session_and_exposes_keepalive() {
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        ui.page = Page::Terminal;
        ui.open_settings(13.0, 30);
        assert!(ui.page == Page::Terminal);
        let form = ui.form.as_ref().unwrap();
        assert!(form.settings);
        assert_eq!(form.fields.len(), 2);
        assert_eq!(form.fields[1].value, "30");
        assert!(form.auth.confirm_close_tabs);
        assert!(form
            .drawer_rows(&ui.store)
            .contains(&FormRow::CloseConfirmation));
        assert!(ui.input().is_none());
        ui.form.as_mut().unwrap().auth.theme_focus = false;
        ui.input().unwrap().insert("16");
        assert_eq!(ui.form.as_ref().unwrap().fields[0].value, "16");
        ui.form.as_mut().unwrap().focus = 2;
        assert!(ui.input().is_none());
        let form = ui.form.as_mut().unwrap();
        form.reveal_focus = true;
        let rows = form.drawer_rows(&ui.store);
        let visible = form.visible_drawer_rows(&rows, 200.);
        assert!(rows[visible].contains(&FormRow::CloseConfirmation));
        form.focus = 3;
        form.reveal_focus = true;
        let visible = form.visible_drawer_rows(&rows, 200.);
        assert!(rows[visible].contains(&FormRow::BellSound));
        assert!(ui.input().is_none());
        ui.close_form();
        assert!(ui.input().is_none());
        assert!(ui.page == Page::Terminal);
    }

    #[test]
    fn rename_drawer_accepts_one_name_without_switching_the_terminal_page() {
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        ui.page = Page::Terminal;
        ui.open_rename(42, "209 + 212".into());
        assert!(ui.page == Page::Terminal);
        let form = ui.form.as_ref().unwrap();
        assert_eq!(form.rename_tab, Some(42));
        assert_eq!(form.fields.len(), 1);
        ui.input().unwrap().insert("Production");
        assert_eq!(ui.form.as_ref().unwrap().fields[0].value, "Production");
        ui.close_form();
        assert!(ui.input().is_none());
        assert!(ui.page == Page::Terminal);
    }

    #[test]
    fn closing_drawer_discards_input_target_and_can_be_reopened() {
        let mut ui = TermviaiUi::with_store(HostStore::default(), String::new());
        ui.open_form(false, None);
        ui.input().unwrap().insert("unsaved host");
        let generation = ui.generation;
        ui.close_form();
        assert!(ui.form.is_none());
        assert!(ui.closing_form.is_some());
        assert!(ui.input().is_none());
        assert!(ui.generation > generation);
        ui.open_form(true, None);
        assert!(ui.closing_form.is_none());
        assert!(ui.form.as_ref().unwrap().key);
        assert!(ui.input().unwrap().value.is_empty());
        ui.discard_form();
        assert!(ui.closing_form.is_none());
        assert_eq!(ui.drawer_motion.value(Instant::now()), 0.);
    }

    #[test]
    fn moving_drawer_hit_regions_follow_its_visible_edge() {
        for scale in [1., 1.25, 1.5, 2.] {
            let mut layout = DrawerLayout::new(1200., 720.);
            layout.x += layout.width * 0.5;
            let mut hits = vec![];
            layout.capture_hits(&mut hits, 1200.);
            let pointer = (950. * scale / scale, 300. * scale / scale);
            assert_eq!(
                hit_action(&hits, pointer.0, pointer.1),
                Some(Action::Cancel)
            );
            assert_eq!(hit_action(&hits, 1050., 300.), Some(Action::Drawer));
        }
    }

    #[test]
    fn drawer_dismissal_does_not_click_through() {
        let layout = DrawerLayout::new(1200., 720.);
        let mut hits = vec![
            Hit {
                x: 0.,
                y: 0.,
                w: 1200.,
                h: 52.,
                action: Action::Drag,
            },
            Hit {
                x: 1080.,
                y: 8.,
                w: 40.,
                h: 36.,
                action: Action::Minimize,
            },
            Hit {
                x: 250.,
                y: 210.,
                w: 240.,
                h: 100.,
                action: Action::Connect(0),
            },
        ];
        layout.capture_hits(&mut hits, 1200.);
        assert_eq!(hit_action(&hits, 300., 240.), Some(Action::Cancel));
        assert_eq!(hit_action(&hits, 120., 300.), Some(Action::Cancel));
        assert_eq!(hit_action(&hits, 799., 300.), Some(Action::Cancel));
        assert_eq!(hit_action(&hits, 800., 300.), Some(Action::Drawer));
        assert_eq!(hit_action(&hits, 900., 600.), Some(Action::Drawer));
        assert_eq!(hit_action(&hits, 100., 20.), Some(Action::Drag));
        assert_eq!(hit_action(&hits, 1090., 20.), Some(Action::Minimize));
        hits.push(Hit {
            x: 820.,
            y: 172.,
            w: 360.,
            h: 34.,
            action: Action::Field(0),
        });
        assert_eq!(hit_action(&hits, 850., 180.), Some(Action::Field(0)));
        // Once the drawer closes, a later click can reach the library again.
        let library = vec![Hit {
            x: 250.,
            y: 210.,
            w: 240.,
            h: 100.,
            action: Action::Connect(0),
        }];
        assert_eq!(hit_action(&library, 300., 240.), Some(Action::Connect(0)));
    }

    #[test]
    fn drawer_layout_and_keyboard_scrolling() {
        for scale in [1., 1.25, 1.5, 2.] {
            for (width, height) in [(320., 480.), (900., 600.), (1440., 900.)] {
                let layout = DrawerLayout::new(width * scale / scale, height * scale / scale);
                assert_eq!(layout.x + layout.width, width);
                assert!(layout.x >= 0. && layout.width <= 400.);
                assert!(148. + layout.rows as f32 * 70. <= layout.footer);
                assert!(layout.footer + 28. <= height - 88.);
            }
        }
        for key in [false, true] {
            let mut form = Form {
                fields: (0..if key { 2 } else { 6 })
                    .map(|_| Input::default())
                    .collect(),
                focus: 0,
                key,
                original: None,
                rename_tab: None,
                settings: false,
                first_row: 0,
                reveal_focus: true,
                new_group_parent: None,
                host_group_target: None,
                auth: AuthForm::default(),
            };
            let n = form.fields.len();
            assert_eq!(form.visible_rows(2), 0..2);
            form.focus = n - 1;
            form.reveal_focus = true;
            assert_eq!(form.visible_rows(2), n - 2..n);
            // Scroll explicitly without focus snapping the viewport back.
            form.first_row = 0;
            assert_eq!(form.visible_rows(2), 0..2);
            form.reveal_focus = true;
            assert!(form.visible_rows(2).contains(&form.focus));
            // Growing the window exposes all fields and clamps the old offset.
            assert_eq!(form.visible_rows(8), 0..n);
        }
    }

    #[test]
    fn palette_and_unicode_editing() {
        for c in [
            BG, SIDE, TOP, CARD, FIELD, INK, MUTED, ACCENT, SIGNAL_BG, SIGNAL_INK, "#ad4f60",
        ] {
            color(c);
        }
        let mut input = Input::new("开发host".into());
        input.cursor = 2;
        input.insert("服务器");
        assert_eq!(input.value, "开发服务器host");
        input.delete(true);
        assert_eq!(input.value, "开发服务host");
        input.select_all();
        input.insert("new\nname");
        assert_eq!(input.value, "newname");
        input.cursor = 0;
        input.delete(false);
        assert_eq!(input.value, "ewname");
    }
}

#[cfg(test)]
mod terminal_scrollbar_visual_tests {
    use super::*;
    use crate::termwindow::termviai_scrollbar::{Geometry, Visual};
    #[test]
    fn scrollbar_states_match_design_in_all_themes_and_stay_inside_each_pane() {
        for theme in Theme::ALL {
            for left in [0., 400.] {
                let g = Geometry::new(left, left + 300., 60., 240., 30, 100, 1000, 500.);
                let mut tiles = vec![];
                paint_terminal_scrollbars(
                    &mut tiles,
                    vec![Visual {
                        geometry: g,
                        opacity: 0.,
                        width: 4.,
                        emphasis: false,
                        label: None,
                    }],
                    theme,
                );
                assert!(tiles.is_empty());
                paint_terminal_scrollbars(
                    &mut tiles,
                    vec![Visual {
                        geometry: g,
                        opacity: 1.,
                        width: 4.,
                        emphasis: false,
                        label: None,
                    }],
                    theme,
                );
                assert_eq!(tiles.len(), 1);
                assert_eq!(tiles[0].w, 4.);
                assert_eq!(tiles[0].x, g.x + 6.);
                tiles.clear();
                paint_terminal_scrollbars(
                    &mut tiles,
                    vec![Visual {
                        geometry: g,
                        opacity: 1.,
                        width: 7.,
                        emphasis: true,
                        label: Some("History · 44%".into()),
                    }],
                    theme,
                );
                assert_eq!(tiles.len(), 3);
                assert_eq!(tiles[1].w, 7.);
                assert_eq!(tiles[1].x, g.x + 4.);
                assert!(tiles[0].opacity < 0.1);
                for t in &tiles {
                    assert!(t.action.is_none());
                    assert!(t.x >= left);
                    assert!(t.y >= g.y && t.y + t.h <= g.y + g.height);
                }
                let expected = match theme {
                    Theme::Ink => "#99a3b4",
                    Theme::Navy => "#9bb0c7",
                    Theme::Light => "#657083",
                };
                assert_eq!(tiles[1].bg, expected);
                assert_eq!(tiles[2].text_size, Some(11));
            }
        }
    }
}
