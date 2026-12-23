#![forbid(unsafe_code)]
//! SOCKS5 CONNECT without authentication. The caller enforces loopback binding.
use std::{
    io,
    net::{Ipv4Addr, Ipv6Addr},
};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tunnelx_core::{Destination, valid_host};

/// CONNECT response codes. SSH channel opens do not expose a bound address.
#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Reply {
    Success = 0,
    Failure = 1,
    Forbidden = 2,
    Unreachable = 4,
    UnsupportedCommand = 7,
    UnsupportedAddress = 8,
}

/// Write an IPv4 unspecified BND.ADDR and zero BND.PORT.
pub async fn reply(stream: &mut (impl AsyncWrite + Unpin), code: Reply) -> io::Result<()> {
    stream
        .write_all(&[5, code as u8, 0, 1, 0, 0, 0, 0, 0, 0])
        .await
}

async fn reject<S: AsyncWrite + Unpin>(stream: &mut S, code: Reply) -> io::Result<Destination> {
    reply(stream, code).await?;
    Err(io::ErrorKind::InvalidData.into())
}

/// Negotiate NO AUTH and parse exactly one request, leaving pipelined payload untouched.
/// The caller sends the final response only after attempting the target connection.
pub async fn handshake(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
) -> io::Result<Destination> {
    if stream.read_u8().await? != 5 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = [0; 255];
    let count = stream.read_u8().await? as usize;
    stream.read_exact(&mut bytes[..count]).await?;
    if !bytes[..count].contains(&0) {
        stream.write_all(&[5, 255]).await?;
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    stream.write_all(&[5, 0]).await?;
    let mut header = [0; 4];
    stream.read_exact(&mut header).await?;
    let [version, command, reserved, kind] = header;
    if version != 5 || reserved != 0 {
        return reject(stream, Reply::Failure).await;
    }
    if command != 1 {
        return reject(stream, Reply::UnsupportedCommand).await;
    }
    let host = match kind {
        1 => Ipv4Addr::from(stream.read_u32().await?).to_string(),
        4 => Ipv6Addr::from(stream.read_u128().await?).to_string(),
        3 => {
            let len = stream.read_u8().await? as usize;
            stream.read_exact(&mut bytes[..len]).await?;
            match std::str::from_utf8(&bytes[..len]) {
                Ok(host) if valid_host(host) => host.to_owned(),
                _ => return reject(stream, Reply::UnsupportedAddress).await,
            }
        }
        _ => return reject(stream, Reply::UnsupportedAddress).await,
    };
    let port = stream.read_u16().await?;
    if port == 0 {
        return reject(stream, Reply::Failure).await;
    }
    Ok(Destination { host, port })
}
