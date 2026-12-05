#[cfg(not(any(feature = "libssh-rs", feature = "ssh2")))]
compile_error!("Either libssh-rs or ssh2 must be enabled!");

mod auth;
mod channelwrap;
mod config;
pub mod credentials;
mod diagnostics;
pub use diagnostics::ConnectionDiagnostics;
mod dirwrap;
mod filewrap;
mod forward;
pub mod forward_network;
mod host;
pub mod jump_host;
pub mod known_hosts;
pub use forward::{
    RemoteForward, RemoteForwardSetup, RemoteForwardSetupUnavailable, RemoteListenerRefused,
};
mod pty;
mod session;
mod sessioninner;
mod sessionwrap;
mod sftp;
mod sftpwrap;

pub use auth::*;
pub use config::*;
pub use host::*;
pub use pty::*;
pub use session::*;
pub use sftp::error::*;
pub use sftp::types::*;
pub use sftp::*;

// NOTE: Re-exported as is exposed in a public API of this crate
pub use camino::{Utf8Path, Utf8PathBuf};
pub use filedescriptor::FileDescriptor;
pub use portable_pty::{Child, ChildKiller, MasterPty, PtySize};
