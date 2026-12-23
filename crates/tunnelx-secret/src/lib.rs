#![forbid(unsafe_code)]
//! Credential selection is explicit. Never retry another store on a read failure.
use std::path::PathBuf;
use zeroize::Zeroizing;
#[cfg(unix)]
mod files;
#[cfg(unix)]
pub use files::private_key;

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

/// Read a local regular file with the logged-in user's permissions.
#[cfg(windows)]
pub fn private_key(path: &std::path::Path) -> Result<Zeroizing<String>, Error> {
    use std::{
        io::Read,
        os::windows::fs::{MetadataExt, OpenOptionsExt},
        path::{Component, Prefix},
    };
    if !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
        || !path.is_absolute()
    {
        return Err(Error::Denied);
    }
    const OPEN_REPARSE_POINT: u32 = 0x00200000;
    const REPARSE_POINT: u32 = 0x400;
    let file = std::fs::File::options()
        .read(true)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Error::Missing
            } else {
                Error::Denied
            }
        })?;
    let meta = file.metadata().map_err(|_| Error::Denied)?;
    if !meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 {
        return Err(Error::Denied);
    }
    let mut text = Zeroizing::new(String::new());
    file.take(1048577)
        .read_to_string(&mut text)
        .map_err(|_| Error::Invalid)?;
    if text.is_empty() || text.len() > 1048576 {
        return Err(Error::Invalid);
    }
    Ok(text)
}

/// Immutable backend choice shared between tunnel workers.
#[derive(Clone)]
pub struct Store {
    #[cfg(unix)]
    files: Option<files::Files>,
}
impl Store {
    /// Server credentials (or an explicitly selected Unix directory).
    pub fn new(explicit: Option<PathBuf>) -> Self {
        #[cfg(windows)]
        let _ = explicit;
        Self {
            #[cfg(unix)]
            files: Some(files::Files::new(explicit)),
        }
    }
    /// Desktop credentials always come from the native password manager.
    pub fn desktop() -> Self {
        Self {
            #[cfg(unix)]
            files: None,
        }
    }
    /// Resolve one reference without propagating secret-bearing diagnostics.
    pub fn get(&self, reference: &str) -> Result<Zeroizing<String>, Error> {
        if !(1..=64).contains(&reference.len())
            || reference.starts_with('.')
            || !reference
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err(Error::Denied);
        }
        #[cfg(unix)]
        if let Some(files) = &self.files {
            return files.get(reference);
        }
        #[cfg(any(feature = "desktop-keyring", windows, target_os = "macos"))]
        {
            let value = Zeroizing::new(
                keyring::Entry::new("dev.tunnelx.desktop", reference)
                    .and_then(|e| e.get_password())
                    .map_err(|error| match error {
                        keyring::Error::NoEntry => Error::Missing,
                        _ => Error::Denied,
                    })?,
            );
            if value.is_empty() || value.len() > 4096 || value.contains(['\0', '\r', '\n']) {
                return Err(Error::Invalid);
            }
            Ok(value)
        }
        #[cfg(not(any(feature = "desktop-keyring", windows, target_os = "macos")))]
        Err(Error::Missing)
    }
}
