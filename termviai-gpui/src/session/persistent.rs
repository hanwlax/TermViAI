//! Protocol v1. Only the final authenticated transport may open a bridge.
use super::*;
use anyhow::{Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use portable_pty::ChildKiller;
use ring::{
    rand::{SecureRandom, SystemRandom},
    signature::{Ed25519KeyPair, KeyPair},
};
use std::{
    collections::HashMap,
    io,
    sync::{OnceLock, Weak},
};
use wezterm_ssh::{ExecResult, FileDescriptor, Session as Ssh, VerifiedPeer};

const FRAME: usize = 16384;
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
const OPEN_TIMEOUT: Duration = Duration::from_secs(8);
const TTL: Duration = Duration::from_secs(10);
const PURPOSE: &[u8] = b"TermViAI/device/v1\0";
const PROBE: &str = r#"if [ -x "$HOME/.termviai/bin/termviai-server" ]; then exec "$HOME/.termviai/bin/termviai-server" --version; else exec termviai-server --version; fi"#;
const BRIDGE: &str = r#"if [ -x "$HOME/.termviai/bin/termviai-server" ]; then exec "$HOME/.termviai/bin/termviai-server" bridge; else exec termviai-server bridge; fi"#;

type Id = [u8; 16];

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(remote = "VerifiedPeer")]
struct PeerRecord {
    hostname: String,
    port: u16,
    user: String,
    digest: [u8; 32],
}

fn live_offset() -> u64 {
    u64::MAX
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Ticket {
    #[serde(with = "PeerRecord")]
    pub(crate) peer: VerifiedPeer,
    id: Id,
    // A restarted parser cannot safely resume in the middle of an escape sequence.
    #[serde(skip, default = "live_offset")]
    offset: u64,
}
impl Ticket {
    pub fn for_restart(&self) -> Self {
        Self {
            offset: live_offset(),
            ..self.clone()
        }
    }

    pub fn binding(&self) -> (&VerifiedPeer, Id) {
        (&self.peer, self.id)
    }

    pub fn matches_host(&self, host: &Host) -> bool {
        self.peer.hostname.eq_ignore_ascii_case(&host.address) && self.peer.port == host.port
    }

    pub fn short_id(&self) -> String {
        self.id[..4].iter().map(|b| format!("{b:02x}")).collect()
    }
}

#[derive(Clone, Default)]
pub enum Intent {
    #[default]
    Auto,
    Plain,
    Resume(Ticket, bool),
    /// Restore a slot without starting a replacement SSH or local shell.
    Offline(Option<Ticket>, &'static str),
}

#[derive(Default)]
pub struct Link {
    #[cfg(feature = "ux-audit")]
    preview: AtomicBool,
    ticket: Mutex<Option<Ticket>>,
    creation_cancelled: AtomicBool,
    transport: Mutex<Option<Ssh>>,
    list: Mutex<Option<Result<Vec<(Ticket, bool)>, String>>>,
    loading: AtomicBool,
    pub changed: AtomicBool,
    pub expired: AtomicBool,
    pub busy: AtomicBool,
    pub allow_plain: AtomicBool,
}
impl Link {
    #[cfg(feature = "ux-audit")]
    pub fn fixture(&self, active: bool) {
        self.preview.store(active, Ordering::Relaxed);
        let ticket = |i| Ticket {
            peer: VerifiedPeer {
                user: "ops".into(),
                hostname: "10.24.8.12".into(),
                port: 22,
                digest: [0; 32],
            },
            id: [i; 16],
            offset: 0,
        };
        *self.ticket.lock().unwrap() = active.then(|| ticket(1));
        *self.list.lock().unwrap() = active.then(|| {
            Ok(vec![
                (ticket(1), true),
                (ticket(2), false),
                (ticket(3), false),
            ])
        });
    }

    pub fn ticket(&self) -> Option<Ticket> {
        self.ticket.lock().unwrap().clone()
    }
    pub fn prevent_creation(&self) -> bool {
        let ticket = self.ticket.lock().unwrap();
        if ticket.is_some() {
            return false;
        }
        self.creation_cancelled.store(true, Ordering::Release);
        true
    }
    fn publish_create(&self, ticket: Ticket) -> Result<()> {
        let mut slot = self.ticket.lock().unwrap();
        ensure!(
            !self.creation_cancelled.load(Ordering::Acquire),
            "Connection closed"
        );
        *slot = Some(ticket);
        Ok(())
    }
    pub fn available(&self) -> bool {
        #[cfg(feature = "ux-audit")]
        if self.preview.load(Ordering::Relaxed) {
            return true;
        }
        self.transport.lock().unwrap().is_some()
    }
    pub fn items(&self) -> Option<Result<Vec<(Ticket, bool)>, String>> {
        self.list.lock().unwrap().clone()
    }
    pub fn refresh(self: &Arc<Self>) {
        let Some(ssh) = self.transport.lock().unwrap().clone() else {
            return;
        };
        if self.loading.swap(true, Ordering::AcqRel) {
            return;
        }
        *self.list.lock().unwrap() = None;
        let link = self.clone();
        thread::spawn(move || {
            let result = list(&ssh).map_err(|e| format!("{e:#}"));
            *link.list.lock().unwrap() = Some(result);
            link.loading.store(false, Ordering::Release);
            link.changed.store(true, Ordering::Release);
        });
    }
    pub(super) fn reset_transport(&self) {
        self.transport.lock().unwrap().take();
    }
    pub(super) fn for_intent(intent: &Intent) -> Self {
        let link = Self::default();
        if let Intent::Resume(ticket, _) | Intent::Offline(Some(ticket), _) = intent {
            *link.ticket.lock().unwrap() = Some(ticket.clone());
        }
        link
    }
}

fn random_id() -> Result<Id> {
    let mut id = [0; 16];
    SystemRandom::new()
        .fill(&mut id)
        .map_err(|_| anyhow::anyhow!("Device randomness unavailable"))?;
    id[6] = (id[6] & 15) | 0x40;
    id[8] = (id[8] & 63) | 0x80;
    Ok(id)
}

struct Device {
    id: Id,
    key: Ed25519KeyPair,
}
#[cfg(not(windows))]
static DEVELOPMENT_KEY: OnceLock<String> = OnceLock::new();

#[cfg(all(test, unix))]
pub(super) fn fixture_identity(path: &std::path::Path) {
    let value = if path.exists() {
        std::fs::read_to_string(path).unwrap()
    } else {
        let value = Device::generate().unwrap();
        std::fs::write(path, &value).unwrap();
        value
    };
    assert!(DEVELOPMENT_KEY.set(value).is_ok());
}

impl Device {
    fn generate() -> Result<String> {
        let key = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| anyhow::anyhow!("Device key generation failed"))?;
        Ok(STANDARD.encode([&random_id()?[..], key.as_ref()].concat()))
    }
    fn decode(value: &str) -> Result<Self> {
        let raw = STANDARD
            .decode(value)
            .context("Invalid device credential")?;
        ensure!(raw.len() > 16, "Invalid device credential");
        let key = Ed25519KeyPair::from_pkcs8(&raw[16..])
            .map_err(|_| anyhow::anyhow!("Invalid device key"))?;
        Ok(Self {
            id: raw[..16].try_into()?,
            key,
        })
    }
    fn load(create: bool) -> Result<Self> {
        let generate = || {
            ensure!(create, "Original device credential unavailable");
            Self::generate()
        };
        #[cfg(windows)]
        let value = wezterm_ssh::credentials::device_identity(generate)?;
        // Non-Windows clients are used only for local development and tests.
        #[cfg(not(windows))]
        let value = {
            if DEVELOPMENT_KEY.get().is_none() {
                let _ = DEVELOPMENT_KEY.set(generate()?);
            }
            DEVELOPMENT_KEY.get().unwrap().clone()
        };
        Self::decode(&value)
    }
    fn proof(&self, hello: &[u8]) -> Result<Vec<u8>> {
        ensure!(
            hello.len() == 34 && hello.starts_with(b"H\x01"),
            "Incompatible terminal bridge"
        );
        let signature = self.key.sign(&[PURPOSE, &hello[2..], &self.id].concat());
        Ok([
            &self.id[..],
            self.key.public_key().as_ref(),
            signature.as_ref(),
        ]
        .concat())
    }
}

fn exec(ssh: &Ssh, command: &str, limit: Duration) -> Result<ExecResult> {
    smol::block_on(smol::future::or(ssh.exec(command, None), async {
        smol::Timer::after(limit).await;
        bail!("SSH exec timed out")
    }))
}

fn bounded<T>(until: Instant, mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    loop {
        if Instant::now() >= until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match op() {
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5))
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}
struct Timed<'a>(&'a mut FileDescriptor, Instant);
impl Read for Timed<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        bounded(self.1, || self.0.read(buf))
    }
}
impl Write for Timed<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        bounded(self.1, || self.0.write(buf))
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn compatible(out: &[u8]) -> bool {
    let Ok(s) = std::str::from_utf8(out) else {
        return false;
    };
    let parts: Vec<_> = s.split_ascii_whitespace().collect();
    matches!(parts.as_slice(), ["termviai-server", _, "protocol", "1"])
}
fn probe(ssh: &Ssh) -> Result<bool> {
    let until = Instant::now() + PROBE_TIMEOUT;
    let mut channel = exec(ssh, PROBE, PROBE_TIMEOUT)?;
    channel.stdout.set_non_blocking(true)?;
    let mut bytes = vec![];
    let result = Timed(&mut channel.stdout, until)
        .take(256)
        .read_to_end(&mut bytes);
    if result.is_err() || bytes.len() == 256 {
        let _ = channel.child.kill();
    }
    result?;
    Ok(bytes.len() < 256 && compatible(&bytes))
}

type Cached = Arc<Mutex<Option<(Instant, bool)>>>;
fn cached(peer: &VerifiedPeer, check: impl FnOnce() -> bool) -> bool {
    static CACHE: OnceLock<Mutex<HashMap<VerifiedPeer, Cached>>> = OnceLock::new();
    let entry = {
        let mut cache = CACHE.get_or_init(Default::default).lock().unwrap();
        if cache.len() >= 128 {
            cache.retain(|_, v| Arc::strong_count(v) > 1);
        }
        cache.entry(peer.clone()).or_default().clone()
    };
    let mut value = entry.lock().unwrap();
    if let Some((at, supported)) = *value
        && at.elapsed() < TTL
    {
        return supported;
    }
    let supported = check();
    *value = Some((Instant::now(), supported));
    supported
}

fn packet(code: u8, data: &[u8]) -> Result<Vec<u8>> {
    ensure!(data.len() < FRAME, "Terminal frame too large");
    let mut out = Vec::with_capacity(data.len() + 5);
    out.extend_from_slice(&((data.len() + 1) as u32).to_be_bytes());
    out.push(code);
    out.extend_from_slice(data);
    Ok(out)
}
fn read_frame(mut input: impl Read) -> Result<Vec<u8>> {
    let mut header = [0; 4];
    input.read_exact(&mut header)?;
    let n = u32::from_be_bytes(header) as usize;
    ensure!((1..=FRAME).contains(&n), "Invalid terminal frame length");
    let mut data = vec![0; n];
    input.read_exact(&mut data)?;
    Ok(data)
}
fn number(raw: &[u8]) -> Result<u64> {
    Ok(u64::from_be_bytes(raw.try_into()?))
}
fn dims(size: PtySize) -> [u8; 4] {
    let [a, b] = size.rows.max(1).to_be_bytes();
    let [c, d] = size.cols.max(1).to_be_bytes();
    [a, b, c, d]
}
fn send(fd: &mut FileDescriptor, code: u8, bytes: &[u8]) -> Result<()> {
    Timed(fd, Instant::now() + OPEN_TIMEOUT).write_all(&packet(code, bytes)?)?;
    Ok(())
}
fn request(channel: &mut ExecResult, code: u8, data: &[u8], until: Instant) -> Result<Vec<u8>> {
    Timed(&mut channel.stdin, until).write_all(&packet(code, data)?)?;
    read_frame(Timed(&mut channel.stdout, until))
}
fn bridge(ssh: &Ssh, until: Instant) -> Result<(ExecResult, Vec<u8>)> {
    let mut channel = exec(ssh, BRIDGE, OPEN_TIMEOUT)?;
    channel.stdout.set_non_blocking(true)?;
    channel.stdin.set_non_blocking(true)?;
    let hello = read_frame(Timed(&mut channel.stdout, until)).inspect_err(|_| {
        let _ = channel.child.kill();
    })?;
    ensure!(
        hello.len() == 34 && hello.starts_with(b"H\x01"),
        "Incompatible terminal bridge"
    );
    Ok((channel, hello))
}
fn authenticate(
    channel: &mut ExecResult,
    hello: &[u8],
    until: Instant,
    create: bool,
) -> Result<()> {
    let proof = Device::load(create)?.proof(hello)?;
    ensure!(
        request(channel, b'A', &proof, until)? == b"KA",
        "Device authentication failed"
    );
    Ok(())
}
fn list(ssh: &Ssh) -> Result<Vec<(Ticket, bool)>> {
    let until = Instant::now() + OPEN_TIMEOUT;
    let (mut channel, hello) = bridge(ssh, until)?;
    authenticate(&mut channel, &hello, until, false)?;
    let result = request(&mut channel, b'L', &[], until)?;
    ensure!(
        result[0] == b'L' && (result.len() - 1) % 25 == 0,
        "Invalid session list"
    );
    let peer = ssh.verified_peer().context("Missing verified SSH peer")?;
    Ok(result[1..]
        .chunks_exact(25)
        .map(|row| {
            (
                Ticket {
                    peer: peer.clone(),
                    id: row[..16].try_into().unwrap(),
                    offset: u64::MAX,
                },
                row[16] != 0,
            )
        })
        .collect())
}

pub(super) struct Stream {
    channel: ExecResult,
    end: u64,
}
pub(super) fn open(
    ssh: &Ssh,
    link: &Link,
    intent: &Intent,
    size: PtySize,
    cancel: &AtomicBool,
) -> Result<Option<Stream>> {
    if matches!(intent, Intent::Plain) {
        return Ok(None);
    }
    let resume = matches!(intent, Intent::Resume(..));
    let Some(peer) = ssh.verified_peer() else {
        ensure!(!resume, "Original host identity unavailable");
        return Ok(None);
    };
    if let Intent::Resume(ticket, _) = intent {
        ensure!(
            &ticket.peer == peer,
            "SSH destination, account or host key changed. Original session preserved."
        );
    }
    if !cached(peer, || probe(ssh).unwrap_or(false)) {
        ensure!(
            !resume,
            "Persistent server unavailable. Original session preserved."
        );
        return Ok(None);
    }
    ensure!(!cancel.load(Ordering::Acquire), "Connection closed");
    let until = Instant::now() + OPEN_TIMEOUT;
    let (mut channel, hello) = match bridge(ssh, until) {
        Ok(result) => result,
        // A positive probe can become stale before the first bridge opens.
        // No device credential has been used or CREATE sent at this point.
        Err(_) if !resume => return Ok(None),
        Err(e) => return Err(e.context("Cannot open original terminal bridge")),
    };
    link.allow_plain.store(true, Ordering::Release);
    authenticate(&mut channel, &hello, until, !resume)?;
    ensure!(!cancel.load(Ordering::Acquire), "Connection closed");
    *link.transport.lock().unwrap() = Some(ssh.clone());
    let reply = match intent {
        Intent::Auto => {
            let ticket = Ticket {
                peer: peer.clone(),
                id: random_id()?,
                offset: 0,
            };
            // Any failure after writing CREATE is ambiguous. Keep the id and
            // reconnect with ATTACH only, even if the first reply is lost.
            link.publish_create(ticket.clone())?;
            request(
                &mut channel,
                b'C',
                &[&ticket.id[..], &dims(size)].concat(),
                until,
            )?
        }
        Intent::Resume(ticket, takeover) => {
            let data = [
                &ticket.id[..],
                &ticket.offset.to_be_bytes(),
                &[*takeover as u8],
            ]
            .concat();
            request(&mut channel, b'J', &data, until)?
        }
        Intent::Plain | Intent::Offline(..) => unreachable!(),
    };
    match reply.as_slice() {
        b"ELIMIT" if !resume => {
            link.ticket.lock().unwrap().take();
            return Ok(None);
        }
        b"EBUSY" => {
            link.busy.store(true, Ordering::Release);
            bail!("Session in use. Choose Take over to replace the old connection.")
        }
        b"ENOT_FOUND" => {
            link.expired.store(true, Ordering::Release);
            bail!("Original remote session no longer exists. Open a new terminal.")
        }
        [b'E', ..] if !resume => {
            link.ticket.lock().unwrap().take();
            bail!("Server refused to create a terminal")
        }
        [b'J', ..] if reply.len() == 25 => {
            channel.stdout.set_non_blocking(false)?;
            Ok(Some(Stream {
                channel,
                end: number(&reply[17..])?,
            }))
        }
        _ => bail!("Persistent terminal unavailable. No replacement shell opened."),
    }
}

fn online(s: &Session, state: &mut State) {
    state.term.replace_writer(Box::new(Writer(s.tx.clone())));
    state
        .term
        .set_notification_handler(Box::new(Alerts(s.bells.clone())));
    state.connected = true;
    s.auth.update(Phase::Connected, String::new());
    s.revision.fetch_add(1, Ordering::Release);
}

fn output(s: &Session, frame: &[u8], end: u64) -> Result<bool> {
    let mut st = s.state.lock().unwrap();
    if st.ended || s.cancel.load(Ordering::Acquire) {
        return Ok(false);
    }
    match frame {
        [b'O', data @ ..] if data.len() > 8 => {
            let pos = number(&data[..8])?;
            let bytes = &data[8..];
            let mut binding = s.remote.ticket.lock().unwrap();
            let ticket = binding.as_mut().context("Missing session binding")?;
            ensure!(pos == ticket.offset, "Unexpected terminal output position");
            // Parser replies and notifications are disabled until the exact
            // boundary between historical and live bytes, even inside a frame.
            let history = end.saturating_sub(pos).min(bytes.len() as u64) as usize;
            if history > 0 {
                st.term.advance_bytes(&bytes[..history]);
                st.bytes += history as u64;
            }
            ticket.offset = pos
                .checked_add(bytes.len() as u64)
                .context("Invalid terminal offset")?;
            if !st.connected && ticket.offset >= end {
                online(s, &mut st)
            }
            if history < bytes.len() {
                st.advance_output(&bytes[history..], Instant::now(), true);
            }
        }
        [b'G', data @ ..] => {
            let pos = number(data)?;
            s.remote
                .ticket
                .lock()
                .unwrap()
                .as_mut()
                .context("No session")?
                .offset = pos;
            // Drop any partial parser state. Never feed the retained ring
            // suffix into a new parser as though it began at a safe boundary.
            let mut fresh = Terminal::new(
                st.term.get_size(),
                st.term.get_config(),
                "TermViAI",
                "GPUI-trial",
                Box::new(io::sink()),
            );
            fresh.set_input_capture_id(s.id);
            st.term = fresh;
            st.broadcast_filter = Default::default();
            st.notifications.session_restored();
            *s.pending_size.lock().unwrap() = Some(pty_size(st.term.get_size()));
            online(s, &mut st);
            s.remote.changed.store(true, Ordering::Release);
        }
        b"KI" | b"KR" => return Ok(true),
        b"KT" => {
            s.remote.expired.store(true, Ordering::Release);
            s.remote.changed.store(true, Ordering::Release);
            return Ok(false);
        }
        [b'X', _, _, _, _, _, _, _, _] => {
            s.remote.expired.store(true, Ordering::Release);
            bail!("Remote session ended. Open a new terminal.")
        }
        b"EINPUT_FULL" => {
            st.error = "Remote input queue full. Input was not replayed.".into();
            s.remote.changed.store(true, Ordering::Release);
        }
        _ => bail!("Unexpected terminal bridge response"),
    }
    s.revision.fetch_add(1, Ordering::Release);
    Ok(true)
}

impl Stream {
    pub(super) fn run(
        mut self,
        weak: Weak<Session>,
        rx: mpsc::Receiver<Request>,
        cancel: Arc<AtomicBool>,
    ) -> Result<()> {
        let _cleanup = ChildCleanup(self.channel.child.clone_killer());
        let end = self.end;
        {
            let Some(s) = weak.upgrade() else {
                return Ok(());
            };
            let mut st = s.state.lock().unwrap();
            let current = s.remote.ticket().context("Missing session binding")?.offset;
            send(
                &mut self.channel.stdin,
                b'R',
                &dims(pty_size(st.term.get_size())),
            )?;
            if current == end {
                online(&s, &mut st)
            } else {
                st.term.replace_writer(Box::new(io::sink()));
                st.term
                    .set_notification_handler(Box::new(Alerts(Arc::default())));
            }
        }
        let (done, finished) = mpsc::sync_channel(1);
        let reader = weak.clone();
        let mut stdout = self.channel.stdout;
        thread::spawn(move || {
            let result = (|| -> Result<()> {
                loop {
                    let frame = read_frame(&mut stdout).context("Persistent SSH disconnected")?;
                    let Some(s) = reader.upgrade() else {
                        return Ok(());
                    };
                    if !output(&s, &frame, end)? {
                        return Ok(());
                    }
                }
            })();
            let _ = done.send(result);
        });
        while !cancel.load(Ordering::Acquire) {
            match finished.try_recv() {
                Ok(result) => return result,
                Err(mpsc::TryRecvError::Disconnected) => bail!("Terminal bridge stopped"),
                _ => {}
            }
            match rx.recv_timeout(Duration::from_millis(20)) {
                Ok(Request::Input(bytes)) => {
                    for part in bytes.chunks(FRAME - 1) {
                        if cancel.load(Ordering::Acquire) {
                            return Ok(());
                        }
                        send(&mut self.channel.stdin, b'I', part)?;
                    }
                }
                Ok(Request::Terminate) => {
                    send(&mut self.channel.stdin, b'T', &[])?;
                    // Once TERMINATE is sent, don't race its acknowledgement
                    // with another resize or buffered keystroke.
                    return finished
                        .recv_timeout(OPEN_TIMEOUT)
                        .context("Remote session end was not confirmed")?;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                _ => {}
            }
            let Some(s) = weak.upgrade() else { break };
            let resize = s.pending_size.lock().unwrap().take();
            if let Some(size) = resize {
                send(&mut self.channel.stdin, b'R', &dims(size))?;
            }
            let mut st = s.state.lock().unwrap();
            if st.connected && st.advance_output(&[], Instant::now(), true) {
                s.revision.fetch_add(1, Ordering::Release);
            }
        }
        // Closing the exec channel is a detach, never a TERMINATE.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{ED25519, UnparsedPublicKey};

    #[test]
    fn closing_a_connecting_pane_cannot_leave_an_untracked_create() {
        let ticket = Ticket {
            peer: VerifiedPeer {
                hostname: "fixture".into(),
                port: 22,
                user: "test".into(),
                digest: [1; 32],
            },
            id: [9; 16],
            offset: 0,
        };
        let before = Link::default();
        assert!(before.prevent_creation());
        assert!(before.publish_create(ticket.clone()).is_err());
        assert!(before.ticket().is_none());
        let after = Link::default();
        after.publish_create(ticket.clone()).unwrap();
        assert!(!after.prevent_creation());
        assert_eq!(after.ticket(), Some(ticket));
    }

    #[test]
    fn protocol_requires_an_exact_compatible_banner() {
        assert!(compatible(b"termviai-server 0.1.0 protocol 1\n"));
        for s in [
            "",
            "command not found",
            "other 0 protocol 1",
            "termviai-server 0 protocol 2",
            "termviai-server 0 protocol 1 trailing",
        ] {
            assert!(!compatible(s.as_bytes()));
        }
    }
    #[test]
    fn device_key_proves_possession_for_only_one_challenge() {
        let d = Device::decode(&Device::generate().unwrap()).unwrap();
        let mut hello = [0; 34];
        hello[..2].copy_from_slice(b"H\x01");
        let proof = d.proof(&hello).unwrap();
        let verifier = UnparsedPublicKey::new(&ED25519, &proof[16..48]);
        assert_eq!(proof.len(), 112);
        let signed = || [PURPOSE, &hello[2..], &proof[..16]].concat();
        assert!(verifier.verify(&signed(), &proof[48..]).is_ok());
        hello[2] = 1;
        assert!(
            verifier
                .verify(&[PURPOSE, &hello[2..], &proof[..16]].concat(), &proof[48..])
                .is_err()
        );
        hello[1] = 2;
        assert!(d.proof(&hello).is_err());
        assert!(Device::decode("invalid").is_err());
    }

    #[test]
    fn frame_bounds_and_position_encoding() {
        let out = packet(b'I', &vec![0; FRAME - 1]).unwrap();
        assert_eq!(read_frame(&out[..]).unwrap().len(), FRAME);
        assert!(packet(b'I', &vec![0; FRAME]).is_err());
        assert!(read_frame(&[0, 0, 0, 0][..]).is_err());
        assert!(read_frame(&[255; 4][..]).is_err());
        assert!(read_frame(&[0, 0, 0, 2, b'O'][..]).is_err());
        assert_eq!(number(&10000000000u64.to_be_bytes()).unwrap(), 10000000000);
    }

    #[test]
    fn one_probe_per_pinned_account_including_negative_results() {
        let peer = VerifiedPeer {
            hostname: "fixture".into(),
            port: 22,
            user: "test".into(),
            digest: [19; 32],
        };
        let counter = AtomicU64::new(0);
        thread::scope(|s| {
            for _ in 0..12 {
                s.spawn(|| {
                    assert!(!cached(&peer, || {
                        counter.fetch_add(1, Ordering::Relaxed);
                        thread::sleep(Duration::from_millis(20));
                        false
                    }))
                });
            }
        });
        assert_eq!(counter.load(Ordering::Relaxed), 1);
        assert!(cached(
            &VerifiedPeer {
                user: "second".into(),
                ..peer.clone()
            },
            || true
        ));
        assert!(cached(
            &VerifiedPeer {
                digest: [3; 32],
                ..peer
            },
            || true
        ));
    }
}
