//! Same-user Linux daemon client. No SSH or credential access.
#![forbid(unsafe_code)]
use clap::{Parser, Subcommand};
use std::{path::PathBuf, time::Duration};
use tunnelx_ipc::{self as ipc, Command};

#[derive(Parser)]
#[command(version, about = "Control a running TunnelX daemon")]
struct Cli {
    /// Daemon Unix socket in a private directory
    #[arg(long, global = true)]
    socket: Option<PathBuf>,
    /// Print the versioned status snapshot as JSON
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Show all configured tunnel states
    Status,
    /// Control individual tunnels or all enabled tunnels
    #[command(subcommand)]
    Tunnel(Tunnel),
    /// Validate local TOML without starting a daemon
    #[command(subcommand)]
    Config(Config),
}
#[derive(Subcommand)]
enum Config {
    /// Check schema and references without reading secrets or contacting SSH
    Validate {
        #[arg(default_value = "/etc/tunnelx/config.toml")]
        path: PathBuf,
    },
}
#[derive(Subcommand)]
enum Tunnel {
    /// Start every enabled tunnel
    StartAll,
    /// Stop every tunnel without exiting the daemon
    StopAll,
    /// Request asynchronous startup
    Start { id: String },
    /// Close active connections and release the listener
    Stop { id: String },
    /// Stop then start with the daemon's startup configuration
    Restart { id: String },
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let cli = Cli::parse();
    let command = match cli.command {
        Action::Config(Config::Validate { path }) => {
            let config = tunnelx_config::load(&path).map_err(|err| err.to_string())?;
            for (id, tunnel) in config.tunnels {
                if config
                    .servers
                    .get(&tunnel.server)
                    .is_some_and(|server| server.host_key_sha256.is_none())
                {
                    eprintln!("Warning: {id} has no trusted host key and cannot connect");
                }
                if !tunnel.kind.listen().ip().is_loopback() {
                    eprintln!("Warning: {id} binds a non-loopback address")
                }
            }
            if cli.json {
                println!("{}", serde_json::json!({"valid":true}))
            } else {
                println!("Configuration valid")
            }
            return Ok(());
        }
        Action::Status => Command::Status,
        Action::Tunnel(Tunnel::StartAll) => Command::StartAll,
        Action::Tunnel(Tunnel::StopAll) => Command::StopAll,
        Action::Tunnel(Tunnel::Start { id }) => Command::Start(id),
        Action::Tunnel(Tunnel::Stop { id }) => Command::Stop(id),
        Action::Tunnel(Tunnel::Restart { id }) => Command::Restart(id),
    };
    let path = ipc::socket_path(cli.socket);
    let snapshot = tokio::time::timeout(Duration::from_secs(5), ipc::call(&path, command))
        .await
        .map_err(|_| "Daemon request timed out")?
        .map_err(|err| match err.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
                "Daemon unavailable. Start tunnelxd --config <path> and check --socket".into()
            }
            _ => err.to_string(),
        })?;
    if cli.json {
        println!(
            "{}",
            serde_json::to_string(&snapshot).map_err(|err| err.to_string())?
        );
    } else {
        println!("ID\tSTATE\tRETRIES\tERROR");
        for status in snapshot.tunnels {
            println!(
                "{}\t{:?}\t{}\t{}",
                status.id,
                status.state,
                status.retries,
                status.error.as_deref().unwrap_or("-")
            );
        }
    }
    Ok(())
}
