//! Two deliberately distinct portal flows: ScreenCast alone for viewing, or
//! RemoteDesktop owning a combined session and all of its persistence options.
use std::{
    collections::BTreeSet,
    fs, io::{Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use ashpd::desktop::{
    PersistMode, Session, SessionPortal,
    clipboard::{Clipboard, SelectionOwnerChanged, SetSelectionOptions},
    remote_desktop::{Axis, DeviceType, KeyState, RemoteDesktop, SelectDevicesOptions, SelectedDevices},
    screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType, Stream},
};
use futures_util::StreamExt;
use tokio::time::{sleep, timeout};

use super::{Job, Login, capture, clipboard, eis};
use crate::{host::Input, input::{Event, translate}};

/// A portal token is single-use, scoped to one kind of local grant. It is not
/// remote-device authentication and never skips the app's per-session prompt.
struct Restore(PathBuf);

impl Restore {
    fn new(scope: &str) -> Self {
        Self(crate::service::user_data_dir().join(format!("portal-{scope}.token")))
    }

    fn metadata(&self) -> Result<Option<fs::Metadata>> {
        let meta = match fs::symlink_metadata(&self.0) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        ensure!(meta.is_file() && meta.uid() == unsafe { libc::geteuid() } && meta.nlink() == 1,
            "unexpected portal token file");
        Ok(Some(meta))
    }

    fn discard(&self, expected: &fs::Metadata) -> Result<()> {
        if let Some(current) = self.metadata()? {
            ensure!((expected.dev(), expected.ino()) == (current.dev(), current.ino()), "portal token changed");
            fs::remove_file(&self.0)?;
        }
        Ok(())
    }

    fn valid(value: &str) -> bool {
        !value.is_empty() && value.len() <= 4096 && !value.chars().any(|c| c.is_control() || c.is_whitespace())
    }

    fn read(&self) -> Result<Option<(String, fs::Metadata)>> {
        let Some(meta) = self.metadata()? else { return Ok(None) };
        // Discard malformed local state before the single authorization request.
        // Never read a public, oversized, or non-regular file as a grant.
        let mut token = None;
        if meta.mode() & 0o7777 == 0o600 && (1..=4096).contains(&meta.len()) {
            let file = fs::OpenOptions::new().read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(&self.0)?;
            let opened = file.metadata()?;
            ensure!((meta.dev(), meta.ino()) == (opened.dev(), opened.ino()) && opened.mode() == meta.mode(),
                "portal token changed");
            let mut bytes = Vec::new();
            file.take(4097).read_to_end(&mut bytes)?;
            token = String::from_utf8(bytes).ok().filter(|s| Self::valid(s));
        }
        match token {
            Some(value) => Ok(Some((value, meta))),
            None => {
                self.discard(&meta)?;
                Ok(None)
            }
        }
    }

    fn replace(&self, previous: Option<&fs::Metadata>, new: Option<&str>) -> Result<()> {
        let Some(value) = new.filter(|s| Self::valid(s)) else {
            if let Some(meta) = previous {
                self.discard(meta)?;
            }
            return Ok(());
        };
        if let Some(dir) = self.0.parent() { fs::create_dir_all(dir)?; }
        let tmp = self.0.with_extension(format!("token.tmp.{}", std::process::id()));
        let _ = fs::remove_file(&tmp);
        let mut f = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&tmp)?;
        if let Err(e) = f.write_all(value.as_bytes()) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        drop(f);
        if let Err(e) = fs::rename(&tmp, &self.0) {
            let _ = fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }
}

// A view grant is independent of the requested control devices. Never use
// partial device grants, and never make a second Start after a refusal.
fn granted(job: &mut Job, devices: DeviceType) -> bool {
    if devices.contains(DeviceType::KEYBOARD | DeviceType::POINTER) { return true; }
    job.view_only();
    false
}

fn events(gate: &crate::host::InputGate, msg: &crate::proto::Msg, width: u32, height: u32) -> Vec<Event> {
    translate(msg, width, height).unwrap_or_else(|error| {
        gate.reject(error.to_string());
        Vec::new()
    })
}

async fn sources(cast: &Screencast) -> Result<SelectSourcesOptions> {
    let mut opts = SelectSourcesOptions::default().set_sources(SourceType::MONITOR).set_multiple(false);
    if cast.version() >= 2 {
        let modes = cast.available_cursor_modes().await?;
        if modes.contains(CursorMode::METADATA) {
            opts = opts.set_cursor_mode(CursorMode::METADATA);
        } else if modes.contains(CursorMode::EMBEDDED) {
            opts = opts.set_cursor_mode(CursorMode::EMBEDDED);
        }
    }
    Ok(opts)
}

fn one(streams: &[Stream]) -> Result<&Stream> {
    let [stream] = streams else { bail!("the portal must approve one monitor") };
    ensure!(stream.source_type().is_none_or(|source| source == SourceType::MONITOR), "not a monitor grant");
    Ok(stream)
}

async fn authorized<T: SessionPortal>(
    session: &Session<T>, restore: &Restore, login: &Login, stop: Arc<AtomicBool>,
    work: impl Future<Output = Result<()>>,
) -> Result<()> {
    let closed = session.receive_closed().await?;
    tokio::pin!(closed);
    let result = tokio::select! {
        biased;
        _ = closed.next() => {
            if let Ok(Some(meta)) = restore.metadata() { let _ = restore.discard(&meta); }
            Err(anyhow::anyhow!("portal session revoked"))
        }
        result = login.revoked() => result,
        _ = async { while !stop.load(Ordering::Acquire) { sleep(Duration::from_millis(20)).await; } } => Ok(()),
        result = work => result,
    };
    stop.store(true, Ordering::Release);
    // Close before this worker returns; no retained input or automatic reconnect.
    let _ = timeout(Duration::from_secs(1), session.close()).await;
    result
}

pub(super) async fn share(job: &mut Job, control: bool, login: &Login) -> Result<()> {
    let bus = zbus::Connection::session().await?;
    let cast = Screencast::with_connection(bus.clone()).await?;
    let stop = job.stopped.clone();
    if !control {
        let restore = Restore::new("view");
        let session = cast.create_session(Default::default()).await?;
        return authorized(&session, &restore, login, stop, async {
            let mut options = sources(&cast).await?;
            let prev = if cast.version() >= 4 {
                let saved = restore.read()?;
                options = options.set_persist_mode(PersistMode::ExplicitlyRevoked)
                    .set_restore_token(saved.as_ref().map(|(t, _)| t.as_str()));
                saved.map(|(_, m)| m)
            } else { None };
            cast.select_sources(&session, options).await?.response()?;
            let grant = cast.start(&session, None, Default::default()).await?.response()?;
            if cast.version() >= 4 { restore.replace(prev.as_ref(), grant.restore_token())?; }
            let stream = one(grant.streams())?;
            let fd = cast.open_pipe_wire_remote(&session, Default::default()).await?;
            ensure!(login.active().await?, super::Locked("desktop locked or inactive"));
            ensure!(!job.stopped.load(Ordering::Acquire), "desktop session ended");
            let cursor = capture::CursorConfig {
                sync: job.cursor_sync.clone(),
                last_inject_ms: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                origin: std::time::Instant::now(),
                view_only: true,
            };
            capture::run(fd, stream.pipe_wire_node_id(), job.frames.clone(), Default::default(), cursor, job.target_fps.clone(), job.key.clone()).await
        }).await;
    }

    let desktop = RemoteDesktop::with_connection(bus.clone()).await?;
    let devices = DeviceType::KEYBOARD | DeviceType::POINTER;
    ensure!(desktop.available_device_types().await?.contains(devices), "portal offers view-only sharing");
    // Clipboard access is optional even when local policy permitted a request.
    // A missing backend, rejected request or absent Start flag must not turn
    // otherwise authorized control into a failed or implicitly enabled grant.
    let mut clip = if job.clipboard.is_some() {
        Clipboard::with_connection(bus).await.ok().filter(|portal| portal.version() >= 1)
    } else { None };
    let restore = Restore::new(if clip.is_some() { "control-clipboard" } else { "control" });
    let session = desktop.create_session(Default::default()).await?;
    authorized(&session, &restore, login, stop, async {
        let grant = negotiate_control_session(&desktop, &cast, &session, &restore, &mut clip).await?;
        let stream = one(grant.streams())?;
        let fd = cast.open_pipe_wire_remote(&session, Default::default()).await?;
        ensure!(login.active().await?, super::Locked("desktop locked or inactive"));
        ensure!(!job.stopped.load(Ordering::Acquire), "desktop session ended");
        let frames = job.frames.clone();
        let origin = std::time::Instant::now();
        let last_inject_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
        if !granted(job, grant.devices()) {
            let cursor = capture::CursorConfig {
                sync: job.cursor_sync.clone(),
                last_inject_ms,
                origin,
                view_only: true,
            };
            return capture::run(fd, stream.pipe_wire_node_id(), frames, Default::default(), cursor, job.target_fps.clone(), job.key.clone()).await;
        }
        let clip = clip.filter(|_| grant.is_clipboard_enabled());
        let rx = job.clipboard.take().filter(|_| clip.is_some());
        let outgoing = job.outbound.take().filter(|_| clip.is_some());
        let stopped = job.stopped.clone();
        let geometry = capture::Geometry::default();
        let node = stream.pipe_wire_node_id();
        let logical = stream.size().and_then(|(w, h)| (w > 0 && h > 0).then_some((w as u32, h as u32)));
        let backend = if desktop.version() >= 2 {
            match desktop.connect_to_eis(&session, Default::default()).await {
                Ok(eis_fd) => match eis::Client::connect(eis_fd, stream.mapping_id(), stream.position(), logical).await {
                    Ok(client) => {
                        crate::log!("Portal input: EIS (node {node}, region {})", client.region_summary());
                        Backend::Eis(client)
                    }
                    Err(e) => {
                        crate::log!("Portal EIS init failed: {e:#}");
                        return Err(e);
                    }
                },
                Err(e) => {
                    crate::log!("Portal ConnectToEIS unavailable, using D-Bus: {e}");
                    Backend::Dbus { desktop: &desktop, session: &session, node, logical }
                }
            }
        } else {
            crate::log!("Portal input: D-Bus (node {node}, logical {logical:?})");
            Backend::Dbus { desktop: &desktop, session: &session, node, logical }
        };
        let cursor = capture::CursorConfig {
            sync: job.cursor_sync.clone(),
            last_inject_ms: last_inject_ms.clone(),
            origin,
            view_only: false,
        };
        let target_fps = job.target_fps.clone();
        let key = job.key.clone();
        let pointer = Controller {
            backend,
            keys: BTreeSet::new(),
            buttons: BTreeSet::new(),
            wheel: [0.; 2],
            magnify_rem: 0.0,
            magnify_ctrl: false,
            last_inject_ms,
            origin,
        };
        tokio::select! {
            result = capture::run(fd, node, frames, geometry.clone(), cursor, target_fps, key) => result,
            result = pointer.drive(job, geometry) => result,
            result = async {
                if let (Some(portal), Some(receiver), Some(local_clip_tx)) = (&clip, rx, outgoing)
                    && let Err(error) = clipboard::run(&session, portal, receiver, local_clip_tx, &stopped).await
                {
                    crate::log!("Portal clipboard disabled: {error}");
                }
                // Drop the receiver on failure so the host can explicitly reject
                // further offers. Never win the select and end screen sharing.
                std::future::pending::<Result<()>>().await
            } => result,
        }
    }).await
}

enum Backend<'a> {
    Eis(eis::Client),
    Dbus {
        desktop: &'a RemoteDesktop,
        session: &'a Session<RemoteDesktop>,
        node: u32,
        logical: Option<(u32, u32)>,
    },
}

struct Controller<'a> {
    backend: Backend<'a>,
    keys: BTreeSet<u32>,
    buttons: BTreeSet<u32>,
    wheel: [f64; 2],
    magnify_rem: f64,
    magnify_ctrl: bool,
    last_inject_ms: Arc<std::sync::atomic::AtomicU64>,
    origin: std::time::Instant,
}

impl Controller<'_> {
    async fn drive(mut self, job: &mut Job, geometry: capture::Geometry) -> Result<()> {
        // Reject pre-authorization events, but don't drop a pending consent barrier.
        let mut stale = job.input.len();
        loop {
            let item = match &mut self.backend {
                Backend::Eis(client) => tokio::select! {
                    biased;
                    res = client.pump() => { res?; continue; }
                    item = job.input.recv() => item,
                },
                Backend::Dbus { .. } => job.input.recv().await,
            };
            let Some(item) = item else { break };
            if job.stopped.load(Ordering::Acquire) || job.input.is_closed() { break; }
            let msg = match item {
                Input::Pause(ack) => {
                    // The host stops accepting remote input before sending Pause.
                    // Complete every key/button release before a local dialog appears.
                    self.release_all().await;
                    stale = job.input.len();
                    let _ = ack.send(());
                    continue;
                }
                Input::Event(_) if stale > 0 => { stale -= 1; continue; }
                Input::Event(crate::proto::Msg::ReleaseAll) => {
                    self.release_all().await;
                    continue;
                }
                Input::Event(msg) => msg,
            };
            let area = match geometry.get() {
                Some(area) => Some(area),
                None if matches!(
                    msg,
                    crate::proto::Msg::Key { down: false, .. }
                        | crate::proto::Msg::MouseButton { down: false, .. }
                ) => None,
                None => continue,
            };
            let (w, h) = area.map_or((1, 1), |a| (a.width, a.height));
            let events = events(&job.gate, &msg, w, h);
            for event in events {
                if job.stopped.load(Ordering::Acquire) || job.input.is_closed() { return Ok(()); }
                if area.is_some() && geometry.get() != area { break; }
                self.dispatch(event, area).await;
            }
        }
        Ok(())
    }

    async fn dispatch(&mut self, event: Event, area: Option<capture::Area>) {
        match event {
            Event::Key { code, down } => {
                if code == 29 {
                    self.magnify_ctrl = false;
                }
                if self.send_key(code, down).await {
                    if down { self.keys.insert(code); } else { self.keys.remove(&code); }
                }
            }
            Event::Text { keysym } => match &mut self.backend {
                Backend::Eis(client) => client.text_ascii(keysym),
                Backend::Dbus { desktop, session, .. } => {
                    if let Err(e) = desktop.notify_keyboard_keysym(session, keysym as i32, KeyState::Pressed, Default::default()).await {
                        crate::log!("Portal keysym press error: {e}");
                        return;
                    }
                    let _ = desktop.notify_keyboard_keysym(session, keysym as i32, KeyState::Released, Default::default()).await;
                }
            },
            Event::Button { code, down } => {
                if self.send_button(code, down).await {
                    if down { self.buttons.insert(code); } else { self.buttons.remove(&code); }
                }
            }
            Event::Move { x, y } => {
                let Some(area) = area else { return };
                self.last_inject_ms.store((self.origin.elapsed().as_millis() as u64).max(1), Ordering::Relaxed);
                match &mut self.backend {
                    Backend::Eis(client) => {
                        if let Err(e) = client.motion_absolute(area, x, y) {
                            crate::log!("EIS motion error: {e}");
                        }
                    }
                    Backend::Dbus { desktop, session, node, logical } => {
                        let Some(size) = *logical else { return };
                        let (x, y) = area.logical(x, y, size);
                        if let Err(e) = desktop.notify_pointer_motion_absolute(session, *node, x, y, Default::default()).await {
                            crate::log!("Portal motion error: {e}");
                        }
                    }
                }
            }
            Event::Relative { dx, dy } => {
                self.last_inject_ms.store((self.origin.elapsed().as_millis() as u64).max(1), Ordering::Relaxed);
                match &mut self.backend {
                    Backend::Eis(client) => client.motion_relative(dx, dy),
                    Backend::Dbus { desktop, session, .. } => {
                        if let Err(e) = desktop.notify_pointer_motion(session, dx, dy, Default::default()).await {
                            crate::log!("Portal relative motion error: {e}");
                        }
                    }
                }
            }
            Event::Axis { x, y } => match &mut self.backend {
                Backend::Eis(client) => {
                    self.wheel[0] += x * 120.0;
                    self.wheel[1] += y * 120.0;
                    let dx = self.wheel[0].trunc() as i32;
                    let dy = self.wheel[1].trunc() as i32;
                    if dx != 0 || dy != 0 {
                        client.scroll_discrete(dx, dy);
                        self.wheel[0] -= f64::from(dx);
                        self.wheel[1] -= f64::from(dy);
                    }
                }
                Backend::Dbus { desktop, session, .. } => {
                    for (index, (axis, delta)) in [(Axis::Horizontal, x), (Axis::Vertical, y)].into_iter().enumerate() {
                        self.wheel[index] += delta;
                        let steps = self.wheel[index].trunc() as i32;
                        if steps != 0 {
                            if let Err(e) = desktop.notify_pointer_axis_discrete(session, axis, steps, Default::default()).await {
                                crate::log!("Portal axis error: {e}");
                            }
                            self.wheel[index] -= f64::from(steps);
                        }
                    }
                }
            },
            Event::Magnify { phase, delta } => {
                use crate::proto::{MAGNIFY_BEGAN, MAGNIFY_CANCELLED, MAGNIFY_ENDED};
                const KEY_LEFTCTRL: u32 = 29;
                const KEY_RIGHTCTRL: u32 = 97;

                if phase == MAGNIFY_BEGAN {
                    self.magnify_rem = 0.0;
                }
                if delta != 0 {
                    self.magnify_rem += f64::from(delta) * 0.12;
                    let emit = match &self.backend {
                        Backend::Eis(_) => self.magnify_rem.trunc() as i32 != 0,
                        Backend::Dbus { .. } => (self.magnify_rem / 120.0).trunc() as i32 != 0,
                    };
                    if emit {
                        if !self.magnify_ctrl
                            && !self.keys.contains(&KEY_LEFTCTRL)
                            && !self.keys.contains(&KEY_RIGHTCTRL)
                            && self.send_key(KEY_LEFTCTRL, true).await
                        {
                            self.magnify_ctrl = true;
                        }
                        match &mut self.backend {
                            Backend::Eis(client) => {
                                let dy = self.magnify_rem.trunc() as i32;
                                if dy != 0 {
                                    client.scroll_discrete(0, -dy);
                                    self.magnify_rem -= f64::from(dy);
                                }
                            }
                            Backend::Dbus { desktop, session, .. } => {
                                let steps = (self.magnify_rem / 120.0).trunc() as i32;
                                if steps != 0 {
                                    if let Err(e) = desktop.notify_pointer_axis_discrete(session, Axis::Vertical, -steps, Default::default()).await {
                                        crate::log!("Portal magnify axis error: {e}");
                                    }
                                    self.magnify_rem -= f64::from(steps) * 120.0;
                                }
                            }
                        }
                    }
                }
                if matches!(phase, MAGNIFY_ENDED | MAGNIFY_CANCELLED) {
                    self.magnify_rem = 0.0;
                    if self.magnify_ctrl {
                        self.magnify_ctrl = false;
                        let _ = self.send_key(KEY_LEFTCTRL, false).await;
                    }
                }
            }
            Event::ReleaseAll => self.release_all().await,
        }
    }

    async fn send_key(&mut self, code: u32, down: bool) -> bool {
        match &mut self.backend {
            Backend::Eis(client) => { client.key(code, down); true }
            Backend::Dbus { desktop, session, .. } => {
                let state = if down { KeyState::Pressed } else { KeyState::Released };
                match desktop.notify_keyboard_keycode(session, code as i32, state, Default::default()).await {
                    Ok(()) => true,
                    Err(e) => { crate::log!("Portal key error: {e}"); false }
                }
            }
        }
    }

    async fn send_button(&mut self, code: u32, down: bool) -> bool {
        match &mut self.backend {
            Backend::Eis(client) => { client.button(code, down); true }
            Backend::Dbus { desktop, session, .. } => {
                let state = if down { KeyState::Pressed } else { KeyState::Released };
                match desktop.notify_pointer_button(session, code as i32, state, Default::default()).await {
                    Ok(()) => true,
                    Err(e) => { crate::log!("Portal button error: {e}"); false }
                }
            }
        }
    }

    async fn release_all(&mut self) {
        self.wheel = [0.; 2];
        self.magnify_rem = 0.0;
        if self.magnify_ctrl {
            self.magnify_ctrl = false;
            let _ = self.send_key(29, false).await;
        }
        for code in std::mem::take(&mut self.keys) {
            let _ = self.send_key(code, false).await;
        }
        for code in std::mem::take(&mut self.buttons) {
            let _ = self.send_button(code, false).await;
        }
    }
}

// ---------------------------------------------------------------------------
// Process-wide PortalCoordinator & pooled Wayland agent_gui session
// ---------------------------------------------------------------------------

const AGENT_IDLE_TTL: Duration = Duration::from_secs(90);
const VIEWER_PREEMPT_WAIT: Duration = Duration::from_millis(1500);

pub(crate) struct CapturedFrame {
    pub frame: crate::host::Frame,
    pub logical_rect: (i32, i32, u32, u32),
}

async fn negotiate_control_session(
    desktop: &RemoteDesktop,
    cast: &Screencast,
    session: &Session<RemoteDesktop>,
    restore: &Restore,
    clip: &mut Option<Clipboard>,
) -> Result<SelectedDevices> {
    let devices = DeviceType::KEYBOARD | DeviceType::POINTER;
    let mut options = SelectDevicesOptions::default().set_devices(devices);
    let prev = if desktop.version() >= 2 {
        let saved = restore.read()?;
        options = options
            .set_persist_mode(PersistMode::ExplicitlyRevoked)
            .set_restore_token(saved.as_ref().map(|(t, _)| t.as_str()));
        saved.map(|(_, m)| m)
    } else {
        None
    };
    desktop.select_devices(session, options).await?.response()?;
    cast.select_sources(session, sources(cast).await?).await?.response()?;
    if let Some(api) = clip.as_ref() && api.request(session, Default::default()).await.is_err() {
        *clip = None;
    }
    let grant = desktop.start(session, None, Default::default()).await?.response()?;
    if desktop.version() >= 2 {
        let next = grant.devices().contains(devices).then(|| grant.restore_token()).flatten();
        restore.replace(prev.as_ref(), next)?;
    }
    Ok(grant)
}

enum AgentOp {
    GrabFrame(tokio::sync::oneshot::Sender<Result<CapturedFrame>>),
    Click {
        x: f64,
        y: f64,
        button_code: u32,
        double: bool,
        reply: tokio::sync::oneshot::Sender<Result<()>>,
    },
    Scroll {
        x: f64,
        y: f64,
        delta: i16,
        horizontal: bool,
        reply: tokio::sync::oneshot::Sender<Result<()>>,
    },
    KeyCombo {
        codes: Vec<u32>,
        reply: tokio::sync::oneshot::Sender<Result<()>>,
    },
    TypeAscii {
        text: String,
        enter: bool,
        reply: tokio::sync::oneshot::Sender<Result<()>>,
    },
    PasteText {
        text: String,
        enter: bool,
        reply: tokio::sync::oneshot::Sender<Result<()>>,
    },
}

#[derive(Clone)]
struct AgentHandle {
    id: u64,
    tx: tokio::sync::mpsc::Sender<AgentOp>,
}

enum CoordState {
    Idle,
    Starting {
        done: tokio::sync::watch::Receiver<bool>,
    },
    AgentPooled {
        handle: AgentHandle,
        preempt_tx: Option<tokio::sync::oneshot::Sender<()>>,
        done: tokio::sync::watch::Receiver<bool>,
    },
    ViewerActive,
}

static COORDINATOR: LazyLock<Mutex<CoordState>> = LazyLock::new(|| Mutex::new(CoordState::Idle));
static NEXT_ACTOR_ID: AtomicU64 = AtomicU64::new(1);

pub(crate) struct ViewerLease;

impl Drop for ViewerLease {
    fn drop(&mut self) {
        let mut st = COORDINATOR.lock().unwrap_or_else(|e| e.into_inner());
        if matches!(*st, CoordState::ViewerActive) {
            *st = CoordState::Idle;
        }
    }
}

/// Preempts any pooled Wayland agent session (within 1.5s) and marks the portal
/// as owned by an interactive viewer until the returned lease is dropped.
pub(crate) async fn acquire_for_viewer() -> Result<ViewerLease> {
    let deadline = Instant::now() + VIEWER_PREEMPT_WAIT;
    loop {
        let mut wait_done = {
            let mut st = COORDINATOR.lock().unwrap_or_else(|e| e.into_inner());
            match &mut *st {
                CoordState::Idle => {
                    *st = CoordState::ViewerActive;
                    return Ok(ViewerLease);
                }
                CoordState::ViewerActive => bail!("another interactive viewer session owns the portal"),
                CoordState::AgentPooled { preempt_tx, done, .. } => {
                    if let Some(tx) = preempt_tx.take() {
                        let _ = tx.send(());
                    }
                    done.clone()
                }
                CoordState::Starting { done } => done.clone(),
            }
        };
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            bail!("Wayland portal is busy starting an agent session");
        }
        let _ = timeout(remaining, wait_done.wait_for(|&done| done)).await;
    }
}

enum AgentBackend {
    Eis(eis::Client),
    Dbus {
        desktop: RemoteDesktop,
        node: u32,
        origin: (i32, i32),
        logical: Option<(u32, u32)>,
    },
}

struct AgentActor {
    actor_id: u64,
    session: Session<RemoteDesktop>,
    restore: Restore,
    login: Login,
    grabber: capture::FrameGrabber,
    backend: AgentBackend,
    clip: Option<Clipboard>,
    logical_fallback: (i32, i32, u32, u32),
    op_rx: tokio::sync::mpsc::Receiver<AgentOp>,
    preempt_rx: tokio::sync::oneshot::Receiver<()>,
    actor_done: tokio::sync::watch::Sender<bool>,
}

async fn get_or_start_agent() -> Result<AgentHandle> {
    enum Step {
        Retry,
        WaitDone(tokio::sync::watch::Receiver<bool>),
        WaitReady(tokio::sync::oneshot::Receiver<Result<AgentHandle>>),
    }

    loop {
        let step = {
            let mut st = COORDINATOR.lock().unwrap_or_else(|e| e.into_inner());
            match &*st {
                CoordState::AgentPooled { handle, .. } if !handle.tx.is_closed() => {
                    return Ok(handle.clone());
                }
                CoordState::AgentPooled { .. } => {
                    *st = CoordState::Idle;
                    Step::Retry
                }
                CoordState::ViewerActive => {
                    bail!("interactive remote desktop viewer is active; portal-backed GUI actions are unavailable");
                }
                CoordState::Starting { done } => Step::WaitDone(done.clone()),
                CoordState::Idle => {
                    let (done_tx, done_rx) = tokio::sync::watch::channel(false);
                    *st = CoordState::Starting { done: done_rx };
                    // Dedicated current_thread runtime thread:
                    // 1. Non-cancellable so client disconnect during portal Start
                    //    never burns the single-use restore_token.
                    // 2. Owns !Send `eis::Client` (`reis::ei::Callback`) cleanly.
                    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel();
                    let spawn_res = std::thread::Builder::new()
                        .name("rc-agent-portal".into())
                        .spawn(move || run_agent_portal_thread(done_tx, ready_tx));
                    if let Err(e) = spawn_res {
                        if matches!(*st, CoordState::Starting { .. }) {
                            *st = CoordState::Idle;
                        }
                        bail!("spawn Wayland agent portal thread: {e}");
                    }
                    Step::WaitReady(ready_rx)
                }
            }
        };
        match step {
            Step::Retry => {}
            Step::WaitDone(mut done) => {
                let _ = done.wait_for(|&v| v).await;
            }
            Step::WaitReady(ready_rx) => {
                return ready_rx.await.context("Wayland agent portal thread exited unexpectedly")?;
            }
        }
    }
}

fn run_agent_portal_thread(
    start_done: tokio::sync::watch::Sender<bool>,
    ready_tx: tokio::sync::oneshot::Sender<Result<AgentHandle>>,
) {
    let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
        Ok(rt) => rt,
        Err(e) => {
            reset_starting_to_idle(&start_done);
            let _ = ready_tx.send(Err(anyhow::anyhow!("agent portal runtime: {e}")));
            return;
        }
    };
    rt.block_on(async move {
        let (handle, preempt_tx, actor_done_rx, actor) = match start_agent_session_inner().await {
            Ok(v) => v,
            Err(e) => {
                reset_starting_to_idle(&start_done);
                let _ = ready_tx.send(Err(e));
                return;
            }
        };

        {
            let mut st = COORDINATOR.lock().unwrap_or_else(|e| e.into_inner());
            *st = CoordState::AgentPooled {
                handle: handle.clone(),
                preempt_tx: Some(preempt_tx),
                done: actor_done_rx,
            };
        }
        start_done.send_replace(true);
        let _ = ready_tx.send(Ok(handle));

        actor.run().await;
    });
}

fn reset_starting_to_idle(start_done: &tokio::sync::watch::Sender<bool>) {
    let mut st = COORDINATOR.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(*st, CoordState::Starting { .. }) {
        *st = CoordState::Idle;
    }
    drop(st);
    start_done.send_replace(true);
}

async fn start_agent_session_inner() -> Result<(
    AgentHandle,
    tokio::sync::oneshot::Sender<()>,
    tokio::sync::watch::Receiver<bool>,
    AgentActor,
)> {
    let login = timeout(Duration::from_secs(5), Login::connect()).await??;
    ensure!(timeout(Duration::from_secs(5), login.active()).await??, super::Locked("desktop locked or inactive"));

    let bus = zbus::Connection::session().await?;
    let cast = Screencast::with_connection(bus.clone()).await?;
    let desktop = RemoteDesktop::with_connection(bus.clone()).await?;
    let devices = DeviceType::KEYBOARD | DeviceType::POINTER;
    ensure!(
        desktop.available_device_types().await?.contains(devices),
        "Wayland RemoteDesktop portal does not offer keyboard+pointer control"
    );

    let mut clip = Clipboard::with_connection(bus).await.ok().filter(|p| p.version() >= 1);
    let restore = Restore::new(if clip.is_some() { "control-clipboard" } else { "control" });
    let session = desktop.create_session(Default::default()).await?;

    let init = async {
        let grant = negotiate_control_session(&desktop, &cast, &session, &restore, &mut clip).await?;
        ensure!(
            grant.devices().contains(devices),
            "Wayland RemoteDesktop portal did not grant keyboard and pointer control"
        );
        let stream = one(grant.streams())?;
        let node = stream.pipe_wire_node_id();
        let stream_pos = stream.position();
        let stream_size = stream.size().and_then(|(w, h)| (w > 0 && h > 0).then_some((w as u32, h as u32)));
        let fd = cast.open_pipe_wire_remote(&session, Default::default()).await?;
        ensure!(login.active().await?, super::Locked("desktop locked or inactive"));

        let grabber = capture::FrameGrabber::spawn(fd, node)?;
        let clip = clip.filter(|_| grant.is_clipboard_enabled());
        let backend = if desktop.version() >= 2
            && let Ok(eis_fd) = desktop.connect_to_eis(&session, Default::default()).await
        {
            let client = eis::Client::connect(eis_fd, stream.mapping_id(), stream_pos, stream_size).await?;
            crate::log!("Agent portal input: EIS (node {node}, region {})", client.region_summary());
            AgentBackend::Eis(client)
        } else {
            crate::log!("Agent portal input: D-Bus (node {node}, logical {stream_size:?})");
            AgentBackend::Dbus {
                desktop,
                node,
                origin: stream_pos.unwrap_or((0, 0)),
                logical: stream_size,
            }
        };
        let logical_fallback = (
            stream_pos.map_or(0, |p| p.0),
            stream_pos.map_or(0, |p| p.1),
            stream_size.map_or(0, |s| s.0),
            stream_size.map_or(0, |s| s.1),
        );
        Ok::<_, anyhow::Error>((grabber, backend, clip, logical_fallback))
    }
    .await;

    let (grabber, backend, clip, logical_fallback) = match init {
        Ok(v) => v,
        Err(e) => {
            let _ = timeout(Duration::from_secs(1), session.close()).await;
            return Err(e);
        }
    };

    let actor_id = NEXT_ACTOR_ID.fetch_add(1, Ordering::Relaxed);
    let (op_tx, op_rx) = tokio::sync::mpsc::channel(16);
    let (preempt_tx, preempt_rx) = tokio::sync::oneshot::channel();
    let (actor_done_tx, actor_done_rx) = tokio::sync::watch::channel(false);

    Ok((
        AgentHandle { id: actor_id, tx: op_tx },
        preempt_tx,
        actor_done_rx,
        AgentActor {
            actor_id,
            session,
            restore,
            login,
            grabber,
            backend,
            clip,
            logical_fallback,
            op_rx,
            preempt_rx,
            actor_done: actor_done_tx,
        },
    ))
}

impl AgentActor {
    async fn run(mut self) {
        let closed_stream = self.session.receive_closed().await.ok();
        let mut closed_stream = closed_stream.map(Box::pin);
        let login_revoked = self.login.revoked();
        tokio::pin!(login_revoked);
        let idle = sleep(AGENT_IDLE_TTL);
        tokio::pin!(idle);

        loop {
            let op = tokio::select! {
                biased;
                res = async {
                    let AgentBackend::Eis(c) = &mut self.backend else { unreachable!() };
                    c.pump().await
                }, if matches!(self.backend, AgentBackend::Eis(_)) => {
                    if let Err(e) = res {
                        crate::log!("Agent portal EIS ended: {e:#}");
                        break;
                    }
                    continue;
                }
                _ = async { closed_stream.as_mut().unwrap().next().await }, if closed_stream.is_some() => {
                    if let Ok(Some(meta)) = self.restore.metadata() {
                        let _ = self.restore.discard(&meta);
                    }
                    crate::log!("Agent portal session closed by compositor");
                    break;
                }
                res = &mut login_revoked => {
                    crate::log!("Agent portal session ended on lock/inactive: {res:?}");
                    break;
                }
                _ = &mut self.preempt_rx => {
                    crate::log!("Agent portal session preempted by interactive viewer");
                    break;
                }
                _ = &mut idle => {
                    crate::log!("Agent portal session idle TTL expired");
                    break;
                }
                op = self.op_rx.recv() => match op {
                    Some(op) => op,
                    None => break,
                },
            };

            idle.as_mut().reset(tokio::time::Instant::now() + AGENT_IDLE_TTL);
            handle_agent_op(
                &self.session,
                &self.grabber,
                &mut self.backend,
                self.clip.as_ref(),
                self.logical_fallback,
                op,
            )
            .await;
        }

        drop(self.grabber);
        let _ = timeout(Duration::from_secs(1), self.session.close()).await;
        {
            let mut st = COORDINATOR.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(&*st, CoordState::AgentPooled { handle, .. } if handle.id == self.actor_id) {
                *st = CoordState::Idle;
            }
        }
        self.actor_done.send_replace(true);
    }
}

fn ensure_no_prompt() -> Result<()> {
    ensure!(!crate::host::is_prompt_active(), "local consent prompt became active");
    Ok(())
}

async fn handle_agent_op(
    session: &Session<RemoteDesktop>,
    grabber: &capture::FrameGrabber,
    backend: &mut AgentBackend,
    clip: Option<&Clipboard>,
    logical_fallback: (i32, i32, u32, u32),
    op: AgentOp,
) {
    match op {
        AgentOp::GrabFrame(reply) => {
            let res = grabber.grab().await.map(|frame| {
                let logical_rect = match backend {
                    AgentBackend::Eis(c) => c.region(),
                    AgentBackend::Dbus { .. } => None,
                }
                .filter(|&(_, _, w, h)| w > 0 && h > 0)
                .or_else(|| (logical_fallback.2 > 0 && logical_fallback.3 > 0).then_some(logical_fallback))
                .unwrap_or((0, 0, frame.width, frame.height));
                CapturedFrame { frame, logical_rect }
            });
            let _ = reply.send(res);
        }
        AgentOp::Click { x, y, button_code, double, reply } => {
            let res = match ensure_no_prompt() {
                Ok(()) => agent_click_inner(session, backend, x, y, button_code, double).await,
                Err(e) => Err(e),
            };
            let _ = reply.send(res);
        }
        AgentOp::Scroll { x, y, delta, horizontal, reply } => {
            let res = match ensure_no_prompt() {
                Ok(()) => agent_scroll_inner(session, backend, x, y, delta, horizontal).await,
                Err(e) => Err(e),
            };
            let _ = reply.send(res);
        }
        AgentOp::KeyCombo { codes, reply } => {
            let res = match ensure_no_prompt() {
                Ok(()) => agent_key_combo_inner(session, backend, &codes).await,
                Err(e) => Err(e),
            };
            let _ = reply.send(res);
        }
        AgentOp::TypeAscii { text, enter, reply } => {
            let res = match ensure_no_prompt() {
                Ok(()) => agent_type_ascii_inner(session, backend, &text, enter).await,
                Err(e) => Err(e),
            };
            let _ = reply.send(res);
        }
        AgentOp::PasteText { text, enter, reply } => {
            let res = match ensure_no_prompt() {
                Ok(()) => agent_paste_text_inner(session, backend, clip, &text, enter).await,
                Err(e) => Err(e),
            };
            let _ = reply.send(res);
        }
    }
}

async fn agent_move_logical(session: &Session<RemoteDesktop>, backend: &mut AgentBackend, gx: f64, gy: f64) -> Result<()> {
    ensure_no_prompt()?;
    match backend {
        AgentBackend::Eis(client) => client.motion_absolute_logical(gx, gy),
        AgentBackend::Dbus { desktop, node, origin, logical } => {
            let (lw, lh) = logical.context("missing portal logical stream size")?;
            let lx = (gx - f64::from(origin.0)).clamp(0.0, f64::from(lw.saturating_sub(1)));
            let ly = (gy - f64::from(origin.1)).clamp(0.0, f64::from(lh.saturating_sub(1)));
            desktop.notify_pointer_motion_absolute(session, *node, lx, ly, Default::default()).await?;
            Ok(())
        }
    }
}

async fn agent_send_key(session: &Session<RemoteDesktop>, backend: &mut AgentBackend, code: u32, down: bool) -> Result<()> {
    if down {
        ensure_no_prompt()?;
    }
    match backend {
        AgentBackend::Eis(client) => {
            client.key(code, down);
            Ok(())
        }
        AgentBackend::Dbus { desktop, .. } => {
            let state = if down { KeyState::Pressed } else { KeyState::Released };
            desktop.notify_keyboard_keycode(session, code as i32, state, Default::default()).await?;
            Ok(())
        }
    }
}

async fn agent_send_button(session: &Session<RemoteDesktop>, backend: &mut AgentBackend, code: u32, down: bool) -> Result<()> {
    if down {
        ensure_no_prompt()?;
    }
    match backend {
        AgentBackend::Eis(client) => {
            client.button(code, down);
            Ok(())
        }
        AgentBackend::Dbus { desktop, .. } => {
            let state = if down { KeyState::Pressed } else { KeyState::Released };
            desktop.notify_pointer_button(session, code as i32, state, Default::default()).await?;
            Ok(())
        }
    }
}

async fn agent_click_inner(
    session: &Session<RemoteDesktop>,
    backend: &mut AgentBackend,
    x: f64,
    y: f64,
    button_code: u32,
    double: bool,
) -> Result<()> {
    agent_move_logical(session, backend, x, y).await?;
    sleep(Duration::from_millis(15)).await;
    let count = if double { 2 } else { 1 };
    for i in 0..count {
        if i > 0 {
            sleep(Duration::from_millis(40)).await;
        }
        agent_send_button(session, backend, button_code, true).await?;
        sleep(Duration::from_millis(15)).await;
        agent_send_button(session, backend, button_code, false).await?;
    }
    Ok(())
}

async fn agent_scroll_inner(
    session: &Session<RemoteDesktop>,
    backend: &mut AgentBackend,
    x: f64,
    y: f64,
    delta: i16,
    horizontal: bool,
) -> Result<()> {
    agent_move_logical(session, backend, x, y).await?;
    sleep(Duration::from_millis(15)).await;
    ensure_no_prompt()?;
    match backend {
        AgentBackend::Eis(client) => {
            let (dx, dy) = if horizontal { (i32::from(delta), 0) } else { (0, -i32::from(delta)) };
            client.scroll_discrete(dx, dy);
        }
        AgentBackend::Dbus { desktop, .. } => {
            if delta != 0 {
                let q = i32::from(delta) / 120;
                let steps = if q != 0 { q } else { i32::from(delta.signum()) };
                let (axis, val) = if horizontal { (Axis::Horizontal, steps) } else { (Axis::Vertical, -steps) };
                desktop.notify_pointer_axis_discrete(session, axis, val, Default::default()).await?;
            }
        }
    }
    Ok(())
}

async fn agent_key_combo_inner(
    session: &Session<RemoteDesktop>,
    backend: &mut AgentBackend,
    codes: &[u32],
) -> Result<()> {
    for &c in codes {
        agent_send_key(session, backend, c, true).await?;
    }
    sleep(Duration::from_millis(15)).await;
    for &c in codes.iter().rev() {
        agent_send_key(session, backend, c, false).await?;
    }
    Ok(())
}

async fn agent_type_ascii_inner(
    session: &Session<RemoteDesktop>,
    backend: &mut AgentBackend,
    text: &str,
    enter: bool,
) -> Result<()> {
    for b in text.bytes() {
        ensure_no_prompt()?;
        match backend {
            AgentBackend::Eis(client) => client.text_ascii(u32::from(b)),
            AgentBackend::Dbus { desktop, .. } => {
                desktop.notify_keyboard_keysym(session, i32::from(b), KeyState::Pressed, Default::default()).await?;
                desktop.notify_keyboard_keysym(session, i32::from(b), KeyState::Released, Default::default()).await?;
            }
        }
    }
    if enter {
        sleep(Duration::from_millis(25)).await;
        agent_key_combo_inner(session, backend, &[28]).await?;
    }
    Ok(())
}

async fn agent_paste_text_inner(
    session: &Session<RemoteDesktop>,
    backend: &mut AgentBackend,
    clip: Option<&Clipboard>,
    text: &str,
    enter: bool,
) -> Result<()> {
    const KEY_LEFTCTRL: u32 = 29;
    const KEY_V: u32 = 47;
    const KEY_ENTER: u32 = 28;

    let api = clip.context("Wayland portal clipboard is unavailable for pasting non-ASCII or long text")?;
    ensure!(!text.is_empty() && text.len() <= clipboard::LIMIT && !text.contains('\0'), "invalid clipboard text");

    let path: zbus::wire::OwnedObjectPath = serde_json::from_value(serde_json::to_value(session)?)?;
    let mut signals = api.receive_all_signals().await?;

    timeout(
        clipboard::WAIT,
        api.set_selection(session, SetSelectionOptions::default().set_mime_types(clipboard::TEXT)),
    )
    .await??;

    // Wait briefly for compositor to acknowledge session ownership before Ctrl+V.
    let owner_deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    loop {
        let rem = owner_deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            break;
        }
        tokio::select! {
            biased;
            res = async {
                let AgentBackend::Eis(c) = &mut *backend else { unreachable!() };
                c.pump().await
            }, if matches!(backend, AgentBackend::Eis(_)) => { res?; }
            ev = timeout(rem, signals.next()) => {
                let Ok(Some(ev)) = ev else { break };
                if ev.header().member().map(|m| m.as_str()) == Some("SelectionOwnerChanged")
                    && let Ok((owner, info)) = ev.body().deserialize::<(zbus::wire::OwnedObjectPath, SelectionOwnerChanged)>()
                    && owner == path
                    && info.session_is_owner() == Some(true)
                {
                    break;
                }
            }
        }
    }

    agent_key_combo_inner(session, backend, &[KEY_LEFTCTRL, KEY_V]).await?;

    // Serve incoming SelectionTransfer requests while the target app reads the paste.
    let mut transfer_deadline = tokio::time::Instant::now() + Duration::from_millis(500);
    let mut served = false;
    loop {
        let rem = transfer_deadline.saturating_duration_since(tokio::time::Instant::now());
        if rem.is_zero() {
            break;
        }
        tokio::select! {
            biased;
            res = async {
                let AgentBackend::Eis(c) = &mut *backend else { unreachable!() };
                c.pump().await
            }, if matches!(backend, AgentBackend::Eis(_)) => { res?; }
            ev = timeout(rem, signals.next()) => {
                let Ok(Some(ev)) = ev else { break };
                if ev.header().member().map(|m| m.as_str()) == Some("SelectionTransfer")
                    && let Ok((owner, mime, serial)) = ev.body().deserialize::<(zbus::wire::OwnedObjectPath, String, u32)>()
                    && owner == path
                {
                    let ok = if clipboard::TEXT.contains(&mime.as_str()) {
                        if let Ok(fd) = api.selection_write(session, serial).await {
                            matches!(timeout(clipboard::WAIT, clipboard::write(fd.into(), text.as_bytes())).await, Ok(Ok(())))
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    let _ = api.selection_write_done(session, serial, ok).await;
                    if ok && !served {
                        served = true;
                        transfer_deadline = (tokio::time::Instant::now() + Duration::from_millis(40)).min(transfer_deadline);
                    }
                }
            }
        }
    }

    if enter {
        sleep(Duration::from_millis(25)).await;
        agent_key_combo_inner(session, backend, &[KEY_ENTER]).await?;
    }
    Ok(())
}

async fn send_agent_op<T>(make: impl FnOnce(tokio::sync::oneshot::Sender<Result<T>>) -> AgentOp) -> Result<T> {
    let handle = get_or_start_agent().await?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle
        .tx
        .send(make(tx))
        .await
        .map_err(|_| anyhow!("Wayland agent portal session closed"))?;
    rx.await.context("Wayland agent portal session closed mid-request")?
}

pub(crate) async fn ensure_authorized() -> Result<()> {
    get_or_start_agent().await.map(|_| ())
}

pub(crate) async fn agent_grab_frame() -> Result<CapturedFrame> {
    send_agent_op(AgentOp::GrabFrame).await
}

pub(crate) async fn agent_click(x: f64, y: f64, button_code: u32, double: bool) -> Result<()> {
    send_agent_op(|reply| AgentOp::Click { x, y, button_code, double, reply }).await
}

pub(crate) async fn agent_scroll(x: f64, y: f64, delta: i16, horizontal: bool) -> Result<()> {
    send_agent_op(|reply| AgentOp::Scroll { x, y, delta, horizontal, reply }).await
}

pub(crate) async fn agent_key_combo(codes: Vec<u32>) -> Result<()> {
    send_agent_op(|reply| AgentOp::KeyCombo { codes, reply }).await
}

pub(crate) async fn agent_type_ascii(text: String, enter: bool) -> Result<()> {
    send_agent_op(|reply| AgentOp::TypeAscii { text, enter, reply }).await
}

pub(crate) async fn agent_paste_text(text: String, enter: bool) -> Result<()> {
    send_agent_op(|reply| AgentOp::PasteText { text, enter, reply }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_optional_private_and_rotated_on_start() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("rc-portal-test-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let token = Restore(dir.join("view.token"));
        token.replace(None, None)?;
        assert!(token.read()?.is_none());
        token.replace(None, Some("first"))?;
        assert_eq!(fs::metadata(&token.0)?.mode() & 0o777, 0o600);
        let (val, meta) = token.read()?.unwrap();
        assert_eq!(val, "first");
        // Rotating to a replacement overwrites atomically.
        token.replace(Some(&meta), Some("second"))?;
        let (val, meta) = token.read()?.unwrap();
        assert_eq!(val, "second");
        // A grant without a replacement discards the consumed token.
        token.replace(Some(&meta), None)?;
        assert!(token.read()?.is_none());
        fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    fn unusable_owned_state_falls_back_to_a_fresh_request() -> Result<()> {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let dir = std::env::temp_dir().join(format!("rc-portal-bad-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let token = Restore(dir.join("view.token"));
        for bytes in [vec![], vec![0xff], b"bad\0token".to_vec(), vec![b'a'; 4097]] {
            fs::write(&token.0, bytes)?;
            fs::set_permissions(&token.0, fs::Permissions::from_mode(0o600))?;
            assert!(token.read()?.is_none());
            assert!(!token.0.exists());
        }
        fs::write(&token.0, "not-private")?;
        fs::set_permissions(&token.0, fs::Permissions::from_mode(0o644))?;
        assert!(token.read()?.is_none());
        let unrelated = dir.join("other");
        fs::write(&unrelated, "keep")?;
        symlink(&unrelated, &token.0)?;
        assert!(token.read().is_err());
        assert!(token.0.is_symlink());
        assert_eq!(fs::read(&unrelated)?, b"keep");
        fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn partial_grant_keeps_video_only_and_notifies_the_viewer() {
        use tokio::sync::{mpsc, oneshot};
        use crate::{host::InputGate, proto::Msg};
        for devices in [DeviceType::empty(), DeviceType::KEYBOARD, DeviceType::POINTER] {
            let (response, mut notices) = mpsc::channel(2);
            let (cursor_sync, _) = tokio::sync::watch::channel(Default::default());
            let gate = InputGate::new(true, response);
            let (tx, input) = mpsc::channel(2);
            let (clip, rx) = mpsc::channel(1);
            let (outbound, out) = mpsc::channel(1);
            let (sender, _video) = mpsc::channel(1);
            let frames = std::rc::Rc::new(crate::host::CaptureSink::new(sender, || false).0);
            let mut job = Job {
                gate,
                input,
                frames,
                stopped: Arc::default(),
                clipboard: Some(rx),
                outbound: Some(outbound),
                cursor_sync,
                target_fps: Arc::new(std::sync::atomic::AtomicU32::new(60)),
                key: Arc::new(AtomicBool::new(false)),
            };
            let (pause, mut ack) = oneshot::channel();
            assert!(tx.try_send(Input::Event(Msg::ReleaseAll)).is_ok());
            assert!(tx.try_send(Input::Pause(pause)).is_ok());
            assert!(!granted(&mut job, devices));
            assert!(job.input.is_empty() && ack.try_recv().is_ok());
            assert!(clip.is_closed() && out.is_closed());
            assert!(!job.frames.frames.is_closed() && !job.stopped.load(Ordering::Acquire));
            assert!(matches!(notices.try_recv(), Ok(Msg::VirtualDisplayError { message }) if message.starts_with("View only:")));
        }
    }

    #[test]
    fn one_invalid_event_does_not_end_input() {
        use crate::{host::InputGate, proto::Msg};
        let (response, mut notices) = tokio::sync::mpsc::channel(1);
        let gate = InputGate::new(true, response);
        assert!(events(&gate, &Msg::MouseButton { button: 9, down: true }, 10, 10).is_empty());
        assert!(matches!(notices.try_recv(), Ok(Msg::VirtualDisplayError { .. })));
        assert_eq!(events(&gate, &Msg::ReleaseAll, 10, 10), [Event::ReleaseAll]);
    }
}
