//! Local named-pipe request/response: one request message, one answer
//! message per connection. Used between the helper and the service
//! (Ctrl+Alt+Del) and between the lobby and the node in the helper.

use std::{
    io::Write,
    os::windows::io::AsRawHandle,
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_MORE_DATA, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
            CheckTokenMembership, CreateWellKnownSid, PSECURITY_DESCRIPTOR, PSID, RevertToSelf, SECURITY_ATTRIBUTES,
            TOKEN_QUERY, WinBuiltinAdministratorsSid,
        },
        Storage::FileSystem::{FlushFileBuffers, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile},
        System::{
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientSessionId, ImpersonateNamedPipeClient,
                PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_UNLIMITED_INSTANCES,
                PIPE_WAIT, SetNamedPipeHandleState,
            },
            RemoteDesktop::ProcessIdToSessionId,
            Threading::{GetCurrentProcessId, GetCurrentThread, OpenThreadToken},
        },
    },
    core::HSTRING,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// SYSTEM and Administrators.
    Admins,
    /// Also the user signed in on this process's session (the lobby).
    SessionUser,
    /// SYSTEM and the user who runs this process.
    Owner,
}

const BUF: u32 = 256 * 1024;
const MAX_REQ_BYTES: usize = 4 * 1024 * 1024;

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

// The handle is only used by the thread that owns it.
unsafe impl Send for Handle {}

fn read_message(h: HANDLE) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let mut n = 0u32;
        let r = unsafe { ReadFile(h, Some(&mut buf), Some(&mut n), None) };
        if out.len().saturating_add(n as usize) > MAX_REQ_BYTES {
            return None;
        }
        out.extend_from_slice(&buf[..n as usize]);
        match r {
            Ok(()) => return Some(out),
            Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() => continue,
            Err(_) => return None,
        }
    }
}

/// Checks whether the connected named-pipe client's token has an enabled
/// Builtin Administrators membership.
///
/// Must be called **after** reading at least one byte from `pipe`; Windows
/// rejects `ImpersonateNamedPipeClient` with `ERROR_CANNOT_IMPERSONATE` (1368)
/// before the server has read from the pipe.
fn client_token_is_admin(pipe: HANDLE) -> Result<bool> {
    unsafe {
        ImpersonateNamedPipeClient(pipe).context("ImpersonateNamedPipeClient")?;
        let mut tok = HANDLE::default();
        let open_res = OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, true, &mut tok);
        let _ = RevertToSelf();
        open_res.context("OpenThreadToken")?;
        let _tok_guard = Handle(tok);
        let mut sid_buf = [0u8; 68];
        let mut sid_len = sid_buf.len() as u32;
        CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            None,
            Some(PSID(sid_buf.as_mut_ptr() as *mut _)),
            &mut sid_len,
        )
        .context("CreateWellKnownSid")?;
        let mut member = windows::core::BOOL(0);
        CheckTokenMembership(Some(tok), PSID(sid_buf.as_mut_ptr() as *mut _), &mut member)
            .context("CheckTokenMembership")?;
        Ok(member.as_bool())
    }
}

fn client_is_admin(pipe: HANDLE) -> bool {
    client_token_is_admin(pipe).unwrap_or(false)
}

fn access_sddl(access: Access) -> &'static str {
    match access {
        Access::Admins => "D:P(A;;GA;;;SY)(A;;GA;;;BA)S:(ML;;NWNX;;;HI)",
        // IU (Interactive Users) + S-1-5-14 (Remote Interactive Logon / RDP);
        // the session/user/admin policy below narrows access to this session or active RDP owner.
        Access::SessionUser => "D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)(A;;GRGW;;;S-1-5-14)S:(ML;;NWNX;;;ME)",
        Access::Owner => "D:P(A;;GA;;;SY)(A;;GA;;;OW)S:(ML;;NWNX;;;ME)",
    }
}

/// Serves requests forever, each connection on a thread of its own.
pub fn serve(name: &str, access: Access, handler: impl Fn(&str) -> String + Send + Sync + 'static) -> Result<()> {
    let sddl = access_sddl(access);
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(sddl), SDDL_REVISION_1, &mut sd, None)
            .context("security descriptor")?;
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: false.into(),
    };
    let mut my_session = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut my_session);
    }
    let handler = std::sync::Arc::new(handler);
    let wname = HSTRING::from(name);
    let result = loop {
        let h = unsafe {
            CreateNamedPipeW(
                &wname,
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                PIPE_UNLIMITED_INSTANCES,
                BUF,
                BUF,
                0,
                Some(&sa),
            )
        };
        if h.is_invalid() {
            break Err(windows::core::Error::from_thread()).context("CreateNamedPipeW");
        }
        let h = Handle(h);
        let connected = match unsafe { ConnectNamedPipe(h.0, None) } {
            Ok(()) => true,
            Err(e) => e.code() == ERROR_PIPE_CONNECTED.to_hresult(),
        };
        if !connected {
            continue;
        }
        let client_session = if access == Access::SessionUser {
            let mut s = u32::MAX;
            if unsafe { GetNamedPipeClientSessionId(h.0, &mut s) }.is_err() {
                continue;
            }
            Some(s)
        } else {
            None
        };
        let handler = handler.clone();
        let _ = std::thread::Builder::new().name("pipe-client".into()).spawn(move || {
            let Some(req) = read_message(h.0) else { return };
            // Check cross-session RDP/admin policy AFTER reading the request so
            // `ImpersonateNamedPipeClient` has received bytes and succeeds on Windows.
            if let Some(s) = client_session
                && s != my_session
                && s != 0
            {
                let allowed = crate::desktop::allow_rdp_pipe_session(
                    s,
                    my_session,
                    crate::desktop::session_is_active_rdp(s),
                    client_is_admin(h.0),
                    crate::desktop::session_username(my_session).as_deref(),
                    crate::desktop::session_username(s).as_deref(),
                );
                if !allowed {
                    return;
                }
            }
            let resp = handler(String::from_utf8_lossy(&req).trim());
            let mut written = 0u32;
            unsafe {
                let _ = WriteFile(h.0, Some(resp.as_bytes()), Some(&mut written), None);
                let _ = FlushFileBuffers(h.0);
            }
            drop(h);
        });
    };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(sd.0)));
    }
    result
}

/// Sends one request and returns the reply. Waits up to `wait` for a free
/// pipe instance.
pub fn call(name: &str, msg: &str, wait: Duration) -> Result<String> {
    let until = std::time::Instant::now() + wait;
    let mut f = loop {
        match std::fs::OpenOptions::new().read(true).write(true).open(name) {
            Ok(f) => break f,
            // All instances busy (231) or the server between instances.
            Err(e) if e.raw_os_error() == Some(231) && std::time::Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(anyhow!("{name}: {e}")),
        }
    };
    let h = HANDLE(f.as_raw_handle());
    let mode = PIPE_READMODE_MESSAGE;
    unsafe {
        let _ = SetNamedPipeHandleState(h, Some(&mode), None, None);
    }
    f.write_all(msg.as_bytes())?;
    let out = read_message(h).ok_or_else(|| anyhow!("{name}: server closed pipe without reply"))?;
    if out.is_empty() {
        return Err(anyhow!("{name}: empty reply (connection closed)"));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_errors_when_server_disconnects_without_reply() {
        let name = format!(r"\\.\pipe\rc-test-empty-drop-{}", std::process::id());
        let srv_name = name.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            let wname = HSTRING::from(srv_name.as_str());
            let h = unsafe {
                CreateNamedPipeW(
                    &wname,
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    BUF,
                    BUF,
                    0,
                    None,
                )
            };
            assert!(!h.is_invalid());
            let h = Handle(h);
            let _ = tx.send(());
            let _ = unsafe { ConnectNamedPipe(h.0, None) };
            // Drop immediately without reading or replying, mimicking session rejection.
            drop(h);
        });
        rx.recv().unwrap();
        let err = call(&name, "peek", Duration::from_secs(1)).unwrap_err();
        assert!(err.to_string().contains("closed") || err.to_string().contains("empty"), "{err:#}");
        t.join().unwrap();
    }

    #[test]
    fn session_user_sddl_and_post_read_impersonation_succeed() {
        // Verify SDDL including S-1-5-14 (Remote Interactive Logon / RDP) compiles cleanly
        // and that `client_token_is_admin` succeeds AFTER `read_message` (not ERROR_CANNOT_IMPERSONATE).
        let name = format!(r"\\.\pipe\rc-test-impersonate-{}", std::process::id());
        let srv_name = name.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            let mut sd = PSECURITY_DESCRIPTOR::default();
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    &HSTRING::from(access_sddl(Access::SessionUser)),
                    SDDL_REVISION_1,
                    &mut sd,
                    None,
                )
                .expect("SessionUser SDDL must parse");
            }
            let sa = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd.0,
                bInheritHandle: false.into(),
            };
            let wname = HSTRING::from(srv_name.as_str());
            let h = unsafe {
                CreateNamedPipeW(
                    &wname,
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    BUF,
                    BUF,
                    0,
                    Some(&sa),
                )
            };
            assert!(!h.is_invalid(), "CreateNamedPipeW with SessionUser SDDL failed");
            let h = Handle(h);
            let _ = tx.send(());
            let _ = unsafe { ConnectNamedPipe(h.0, None) };
            let req = read_message(h.0).expect("read_message");
            assert_eq!(req, b"ping");
            // Must return Ok(bool) rather than Err(ERROR_CANNOT_IMPERSONATE).
            let is_admin = client_token_is_admin(h.0).expect("ImpersonateNamedPipeClient after read must succeed");
            let reply = format!("ok\t{is_admin}");
            let mut written = 0u32;
            unsafe {
                let _ = WriteFile(h.0, Some(reply.as_bytes()), Some(&mut written), None);
                let _ = FlushFileBuffers(h.0);
                let _ = LocalFree(Some(HLOCAL(sd.0)));
            }
        });
        rx.recv().unwrap();
        let reply = call(&name, "ping", Duration::from_secs(1)).expect("pipe::call");
        assert!(reply == "ok\ttrue" || reply == "ok\tfalse", "unexpected reply: {reply}");
        t.join().unwrap();
    }
}
