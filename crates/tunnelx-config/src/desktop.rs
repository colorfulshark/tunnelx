//! Only an explicitly enabled desktop daemon may write its own configuration.
use super::{Document, Error, Invalid};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const EMPTY: &str = "version = 1\n[servers]\n[tunnels]\n";

/// Keeps an exact copy of the loaded source to detect external edits.
pub struct DesktopFile {
    path: PathBuf,
    source: String,
    revision: u64,
    document: Document,
    editable: bool,
}

fn read(path: &Path) -> Result<String, Error> {
    let mut text = String::new();
    File::open(path)
        .map_err(|_| Error::Read)?
        .take(super::MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .map_err(|_| Error::Read)?;
    if text.len() > super::MAX_BYTES {
        return Err(Invalid("file exceeds 1 MiB"));
    }
    Ok(text)
}

impl DesktopFile {
    /// System configurations are always read-only. Create an empty desktop file on first use.
    pub fn open(path: PathBuf, editable: bool) -> Result<Self, Error> {
        if editable {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .ok_or(Invalid("use an absolute desktop configuration path"))?;
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::{DirBuilderExt, MetadataExt};
                builder.mode(0o700);
                builder
                    .recursive(true)
                    .create(parent)
                    .map_err(|_| Error::Read)?;
                let meta = parent.symlink_metadata().map_err(|_| Error::Read)?;
                if !meta.is_dir()
                    || meta.mode() & 0o077 != 0
                    || meta.uid() != rustix::process::geteuid().as_raw()
                {
                    return Err(Invalid("desktop directory must be private (0700)"));
                }
            }
            #[cfg(not(unix))]
            builder
                .recursive(true)
                .create(parent)
                .map_err(|_| Error::Read)?;
            if !path.try_exists().map_err(|_| Error::Read)? {
                let mut file = create(&path)?;
                file.write_all(EMPTY.as_bytes())
                    .and_then(|_| file.sync_all())
                    .map_err(|_| Error::Read)?;
            }
            if !path.symlink_metadata().map_err(|_| Error::Read)?.is_file() {
                return Err(Invalid("desktop config must be a regular file"));
            }
        }
        let source = read(&path)?;
        let document = toml::from_str(&source)
            .map_err(|_| Invalid("TOML syntax, unexpected field or missing value"))?;
        Ok(Self {
            path,
            source,
            document,
            editable,
            revision: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros() as u64,
        })
    }
    /// Current non-secret schema.
    pub fn document(&self) -> &Document {
        &self.document
    }
    /// Monotonic per-process token for optimistic writes.
    pub fn revision(&self) -> String {
        self.revision.to_string()
    }
    /// Location shown to the user.
    pub fn path(&self) -> &Path {
        &self.path
    }
    /// Only desktop mode enables IPC writes.
    pub fn editable(&self) -> bool {
        self.editable
    }
    /// Commit one whole document. Leave the old file intact on pre-rename failure.
    pub fn save(&mut self, revision: &str, next: Document) -> Result<(), Error> {
        if !self.editable {
            return Err(Invalid("read-only configuration"));
        }
        if revision != self.revision() || self.source != read(&self.path)? {
            return Err(Invalid("configuration changed"));
        }
        next.validate()?;
        let text = toml::to_string_pretty(&next).map_err(|_| Invalid("configuration encoding"))?;
        if text.len() > super::MAX_BYTES {
            return Err(Invalid("file exceeds 1 MiB"));
        }
        let temp = self
            .path
            .with_extension(format!("{}.{}.tmp", std::process::id(), revision));
        let mut file = create(&temp)?;
        let save = file
            .write_all(text.as_bytes())
            .and_then(|_| file.sync_all())
            .and_then(|_| {
                drop(file);
                fs::rename(&temp, &self.path)
            });
        if save.is_err() {
            let _ = fs::remove_file(temp);
            return Err(Invalid("configuration write failed"));
        }
        self.document = next;
        self.source = text;
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }
}

fn create(path: &Path) -> Result<File, Error> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options
        .create_new(true)
        .write(true)
        .open(path)
        .map_err(|_| Invalid("cannot create private configuration"))
}
