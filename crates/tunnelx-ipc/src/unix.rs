//! Private Unix-domain socket with peer credentials on both ends.
use std::{
    fs::{self, File},
    io,
    os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use tokio::net::{UnixListener, UnixStream};
/// Authorized server-side connection.
pub type Stream = UnixStream;
pub(super) async fn connect(path: &Path) -> io::Result<Stream> {
    check_path(path, false)?;
    let stream = UnixStream::connect(path).await?;
    authorize(&stream)?;
    Ok(stream)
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
    pub async fn accept(&mut self) -> io::Result<UnixStream> {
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
