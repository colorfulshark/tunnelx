//! Local byte pipes. Tokio lacks a safe builder for an explicit DACL and
//! pipe-owner inspection. Restrict Win32 FFI to the descriptor and identity helpers below.
use std::{
    io, mem,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::{Path, PathBuf},
    ptr::null_mut,
};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::{
    Foundation::{ERROR_PIPE_BUSY, LocalFree},
    Security::{Authorization::*, *},
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

/// An authenticated inbound pipe instance.
pub type Stream = NamedPipeServer;
/// The optional override is a logical name, never a remote pipe path.
pub fn socket_path(path: Option<PathBuf>) -> PathBuf {
    path.unwrap_or_else(|| "control".into())
}

fn endpoint(name: &Path, sid: &str) -> io::Result<String> {
    let name = name
        .to_str()
        .filter(|s| {
            (1..=64).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        })
        .ok_or(io::ErrorKind::InvalidInput)?;
    Ok(format!(r"\\.\pipe\TunnelX-{sid}-{name}"))
}

#[allow(unsafe_code)]
fn user_sid() -> io::Result<String> {
    // SAFETY: the token handle is owned only after a successful open. The
    // aligned buffer holds TOKEN_USER and the longest possible embedded SID.
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = OwnedHandle::from_raw_handle(token);
        let mut data = [0usize; 32];
        let mut used = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            data.as_mut_ptr().cast(),
            mem::size_of_val(&data) as u32,
            &mut used,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        sid_string((*data.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}

#[allow(unsafe_code)]
unsafe fn sid_string(sid: PSID) -> io::Result<String> {
    // SAFETY: callers hold the OS-provided SID buffer for this call. Win32
    // returns a NUL-terminated string released exactly once with LocalFree.
    unsafe {
        let mut ptr = null_mut();
        if sid.is_null() || ConvertSidToStringSidW(sid, &mut ptr) == 0 {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut n = 0;
        while *ptr.add(n) != 0 {
            n += 1
        }
        let result = String::from_utf16(std::slice::from_raw_parts(ptr, n));
        LocalFree(ptr.cast());
        result.map_err(|_| io::ErrorKind::InvalidData.into())
    }
}

#[allow(unsafe_code)]
fn create(name: &str, sid: &str, first: bool) -> io::Result<Stream> {
    let sddl: Vec<u16> = format!("O:{sid}D:P(A;;GA;;;{sid})\0")
        .encode_utf16()
        .collect();
    // SAFETY: sddl is terminated and the self-relative security descriptor
    // remains alive through synchronous creation. Handles are not inherited.
    unsafe {
        let mut descriptor = null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let result = ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(name, (&raw mut attrs).cast());
        LocalFree(descriptor);
        result
    }
}

/// Always keep an instance open so another process cannot take the name.
pub struct Server {
    name: String,
    sid: String,
    next: Stream,
}
impl Server {
    /// Reject competing instances and permit only the current account.
    pub fn bind(path: PathBuf) -> io::Result<Self> {
        let sid = user_sid()?;
        let name = endpoint(&path, &sid)?;
        let next = create(&name, &sid, true)?;
        Ok(Self { name, sid, next })
    }
    /// Replace the listener before handing off the connected instance.
    pub async fn accept(&mut self) -> io::Result<Stream> {
        self.next.connect().await?;
        let new = create(&self.name, &self.sid, false)?;
        Ok(mem::replace(&mut self.next, new))
    }
}

#[allow(unsafe_code)]
fn owner(client: &NamedPipeClient) -> io::Result<String> {
    // SAFETY: the borrowed pipe stays open. The owner's SID is part of
    // the returned descriptor and is converted before freeing that buffer.
    unsafe {
        let mut descriptor = null_mut();
        let mut sid = null_mut();
        let code = GetSecurityInfo(
            client.as_raw_handle(),
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut sid,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        );
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        let result = sid_string(sid);
        LocalFree(descriptor);
        result
    }
}
pub(super) async fn connect(path: &Path) -> io::Result<NamedPipeClient> {
    let sid = user_sid()?;
    let name = endpoint(path, &sid)?;
    for _ in 0..80 {
        match ClientOptions::new().open(&name) {
            Ok(client) if owner(&client)? == sid => return Ok(client),
            Ok(_) => return Err(io::ErrorKind::PermissionDenied.into()),
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await
            }
            Err(err) => return Err(err),
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}
