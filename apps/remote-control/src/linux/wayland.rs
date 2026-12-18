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
use crate::host::{ClipboardWrite, Frame, Input, InputGate, LocalClip};

#[cfg(feature = "wayland-host")]
#[path = "capture.rs"]
mod capture;
#[cfg(feature = "wayland-host")]
#[path = "portal.rs"]
mod portal;
#[cfg(feature = "wayland-host")]
#[path = "portal_clipboard.rs"]
mod clipboard;

#[derive(Debug)]
pub(crate) struct Locked(pub &'static str);

impl std::fmt::Display for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Locked {}

pub(crate) struct Login {
    session: zbus::Proxy<'static>,
    probe: zbus::Proxy<'static>,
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
        // Property change streams require the cached proxy. The health check
        // must make actual Get calls even when its last values are cached.
        const SESSION: &str = "org.freedesktop.login1.Session";
        let probe = zbus::proxy::Builder::new(&bus)
            .destination(SERVICE).path(path.clone()).interface(SESSION)
            .cache_properties(zbus::proxy::CacheProperties::No)
            .build().await?;
        let session = zbus::Proxy::new(&bus, SERVICE, path, SESSION).await?;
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
        Ok(Self { session, probe, screensaver })
    }

    pub(crate) async fn active(&self) -> Result<bool> {
        let active: bool = self.probe.get_property("Active").await?;
        let locked: bool = self.probe.get_property("LockedHint").await?;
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
            let mut failures = 0u8;
            loop {
                match timeout(Duration::from_secs(5), self.active()).await {
                    Ok(Ok(true)) => failures = 0,
                    Ok(Ok(false)) => bail!(Locked("desktop locked or inactive")),
                    Ok(Err(e)) => {
                        failures += 1;
                        crate::log!("login1 active check error ({failures}/3): {e:#}");
                        ensure!(failures < 3, "login1 active check failed: {e:#}");
                    }
                    Err(_) => {
                        failures += 1;
                        crate::log!("login1 active check timed out ({failures}/3)");
                        ensure!(failures < 3, "login1 active check timed out");
                    }
                }
                sleep(Duration::from_secs(3)).await;
            }
        };
        tokio::pin!(health);
        loop {
            tokio::select! {
                biased;
                _ = owner.next() => bail!("login monitor disconnected"),
                msg = locks.next() => {
                    msg.context("login lock monitor disconnected")?;
                    bail!(Locked("login locked"));
                }
                msg = active.next() => ensure!(msg.context("login monitor closed")?.get().await?, Locked("login inactive")),
                msg = locked.next() => ensure!(!msg.context("lock monitor closed")?.get().await?, Locked("login locked")),
                msg = async { saver.as_mut().unwrap().next().await }, if saver.is_some() => {
                    let changed = msg.context("screen saver monitor disconnected")?;
                    let on: bool = changed.body().deserialize()?;
                    ensure!(!on, Locked("screen saver active"));
                }
                result = &mut health => return result,
            }
        }
    }
}

/// The host checks the session before presenting a local consent dialog.
pub(crate) async fn unlocked() -> Result<bool> {
    timeout(Duration::from_secs(5), async { Login::connect().await?.active().await }).await?
}

#[cfg(feature = "wayland-host")]
struct Job {
    gate: InputGate,
    frames: mpsc::Sender<Frame>,
    input: mpsc::Receiver<Input>,
    clipboard: Option<mpsc::Receiver<ClipboardWrite>>,
    outbound: Option<mpsc::Sender<LocalClip>>,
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
    clipboard: Option<mpsc::Receiver<ClipboardWrite>>,
    local_clip_tx: mpsc::Sender<LocalClip>,
    gate: InputGate,
) -> Result<()> {
    let outbound = clipboard.is_some().then_some(local_clip_tx);
    let mut job = Job { gate, frames, input, clipboard, outbound, stopped };
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    let result = rt.block_on(async {
        ensure!(!control || desktop_is("GNOME") || desktop_is("KDE"), "this Wayland desktop supports view-only sharing");
        ensure!(control || job.clipboard.is_none(), "clipboard requires explicit control permission");
        let login = timeout(Duration::from_secs(5), Login::connect()).await??;
        ensure!(timeout(Duration::from_secs(5), login.active()).await??, Locked("desktop locked or inactive"));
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
        let (outbound, mut requests) = mpsc::channel(1);
        let gate = InputGate::new(true, mpsc::channel(1).0);
        let mut job = Job { gate, frames, input, stopped: Arc::default(), clipboard: Some(rx), outbound: Some(outbound) };
        let (pause, mut ack) = tokio::sync::oneshot::channel();
        let (applied, mut reply) = tokio::sync::oneshot::channel();
        assert!(tx.try_send(Input::Pause(pause)).is_ok());
        assert!(clipboard.try_send(ClipboardWrite { content: crate::host::IncomingClip::Text("pending".into()), applied }).is_ok());
        assert!(job.outbound.as_ref().unwrap().try_send(LocalClip::Text("pending".into())).is_ok());
        job.revoke();
        assert!(job.stopped.load(Ordering::Acquire));
        assert!(tx.is_closed() && clipboard.is_closed() && requests.is_closed());
        assert!(matches!(requests.try_recv().unwrap(), LocalClip::Text(s) if s == "pending"));
        assert!(job.input.is_empty());
        use tokio::sync::oneshot::error::TryRecvError;
        assert_eq!(ack.try_recv(), Err(TryRecvError::Closed));
        assert!(matches!(reply.try_recv(), Err(TryRecvError::Closed)));
    }
}
