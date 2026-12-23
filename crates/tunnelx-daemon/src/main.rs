//! TunnelX daemon. A single manager serializes lifecycle operations.
#![forbid(unsafe_code)]
use clap::Parser;
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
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
#[command(version, about = "Manage SSH tunnels in the foreground")]
struct Options {
    /// Startup configuration
    #[arg(long)]
    config: Option<PathBuf>,
    /// Enable local configuration edits and use a private per-user config by default
    #[arg(long)]
    desktop: bool,
    /// Private Unix socket or Windows pipe name
    #[arg(long)]
    socket: Option<PathBuf>,
    /// Unix only: use owner-only files instead of systemd credentials or the desktop keyring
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
    history: History,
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
            let mut events = self.history.lock().unwrap_or_else(|p| p.into_inner());
            if events.len() == 200 {
                events.pop_front();
            }
            events.push_back(ipc::Event {
                time: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
                id: current.id.clone(),
                state,
                error: error.clone(),
                retries,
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
            // A locked desktop keychain can block. Limit simultaneous reads
            // even if a tunnel is stopped while the OS prompt is open.
            static READS: Semaphore = Semaphore::const_new(4);
            let Ok(permit) = READS.acquire().await else {
                return;
            };
            let store = self.store.clone();
            let method = self.server.auth.clone();
            let auth = match tokio::task::spawn_blocking(move || {
                let _permit = permit;
                credentials(&store, &method)
            })
            .await
            .unwrap_or(Err(secret::Error::Denied))
            {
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

type History = Arc<Mutex<VecDeque<ipc::Event>>>;

struct Manager {
    entries: BTreeMap<String, Entry>,
    history: History,
    global: Arc<Semaphore>,
    store: Store,
}
impl Manager {
    fn new(config: Config, store: Store) -> Result<Self, &'static str> {
        let mut manager = Self {
            entries: BTreeMap::new(),
            history: History::default(),
            global: Arc::new(Semaphore::new(256)),
            store,
        };
        manager.populate(config, true)?;
        Ok(manager)
    }

    fn populate(&mut self, config: Config, startup: bool) -> Result<(), &'static str> {
        for (id, tunnel) in config.tunnels {
            if self.entries.contains_key(&id) {
                continue;
            }
            let server = config
                .servers
                .get(&tunnel.server)
                .ok_or("Unknown server")?
                .clone();
            if !tunnel.kind.listen().ip().is_loopback() {
                tracing::warn!(tunnel_id=%id,"non-loopback TCP listener configured");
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
                store: self.store.clone(),
                global: self.global.clone(),
                status,
                history: self.history.clone(),
            };
            let mut entry = Entry { worker, task: None };
            if startup && entry.worker.tunnel.enabled && entry.worker.tunnel.auto_start {
                entry.start()?
            }
            self.entries.insert(id, entry);
        }
        Ok(())
    }

    /// Commit before swapping entries. Never tear down an unrelated session.
    fn replace(
        &mut self,
        file: &mut tunnelx_config::DesktopFile,
        edit: ipc::Edit,
    ) -> Result<(), &'static str> {
        if !file.editable() {
            return Err("CONFIG_READ_ONLY");
        }
        if file.revision() != edit.revision {
            return Err("CONFIG_CONFLICT");
        }
        let config = edit.document.validate().map_err(|_| "CONFIG_INVALID")?;
        let old = file.document();
        let mut changed = Vec::new();
        for (id, entry) in &self.entries {
            let server = &entry.worker.tunnel.server;
            if old.tunnels.get(id) != edit.document.tunnels.get(id)
                || old.servers.get(server) != edit.document.servers.get(server)
            {
                if entry.task.as_ref().is_some_and(|task| !task.is_finished()) {
                    return Err("TUNNEL_ACTIVE");
                }
                changed.push(id.clone());
            }
        }
        file.save(&edit.revision, edit.document)
            .map_err(|e| match e {
                tunnelx_config::Error::Invalid("configuration changed") => "CONFIG_CONFLICT",
                _ => "CONFIG_WRITE_FAILED",
            })?;
        for id in changed {
            self.entries.remove(&id);
        }
        self.populate(config, false)
    }

    async fn apply(&mut self, command: Command) -> Result<Vec<Status>, &'static str> {
        match command {
            Command::Status | Command::Desktop => {}
            Command::Replace(_) => return Err("Invalid command"),
            Command::StartAll => {
                for entry in self
                    .entries
                    .values_mut()
                    .filter(|e| e.worker.tunnel.enabled)
                {
                    entry.start()?
                }
            }
            Command::StopAll => {
                for entry in self.entries.values_mut() {
                    entry.stop().await
                }
            }
            Command::Start(ref id) | Command::Stop(ref id) | Command::Restart(ref id) => {
                let entry = self.entries.get_mut(id).ok_or("Unknown tunnel")?;
                if !matches!(command, Command::Start(_)) {
                    entry.stop().await
                }
                if !matches!(command, Command::Stop(_)) {
                    entry.start()?
                }
            }
        }
        Ok(self
            .entries
            .values()
            .map(|e| e.worker.status.borrow().clone())
            .collect())
    }

    async fn dispatch(
        &mut self,
        file: &mut tunnelx_config::DesktopFile,
        command: Command,
    ) -> Result<ipc::Snapshot, &'static str> {
        let include = matches!(command, Command::Desktop | Command::Replace(_));
        let command = if let Command::Replace(edit) = command {
            self.replace(file, *edit)?;
            Command::Status
        } else {
            command
        };
        let mut snapshot = ipc::Snapshot::new(self.apply(command).await?);
        if include {
            snapshot.desktop = Some(ipc::Desktop {
                document: file.document().clone(),
                editable: file.editable(),
                revision: file.revision(),
                path: file.path().display().to_string(),
                events: self
                    .history
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .iter()
                    .cloned()
                    .collect(),
            });
        }
        Ok(snapshot)
    }

    async fn handle(
        &mut self,
        mut stream: ipc::Stream,
        file: &mut tunnelx_config::DesktopFile,
    ) -> io::Result<()> {
        let limit = Duration::from_secs(2);
        let bytes = timeout(limit, ipc::read_request(&mut stream)).await??;
        let response = match ipc::decode(&bytes) {
            Ok((id, command)) => Ok((id, self.dispatch(file, command).await)),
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
    let path = match options.config {
        Some(path) => std::path::absolute(path)?,
        None if options.desktop => desktop_path()?,
        None => PathBuf::from("/etc/tunnelx/config.toml"),
    };
    let mut file =
        tunnelx_config::DesktopFile::open(path, options.desktop).map_err(io::Error::other)?;
    let config = file.document().validate().map_err(io::Error::other)?;
    let mut server = ipc::Server::bind(ipc::socket_path(options.socket))?;
    #[cfg(unix)]
    let shutdown = {
        use tokio::signal::unix::{SignalKind, signal};
        let mut terminate = signal(SignalKind::terminate())?;
        let mut interrupt = signal(SignalKind::interrupt())?;
        async move {
            tokio::select! {_=terminate.recv()=>{},_=interrupt.recv()=>{}}
            Ok::<_, io::Error>(())
        }
    };
    #[cfg(windows)]
    let shutdown = tokio::signal::ctrl_c();
    tokio::pin!(shutdown);
    #[cfg(windows)]
    if options.credentials_dir.is_some() {
        return Err("credentials-dir is only supported on Unix".into());
    }
    let store = if options.desktop && options.credentials_dir.is_none() {
        Store::desktop()
    } else {
        Store::new(options.credentials_dir)
    };
    let mut manager = Manager::new(config, store)?;
    loop {
        tokio::select! {
            result = &mut shutdown => {
                result?;
                break;
            },
            stream = server.accept() => match stream {
                Ok(stream) => if manager.handle(stream, &mut file).await.is_err() {
                    tracing::warn!("invalid or incomplete IPC exchange")
                },
                Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
                    tracing::warn!("IPC authorization denied")
                }
                Err(err) => return Err(err.into()),
            }
        }
    }
    for entry in manager.entries.values_mut() {
        entry.stop().await
    }
    Ok(())
}

fn desktop_path() -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")));
    #[cfg(target_os = "macos")]
    let base =
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join("Library/Application Support"));
    #[cfg(windows)]
    let base = std::env::var_os("APPDATA").map(PathBuf::from);
    Ok(base
        .ok_or(io::ErrorKind::NotFound)?
        .join("tunnelx/config.toml"))
}
