#![forbid(unsafe_code)]
//! Bounded forwarding for one SSH connection. Dropping the serving future
//! closes the listener, SSH transport, and all workers in its JoinSet.
use std::{io, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncWrite, copy_bidirectional},
    net::{TcpListener, TcpStream},
    sync::Semaphore,
    task::JoinSet,
    time::timeout,
};
use tunnelx_core::TunnelKind;
use tunnelx_socks5::{Reply, handshake, reply};
use tunnelx_ssh::{Channels, Connection};

const PER_TUNNEL: usize = 48;

/// Startup and connection failures with stable, credential-free messages.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Ssh(#[from] tunnelx_ssh::Error),
    #[error("LOCAL_PORT_IN_USE")]
    Conflict,
    #[error("LOCAL_LISTEN_FAILED")]
    Listen,
    #[error("SSH_CONNECT_TIMEOUT")]
    Timeout,
    #[error("SOCKS5_PROTOCOL_ERROR")]
    Protocol,
    #[error("FORWARD_IO_FAILED")]
    Io,
}

async fn relay(
    mut inbound: impl AsyncRead + AsyncWrite + Unpin,
    origin: SocketAddr,
    kind: TunnelKind,
    channels: Channels,
    limit: Duration,
) -> Result<(), Error> {
    match kind {
        TunnelKind::RemoteTcp(_, target) => {
            let mut outbound = timeout(
                limit,
                TcpStream::connect((target.host.as_str(), target.port)),
            )
            .await
            .map_err(|_| Error::Timeout)?
            .map_err(|_| Error::Io)?;
            copy_bidirectional(&mut inbound, &mut outbound).await
        }
        TunnelKind::LocalTcp(_, target) => {
            let mut outbound = timeout(limit, channels.direct(&target.host, target.port, origin))
                .await
                .map_err(|_| Error::Timeout)??;
            copy_bidirectional(&mut inbound, &mut outbound).await
        }
        TunnelKind::LocalSocks5(_) | TunnelKind::RemoteSocks5(_) => {
            let target = timeout(limit, handshake(&mut inbound))
                .await
                .map_err(|_| Error::Timeout)?
                .map_err(|_| Error::Protocol)?;
            let result = timeout(limit, channels.direct(&target.host, target.port, origin)).await;
            let code = match result {
                Ok(Ok(_)) => Reply::Success,
                Ok(Err(_)) => Reply::Failure,
                Err(_) => Reply::Unreachable,
            };
            timeout(limit, reply(&mut inbound, code))
                .await
                .map_err(|_| Error::Timeout)?
                .map_err(|_| Error::Io)?;
            let mut outbound = result.map_err(|_| Error::Timeout)??;
            copy_bidirectional(&mut inbound, &mut outbound).await
        }
    }
    .map_err(|_| Error::Io)?;
    Ok(())
}

struct Workers {
    tasks: JoinSet<Result<(), Error>>,
    channels: Channels,
    kind: TunnelKind,
    global: Arc<Semaphore>,
    limit: Duration,
}
impl Workers {
    fn accept(
        &mut self,
        (stream, peer): (
            impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
            SocketAddr,
        ),
    ) {
        if self.tasks.len() >= PER_TUNNEL {
            return;
        }
        let Ok(permit) = self.global.clone().try_acquire_owned() else {
            return;
        };
        let worker = relay(
            stream,
            peer,
            self.kind.clone(),
            self.channels.clone(),
            self.limit,
        );
        self.tasks.spawn(async move {
            let _permit = permit;
            worker.await
        });
    }
}

/// Start one tunnel. Report readiness only after bind or a positive sshd reply.
pub async fn serve(
    mut connection: Connection,
    kind: TunnelKind,
    global: Arc<Semaphore>,
    limit: Duration,
    ready: impl FnOnce(),
) -> Result<(), Error> {
    let local = if let Some(bind) = kind.remote() {
        timeout(limit, connection.listen(bind))
            .await
            .map_err(|_| Error::Timeout)??;
        None
    } else {
        Some(
            TcpListener::bind(kind.listen())
                .await
                .map_err(|e| match e.kind() {
                    io::ErrorKind::AddrInUse => Error::Conflict,
                    _ => Error::Listen,
                })?,
        )
    };
    let mut workers = Workers {
        tasks: JoinSet::new(),
        channels: connection.channels(),
        kind,
        global,
        limit,
    };
    ready();
    loop {
        tokio::select! {
            next=connection.incoming()=>workers.accept(next?),
            next=async {match &local {Some(listener)=>listener.accept().await,None=>std::future::pending().await}}=>{
                workers.accept(next.map_err(|_|Error::Listen)?);
            }
            Some(done)=workers.tasks.join_next(),if !workers.tasks.is_empty()=>{
                match done{
                    Ok(Ok(()))=>{},
                    Ok(Err(err))=>tracing::warn!(error_code=%err,"forwarded connection ended"),
                    Err(_)=>return Err(Error::Io),
                }
            }
        }
    }
}
