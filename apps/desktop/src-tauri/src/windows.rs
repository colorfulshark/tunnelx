//! First sign-in on Windows can predate installation of the login shortcut.
//! Only the installed client may request one launch of its sibling desktop daemon.
use std::{
    env, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command as Process, Stdio},
    time::Duration,
};
use tunnelx_ipc::{self as ipc, Command, Snapshot};

fn launch() -> io::Result<()> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?);
    if !local.is_absolute() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let install = local.join("TunnelX").canonicalize()?;
    let gui = env::current_exe()?.canonicalize()?;
    let daemon = install.join("tunnelxd.exe");
    if gui.parent() != Some(install.as_path()) || !daemon.symlink_metadata()?.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    // Dropping the Windows process handle leaves the user daemon independent of the GUI.
    let _child = Process::new(daemon)
        .arg("--desktop")
        .current_dir(install)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

/// Only an explicit initial connection or reconnect may launch the daemon.
/// Keep checking the authenticated pipe within the caller's five-second deadline.
pub(super) async fn desktop(socket: &Path, interactive: bool) -> io::Result<Snapshot> {
    let mut result = ipc::call(socket, Command::Desktop).await;
    if !matches!(&result, Err(e) if e.kind() == io::ErrorKind::NotFound) {
        return result;
    }
    let offline = || io::Error::other("WINDOWS_OFFLINE");
    if !interactive {
        return Err(offline());
    }
    tauri::async_runtime::spawn_blocking(launch)
        .await
        .map_err(|_| offline())?
        .map_err(|_| offline())?;
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        result = ipc::call(socket, Command::Desktop).await;
        if !matches!(&result, Err(e) if e.kind() == io::ErrorKind::NotFound) {
            return result;
        }
    }
    Err(offline())
}
