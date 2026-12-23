//! One request and reply per Unix domain connection.

use std::{
    fs,
    io::{ErrorKind, Read, Write},
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, ensure};

#[cfg_attr(target_os = "linux", path = "../linux/pipe.rs")]
#[cfg_attr(target_os = "macos", path = "../mac/pipe.rs")]
mod platform;

#[cfg(target_os = "linux")]
pub(crate) use platform::runtime_dir;

#[derive(Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
pub enum Access {
    Admins,
    SessionUser,
    Owner,
}

const MAX_REQ_BYTES: usize = 4 * 1024 * 1024;

fn socket_path(name: &str) -> Result<PathBuf> {
    let base = name.rsplit(['\\', '/']).next().unwrap_or_default();
    ensure!(!base.is_empty(), "missing IPC socket name");
    let path = platform::socket_path(base)?;
    #[cfg(target_os = "macos")]
    let path = mac_socket_path(path, base, Path::new("/tmp"))?;
    Ok(path)
}

#[cfg(target_os = "macos")]
fn mac_socket_path(preferred: PathBuf, base: &str, tmp: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;

    let uid = unsafe { libc::geteuid() };
    let private = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| {
        m.is_dir() && m.uid() == uid && m.mode() & 0o7777 == 0o700
    });
    if preferred.is_absolute() && preferred.parent().is_some_and(|p| p != tmp && private(p)) {
        return Ok(preferred);
    }
    // In Darwin's sticky system temp directory, another user cannot replace
    // our entry. Never chmod or follow a preexisting entry into compliance.
    let dir = tmp.join(format!("rc-ipc-{uid}"));
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e).context("create private IPC directory"),
    }
    ensure!(private(&dir), "unsafe IPC directory: {}", dir.display());
    let path = dir.join(format!("{base}.sock"));
    ensure!(path.as_os_str().len() < 104, "IPC socket path exceeds the macOS limit");
    Ok(path)
}

#[cfg(target_os = "linux")]
use platform::verify_peer;

#[cfg(target_os = "macos")]
fn verify_peer(s: &UnixStream) -> Result<()> {
    verify_mac_peer(s, unsafe { libc::geteuid() })
}

#[cfg(target_os = "macos")]
fn verify_mac_peer(s: &UnixStream, owner: libc::uid_t) -> Result<()> {
    use std::os::fd::AsRawFd;
    let (mut uid, mut gid) = (0, 0);
    if unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return Err(std::io::Error::last_os_error()).context("IPC peer credentials");
    }
    ensure!(uid == owner, "IPC peer belongs to a different user");
    Ok(())
}

fn bind(path: &Path) -> Result<UnixListener> {
    // Never unlink a regular file, a symlink, another user's socket, or a
    // live/busy listener. Only a refused connection indicates stale state.
    if let Ok(meta) = fs::symlink_metadata(path) {
        ensure!(meta.file_type().is_socket() && meta.uid() == unsafe { libc::geteuid() },
                "unexpected file at {}", path.display());
        if let Err(e) = UnixStream::connect(path)
            && e.kind() == ErrorKind::ConnectionRefused
        {
            let current = fs::symlink_metadata(path)?;
            ensure!((meta.dev(), meta.ino()) == (current.dev(), current.ino()), "IPC socket changed");
            fs::remove_file(path)?;
        }
    }
    let listener = UnixListener::bind(path).with_context(|| format!("bind {}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// A Linux node owns its bound socket, including during startup. The handler
/// must not hold a strong reference back to the node.
#[cfg(target_os = "linux")]
pub(crate) struct Listener {
    socket: UnixListener,
    path: PathBuf,
    identity: (u64, u64),
    worker: Option<std::thread::JoinHandle<()>>,
}

#[cfg(target_os = "linux")]
impl Listener {
    pub(crate) fn bind(path: PathBuf) -> Result<Self> {
        let socket = bind(&path)?;
        let meta = fs::symlink_metadata(&path)?;
        ensure!(meta.file_type().is_socket() && meta.uid() == unsafe { libc::geteuid() }, "IPC socket changed");
        Ok(Self { socket, path, identity: (meta.dev(), meta.ino()), worker: None })
    }

    pub(crate) fn serve(&mut self, handler: impl Fn(&str) -> String + Send + Sync + 'static) -> Result<()> {
        ensure!(self.worker.is_none(), "IPC listener already running");
        let socket = self.socket.try_clone()?;
        self.worker = Some(std::thread::Builder::new().name("node-pipe".into()).spawn(move || {
            serve_connections(socket, handler);
        }).context("start IPC listener")?);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
impl Drop for Listener {
    fn drop(&mut self) {
        use std::os::fd::AsRawFd;
        if let Some(worker) = self.worker.take() {
            // Linux shutdown wakes accept on the worker's duplicate of this
            // live descriptor. Join before allowing a replacement to bind.
            unsafe { libc::shutdown(self.socket.as_raw_fd(), libc::SHUT_RDWR); }
            let _ = worker.join();
        }
        if let Ok(meta) = fs::symlink_metadata(&self.path)
            && meta.file_type().is_socket()
            && (meta.dev(), meta.ino()) == self.identity
            && meta.uid() == unsafe { libc::geteuid() }
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn listen(name: &str) -> Result<Listener> {
    Listener::bind(socket_path(name)?)
}


/// The desktop entry point already starts its own thread.
#[cfg(feature = "desktop")]
pub fn serve(name: &str, _access: Access, handler: impl Fn(&str) -> String + Send + Sync + 'static) -> Result<()> {
    serve_connections(bind(&socket_path(name)?)?, handler);
    Ok(())
}

fn serve_connections(listener: UnixListener, handler: impl Fn(&str) -> String + Send + Sync + 'static) {
    let handler = std::sync::Arc::new(handler);
    for conn in listener.incoming() {
        let mut s = match conn {
            Ok(s) => s,
            #[cfg(target_os = "linux")]
            Err(e) if e.kind() == ErrorKind::InvalidInput => break, // shutdown of the listening socket
            Err(_) => continue,
        };
        if verify_peer(&s).is_err() {
            continue;
        }
        let handler = handler.clone();
        let _ = std::thread::Builder::new().name("pipe-client".into()).spawn(move || {
            let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
            let mut req = Vec::new();
            let mut buf = [0u8; 64 * 1024];
            // The client half-closes after its request.
            loop {
                match s.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        req.extend_from_slice(&buf[..n]);
                        if req.len() > MAX_REQ_BYTES {
                            return;
                        }
                    }
                    Err(_) => return,
                }
            }
            if req.is_empty() {
                return;
            }
            let resp = handler(String::from_utf8_lossy(&req).trim());
            let _ = s.write_all(resp.as_bytes());
            let _ = s.flush();
        });
    }
}

/// Sends one request and returns the reply. Waits up to `wait` for the server.
pub fn call(name: &str, msg: &str, wait: Duration) -> Result<String> {
    let path = socket_path(name)?;
    let until = Instant::now() + wait;
    let s = loop {
        match UnixStream::connect(&path) {
            Ok(s) => break s,
            Err(e)
                if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::Interrupted)
                    && Instant::now() < until =>
            {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(anyhow!("{name}: {e}")),
        }
    };
    exchange(s, name, msg, wait)
}

fn exchange(mut s: UnixStream, name: &str, msg: &str, wait: Duration) -> Result<String> {
    verify_peer(&s)?;
    // Unix socket timeouts must be nonzero, even for a no-wait connect.
    let io_wait = if wait.is_zero() { Duration::from_millis(1) } else { wait };
    s.set_read_timeout(Some(io_wait))?;
    s.set_write_timeout(Some(io_wait))?;
    s.write_all(msg.as_bytes())?;
    s.shutdown(std::net::Shutdown::Write)?;
    let mut out = Vec::new();
    s.read_to_end(&mut out)?;
    if out.is_empty() {
        return Err(anyhow!("{name}: empty reply (connection closed)"));
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

#[cfg(test)]
mod pipe_tests {
    use super::*;

    #[test]
    fn zero_wait_exchanges_a_ready_reply() -> Result<()> {
        let (client, mut peer) = UnixStream::pair()?;
        let options = client.try_clone()?;
        // Queue the reply first so the test does not depend on thread scheduling.
        peer.write_all(b"pong")?;
        peer.shutdown(std::net::Shutdown::Write)?;
        assert_eq!(exchange(client, "fixture", "ping", Duration::ZERO)?, "pong");
        assert!(options.read_timeout()?.is_some() && options.write_timeout()?.is_some());
        let mut request = String::new();
        peer.read_to_string(&mut request)?;
        assert_eq!(request, "ping");
        Ok(())
    }

    #[test]
    fn silent_peer_times_out_without_waiting_for_close() -> Result<()> {
        let (client, silent) = UnixStream::pair()?;
        let options = client.try_clone()?;
        let (done, guard) = std::sync::mpsc::channel::<()>();
        let peer = std::thread::spawn(move || {
            // Even a timeout regression must not hang the test runner.
            let _ = guard.recv_timeout(Duration::from_secs(3));
            drop(silent);
        });
        let result = exchange(client, "fixture", "ping", Duration::from_millis(35));
        drop(done);
        peer.join().unwrap();
        let err = result.unwrap_err();
        assert!(options.read_timeout()?.is_some() && options.write_timeout()?.is_some());
        let kind = err.downcast_ref::<std::io::Error>().map(|e| e.kind());
        assert!(matches!(kind, Some(ErrorKind::TimedOut | ErrorKind::WouldBlock)), "{err:#}");
        Ok(())
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_same_user_peer_and_private_fallback() -> Result<()> {
        use std::os::unix::fs::{DirBuilderExt, symlink};
        use std::time::{SystemTime, UNIX_EPOCH};

        let (a, b) = UnixStream::pair()?;
        verify_peer(&a)?;
        verify_peer(&b)?;
        let other = unsafe { libc::geteuid() }.wrapping_add(1);
        assert!(verify_mac_peer(&a, other).is_err());
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = Path::new("/tmp").join(format!("rc-ipc-test-{}-{nonce}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&root)?;
        let shared = root.join("shared");
        fs::DirBuilder::new().mode(0o700).create(&shared)?;
        let preferred = root.join("keep.sock");
        assert_eq!(mac_socket_path(preferred.clone(), "keep", &shared)?, preferred);
        let legacy = shared.join("old.sock");
        let secure = mac_socket_path(legacy.clone(), "one", &shared)?;
        let dir = secure.parent().unwrap();
        assert_eq!(dir.parent(), Some(shared.as_path()));
        assert_eq!(fs::symlink_metadata(dir)?.mode() & 0o7777, 0o700);
        assert_eq!(secure, mac_socket_path(legacy.clone(), "one", &shared)?);
        assert_ne!(secure, mac_socket_path(legacy.clone(), "two", &shared)?);
        assert!(mac_socket_path(legacy.clone(), &"long".repeat(150), &shared).is_err());
        for mode in [0o755, 0o1700] {
            fs::set_permissions(dir, fs::Permissions::from_mode(mode))?;
            assert!(mac_socket_path(legacy.clone(), "one", &shared).is_err());
            assert_eq!(fs::metadata(dir)?.mode() & 0o7777, mode);
        }
        fs::remove_dir(dir)?;
        symlink(&root, dir)?;
        assert!(mac_socket_path(legacy, "one", &shared).is_err());
        fs::remove_dir_all(root)?;
        Ok(())
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn closing_listener_from_client_still_delivers_reply() -> Result<()> {
    use std::sync::{Arc, Mutex};
    let dir = std::env::temp_dir().join(format!("rc-ipc-callback-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let path = dir.join("callback.sock");
    let owner = Arc::new(Mutex::new(Some(Listener::bind(path.clone())?)));
    let weak = Arc::downgrade(&owner);
    owner.lock().unwrap().as_mut().unwrap().serve(move |_| {
        weak.upgrade().unwrap().lock().unwrap().take();
        "ok\n".into()
    })?;
    let mut client = UnixStream::connect(&path)?;
    client.set_read_timeout(Some(Duration::from_secs(2)))?;
    client.write_all(b"close")?;
    client.shutdown(std::net::Shutdown::Write)?;
    let mut reply = String::new();
    client.read_to_string(&mut reply)?;
    assert_eq!(reply, "ok\n");
    assert!(!path.exists());
    fs::remove_dir(dir)?;
    Ok(())
}
