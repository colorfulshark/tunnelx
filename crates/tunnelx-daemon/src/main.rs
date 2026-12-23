//! Linux daemon prototype. A single manager serializes lifecycle operations.
#![forbid(unsafe_code)]
use clap::Parser;
use std::{
    collections::BTreeMap,
    io,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    net::UnixStream,
    signal::unix::{SignalKind, signal},
    sync::{Semaphore, watch},
    task::JoinHandle,
    time::{sleep, timeout},
};
use tunnelx_config::{Auth, Config, Server, Tunnel};
use tunnelx_core::State;
use tunnelx_forward::Error as ForwardError;
use tunnelx_ipc::{self as ipc, Command, Status};
use tunnelx_secret::{self as secret, Store};
use tunnelx_ssh::{Connection, Credentials, Error as SshError};

#[cfg(test)]
mod tests;

#[derive(Parser)]
#[command(version, about = "Manage SSH tunnels in the foreground (Linux)")]
struct Options {
    /// Startup configuration
    #[arg(long, default_value = "/etc/tunnelx/config.toml")]
    config: PathBuf,
    /// Unix socket inside a private directory
    #[arg(long)]
    socket: Option<PathBuf>,
    /// Explicitly use owner-only files instead of systemd credentials
    #[arg(long)]
    credentials_dir: Option<PathBuf>,
}

fn credentials(store: &Store, auth: &Auth) -> Result<Credentials, secret::Error> {
    match auth {
        Auth::Password(reference) => Ok(Credentials::Password(store.get(reference)?)),
        Auth::PublicKey { path, passphrase } => Ok(Credentials::Key {
            pem: secret::private_key(path)?,
            passphrase: passphrase.as_ref().map(|r| store.get(r)).transpose()?,
        }),
    }
}
fn backoff(attempt: u32, jitter: u32) -> Duration {
    Duration::from_millis(((1000u64 << attempt.min(6)) + u64::from(jitter % 251)).min(60000))
}
fn can_retry(error: &ForwardError, enabled: bool, max: Option<u32>, attempt: u32) -> bool {
    enabled
        && max.is_none_or(|m| attempt < m)
        && matches!(
            error,
            ForwardError::Timeout | ForwardError::Ssh(SshError::Transport)
        )
}

#[derive(Clone)]
struct Worker {
    server: Server,
    tunnel: Tunnel,
    store: Store,
    global: Arc<Semaphore>,
    status: watch::Sender<Status>,
}
impl Worker {
    fn transition(&self, state: State, retries: u32, error: Option<String>) {
        self.status.send_modify(|current| {
            tracing::info!(
                tunnel_id = %current.id,
                server_id = %self.tunnel.server,
                ?state,
                retry_attempt = retries,
                error_code = error.as_deref().unwrap_or(""),
                "state changed"
            );
            current.running_since_unix = (state == State::Running).then(|| {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
            });
            current.state = state;
            current.error = error;
            current.retries = retries;
        });
    }
    async fn attempt(&self, auth: Credentials, retries: u32) -> Result<(), ForwardError> {
        let profile = &self.server;
        let limit = Duration::from_secs(profile.connect_timeout_secs);
        let kind = self.tunnel.kind.clone();
        self.transition(State::Connecting, retries, None);
        let mut connection = timeout(
            limit,
            Connection::connect(
                &profile.host,
                profile.port,
                profile.host_key_sha256.clone(),
                kind.remote(),
                profile.keepalive_interval_secs,
            ),
        )
        .await
        .map_err(|_| ForwardError::Timeout)??;
        self.transition(State::Authenticating, retries, None);
        timeout(limit, connection.authenticate(&profile.username, auth))
            .await
            .map_err(|_| ForwardError::Timeout)??;
        self.transition(State::StartingForward, retries, None);
        tunnelx_forward::serve(connection, kind, self.global.clone(), limit, || {
            self.transition(State::Running, retries, None)
        })
        .await
    }
    async fn run(self) {
        let mut retries = 0;
        loop {
            let auth = match credentials(&self.store, &self.server.auth) {
                Ok(auth) => auth,
                Err(err) => {
                    self.transition(State::Failed, retries, Some(err.to_string()));
                    return;
                }
            };
            let Err(error) = self.attempt(auth, retries).await else {
                self.transition(State::Stopped, retries, None);
                return;
            };
            if !can_retry(
                &error,
                self.tunnel.auto_reconnect,
                self.tunnel.max_retries,
                retries,
            ) {
                self.transition(State::Failed, retries, Some(error.to_string()));
                return;
            }
            let jitter = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .subsec_nanos();
            let delay = backoff(retries, jitter);
            retries = retries.saturating_add(1);
            self.transition(State::Reconnecting, retries, Some(error.to_string()));
            sleep(delay).await;
        }
    }
}

struct Entry {
    worker: Worker,
    task: Option<JoinHandle<()>>,
}
impl Entry {
    fn start(&mut self) -> Result<(), &'static str> {
        if !self.worker.tunnel.enabled {
            return Err("Tunnel disabled");
        }
        if self.task.as_ref().is_some_and(|t| !t.is_finished()) {
            return Ok(());
        }
        self.worker.transition(State::Starting, 0, None);
        self.task = Some(tokio::spawn(self.worker.clone().run()));
        Ok(())
    }
    async fn stop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
            self.worker.transition(State::Stopping, 0, None);
            if let Err(err) = task.await
                && !err.is_cancelled()
            {
                tracing::error!("tunnel task failed");
            }
            self.worker.transition(State::Stopped, 0, None);
        }
    }
}

struct Manager(BTreeMap<String, Entry>);
impl Manager {
    fn new(config: Config, store: Store) -> Result<Self, &'static str> {
        let global = Arc::new(Semaphore::new(256));
        let mut entries = BTreeMap::new();
        for (id, tunnel) in config.tunnels {
            let server = config
                .servers
                .get(&tunnel.server)
                .ok_or("Unknown server")?
                .clone();
            if !tunnel.kind.listen().ip().is_loopback() {
                tracing::warn!(tunnel_id=%id,"non-loopback TCP listener configured")
            }
            let (status, _) = watch::channel(Status {
                id: id.clone(),
                state: State::Stopped,
                retries: 0,
                running_since_unix: None,
                error: None,
            });
            let worker = Worker {
                server,
                tunnel,
                store: store.clone(),
                global: global.clone(),
                status,
            };
            let mut entry = Entry { worker, task: None };
            if entry.worker.tunnel.enabled && entry.worker.tunnel.auto_start {
                entry.start()?
            }
            entries.insert(id, entry);
        }
        Ok(Self(entries))
    }

    async fn apply(&mut self, command: Command) -> Result<Vec<Status>, &'static str> {
        match command {
            Command::Status => {}
            Command::StartAll => {
                for entry in self.0.values_mut().filter(|e| e.worker.tunnel.enabled) {
                    entry.start()?
                }
            }
            Command::StopAll => {
                for entry in self.0.values_mut() {
                    entry.stop().await
                }
            }
            Command::Start(ref id) | Command::Stop(ref id) | Command::Restart(ref id) => {
                let entry = self.0.get_mut(id).ok_or("Unknown tunnel")?;
                if !matches!(command, Command::Start(_)) {
                    entry.stop().await
                }
                if !matches!(command, Command::Stop(_)) {
                    entry.start()?
                }
            }
        }
        Ok(self
            .0
            .values()
            .map(|e| e.worker.status.borrow().clone())
            .collect())
    }

    async fn handle(&mut self, mut stream: UnixStream) -> io::Result<()> {
        let limit = Duration::from_secs(2);
        let bytes = timeout(limit, ipc::read_frame(&mut stream)).await??;
        let response = match ipc::decode(&bytes) {
            Ok((id, command)) => Ok((id, self.apply(command).await)),
            Err(error) => Err(error),
        };
        timeout(limit, ipc::respond(&mut stream, response)).await?
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse();
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(io::stderr)
        .init();
    let config = tunnelx_config::load(&options.config).map_err(io::Error::other)?;
    let server = ipc::Server::bind(ipc::socket_path(options.socket))?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut manager = Manager::new(config, Store::new(options.credentials_dir))?;
    loop {
        tokio::select! {
            _=terminate.recv()=>break,
            _=interrupt.recv()=>break,
            stream=server.accept()=>match stream{
                Ok(stream)=>if manager.handle(stream).await.is_err(){tracing::warn!("invalid or incomplete IPC exchange")},
                Err(err) if err.kind()==io::ErrorKind::PermissionDenied=>tracing::warn!("IPC authorization denied"),
                Err(err)=>return Err(err.into()),
            }
        }
    }
    for entry in manager.0.values_mut() {
        entry.stop().await
    }
    Ok(())
}
