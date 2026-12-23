#![forbid(unsafe_code)]
//! Read-only Linux credential store with no implicit fallback.
use rustix::fs::{Mode, OFlags, StatVfsMountFlags, fstatvfs, open, openat};
use std::{
    fs::File,
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

/// Public error codes contain neither the credential path nor its content.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("SECRET_NOT_FOUND")]
    Missing,
    #[error("SECRET_ACCESS_DENIED")]
    Denied,
    #[error("SECRET_INVALID")]
    Invalid,
}
fn map_error(err: rustix::io::Errno) -> Error {
    if err == rustix::io::Errno::NOENT {
        Error::Missing
    } else {
        Error::Denied
    }
}
#[derive(Clone, Copy)]
enum Backend {
    Private,
    Systemd,
}

fn check(file: &File, is_dir: bool, backend: Backend) -> Result<(), Error> {
    let meta = file.metadata().map_err(|_| Error::Denied)?;
    if (is_dir && !meta.is_dir()) || (!is_dir && !meta.is_file()) {
        return Err(Error::Denied);
    }
    if meta.uid() == rustix::process::geteuid().as_raw() && meta.mode() & 0o077 == 0 {
        return Ok(());
    }
    // PID 1 can retain root ownership and grant the unit UID read access
    // through an ACL. Its mask appears in the group bits. Accept this only
    // on the read-only credentials mount, never for explicit files or keys.
    let allowed = if is_dir { 0o550 } else { 0o440 };
    if matches!(backend, Backend::Systemd)
        && meta.uid() == 0
        && meta.gid() == 0
        && meta.mode() & 0o777 == allowed
        && fstatvfs(file)
            .map_err(|_| Error::Denied)?
            .f_flag
            .contains(StatVfsMountFlags::RDONLY)
    {
        return Ok(());
    }
    Err(Error::Denied)
}
fn read(file: File, limit: u64, backend: Backend) -> Result<Zeroizing<String>, Error> {
    check(&file, false, backend)?;
    let mut text = Zeroizing::new(String::new());
    file.take(limit + 1)
        .read_to_string(&mut text)
        .map_err(|_| Error::Invalid)?;
    if text.is_empty() || text.len() as u64 > limit {
        return Err(Error::Invalid);
    }
    Ok(text)
}
const FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC)
    .union(OFlags::NONBLOCK);

/// Read an owner-only regular file through the same descriptor used for validation.
pub fn private_key(path: &Path) -> Result<Zeroizing<String>, Error> {
    read(
        open(path, FLAGS, Mode::empty()).map_err(map_error)?.into(),
        1024 * 1024,
        Backend::Private,
    )
}

/// Systemd credentials by default or one explicitly selected directory.
#[derive(Clone)]
pub struct Store {
    root: Option<PathBuf>,
    backend: Backend,
}
impl Store {
    /// Select the backend once at startup.
    pub fn new(explicit: Option<PathBuf>) -> Self {
        match explicit {
            Some(root) => Self {
                root: Some(root),
                backend: Backend::Private,
            },
            None => Self {
                root: std::env::var_os("CREDENTIALS_DIRECTORY").map(PathBuf::from),
                backend: Backend::Systemd,
            },
        }
    }
    /// Read one line. Preserve intentional spaces, removing a single line ending.
    pub fn get(&self, reference: &str) -> Result<Zeroizing<String>, Error> {
        if !(1..=64).contains(&reference.len())
            || reference.starts_with('.')
            || !reference
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(Error::Denied);
        }
        let root = self.root.as_ref().ok_or(Error::Missing)?;
        let dir: File = open(root, FLAGS | OFlags::DIRECTORY, Mode::empty())
            .map_err(map_error)?
            .into();
        check(&dir, true, self.backend)?;
        let mut value = read(
            openat(&dir, reference, FLAGS, Mode::empty())
                .map_err(map_error)?
                .into(),
            4096,
            self.backend,
        )?;
        if value.ends_with('\n') {
            value.pop();
            if value.ends_with('\r') {
                value.pop();
            }
        }
        if value.is_empty() || value.contains(['\r', '\n', '\0']) {
            return Err(Error::Invalid);
        }
        Ok(value)
    }
}
