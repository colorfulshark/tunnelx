#![forbid(unsafe_code)]
//! JSON-RPC 2.0 over a same-user Unix socket. One NDJSON exchange per connection.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io,
    os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
};
use tunnelx_core::State;

const VERSION: u32 = 1;
const LIMIT: u64 = 65536;

/// Snapshot returned for status and lifecycle operations.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Status {
    pub id: String,
    pub state: State,
    pub retries: u32,
    pub running_since_unix: Option<u64>,
    pub error: Option<String>,
}

/// Shared command vocabulary.
#[derive(Debug, PartialEq)]
pub enum Command {
    Status,
    Start(String),
    Stop(String),
    Restart(String),
    StartAll,
    StopAll,
}

#[derive(Serialize, Deserialize)]
struct Request {
    jsonrpc: String,
    id: u64,
    method: String,
    params: Params,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    api_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
}

/// Versioned state snapshot.
#[derive(Serialize, Deserialize)]
pub struct Snapshot {
    pub api_version: u32,
    pub tunnels: Vec<Status>,
}
/// Successful RPC response.
#[derive(Serialize, Deserialize)]
pub struct Success {
    jsonrpc: String,
    id: u64,
    result: Snapshot,
}
/// Unsuccessful RPC response. Parse errors have a null id.
#[derive(Serialize, Deserialize, Debug)]
pub struct Failure {
    jsonrpc: String,
    id: Option<u64>,
    pub error: RpcError,
}
/// Public error, with no request content.
#[derive(Serialize, Deserialize, Debug)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
}
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Response {
    Success(Success),
    Failure(Failure),
}

fn failure(id: Option<u64>, code: i32, message: &str) -> Failure {
    Failure {
        jsonrpc: "2.0".into(),
        id,
        error: RpcError {
            code,
            message: message.into(),
        },
    }
}

/// Reject invalid requests before dispatch to the manager.
pub fn decode(bytes: &[u8]) -> Result<(u64, Command), Failure> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| failure(None, -32700, "Parse error"))?;
    let id = value.get("id").and_then(|v| v.as_u64());
    let request: Request =
        serde_json::from_value(value).map_err(|_| failure(id, -32600, "Invalid request"))?;
    if request.jsonrpc != "2.0" {
        return Err(failure(id, -32600, "Invalid request"));
    }
    if request.params.api_version != VERSION {
        return Err(failure(id, -32001, "Incompatible API version"));
    }
    if request
        .params
        .id
        .as_ref()
        .is_some_and(|s| !(1..=64).contains(&s.len()))
    {
        return Err(failure(id, -32602, "Invalid params"));
    }
    let command = match (request.method.as_str(), request.params.id) {
        ("tunnel.start_all", None) => Command::StartAll,
        ("tunnel.stop_all", None) => Command::StopAll,
        ("status.snapshot", None) => Command::Status,
        ("tunnel.start", Some(t)) => Command::Start(t),
        ("tunnel.stop", Some(t)) => Command::Stop(t),
        ("tunnel.restart", Some(t)) => Command::Restart(t),
        (
            "status.snapshot" | "tunnel.start_all" | "tunnel.stop_all" | "tunnel.start"
            | "tunnel.stop" | "tunnel.restart",
            _,
        ) => {
            return Err(failure(id, -32602, "Invalid params"));
        }
        _ => return Err(failure(id, -32601, "Method not found")),
    };
    Ok((request.id, command))
}

/// Bound memory even if a peer omits the delimiter.
pub async fn read_frame(reader: impl AsyncRead + Unpin) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    BufReader::new(reader.take(LIMIT))
        .read_until(b'\n', &mut bytes)
        .await?;
    if bytes.last() != Some(&b'\n') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}
async fn send(stream: &mut UnixStream, value: &impl Serialize) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    if bytes.len() as u64 > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    stream.write_all(&bytes).await
}

/// Send either a dispatch error or the current state.
pub async fn respond(
    stream: &mut UnixStream,
    request: Result<(u64, Result<Vec<Status>, &str>), Failure>,
) -> io::Result<()> {
    let response = match request {
        Ok((id, Ok(tunnels))) => Response::Success(Success {
            jsonrpc: "2.0".into(),
            id,
            result: Snapshot {
                api_version: VERSION,
                tunnels,
            },
        }),
        Ok((id, Err(message))) => Response::Failure(failure(Some(id), -32000, message)),
        Err(error) => Response::Failure(error),
    };
    send(stream, &response).await
}

fn uid() -> u32 {
    rustix::process::geteuid().as_raw()
}
fn authorize(stream: &UnixStream) -> io::Result<()> {
    if stream.peer_cred()?.uid() != uid() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}
/// Choose a private runtime directory, also on headless systems without XDG.
pub fn socket_path(path: Option<PathBuf>) -> PathBuf {
    path.unwrap_or_else(|| {
        std::env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .map(|base| base.join("tunnelx"))
            .unwrap_or_else(|| PathBuf::from(format!("/tmp/tunnelx-{}", uid())))
            .join("control.sock")
    })
}
fn check_path(path: &Path, create: bool) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    if create && !dir.exists() {
        fs::DirBuilder::new().mode(0o700).create(dir)?
    }
    let meta = dir.symlink_metadata()?;
    if !meta.is_dir() || meta.uid() != uid() || meta.mode() & 0o077 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if !create || path.symlink_metadata().is_ok() {
        let meta = path.symlink_metadata()?;
        if !meta.file_type().is_socket() || meta.uid() != uid() || meta.mode() & 0o077 != 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}

/// Hold an exclusive lock across stale-socket cleanup, bind, and shutdown.
pub struct Server {
    listener: UnixListener,
    path: PathBuf,
    _lock: File,
}
impl Server {
    /// Refuse insecure directories and concurrent daemon instances.
    pub fn bind(path: PathBuf) -> io::Result<Self> {
        check_path(&path, true)?;
        let mut name = path.as_os_str().to_owned();
        name.push(".lock");
        let lock = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(name)?;
        lock.try_lock()?;
        if path.exists() {
            // A different same-user service need not participate in our lock.
            match std::os::unix::net::UnixStream::connect(&path) {
                Ok(_) => return Err(io::ErrorKind::AddrInUse.into()),
                Err(err) if err.kind() == io::ErrorKind::ConnectionRefused => {
                    fs::remove_file(&path)?
                }
                Err(err) => return Err(err),
            }
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(Self {
            listener,
            path,
            _lock: lock,
        })
    }
    /// Check the kernel-reported UID before processing request bytes.
    pub async fn accept(&self) -> io::Result<UnixStream> {
        let (stream, _) = self.listener.accept().await?;
        authorize(&stream)?;
        Ok(stream)
    }
}
impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Perform one version-checked exchange, authenticating the server UID.
pub async fn call(path: &Path, command: Command) -> io::Result<Snapshot> {
    check_path(path, false)?;
    let mut stream = UnixStream::connect(path).await?;
    authorize(&stream)?;
    let (method, id) = match command {
        Command::Status => ("status.snapshot", None),
        Command::StartAll => ("tunnel.start_all", None),
        Command::StopAll => ("tunnel.stop_all", None),
        Command::Start(t) => ("tunnel.start", Some(t)),
        Command::Stop(t) => ("tunnel.stop", Some(t)),
        Command::Restart(t) => ("tunnel.restart", Some(t)),
    };
    send(
        &mut stream,
        &Request {
            jsonrpc: "2.0".into(),
            id: 1,
            method: method.into(),
            params: Params {
                api_version: VERSION,
                id,
            },
        },
    )
    .await?;
    match serde_json::from_slice(&read_frame(&mut stream).await?)? {
        Response::Failure(f) if f.jsonrpc == "2.0" && f.id == Some(1) => {
            Err(io::Error::other(f.error.message))
        }
        Response::Success(s)
            if s.jsonrpc == "2.0" && s.id == 1 && s.result.api_version == VERSION =>
        {
            Ok(s.result)
        }
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}
