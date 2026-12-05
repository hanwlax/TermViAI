//! A single OpenSSH stdio forwarding hop. Credentials and host-key checks for
//! the gateway belong to the local OpenSSH client, independently of the target.
use crate::ConfigMap;
use anyhow::{ensure, Context};
use std::process::Command;

pub const CONFIG_KEY: &str = "termviai_jump_host";

#[derive(Debug, PartialEq)]
pub struct JumpHost<'a> {
    pub address: &'a str,
    username: Option<&'a str>,
    port: Option<u16>,
}

impl<'a> JumpHost<'a> {
    pub fn parse(value: &'a str) -> anyhow::Result<Self> {
        let (username, endpoint) = match value.split_once('@') {
            Some((name, endpoint)) => {
                ensure!(
                    !name.is_empty()
                        && name
                            .chars()
                            .all(|c| c.is_alphanumeric() || "._-\\".contains(c)),
                    "Enter a valid jump host username."
                );
                (Some(name), endpoint)
            }
            None => (None, value),
        };
        let (address, port) = if let Some(rest) = endpoint.strip_prefix('[') {
            let (ip, suffix) = rest
                .split_once(']')
                .context("Close the IPv6 address with ].")?;
            ip.parse::<std::net::Ipv6Addr>()
                .context("Enter a valid IPv6 jump host address.")?;
            let port = if suffix.is_empty() {
                None
            } else {
                Some(suffix.strip_prefix(':').context("Use [IPv6]:port.")?)
            };
            (ip, port)
        } else if endpoint.parse::<std::net::Ipv6Addr>().is_ok() {
            (endpoint, None)
        } else {
            let (address, port) = endpoint
                .split_once(':')
                .map_or((endpoint, None), |(h, p)| (h, Some(p)));
            ensure!(
                !address.is_empty()
                    && !address.starts_with('-')
                    && address
                        .chars()
                        .all(|c| c.is_alphanumeric() || ".-_".contains(c)),
                "Enter an SSH alias, hostname or IP address."
            );
            (address, port)
        };
        let port = port
            .map(|p| {
                p.parse::<u16>()
                    .ok()
                    .filter(|p| *p > 0)
                    .context("Jump host port must be between 1 and 65535.")
            })
            .transpose()?;
        Ok(Self {
            address,
            username,
            port,
        })
    }

    pub(crate) fn command(
        &self,
        destination: &str,
        port: u16,
        config: &ConfigMap,
    ) -> anyhow::Result<Command> {
        // OpenSSH expands percent tokens in -W, so accept only a literal destination.
        ensure!(
            destination.parse::<std::net::Ipv6Addr>().is_ok()
                || (!destination.is_empty()
                    && destination
                        .chars()
                        .all(|c| c.is_alphanumeric() || ".-_".contains(c))),
            "Enter a hostname or IP address reachable from the jump host."
        );
        #[cfg(windows)]
        let mut cmd = {
            use std::os::windows::process::CommandExt;
            let root =
                std::env::var_os("SystemRoot").context("Windows system directory unavailable")?;
            let mut cmd =
                Command::new(std::path::PathBuf::from(root).join("System32/OpenSSH/ssh.exe"));
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
            cmd
        };
        #[cfg(not(windows))]
        let mut cmd = Command::new("ssh");
        let timeout = config
            .get("connecttimeout")
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|s| *s > 0)
            .unwrap_or(15);
        cmd.args(["-T", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes"])
            .arg(format!("-oConnectTimeout={timeout}"))
            .arg("-W")
            .arg(format!("[{destination}]:{port}"));
        if let Some(user) = self.username {
            cmd.args(["-l", user]);
        }
        if let Some(port) = self.port {
            cmd.arg("-p").arg(port.to_string());
        }
        cmd.arg("--").arg(self.address);
        Ok(cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alias_inherits_openssh_settings_and_explicit_values_are_separate_arguments() {
        let alias = JumpHost::parse("lab-gateway").unwrap();
        assert_eq!((alias.username, alias.port), (None, None));
        let jump = JumpHost::parse("alice@[2001:db8::1]:2201").unwrap();
        let cmd = jump.command("fd00::2", 2222, &ConfigMap::new()).unwrap();
        let args: Vec<_> = cmd.get_args().map(|v| v.to_str().unwrap()).collect();
        assert!(args.ends_with(&[
            "-W",
            "[fd00::2]:2222",
            "-l",
            "alice",
            "-p",
            "2201",
            "--",
            "2001:db8::1"
        ]));
        assert!(alias.command("%h", 22, &ConfigMap::new()).is_err());
    }

    #[test]
    fn rejects_invalid_jump_host_specs() {
        for value in [
            "",
            "a@b@c",
            "@gateway",
            "-oProxyCommand",
            "host:0",
            "host:65536",
            "host:",
            "host -v",
            "[::1]bad",
            "ssh://gateway",
            "a,b",
        ] {
            assert!(JumpHost::parse(value).is_err(), "{}", value);
        }
    }
}
