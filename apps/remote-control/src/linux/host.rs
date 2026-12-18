//! An authenticated incoming desktop session. Only an interactive user can
//! grant it; a paired device is necessary but never sufficient.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use iroh::{EndpointId, endpoint::{Connection, RecvStream, SendStream}};
use tokio::sync::{mpsc, watch};

use crate::{
    cc,
    i18n::tr,
    net,
    proto::{self, Msg, Quality, VdisplayHello, VdisplaySpec, read_msg},
    sessions,
    video_tx::{OutputFence, VideoTx},
};

#[path = "consent.rs"]
mod consent;
#[path = "media.rs"]
mod media;
#[path = "share.rs"]
mod share;

use consent::Approval;
pub use consent::{Request, lobby_active, lobby_visible, take_request};

pub fn file_approval_available() -> bool {
    Display::current().is_ok()
}

pub async fn approve_files(conn: &Connection, peer: &str, preview: Option<&str>) -> bool {
    let purpose = if preview.is_some() {
        tr("接收这条文字吗？", "Accept this text?")
    } else {
        tr("允许本次连接接收文件吗？", "Accept files for this connection only?")
    };
    let Ok(_exclusive) = ACTIVE.try_lock() else { return false };
    file_approval_available() && crate::wayland::unlocked().await.unwrap_or(false)
        && consent::approved_with_preview(conn, peer, purpose, preview).await
        && crate::wayland::unlocked().await.unwrap_or(false)
}

static FILE_CONTROL: std::sync::Mutex<Option<(usize, InputGate, Arc<AtomicBool>)>> = std::sync::Mutex::new(None);

pub fn file_control_active(sid: usize) -> bool {
    FILE_CONTROL.lock().unwrap().as_ref().is_some_and(|(id, gate, ready)| {
        *id == sid && gate.enabled() && ready.load(Ordering::Acquire)
    })
}

// The platform writer switches to a fresh outgoing queue only after the OS
// accepts the write. Queued observations of the old selection die with it.
pub(crate) struct ClipboardWrite {
    pub text: String,
    pub applied: tokio::sync::oneshot::Sender<mpsc::Receiver<String>>,
}

impl ClipboardWrite {
    pub fn confirm(self, local: &mut mpsc::Sender<String>) -> String {
        let (next, rx) = mpsc::channel(local.max_capacity());
        // A timed-out writer must not strand the backend on an orphaned queue.
        if self.applied.send(rx).is_ok() {
            *local = next;
        }
        self.text
    }
}

pub enum Input {
    Event(Msg),
    #[cfg_attr(not(test), allow(dead_code))]
    Pause(tokio::sync::oneshot::Sender<()>),
}

// A second connection must never be able to click through a local prompt.
static ACTIVE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
pub use sessions::{close_sessions, remove, session_count, track};

pub struct Hello {
    pub private_grant: Option<String>,
    pub caps: u8,
    pub quality: Quality,
    pub vdisplay: VdisplayHello,
    pub restore_vdisplays: Vec<VdisplaySpec>,
}

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub bgra: Vec<u8>,
}

struct Lease {
    conn: Connection,
    output: Arc<OutputFence>,
    stopped: Arc<AtomicBool>,
}

impl Drop for Lease {
    fn drop(&mut self) {
        *FILE_CONTROL.lock().unwrap() = None;
        self.stopped.store(true, Ordering::Release);
        self.output.block();
        if self.conn.close_reason().is_none() {
            self.conn.close(0u32.into(), b"desktop session ended");
        }
        sessions::remove(&self.conn);
    }
}

#[derive(Clone, Copy)]
enum Display {
    Wayland,
    X11,
}

impl Display {
    fn current() -> Result<Self> {
        ensure!(
            unsafe { libc::geteuid() } != 0,
            "desktop sharing requires a logged-in non-root user"
        );
        ensure!(
            std::env::var_os("STATE_DIRECTORY").is_none(),
            "system services cannot share a desktop"
        );
        match std::env::var("XDG_SESSION_TYPE").as_deref() {
            Ok("wayland") => Ok(Self::Wayland),
            Ok("x11") if std::env::var_os("WAYLAND_DISPLAY").is_none() => Ok(Self::X11),
            _ => bail!("no supported local desktop session"),
        }
    }

    fn question(self, control: bool) -> &'static str {
        match (self, control) {
            (Self::Wayland, false) => tr("允许对方仅查看你选择的屏幕吗？", "Share the screen you select for viewing only?"),
            (Self::Wayland, true) => tr(
                "允许对方查看并控制你选择的屏幕，并在授权后双向同步剪贴板文字吗？",
                "Allow control of the selected screen and two-way text clipboard sync if granted?",
            ),
            (Self::X11, false) => tr("允许对方仅查看你的桌面吗？", "Share your entire X11 desktop (all monitors) for viewing only?"),
            (Self::X11, true) => tr(
                "允许对方查看并控制整个 X11 桌面（所有显示器），并双向同步剪贴板文字吗？",
                "Allow control of your entire X11 desktop (all monitors) and two-way text clipboard sync?",
            ),
        }
    }
}

fn approval_rejection(approval: Approval) -> Option<(u32, &'static str)> {
    match approval {
        Approval::Allowed => None,
        Approval::Denied => Some((net::CLOSE_DENIED, "local approval denied")),
        Approval::NoAnswer => Some((net::CLOSE_NO_ANSWER, "no answer to local approval request")),
        Approval::Busy => Some((net::CLOSE_BUSY, "another approval request is pending")),
        Approval::Locked => Some((net::CLOSE_LOCKED, "desktop locked or inactive")),
        Approval::Unavailable => Some((proto::CLOSE_CAPTURE_FAILED, "local approval requires the lobby or zenity")),
    }
}

pub async fn session(
    conn: Connection,
    mut send: SendStream,
    recv: RecvStream,
    hello: Hello,
    peer: String,
    device: EndpointId,
    trusted: bool,
    auto_accept: bool,
    floor: cc::Floor,
) -> Result<()> {
    // The node registered this connection under its admission mutex. The
    // contender must release that registration before returning without a lease.
    let Ok(_exclusive) = ACTIVE.try_lock() else {
        sessions::remove(&conn);
        conn.close(net::CLOSE_BUSY.into(), b"another desktop session is active");
        bail!("another desktop session is active");
    };
    let lease = Lease {
        conn,
        output: Arc::default(),
        stopped: Arc::default(),
    };
    let conn = &lease.conn;
    ensure!(conn.close_reason().is_none(), "desktop session closed before setup");
    if !trusted {
        conn.close(net::CLOSE_NOT_MET.into(), b"device not paired");
        bail!("device not paired");
    }
    if hello.private_grant.is_some()
        || hello.caps & proto::CAN_DETACHED_DISPLAY != 0
        || hello.vdisplay.auto_privacy
        || !hello.restore_vdisplays.is_empty()
    {
        conn.close(proto::CLOSE_DISPLAY_UNAVAILABLE.into(), b"desktop request not supported");
        bail!("a non-private primary display is required");
    }
    let display = Display::current().inspect_err(|_| {
        conn.close(proto::CLOSE_DISPLAY_UNAVAILABLE.into(), b"desktop display unavailable");
    })?;
    #[cfg(not(feature = "wayland-host"))]
    if matches!(display, Display::Wayland) {
        let reason = "Wayland hosting is unavailable in this build. Switch to an X11 session or install the modern Wayland-enabled package.";
        conn.close(proto::CLOSE_CAPTURE_FAILED.into(), reason.as_bytes());
        bail!(reason);
    }
    let can_control = matches!(display, Display::X11) || crate::wayland::can_control().await;
    let control = !hello.vdisplay.read_only && can_control;
    if !crate::wayland::unlocked().await.unwrap_or(false) {
        conn.close(net::CLOSE_LOCKED.into(), b"desktop locked or inactive");
        bail!("desktop locked or inactive");
    }
    let setup_failed = |_: &_| {
        if conn.close_reason().is_none() {
            conn.close(proto::CLOSE_CAPTURE_FAILED.into(), b"desktop setup write failed");
        }
    };
    if !auto_accept {
        send.write_all(&Msg::Waiting.encode()).await.inspect_err(setup_failed)?;
        let approval = consent::approved_for_device(conn, &peer, device, display.question(control)).await;
        if let Some((code, reason)) = approval_rejection(approval) {
            if conn.close_reason().is_none() {
                conn.close(code.into(), reason.as_bytes());
            }
            bail!(reason);
        }
        if !crate::wayland::unlocked().await.unwrap_or(false) {
            conn.close(net::CLOSE_LOCKED.into(), b"desktop locked or inactive");
            bail!("desktop locked or inactive");
        }
    }
    if !hello.vdisplay.read_only && !can_control {
        send.write_all(
            &Msg::VirtualDisplayError {
                message: "View only: this desktop does not grant keyboard and pointer control."
                    .into(),
            }
            .encode(),
        )
        .await.inspect_err(setup_failed)?;
    }
    let clipboard = control
        && (matches!(display, Display::X11) || crate::wayland::clipboard_supported().await);
    ensure!(conn.close_reason().is_none(), "desktop session closed before stream");
    let result = stream(
        &lease,
        send,
        recv,
        hello.quality,
        floor,
        Access {
            display,
            control,
            clipboard,
        },
    )
    .await;
    if let Err(ref e) = result
        && conn.close_reason().is_none()
    {
        let msg = format!("{e:#}");
        let end = msg.floor_char_boundary(msg.len().min(200));
        let code = if e.is::<crate::wayland::Locked>() {
            net::CLOSE_LOCKED
        } else {
            proto::CLOSE_CAPTURE_FAILED
        };
        conn.close(code.into(), msg[..end].as_bytes());
    }
    result
}

struct Access {
    display: Display,
    control: bool,
    clipboard: bool,
}

/// Runtime capability may be narrower than the requested grant. It can only
/// shrink during this connection; a later upgrade needs a fresh consent flow.
#[derive(Clone)]
pub struct InputGate {
    control: Arc<AtomicBool>,
    response: mpsc::Sender<Msg>,
}

impl InputGate {
    pub fn new(control: bool, response: mpsc::Sender<Msg>) -> Self {
        Self {
            control: Arc::new(AtomicBool::new(control)),
            response,
        }
    }

    fn enabled(&self) -> bool {
        self.control.load(Ordering::Acquire)
    }

    #[cfg(any(feature = "wayland-host", test))]
    pub fn view_only(&self) {
        if self.control.swap(false, Ordering::AcqRel) {
            self.reject("View only: the portal did not grant keyboard and pointer control.".into());
        }
    }

    pub fn reject(&self, message: String) {
        let _ = self.response.try_send(Msg::VirtualDisplayError { message });
    }
}

struct Channels {
    away: AtomicBool,
    ready: Arc<AtomicBool>,
    input: mpsc::Sender<Input>,
    output: Arc<OutputFence>,
    gate: InputGate,
    response: mpsc::Sender<Msg>,
    quality: watch::Sender<Quality>,
    key: Arc<AtomicBool>,
    audio: watch::Sender<bool>,
    audio_wanted: AtomicBool,
    clips: watch::Sender<Option<share::Decision>>,
}

async fn stream(
    lease: &Lease,
    send: SendStream,
    recv: RecvStream,
    quality: Quality,
    floor: cc::Floor,
    access: Access,
) -> Result<()> {
    let conn = &lease.conn;
    let (frame_tx, frames) = mpsc::channel(2);
    let (input, input_rx) = mpsc::channel(64);
    let (clip_tx, clipboard) = mpsc::channel(4);
    let (local_clip_tx, local_clip_rx) = mpsc::channel(4);
    let (clips, decisions) = watch::channel(None);
    let (incoming, transfers) = mpsc::channel(4);
    let (audio, listen) = watch::channel(false);
    let (response, messages) = mpsc::channel(32);
    let (settings, updates) = watch::channel(quality);
    let key = Arc::new(AtomicBool::new(true));
    let tx = VideoTx::start(
        conn.clone(),
        floor,
        60,
        20e6,
        key.clone(),
        lease.output.clone(),
    );
    let ready = Arc::new(AtomicBool::new(false));
    let gate = InputGate::new(access.control, response.clone());
    *FILE_CONTROL.lock().unwrap() = Some((conn.stable_id(), gate.clone(), ready.clone()));
    let report = response.clone();
    let channels = Channels {
        away: AtomicBool::new(false),
        ready: ready.clone(),
        input,
        response: response.clone(),
        quality: settings,
        key: key.clone(),
        audio,
        audio_wanted: AtomicBool::new(false),
        clips,
        output: lease.output.clone(),
        gate: gate.clone(),
    };
    // Fence the first frame before either worker can run on a public path.
    let public_since = if net::selected_path_kind_rtt(conn).0 == net::PathKind::Public {
        lease.output.block();
        tx.paused.store(true, Ordering::Release);
        response.try_send(Msg::Paused { on: true })?;
        Some(tokio::time::Instant::now())
    } else { None };
    let stopped = lease.stopped.clone();
    let clip_ready = ready.clone();
    let send_clip = access.clipboard.then_some(clipboard);
    let capture = tokio::task::spawn_blocking(move || match access.display {
        #[cfg(not(feature = "wayland-host"))]
        Display::Wayland => unreachable!("Wayland hosting rejected before consent"),
        #[cfg(feature = "wayland-host")]
        Display::Wayland => crate::wayland::run(
            access.control,
            frame_tx,
            input_rx,
            stopped,
            send_clip,
            local_clip_tx,
            gate,
        ),
        Display::X11 => crate::x11::run(
            access.control,
            frame_tx,
            input_rx,
            stopped,
            send_clip,
            local_clip_tx,
            clip_ready,
            report,
        ),
    });
    let encoder = media::Video {
        tx: tx.clone(),
        key,
        ready: ready.clone(),
        output: lease.output.clone(),
        response,
    };
    let video = tokio::task::spawn_blocking(move || encoder.run(frames, updates));
    tokio::select! {
        biased;
        _ = conn.closed() => Ok(()),
        result = media_workers(capture, video) => result,
        result = supervise(conn, &channels, &tx, public_since) => result,
        result = receive(recv, &access, &channels, &tx) => result,
        result = transmit(send, messages, &tx) => result,
        result = share::audio(conn, &channels, listen, tx.audio_red_level()) => result,
        result = share::incoming(conn, decisions, incoming, access.clipboard, &channels.gate) => result,
        result = share::clipboard(conn, &channels, transfers, clip_tx, local_clip_rx), if access.clipboard => result,
    }
}

// Either worker can see channel EOF before the other worker's actual error
// reaches its JoinHandle. Only an error is terminal on its own.
async fn media_workers(
    mut capture: tokio::task::JoinHandle<Result<()>>,
    mut video: tokio::task::JoinHandle<Result<()>>,
) -> Result<()> {
    tokio::select! {
        biased;
        result = &mut video => { result??; capture.await? }
        result = &mut capture => { result??; video.await? }
    }
}

const PAUSE_LIMIT: Duration = Duration::from_secs(10);

fn pause_for_path(kind: net::PathKind, paused: bool) -> bool {
    // Losing path selection while paused doesn't start a new grace period.
    kind == net::PathKind::Public || (paused && kind == net::PathKind::None)
}

async fn supervise(
    conn: &Connection,
    ch: &Channels,
    tx: &VideoTx,
    mut since: Option<tokio::time::Instant>,
) -> Result<()> {
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    let mut notice = None;
    loop {
        tick.tick().await;
        let kind = net::selected_path_kind_rtt(conn).0;
        let public = pause_for_path(kind, since.is_some());
        let away = ch.away.load(Ordering::Acquire);
        match (public, since) {
            (true, None) => {
                ch.output.block();
                tx.paused.store(true, Ordering::Release);
                since = Some(tokio::time::Instant::now());
                notice = Some(true);
            }
            (true, Some(_)) if away => since = Some(tokio::time::Instant::now()),
            (true, Some(start)) if start.elapsed() >= PAUSE_LIMIT => {
                conn.close(net::CLOSE_NO_DIRECT.into(), b"no direct path");
                bail!("no direct path after 10s");
            }
            (false, Some(_)) => {
                since = None;
                ch.key.store(true, Ordering::Release);
                ch.output.resume();
                tx.paused.store(away, Ordering::Release);
                notice = Some(false);
            }
            _ => {}
        }
        // The control stream can stall longer than the public-path budget.
        // Retry a full queue on the next tick without stopping the path watch.
        if let Some(on) = notice {
            match ch.response.try_send(Msg::Paused { on }) {
                Ok(()) => notice = None,
                Err(mpsc::error::TrySendError::Full(_)) => {}
                Err(mpsc::error::TrySendError::Closed(_)) => bail!("control stream closed"),
            }
        }
    }
}

async fn transmit(mut send: SendStream, mut rx: mpsc::Receiver<Msg>, tx: &VideoTx) -> Result<()> {
    let mut stats = tokio::time::interval(Duration::from_secs(1));
    stats.tick().await;
    loop {
        let msg = tokio::select! {
            Some(msg) = rx.recv() => msg,
            _ = stats.tick() => Msg::Stats(tx.take_stats()),
        };
        tx.notify_ctrl();
        tokio::time::timeout(Duration::from_secs(30), send.write_all(&msg.encode())).await??;
    }
}

fn printable(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| (b' '..=b'~').contains(&b))
}

/// Motion is the only coalescible input. Keep at most one pending run and
/// flush it before changing motion kind or dispatching a button/key/wheel.
/// Key-up, button-up and ReleaseAll are never dropped on a full channel.
struct Motion {
    generation: u64,
    msg: Msg,
}

impl Motion {
    fn merge(&mut self, msg: &Msg) -> bool {
        match (&mut self.msg, msg) {
            (Msg::MouseMove { x, y }, Msg::MouseMove { x: nx, y: ny }) => {
                *x = *nx;
                *y = *ny;
                true
            }
            (Msg::MouseDelta { dx, dy }, Msg::MouseDelta { dx: nx, dy: ny }) => {
                let (Some(x), Some(y)) = (dx.checked_add(*nx), dy.checked_add(*ny)) else {
                    return false;
                };
                *dx = x;
                *dy = y;
                true
            }
            _ => false,
        }
    }
}

impl Channels {
    fn permitted(&self, generation: u64) -> bool {
        self.gate.enabled() && self.ready.load(Ordering::Acquire) && self.output.permits(generation)
    }

    async fn deliver(&self, generation: u64, msg: Msg) -> Result<()> {
        let permit = self.input.reserve().await?;
        // Permission may have changed while the backend was busy. A prompt
        // already releases all held keys as part of its Pause barrier.
        if self.permitted(generation) {
            permit.send(Input::Event(msg));
        }
        Ok(())
    }

    async fn queue(&self, pending: &mut Option<Motion>, generation: u64, msg: Msg) -> Result<()> {
        if pending.as_ref().is_some_and(|p| p.generation != generation) {
            *pending = None;
        }
        if let Some(m) = pending.as_mut()
            && m.merge(&msg)
        {
            return Ok(());
        }
        if let Some(m) = pending.take() {
            self.deliver(m.generation, m.msg).await?;
        }
        if !self.permitted(generation) {
            return Ok(());
        }
        if matches!(msg, Msg::MouseMove { .. } | Msg::MouseDelta { .. }) {
            *pending = Some(Motion { generation, msg });
        } else {
            self.deliver(generation, msg).await?;
        }
        Ok(())
    }
}

async fn receive(mut recv: RecvStream, access: &Access, ch: &Channels, tx: &VideoTx) -> Result<()> {
    let mut pending: Option<Motion> = None;
    loop {
        // read_msg reads a length and body in stages, so never cancel and
        // restart it just because the motion channel became writable.
        let read = read_msg(&mut recv);
        tokio::pin!(read);
        if pending.is_some() {
            tokio::select! {
                biased;
                slot=ch.input.reserve()=>{
                    let slot=slot?;
                    if let Some(m)=pending.take() && ch.permitted(m.generation){
                        slot.send(Input::Event(m.msg));
                    }
                }
                result=&mut read=>{
                    handle(result?,access,ch,tx,&mut pending).await?;
                    continue;
                }
            }
        }
        handle(read.await?, access, ch, tx, &mut pending).await?;
    }
}

async fn handle(
    msg: Msg,
    access: &Access,
    ch: &Channels,
    tx: &VideoTx,
    pending: &mut Option<Motion>,
) -> Result<()> {
    let generation = ch.output.generation();
    let active = !tx.is_paused() && ch.permitted(generation);
    match msg {
        Msg::Ping { t_us } => ch.response.send(Msg::Pong { t_us }).await?,
        Msg::RequestKeyframe => ch.key.store(true, Ordering::Release),
        Msg::Quality(q) => {
            ch.quality.send_replace(q);
        }
        Msg::Throttle { fps } => {
            let away = fps == proto::THROTTLE_AWAY;
            ch.away.store(away, Ordering::Release);
            tx.paused.store(away || !ch.output.permits(generation), Ordering::Release);
            if away {
                ch.audio.send_replace(false);
                *pending = None;
                if active {
                    ch.deliver(generation, Msg::ReleaseAll).await?;
                }
            } else {
                ch.key.store(true, Ordering::Release);
                if ch.gate.enabled() && ch.audio_wanted.load(Ordering::Acquire) {
                    ch.audio.send_replace(true);
                }
            }
        }
        Msg::Audio(cfg) => {
            let want = ch.gate.enabled() && cfg.enabled && !cfg.lossless && cfg.channels == 2;
            ch.audio_wanted.store(want, Ordering::Release);
            ch.audio
                .send_replace(want && !ch.away.load(Ordering::Acquire));
        }
        Msg::ClipOffer {
            seq,
            seen,
            format,
            bytes,
        } => {
            let offer = (seq, seen, format, bytes as usize);
            let allowed = active && access.clipboard && share::supported(offer);
            ch.clips.send_replace(Some(share::Decision {
                offer,
                allowed,
                generation,
            }));
            if !allowed {
                ch.gate.reject("Clipboard unavailable: only UTF-8 text up to 1 MiB is accepted.".into());
            }
        }
        Msg::TextInput { ref text } if !printable(text) => {
            ch.gate.reject(
                "Linux text input only accepts printable ASCII; the entire text was rejected."
                    .into(),
            );
        }
        Msg::MouseMove { .. }
        | Msg::MouseButton { .. }
        | Msg::MouseDelta { .. }
        | Msg::Wheel { .. }
        | Msg::Key { .. }
        | Msg::TextInput { .. }
        | Msg::ReleaseAll
            if active =>
        {
            ch.queue(pending, generation, msg).await?
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn losing_path_selection_keeps_the_public_pause_until_recovery() {
        use net::PathKind::{Direct, None, Public, Relay};
        let mut paused = false;
        for (kind, expected) in [
            (None, false), (Public, true), (None, true), (Public, true),
            (Direct, false), (None, false), (Public, true), (Relay, false),
        ] {
            paused = pause_for_path(kind, paused);
            assert_eq!(paused, expected, "{kind:?}");
        }
    }

    #[test]
    fn only_explicit_refusal_closes_as_denied() {
        assert_eq!(approval_rejection(Approval::Allowed), None);
        for (answer, expected) in [
            (Approval::Denied, proto::CLOSE_DENIED),
            (Approval::NoAnswer, proto::CLOSE_NO_ANSWER),
            (Approval::Busy, proto::CLOSE_BUSY),
            (Approval::Locked, proto::CLOSE_LOCKED),
        ] {
            assert_eq!(approval_rejection(answer).unwrap().0, expected);
        }
        assert_eq!(
            approval_rejection(Approval::Unavailable),
            Some((proto::CLOSE_CAPTURE_FAILED, "local approval requires the lobby or zenity")),
        );
    }

    #[tokio::test]
    async fn a_clean_channel_eof_cannot_hide_the_other_worker_failure() {
        for video_fails in [true, false] {
            let (done, eof) = tokio::sync::oneshot::channel();
            let clean = tokio::spawn(async move {
                done.send(()).unwrap();
                Ok(())
            });
            let failed = tokio::spawn(async move {
                eof.await?;
                tokio::task::yield_now().await;
                bail!(if video_fails { "encoder failed" } else { "capture revoked" })
            });
            let result = if video_fails {
                media_workers(clean, failed).await
            } else {
                media_workers(failed, clean).await
            };
            assert_eq!(result.unwrap_err().to_string(), if video_fails { "encoder failed" } else { "capture revoked" });
        }
    }

    #[test]
    fn text_is_validated_as_a_whole_before_delivery() {
        assert!(printable(" C++ @!~"));
        for mixed in ["ok中文", "user😀", "e\u{301}", "line\n", "x\0", "\u{7f}"] {
            assert!(!printable(mixed));
        }
    }

    pub(super) async fn test_pair(
        sender: iroh::endpoint::QuicTransportConfig,
        receiver: iroh::endpoint::QuicTransportConfig,
    ) -> Result<(iroh::Endpoint, iroh::Endpoint, Connection, Connection)> {
        use iroh::{Endpoint, EndpointAddr, RelayMode, endpoint::presets::Minimal};
        let bind = || Endpoint::builder(Minimal).relay_mode(RelayMode::Disabled)
            .clear_ip_transports().bind_addr("127.0.0.1:0").unwrap();
        let alpn = b"test/desktop";
        let host = bind().alpns(vec![alpn.to_vec()]).transport_config(sender).bind().await?;
        let peer = bind().transport_config(receiver).bind().await?;
        let addr = EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
        let (remote, local) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(peer.connect(addr, alpn), async { host.accept().await.unwrap().await })
        }).await?;
        Ok((host, peer, local?, remote?))
    }

    pub(super) fn test_channels() -> (Channels, mpsc::Receiver<Input>) {
        let (input, rx) = mpsc::channel(1);
        let (response, _) = mpsc::channel(2);
        let channels = Channels {
            away: AtomicBool::new(false),
            ready: Arc::new(AtomicBool::new(true)),
            input,
            output: Default::default(),
            gate: InputGate::new(true, response.clone()),
            response,
            quality: watch::channel(Quality::default()).0,
            key: Default::default(),
            audio: watch::channel(false).0,
            audio_wanted: AtomicBool::new(false),
            clips: watch::channel(None).0,
        };
        (channels, rx)
    }

    #[tokio::test]
    async fn full_input_preserves_click_order_and_releases() -> Result<()> {
        let (ch, mut rx) = test_channels();
        let mut pending = None;
        let generation = ch.output.generation();
        let send = async {
            ch.queue(
                &mut pending,
                generation,
                Msg::Key {
                    scan: 0x1d,
                    down: true,
                },
            )
            .await?;
            ch.queue(&mut pending, generation, Msg::MouseMove { x: 10, y: 20 })
                .await?;
            ch.queue(&mut pending, generation, Msg::MouseMove { x: 25, y: 50 })
                .await?;
            ch.queue(
                &mut pending,
                generation,
                Msg::MouseButton {
                    button: 0,
                    down: true,
                },
            )
            .await?;
            ch.queue(&mut pending, generation, Msg::MouseDelta { dx: 3, dy: 4 })
                .await?;
            ch.queue(&mut pending, generation, Msg::MouseDelta { dx: 2, dy: -2 })
                .await?;
            ch.queue(
                &mut pending,
                generation,
                Msg::MouseButton {
                    button: 0,
                    down: false,
                },
            )
            .await?;
            ch.queue(
                &mut pending,
                generation,
                Msg::Key {
                    scan: 0x1d,
                    down: false,
                },
            )
            .await?;
            ch.queue(&mut pending, generation, Msg::ReleaseAll).await
        };
        let consume = async {
            tokio::task::yield_now().await;
            for expected in [
                Msg::Key {
                    scan: 0x1d,
                    down: true,
                },
                Msg::MouseMove { x: 25, y: 50 },
                Msg::MouseButton {
                    button: 0,
                    down: true,
                },
                Msg::MouseDelta { dx: 5, dy: 2 },
                Msg::MouseButton {
                    button: 0,
                    down: false,
                },
                Msg::Key {
                    scan: 0x1d,
                    down: false,
                },
                Msg::ReleaseAll,
            ] {
                let Some(Input::Event(msg)) = rx.recv().await else {
                    panic!("missing input")
                };
                assert_eq!(msg.encode(), expected.encode());
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(send, consume)
        })
        .await?;
        result
    }

    #[tokio::test]
    async fn blocked_input_cannot_survive_a_consent_barrier() -> Result<()> {
        let (ch, mut rx) = test_channels();
        let generation = ch.output.generation();
        ch.deliver(generation, Msg::ReleaseAll).await?;
        let queued = ch.deliver(
            generation,
            Msg::Key {
                scan: 1,
                down: true,
            },
        );
        tokio::pin!(queued);
        tokio::select! {
            biased;
            _=&mut queued=>panic!("backpressure did not wait"),
            _=tokio::task::yield_now()=>{}
        }
        ch.output.block();
        assert!(matches!(
            rx.recv().await,
            Some(Input::Event(Msg::ReleaseAll))
        ));
        ch.output.resume();
        queued.await?;
        assert!(rx.try_recv().is_err());
        ch.gate.view_only();
        ch.deliver(
            ch.output.generation(),
            Msg::Key {
                scan: 1,
                down: true,
            },
        )
        .await?;
        assert!(rx.try_recv().is_err());
        Ok(())
    }

    #[tokio::test]
    async fn initial_audio_request_before_first_frame_is_honored_and_survives_away() -> Result<()> {
        let (_host, _peer, local, _remote) =
            test_pair(Default::default(), Default::default()).await?;
        let (ch, _rx) = test_channels();
        ch.ready.store(false, Ordering::Release);
        let audio_rx = ch.audio.subscribe();
        let tx = VideoTx::start(
            local,
            cc::Floor::default(),
            60,
            20e6,
            ch.key.clone(),
            ch.output.clone(),
        );
        let access = Access {
            display: Display::X11,
            control: true,
            clipboard: true,
        };
        let mut pending = None;

        // Initial Msg::Audio arrives right after Hello, before frame 0 sets ch.ready.
        handle(
            Msg::Audio(proto::AudioCfg::default()),
            &access,
            &ch,
            &tx,
            &mut pending,
        )
        .await?;
        assert!(*audio_rx.borrow(), "initial audio enable should not be swallowed before ready");

        // Going away pauses audio without forgetting the viewer's audio preference.
        handle(
            Msg::Throttle {
                fps: proto::THROTTLE_AWAY,
            },
            &access,
            &ch,
            &tx,
            &mut pending,
        )
        .await?;
        assert!(!*audio_rx.borrow());

        // Returning from away restores audio.
        handle(Msg::Throttle { fps: 60 }, &access, &ch, &tx, &mut pending).await?;
        assert!(*audio_rx.borrow());

        // Explicitly disabling audio stays disabled across away/resume.
        handle(
            Msg::Audio(proto::AudioCfg {
                enabled: false,
                ..Default::default()
            }),
            &access,
            &ch,
            &tx,
            &mut pending,
        )
        .await?;
        assert!(!*audio_rx.borrow());
        handle(
            Msg::Throttle {
                fps: proto::THROTTLE_AWAY,
            },
            &access,
            &ch,
            &tx,
            &mut pending,
        )
        .await?;
        handle(Msg::Throttle { fps: 60 }, &access, &ch, &tx, &mut pending).await?;
        assert!(!*audio_rx.borrow());

        // View-only gate rejects audio enable.
        ch.gate.view_only();
        handle(
            Msg::Audio(proto::AudioCfg::default()),
            &access,
            &ch,
            &tx,
            &mut pending,
        )
        .await?;
        assert!(!*audio_rx.borrow());
        Ok(())
    }
}
