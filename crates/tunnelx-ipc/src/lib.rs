#![deny(unsafe_code)]
//! Same-user JSON-RPC 2.0. One NDJSON exchange per connection.
use serde::{Deserialize, Serialize};
use std::{io, path::Path};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
#[cfg(unix)]
#[path = "unix.rs"]
mod transport;
#[cfg(windows)]
#[path = "windows.rs"]
mod transport;
pub use transport::{Server, Stream, socket_path};
use tunnelx_config::Document;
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
#[derive(Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "action", content = "value", rename_all = "snake_case")]
pub enum Command {
    Desktop,
    Replace(Box<Edit>),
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
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    document: Option<Document>,
}

/// A versioned proposal. The daemon owns validation and persistence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub revision: String,
    pub document: Document,
}

/// Sanitized, bounded state history for desktop logs and notifications.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Event {
    pub time: u64,
    pub id: String,
    pub state: State,
    pub error: Option<String>,
    pub retries: u32,
}

/// Optional metadata, requested explicitly so CLI status remains compatible.
#[derive(Clone, Serialize, Deserialize)]
pub struct Desktop {
    pub document: Document,
    pub revision: String,
    pub editable: bool,
    pub path: String,
    pub events: Vec<Event>,
}

/// Versioned state snapshot.
#[derive(Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub api_version: u32,
    pub tunnels: Vec<Status>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop: Option<Desktop>,
}
impl Snapshot {
    /// Construct a status-only response.
    pub fn new(tunnels: Vec<Status>) -> Self {
        Self {
            api_version: VERSION,
            tunnels,
            desktop: None,
        }
    }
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
    let method = request.method.as_str();
    if method != "config.replace"
        && (request.params.revision.is_some() || request.params.document.is_some())
    {
        return Err(failure(id, -32602, "Invalid params"));
    }
    let command = match (method, request.params.id) {
        ("desktop.snapshot", None) => Command::Desktop,
        ("config.replace", None) => {
            let (Some(revision), Some(document)) =
                (request.params.revision, request.params.document)
            else {
                return Err(failure(id, -32602, "Invalid params"));
            };
            Command::Replace(Box::new(Edit { revision, document }))
        }
        ("tunnel.start_all", None) => Command::StartAll,
        ("tunnel.stop_all", None) => Command::StopAll,
        ("status.snapshot", None) => Command::Status,
        ("tunnel.start", Some(t)) => Command::Start(t),
        ("tunnel.stop", Some(t)) => Command::Stop(t),
        ("tunnel.restart", Some(t)) => Command::Restart(t),
        (
            "desktop.snapshot" | "config.replace" | "status.snapshot" | "tunnel.start_all"
            | "tunnel.stop_all" | "tunnel.start" | "tunnel.stop" | "tunnel.restart",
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
    read_bounded(reader, LIMIT).await
}
/// Desktop documents may exceed the legacy 64 KiB status frame.
pub async fn read_request(reader: impl AsyncRead + Unpin) -> io::Result<Vec<u8>> {
    read_bounded(reader, 4 * 1024 * 1024).await
}
async fn read_bounded(reader: impl AsyncRead + Unpin, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    BufReader::new(reader.take(limit))
        .read_until(b'\n', &mut bytes)
        .await?;
    if bytes.last() != Some(&b'\n') {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(bytes)
}
async fn send(stream: &mut (impl AsyncWrite + Unpin), value: &impl Serialize) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    if bytes.len() > 4 * 1024 * 1024 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    stream.write_all(&bytes).await
}

/// Send either a dispatch error or the current state.
pub async fn respond(
    stream: &mut (impl AsyncWrite + Unpin),
    request: Result<(u64, Result<Snapshot, &str>), Failure>,
) -> io::Result<()> {
    let response = match request {
        Ok((id, Ok(result))) => Response::Success(Success {
            jsonrpc: "2.0".into(),
            id,
            result,
        }),
        Ok((id, Err(message))) => Response::Failure(failure(Some(id), -32000, message)),
        Err(error) => Response::Failure(error),
    };
    send(stream, &response).await
}

/// Perform one version-checked exchange, checking the server identity.
pub async fn call(path: &Path, command: Command) -> io::Result<Snapshot> {
    let desktop = matches!(&command, Command::Desktop | Command::Replace(_));
    let mut stream = transport::connect(path).await?;
    let mut revision = None;
    let mut document = None;
    let (method, id) = match command {
        Command::Desktop => ("desktop.snapshot", None),
        Command::Replace(edit) => {
            revision = Some(edit.revision);
            document = Some(edit.document);
            ("config.replace", None)
        }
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
                revision,
                document,
            },
        },
    )
    .await?;
    let response = if desktop {
        read_request(&mut stream).await?
    } else {
        read_frame(&mut stream).await?
    };
    match serde_json::from_slice(&response)? {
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
