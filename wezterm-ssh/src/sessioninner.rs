use crate::channelwrap::ChannelWrap;
use crate::config::ConfigMap;
use crate::dirwrap::DirWrap;
use crate::filewrap::FileWrap;
use crate::pty::*;
use crate::session::{Exec, ExecResult, SessionEvent, SessionRequest, SignalChannel};
use crate::sessionwrap::SessionWrap;
use crate::sftp::dir::{Dir, DirId, DirRequest};
use crate::sftp::file::{File, FileId, FileRequest};
use crate::sftp::{OpenWithMode, SftpChannelResult, SftpRequest};
use crate::sftpwrap::SftpWrap;
use anyhow::{anyhow, Context};
use camino::Utf8PathBuf;
use filedescriptor::{
    poll, pollfd, socketpair, AsRawSocketDescriptor, FileDescriptor, POLLIN, POLLOUT,
};
use portable_pty::ExitStatus;
use smol::channel::{bounded, Receiver, Sender, TryRecvError};
use socket2::{Domain, Socket, Type};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::ToSocketAddrs;
use std::time::{Duration, Instant};

const MAX_IDLE_POLL_WAIT: Duration = Duration::from_secs(30);

fn ssh_poll_timeout(
    backoff: Duration,
    keep_alive: Option<Duration>,
    since_keep_alive: Duration,
) -> Duration {
    let bounded = backoff.min(MAX_IDLE_POLL_WAIT);
    match keep_alive {
        Some(interval) => bounded.min(interval.saturating_sub(since_keep_alive)),
        None => bounded,
    }
}

#[cfg(test)]
mod keepalive_poll_tests {
    use super::*;

    #[test]
    fn idle_sessions_send_keepalives_on_schedule_without_incoming_events() {
        // Virtual time avoids waiting for hours or contacting real SSH hosts.
        // All four sessions are idle; they have independent loop phases.
        for interval in [1, 30, 120] {
            let interval = Duration::from_secs(interval);
            for phase in [0, 100, 500, 900] {
                let mut now = Duration::from_millis(phase);
                let mut last = Duration::ZERO;
                let mut backoff = Duration::from_millis(100);
                let mut sent = 0;
                while sent < 100 {
                    if now - last >= interval {
                        assert!(now - last <= interval, "missed the keepalive deadline");
                        last = now;
                        sent += 1;
                    }
                    now += ssh_poll_timeout(backoff, Some(interval), now - last);
                    backoff = backoff.saturating_mul(2).min(MAX_IDLE_POLL_WAIT);
                }
            }
        }
    }

    #[test]
    fn overdue_and_disabled_keepalives_have_bounded_poll_waits() {
        assert_eq!(
            ssh_poll_timeout(
                Duration::MAX,
                Some(Duration::from_secs(30)),
                Duration::from_secs(31)
            ),
            Duration::ZERO
        );
        assert_eq!(
            ssh_poll_timeout(Duration::MAX, None, Duration::MAX),
            MAX_IDLE_POLL_WAIT
        );
        assert_eq!(
            ssh_poll_timeout(
                Duration::from_millis(100),
                Some(Duration::from_secs(30)),
                Duration::ZERO
            ),
            Duration::from_millis(100)
        );
    }
}

#[derive(Debug)]
pub(crate) struct DescriptorState {
    pub fd: Option<FileDescriptor>,
    pub buf: VecDeque<u8>,
}

pub(crate) struct ChannelInfo {
    pub channel_id: ChannelId,
    pub channel: ChannelWrap,
    pub exit: Option<Sender<ExitStatus>>,
    pub exited: bool,
    pub stream_channel: bool,
    pub descriptors: [DescriptorState; 3],
}

pub(crate) type ChannelId = usize;

pub(crate) struct SessionInner {
    pub peer: std::sync::Arc<std::sync::OnceLock<crate::VerifiedPeer>>,
    pub config: ConfigMap,
    pub tunnel: Option<FileDescriptor>,
    pub tx_event: Sender<SessionEvent>,
    pub rx_req: Receiver<SessionRequest>,
    pub channels: HashMap<ChannelId, ChannelInfo>,
    pub files: HashMap<FileId, FileWrap>,
    pub dirs: HashMap<DirId, DirWrap>,
    pub next_channel_id: ChannelId,
    pub next_file_id: FileId,
    pub sender_read: FileDescriptor,
    pub session_was_dropped: bool,
    pub shown_accept_env_error: bool,
    pub last_keep_alive: Instant,
    pub keep_alive: Option<Duration>,
    pub diagnostics: crate::ConnectionDiagnostics,
}

impl Drop for SessionInner {
    fn drop(&mut self) {
        log::trace!("Dropping SessionInner");
    }
}

impl SessionInner {
    pub fn run(&mut self) {
        if let Err(err) = self.run_impl() {
            let mut error = format!("{err:#}");
            // ProxyCommand can contain credentials; its full command is included
            // in some spawning errors. Do not persist it in diagnostics.
            if let Some(command) = self.config.get("proxycommand") {
                if !command.is_empty() {
                    error = error.replace(command, "[ProxyCommand]");
                }
            }
            self.diagnostics
                .event("transport_error", serde_json::json!({"error": error}));
            // Authentication's event receiver is gone after the PTY opens.
            // Preserve transport errors in the application log as well.
            log::warn!(
                "SSH transport to {}:{} stopped: {err:#}",
                self.config
                    .get("hostname")
                    .map(String::as_str)
                    .unwrap_or("unknown"),
                self.config.get("port").map(String::as_str).unwrap_or("22"),
            );
            self.tx_event
                .try_send(
                    if err
                        .downcast_ref::<crate::AuthenticationRejected>()
                        .is_some()
                    {
                        SessionEvent::AuthenticationFailed(format!("{err:#}"))
                    } else {
                        SessionEvent::Error(format!("{err:#}"))
                    },
                )
                .ok();
        }
        self.diagnostics.event(
            "transport_stopped",
            serde_json::json!({
                "session_handle_dropped": self.session_was_dropped,
                "remaining_channels": self.channels.len(),
            }),
        );
    }

    fn run_impl(&mut self) -> anyhow::Result<()> {
        let backend = self
            .config
            .get("wezterm_ssh_backend")
            .map(|s| s.as_str())
            .unwrap_or(
                #[cfg(feature = "libssh-rs")]
                "libssh",
                #[cfg(not(feature = "libssh-rs"))]
                "ssh2",
            );
        match backend {
            #[cfg(feature = "ssh2")]
            "ssh2" => self.run_impl_ssh2(),

            #[cfg(not(feature = "ssh2"))]
            "ssh2" => anyhow::bail!(
                "invalid wezterm_ssh_backend value: {}, not compiled with `ssh2`",
                backend
            ),

            #[cfg(feature = "libssh-rs")]
            "libssh" => self.run_impl_libssh(),

            #[cfg(not(feature = "libssh-rs"))]
            "libssh" => anyhow::bail!(
                "invalid wezterm_ssh_backend value: {}, not compiled with `libssh`",
                backend
            ),

            _ => anyhow::bail!(
                "invalid wezterm_ssh_backend value: {}, expected either `ssh2` or `libssh`",
                backend
            ),
        }
    }

    #[cfg(feature = "libssh-rs")]
    fn run_impl_libssh(&mut self) -> anyhow::Result<()> {
        let hostname = self
            .config
            .get("hostname")
            .ok_or_else(|| anyhow!("hostname not present in config"))?
            .to_string();
        let user = self
            .config
            .get("user")
            .ok_or_else(|| anyhow!("username not present in config"))?
            .to_string();
        let port = self
            .config
            .get("port")
            .ok_or_else(|| anyhow!("port is always set in config loader"))?
            .parse::<u16>()?;

        self.tx_event
            .try_send(SessionEvent::Banner(Some(format!(
                "Using libssh-rs to connect to {}@{}:{}",
                user, hostname, port
            ))))
            .context("notifying user of banner")?;

        let sess = libssh_rs::Session::new()?;
        let verbose = self
            .config
            .get("wezterm_ssh_verbose")
            .map(|s| s.as_str())
            .unwrap_or("false")
            == "true";
        if verbose {
            sess.set_option(libssh_rs::SshOption::LogLevel(libssh_rs::LogLevel::Packet))?;

            /// libssh logs to stderr, but on Windows in the GUI there isn't a valid
            /// stderr for it to log to.
            /// So, we redirect logging via our own log callback and pipe it via
            /// the `log` crate.
            unsafe extern "C" fn log_callback(
                _priority: std::os::raw::c_int,
                function: *const std::os::raw::c_char,
                message: *const std::os::raw::c_char,
                _userdata: *mut std::os::raw::c_void,
            ) {
                use std::ffi::CStr;
                let function = CStr::from_ptr(function).to_string_lossy().to_string();
                let message = CStr::from_ptr(message).to_string_lossy().to_string();

                // The message typically has "function: message" prefixed, which
                // looks redundant when logged with the function prefix by the
                // logging crate.
                // Strip that off!
                let message = match message.strip_prefix(&format!("{}: ", function)) {
                    Some(m) => m,
                    None => &message,
                };

                log::logger().log(
                    &log::Record::builder()
                        .args(format_args!("{}", message))
                        .level(log::Level::Info)
                        .module_path(Some(&function))
                        .target(&format!("libssh::{}", function))
                        .build(),
                );
            }
            unsafe {
                libssh_rs::sys::ssh_set_log_callback(Some(log_callback));
            }
        }
        sess.set_option(libssh_rs::SshOption::Hostname(hostname.clone()))?;
        sess.set_option(libssh_rs::SshOption::User(Some(user)))?;
        sess.set_option(libssh_rs::SshOption::Port(port))?;
        if self
            .config
            .get("termviai_no_ssh_config")
            .map(String::as_str)
            == Some("yes")
        {
            // ssh_connect otherwise parses the default files itself even when
            // options_parse_config was not explicitly called above.
            sess.set_option(libssh_rs::SshOption::ProcessConfig(false))?;
        } else {
            sess.options_parse_config(None)?;
        }
        if let Some(seconds) = self
            .config
            .get("connecttimeout")
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v > 0)
        {
            sess.set_option(libssh_rs::SshOption::Timeout(Duration::from_secs(seconds)))?;
        }
        if let Some(agent) = self.config.get("identityagent") {
            sess.set_option(libssh_rs::SshOption::IdentityAgent(Some(agent.clone())))?;
        }
        if let Some(files) = self.config.get("identityfile") {
            for file in files.split_whitespace() {
                sess.set_option(libssh_rs::SshOption::AddIdentity(file.to_string()))?;
            }
        }
        if self.config.contains_key(crate::known_hosts::CONFIG_KEY) {
            // Do not let system pins influence host-key algorithm negotiation.
            // The negotiated key is verified by verify_private_pin before authentication.
            let empty = if cfg!(windows) { "NUL" } else { "/dev/null" };
            sess.set_option(libssh_rs::SshOption::KnownHosts(Some(empty.into())))?;
            sess.set_option(libssh_rs::SshOption::GlobalKnownHosts(Some(empty.into())))?;
        } else if let Some(kh) = self.config.get("userknownhostsfile") {
            for file in kh.split_whitespace() {
                sess.set_option(libssh_rs::SshOption::KnownHosts(Some(file.to_string())))?;
                break;
            }
        }
        if let Some(types) = self.config.get("pubkeyacceptedtypes") {
            sess.set_option(libssh_rs::SshOption::PublicKeyAcceptedTypes(
                types.to_string(),
            ))?;
        }
        if let Some(bind_addr) = self.config.get("bindaddress") {
            sess.set_option(libssh_rs::SshOption::BindAddress(bind_addr.to_string()))?;
        }
        if let Some(host_key) = self.config.get("hostkeyalgorithms") {
            sess.set_option(libssh_rs::SshOption::HostKeys(host_key.to_string()))?;
        }

        let (sock, _child) = self.connect_to_host(&hostname, port, verbose)?;
        self.diagnostics.socket_connected(&sock);
        let raw = {
            #[cfg(unix)]
            {
                use std::os::unix::io::IntoRawFd;
                sock.into_raw_fd()
            }
            #[cfg(windows)]
            {
                use std::os::windows::io::IntoRawSocket;
                sock.into_raw_socket()
            }
        };

        sess.set_option(libssh_rs::SshOption::Socket(raw))?;

        sess.connect().with_context(|| match self.config.get(crate::jump_host::CONFIG_KEY) {
            Some(jump) => format!("Connecting to {hostname}:{port} via {jump}. Check that OpenSSH trusts the jump host and can sign in with its key or agent"),
            None => format!("Connecting to {hostname}:{port}"),
        })?;

        let banner = sess.get_server_banner()?;
        self.tx_event
            .try_send(SessionEvent::Banner(Some(banner)))
            .context("notifying user of banner")?;

        self.host_verification_libssh(&sess, &hostname, port)?;
        self.authenticate_libssh(&sess)?;

        if let Ok(banner) = sess.get_issue_banner() {
            self.tx_event
                .try_send(SessionEvent::Banner(Some(banner)))
                .context("notifying user of banner")?;
        }

        self.tx_event
            .try_send(SessionEvent::Authenticated)
            .context("notifying user that session is authenticated")?;

        if let Some("yes") = self.config.get("forwardagent").map(|s| s.as_str()) {
            if self.identity_agent().is_some() {
                sess.enable_accept_agent_forward(true);
            } else {
                log::error!("ForwardAgent is set to yes, but IdentityAgent is not set");
            }
        }
        sess.set_blocking(false);
        let mut sess = SessionWrap::with_libssh(sess);
        self.request_loop(&mut sess)
    }

    #[cfg(feature = "ssh2")]
    fn run_impl_ssh2(&mut self) -> anyhow::Result<()> {
        let verbose = self
            .config
            .get("wezterm_ssh_verbose")
            .map(|s| s.as_str())
            .unwrap_or("false")
            == "true";

        let hostname = self
            .config
            .get("hostname")
            .ok_or_else(|| anyhow!("hostname not present in config"))?
            .to_string();
        let user = self
            .config
            .get("user")
            .ok_or_else(|| anyhow!("username not present in config"))?
            .to_string();
        let port = self
            .config
            .get("port")
            .ok_or_else(|| anyhow!("port is always set in config loader"))?
            .parse::<u16>()?;
        let remote_address = format!("{}:{}", hostname, port);

        self.tx_event
            .try_send(SessionEvent::Banner(Some(format!(
                "Using ssh2 to connect to {}@{}:{}",
                user, hostname, port
            ))))
            .context("notifying user of banner")?;

        let (sock, _child) = self.connect_to_host(&hostname, port, verbose)?;
        self.diagnostics.socket_connected(&sock);

        let mut sess = ssh2::Session::new()?;
        if verbose {
            sess.trace(ssh2::TraceFlags::all());
        }
        sess.set_blocking(true);
        if let Some(seconds) = self
            .config
            .get("connecttimeout")
            .and_then(|v| v.parse::<u32>().ok())
        {
            sess.set_timeout(seconds.saturating_mul(1000));
        }
        sess.set_tcp_stream(sock);
        sess.handshake()
            .with_context(|| format!("ssh handshake with {}", remote_address))?;

        self.tx_event
            .try_send(SessionEvent::Banner(sess.banner().map(|s| s.to_string())))
            .context("notifying user of banner")?;

        self.host_verification(&sess, &hostname, port, &remote_address)
            .context("host verification")?;

        self.authenticate(&sess, &user, &hostname)
            .context("authentication")?;

        self.tx_event
            .try_send(SessionEvent::Authenticated)
            .context("notifying user that session is authenticated")?;

        sess.set_blocking(false);

        let mut sess = SessionWrap::with_ssh2(sess);
        self.request_loop(&mut sess)
    }

    /// Explicitly and directly connect to the requested host because
    /// neither libssh no libssh2 respect addressfamily, so we must
    /// handle it for ourselves.
    /// If proxy_command is set, then we execute that process for ourselves
    /// too, as proxy commands are not supported by libssh2 and are not supported
    /// on Windows in libssh.
    fn connect_to_host(
        &mut self,
        hostname: &str,
        port: u16,
        verbose: bool,
    ) -> anyhow::Result<(Socket, Option<KillOnDropChild>)> {
        if let Some(tunnel) = self.tunnel.take() {
            return Ok((socket_from_descriptor(tunnel), None));
        }
        if let Some(gateway) = self.config.get(crate::jump_host::CONFIG_KEY) {
            let cmd = crate::jump_host::JumpHost::parse(gateway)?.command(
                hostname,
                port,
                &self.config,
            )?;
            let (socket, child) = spawn_piped_proxy(cmd)
                .with_context(|| format!("Starting the OpenSSH client for jump host {gateway}"))?;
            return Ok((socket, Some(child)));
        }
        match self.config.get("proxycommand").map(|s| s.as_str()) {
            Some("none") | None => {}
            #[cfg(windows)]
            Some(proxy_command) => {
                let (socket, child) = spawn_windows_proxy_command(proxy_command)?;
                return Ok((socket, Some(child)));
            }
            #[cfg(unix)]
            Some(proxy_command) => {
                use passfd::FdPassingExt;
                use std::os::unix::io::{FromRawFd, IntoRawFd};

                let (a, b) = socketpair()?;
                let child = std::process::Command::new("sh")
                    .args(["-c", &format!("exec {}", proxy_command)])
                    .stdin(b.as_stdio()?)
                    .stdout(b.as_stdio()?)
                    .stderr(std::process::Stdio::inherit())
                    .spawn()
                    .with_context(|| format!("spawning ProxyCommand {}", proxy_command))?;

                let raw = a.into_raw_fd();
                let dest = match self.config.get("proxyusefdpass").map(|s| s.as_str()) {
                    Some("yes") => raw.recv_fd()?,
                    _ => raw,
                };

                return Ok((
                    unsafe { Socket::from_raw_fd(dest) },
                    Some(KillOnDropChild(child)),
                ));
            }
        }

        let addr = (hostname, port)
            .to_socket_addrs()?
            .find(|addr| self.filter_sock_addr(addr))
            .with_context(|| format!("resolving address for {}", hostname))?;
        if verbose {
            log::info!("resolved {hostname}:{port} -> {addr:?}");
        }
        let sock = Socket::new(Domain::for_address(addr), Type::STREAM, None)?;
        if let Some(bind_addr) = self.config.get("bindaddress") {
            let bind_addr = (bind_addr.as_str(), 0)
                .to_socket_addrs()?
                .find(|addr| self.filter_sock_addr(addr))
                .with_context(|| format!("resolving bind address {bind_addr:?}"))?;
            if verbose {
                log::info!("binding to {bind_addr:?}");
            }
            sock.bind(&bind_addr.into())
                .with_context(|| format!("binding to {bind_addr:?}"))?;
        }

        let address = addr.into();
        if let Some(seconds) = self
            .config
            .get("connecttimeout")
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|s| *s > 0)
        {
            sock.connect_timeout(&address, Duration::from_secs(seconds))
        } else {
            sock.connect(&address)
        }
        .with_context(|| format!("Connecting to {hostname}:{port} ({addr:?})"))?;
        Ok((sock, None))
    }

    /// Used to restrict to_socket_addrs results to the address
    /// family specified by the config
    fn filter_sock_addr(&self, addr: &std::net::SocketAddr) -> bool {
        match self.config.get("addressfamily").map(|s| s.as_str()) {
            Some("inet") => addr.is_ipv4(),
            Some("inet6") => addr.is_ipv6(),
            None | Some("any") | Some(_) => true,
        }
    }

    fn do_keepalive(&mut self, sess: &mut SessionWrap) -> anyhow::Result<()> {
        #[cfg(feature = "libssh-rs")]
        if let (SessionWrap::LibSsh(peer), Some(interval)) = (sess, self.keep_alive) {
            if peer.probe.is_none() {
                if self.last_keep_alive.elapsed() < interval {
                    return Ok(());
                }
                peer.probe = Some(
                    peer.sess
                        .new_channel()
                        .context("Creating SSH liveness probe")?,
                );
                self.last_keep_alive = Instant::now();
            }
            // Opening a channel requires a reply, even when the server refuses extra sessions.
            // No PTY, shell or command is requested. Resume the same nonblocking request.
            let deadline = interval.saturating_mul(3);
            let result = match peer.probe.as_ref().unwrap().open_session() {
                Ok(()) | Err(libssh_rs::Error::RequestDenied(_)) => Ok(()),
                Err(libssh_rs::Error::TryAgain) if self.last_keep_alive.elapsed() < deadline => {
                    return Ok(());
                }
                Err(libssh_rs::Error::TryAgain) => Err(anyhow!(
                    "SSH peer did not answer the liveness probe within {} seconds",
                    deadline.as_secs()
                )),
                Err(err) => Err(anyhow!(err).context("Checking SSH peer liveness")),
            };
            self.diagnostics
                .keepalive(result.as_ref().err().map(|err| format!("{err:#}")));
            result?;
            peer.probe.take();
            self.last_keep_alive = Instant::now();
        }
        Ok(())
    }

    fn request_loop(&mut self, sess: &mut SessionWrap) -> anyhow::Result<()> {
        let mut sleep_delay = Duration::from_millis(100);
        self.last_keep_alive = Instant::now();
        let scheduled_keepalive = match &*sess {
            #[cfg(feature = "ssh2")]
            SessionWrap::Ssh2(_) => None,
            #[cfg(feature = "libssh-rs")]
            SessionWrap::LibSsh(_) => self.keep_alive,
        };
        self.diagnostics.keepalive_mode(
            if scheduled_keepalive.is_some() {
                "ssh_channel_open_reply"
            } else {
                "disabled"
            },
            scheduled_keepalive.map(|d| d.as_secs()).unwrap_or(0),
        );
        self.diagnostics
            .event("authenticated", serde_json::json!({}));

        loop {
            self.tick_io()?;
            self.do_keepalive(sess)?;
            self.drain_request_pipe();
            self.dispatch_pending_requests(sess)?;
            self.connect_pending_agent_forward_channels(sess);

            if self.channels.is_empty() && self.session_was_dropped {
                log::trace!(
                    "Stopping session loop as there are no more channels and Session was dropped"
                );
                return Ok(());
            }

            let awaiting_reply = match &*sess {
                #[cfg(feature = "libssh-rs")]
                SessionWrap::LibSsh(peer) => peer.probe.is_some(),
                #[cfg(feature = "ssh2")]
                SessionWrap::Ssh2(_) => false,
            };
            let mut poll_array = vec![
                pollfd {
                    fd: self.sender_read.as_socket_descriptor(),
                    events: POLLIN,
                    revents: 0,
                },
                pollfd {
                    fd: sess.as_socket_descriptor(),
                    events: sess.get_poll_flags() | if awaiting_reply { POLLIN } else { 0 },
                    revents: 0,
                },
            ];
            let mut mapping = vec![];

            for info in self.channels.values() {
                for (fd_num, state) in info.descriptors.iter().enumerate() {
                    if let Some(fd) = state.fd.as_ref() {
                        // Backpressure from a slow upstream must not turn an
                        // empty-buffer read into a false EOF.
                        if fd_num == 0 && state.buf.len() == state.buf.capacity() {
                            continue;
                        }
                        poll_array.push(pollfd {
                            fd: fd.as_socket_descriptor(),
                            events: if fd_num == 0 {
                                POLLIN
                            } else if !state.buf.is_empty() || info.exited {
                                POLLOUT
                            } else {
                                0
                            },
                            revents: 0,
                        });
                        mapping.push((info.channel_id, fd_num));
                    }
                }
            }

            // Enforce the probe deadline even when a blackholed socket never wakes poll.
            let timeout = ssh_poll_timeout(
                sleep_delay,
                scheduled_keepalive.map(|i| {
                    if awaiting_reply {
                        i.saturating_mul(3)
                    } else {
                        i
                    }
                }),
                self.last_keep_alive.elapsed(),
            );
            poll(&mut poll_array, Some(timeout)).context("poll")?;
            sleep_delay = sleep_delay.saturating_mul(2).min(MAX_IDLE_POLL_WAIT);

            // With no channel, tick_io has no reader to advance libssh. A
            // pending control packet or writable socket would then wake every
            // poll until the next exec (e.g. between monitor samples).
            #[cfg(feature = "libssh-rs")]
            if poll_array[1].revents != 0 && self.channels.is_empty() && !awaiting_reply {
                if let SessionWrap::LibSsh(peer) = &*sess {
                    // libssh-rs exposes nonblocking packet processing through
                    // channel polling. This is a local handle only: never call
                    // open_session, request a PTY or send a command.
                    peer.sess
                        .new_channel()?
                        .poll_timeout(false, Some(Duration::ZERO))
                        .context("Processing idle SSH transport events")?;
                }
            }

            for (idx, poll) in poll_array.iter().enumerate() {
                if poll.revents != 0 {
                    sleep_delay = Duration::from_millis(100);
                }
                if idx == 0 || idx == 1 {
                    // Dealt with at the top of the loop
                } else if poll.revents != 0 {
                    let (channel_id, fd_num) = mapping[idx - 2];
                    let info = self.channels.get_mut(&channel_id).unwrap();
                    let state = &mut info.descriptors[fd_num];
                    let fd = state.fd.as_mut().unwrap();

                    if fd_num == 0 {
                        // There's data we can read into the buffer
                        match read_into_buf(fd, &mut state.buf) {
                            Ok(_) => {}
                            Err(err) => {
                                self.diagnostics.event("local_pipe_read_closed", serde_json::json!({"channel_id": channel_id, "stream": fd_num, "error": err.to_string(), "os_error": err.raw_os_error()}));
                                log::debug!(
                                    "error reading from channel {channel_id} stdin pipe: {:#}",
                                    err
                                );
                                info.channel.close();
                                state.fd.take();
                            }
                        }
                    } else {
                        if info.exited && state.buf.is_empty() {
                            log::trace!("channel {channel_id} exited and we have no data to send to fd {fd_num}: close it!");
                            state.fd.take();
                        } else {
                            // We can write our buffered output
                            match write_from_buf(fd, &mut state.buf) {
                                Ok(_) => {}
                                Err(err) => {
                                    self.diagnostics.event("local_pipe_write_error", serde_json::json!({"channel_id": channel_id, "stream": fd_num, "error": err.to_string(), "os_error": err.raw_os_error()}));
                                    log::debug!(
                                        "error while writing to channel {} fd {}: {:#}",
                                        channel_id,
                                        fd_num,
                                        err
                                    );

                                    // Close it out
                                    state.fd.take();
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Goal: if we have data to write to channels, try to send it.
    /// If we have room in our channel fd write buffers, try to fill it
    fn tick_io(&mut self) -> anyhow::Result<()> {
        let mut dead = vec![];
        for (id, chan) in self.channels.iter_mut() {
            if chan.exit.is_some() {
                if let Some(status) = chan.channel.exit_status() {
                    self.diagnostics.event(
                        "channel_exit",
                        serde_json::json!({"channel_id": id, "status": format!("{status:?}")}),
                    );
                    log::trace!("channel {id} has exit status {status:?}");
                    chan.exited = true;
                    let exit = chan.exit.take().unwrap();
                    smol::block_on(exit.send(status)).ok();
                }
            }

            let stdin = &mut chan.descriptors[0];
            if stdin.fd.is_some() && !stdin.buf.is_empty() {
                let before = stdin.buf.len();
                if let Err(err) = write_from_buf(&mut chan.channel.writer(), &mut stdin.buf)
                    .context("writing to channel")
                {
                    self.diagnostics.event(
                        "channel_write_error",
                        serde_json::json!({"channel_id": id, "error": format!("{err:#}")}),
                    );
                    log::trace!(
                        "Failed to write data to channel {} stdin: {:#}, closing pipe",
                        id,
                        err
                    );
                    stdin.fd.take();
                }
                if stdin.buf.len() < before {
                    self.diagnostics.activity(false);
                }
            }

            for (idx, out) in chan
                .descriptors
                .get_mut(1..)
                .unwrap()
                .iter_mut()
                .enumerate()
            {
                if out.fd.is_none() {
                    continue;
                }
                let current_len = out.buf.len();
                let room = out.buf.capacity() - current_len;
                if room == 0 {
                    continue;
                }
                match read_into_buf(&mut chan.channel.reader(idx), &mut out.buf) {
                    Ok(_) => {
                        if out.buf.len() > current_len {
                            self.diagnostics.activity(true);
                        }
                    }
                    Err(err) => {
                        self.diagnostics.event(
                            if out.buf.is_empty() {
                                "channel_read_closed"
                            } else {
                                "channel_read_error"
                            },
                            serde_json::json!({
                                "channel_id": id, "stream": idx,
                                "error": err.to_string(), "error_kind": format!("{:?}", err.kind()),
                                "os_error": err.raw_os_error(), "channel_exited": chan.exited,
                                "buffered_bytes": out.buf.len(),
                            }),
                        );
                        if out.buf.is_empty() {
                            if !chan.exited {
                                log::info!(
                                    "SSH stream closed on {}:{} channel {} stream {}: {err:#}",
                                    self.config
                                        .get("hostname")
                                        .map(String::as_str)
                                        .unwrap_or("unknown"),
                                    self.config.get("port").map(String::as_str).unwrap_or("22"),
                                    id,
                                    idx,
                                );
                            }
                            log::trace!(
                                "Failed to read data from channel {} stream {}: {:#}, closing pipe",
                                id,
                                idx,
                                err
                            );
                            if chan.exit.is_none()
                                && !chan.exited
                                && idx == 0
                                && chan.stream_channel
                            {
                                if let Some(fd) = out.fd.take() {
                                    let _ = socket_from_descriptor(fd)
                                        .shutdown(std::net::Shutdown::Write);
                                }
                            } else {
                                out.fd.take();
                            }
                        } else {
                            log::trace!(
                                "Failed to read data from channel {} stream {}: {:#}, but \
                                         still have some buffer to drain",
                                id,
                                idx,
                                err
                            );
                        }
                    }
                }
            }

            if chan
                .descriptors
                .iter()
                .all(|descriptor| descriptor.fd.is_none())
            {
                log::trace!("all descriptors on channel {} are closed", id);
                dead.push(*id);
            }
        }
        for id in dead {
            self.channels.remove(&id);
        }
        Ok(())
    }

    fn drain_request_pipe(&mut self) {
        let mut buf = [0u8; 16];
        let _ = self.sender_read.read(&mut buf);
    }

    fn dispatch_pending_requests(&mut self, sess: &mut SessionWrap) -> anyhow::Result<()> {
        while self.dispatch_one_request(sess)? {}
        Ok(())
    }

    fn dispatch_one_request(&mut self, sess: &mut SessionWrap) -> anyhow::Result<bool> {
        match self.rx_req.try_recv() {
            Err(TryRecvError::Closed) => anyhow::bail!("all clients are closed"),
            Err(TryRecvError::Empty) => Ok(false),
            Ok(req) => {
                sess.set_blocking(true);
                let res = match req {
                    SessionRequest::RemoteForward(request, reply) => {
                        if !self.channels.is_empty()
                            || !self.files.is_empty()
                            || !self.dirs.is_empty()
                        {
                            reply
                                .try_send(Err(anyhow!(
                                    "Reverse forwarding requires a dedicated SSH session"
                                )))
                                .ok();
                            sess.set_blocking(false);
                            return Ok(true);
                        }
                        self.diagnostics
                            .event("forward_started", serde_json::json!({}));
                        let result = crate::forward::run(sess, request, &self.diagnostics);
                        self.diagnostics.event("forward_stopped", serde_json::json!({"error": result.as_ref().err().map(|e| format!("{e:#}"))}));
                        match sess {
                            #[cfg(feature = "libssh-rs")]
                            SessionWrap::LibSsh(s) => s.sess.disconnect(),
                            #[cfg(feature = "ssh2")]
                            SessionWrap::Ssh2(s) => {
                                let _ = s.sess.disconnect(None, "Forwarding stopped", None);
                            }
                        }
                        reply.try_send(result).ok();
                        // Exit drops the dedicated transport, cancelling its remote listener
                        // and all traffic before another attempt can start.
                        self.session_was_dropped = true;
                        return Ok(false);
                    }
                    SessionRequest::DirectTcp(host, port, reply) => dispatch(
                        reply,
                        || {
                            self.direct_tcp(sess, &host, port)
                                .with_context(|| format!("Opening SSH channel to {host}:{port}"))
                        },
                        "direct_tcpip",
                    ),
                    SessionRequest::SessionDropped => {
                        self.session_was_dropped = true;
                        Ok(true)
                    }
                    SessionRequest::NewPty(newpty, reply) => {
                        dispatch(reply, || self.new_pty(sess, newpty), "NewPty")
                    }
                    SessionRequest::ResizePty(resize, Some(reply)) => {
                        dispatch(reply, || self.resize_pty(resize), "resize_pty")
                    }
                    SessionRequest::ResizePty(resize, None) => {
                        if let Err(err) = self.resize_pty(resize) {
                            log::error!("error in resize_pty: {:#}", err);
                        }
                        Ok(true)
                    }
                    SessionRequest::Exec(exec, reply) => {
                        dispatch(reply, || self.exec(sess, exec), "exec")
                    }
                    SessionRequest::SignalChannel(info) => {
                        if let Err(err) = self.signal_channel(&info) {
                            log::error!("{:?} -> error: {:#}", info, err);
                        }
                        Ok(true)
                    }
                    SessionRequest::Sftp(SftpRequest::OpenWithMode(msg, reply)) => {
                        dispatch(reply, || self.open_with_mode(sess, &msg), "OpenWithMode")
                    }
                    SessionRequest::Sftp(SftpRequest::OpenDir(path, reply)) => {
                        dispatch(reply, || self.open_dir(sess, path), "OpenDir")
                    }
                    SessionRequest::Sftp(SftpRequest::File(FileRequest::Write(msg, reply))) => {
                        dispatch(
                            reply,
                            || {
                                let file = self
                                    .files
                                    .get_mut(&msg.file_id)
                                    .ok_or_else(|| anyhow!("invalid file_id"))?;
                                file.writer().write_all(&msg.data)?;
                                Ok(())
                            },
                            "write_file",
                        )
                    }
                    SessionRequest::Sftp(SftpRequest::File(FileRequest::Read(msg, reply))) => {
                        dispatch(
                            reply,
                            || {
                                let file = self
                                    .files
                                    .get_mut(&msg.file_id)
                                    .ok_or_else(|| anyhow!("invalid file_id"))?;

                                // TODO: Move this somewhere to avoid re-allocating buffer
                                let mut buf = vec![0u8; msg.max_bytes];
                                let n = file.reader().read(&mut buf)?;
                                buf.truncate(n);
                                Ok(buf)
                            },
                            "read_file",
                        )
                    }
                    SessionRequest::Sftp(SftpRequest::File(FileRequest::Close(file_id, reply))) => {
                        dispatch(
                            reply,
                            || {
                                self.files.remove(&file_id);
                                Ok(())
                            },
                            "close_file",
                        )
                    }
                    SessionRequest::Sftp(SftpRequest::Dir(DirRequest::Close(dir_id, reply))) => {
                        dispatch(
                            reply,
                            || {
                                self.dirs
                                    .remove(&dir_id)
                                    .ok_or_else(|| anyhow!("invalid dir_id"))?;
                                Ok(())
                            },
                            "close_dir",
                        )
                    }
                    SessionRequest::Sftp(SftpRequest::Dir(DirRequest::ReadDir(dir_id, reply))) => {
                        dispatch(
                            reply,
                            || {
                                let dir = self
                                    .dirs
                                    .get_mut(&dir_id)
                                    .ok_or_else(|| anyhow!("invalid dir_id"))?;
                                dir.read_dir()
                            },
                            "read_dir",
                        )
                    }
                    SessionRequest::Sftp(SftpRequest::File(FileRequest::Flush(file_id, reply))) => {
                        dispatch(
                            reply,
                            || {
                                let file = self
                                    .files
                                    .get_mut(&file_id)
                                    .ok_or_else(|| anyhow!("invalid file_id"))?;
                                file.writer().flush()?;
                                Ok(())
                            },
                            "flush_file",
                        )
                    }
                    SessionRequest::Sftp(SftpRequest::File(FileRequest::SetMetadata(
                        msg,
                        reply,
                    ))) => dispatch(
                        reply,
                        || {
                            let file = self
                                .files
                                .get_mut(&msg.file_id)
                                .ok_or_else(|| anyhow!("invalid file_id"))?;
                            file.set_metadata(msg.metadata)
                        },
                        "set_metadata_file",
                    ),
                    SessionRequest::Sftp(SftpRequest::File(FileRequest::Metadata(
                        file_id,
                        reply,
                    ))) => dispatch(
                        reply,
                        || {
                            let file = self
                                .files
                                .get_mut(&file_id)
                                .ok_or_else(|| anyhow!("invalid file_id"))?;
                            file.metadata()
                        },
                        "metadata_file",
                    ),
                    SessionRequest::Sftp(SftpRequest::File(FileRequest::Fsync(file_id, reply))) => {
                        dispatch(
                            reply,
                            || {
                                let file = self
                                    .files
                                    .get_mut(&file_id)
                                    .ok_or_else(|| anyhow!("invalid file_id"))?;
                                file.fsync()
                            },
                            "fsync",
                        )
                    }

                    SessionRequest::Sftp(SftpRequest::ReadDir(path, reply)) => {
                        dispatch(reply, || self.init_sftp(sess)?.read_dir(&path), "read_dir")
                    }
                    SessionRequest::Sftp(SftpRequest::CreateDir(msg, reply)) => dispatch(
                        reply,
                        || self.init_sftp(sess)?.create_dir(&msg.filename, msg.mode),
                        "create_dir",
                    ),
                    SessionRequest::Sftp(SftpRequest::RemoveDir(path, reply)) => dispatch(
                        reply,
                        || self.init_sftp(sess)?.remove_dir(&path),
                        "remove_dir",
                    ),
                    SessionRequest::Sftp(SftpRequest::Metadata(path, reply)) => {
                        dispatch(reply, || self.init_sftp(sess)?.metadata(&path), "metadata")
                    }
                    SessionRequest::Sftp(SftpRequest::SymlinkMetadata(path, reply)) => dispatch(
                        reply,
                        || self.init_sftp(sess)?.symlink_metadata(&path),
                        "symlink_metadata",
                    ),
                    SessionRequest::Sftp(SftpRequest::SetMetadata(msg, reply)) => dispatch(
                        reply,
                        || {
                            self.init_sftp(sess)?
                                .set_metadata(&msg.filename, msg.metadata)
                        },
                        "set_metadata",
                    ),
                    SessionRequest::Sftp(SftpRequest::Symlink(msg, reply)) => dispatch(
                        reply,
                        || self.init_sftp(sess)?.symlink(&msg.path, &msg.target),
                        "symlink",
                    ),
                    SessionRequest::Sftp(SftpRequest::ReadLink(path, reply)) => dispatch(
                        reply,
                        || self.init_sftp(sess)?.read_link(&path),
                        "read_link",
                    ),
                    SessionRequest::Sftp(SftpRequest::Canonicalize(path, reply)) => dispatch(
                        reply,
                        || self.init_sftp(sess)?.canonicalize(&path),
                        "canonicalize",
                    ),
                    SessionRequest::Sftp(SftpRequest::Rename(msg, reply)) => dispatch(
                        reply,
                        || self.init_sftp(sess)?.rename(&msg.src, &msg.dst, msg.opts),
                        "rename",
                    ),
                    SessionRequest::Sftp(SftpRequest::RemoveFile(path, reply)) => {
                        dispatch(reply, || self.init_sftp(sess)?.unlink(&path), "remove_file")
                    }
                };
                sess.set_blocking(false);
                res
            }
        }
    }

    fn attach_stream_channel(
        &mut self,
        channel: ChannelWrap,
        mut fd: FileDescriptor,
    ) -> anyhow::Result<()> {
        fd.set_non_blocking(true)?;

        let reader = fd;
        let writer = reader.try_clone()?;
        let channel_id = self.next_channel_id;
        self.next_channel_id += 1;
        let info = ChannelInfo {
            channel_id,
            channel,
            exit: None,
            exited: false,
            stream_channel: true,
            descriptors: [
                DescriptorState {
                    fd: Some(reader),
                    buf: VecDeque::with_capacity(8192),
                },
                DescriptorState {
                    fd: Some(writer),
                    buf: VecDeque::with_capacity(8192),
                },
                DescriptorState {
                    fd: None,
                    buf: VecDeque::with_capacity(8192),
                },
            ],
        };
        self.channels.insert(channel_id, info);
        Ok(())
    }

    fn direct_tcp(
        &mut self,
        sess: &SessionWrap,
        host: &str,
        port: u16,
    ) -> anyhow::Result<FileDescriptor> {
        let channel = match sess {
            #[cfg(feature = "libssh-rs")]
            SessionWrap::LibSsh(s) => {
                let channel = s.sess.new_channel()?;
                let timeout = self
                    .config
                    .get("connecttimeout")
                    .and_then(|s| s.parse::<u64>().ok())
                    .filter(|t| *t > 0)
                    .unwrap_or(10);
                let budget = Duration::from_secs(timeout);
                let started = Instant::now();
                let blocking = s.sess.is_blocking();
                s.sess.set_blocking(false);
                let opened = loop {
                    match channel.open_forward(host, port, "127.0.0.1", 0) {
                        Err(libssh_rs::Error::TryAgain) => {
                            let remaining = budget.saturating_sub(started.elapsed());
                            if remaining.is_zero() {
                                break Err(anyhow!("Jump host did not confirm the forwarding channel within {timeout} seconds"));
                            }
                            let mut fd = [pollfd {
                                fd: sess.as_socket_descriptor(),
                                events: POLLIN | sess.get_poll_flags(),
                                revents: 0,
                            }];
                            if let Err(err) = poll(&mut fd, Some(remaining.min(MAX_IDLE_POLL_WAIT)))
                            {
                                break Err(
                                    anyhow!(err).context("Waiting for jump host channel reply")
                                );
                            }
                        }
                        result => break result.map_err(Into::into),
                    }
                };
                s.sess.set_blocking(blocking);
                opened?;
                ChannelWrap::LibSsh(channel)
            }
            #[cfg(feature = "ssh2")]
            SessionWrap::Ssh2(s) => {
                ChannelWrap::Ssh2(s.sess.channel_direct_tcpip(host, port, None)?)
            }
        };
        let (local, peer) = socketpair()?;
        self.attach_stream_channel(channel, peer)?;
        Ok(local)
    }

    fn connect_pending_agent_forward_channels(&mut self, sess: &mut SessionWrap) {
        fn process_one(sess: &mut SessionInner, channel: ChannelWrap) -> anyhow::Result<()> {
            let identity_agent = sess
                .identity_agent()
                .ok_or_else(|| anyhow!("no identity agent in config"))?;
            let fd = {
                use wezterm_uds::UnixStream;
                #[cfg(unix)]
                {
                    FileDescriptor::new(UnixStream::connect(&identity_agent)?)
                }
                #[cfg(windows)]
                unsafe {
                    use std::os::windows::io::{FromRawSocket, IntoRawSocket};
                    FileDescriptor::from_raw_socket(
                        UnixStream::connect(&identity_agent)?.into_raw_socket(),
                    )
                }
            };
            sess.attach_stream_channel(channel, fd)
        }
        while let Some(channel) = sess.accept_agent_forward() {
            if let Err(err) = process_one(self, channel) {
                log::error!("error connecting agent forward: {:#}", err);
            }
        }
    }

    pub fn signal_channel(&mut self, info: &SignalChannel) -> anyhow::Result<()> {
        let chan_info = self
            .channels
            .get_mut(&info.channel)
            .ok_or_else(|| anyhow::anyhow!("invalid channel id {}", info.channel))?;
        log::trace!("send SIG{} to channel {}", info.signame, info.channel);
        chan_info.channel.send_signal(info.signame)?;
        Ok(())
    }

    pub fn exec(&mut self, sess: &mut SessionWrap, exec: Exec) -> anyhow::Result<ExecResult> {
        let mut channel = sess.open_session()?;

        if let Some("yes") = self.config.get("forwardagent").map(|s| s.as_str()) {
            if self.identity_agent().is_some() {
                if let Err(err) = channel.request_auth_agent_forwarding() {
                    log::error!("Failed to request agent forwarding: {:#}", err);
                }
            }
        }

        if let Some(env) = &exec.env {
            for (key, val) in env {
                if let Err(err) = channel.request_env(key, val) {
                    // Depending on the server configuration, a given
                    // setenv request may not succeed, but that doesn't
                    // prevent the connection from being set up.
                    log::warn!(
                        "ssh: setenv {}={} failed: {}. \
                         Check the AcceptEnv setting on the ssh server side.",
                        key,
                        val,
                        err
                    );
                }
            }
        }

        channel.request_exec(&exec.command_line)?;

        let channel_id = self.next_channel_id;
        self.next_channel_id += 1;

        let (write_to_stdin, mut read_from_stdin) = socketpair()?;
        let (mut write_to_stdout, read_from_stdout) = socketpair()?;
        let (mut write_to_stderr, read_from_stderr) = socketpair()?;

        read_from_stdin.set_non_blocking(true)?;
        write_to_stdout.set_non_blocking(true)?;
        write_to_stderr.set_non_blocking(true)?;

        let (exit_tx, exit_rx) = bounded(1);

        let child = SshChildProcess {
            channel: channel_id,
            tx: None,
            exit: exit_rx,
            exited: None,
        };

        let result = ExecResult {
            stdin: write_to_stdin,
            stdout: read_from_stdout,
            stderr: read_from_stderr,
            child,
        };

        let info = ChannelInfo {
            channel_id,
            channel,
            exit: Some(exit_tx),
            exited: false,
            stream_channel: false,
            descriptors: [
                DescriptorState {
                    fd: Some(read_from_stdin),
                    buf: VecDeque::with_capacity(8192),
                },
                DescriptorState {
                    fd: Some(write_to_stdout),
                    buf: VecDeque::with_capacity(8192),
                },
                DescriptorState {
                    fd: Some(write_to_stderr),
                    buf: VecDeque::with_capacity(8192),
                },
            ],
        };

        self.channels.insert(channel_id, info);

        Ok(result)
    }

    /// Open a handle to a file.
    pub fn open_with_mode(
        &mut self,
        sess: &mut SessionWrap,
        msg: &OpenWithMode,
    ) -> SftpChannelResult<File> {
        let ssh_file = self.init_sftp(sess)?.open(&msg.filename, msg.opts)?;

        let file_id = self.next_file_id;
        self.next_file_id += 1;

        let file = File::new(file_id);

        self.files.insert(file_id, ssh_file);
        Ok(file)
    }

    /// Helper to open a directory for reading its contents.
    pub fn open_dir(
        &mut self,
        sess: &mut SessionWrap,
        path: Utf8PathBuf,
    ) -> SftpChannelResult<Dir> {
        let ssh_dir = self.init_sftp(sess)?.open_dir(&path)?;

        let dir_id = self.next_file_id;
        self.next_file_id += 1;

        let dir = Dir::new(dir_id);

        self.dirs.insert(dir_id, ssh_dir);
        Ok(dir)
    }

    /// Initialize the sftp channel if not already created, returning a mutable reference to it
    fn init_sftp<'a>(&mut self, sess: &'a mut SessionWrap) -> SftpChannelResult<&'a mut SftpWrap> {
        match sess {
            #[cfg(feature = "ssh2")]
            SessionWrap::Ssh2(sess) => {
                if sess.sftp.is_none() {
                    sess.sftp = Some(SftpWrap::Ssh2(sess.sess.sftp()?));
                }
                Ok(sess.sftp.as_mut().expect("sftp should have been set above"))
            }

            #[cfg(feature = "libssh-rs")]
            SessionWrap::LibSsh(sess) => {
                if sess.sftp.is_none() {
                    sess.sftp = Some(SftpWrap::LibSsh(sess.sess.sftp()?));
                }
                Ok(sess.sftp.as_mut().expect("sftp should have been set above"))
            }
        }
    }

    pub fn identity_agent(&self) -> Option<String> {
        self.config
            .get("identityagent")
            .map(|s| s.to_owned())
            .or_else(|| std::env::var("SSH_AUTH_SOCK").ok())
    }
}

fn write_from_buf<W: Write>(w: &mut W, buf: &mut VecDeque<u8>) -> std::io::Result<()> {
    match w.write(buf.make_contiguous()) {
        Ok(len) => {
            buf.drain(0..len);
            Ok(())
        }
        Err(err) => {
            if err.kind() == std::io::ErrorKind::WouldBlock {
                return Ok(());
            }
            Err(err)
        }
    }
}

fn read_into_buf<R: Read>(r: &mut R, buf: &mut VecDeque<u8>) -> std::io::Result<()> {
    let current_len = buf.len();
    buf.resize(buf.capacity(), 0);
    let target_buf = &mut buf.make_contiguous()[current_len..];
    match r.read(target_buf) {
        Ok(len) => {
            buf.resize(current_len + len, 0);
            if len == 0 {
                Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "EOF",
                ))
            } else {
                Ok(())
            }
        }
        Err(err) => {
            buf.resize(current_len, 0);

            if err.kind() == std::io::ErrorKind::WouldBlock {
                return Ok(());
            }
            Err(err)
        }
    }
}

/// A little helper to ensure that the Result returned by `f()`
/// is routed via a Sender
fn dispatch<T, F>(reply: Sender<T>, f: F, what: &str) -> anyhow::Result<bool>
where
    F: FnOnce() -> T,
    T: Send + Sync + 'static,
{
    if let Err(err) = reply.try_send(f()) {
        log::error!("{}: {:#}", what, err);
    }
    Ok(true)
}

#[cfg(windows)]
fn spawn_windows_proxy_command(command: &str) -> anyhow::Result<(Socket, KillOnDropChild)> {
    use std::os::windows::process::CommandExt;

    let mut cmd =
        std::process::Command::new(std::env::var_os("COMSPEC").unwrap_or_else(|| "cmd".into()));
    // /s removes the outer quote pair. Pass the command verbatim so Rust
    // doesn't backslash-escape the quotes that CMD must interpret itself.
    cmd.creation_flags(0x08000000) // CREATE_NO_WINDOW
        .args(["/d", "/s", "/c"])
        .raw_arg(format!("\"{command}\""));
    spawn_piped_proxy(cmd).context("spawning ProxyCommand")
}

#[cfg(windows)]
fn proxy_socket_pair() -> anyhow::Result<(Socket, Socket)> {
    use std::net::{TcpListener, TcpStream};

    // filedescriptor's Windows socketpair uses synchronous handles. A blocking
    // read on one thread can then prevent the other from writing the SSH banner.
    // std creates overlapped sockets so both directions can progress independently.
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let peer = TcpStream::connect(listener.local_addr()?)?;
    let (local, addr) = listener.accept()?;
    anyhow::ensure!(addr == peer.local_addr()?, "Unexpected proxy socket peer");
    local.set_nodelay(true)?;
    peer.set_nodelay(true)?;
    Ok((local.into(), peer.into()))
}

#[cfg(unix)]
fn proxy_socket_pair() -> anyhow::Result<(Socket, Socket)> {
    let (local, peer) = socketpair()?;
    Ok((socket_from_descriptor(local), socket_from_descriptor(peer)))
}

/// Windows OpenSSH and Node expect pipes for stdio, while the SSH backends
/// need a socket. Keep stderr out of the binary stream in both directions.
fn spawn_piped_proxy(mut cmd: std::process::Command) -> anyhow::Result<(Socket, KillOnDropChild)> {
    use std::io::copy;
    use std::net::Shutdown;
    use std::process::Stdio;

    let (local, mut output) = proxy_socket_pair()?;
    let mut input = output.try_clone()?;
    let mut child = KillOnDropChild(
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()?,
    );
    let mut stdin = child.0.stdin.take().unwrap();
    let mut stdout = child.0.stdout.take().unwrap();
    std::thread::Builder::new()
        .name("proxy-stdin".into())
        .spawn(move || {
            let _ = copy(&mut input, &mut stdin);
        })?;
    std::thread::Builder::new()
        .name("proxy-stdout".into())
        .spawn(move || {
            let _ = copy(&mut stdout, &mut output);
            let _ = output.shutdown(Shutdown::Both);
        })?;
    Ok((local, child))
}

#[cfg(all(test, windows))]
mod windows_proxy_tests {
    use super::*;

    #[test]
    fn proxy_exit_delivers_banner_then_eof() -> anyhow::Result<()> {
        let (mut socket, _child) = spawn_windows_proxy_command("echo SSH-2.0-test")?;
        socket.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut banner = Vec::new();
        socket.read_to_end(&mut banner)?;
        assert_eq!(banner, b"SSH-2.0-test\r\n");
        Ok(())
    }

    #[test]
    fn proxy_preserves_cmd_quotes() -> anyhow::Result<()> {
        let (mut socket, _child) = spawn_windows_proxy_command(r#"echo "TAP adapter""#)?;
        socket.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut echoed = String::new();
        socket.read_to_string(&mut echoed)?;
        assert_eq!(echoed, "\"TAP adapter\"\r\n");
        Ok(())
    }

    #[test]
    #[ignore = "requires node.exe on PATH"]
    fn node_proxy_round_trips_binary_data_over_pipes() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let script = dir.path().join("TAP adapter.js");
        std::fs::write(&script, include_bytes!("../tests/fixtures/proxy.js"))?;
        for node in ["node", r#""node.exe""#] {
            let mut config = crate::Config::new();
            config.add_config_string(&format!(
                r#"ProxyCommand {} "{}" "TAP interface""#,
                node,
                script.display()
            ));
            check_node_proxy(&config.for_host("example")["proxycommand"])?;
        }
        Ok(())
    }

    fn check_node_proxy(command: &str) -> anyhow::Result<()> {
        let (mut socket, _child) = spawn_windows_proxy_command(command)?;
        let timeout = Some(Duration::from_secs(10));
        socket.set_read_timeout(timeout)?;
        socket.set_write_timeout(timeout)?;
        let banner = b"SSH-2.0-OpenSSH_8.8\r\n";
        let mut received = vec![0; banner.len()];
        socket.read_exact(&mut received)?;
        assert_eq!(received, banner);

        let data: Vec<u8> = (0..=255).cycle().take(65536).collect();
        socket.write_all(&data)?;
        socket.shutdown(std::net::Shutdown::Write)?;
        let mut echoed = Vec::new();
        socket.read_to_end(&mut echoed)?;
        assert_eq!(echoed.len(), data.len());
        assert_eq!(echoed, data);
        Ok(())
    }
}

fn socket_from_descriptor(fd: FileDescriptor) -> Socket {
    #[cfg(unix)]
    {
        use std::os::fd::{FromRawFd, IntoRawFd};
        unsafe { Socket::from_raw_fd(fd.into_raw_fd()) }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::{FromRawSocket, IntoRawSocket};
        unsafe { Socket::from_raw_socket(fd.into_raw_socket()) }
    }
}

/// A little helper to ensure the Child process is killed on Drop.
struct KillOnDropChild(std::process::Child);

impl Drop for KillOnDropChild {
    fn drop(&mut self) {
        if let Err(err) = self.0.kill() {
            log::error!("Error killing ProxyCommand: {}", err);
        }
        if let Err(err) = self.0.wait() {
            log::error!("Error waiting for ProxyCommand to finish: {}", err);
        }
    }
}
