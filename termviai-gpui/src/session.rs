//! Native view adapter around the *existing* TermViAI terminal and SSH engines.
//! UI threads never perform socket reads, SSH authentication or PTY writes.
use crate::{
    authentication::{self, Candidate, Control, Phase},
    hosts::{Authentication, Host, HostStore},
    settings::LocalShell,
    terminal_notifications::{Filter as BroadcastFilter, Inbox},
    theme::Theme,
};
use anyhow::{Context, ensure};
use portable_pty::{Child, MasterPty, PtySize};
use std::{
    io::{Read, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use wezterm_term::{KeyCode, KeyModifiers, Terminal, TerminalConfiguration, TerminalSize};

#[derive(Debug)]
struct TermConfig {
    theme: Theme,
    remote: bool,
}
impl TerminalConfiguration for TermConfig {
    fn canonicalize_pasted_newlines(&self) -> wezterm_term::config::NewlineCanon {
        if self.remote {
            // SSH input uses one Return per logical newline, regardless of the
            // client OS. CRLF would submit twice when bracketed paste is off.
            wezterm_term::config::NewlineCanon::CarriageReturn
        } else {
            wezterm_term::config::NewlineCanon::default()
        }
    }
    fn color_palette(&self) -> wezterm_term::color::ColorPalette {
        self.theme.terminal_palette()
    }
    fn scrollback_size(&self) -> usize {
        10000
    }
    fn reflow_cursor_line(&self) -> bool {
        false
    }
}
#[derive(Clone)]
pub enum Input {
    Key(KeyCode, KeyModifiers),
    KeyUp(KeyCode, KeyModifiers),
    Text(String),
    Paste(String),
}

fn send_clipboard_paste(term: &mut Terminal, text: &str) -> anyhow::Result<()> {
    // Windows clipboard text commonly uses CRLF. Bracketed paste bypasses the
    // core's newline canonicalization, so CRLF would reach the shell as two
    // line breaks. Normalize here; the core still chooses the session-specific
    // convention for unbracketed paste and removes embedded paste delimiters.
    let text = wezterm_term::config::NewlineCanon::LineFeed.canonicalize(text);
    term.send_paste(&text)
}
enum Request {
    Input(Vec<u8>),
}
struct Writer(SyncSender<Request>);
impl Write for Writer {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.try_send(Request::Input(b.to_vec())).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "Terminal input queue is full or closed",
            )
        })?;
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
struct ChildCleanup(Box<dyn portable_pty::ChildKiller + Send + Sync>);
impl Drop for ChildCleanup {
    fn drop(&mut self) {
        let _ = self.0.kill();
    }
}
struct Alerts(Arc<AtomicU64>);
impl wezterm_term::AlertHandler for Alerts {
    fn alert(&mut self, alert: wezterm_term::Alert) {
        if matches!(alert, wezterm_term::Alert::Bell) {
            self.0.fetch_add(1, Ordering::Release);
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PaneStatus {
    Online,
    Connecting,
    Offline,
}

impl PaneStatus {
    fn from_state(connected: bool, ended: bool, phase: Phase) -> Self {
        if connected {
            Self::Online
        } else if ended || matches!(phase, Phase::Failed | Phase::Closed) {
            Self::Offline
        } else {
            Self::Connecting
        }
    }
}

pub struct State {
    pub term: Terminal,
    pub connected: bool,
    pub ended: bool,
    pub error: String,
    pub bytes: u64,
    pub notifications: Inbox,
    broadcast_filter: BroadcastFilter,
}
impl State {
    fn advance_output(&mut self, bytes: &[u8], now: Instant, remote: bool) -> bool {
        self.bytes += bytes.len() as u64;
        if !remote {
            self.term.advance_bytes(bytes);
            return !bytes.is_empty();
        }
        let output = self.broadcast_filter.feed(bytes, now);
        let changed = !output.terminal.is_empty() || !output.notices.is_empty();
        self.term.advance_bytes(&output.terminal);
        for notice in output.notices {
            self.notifications.push(notice);
        }
        changed
    }
    fn finish_output(&mut self) {
        self.term.advance_bytes(&self.broadcast_filter.finish());
    }
}
pub struct Session {
    pub id: usize,
    pub host: Option<Host>,
    pub state: Arc<Mutex<State>>,
    pub auth: Arc<Control>,
    pub route: Vec<Host>,
    pub revision: Arc<AtomicU64>,
    pub follow: AtomicU64,
    pub bells: Arc<AtomicU64>,
    pending_size: Arc<Mutex<Option<PtySize>>>,
    tx: SyncSender<Request>,
    cancel: Arc<AtomicBool>,
}
#[cfg(windows)]
fn find_powershell7(
    program_files: Option<std::ffi::OsString>,
    path: &std::ffi::OsStr,
) -> anyhow::Result<std::path::PathBuf> {
    let installed =
        program_files.map(|dir| std::path::PathBuf::from(dir).join(r"PowerShell\7\pwsh.exe"));
    let on_path = std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("pwsh.exe"));
    installed.into_iter().chain(on_path).find(|file| file.is_file())
        .context("PowerShell 7 was not found. Install it or choose another default local shell in Settings.")
}

#[cfg(windows)]
fn local_command(shell: LocalShell) -> anyhow::Result<portable_pty::CommandBuilder> {
    use std::{env, path::PathBuf};

    let system32 = || -> anyhow::Result<PathBuf> {
        Ok(
            PathBuf::from(env::var_os("SystemRoot").context("Missing Windows system directory")?)
                .join("System32"),
        )
    };
    let program = match shell {
        LocalShell::Cmd => system32()?.join("cmd.exe"),
        LocalShell::PowerShell5 => system32()?.join(r"WindowsPowerShell\v1.0\powershell.exe"),
        LocalShell::PowerShell7 => find_powershell7(
            env::var_os("ProgramFiles"),
            &env::var_os("PATH").unwrap_or_default(),
        )?,
    };
    let mut command = portable_pty::CommandBuilder::new(program);
    command.env("COLORTERM", "truecolor");
    command.arg(if shell == LocalShell::Cmd {
        "/Q"
    } else {
        "-NoLogo"
    });
    Ok(command)
}

#[cfg(not(windows))]
fn local_command(_: LocalShell) -> anyhow::Result<portable_pty::CommandBuilder> {
    let mut command = portable_pty::CommandBuilder::new("/bin/sh");
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    Ok(command)
}

impl Session {
    pub fn new(
        id: usize,
        host: Option<Host>,
        store: &HostStore,
        theme: Theme,
        keepalive: u64,
    ) -> Arc<Self> {
        Self::new_with_shell(id, host, store, theme, keepalive, LocalShell::default())
    }

    pub fn new_with_shell(
        id: usize,
        host: Option<Host>,
        store: &HostStore,
        theme: Theme,
        keepalive: u64,
        local_shell: LocalShell,
    ) -> Arc<Self> {
        let route = host
            .as_ref()
            .map(|h| {
                store.chain_hops(h).map(|hops| {
                    hops.into_iter()
                        .map(|(node, _)| node.clone())
                        .chain(std::iter::once(h.clone()))
                        .collect::<Vec<_>>()
                })
            })
            .transpose();
        let (nodes, plan) = match route {
            Ok(Some(nodes)) => {
                let plans = nodes
                    .iter()
                    .map(|h| authentication_plan(h, store, keepalive))
                    .collect();
                (nodes, Some(Ok(plans)))
            }
            Ok(None) => (Vec::new(), None),
            Err(err) => (host.iter().cloned().collect(), Some(Err(err))),
        };
        Self::start(id, host, theme, local_shell, nodes, plan)
    }
    fn start(
        id: usize,
        host: Option<Host>,
        theme: Theme,
        local_shell: LocalShell,
        route: Vec<Host>,
        plan: Option<anyhow::Result<Vec<Vec<Candidate>>>>,
    ) -> Arc<Self> {
        let (tx, rx) = mpsc::sync_channel(64);
        let bells = Arc::new(AtomicU64::new(0));
        let pending_size = Arc::new(Mutex::new(None));
        let mut term = Terminal::new(
            TerminalSize::default(),
            Arc::new(TermConfig {
                theme,
                remote: host.is_some(),
            }),
            "TermViAI",
            "GPUI-trial",
            Box::new(Writer(tx.clone())),
        );
        term.set_notification_handler(Box::new(Alerts(bells.clone())));
        term.set_input_capture_id(id);
        if host.is_none() {
            term.enable_conpty_quirks();
        }
        let s = Arc::new(Self {
            id,
            host: host.clone(),
            route,
            state: Arc::new(Mutex::new(State {
                term,
                connected: false,
                ended: false,
                error: String::new(),
                bytes: 0,
                notifications: Inbox::default(),
                broadcast_filter: BroadcastFilter::default(),
            })),
            auth: Control::new(),
            revision: Arc::new(AtomicU64::new(0)),
            follow: AtomicU64::new(0),
            tx,
            bells,
            pending_size: pending_size.clone(),
            cancel: Arc::new(AtomicBool::new(false)),
        });
        let weak = Arc::downgrade(&s);
        let control = s.auth.clone();
        let cancelled = s.cancel.clone();
        thread::spawn(move || {
            let mut diagnostics = wezterm_ssh::ConnectionDiagnostics::default();
            let mut end_reason = "worker_finished";
            let result = (|| -> anyhow::Result<()> {
                let (pty, mut child): (Box<dyn MasterPty + Send>, Box<dyn Child + Send + Sync>) =
                    if let Some(plan) = plan {
                        let plans = plan?;
                        let chained = plans.len() > 1;
                        let mut upstream = None;
                        for (index, candidates) in plans.into_iter().enumerate() {
                            loop {
                                control.begin_hop(index);
                                let result = authentication::connect_with(
                                    &control,
                                    candidates.clone(),
                                    |cfg| wezterm_ssh::Session::connect_via(cfg, upstream.as_ref()),
                                );
                                match result {
                                    Ok(session) => {
                                        upstream = Some(session);
                                        break;
                                    }
                                    Err(e) if chained && !cancelled.load(Ordering::Acquire) => {
                                        control.wait_for_hop_retry(format!("{e:#}"))?;
                                    }
                                    Err(e) => return Err(e),
                                }
                            }
                        }
                        let session = upstream.context("Empty SSH route")?;
                        diagnostics = session.diagnostics();
                        ensure!(!cancelled.load(Ordering::Acquire), "Connection closed");
                        let (pty, child) = smol::block_on(session.request_pty(
                            "xterm-256color",
                            PtySize::default(),
                            None,
                            Some([("COLORTERM".to_owned(), "truecolor".to_owned())].into()),
                        ))?;
                        (Box::new(pty), Box::new(child))
                    } else {
                        let pair = portable_pty::native_pty_system().openpty(PtySize::default())?;
                        let child = pair.slave.spawn_command(local_command(local_shell)?)?;
                        drop(pair.slave);
                        (pair.master, child)
                    };
                let _cleanup = ChildCleanup(child.clone_killer());
                let mut reader = pty.try_clone_reader()?;
                let mut writer = pty.take_writer()?;
                let size = if let Some(s) = weak.upgrade() {
                    let mut state = s.state.lock().unwrap();
                    state.connected = true;
                    state.term.get_size()
                } else {
                    return Ok(());
                };
                pty.resize(pty_size(size))?;
                control.update(Phase::Connected, String::new());
                diagnostics.terminal_started(id);
                let read_weak = weak.clone();
                let read_cancel = cancelled.clone();
                let read_diagnostics = diagnostics.clone();
                thread::spawn(move || {
                    let mut buf = [0; 16384];
                    loop {
                        match reader.read(&mut buf) {
                            Ok(0) => {
                                read_diagnostics.terminal_ended("reader_eof", None);
                                break;
                            }
                            Ok(n) => {
                                let Some(s) = read_weak.upgrade() else { break };
                                if read_cancel.load(Ordering::Acquire) {
                                    break;
                                }
                                let mut state = s.state.lock().unwrap();
                                state.advance_output(&buf[..n], Instant::now(), s.host.is_some());
                                s.revision.fetch_add(1, Ordering::Release);
                            }
                            Err(e) => {
                                read_diagnostics.terminal_ended(
                                    "reader_error",
                                    Some(&format!(
                                        "{e} (kind={:?}, os_error={:?})",
                                        e.kind(),
                                        e.raw_os_error()
                                    )),
                                );
                                if let Some(s) = read_weak.upgrade() {
                                    s.state.lock().unwrap().error = e.to_string();
                                }
                                break;
                            }
                        }
                    }
                    if let Some(s) = read_weak.upgrade() {
                        let mut st = s.state.lock().unwrap();
                        st.finish_output();
                        st.connected = false;
                        st.ended = true;
                        s.revision.fetch_add(1, Ordering::Release);
                    }
                });
                loop {
                    if cancelled.load(Ordering::Acquire) {
                        end_reason = "cancelled";
                        diagnostics.terminal_ended("cancel_requested", None);
                        let _ = child.kill();
                        break;
                    }
                    match rx.recv_timeout(Duration::from_millis(30)) {
                        Ok(Request::Input(b)) => {
                            writer.write_all(&b)?;
                            writer.flush()?;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            end_reason = "input_channel_closed";
                            let _ = child.kill();
                            break;
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    if let Some(s) = weak.upgrade() {
                        if s.state.lock().unwrap().advance_output(
                            &[],
                            Instant::now(),
                            s.host.is_some(),
                        ) {
                            s.revision.fetch_add(1, Ordering::Release);
                        }
                    }
                    if let Some(size) = pending_size.lock().unwrap().take() {
                        pty.resize(size)?;
                    }
                    if child.try_wait()?.is_some() {
                        diagnostics.terminal_ended("child_exit", None);
                        end_reason = "child_exit";
                        break;
                    }
                }
                drop(writer);
                drop(pty);
                Ok(())
            })();
            if let Err(e) = &result {
                diagnostics.terminal_ended("worker_error", Some(&format!("{e:#}")));
            } else if end_reason != "child_exit" {
                diagnostics.terminal_ended(end_reason, None);
            }
            if let Some(s) = weak.upgrade() {
                let mut state = s.state.lock().unwrap();
                state.connected = false;
                state.ended = true;
                if let Err(e) = result {
                    state.error = format!("{e:#}");
                    control.update(Phase::Failed, state.error.clone());
                }
                s.revision.fetch_add(1, Ordering::Release);
            }
        });
        s
    }
    pub fn status(&self) -> PaneStatus {
        let state = self.state.lock().unwrap();
        PaneStatus::from_state(state.connected, state.ended, self.auth.phase())
    }
    pub fn online(&self) -> bool {
        self.state.lock().unwrap().connected
    }
    pub fn encode(&self, input: Input) -> anyhow::Result<Vec<u8>> {
        let mut st = self.state.lock().unwrap();
        ensure!(st.connected, "This terminal is offline");
        wezterm_term::user_input::capture(self.id, || match input {
            Input::Key(k, m) => st.term.key_down(k, m),
            Input::KeyUp(k, m) => st.term.key_up(k, m),
            Input::Text(t) => {
                let mut chars = t.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => st.term.key_down(KeyCode::Char(c), KeyModifiers::NONE),
                    _ => st.term.send_raw_input(t.as_bytes()),
                }
            }
            Input::Paste(t) => send_clipboard_paste(&mut st.term, &t),
        })
    }
    pub fn send(&self, bytes: &[u8]) -> anyhow::Result<()> {
        if bytes.is_empty() {
            return Ok(());
        }
        ensure!(self.online(), "This terminal is offline");
        self.tx
            .try_send(Request::Input(bytes.to_vec()))
            .context("Terminal input queue full; input was not replayed")?;
        self.follow.fetch_add(1, Ordering::Release);
        Ok(())
    }
    pub fn resize(&self, rows: usize, cols: usize, width: usize, height: usize, dpi: u32) {
        let mut st = self.state.lock().unwrap();
        let size = TerminalSize {
            rows: rows.max(2),
            cols: cols.max(2),
            pixel_width: width,
            pixel_height: height,
            dpi,
        };
        if st.term.get_size() == size {
            return;
        }
        st.term.resize(size);
        if !st.ended {
            *self.pending_size.lock().unwrap() = Some(pty_size(size));
        }
        self.revision.fetch_add(1, Ordering::Release);
    }

    pub fn theme(&self, theme: Theme) {
        let mut st = self.state.lock().unwrap();
        st.term.set_config(Arc::new(TermConfig {
            theme,
            remote: self.host.is_some(),
        }));
        st.term.implicit_palette_reset_if_same_as_configured();
        self.revision.fetch_add(1, Ordering::Release);
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.auth.cancel();
    }
}
fn pty_size(s: TerminalSize) -> PtySize {
    PtySize {
        rows: s.rows.min(u16::MAX as usize) as u16,
        cols: s.cols.min(u16::MAX as usize) as u16,
        pixel_width: s.pixel_width.min(u16::MAX as usize) as u16,
        pixel_height: s.pixel_height.min(u16::MAX as usize) as u16,
    }
}

pub fn connection_config(host: &Host, keepalive: u64) -> anyhow::Result<wezterm_ssh::ConfigMap> {
    let mut cfg = wezterm_ssh::Config::new();
    cfg.add_default_config_files();
    let mut cfg = cfg.for_host(&host.address);
    cfg.insert(
        wezterm_ssh::known_hosts::CONFIG_KEY.into(),
        HostStore::known_hosts_path().to_string_lossy().into_owned(),
    );
    cfg.insert("hostname".into(), host.address.clone());
    cfg.insert("port".into(), host.port.to_string());
    if !host.username.is_empty() {
        cfg.insert("user".into(), host.username.clone());
    }
    cfg.insert("wezterm_ssh_backend".into(), "libssh".into());
    cfg.insert("serveraliveinterval".into(), keepalive.to_string());
    cfg.insert(
        "termviai_diagnostics_dir".into(),
        HostStore::path()
            .with_file_name("logs")
            .to_string_lossy()
            .into_owned(),
    );
    cfg.insert("connecttimeout".into(), "15".into());
    cfg.insert("termviai_auth_attempt".into(), "yes".into());
    if let Some(mode) = host.authentication {
        cfg.insert(
            "termviai_auth_mode".into(),
            match mode {
                Authentication::Password => "password",
                Authentication::Key => "key",
                Authentication::Identity => "identity",
            }
            .into(),
        );
    }
    if !host.identity_file.is_empty() {
        cfg.insert(
            if host.authentication == Some(Authentication::Key) {
                "termviai_identity_file"
            } else {
                "identityfile"
            }
            .into(),
            host.identity_file.clone(),
        );
    }
    if !host.credential_ref().is_empty() {
        cfg.insert("termviai_credential".into(), host.credential_ref().into());
    }
    host.configure_jump_host(&mut cfg)?;
    Ok(cfg)
}
pub fn candidate(label: String, host: anyhow::Result<Host>, keepalive: u64) -> Candidate {
    match host.and_then(|h| connection_config(&h, keepalive)) {
        Ok(config) => Candidate {
            label,
            config,
            error: None,
        },
        Err(e) => Candidate {
            label,
            config: Default::default(),
            error: Some(format!("{e:#}")),
        },
    }
}
pub fn authentication_plan(host: &Host, store: &HostStore, keepalive: u64) -> Vec<Candidate> {
    let attempts = host.terminal_authentication(store);
    if attempts.is_empty() && host.authentication.is_none() {
        return vec![candidate(
            "Default SSH authentication".into(),
            Ok(host.clone()),
            keepalive,
        )];
    }
    attempts
        .into_iter()
        .map(|(m, h)| candidate(format!("{m:?}"), h, keepalive))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_shell_advertises_truecolor() {
        let command = local_command(LocalShell::Cmd).unwrap();
        assert_eq!(
            command.get_env("COLORTERM"),
            Some(std::ffi::OsStr::new("truecolor"))
        );
        #[cfg(not(windows))]
        assert_eq!(
            command.get_env("TERM"),
            Some(std::ffi::OsStr::new("xterm-256color"))
        );
    }

    #[test]
    fn pane_status_tracks_startup_authentication_and_exit() {
        for phase in [
            Phase::Trying,
            Phase::Opening,
            Phase::Verify,
            Phase::Waiting,
            Phase::Challenge,
        ] {
            assert_eq!(
                PaneStatus::from_state(false, false, phase),
                PaneStatus::Connecting
            );
        }
        for phase in [Phase::Failed, Phase::Closed] {
            assert_eq!(
                PaneStatus::from_state(false, false, phase),
                PaneStatus::Offline
            );
        }
        assert_eq!(
            PaneStatus::from_state(true, false, Phase::Opening),
            PaneStatus::Online
        );
        assert_eq!(
            PaneStatus::from_state(false, true, Phase::Connected),
            PaneStatus::Offline
        );
    }

    fn output_state() -> State {
        State {
            term: Terminal::new(
                TerminalSize::default(),
                Arc::new(TermConfig {
                    theme: Theme::Ink,
                    remote: false,
                }),
                "TermViAI",
                "test",
                Box::new(Vec::new()),
            ),
            connected: true,
            ended: false,
            error: String::new(),
            bytes: 0,
            notifications: Inbox::default(),
            broadcast_filter: BroadcastFilter::default(),
        }
    }
    #[test]
    fn remote_broadcast_does_not_change_prompt_or_cursor_and_local_is_untouched() {
        let frame = format!(
            "\r{}\r\n{:<79}\x07\x07\r\n{}\r\nhello\r\n{}\r\n",
            " ".repeat(79),
            "Broadcast message from root@host (pts/12) (Tue Nov 10 16:35:48 2026):",
            " ".repeat(79),
            " ".repeat(79)
        );
        let now = Instant::now();
        let mut state = output_state();
        state.advance_output(b"prompt> ", now, true);
        let cursor = state.term.cursor_pos();
        state.advance_output(frame.as_bytes(), now, true);
        state.advance_output(&[], now + Duration::from_millis(300), true);
        assert_eq!(state.notifications.items.len(), 1);
        assert_eq!(state.term.cursor_pos().x, cursor.x);
        assert_eq!(state.term.cursor_pos().y, cursor.y);
        assert_eq!(state.bytes, frame.len() as u64 + 8);
        state.advance_output(b"next", now + Duration::from_millis(300), true);
        assert_eq!(state.term.cursor_pos().x, 12);
        let mut local = output_state();
        local.advance_output(frame.as_bytes(), now, false);
        assert!(local.notifications.items.is_empty());
        assert!(local.term.cursor_pos().y > 0);
    }
    #[test]
    fn remote_output_eof_flushes_an_unfinished_candidate() {
        let now = Instant::now();
        let mut state = output_state();
        let text = format!("\r{}\r\nBroadcast message from root@host", " ".repeat(79));
        state.advance_output(text.as_bytes(), now, true);
        state.finish_output();
        assert!(state.notifications.items.is_empty());
        let sc = state.term.screen();
        let rows = sc.lines_in_phys_range(0..sc.scrollback_rows());
        assert!(
            rows.iter()
                .any(|line| line.as_str().contains("Broadcast message from"))
        );
    }
    #[test]
    fn production_core_encodes_tab_and_shift_tab_for_shells() {
        let mut t = Terminal::new(
            TerminalSize::default(),
            Arc::new(TermConfig {
                theme: Theme::Ink,
                remote: false,
            }),
            "TermViAI",
            "test",
            Box::new(Vec::new()),
        );
        t.set_input_capture_id(9);
        let tab =
            wezterm_term::user_input::capture(9, || t.key_down(KeyCode::Tab, KeyModifiers::NONE))
                .unwrap();
        let backtab =
            wezterm_term::user_input::capture(9, || t.key_down(KeyCode::Tab, KeyModifiers::SHIFT))
                .unwrap();
        assert_eq!(tab, b"\t");
        assert_eq!(backtab, b"\x1b[Z");
    }
    #[test]
    fn production_core_keeps_wide_cells_and_bracketed_paste_encoding() {
        let mut t = Terminal::new(
            TerminalSize::default(),
            Arc::new(TermConfig {
                theme: Theme::Ink,
                remote: false,
            }),
            "TermViAI",
            "test",
            Box::new(Vec::new()),
        );
        t.set_input_capture_id(7);
        t.advance_bytes("A中文B\x1b[?2004h".as_bytes());
        assert_eq!(t.cursor_pos().x, 6);
        let bytes = wezterm_term::user_input::capture(7, || t.send_paste("中文\x1b[201~")).unwrap();
        assert_eq!(bytes, "\x1b[200~中文\x1b[201~".as_bytes());
    }
    #[test]
    fn clipboard_paste_normalizes_windows_newlines_without_removing_blank_lines() {
        let mut t = output_state().term;
        t.set_input_capture_id(1701);
        t.advance_bytes(b"\x1b[?2004h");
        let expected = "git apply \\\n  --exclude=python/pyproject.toml \\\n  --exclude=python/pyproject_npu.toml \\\n  patch.diff";
        for text in [
            expected.to_owned(),
            expected.replace('\n', "\r\n"),
            expected.replace('\n', "\r"),
        ] {
            let bytes =
                wezterm_term::user_input::capture(1701, || send_clipboard_paste(&mut t, &text))
                    .unwrap();
            assert_eq!(bytes, format!("\x1b[200~{expected}\x1b[201~").as_bytes());
        }
        let bytes = wezterm_term::user_input::capture(1701, || {
            send_clipboard_paste(&mut t, "中文\r\n\r\n  end\n\x1b[201~")
        })
        .unwrap();
        assert_eq!(bytes, "\x1b[200~中文\n\n  end\n\x1b[201~".as_bytes());
    }
    #[test]
    fn clipboard_paste_keeps_unbracketed_native_console_policy() {
        let mut t = output_state().term;
        t.set_input_capture_id(1702);
        let bytes = wezterm_term::user_input::capture(1702, || {
            send_clipboard_paste(&mut t, "one\r\n\r\ntwo\n")
        })
        .unwrap();
        assert_eq!(
            bytes,
            wezterm_term::config::NewlineCanon::default()
                .canonicalize("one\n\ntwo\n")
                .as_bytes()
        );
    }
    #[test]
    fn ssh_paste_uses_one_return_per_line_with_bracketed_mode_off() {
        let mut t = output_state().term;
        t.set_input_capture_id(1703);
        let text = "printf '%s\\n' \\\n  alpha \\\n  beta \\\n  gamma";
        for theme in [Theme::Ink, Theme::Navy, Theme::Light] {
            t.set_config(Arc::new(TermConfig {
                theme,
                remote: true,
            }));
            for mode in [false, true, false] {
                t.advance_bytes(if mode { b"\x1b[?2004h" } else { b"\x1b[?2004l" });
                for input in [text.to_owned(), text.replace('\n', "\r\n")] {
                    let bytes = wezterm_term::user_input::capture(1703, || {
                        send_clipboard_paste(&mut t, &input)
                    })
                    .unwrap();
                    let expected = if mode {
                        format!("\x1b[200~{text}\x1b[201~")
                    } else {
                        text.replace('\n', "\r")
                    };
                    assert_eq!(bytes, expected.as_bytes());
                }
            }
        }
    }
    fn screen_text(s: &Session) -> String {
        let st = s.state.lock().unwrap();
        let sc = st.term.screen();
        sc.lines_in_phys_range(0..sc.scrollback_rows())
            .iter()
            .map(|l| l.as_str().to_string())
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn wait_for(s: &Session, mut ready: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !ready() {
            assert!(
                std::time::Instant::now() < deadline,
                "Session timeout: {}",
                s.state.lock().unwrap().error
            );
            thread::sleep(Duration::from_millis(20));
        }
    }
    #[cfg(windows)]
    #[test]
    fn powershell7_lookup_supports_custom_install_paths_and_reports_missing_shell() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().as_os_str();
        assert!(
            find_powershell7(None, path)
                .unwrap_err()
                .to_string()
                .contains("PowerShell 7 was not found")
        );
        let executable = dir.path().join("pwsh.exe");
        std::fs::write(&executable, []).unwrap();
        assert_eq!(find_powershell7(None, path).unwrap(), executable);
    }

    #[cfg(windows)]
    #[test]
    fn selected_powershell_runs_the_expected_major_version() {
        for (shell, major) in [
            (LocalShell::PowerShell5, "5"),
            (LocalShell::PowerShell7, "7"),
        ] {
            let command = match local_command(shell) {
                Ok(command) => command,
                Err(error) if shell == LocalShell::PowerShell7 => {
                    assert!(error.to_string().contains("PowerShell 7 was not found"));
                    continue;
                }
                Err(error) => panic!("{error}"),
            };
            let argv = command.get_argv();
            let output = std::process::Command::new(&argv[0])
                .args(&argv[1..])
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    "$PSVersionTable.PSVersion.Major",
                ])
                .output()
                .unwrap();
            assert!(output.status.success());
            assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), major);
        }
    }

    #[test]
    fn local_pty_input_resize_broadcast_and_close() {
        let sessions: Vec<_> = (301..304)
            .map(|id| Session::new(id, None, &HostStore::default(), Theme::Ink, 30))
            .collect();
        for s in &sessions {
            wait_for(s, || s.online());
        }
        let mut broadcast = termviai_broadcast::BroadcastState::new(sessions.iter().map(|s| s.id));
        broadcast.set_enabled(true);
        let bytes = sessions[0]
            .encode(Input::Text("echo native-adapter-ok\r".into()))
            .unwrap();
        let report = termviai_broadcast::route_input(
            &broadcast,
            301,
            &bytes,
            |id| sessions.iter().find(|s| s.id == id).unwrap().online(),
            |id, bytes| sessions.iter().find(|s| s.id == id).unwrap().send(bytes),
        )
        .unwrap();
        assert_eq!(report.delivered.len(), 3);
        for s in &sessions {
            wait_for(s, || screen_text(s).contains("native-adapter-ok"));
            for cols in [100, 60, 120, 50, 80] {
                s.resize(24, cols, cols * 8, 480, 96);
            }
            assert_eq!(s.state.lock().unwrap().term.get_size().cols, 80);
            s.send(&[]).unwrap();
            assert_eq!(s.follow.load(Ordering::Acquire), 1);
            s.send(b"exit\r").unwrap();
            wait_for(s, || s.state.lock().unwrap().ended);
        }
    }
    fn fixture_candidate(logs: &std::path::Path) -> Candidate {
        let dir = std::env::var("TERMVIAI_AUTH_FIXTURE").unwrap();
        let mut config = wezterm_ssh::Config::new().for_host("127.0.0.1");
        for (k, v) in [
            ("hostname", "127.0.0.1".to_string()),
            ("port", "22371".into()),
            ("user", "key-user".into()),
            ("wezterm_ssh_backend", "libssh".into()),
            ("termviai_auth_attempt", "yes".into()),
            ("termviai_auth_mode", "key".into()),
            ("termviai_identity_file", format!("{dir}/good_key")),
            ("userknownhostsfile", format!("{dir}/known_hosts")),
            ("connecttimeout", "5".into()),
            ("termviai_no_ssh_config", "yes".into()),
            ("serveraliveinterval", "1".into()),
            ("termviai_diagnostics_dir", logs.display().to_string()),
        ] {
            config.insert(k.into(), v);
        }
        Candidate {
            label: "fixture".into(),
            config,
            error: None,
        }
    }

    fn fixture_session(id: usize, logs: &std::path::Path) -> Arc<Session> {
        let s = Session::start(
            id,
            Some(Host::default()),
            Theme::Ink,
            LocalShell::default(),
            vec![Host::default()],
            Some(Ok(vec![vec![fixture_candidate(logs)]])),
        );
        let mut revision = u64::MAX;
        wait_for(&s, || {
            let v = s.auth.view();
            if v.revision != revision {
                revision = v.revision;
                if matches!(v.phase, Phase::Verify) {
                    s.auth.send(authentication::Command::Trust(true)).unwrap();
                }
            }
            s.online()
        });
        wait_for(&s, || screen_text(&s).contains("fixture-ready"));
        s
    }

    fn diagnostic_records(logs: &std::path::Path) -> Vec<serde_json::Value> {
        std::fs::read_dir(logs)
            .unwrap()
            .flat_map(|entry| {
                std::fs::read_to_string(entry.unwrap().path())
                    .unwrap()
                    .split_inclusive('\n')
                    .filter(|line| line.ends_with('\n'))
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    #[test]
    #[ignore = "Requires the local synthetic SSH fixture and TERMVIAI_AUTH_FIXTURE"]
    fn ssh_pty_adapter_key_input_resize_and_close() {
        let logs = tempfile::tempdir().unwrap();
        let s = fixture_session(410, logs.path());
        s.resize(30, 90, 720, 600, 96);
        s.send(b"adapter-echo\r").unwrap();
        wait_for(&s, || screen_text(&s).contains("adapter-echo"));
        s.send(b"fixture-exit\r").unwrap();
        wait_for(&s, || s.state.lock().unwrap().ended);
        wait_for(&s, || {
            diagnostic_records(logs.path())
                .iter()
                .any(|r| r["event"] == "channel_exit")
        });
        assert!(
            diagnostic_records(logs.path())
                .iter()
                .any(|r| r["event"] == "terminal_ended")
        );
    }

    #[test]
    #[ignore = "Requires the local synthetic SSH fixture and TERMVIAI_AUTH_FIXTURE"]
    fn ssh_diagnostics_capture_idle_keepalive_and_abrupt_disconnect() {
        let logs = tempfile::tempdir().unwrap();
        let s = fixture_session(411, logs.path());
        // Do not send input: the idle transport must send a scheduled keepalive.
        wait_for(&s, || {
            diagnostic_records(logs.path()).iter().any(|r| {
                r["event"] == "keepalive_send"
                    && r["keepalive_send_successes"].as_u64().unwrap_or(0) > 0
            })
        });
        s.send(b"fixture-drop\r").unwrap();
        wait_for(&s, || s.state.lock().unwrap().ended);
        let records = diagnostic_records(logs.path());
        let end = records
            .iter()
            .find(|r| r["event"] == "terminal_ended")
            .unwrap();
        assert!(end["local_port"].as_u64().unwrap() > 0);
        assert_eq!(end["peer_port"], 22371);
        assert_eq!(end["terminal_session_id"], 411);
        assert_eq!(end["keepalive_mode"], "ssh_channel_open_reply");
        assert!(end["last_keepalive_success_at"].is_string());
        assert!(
            records
                .iter()
                .any(|r| r["event"] == "channel_read_closed" && r["detail"]["error"].is_string())
        );
        assert!(
            !serde_json::to_string(&records)
                .unwrap()
                .contains("fixture-drop")
        );
    }
    #[test]
    #[ignore = "Requires the local synthetic SSH fixture and TERMVIAI_AUTH_FIXTURE"]
    fn ssh_silent_peer_goes_offline_while_healthy_session_stays_online() {
        let logs = tempfile::tempdir().unwrap();
        let healthy = fixture_session(412, logs.path());
        let stalled = fixture_session(413, logs.path());
        stalled.send(b"fixture-silent\r").unwrap();
        wait_for(&stalled, || {
            screen_text(&stalled).contains("fixture-silent")
        });
        wait_for(&stalled, || stalled.status() == PaneStatus::Offline);
        assert!(diagnostic_records(logs.path()).iter().any(|r| {
            r["event"] == "transport_error"
                && r["detail"]["error"]
                    .as_str()
                    .is_some_and(|s| s.contains("liveness probe"))
        }));
        healthy.send(b"still-online\r").unwrap();
        wait_for(&healthy, || screen_text(&healthy).contains("still-online"));
        assert_eq!(healthy.status(), PaneStatus::Online);
    }

    #[test]
    #[ignore = "Requires the local synthetic SSH fixture and TERMVIAI_AUTH_FIXTURE"]
    fn ssh_second_hop_reports_refusal_then_retries_on_the_same_jump() {
        let logs = tempfile::tempdir().unwrap();
        let jump = fixture_candidate(logs.path());
        let mut target = jump.clone();
        target.config.insert("port".into(), "22372".into());
        let s = Session::start(
            414,
            Some(Host::default()),
            Theme::Ink,
            LocalShell::default(),
            vec![Host::default(), Host::default()],
            Some(Ok(vec![vec![jump], vec![target]])),
        );
        let trust = |v: &authentication::View| {
            if v.phase == Phase::Verify {
                s.auth.answer_host(v.revision, true).unwrap();
            }
        };
        wait_for(&s, || {
            let v = s.auth.view();
            trust(&v);
            v.retry_hop && v.phase == Phase::Failed
        });
        let v = s.auth.view();
        assert_eq!(v.hop, 1);
        assert!(
            v.error.contains("127.0.0.1:22372") && !v.error.contains("TryAgain"),
            "{}",
            v.error
        );
        assert!(v.logs.contains(&v.error));
        s.auth
            .respond(v.revision, authentication::Command::RetryHop)
            .unwrap();
        wait_for(&s, || {
            trust(&s.auth.view());
            s.online()
        });
        wait_for(&s, || screen_text(&s).contains("fixture-ready"));
    }

    #[test]
    fn stored_authentication_retains_priority() {
        let host = Host {
            address: "localhost".into(),
            port: 22,
            username: "u".into(),
            key_label: "missing".into(),
            identity_id: "missing".into(),
            credential_id: "ref".into(),
            ..Host::default()
        };
        let plan = authentication_plan(&host, &HostStore::default(), 30);
        assert_eq!(
            plan.iter().map(|p| p.label.as_str()).collect::<Vec<_>>(),
            vec!["Key", "Identity", "Password"]
        );
        assert!(plan[0].error.is_some());
        assert!(plan[1].error.is_some());
        assert_eq!(plan[2].config["termviai_credential"], "ref");
    }
}

/// Windows system bell is opt-in; it never runs on the SSH reader thread.
pub fn ring_bell() {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBeep(kind: u32) -> i32;
        }
        unsafe {
            MessageBeep(0);
        }
    }
}
