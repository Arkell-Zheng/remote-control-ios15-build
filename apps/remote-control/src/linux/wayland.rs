//! Wayland worker. A trusted connection and local consent are prerequisites,
//! not substitutes for an active login session and a live desktop portal grant.
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use tokio::time::{sleep, timeout};

#[cfg(feature = "wayland-host")]
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
#[cfg(feature = "wayland-host")]
use tokio::sync::mpsc;
#[cfg(feature = "wayland-host")]
use crate::host::{Frame, Input, InputGate, ReadSelection};

#[cfg(feature = "wayland-host")]
#[path = "capture.rs"]
mod capture;
#[cfg(feature = "wayland-host")]
#[path = "portal.rs"]
mod portal;
#[cfg(feature = "wayland-host")]
#[path = "portal_clipboard.rs"]
mod clipboard;

pub(crate) struct Login {
    session: zbus::Proxy<'static>,
    screensaver: Option<zbus::Proxy<'static>>,
}

fn desktop_is(name: &str) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().split(':')
        .any(|part| part.eq_ignore_ascii_case(name))
}

/// wlroots and unknown desktops are deliberately view-only. Even on the
/// supported desktops, the actual grants are checked again after Start.
#[cfg(feature = "wayland-host")]
pub(crate) async fn can_control() -> bool {
    use ashpd::desktop::remote_desktop::{DeviceType, RemoteDesktop};
    if !desktop_is("GNOME") && !desktop_is("KDE") { return false; }
    matches!(timeout(Duration::from_secs(2), async {
        let bus = zbus::Connection::session().await.ok()?;
        let api = RemoteDesktop::with_connection(bus).await.ok()?;
        let supported = api.available_device_types().await.ok()?;
        Some(supported.contains(DeviceType::KEYBOARD | DeviceType::POINTER))
    }).await, Ok(Some(true)))
}

#[cfg(feature = "wayland-host")]
pub(crate) async fn clipboard_supported() -> bool {
    matches!(timeout(Duration::from_secs(2), async {
        let bus = zbus::Connection::session().await.ok()?;
        let portal = ashpd::desktop::clipboard::Clipboard::with_connection(bus).await.ok()?;
        Some(portal.version() >= 1)
    }).await, Ok(Some(true)))
}

#[cfg(not(feature = "wayland-host"))]
pub(crate) async fn can_control() -> bool { false }

#[cfg(not(feature = "wayland-host"))]
pub(crate) async fn clipboard_supported() -> bool { false }

impl Login {
    pub(crate) async fn connect() -> Result<Self> {
        const SERVICE: &str = "org.freedesktop.login1";
        let bus = zbus::Connection::system().await?;
        let manager = zbus::Proxy::new(&bus, SERVICE, "/org/freedesktop/login1", "org.freedesktop.login1.Manager").await?;
        // systemd --user can place this program outside the session's scope.
        // In that case resolve only the explicitly inherited login ID.
        let path: zbus::wire::OwnedObjectPath = match manager.call("GetSessionByPID", &(std::process::id(),)).await {
            Ok(path) => path,
            Err(_) => {
                let id = std::env::var("XDG_SESSION_ID").context("no graphical login session")?;
                ensure!(!id.is_empty(), "missing login id");
                manager.call("GetSession", &(id,)).await?
            }
        };
        let session = zbus::Proxy::new(&bus, SERVICE, path, "org.freedesktop.login1.Session").await?;
        let (uid, _): (u32, zbus::wire::OwnedObjectPath) = session.get_property("User").await?;
        let kind: String = session.get_property("Type").await?;
        let remote: bool = session.get_property("Remote").await?;
        ensure!(uid == unsafe { libc::geteuid() } && !remote && matches!(kind.as_str(), "x11" | "wayland"),
            "sharing requires this user's local graphical login");
        if let Ok(declared) = std::env::var("XDG_SESSION_TYPE") {
            ensure!(declared.eq_ignore_ascii_case(&kind), "login session does not match the requested desktop");
        }
        let screen = if desktop_is("GNOME") {
            Some(("org.gnome.ScreenSaver", "/org/gnome/ScreenSaver"))
        } else if desktop_is("KDE") {
            Some(("org.freedesktop.ScreenSaver", "/org/freedesktop/ScreenSaver"))
        } else { None };
        let screensaver = if let Some((service, path)) = screen {
            let client = zbus::Connection::session().await?;
            Some(zbus::Proxy::new(&client, service, path, service).await?)
        } else { None };
        Ok(Self { session, screensaver })
    }

    pub(crate) async fn active(&self) -> Result<bool> {
        let active: bool = self.session.get_property("Active").await?;
        let locked: bool = self.session.get_property("LockedHint").await?;
        let saved: bool = match &self.screensaver {
            Some(saver) => saver.call("GetActive", &()).await?,
            None => false,
        };
        Ok(active && !locked && !saved)
    }

    // Never resume an old permission after a lock/unlock cycle. Watch signals
    // before checking the initial state; loss of a monitor also ends the grant.
    pub(crate) async fn revoked(&self) -> Result<()> {
        let mut owner = self.session.receive_owner_changed().await?;
        let mut locks = self.session.receive_signal("Lock").await?;
        let mut active = self.session.receive_property_changed::<bool>("Active").await;
        let mut locked = self.session.receive_property_changed::<bool>("LockedHint").await;
        let mut saver = match &self.screensaver {
            Some(proxy) => Some(proxy.receive_signal("ActiveChanged").await?),
            None => None,
        };
        let health = async {
            loop {
                ensure!(timeout(Duration::from_secs(2), self.active()).await??, "desktop locked or inactive");
                sleep(Duration::from_secs(1)).await;
            }
        };
        tokio::pin!(health);
        loop {
            tokio::select! {
                biased;
                _ = owner.next() => bail!("login monitor disconnected"),
                _ = locks.next() => bail!("login locked or session bus unavailable"),
                msg = active.next() => ensure!(msg.context("login monitor closed")?.get().await?, "login inactive"),
                msg = locked.next() => ensure!(!msg.context("lock monitor closed")?.get().await?, "login locked"),
                _ = async { if let Some(stream) = &mut saver { stream.next().await; } }, if saver.is_some() => {
                    bail!("screen saver changed; request a fresh session")
                }
                result = &mut health => return result,
            }
        }
    }
}

/// The host checks the session before presenting a local consent dialog.
pub(crate) async fn unlocked() -> Result<bool> {
    timeout(Duration::from_secs(2), async { Login::connect().await?.active().await }).await?
}

#[cfg(feature = "wayland-host")]
struct Job {
    gate: InputGate,
    frames: mpsc::Sender<Frame>,
    input: mpsc::Receiver<Input>,
    clipboard: Option<mpsc::Receiver<String>>,
    outbound: Option<mpsc::Receiver<ReadSelection>>,
    stopped: Arc<AtomicBool>,
}

#[cfg(feature = "wayland-host")]
impl Job {
    // Called before the first frame and before constructing any input controller.
    // No key can be held yet. Block the producer first, then drain stale events.
    fn view_only(&mut self) {
        self.gate.view_only();
        self.clipboard.take();
        self.outbound.take();
        while let Ok(item) = self.input.try_recv() {
            if let Input::Pause(ack) = item { let _ = ack.send(()); }
        }
    }

    fn revoke(&mut self) {
        self.stopped.store(true, Ordering::Release);
        self.input.close();
        while self.input.try_recv().is_ok() {}
        self.clipboard.take();
        self.outbound.take();
    }
}

#[cfg(feature = "wayland-host")]
pub(crate) fn run(
    control: bool,
    frames: mpsc::Sender<Frame>,
    input: mpsc::Receiver<Input>,
    stopped: Arc<AtomicBool>,
    clipboard: Option<mpsc::Receiver<String>>,
    outbound: mpsc::Receiver<ReadSelection>,
    gate: InputGate,
) -> Result<()> {
    let outbound = clipboard.is_some().then_some(outbound);
    let mut job = Job { gate, frames, input, clipboard, outbound, stopped };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let result = rt.block_on(async {
        ensure!(!control || desktop_is("GNOME") || desktop_is("KDE"), "this Wayland desktop supports view-only sharing");
        ensure!(control || job.clipboard.is_none(), "clipboard requires explicit control permission");
        let login = timeout(Duration::from_secs(3), Login::connect()).await??;
        ensure!(timeout(Duration::from_secs(2), login.active()).await??, "desktop locked or inactive");
        portal::share(&mut job, control, &login).await
    });
    job.revoke();
    result
}

#[cfg(all(test, feature = "wayland-host"))]
mod tests {
    use super::*;

    #[test]
    fn revocation_discards_pending_input_and_clipboard_requests() {
        let (frames, _) = mpsc::channel(1);
        let (tx, input) = mpsc::channel(1);
        let (clipboard, rx) = mpsc::channel(1);
        let (outbound, requests) = mpsc::channel(1);
        let gate = InputGate::new(true, mpsc::channel(1).0);
        let mut job = Job { gate, frames, input, stopped: Arc::default(), clipboard: Some(rx), outbound: Some(requests) };
        let (pause, mut ack) = tokio::sync::oneshot::channel();
        let (read, mut reply) = tokio::sync::oneshot::channel();
        assert!(tx.try_send(Input::Pause(pause)).is_ok());
        clipboard.try_send("pending".into()).unwrap();
        assert!(outbound.try_send(read).is_ok());
        job.revoke();
        assert!(job.stopped.load(Ordering::Acquire));
        assert!(tx.is_closed() && clipboard.is_closed() && outbound.is_closed());
        assert!(job.input.is_empty());
        use tokio::sync::oneshot::error::TryRecvError;
        assert_eq!(ack.try_recv(), Err(TryRecvError::Closed));
        assert!(matches!(reply.try_recv(), Err(TryRecvError::Closed)));
    }
}
