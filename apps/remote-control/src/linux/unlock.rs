//! Minimal privileged unlock helper for Linux lock-screen control.
//!
//! Architecture:
//! - Root systemd service (`remote-control unlock-helper`) listens on a Unix
//!   socket (`/run/remote-control-unlock.sock`).
//! - Caller identity is verified via `SO_PEERCRED`: a logged-in user can only
//!   authenticate and unlock their own UID's active graphical `logind` session.
//! - Password verification loads `libpam.so.0` dynamically (`pam_authenticate` +
//!   `pam_acct_mgmt`) with per-UID failure rate limiting, then calls
//!   `org.freedesktop.login1.Manager.UnlockSession` and verifies `LockedHint` clears.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::ptr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Semaphore;

use crate::proto;

const SOCKET_PATH: &str = "/run/remote-control-unlock.sock";
const UNIT_PATH: &str = "/etc/systemd/system/remote-control-unlock.service";
const HELPER_BIN: &str = "/usr/local/libexec/remote-control-unlock-helper";
const MAX_SECRET_BYTES: usize = 256;
const MAX_FAILURES: u32 = 5;
const COOLDOWN: Duration = Duration::from_secs(30);
const CLIENT_IO_TIMEOUT: Duration = Duration::from_secs(10);
const HELPER_READ_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_CONCURRENT_CLIENTS: usize = 8;

fn wipe_bytes(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        unsafe { ptr::write_volatile(b, 0) };
    }
}

pub(crate) fn wipe_string(s: &mut String) {
    unsafe { wipe_bytes(s.as_bytes_mut()) };
    s.clear();
}

/// True when the root unlock helper socket accepts connections.
pub(crate) fn helper_available() -> bool {
    UnixStream::connect(SOCKET_PATH).is_ok()
}

/// Sends `secret` to the local root unlock helper and returns a `proto::UNLOCK_*` code.
pub(crate) fn request_unlock(secret: &str) -> u8 {
    let bytes = secret.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_SECRET_BYTES {
        return proto::UNLOCK_INVALID;
    }
    let Ok(mut stream) = UnixStream::connect(SOCKET_PATH) else {
        return proto::UNLOCK_DISABLED;
    };
    let _ = stream.set_read_timeout(Some(CLIENT_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CLIENT_IO_TIMEOUT));
    let mut frame = Vec::with_capacity(2 + bytes.len());
    frame.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
    frame.extend_from_slice(bytes);
    let write_ok = stream.write_all(&frame).is_ok();
    wipe_bytes(&mut frame);
    if !write_ok {
        return proto::UNLOCK_DISABLED;
    }
    let mut reply = [proto::UNLOCK_DISABLED; 1];
    if stream.read_exact(&mut reply).is_err() {
        return proto::UNLOCK_DISABLED;
    }
    reply[0]
}

struct RateLimiter {
    entries: HashMap<u32, (u32, Option<Instant>)>,
}

impl RateLimiter {
    fn new() -> Self {
        Self { entries: HashMap::new() }
    }

    fn is_limited(&mut self, uid: u32, now: Instant) -> bool {
        if let Some((fails, until)) = self.entries.get_mut(&uid) {
            if let Some(deadline) = *until {
                if now < deadline {
                    return true;
                }
                *fails = 0;
                *until = None;
            }
        }
        false
    }

    fn record_failure(&mut self, uid: u32, now: Instant) {
        let entry = self.entries.entry(uid).or_insert((0, None));
        entry.0 = entry.0.saturating_add(1);
        if entry.0 >= MAX_FAILURES {
            entry.1 = Some(now + COOLDOWN);
        }
    }

    fn record_success(&mut self, uid: u32) {
        self.entries.remove(&uid);
    }
}

pub(crate) fn run_helper() -> Result<()> {
    ensure!(unsafe { libc::geteuid() } == 0, "unlock-helper must run as root");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("build unlock-helper runtime")?;
    rt.block_on(async {
        let sock = Path::new(SOCKET_PATH);
        let _ = std::fs::remove_file(sock);
        let listener = tokio::net::UnixListener::bind(sock).with_context(|| format!("bind {SOCKET_PATH}"))?;
        std::fs::set_permissions(sock, std::fs::Permissions::from_mode(0o666))
            .with_context(|| format!("chmod {SOCKET_PATH}"))?;

        let limiter = Arc::new(Mutex::new(RateLimiter::new()));
        let slots = Arc::new(Semaphore::new(MAX_CONCURRENT_CLIENTS));

        loop {
            let Ok((stream, _)) = listener.accept().await else { continue };
            let Ok(permit) = slots.clone().try_acquire_owned() else { continue };
            let limiter = limiter.clone();
            tokio::spawn(async move {
                let _permit = permit;
                handle_client(stream, &limiter).await;
            });
        }
    })
}

async fn handle_client(mut stream: tokio::net::UnixStream, limiter: &Mutex<RateLimiter>) {
    let code = process_client(&mut stream, limiter).await;
    let _ = tokio::time::timeout(HELPER_READ_TIMEOUT, stream.write_all(&[code])).await;
}

async fn process_client(stream: &mut tokio::net::UnixStream, limiter: &Mutex<RateLimiter>) -> u8 {
    let Ok(cred) = stream.peer_cred() else {
        return proto::UNLOCK_DISABLED;
    };
    let uid = cred.uid();

    let mut len_buf = [0u8; 2];
    if !matches!(tokio::time::timeout(HELPER_READ_TIMEOUT, stream.read_exact(&mut len_buf)).await, Ok(Ok(_))) {
        return proto::UNLOCK_INVALID;
    }
    let len = u16::from_le_bytes(len_buf) as usize;
    if len == 0 || len > MAX_SECRET_BYTES {
        return proto::UNLOCK_INVALID;
    }
    let mut secret = vec![0u8; len];
    if !matches!(tokio::time::timeout(HELPER_READ_TIMEOUT, stream.read_exact(&mut secret)).await, Ok(Ok(_))) {
        wipe_bytes(&mut secret);
        return proto::UNLOCK_INVALID;
    }

    if limiter.lock().unwrap().is_limited(uid, Instant::now()) {
        wipe_bytes(&mut secret);
        return proto::UNLOCK_RATE_LIMITED;
    }

    let auth = tokio::task::spawn_blocking(move || {
        let Some(username) = username_for_uid(uid) else {
            wipe_bytes(&mut secret);
            return Err(proto::UNLOCK_DISABLED);
        };
        let ok = pam_verify(&username, &secret);
        wipe_bytes(&mut secret);
        Ok(ok)
    })
    .await;

    match auth {
        Ok(Ok(true)) => limiter.lock().unwrap().record_success(uid),
        Ok(Ok(false)) => {
            limiter.lock().unwrap().record_failure(uid, Instant::now());
            return proto::UNLOCK_INVALID;
        }
        Ok(Err(code)) => return code,
        Err(_) => return proto::UNLOCK_DISABLED,
    }

    match unlock_logind_session(uid).await {
        Ok(code) => code,
        Err(e) => {
            crate::log!("unlock-helper: logind unlock failed for uid {uid}: {e:#}");
            proto::UNLOCK_DISABLED
        }
    }
}

fn username_for_uid(uid: u32) -> Option<String> {
    let mut pwd = std::mem::MaybeUninit::<libc::passwd>::zeroed();
    let mut buf = vec![0u8; 4096];
    let mut res: *mut libc::passwd = ptr::null_mut();
    let rc = unsafe {
        libc::getpwuid_r(
            uid,
            pwd.as_mut_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut res,
        )
    };
    if rc != 0 || res.is_null() {
        return None;
    }
    let name = unsafe { CStr::from_ptr((*res).pw_name) };
    name.to_str().ok().map(str::to_owned)
}

// Minimal runtime-linked Linux-PAM verification (no build-time libpam-dev needed).
const PAM_SUCCESS: c_int = 0;
const PAM_PROMPT_ECHO_OFF: c_int = 1;
const PAM_PROMPT_ECHO_ON: c_int = 2;
const PAM_ERROR_MSG: c_int = 3;
const PAM_TEXT_INFO: c_int = 4;
const PAM_CONV_ERR: c_int = 19;

#[repr(C)]
struct PamMessage {
    msg_style: c_int,
    msg: *const c_char,
}

#[repr(C)]
struct PamResponse {
    resp: *mut c_char,
    resp_retcode: c_int,
}

#[repr(C)]
struct PamConv {
    conv: extern "C" fn(c_int, *const *const PamMessage, *mut *mut PamResponse, *mut c_void) -> c_int,
    appdata_ptr: *mut c_void,
}

type PamStartFn = unsafe extern "C" fn(*const c_char, *const c_char, *const PamConv, *mut *mut c_void) -> c_int;
type PamOpFn = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

struct PamApi {
    start: PamStartFn,
    authenticate: PamOpFn,
    acct_mgmt: PamOpFn,
    end: PamOpFn,
}

fn pam_api() -> Option<&'static PamApi> {
    static API: OnceLock<Option<PamApi>> = OnceLock::new();
    API.get_or_init(|| {
        // RTLD_GLOBAL is required so PAM modules (e.g. pam_unix.so, pam_faillock.so)
        // that are not linked with -lpam can resolve libpam symbols at dlopen time.
        let handle = unsafe { libc::dlopen(c"libpam.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
        if handle.is_null() {
            return None;
        }
        let sym = |name: &CStr| unsafe { libc::dlsym(handle, name.as_ptr()) };
        let (p_start, p_auth, p_acct, p_end) = (
            sym(c"pam_start"),
            sym(c"pam_authenticate"),
            sym(c"pam_acct_mgmt"),
            sym(c"pam_end"),
        );
        if p_start.is_null() || p_auth.is_null() || p_acct.is_null() || p_end.is_null() {
            return None;
        }
        Some(PamApi {
            start: unsafe { std::mem::transmute(p_start) },
            authenticate: unsafe { std::mem::transmute(p_auth) },
            acct_mgmt: unsafe { std::mem::transmute(p_acct) },
            end: unsafe { std::mem::transmute(p_end) },
        })
    })
    .as_ref()
}

unsafe fn free_pam_responses(out: *mut PamResponse, count: usize) {
    for j in 0..count {
        let p = unsafe { (*out.add(j)).resp };
        if !p.is_null() {
            let len = unsafe { libc::strlen(p) };
            wipe_bytes(unsafe { std::slice::from_raw_parts_mut(p.cast::<u8>(), len) });
            unsafe { libc::free(p.cast()) };
        }
    }
    unsafe { libc::free(out.cast()) };
}

extern "C" fn pam_conv_cb(
    num_msg: c_int,
    msg: *const *const PamMessage,
    resp: *mut *mut PamResponse,
    appdata_ptr: *mut c_void,
) -> c_int {
    if num_msg <= 0 || msg.is_null() || resp.is_null() || appdata_ptr.is_null() {
        return PAM_CONV_ERR;
    }
    let count = num_msg as usize;
    let out = unsafe { libc::calloc(count, std::mem::size_of::<PamResponse>()) } as *mut PamResponse;
    if out.is_null() {
        return PAM_CONV_ERR;
    }
    let secret = appdata_ptr.cast::<c_char>();
    for i in 0..count {
        let m = unsafe { *msg.add(i) };
        if m.is_null() {
            continue;
        }
        let style = unsafe { (*m).msg_style };
        if style == PAM_PROMPT_ECHO_OFF || style == PAM_PROMPT_ECHO_ON {
            let dup = unsafe { libc::strdup(secret) };
            if dup.is_null() {
                unsafe { free_pam_responses(out, i) };
                return PAM_CONV_ERR;
            }
            unsafe { (*out.add(i)).resp = dup };
        } else if style != PAM_ERROR_MSG && style != PAM_TEXT_INFO {
            unsafe { free_pam_responses(out, i) };
            return PAM_CONV_ERR;
        }
    }
    unsafe { *resp = out };
    PAM_SUCCESS
}

fn pam_verify(username: &str, secret: &[u8]) -> bool {
    if secret.contains(&0) {
        return false;
    }
    let Some(api) = pam_api() else { return false };
    let Ok(user) = CString::new(username) else { return false };
    let mut pass_buf = Vec::with_capacity(secret.len() + 1);
    pass_buf.extend_from_slice(secret);
    pass_buf.push(0);

    let conv = PamConv {
        conv: pam_conv_cb,
        appdata_ptr: pass_buf.as_mut_ptr().cast(),
    };
    let mut pamh: *mut c_void = ptr::null_mut();
    let rc = unsafe { (api.start)(c"login".as_ptr(), user.as_ptr(), &conv, &mut pamh) };
    let ok = if rc != PAM_SUCCESS || pamh.is_null() {
        false
    } else {
        let auth_rc = unsafe { (api.authenticate)(pamh, 0) };
        let final_rc = if auth_rc == PAM_SUCCESS {
            unsafe { (api.acct_mgmt)(pamh, 0) }
        } else {
            auth_rc
        };
        unsafe { (api.end)(pamh, final_rc) };
        final_rc == PAM_SUCCESS
    };
    wipe_bytes(&mut pass_buf);
    ok
}

async fn unlock_logind_session(uid: u32) -> Result<u8> {
    let bus = zbus::Connection::system().await?;
    let mgr = zbus::Proxy::new(
        &bus,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .await?;
    let list: Vec<(String, u32, String, String, zbus::wire::OwnedObjectPath)> =
        mgr.call("ListSessions", &()).await?;

    let mut target: Option<(String, zbus::Proxy<'_>)> = None;
    for (id, s_uid, _user, _seat, path) in list {
        if s_uid != uid {
            continue;
        }
        let s: zbus::Proxy<'_> = zbus::proxy::Builder::new(&bus)
            .destination("org.freedesktop.login1")
            .path(path)
            .interface("org.freedesktop.login1.Session")
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build()
            .await?;
        let remote: bool = s.get_property("Remote").await.unwrap_or(true);
        let kind: String = s.get_property("Type").await.unwrap_or_default();
        let active: bool = s.get_property("Active").await.unwrap_or(false);
        if !remote && active && matches!(kind.as_str(), "wayland" | "x11") {
            target = Some((id, s));
            break;
        }
    }
    let Some((session_id, session)) = target else {
        return Ok(proto::UNLOCK_DISABLED);
    };
    mgr.call::<_, _, ()>("UnlockSession", &(session_id.as_str(),)).await?;
    for _ in 0..25 {
        if !session.get_property::<bool>("LockedHint").await.unwrap_or(true) {
            return Ok(proto::UNLOCK_OK);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Ok(proto::UNLOCK_STILL_LOCKED)
}

fn escalate_with_pkexec(subcmd: &str) -> Result<bool> {
    if unsafe { libc::geteuid() } == 0 {
        return Ok(false);
    }
    let exe = std::env::current_exe().context("resolve current executable")?;
    let status = Command::new("pkexec")
        .arg(&exe)
        .arg(subcmd)
        .status()
        .with_context(|| format!("run pkexec {subcmd}"))?;
    ensure!(status.success(), "pkexec {subcmd} failed ({status})");
    Ok(true)
}

pub(crate) fn install_helper() -> Result<()> {
    if escalate_with_pkexec("install-unlock-helper")? {
        return Ok(());
    }
    let exe = std::env::current_exe().context("resolve current executable")?;
    let dst = Path::new(HELPER_BIN);
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o755))
            .with_context(|| format!("chmod {}", parent.display()))?;
    }
    // Install a root-owned copy so unprivileged users cannot swap the binary run by root.
    let tmp = dst.with_extension("new");
    std::fs::copy(&exe, &tmp).with_context(|| format!("copy {} to {}", exe.display(), tmp.display()))?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
        .with_context(|| format!("chmod {}", tmp.display()))?;
    std::fs::rename(&tmp, dst).with_context(|| format!("install {HELPER_BIN}"))?;

    let unit = format!(
        "[Unit]\n\
         Description=Remote Control Linux Lock-Screen Unlock Helper\n\
         After=systemd-logind.service\n\n\
         [Service]\n\
         Type=simple\n\
         ExecStart={HELPER_BIN} unlock-helper\n\
         Restart=on-failure\n\
         RestartSec=2\n\n\
         [Install]\n\
         WantedBy=multi-user.target\n"
    );
    std::fs::write(UNIT_PATH, unit).with_context(|| format!("write {UNIT_PATH}"))?;
    std::fs::set_permissions(UNIT_PATH, std::fs::Permissions::from_mode(0o644))
        .with_context(|| format!("chmod {UNIT_PATH}"))?;
    for args in [
        &["daemon-reload"][..],
        &["enable", "remote-control-unlock.service"][..],
        &["restart", "remote-control-unlock.service"][..],
    ] {
        let st = Command::new("systemctl").args(args).status().context("run systemctl")?;
        if !st.success() {
            bail!("systemctl {:?} failed ({st})", args);
        }
    }
    Ok(())
}

pub(crate) fn uninstall_helper() -> Result<()> {
    if escalate_with_pkexec("uninstall-unlock-helper")? {
        return Ok(());
    }
    let _ = Command::new("systemctl")
        .args(["disable", "--now", "remote-control-unlock.service"])
        .status();
    let _ = std::fs::remove_file(UNIT_PATH);
    let _ = std::fs::remove_file(HELPER_BIN);
    let _ = Command::new("systemctl").arg("daemon-reload").status();
    let _ = std::fs::remove_file(SOCKET_PATH);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limiter_blocks_after_max_failures_and_resets_after_cooldown() {
        let mut rl = RateLimiter::new();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES - 1 {
            rl.record_failure(1000, t0);
            assert!(!rl.is_limited(1000, t0));
        }
        rl.record_failure(1000, t0);
        assert!(rl.is_limited(1000, t0 + Duration::from_secs(1)));
        assert!(!rl.is_limited(1001, t0 + Duration::from_secs(1)));
        assert!(!rl.is_limited(1000, t0 + COOLDOWN + Duration::from_secs(1)));
    }

    #[test]
    fn rate_limiter_clears_on_success() {
        let mut rl = RateLimiter::new();
        let t0 = Instant::now();
        for _ in 0..MAX_FAILURES {
            rl.record_failure(1000, t0);
        }
        rl.record_success(1000);
        assert!(!rl.is_limited(1000, t0));
    }
}
