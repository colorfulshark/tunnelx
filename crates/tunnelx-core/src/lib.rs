#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};

/// Destination with DNS resolution deferred to the correct side of the tunnel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Destination {
    pub host: String,
    pub port: u16,
}

/// Accept IP literals and DNS labels, including ASCII IDNA representations.
pub fn valid_host(host: &str) -> bool {
    if host.parse::<IpAddr>().is_ok() {
        return true;
    }
    let name = host.strip_suffix('.').unwrap_or(host);
    name.len() <= 253
        && name.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
}

/// Only fixed TCP forwarding can carry a static destination.
#[derive(Clone, Debug)]
pub enum TunnelKind {
    LocalTcp(SocketAddr, Destination),
    RemoteTcp(SocketAddr, Destination),
    LocalSocks5(SocketAddr),
    RemoteSocks5(SocketAddr),
}

impl TunnelKind {
    /// Validated local or remote listener.
    pub fn listen(&self) -> SocketAddr {
        match self {
            Self::LocalTcp(a, _)
            | Self::RemoteTcp(a, _)
            | Self::LocalSocks5(a)
            | Self::RemoteSocks5(a) => *a,
        }
    }
    /// Only remote modes request a listener from sshd.
    pub fn remote(&self) -> Option<SocketAddr> {
        match self {
            Self::RemoteTcp(a, _) | Self::RemoteSocks5(a) => Some(*a),
            _ => None,
        }
    }
}

/// Daemon-owned lifecycle visible over IPC.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum State {
    Stopped,
    Starting,
    Connecting,
    Authenticating,
    StartingForward,
    Running,
    Reconnecting,
    Stopping,
    Failed,
}
