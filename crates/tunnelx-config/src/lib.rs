#![forbid(unsafe_code)]
//! Strict version-one schema. Never forward TOML parser diagnostics containing input.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::Read,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
};
use tunnelx_core::{Destination, TunnelKind, valid_host};

/// Configuration errors contain no fragments of the user's input.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("CONFIG_INVALID: {0}")]
    Invalid(&'static str),
    #[error("CONFIG_INVALID: cannot read configuration")]
    Read,
}
use Error::Invalid;

/// Validated immutable startup snapshot.
pub struct Config {
    pub servers: BTreeMap<String, Server>,
    pub tunnels: BTreeMap<String, Tunnel>,
}

/// Authentication references, never password or key contents.
#[derive(Clone)]
pub enum Auth {
    Password(String),
    PublicKey {
        path: PathBuf,
        passphrase: Option<String>,
    },
}

/// Connection parameters. A missing fingerprint always fails during key exchange.
#[derive(Clone)]
pub struct Server {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: Auth,
    pub host_key_sha256: Option<String>,
    pub connect_timeout_secs: u64,
    pub keepalive_interval_secs: u64,
}

/// One independent tunnel and its reconnect policy.
#[derive(Clone)]
pub struct Tunnel {
    pub server: String,
    pub kind: TunnelKind,
    pub enabled: bool,
    pub auto_start: bool,
    pub auto_reconnect: bool,
    pub max_retries: Option<u32>,
}

/// Versioned configuration exchanged with authorized desktop clients.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub version: u32,
    pub servers: BTreeMap<String, Profile>,
    pub tunnels: BTreeMap<String, Rule>,
}
/// Server settings containing references only.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    name: Option<String>,
    host: String,
    port: Option<u16>,
    username: String,
    auth: Method,
    private_key_file: Option<PathBuf>,
    password_secret_ref: Option<String>,
    passphrase_secret_ref: Option<String>,
    known_hosts_policy: Option<String>,
    host_key_sha256: Option<String>,
    connect_timeout_secs: Option<u64>,
    keepalive_interval_secs: Option<u64>,
}
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Method {
    Password,
    PublicKey,
}
/// A tunnel before validation and conversion to a typed forwarding mode.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    name: Option<String>,
    server: String,
    #[serde(rename = "type")]
    mode: Mode,
    listen: Listen,
    destination: Option<Destination>,
    enabled: Option<bool>,
    auto_start: Option<bool>,
    auto_reconnect: Option<bool>,
    max_retries: Option<u32>,
}
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    LocalTcp,
    RemoteTcp,
    LocalSocks5,
    RemoteSocks5,
}
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Listen {
    host: Option<IpAddr>,
    port: u16,
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && !id.starts_with('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

impl Profile {
    fn validate(self) -> Result<Server, Error> {
        check_name(&self.name)?;
        let port = self.port.unwrap_or(22);
        let timeout = self.connect_timeout_secs.unwrap_or(15);
        let keepalive = self.keepalive_interval_secs.unwrap_or(30);
        if !valid_host(&self.host)
            || port == 0
            || !(1..=255).contains(&self.username.len())
            || self.username.contains(char::is_control)
            || !(1..=300).contains(&timeout)
            || !(1..=3600).contains(&keepalive)
        {
            return Err(Invalid("server address, user or timeout"));
        }
        if self
            .known_hosts_policy
            .as_deref()
            .is_some_and(|p| p != "strict")
            || self.host_key_sha256.as_ref().is_some_and(|p| {
                !p.strip_prefix("SHA256:").is_some_and(|s| {
                    s.len() == 43
                        && s.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"+/".contains(&b))
                })
            })
        {
            return Err(Invalid("strict SHA256 host key required"));
        }
        let auth = match (
            self.auth,
            self.password_secret_ref,
            self.private_key_file,
            self.passphrase_secret_ref,
        ) {
            (Method::Password, Some(reference), None, None) if valid_id(&reference) => {
                Auth::Password(reference)
            }
            (Method::PublicKey, None, Some(path), passphrase)
                if path.is_absolute() && passphrase.as_deref().is_none_or(valid_id) =>
            {
                Auth::PublicKey { path, passphrase }
            }
            _ => return Err(Invalid("authentication references or private key path")),
        };
        Ok(Server {
            host: self.host,
            port,
            username: self.username,
            auth,
            host_key_sha256: self.host_key_sha256,
            connect_timeout_secs: timeout,
            keepalive_interval_secs: keepalive,
        })
    }
}
impl Rule {
    fn validate(self) -> Result<Tunnel, Error> {
        check_name(&self.name)?;
        let listen = SocketAddr::new(
            self.listen.host.unwrap_or(Ipv4Addr::LOCALHOST.into()),
            self.listen.port,
        );
        if listen.port() == 0
            || self
                .destination
                .as_ref()
                .is_some_and(|d| d.port == 0 || !valid_host(&d.host))
        {
            return Err(Invalid("invalid listen or destination endpoint"));
        }
        let kind = match (self.mode, self.destination) {
            (Mode::LocalTcp, Some(d)) => TunnelKind::LocalTcp(listen, d),
            (Mode::RemoteTcp, Some(d)) => TunnelKind::RemoteTcp(listen, d),
            (Mode::LocalSocks5, None) if listen.ip().is_loopback() => {
                TunnelKind::LocalSocks5(listen)
            }
            (Mode::RemoteSocks5, None) if listen.ip().is_loopback() => {
                TunnelKind::RemoteSocks5(listen)
            }
            _ => {
                return Err(Invalid(
                    "TCP requires a destination; SOCKS5 requires loopback and no destination",
                ));
            }
        };
        Ok(Tunnel {
            server: self.server,
            kind,
            enabled: self.enabled.unwrap_or(true),
            auto_start: self.auto_start.unwrap_or(false),
            auto_reconnect: self.auto_reconnect.unwrap_or(true),
            max_retries: self.max_retries,
        })
    }
}

const MAX_BYTES: usize = 1024 * 1024;
/// Validate the whole configuration before opening any sockets.
pub fn parse(text: &str) -> Result<Config, Error> {
    if text.len() > MAX_BYTES {
        return Err(Invalid("file exceeds 1 MiB"));
    }
    let doc: Document = toml::from_str(text)
        .map_err(|_| Invalid("TOML syntax, unexpected field or missing value"))?;
    doc.validate()
}
impl Document {
    /// Validate IPC edits using the same rules as startup.
    pub fn validate(&self) -> Result<Config, Error> {
        let doc = self.clone();
        if doc.version != 1 || doc.servers.len() > 128 || doc.tunnels.len() > 128 {
            return Err(Invalid("version or entry count"));
        }
        let mut servers = BTreeMap::new();
        for (id, profile) in doc.servers {
            if !valid_id(&id) {
                return Err(Invalid("server id"));
            }
            servers.insert(id, profile.validate()?);
        }
        let mut tunnels = BTreeMap::new();
        for (id, rule) in doc.tunnels {
            if !valid_id(&id) || !servers.contains_key(&rule.server) {
                return Err(Invalid("tunnel id or server reference"));
            }
            tunnels.insert(id, rule.validate()?);
        }
        Ok(Config { servers, tunnels })
    }
}

/// Load a bounded configuration file.
pub fn load(path: &Path) -> Result<Config, Error> {
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(|_| Error::Read)?
        .take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| Error::Read)?;
    parse(&text)
}

fn check_name(name: &Option<String>) -> Result<(), Error> {
    if name
        .as_ref()
        .is_some_and(|s| s.len() > 256 || s.contains(char::is_control))
    {
        return Err(Invalid("display name"));
    }
    Ok(())
}
mod desktop;
pub use desktop::DesktopFile;

impl Rule {
    /// Whether the daemon accepts a manual start for this rule.
    pub fn enabled(&self) -> bool {
        self.enabled.unwrap_or(true)
    }
}
