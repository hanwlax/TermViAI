use crate::auth::*;
use crate::config::ConfigMap;
use crate::host::*;
use crate::pty::*;
use crate::sessioninner::*;
use crate::sftp::{Sftp, SftpRequest};
use filedescriptor::{socketpair, FileDescriptor};
use portable_pty::PtySize;
use smol::channel::{bounded, Receiver, Sender};
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum SessionEvent {
    Banner(Option<String>),
    HostVerify(HostVerificationEvent),
    Authenticate(AuthenticationEvent),
    HostVerificationFailed(HostVerificationFailed),
    Error(String),
    AuthenticationFailed(String),
    Authenticated,
}

#[derive(Debug, Clone)]
pub(crate) struct SessionSender {
    pub tx: Sender<SessionRequest>,
    pub pipe: Arc<Mutex<FileDescriptor>>,
}

impl SessionSender {
    fn post_send(&self) {
        let mut pipe = self.pipe.lock().unwrap();
        let _ = pipe.write(b"x");
    }

    pub fn try_send(&self, event: SessionRequest) -> anyhow::Result<()> {
        self.tx.try_send(event)?;
        self.post_send();
        Ok(())
    }

    pub async fn send(&self, event: SessionRequest) -> anyhow::Result<()> {
        self.tx.send(event).await?;
        self.post_send();
        Ok(())
    }
}

#[derive(thiserror::Error, Debug)]
#[error("SSH session is dead")]
pub struct DeadSession;

#[derive(Debug)]
pub(crate) enum SessionRequest {
    NewPty(NewPty, Sender<anyhow::Result<(SshPty, SshChildProcess)>>),
    ResizePty(ResizePty, Option<Sender<anyhow::Result<()>>>),
    Exec(Exec, Sender<anyhow::Result<ExecResult>>),
    Sftp(SftpRequest),
    SignalChannel(SignalChannel),
    DirectTcp(String, u16, Sender<anyhow::Result<FileDescriptor>>),
    SessionDropped,
    RemoteForward(crate::RemoteForward, Sender<anyhow::Result<()>>),
}

#[derive(Debug)]
pub(crate) struct SignalChannel {
    pub channel: ChannelId,
    pub signame: &'static str,
}

#[derive(Debug)]
pub(crate) struct Exec {
    pub command_line: String,
    pub env: Option<HashMap<String, String>>,
}

/// Final SSH peer verified on this transport, independent of subsequent pin changes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VerifiedPeer {
    pub hostname: String,
    pub port: u16,
    pub user: String,
    pub digest: [u8; 32],
}

#[derive(Clone)]
pub struct Session {
    peer: Arc<std::sync::OnceLock<VerifiedPeer>>,
    tx: SessionSender,
    diagnostics: crate::ConnectionDiagnostics,
    // PTYs retain their own senders; only Session handles own this lifetime.
    // Replacing a domain's cached handle must not close another handle that
    // is still authenticating or about to request its first PTY.
    _lifetime: Arc<SessionLifetime>,
}

struct SessionLifetime {
    tx: SessionSender,
}

impl Drop for SessionLifetime {
    fn drop(&mut self) {
        self.tx.try_send(SessionRequest::SessionDropped).ok();
        log::trace!("Drop Session");
    }
}

impl Session {
    fn from_sender(tx: SessionSender) -> Self {
        Self {
            peer: Arc::default(),
            _lifetime: Arc::new(SessionLifetime { tx: tx.clone() }),
            tx,
            diagnostics: crate::ConnectionDiagnostics::default(),
        }
    }

    pub fn verified_peer(&self) -> Option<&VerifiedPeer> {
        self.peer.get()
    }

    pub fn diagnostics(&self) -> crate::ConnectionDiagnostics {
        self.diagnostics.clone()
    }

    pub fn connect(config: ConfigMap) -> anyhow::Result<(Self, Receiver<SessionEvent>)> {
        Self::connect_via(config, None)
    }

    /// Authenticate the destination over a fresh direct-tcpip channel on the
    /// previous SSH session. The transport thread retains its upstream handle.
    pub fn connect_via(
        mut config: ConfigMap,
        upstream: Option<&Session>,
    ) -> anyhow::Result<(Self, Receiver<SessionEvent>)> {
        let tunnel = if let Some(previous) = upstream {
            let hostname = config
                .get("hostname")
                .ok_or_else(|| anyhow::anyhow!("Missing target hostname"))?
                .clone();
            let port = config
                .get("port")
                .ok_or_else(|| anyhow::anyhow!("Missing target port"))?
                .parse()?;
            anyhow::ensure!(
                !config.contains_key(crate::jump_host::CONFIG_KEY),
                "Remove the legacy jump host before chaining this node"
            );
            config.remove("proxycommand");
            config.insert("termviai_no_ssh_config".into(), "yes".into());
            let (tx, rx) = bounded(1);
            smol::block_on(
                previous
                    .tx
                    .send(SessionRequest::DirectTcp(hostname, port, tx)),
            )?;
            Some(rx.recv_blocking()??)
        } else {
            None
        };
        let upstream = upstream.cloned();
        let (tx_event, rx_event) = bounded(8);
        let (tx_req, rx_req) = bounded(8);
        let (mut sender_write, mut sender_read) = socketpair()?;
        sender_write.set_non_blocking(true)?;
        sender_read.set_non_blocking(true)?;

        let session_sender = SessionSender {
            tx: tx_req,
            pipe: Arc::new(Mutex::new(sender_write)),
        };

        let keep_alive = config.get("serveraliveinterval").and_then(|value| {
            let seconds: u64 = value.parse().ok()?;
            if seconds == 0 {
                None
            } else {
                Some(Duration::from_secs(seconds))
            }
        });

        let now = Instant::now();
        let diagnostics = crate::ConnectionDiagnostics::new(&config);

        let peer = Arc::default();
        let mut inner = SessionInner {
            peer: Arc::clone(&peer),
            config,
            tunnel,
            tx_event,
            rx_req,
            channels: HashMap::new(),
            files: HashMap::new(),
            dirs: HashMap::new(),
            next_channel_id: 1,
            next_file_id: 1,
            sender_read,
            session_was_dropped: false,
            shown_accept_env_error: false,
            last_keep_alive: now,
            keep_alive,
            diagnostics: diagnostics.clone(),
        };
        std::thread::spawn(move || {
            inner.run();
            drop(upstream);
        });
        let mut session = Self::from_sender(session_sender);
        session.diagnostics = diagnostics;
        session.peer = peer;
        Ok((session, rx_event))
    }

    pub async fn request_pty(
        &self,
        term: &str,
        size: PtySize,
        command_line: Option<&str>,
        env: Option<HashMap<String, String>>,
    ) -> anyhow::Result<(SshPty, SshChildProcess)> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(SessionRequest::NewPty(
                NewPty {
                    term: term.to_string(),
                    size,
                    command_line: command_line.map(|s| s.to_string()),
                    env,
                },
                reply,
            ))
            .await
            .map_err(|_| DeadSession)?;
        let (mut ssh_pty, mut child) = rx.recv().await??;
        ssh_pty.tx.replace(self.tx.clone());
        child.tx.replace(self.tx.clone());
        Ok((ssh_pty, child))
    }

    pub async fn exec(
        &self,
        command_line: &str,
        env: Option<HashMap<String, String>>,
    ) -> anyhow::Result<ExecResult> {
        let (reply, rx) = bounded(1);
        self.tx
            .send(SessionRequest::Exec(
                Exec {
                    command_line: command_line.to_string(),
                    env,
                },
                reply,
            ))
            .await
            .map_err(|_| DeadSession)?;
        let mut exec = rx.recv().await??;
        exec.child.tx.replace(self.tx.clone());
        Ok(exec)
    }

    /// Runs one reverse listener on a dedicated session until cancelled.
    /// This consumes the session: it must not be shared with terminal/SFTP users.
    pub async fn run_remote_forward(self, request: crate::RemoteForward) -> anyhow::Result<()> {
        anyhow::ensure!(
            Arc::strong_count(&self._lifetime) == 1,
            "Reverse forwarding cannot consume a shared SSH session"
        );
        let (tx, rx) = bounded(1);
        self.tx
            .send(SessionRequest::RemoteForward(request, tx))
            .await
            .map_err(|_| DeadSession)?;
        rx.recv().await?
    }

    /// Creates a new reference to the sftp channel for filesystem operations
    ///
    /// ### Note
    ///
    /// This does not actually initialize the sftp subsystem and only provides
    /// a reference to a means to perform sftp operations. Upon requesting the
    /// first sftp operation, the sftp subsystem will be initialized.
    pub fn sftp(&self) -> Sftp {
        Sftp {
            tx: self.tx.clone(),
        }
    }
}

#[derive(Debug)]
pub struct ExecResult {
    pub stdin: FileDescriptor,
    pub stdout: FileDescriptor,
    pub stderr: FileDescriptor,
    pub child: SshChildProcess,
}

#[cfg(test)]
mod lifetime_tests {
    use super::*;
    use smol::channel::TryRecvError;

    fn session() -> (Session, Receiver<SessionRequest>) {
        let (tx, rx) = bounded(8);
        let (pipe, _reader) = socketpair().unwrap();
        (
            Session::from_sender(SessionSender {
                tx,
                pipe: Arc::new(Mutex::new(pipe)),
            }),
            rx,
        )
    }

    #[test]
    fn dropping_a_cached_clone_keeps_authentication_session_alive() {
        let (auth_session, requests) = session();
        let cached = auth_session.clone();
        drop(cached);
        assert!(matches!(requests.try_recv(), Err(TryRecvError::Empty)));
        drop(auth_session);
        assert!(matches!(
            requests.try_recv(),
            Ok(SessionRequest::SessionDropped)
        ));
        assert!(matches!(requests.try_recv(), Err(TryRecvError::Closed)));
    }

    #[test]
    fn group_reconnect_cache_replacement_keeps_all_three_sessions_alive() {
        let (first, first_requests) = session();
        let (second, second_requests) = session();
        let (third, third_requests) = session();
        let mut cached = Some(first.clone());
        cached.replace(second.clone());
        cached.replace(third.clone());
        for requests in [&first_requests, &second_requests, &third_requests] {
            assert!(matches!(requests.try_recv(), Err(TryRecvError::Empty)));
        }
        drop(first);
        drop(second);
        assert!(matches!(
            first_requests.try_recv(),
            Ok(SessionRequest::SessionDropped)
        ));
        assert!(matches!(
            second_requests.try_recv(),
            Ok(SessionRequest::SessionDropped)
        ));
        drop(third);
        assert!(matches!(
            third_requests.try_recv(),
            Err(TryRecvError::Empty)
        ));
        drop(cached);
        assert!(matches!(
            third_requests.try_recv(),
            Ok(SessionRequest::SessionDropped)
        ));
    }
}
