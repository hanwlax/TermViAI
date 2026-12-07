//! Isolated SSH exec sampling. Never reuses a terminal channel or its input stream.
use crate::hosts::{Host, HostStore};
use anyhow::{bail, ensure, Context};
use base64::Engine;
use filedescriptor::FileDescriptor;
use portable_pty::Child;
#[cfg(test)]
use portable_pty::ChildKiller;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};
use wezterm_ssh::known_hosts::{PendingHostKey, TrustSnapshot};
use wezterm_ssh::{ConfigMap, Session, SessionEvent};

#[derive(Clone, Debug, Deserialize)]
pub struct Die {
    pub npu: u32,
    pub die: u32,
    pub used_mb: Option<f64>,
    pub total_mb: Option<f64>,
    pub core: Option<f64>,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Process {
    pub npu: u32,
    pub die: u32,
    pub pid: u32,
    pub name: String,
    pub memory_mb: Option<f64>,
    pub token: String,
    pub command: String,
    #[serde(default)]
    pub cwd: String,
    pub owner: String,
    pub controllable: bool,
}
#[derive(Clone, Debug, Deserialize)]
pub struct Snapshot {
    pub dies: Vec<Die>,
    pub processes: Vec<Process>,
    pub processes_available: bool,
    pub stop_reason: String,
}
impl Snapshot {
    pub fn cards(&self) -> Vec<u32> {
        self.dies
            .iter()
            .map(|d| d.npu)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    pub fn processes(&self, npu: Option<u32>, die: Option<u32>) -> Vec<Process> {
        let mut unique = BTreeMap::new();
        for p in self
            .processes
            .iter()
            .filter(|p| npu.map_or(true, |n| n == p.npu) && die.map_or(true, |d| d == p.die))
        {
            unique.entry(p.pid).or_insert_with(|| p.clone());
        }
        unique.into_values().collect()
    }
    pub fn validate(&self) -> anyhow::Result<()> {
        ensure!(
            !self.dies.is_empty() && self.dies.len() <= 512,
            "Invalid device topology"
        );
        ensure!(self.processes.len() <= 10000, "Too many process rows");
        let ids: std::collections::HashSet<_> = self.dies.iter().map(|d| (d.npu, d.die)).collect();
        ensure!(ids.len() == self.dies.len(), "Duplicate device ids");
        for d in &self.dies {
            ensure!(
                [d.used_mb, d.total_mb, d.core]
                    .iter()
                    .flatten()
                    .all(|v| v.is_finite() && *v >= 0.),
                "Invalid metric"
            );
            ensure!(d.core.map_or(true, |c| c <= 100.), "Invalid utilization");
        }
        for p in &self.processes {
            ensure!(
                ids.contains(&(p.npu, p.die)) && p.pid > 1,
                "Invalid process device / PID"
            );
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Target {
    pub pid: u32,
    pub token: String,
}
#[derive(Clone, Debug, Deserialize)]
pub struct StopResult {
    pub pid: u32,
    pub token: String,
    pub status: String,
}
#[derive(Deserialize)]
struct Response {
    snapshot: Option<Snapshot>,
    results: Option<Vec<StopResult>>,
    error: Option<String>,
}
fn response(text: &str) -> anyhow::Result<Response> {
    let line = text
        .lines()
        .rev()
        .find_map(|l| l.strip_prefix("TERMVIAI_MONITOR_V1="))
        .context(
            "No monitor data returned. The remote host requires Linux, python3 and npu-smi.",
        )?;
    let result: Response = serde_json::from_str(line).context("Invalid monitor response")?;
    if let Some(e) = &result.error {
        bail!("{}", e);
    }
    if let Some(s) = &result.snapshot {
        s.validate()?;
    }
    ensure!(
        result.snapshot.is_some() || result.results.is_some(),
        "Empty monitor response"
    );
    Ok(result)
}
fn command(targets: Option<&[Target]>) -> anyhow::Result<String> {
    let request = if let Some(targets) = targets {
        ensure!(
            !targets.is_empty() && targets.iter().all(|t| t.pid > 1 && !t.token.is_empty()),
            "Invalid process selection"
        );
        serde_json::json!({"targets":targets})
    } else {
        serde_json::json!({})
    };
    let b64 = base64::engine::general_purpose::STANDARD;
    Ok(format!(
        "python3 -c 'import base64;exec(base64.b64decode(\"{}\"))' '{}'",
        b64.encode(include_str!("monitor_collect.py")),
        b64.encode(serde_json::to_vec(&request)?)
    ))
}
// Transport failure needs a fresh session; a remote collector failure does
// not. Authentication/host-key prompts require user action rather than a loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
enum FailureKind {
    #[error("Monitor SSH connection failed")]
    Connection,
    #[error("Monitor sampling failed")]
    Collector,
    #[error("Monitor configuration requires attention")]
    Attention,
}
const COLLECT_TIMEOUT: Duration = Duration::from_secs(45);

fn failure_kind(error: &anyhow::Error) -> FailureKind {
    error
        .downcast_ref::<FailureKind>()
        .copied()
        .unwrap_or(FailureKind::Connection)
}

fn session_reusable(result: &anyhow::Result<Response>) -> bool {
    result.is_ok()
        || result
            .as_ref()
            .err()
            .is_some_and(|e| failure_kind(e) == FailureKind::Collector)
}

fn connect(config: ConfigMap, cancel: &AtomicBool) -> anyhow::Result<Session> {
    crate::hosts::connect_background_route(config, |events| {
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            ensure!(!cancel.load(Ordering::Relaxed), "Monitoring stopped");
            ensure!(Instant::now() < deadline, "SSH authentication timed out");
            match events.try_recv() {
                Ok(SessionEvent::Authenticated) => return Ok(()),
                Ok(SessionEvent::Banner(_)) => (),
                Ok(SessionEvent::HostVerify(event)) => {
                    return Err(event.reject_in_background().context(FailureKind::Attention));
                }
                Ok(SessionEvent::Authenticate(_)) => return Err(anyhow::anyhow!("Interactive authentication is required. Save a password / Identity or unlock the key in your SSH agent, then retry.").context(FailureKind::Attention)),
                Ok(SessionEvent::HostVerificationFailed(e)) => return Err(anyhow::anyhow!("{}", e).context(FailureKind::Attention)),
                Ok(SessionEvent::Error(e) | SessionEvent::AuthenticationFailed(e)) => bail!("{}", e),
                Err(smol::channel::TryRecvError::Closed) => bail!("SSH authentication ended"),
                Err(smol::channel::TryRecvError::Empty) => std::thread::sleep(Duration::from_millis(40)),
            }
        }
    })
}
fn execute(
    session: &Session,
    targets: Option<&[Target]>,
    cancel: &AtomicBool,
) -> anyhow::Result<Response> {
    let command = command(targets)?;
    // A stop can run npu-smi twice (30s each) around one 3s grace period.
    let timeout = if targets.is_some() {
        Duration::from_secs(80)
    } else {
        COLLECT_TIMEOUT
    };
    let exec = smol::block_on(smol::future::or(session.exec(&command, None), async {
        smol::Timer::after(Duration::from_secs(15)).await;
        bail!("SSH exec timed out")
    }))
    .context(FailureKind::Connection)?;
    collect_output(
        exec.stdin,
        exec.stdout,
        exec.stderr,
        exec.child,
        cancel,
        timeout,
    )
}

fn collect_output(
    _stdin: FileDescriptor,
    mut stdout: FileDescriptor,
    mut stderr: FileDescriptor,
    mut child: impl Child,
    cancel: &AtomicBool,
    timeout: Duration,
) -> anyhow::Result<Response> {
    // Keep stdin alive until output and exit status have been collected.
    // SessionInner treats local stdin EOF as channel.close(), not SSH send_eof().
    // The python -c collector never reads stdin, so no half-close is needed here.
    stdout.set_non_blocking(true)?;
    stderr.set_non_blocking(true)?;
    let deadline = Instant::now() + timeout;
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut eof = [false; 2];
    loop {
        if cancel.load(Ordering::Relaxed) || Instant::now() > deadline {
            child.kill().ok();
            bail!("Sampling cancelled or timed out");
        }
        for (i, (fd, data)) in
            IntoIterator::into_iter([(&mut stdout, &mut out), (&mut stderr, &mut err)]).enumerate()
        {
            let mut buf = [0u8; 8192];
            match fd.read(&mut buf) {
                Ok(0) => eof[i] = true,
                Ok(n) => {
                    data.extend_from_slice(&buf[..n]);
                    ensure!(data.len() <= 4_000_000, "Remote output exceeds limit");
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => (),
                Err(e) => return Err(e.into()),
            }
        }
        if eof.iter().all(|v| *v) {
            if let Some(status) = child.try_wait()? {
                if !status.success() {
                    let kind = if err.is_empty() {
                        FailureKind::Connection
                    } else {
                        FailureKind::Collector
                    };
                    let detail = if err.is_empty() {
                        "SSH command ended without stderr; the connection or remote command may have been interrupted.".into()
                    } else {
                        String::from_utf8_lossy(&err)
                    };
                    return Err(anyhow::anyhow!(
                        "Remote collector failed (exit {}): {}",
                        status.exit_code(),
                        detail
                    )
                    .context(kind));
                }
                return response(&String::from_utf8_lossy(&out)).context(FailureKind::Collector);
            }
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}
struct Completed {
    response: anyhow::Result<Response>,
    session: Option<Session>,
}
pub struct Entry {
    refresh_host: bool,
    pub host: Host,
    pub paused: bool,
    pub snapshot: Option<Snapshot>,
    pub error: String,
    pub updated: Option<Instant>,
    pub results: Vec<StopResult>,
    pub stopping: bool,
    pub refresh_pending: bool,
    pub action_error: String,
    failure: Option<FailureKind>,
    waiting_for_trust: Option<PendingHostKey>,
    failures: u32,
    retryable: bool,
    settle_samples: u8,
    pending_stop: Option<Vec<Target>>,
    job_stop: bool,
    session: Option<Session>,
    rx: Option<mpsc::Receiver<Completed>>,
    cancel: Arc<AtomicBool>,
    next: Instant,
}
impl Drop for Entry {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
impl Entry {
    fn new(host: Host) -> Self {
        Self {
            refresh_host: false,
            host,
            paused: false,
            snapshot: None,
            error: String::new(),
            updated: None,
            results: vec![],
            stopping: false,
            refresh_pending: false,
            action_error: String::new(),
            failure: None,
            waiting_for_trust: None,
            failures: 0,
            retryable: false,
            settle_samples: 0,
            pending_stop: None,
            job_stop: false,
            session: None,
            rx: None,
            cancel: Arc::new(AtomicBool::new(false)),
            next: Instant::now(),
        }
    }
    fn apply_host_change(&mut self, store: &HostStore) {
        if !self.refresh_host || self.stopping || self.job_stop || self.pending_stop.is_some() {
            return;
        }
        // Keep a successful collector on the endpoint that produced its snapshot.
        if !self.paused
            && self.error.is_empty()
            && self.snapshot.is_some()
            && (self.session.is_some() || self.busy())
        {
            return;
        }
        let paused = self.paused;
        let host = store.current_host(&self.host).unwrap_or(&self.host).clone();
        *self = Entry::new(host);
        self.paused = paused;
    }
    fn verified_stop_targets(&mut self, targets: Vec<Target>) -> Vec<Target> {
        targets
            .into_iter()
            .filter(|target| {
                let verified = self.snapshot.as_ref().is_some_and(|s| {
                    s.processes_available
                        && s.processes.iter().any(|p| {
                            p.pid == target.pid && p.token == target.token && p.controllable
                        })
                });
                if !verified {
                    self.results.push(StopResult {
                        pid: target.pid,
                        token: target.token.clone(),
                        status: "Process changed, left the NPU or cannot be controlled; skipped"
                            .into(),
                    });
                }
                verified
            })
            .collect()
    }

    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
    pub fn live(&self) -> bool {
        !self.paused
            && self.error.is_empty()
            && self
                .updated
                .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
            && !self.stopping
            && !self.refresh_pending
    }
    pub fn status(&self) -> &str {
        if self.stopping {
            "Ending processes"
        } else if self.paused {
            "Paused"
        } else if !self.error.is_empty() {
            "Unavailable"
        } else if self.refresh_pending {
            "Refreshing"
        } else if self.snapshot.is_some() {
            "Collecting"
        } else {
            "Connecting"
        }
    }
    pub fn needs_attention(&self) -> bool {
        self.failure == Some(FailureKind::Attention)
    }
    pub fn sampling_failed(&self) -> bool {
        self.failure == Some(FailureKind::Collector)
    }
    pub fn recovery_hint(&self) -> String {
        if self.paused {
            "Sampling is paused.".into()
        } else if self.waiting_for_trust.is_some() {
            "Sampling will resume after you trust this host key in its terminal.".into()
        } else if self.busy() && !self.error.is_empty() {
            if self.session.is_some() || self.sampling_failed() {
                "Retrying sample…"
            } else {
                "Reconnecting…"
            }
            .into()
        } else if self.retryable && !self.error.is_empty() {
            let remaining = self
                .next
                .saturating_duration_since(Instant::now())
                .as_secs_f64()
                .ceil() as u64;
            format!("Retrying automatically in {remaining}s.")
        } else {
            "Review details, then retry.".into()
        }
    }
    fn failed(&mut self, error: anyhow::Error, now: Instant) {
        self.waiting_for_trust = error.downcast_ref::<PendingHostKey>().cloned();
        self.failure = Some(failure_kind(&error));
        self.retryable = self.failure != Some(FailureKind::Attention);
        self.failures = self.failures.saturating_add(1);
        let seconds = [2, 5, 10, 30][self.failures.saturating_sub(1).min(3) as usize];
        self.next = now + Duration::from_secs(seconds);
        self.error = format!("{error:#}");
        self.pending_stop = None;
        self.stopping = false;
    }
    fn sampling_due(&self, now: Instant) -> bool {
        !self.paused
            && !self.busy()
            && (self.error.is_empty() || self.retryable)
            && now >= self.next
    }
    fn completed(&mut self, done: Completed, interval: u64, now: Instant) {
        self.rx = None;
        self.session = done.session;
        let stopping = self.job_stop;
        self.job_stop = false;
        self.stopping = self.pending_stop.is_some();
        if stopping {
            // Never replay a control request. Even if its acknowledgement was
            // lost, query what actually happened before enabling controls again.
            self.refresh_pending = true;
            self.settle_samples = 5;
        }
        match done.response {
            Ok(r) => {
                if let Some(s) = r.snapshot {
                    if s.processes_available {
                        for result in &mut self.results {
                            if result.status == "SIGKILL sent; waiting for process"
                                && !s.processes.iter().any(|p| {
                                    p.pid == result.pid
                                        && (p.token.is_empty() || p.token == result.token)
                                })
                            {
                                result.status = "No longer reported by NPU".into();
                            }
                        }
                    }
                    self.snapshot = Some(s);
                    self.updated = Some(now);
                    self.refresh_pending = false;
                }
                if let Some(r) = r.results {
                    self.results.extend(r);
                }
                self.error.clear();
                self.failure = None;
                self.failures = 0;
                self.retryable = false;
                let waiting = self
                    .results
                    .iter()
                    .any(|r| r.status == "SIGKILL sent; waiting for process");
                let delay = if stopping {
                    0
                } else if self.settle_samples > 0 && waiting {
                    self.settle_samples -= 1;
                    1
                } else {
                    self.settle_samples = 0;
                    interval
                };
                self.next = now + Duration::from_secs(delay);
            }
            Err(err) => {
                if stopping {
                    self.action_error = format!("Process request was not confirmed: {err:#}. Only sampling will retry; the process request will not be sent again.");
                } else if self.pending_stop.is_some() {
                    self.action_error =
                        format!("Process request was cancelled before sending: {err:#}");
                }
                self.failed(err, now);
                if stopping && self.retryable {
                    self.next = now;
                }
            }
        }
    }
    fn spawn(&mut self, config: ConfigMap, targets: Option<Vec<Target>>) {
        let (tx, rx) = mpsc::sync_channel(1);
        let old = self.session.take();
        let cancel = self.cancel.clone();
        self.stopping = targets.is_some();
        self.job_stop = targets.is_some();
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let mut session = None;
            let response = (|| {
                let s = if let Some(s) = old {
                    s
                } else {
                    connect(config, &cancel)?
                };
                let r = execute(&s, targets.as_deref(), &cancel);
                if session_reusable(&r) {
                    session = Some(s);
                }
                r
            })();
            tx.send(Completed { response, session }).ok();
        });
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Preferences {
    hosts: Vec<HostPreference>,
    interval: u64,
}
#[derive(Serialize, Deserialize)]
struct HostPreference {
    #[serde(flatten)]
    host: Host,
    #[serde(default)]
    paused: bool,
}

pub struct Monitor {
    pub entries: Vec<Entry>,
    pub interval: u64,
    pub load_error: String,
}
impl Default for Monitor {
    fn default() -> Self {
        Self {
            entries: vec![],
            interval: 2,
            load_error: String::new(),
        }
    }
}
impl Monitor {
    pub fn load() -> Self {
        let mut m = Self::default();
        match std::fs::read(HostStore::path().with_file_name("monitor.json")) {
            Ok(data) => match serde_json::from_slice::<Preferences>(&data) {
                Ok(p) => {
                    m = Self::from_preferences(p);
                    if let Ok(store) = HostStore::load() {
                        m.hosts_changed(&store, &store);
                    }
                }
                Err(e) => {
                    m.load_error = format!(
                        "Monitor preferences could not be read; original file preserved: {e}"
                    )
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => m.load_error = e.to_string(),
        }
        m
    }
    fn from_preferences(p: Preferences) -> Self {
        let mut monitor = Self::default();
        if [2, 5, 10].contains(&p.interval) {
            monitor.interval = p.interval;
        }
        for saved in p.hosts {
            if !monitor.contains(&saved.host) {
                let mut entry = Entry::new(saved.host);
                entry.paused = saved.paused;
                monitor.entries.push(entry);
            }
        }
        monitor
    }
    fn preferences(&self) -> Preferences {
        Preferences {
            interval: self.interval,
            hosts: self
                .entries
                .iter()
                .map(|e| HostPreference {
                    host: e.host.clone(),
                    paused: e.paused,
                })
                .collect(),
        }
    }
    pub fn save(&self) -> anyhow::Result<()> {
        self.save_preferences(self.preferences())
    }
    fn save_preferences(&self, prefs: Preferences) -> anyhow::Result<()> {
        ensure!(self.load_error.is_empty(), "{}", self.load_error);
        let path = HostStore::path().with_file_name("monitor.json");
        std::fs::create_dir_all(path.parent().unwrap())?;
        let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        serde_json::to_writer_pretty(&mut temp, &prefs)?;
        temp.as_file().sync_all()?;
        temp.persist(&path).map_err(|e| e.error)?;
        Ok(())
    }
    pub fn contains(&self, h: &Host) -> bool {
        self.entries.iter().any(|e| same_host(&e.host, h))
    }
    pub fn add(&mut self, host: Host) {
        if !self.contains(&host) {
            self.entries.push(Entry::new(host));
        }
    }
    /// Exclude every other monitor while allowing an explicit replacement of this one.
    pub fn can_select(&self, host: &Host, replacing: Option<&Host>) -> bool {
        !self.entries.iter().any(|e| {
            same_host(&e.host, host) && !replacing.is_some_and(|old| same_host(&e.host, old))
        })
    }
    pub fn replace_host(&mut self, original: &Host, host: Host) -> anyhow::Result<()> {
        self.replace_host_with(original, host, Self::save_preferences)
    }
    fn replace_host_with(
        &mut self,
        original: &Host,
        host: Host,
        persist: impl FnOnce(&Self, Preferences) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let id = self
            .entries
            .iter()
            .position(|e| same_host(&e.host, original))
            .context("This monitor was removed. Reopen the host picker.")?;
        ensure!(
            self.can_select(&host, Some(original)),
            "This host is already monitored"
        );
        let old = &self.entries[id];
        ensure!(
            !old.stopping && !old.job_stop && old.pending_stop.is_none(),
            "Wait for the process action to complete before changing hosts"
        );
        let mut prefs = self.preferences();
        let paused = old.paused;
        prefs.hosts[id] = HostPreference {
            host: host.clone(),
            paused,
        };
        // Persist first: a disk failure must leave the old monitor and its work intact.
        persist(self, prefs)?;
        self.entries[id] = Entry::new(host);
        self.entries[id].paused = paused;
        Ok(())
    }
    /// Release monitor sessions and cancel outstanding work, retaining each host's pause state.
    pub fn suspend(&mut self) {
        for entry in &mut self.entries {
            let mut idle = Entry::new(entry.host.clone());
            idle.paused = entry.paused;
            if idle.paused {
                idle.snapshot = entry.snapshot.take();
                idle.updated = entry.updated;
            }
            *entry = idle;
        }
    }

    pub fn set_paused(&mut self, id: usize, paused: bool) -> anyhow::Result<()> {
        let entry = self.entries.get_mut(id).context("Monitor removed")?;
        let previous = entry.paused;
        if paused != previous {
            entry.paused = paused;
            if let Err(err) = self.save() {
                self.entries[id].paused = previous;
                return Err(err);
            }
        }
        if !paused {
            let e = &mut self.entries[id];
            e.error.clear();
            e.waiting_for_trust = None;
            e.failure = None;
            e.failures = 0;
            e.retryable = false;
            e.next = Instant::now();
        }
        Ok(())
    }
    pub fn hosts_changed(&mut self, before: &HostStore, store: &HostStore) {
        for entry in &mut self.entries {
            if store.connection_changed(before, &entry.host) {
                entry.refresh_host = true;
                entry.apply_host_change(store);
            } else if !entry.refresh_host {
                if let Some(current) = store.current_host(&entry.host) {
                    entry.host = current.clone();
                }
            }
        }
    }
    pub fn tick(&mut self, store: &HostStore, config: impl Fn(&Host) -> anyhow::Result<ConfigMap>) {
        let mut trust = TrustSnapshot::default();
        for e in &mut self.entries {
            if let Some(rx) = &e.rx {
                let done = match rx.try_recv() {
                    Ok(v) => Some(v),
                    Err(mpsc::TryRecvError::Disconnected) => Some(Completed {
                        response: Err(anyhow::anyhow!("Monitor worker ended")),
                        session: None,
                    }),
                    Err(mpsc::TryRecvError::Empty) => None,
                };
                if let Some(done) = done {
                    e.completed(done, self.interval, Instant::now());
                }
            }
            e.apply_host_change(store);
            if !e.busy() {
                if let Some(targets) = e.pending_stop.take() {
                    let targets = e.verified_stop_targets(targets);
                    if !e.paused && e.error.is_empty() && e.session.is_some() && !targets.is_empty()
                    {
                        e.spawn(ConfigMap::default(), Some(targets));
                    } else {
                        e.stopping = false;
                        e.action_error =
                            "Process or connection changed before execution; request cancelled."
                                .into();
                    }
                }
            }
            if !e.paused
                && e.waiting_for_trust
                    .as_ref()
                    .is_some_and(|key| trust.trusts(key))
            {
                e.waiting_for_trust = None;
                e.failure = None;
                e.retryable = true;
                e.failures = 0;
                e.next = Instant::now();
            }
            if e.sampling_due(Instant::now()) {
                let cfg = (|| {
                    if e.session.is_some() {
                        return Ok(ConfigMap::default());
                    }
                    let mut h = store
                        .current_host(&e.host)
                        .context("Host changed or was removed. Choose a current Host.")?
                        .clone();
                    e.host = h.clone();
                    h.resolve_identity(store)?;
                    config(&h)
                })();
                match cfg {
                    Ok(cfg) => e.spawn(cfg, None),
                    Err(err) => e.failed(err.context(FailureKind::Attention), Instant::now()),
                }
            }
        }
    }
    pub fn stop(&mut self, id: usize, targets: Vec<Target>) -> anyhow::Result<()> {
        let e = self.entries.get_mut(id).context("Host removed")?;
        ensure!(
            e.live(),
            "Resume sampling and wait for current data before retrying."
        );
        ensure!(
            e.session.is_some() || e.busy(),
            "SSH connection is unavailable"
        );
        e.results.clear();
        e.action_error.clear();
        let targets = e.verified_stop_targets(targets);
        ensure!(!targets.is_empty(), "No confirmed process is still available to stop. Refresh and review the current processes.");
        if e.busy() {
            e.pending_stop = Some(targets);
            e.stopping = true;
        } else {
            e.spawn(ConfigMap::default(), Some(targets));
        }
        Ok(())
    }
}
pub fn same_host(a: &Host, b: &Host) -> bool {
    if !a.chain_id.is_empty() || !b.chain_id.is_empty() {
        return a.chain_key() == b.chain_key();
    }
    a.label == b.label && a.address == b.address && a.port == b.port && a.username == b.username
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Debug)]
    struct CollectorChild {
        stdin_peer: FileDescriptor,
        status: portable_pty::ExitStatus,
    }
    impl ChildKiller for CollectorChild {
        fn kill(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        fn clone_killer(&self) -> Box<dyn ChildKiller + Send + Sync> {
            panic!("unused in collector test")
        }
    }
    impl Child for CollectorChild {
        fn try_wait(&mut self) -> std::io::Result<Option<portable_pty::ExitStatus>> {
            // Match the SSH bridge: EOF here would close the remote command.
            let mut byte = [0];
            assert_eq!(
                self.stdin_peer.read(&mut byte).unwrap_err().kind(),
                std::io::ErrorKind::WouldBlock,
                "collector closed stdin before receiving command completion"
            );
            Ok(Some(self.status.clone()))
        }
        fn wait(&mut self) -> std::io::Result<portable_pty::ExitStatus> {
            Ok(self.status.clone())
        }
        fn process_id(&self) -> Option<u32> {
            None
        }
        #[cfg(windows)]
        fn as_raw_handle(&self) -> Option<std::os::windows::io::RawHandle> {
            None
        }
    }
    fn collector_output(output: &[u8], error: &[u8], exit: u32) -> anyhow::Result<Response> {
        use std::io::Write;
        let (stdin, mut stdin_peer) = filedescriptor::socketpair().unwrap();
        stdin_peer.set_non_blocking(true).unwrap();
        let (mut output_peer, stdout) = filedescriptor::socketpair().unwrap();
        let (mut error_peer, stderr) = filedescriptor::socketpair().unwrap();
        output_peer.write_all(output).unwrap();
        error_peer.write_all(error).unwrap();
        drop(output_peer);
        drop(error_peer);
        collect_output(
            stdin,
            stdout,
            stderr,
            CollectorChild {
                stdin_peer,
                status: portable_pty::ExitStatus::with_exit_code(exit),
            },
            &AtomicBool::new(false),
            COLLECT_TIMEOUT,
        )
    }
    #[test]
    fn changed_host_clears_failed_sample_backoff_but_preserves_pause() {
        let host = Host {
            label: "server".into(),
            address: "old.example".into(),
            port: 22,
            ..Default::default()
        };
        let before = HostStore {
            hosts: vec![host.clone()],
            ..Default::default()
        };
        let mut after = before.clone();
        after.hosts[0].chain_id = host.chain_key();
        after.hosts[0].address = "new.example".into();
        for paused in [true, false] {
            let mut monitor = Monitor::default();
            monitor.add(host.clone());
            let entry = &mut monitor.entries[0];
            entry.failed(anyhow::anyhow!(FailureKind::Attention), Instant::now());
            entry.paused = paused;
            monitor.hosts_changed(&before, &after);
            let entry = &monitor.entries[0];
            assert_eq!(entry.host.address, "new.example");
            assert!(entry.error.is_empty());
            assert_eq!(entry.sampling_due(Instant::now()), !paused);
        }
    }

    #[test]
    fn picker_excludes_existing_hosts_and_preserves_account_identity() {
        let mut m = Monitor::default();
        let a = Host {
            label: "a".into(),
            address: "example.invalid".into(),
            port: 22,
            username: "alice".into(),
            ..Host::default()
        };
        let mut b = a.clone();
        b.username = "bob".into();
        m.add(a.clone());
        assert!(!m.can_select(&a, None));
        assert!(m.can_select(&a, Some(&a)));
        assert!(m.can_select(&b, None));
        m.add(b.clone());
        assert!(!m.can_select(&b, Some(&a)));
        m.add(a.clone());
        assert_eq!(m.entries.len(), 2);
    }
    #[test]
    fn rebind_persists_before_cancelling_and_rejects_duplicate_or_inflight_stop() {
        let mut m = Monitor::default();
        let a = Host {
            label: "a".into(),
            address: "a.invalid".into(),
            port: 22,
            ..Host::default()
        };
        let b = Host {
            label: "b".into(),
            address: "b.invalid".into(),
            port: 22,
            ..Host::default()
        };
        let c = Host {
            label: "c".into(),
            address: "c.invalid".into(),
            port: 22,
            ..Host::default()
        };
        m.add(a.clone());
        m.add(b.clone());
        let cancelled = m.entries[0].cancel.clone();
        let peer = m.entries[1].cancel.clone();
        assert!(m
            .replace_host_with(&a, b.clone(), |_, _| panic!("duplicate must not be saved"))
            .is_err());
        assert!(m
            .replace_host_with(&a, c.clone(), |_, _| anyhow::bail!("disk full"))
            .is_err());
        assert_eq!(m.entries[0].host, a);
        assert!(!cancelled.load(Ordering::Relaxed));
        m.entries[0].stopping = true;
        assert!(m
            .replace_host_with(&a, c.clone(), |_, _| panic!("stop must not be interrupted"))
            .is_err());
        m.entries[0].stopping = false;
        m.replace_host_with(&a, c.clone(), |_, prefs| {
            assert_eq!(prefs.hosts[0].host, c);
            assert_eq!(prefs.hosts[1].host, b);
            Ok(())
        })
        .unwrap();
        assert!(cancelled.load(Ordering::Relaxed));
        assert!(!peer.load(Ordering::Relaxed));
        assert_eq!(m.entries[0].host, c);
        assert!(m.entries[0].snapshot.is_none());
        assert!(m.entries[0].error.is_empty());
        assert!(!m.entries[0].paused);
    }
    #[test]
    fn collector_keeps_stdin_open_until_output_and_exit_arrive() {
        let r = collector_output(b"TERMVIAI_MONITOR_V1={\"results\":[]}\n", b"", 0).unwrap();
        assert!(r.results.unwrap().is_empty());
    }
    #[test]
    fn collector_failure_retains_remote_stderr_and_exit_code() {
        let e = format!(
            "{:#}",
            collector_output(b"", b"python3: not found", 127)
                .err()
                .unwrap()
        );
        assert!(e.contains("exit 127"));
        assert!(e.contains("python3: not found"));
        let e = format!("{:#}", collector_output(b"", b"", 1).err().unwrap());
        assert!(e.contains("exit 1"));
        assert!(e.contains("without stderr"));
    }
    #[test]
    fn deduplicates_processes_by_pid_across_dies() {
        let s = fixture();
        assert_eq!(s.processes(None, None).len(), 1);
        assert_eq!(s.processes(Some(4), Some(2)).len(), 1);
        assert!(s.processes(Some(0), None).is_empty());
        s.validate().unwrap();
    }
    fn fixture() -> Snapshot {
        serde_json::from_value(serde_json::json!({"dies":[{"npu":4,"die":2,"used_mb":1,"total_mb":65536,"core":2},{"npu":4,"die":3,"used_mb":1,"total_mb":65536,"core":2}],"processes":[{"npu":4,"die":2,"pid":21,"name":"python","memory_mb":1,"token":"boot:4","command":"cmd","owner":"u","controllable":true},{"npu":4,"die":3,"pid":21,"name":"python","memory_mb":1,"token":"boot:4","command":"cmd","owner":"u","controllable":true}],"processes_available":true,"stop_reason":""})).unwrap()
    }
    #[test]
    fn missing_or_invalid_payload_is_not_idle() {
        assert!(response("banner only").is_err());
        assert!(response("TERMVIAI_MONITOR_V1={}").is_err());
        assert!(response("TERMVIAI_MONITOR_V1={\"error\":\"no permission\"}").is_err());
        let mut s = fixture();
        s.dies[0].core = Some(101.);
        assert!(s.validate().is_err());
    }
    #[test]
    fn command_never_interpolates_process_text() {
        let c = command(Some(&[Target {
            pid: 23,
            token: "'; touch /tmp/injection; '".into(),
        }]))
        .unwrap();
        assert!(!c.contains("touch /tmp"));
        assert!(command(Some(&[Target {
            pid: 0,
            token: "x".into()
        }]))
        .is_err());
    }
    #[test]
    fn removing_monitor_preserves_host_and_duplicate_exclusion() {
        let h = Host {
            label: "test".into(),
            address: "example.invalid".into(),
            port: 22,
            ..Default::default()
        };
        let mut m = Monitor::default();
        m.add(h.clone());
        m.add(h.clone());
        assert_eq!(m.entries.len(), 1);
        m.entries.clear();
        assert_eq!(h.address, "example.invalid");
    }
    #[test]
    fn queued_stop_is_cancelled_when_sample_identity_changes() {
        let mut m = Monitor::default();
        m.add(Host::default());
        let e = &mut m.entries[0];
        e.snapshot = Some(fixture());
        e.updated = Some(Instant::now());
        let (tx, rx) = mpsc::channel();
        e.rx = Some(rx);
        m.stop(
            0,
            vec![Target {
                pid: 21,
                token: "boot:4".into(),
            }],
        )
        .unwrap();
        assert!(m.entries[0].stopping);
        let mut fresh = fixture();
        fresh
            .processes
            .iter_mut()
            .for_each(|p| p.token = "boot:new".into());
        tx.send(Completed {
            response: Ok(Response {
                snapshot: Some(fresh),
                results: None,
                error: None,
            }),
            session: None,
        })
        .unwrap();
        m.tick(&HostStore::default(), |_| {
            panic!("cancelled stop must not reconnect")
        });
        assert!(!m.entries[0].stopping);
        assert!(m.entries[0].action_error.contains("cancelled"));
    }
    #[test]
    fn stale_member_does_not_cancel_the_remaining_batch() {
        let mut e = Entry::new(Host::default());
        e.snapshot = Some(fixture());
        let verified = e.verified_stop_targets(vec![
            Target {
                pid: 22,
                token: "gone".into(),
            },
            Target {
                pid: 21,
                token: "boot:4".into(),
            },
        ]);
        assert_eq!(verified.len(), 1);
        assert_eq!(verified[0].pid, 21);
        assert_eq!(e.results[0].pid, 22);
    }
    #[test]
    fn dropping_entry_cancels_outstanding_work() {
        let mut m = Monitor::default();
        m.add(Host::default());
        let flag = m.entries[0].cancel.clone();
        m.entries.clear();
        assert!(flag.load(Ordering::Relaxed));
    }
    fn sample_done(snapshot: Snapshot) -> Completed {
        Completed {
            response: Ok(Response {
                snapshot: Some(snapshot),
                results: None,
                error: None,
            }),
            session: None,
        }
    }
    #[test]
    fn restarting_or_reenabling_monitor_only_samples_collecting_hosts() {
        // Older files contain plain hosts with no sampling preference.
        let json = r#"{"interval":5,"hosts":[{"label":"A"},{"label":"B","paused":true}]}"#;
        let mut monitor = Monitor::from_preferences(serde_json::from_str(json).unwrap());
        monitor.suspend();
        let saved = serde_json::to_vec(&monitor.preferences()).unwrap();
        let restored = Monitor::from_preferences(serde_json::from_slice(&saved).unwrap());
        assert_eq!(restored.interval, 5);
        assert_eq!(restored.entries[0].host.label, "A");
        assert!(restored.entries[0].sampling_due(Instant::now()));
        assert_eq!(restored.entries[1].host.label, "B");
        assert!(!restored.entries[1].sampling_due(Instant::now()));
    }

    #[test]
    fn failed_pause_or_resume_save_leaves_the_previous_sampling_state() {
        let mut monitor = Monitor::default();
        monitor.load_error = "Settings unavailable".into();
        monitor.add(Host::default());
        assert!(monitor.set_paused(0, true).is_err());
        assert!(!monitor.entries[0].paused);
        monitor.entries[0].paused = true;
        assert!(monitor.set_paused(0, false).is_err());
        assert!(monitor.entries[0].paused);
    }

    #[test]
    fn suspend_cancels_old_workers_and_preserves_monitor_configuration() {
        let mut m = Monitor::default();
        m.add(Host::default());
        m.interval = 10;
        let entry = &mut m.entries[0];
        let cancel = entry.cancel.clone();
        let (_tx, rx) = mpsc::channel();
        entry.rx = Some(rx);
        entry.pending_stop = Some(vec![]);
        entry.paused = true;
        entry.snapshot = Some(fixture());

        m.suspend();
        assert!(cancel.load(Ordering::Relaxed));
        assert_eq!(m.interval, 10);
        let entry = &m.entries[0];
        assert!(entry.paused && entry.snapshot.is_some());
        assert!(!entry.busy() && entry.pending_stop.is_none());
        assert!(!entry.cancel.load(Ordering::Relaxed));
        assert!(!entry.sampling_due(Instant::now()));
    }

    #[test]
    fn sampling_failures_retry_with_backoff_and_recover() {
        let mut m = Monitor::default();
        m.add(Host::default());
        let now = Instant::now();
        let e = &mut m.entries[0];
        e.snapshot = Some(fixture());
        for seconds in [2, 5, 10, 30, 30] {
            e.completed(
                Completed {
                    response: Err(anyhow::anyhow!("fatal socket error")),
                    session: None,
                },
                2,
                now,
            );
            assert!(!e.sampling_due(now));
            assert_eq!(e.next, now + Duration::from_secs(seconds));
            assert!(e.sampling_due(e.next));
            assert!(e.snapshot.is_some());
            assert!(!e.live());
            e.paused = true;
            assert!(!e.sampling_due(e.next));
            e.paused = false;
            let (_tx, rx) = mpsc::channel();
            e.rx = Some(rx);
            assert!(!e.sampling_due(e.next));
            e.rx = None;
        }
        e.completed(sample_done(fixture()), 2, now);
        assert!(e.error.is_empty());
        assert_eq!(e.failures, 0);
        assert!(e.live());
    }
    #[test]
    fn trusting_a_key_retries_only_matching_unpaused_samples() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("known_hosts.json");
        let mut m = Monitor::default();
        let mut store = HostStore::default();
        for label in ["sampling", "paused", "other", "credentials"] {
            let host = Host {
                label: label.into(),
                ..Default::default()
            };
            store.hosts.push(host.clone());
            let mut e = Entry::new(host);
            e.paused = label == "paused";
            let error = if label == "credentials" {
                anyhow::anyhow!("Password required")
            } else {
                PendingHostKey {
                    path: path.clone(),
                    endpoint: if label == "other" {
                        "vpn:2222"
                    } else {
                        "vpn:22"
                    }
                    .into(),
                    fingerprint: "new".into(),
                }
                .into()
            };
            e.failed(error.context(FailureKind::Attention), Instant::now());
            m.entries.push(e);
        }
        std::fs::write(&path, r#"{"vpn:22":"old"}"#).unwrap();
        m.tick(&store, |_| panic!("wrong key woke a monitor"));
        std::fs::write(&path, r#"{"vpn:22":"new"}"#).unwrap();
        let attempts = std::cell::Cell::new(0);
        for _ in 0..2 {
            m.tick(&store, |h| {
                assert_eq!(h.label, "sampling");
                attempts.set(attempts.get() + 1);
                anyhow::bail!("credentials now require attention")
            });
        }
        assert_eq!(attempts.get(), 1);
    }

    #[test]
    fn credential_failures_wait_for_manual_retry() {
        let mut m = Monitor::default();
        m.add(Host::default());
        let now = Instant::now();
        let e = &mut m.entries[0];
        e.failed(
            anyhow::anyhow!("Verify host fingerprint").context(FailureKind::Attention),
            now,
        );
        assert!(!e.sampling_due(now + Duration::from_secs(3600)));
        m.set_paused(0, false).unwrap();
        assert!(m.entries[0].sampling_due(Instant::now()));
    }
    #[test]
    fn collector_failure_reuses_connection_but_transport_failure_reconnects() {
        let timeout = collector_output(
            b"TERMVIAI_MONITOR_V1={\"error\":\"npu-smi timed out\"}\n",
            b"",
            0,
        );
        assert_eq!(
            failure_kind(timeout.as_ref().err().unwrap()),
            FailureKind::Collector
        );
        assert!(session_reusable(&timeout));
        let lost = collector_output(b"", b"", 1);
        assert_eq!(
            failure_kind(lost.as_ref().err().unwrap()),
            FailureKind::Connection
        );
        assert!(!session_reusable(&lost));
        assert!(!session_reusable(&Err(anyhow::anyhow!(
            "fatal socket error"
        ))));
    }
    #[test]
    fn stop_completion_refreshes_immediately_then_tracks_release() {
        let mut m = Monitor::default();
        m.add(Host::default());
        let e = &mut m.entries[0];
        let now = Instant::now();
        e.snapshot = Some(fixture());
        e.updated = Some(now);
        e.job_stop = true;
        e.stopping = true;
        e.completed(
            Completed {
                response: Ok(Response {
                    snapshot: None,
                    results: Some(vec![StopResult {
                        pid: 21,
                        token: "boot:4".into(),
                        status: "SIGKILL sent; waiting for process".into(),
                    }]),
                    error: None,
                }),
                session: None,
            },
            10,
            now,
        );
        assert!(e.sampling_due(now));
        assert!(e.refresh_pending);
        assert!(!e.live());
        assert!(!e.job_stop && e.pending_stop.is_none());
        for _ in 0..5 {
            e.completed(sample_done(fixture()), 10, now);
            assert_eq!(e.next, now + Duration::from_secs(1));
        }
        e.completed(sample_done(fixture()), 10, now);
        assert_eq!(e.next, now + Duration::from_secs(10));
        let mut released = fixture();
        released.processes.clear();
        released.dies.iter_mut().for_each(|d| d.used_mb = Some(0.));
        e.completed(sample_done(released), 10, now);
        assert_eq!(e.snapshot.as_ref().unwrap().dies[0].used_mb, Some(0.));
        assert_eq!(e.results[0].status, "No longer reported by NPU");
        assert!(!e.refresh_pending);
    }
    #[test]
    fn unacknowledged_stop_only_retries_sampling_and_retains_action_error() {
        let mut m = Monitor::default();
        m.add(Host::default());
        let e = &mut m.entries[0];
        let now = Instant::now();
        e.job_stop = true;
        e.stopping = true;
        e.completed(
            Completed {
                response: Err(anyhow::anyhow!("connection lost")),
                session: None,
            },
            10,
            now,
        );
        assert!(e.sampling_due(now));
        assert!(e.refresh_pending);
        assert!(!e.job_stop && e.pending_stop.is_none());
        assert!(e.action_error.contains("will not be sent again"));
        e.completed(sample_done(fixture()), 10, now);
        assert!(e.error.is_empty());
        assert!(!e.action_error.is_empty());
    }
}
