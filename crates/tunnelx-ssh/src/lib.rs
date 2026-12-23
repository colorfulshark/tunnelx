//! One SSH transport per tunnel. Only the daemon owns the transport.
#![forbid(unsafe_code)]
use russh::{
    client,
    keys::{HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
};
use std::{
    net::{Shutdown, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{net::TcpStream, sync::mpsc};
use zeroize::Zeroizing;

/// Authentication material supplied by a credential store. Never logged.
pub enum Credentials {
    Password(Zeroizing<String>),
    Key {
        pem: Zeroizing<String>,
        passphrase: Option<Zeroizing<String>>,
    },
}

/// Stable errors deliberately omit transport messages and credential contents.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    #[error("SSH_HOSTKEY_UNKNOWN")]
    Unknown,
    #[error("SSH_HOSTKEY_MISMATCH")]
    Mismatch,
    #[error("SSH_CONNECTION_FAILED")]
    Transport,
    #[error("SSH_AUTH_FAILED")]
    Auth,
    #[error("SSH_CHANNEL_OPEN_FAILED")]
    Channel,
    #[error("REMOTE_FORWARD_DENIED")]
    Denied,
}
impl From<russh::Error> for Error {
    fn from(_: russh::Error) -> Self {
        Self::Transport
    }
}

type Stream = russh::ChannelStream<client::Msg>;
struct Handler {
    pin: Option<String>,
    remote: Option<SocketAddr>,
    incoming: mpsc::Sender<(Stream, SocketAddr)>,
    changed: Arc<AtomicBool>,
}

fn verify(pin: Option<&str>, actual: &str) -> Result<bool, Error> {
    match pin {
        None => Err(Error::Unknown),
        Some(expected) if expected == actual => Ok(true),
        _ => Err(Error::Mismatch),
    }
}

impl client::Handler for Handler {
    type Error = Error;
    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            return Err(Error::Mismatch);
        };
        verify(
            self.pin.as_deref(),
            &key.fingerprint(HashAlg::Sha256).to_string(),
        )
    }

    async fn check_server_key_rekey(
        &mut self,
        key: client::RekeyServerKey<'_>,
    ) -> Result<bool, Error> {
        if key.presented != key.previous {
            self.changed.store(true, Ordering::Release);
            return Err(Error::Mismatch);
        }
        self.check_server_key(key.presented).await
    }

    // Never wait for a consumer in this callback. The SSH loop must remain
    // free to service direct-tcpip requests from the SOCKS worker.
    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        address: &str,
        port: u32,
        origin: &str,
        origin_port: u32,
        reply: client::ChannelOpenHandle,
        _: &mut client::Session,
    ) -> Result<(), Error> {
        let Some(bind) = self.remote else {
            return Ok(());
        };
        let (Ok(ip), Ok(source), Ok(source_port)) = (
            address.parse::<std::net::IpAddr>(),
            origin.parse::<std::net::IpAddr>(),
            u16::try_from(origin_port),
        ) else {
            return Ok(());
        };
        if port != u32::from(bind.port())
            || (!bind.ip().is_unspecified() && bind.ip() != ip)
            || (bind.ip().is_loopback() && !source.is_loopback())
            || source_port == 0
        {
            return Ok(());
        }
        if let Ok(slot) = self.incoming.try_reserve() {
            reply.accept().await;
            slot.send((channel.into_stream(), SocketAddr::new(source, source_port)));
        }
        Ok(())
    }
}

// russh spawns its transport during key exchange. Closing a duplicate socket
// also cancels that transport if the connect/authenticate future is dropped.
struct Transport(std::net::TcpStream);
impl Drop for Transport {
    fn drop(&mut self) {
        let _ = self.0.shutdown(Shutdown::Both);
    }
}

/// Authenticated channel factory shared only by workers of the same tunnel.
#[derive(Clone)]
pub struct Channels(Arc<client::Handle<Handler>>);
impl Channels {
    /// Forward the original host name unchanged for server-side resolution.
    pub async fn direct(
        &self,
        host: &str,
        port: u16,
        origin: SocketAddr,
    ) -> Result<impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + use<>, Error>
    {
        self.0
            .channel_open_direct_tcpip(
                host,
                port.into(),
                origin.ip().to_string(),
                origin.port().into(),
            )
            .await
            .map(|channel| channel.into_stream())
            .map_err(|_| Error::Channel)
    }
}

/// Session lifetime guard and bounded queue for server-initiated channels.
pub struct Connection {
    handle: Arc<client::Handle<Handler>>,
    incoming: mpsc::Receiver<(Stream, SocketAddr)>,
    changed: Arc<AtomicBool>,
    _transport: Transport,
}

impl Connection {
    /// Complete key exchange and verify the pinned SHA256 host key before authentication.
    pub async fn connect(
        host: &str,
        port: u16,
        pin: Option<String>,
        remote: Option<SocketAddr>,
        keepalive: u64,
    ) -> Result<Self, Error> {
        let mut config = client::Config::default();
        config.keepalive_interval = Some(Duration::from_secs(keepalive));
        config.keepalive_max = 3;
        config.max_channels = 128;
        config.window_size = 512 * 1024;
        let (sender, incoming) = mpsc::channel(16);
        let changed = Arc::new(AtomicBool::new(false));
        let handler = Handler {
            pin,
            remote,
            incoming: sender,
            changed: changed.clone(),
        };
        let socket = TcpStream::connect((host, port))
            .await
            .and_then(TcpStream::into_std)
            .map_err(|_| Error::Transport)?;
        let guard = Transport(socket.try_clone().map_err(|_| Error::Transport)?);
        let socket = TcpStream::from_std(socket).map_err(|_| Error::Transport)?;
        let handle = client::connect_stream(Arc::new(config), socket, handler).await?;
        Ok(Self {
            handle: Arc::new(handle),
            incoming,
            changed,
            _transport: guard,
        })
    }

    /// Authenticate before sharing the handle with forwarding tasks.
    pub async fn authenticate(
        &mut self,
        user: &str,
        credentials: Credentials,
    ) -> Result<(), Error> {
        let handle = Arc::get_mut(&mut self.handle).ok_or(Error::Auth)?;
        let result = match credentials {
            Credentials::Password(password) => {
                handle
                    .authenticate_password(user, password.as_str())
                    .await?
            }
            Credentials::Key { pem, passphrase } => {
                // Blocking key decoding may outlive a cancelled authentication.
                // Keep its permit until the actual computation finishes.
                static KEY_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
                let permit = KEY_SLOTS.acquire().await.map_err(|_| Error::Auth)?;
                let key = tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    russh::keys::decode_secret_key(&pem, passphrase.as_ref().map(|p| p.as_str()))
                })
                .await
                .map_err(|_| Error::Auth)?
                .map_err(|_| Error::Auth)?;
                handle
                    .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), None))
                    .await?
            }
        };
        if result.success() {
            Ok(())
        } else {
            Err(Error::Auth)
        }
    }

    /// Request a fixed remote port. Preserve explicit sshd policy denials.
    pub async fn listen(&self, bind: SocketAddr) -> Result<(), Error> {
        self.handle
            .tcpip_forward(bind.ip().to_string(), bind.port().into())
            .await
            .map(|_| ())
            .map_err(|err| match err {
                russh::Error::RequestDenied => Error::Denied,
                _ => Error::Transport,
            })
    }
    /// Clone the authenticated handle for independent channels.
    pub fn channels(&self) -> Channels {
        Channels(self.handle.clone())
    }

    /// Closed queue signals loss of the SSH session, including on local tunnels.
    pub async fn incoming(
        &mut self,
    ) -> Result<
        (
            impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + use<>,
            SocketAddr,
        ),
        Error,
    > {
        self.incoming.recv().await.ok_or_else(|| {
            if self.changed.load(Ordering::Acquire) {
                Error::Mismatch
            } else {
                Error::Transport
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_explicit_pin_matches() {
        assert_eq!(verify(None, "new"), Err(Error::Unknown));
        assert_eq!(verify(Some("old"), "new"), Err(Error::Mismatch));
        assert_eq!(verify(Some("new"), "new"), Ok(true));
    }
}
