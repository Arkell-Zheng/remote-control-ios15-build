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
use iroh::endpoint::{Connection, RecvStream, SendStream};
use tokio::sync::{mpsc, watch};

use crate::{
    cc, net,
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

pub use consent::{Request, lobby_active, lobby_visible, take_request};

pub fn file_approval_available() -> bool {
    Display::current().is_ok()
}

pub async fn approve_files(conn: &Connection, peer: &str, preview: Option<&str>) -> bool {
    let purpose = if preview.is_some() { "Accept this text?" } else { "Accept files for this connection only?" };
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
pub use share::{can_share_text, share_text_once};

pub type ReadSelection = tokio::sync::oneshot::Sender<Result<String>>;

pub enum Input {
    Event(Msg),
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
        self.conn.close(0u32.into(), b"desktop session ended");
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
            (Self::Wayland, false) => "Share the screen you select for viewing only?",
            (Self::Wayland, true) => {
                "Share the screen you select and allow keyboard and mouse control?"
            }
            (Self::X11, false) => "Share your entire X11 desktop (all monitors) for viewing only?",
            (Self::X11, true) => {
                "Share your entire X11 desktop (all monitors) and allow keyboard and mouse control?"
            }
        }
    }
}

pub async fn session(
    conn: Connection,
    mut send: SendStream,
    recv: RecvStream,
    hello: Hello,
    peer: String,
    trusted: bool,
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
    if !trusted
        || hello.private_grant.is_some()
        || hello.caps & proto::CAN_DETACHED_DISPLAY != 0
        || hello.vdisplay.auto_privacy
        || !hello.restore_vdisplays.is_empty()
    {
        conn.close(net::CLOSE_DENIED.into(), b"desktop request not supported");
        bail!("a saved device and a non-private primary display are required");
    }
    let display = Display::current()?;
    #[cfg(not(feature = "wayland-host"))]
    if matches!(display, Display::Wayland) {
        let reason = "Wayland hosting is unavailable in this build. Switch to an X11 session or install the modern Wayland-enabled package.";
        conn.close(net::CLOSE_DENIED.into(), reason.as_bytes());
        bail!(reason);
    }
    let can_control = matches!(display, Display::X11) || crate::wayland::can_control().await;
    let control = !hello.vdisplay.read_only && can_control;
    send.write_all(&Msg::Waiting.encode()).await?;
    if !crate::wayland::unlocked().await?
        || !consent::approved(conn, &peer, display.question(control)).await
        || !crate::wayland::unlocked().await?
    {
        conn.close(net::CLOSE_DENIED.into(), b"local approval required");
        bail!("desktop not authorized");
    }
    if !hello.vdisplay.read_only && !can_control {
        send.write_all(
            &Msg::VirtualDisplayError {
                message: "View only: this desktop does not grant keyboard and pointer control."
                    .into(),
            }
            .encode(),
        )
        .await?;
    }
    let clipboard = control
        && (matches!(display, Display::X11) || crate::wayland::clipboard_supported().await)
        && consent::approved(
            conn,
            &peer,
            "Allow text clipboard requests? You will approve each transfer separately.",
        )
        .await;
    ensure!(
        conn.close_reason().is_none() && crate::wayland::unlocked().await?,
        "desktop no longer available"
    );
    stream(
        &lease,
        send,
        recv,
        hello.quality,
        floor,
        Access {
            peer,
            display,
            control,
            clipboard,
        },
    )
    .await
}

struct Access {
    peer: String,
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
    ready: Arc<AtomicBool>,
    input: mpsc::Sender<Input>,
    output: Arc<OutputFence>,
    prompt: tokio::sync::Mutex<()>,
    gate: InputGate,
    response: mpsc::Sender<Msg>,
    quality: watch::Sender<Quality>,
    key: Arc<AtomicBool>,
    audio: watch::Sender<bool>,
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
    ensure!(
        net::selected_path_kind_rtt(conn).0 != net::PathKind::Public,
        "desktop requires a direct path or own relay"
    );
    let (frame_tx, frames) = mpsc::channel(2);
    let (input, input_rx) = mpsc::channel(64);
    let (clip_tx, clipboard) = mpsc::channel(1);
    let (read, outbound) = mpsc::channel(1);
    let (clips, decisions) = watch::channel(None);
    let (incoming, transfers) = mpsc::channel(1);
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
        ready: ready.clone(),
        input,
        response: response.clone(),
        quality: settings,
        key: key.clone(),
        audio,
        clips,
        output: lease.output.clone(),
        prompt: Default::default(),
        gate: gate.clone(),
    };
    let stopped = lease.stopped.clone();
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
            outbound,
            gate,
        ),
        Display::X11 => crate::x11::run(
            access.control,
            frame_tx,
            input_rx,
            stopped,
            send_clip,
            outbound,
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
        result = capture => result?,
        result = video => result?,
        result = supervise(conn) => result,
        result = receive(recv, &access, &channels, &tx) => result,
        result = transmit(send, messages, &tx) => result,
        result = share::audio(conn, &access.peer, &channels, listen, tx.audio_red_level()) => result,
        result = share::incoming(conn, decisions, incoming, access.clipboard, &channels.gate) => result,
        result = share::clipboard(conn, &access.peer, &channels, transfers, clip_tx, read), if access.clipboard => result,
    }
}

async fn supervise(conn: &Connection) -> Result<()> {
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    loop {
        tick.tick().await;
        if net::selected_path_kind_rtt(conn).0 == net::PathKind::Public {
            conn.close(net::CLOSE_NO_DIRECT.into(), b"no direct path");
            bail!("desktop cannot use a public relay");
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
        tokio::time::timeout(Duration::from_secs(5), send.write_all(&msg.encode())).await??;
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
            tx.paused.store(away, Ordering::Release);
            if away {
                ch.audio.send_replace(false);
                *pending = None;
                if active {
                    ch.deliver(generation, Msg::ReleaseAll).await?;
                }
            } else {
                ch.key.store(true, Ordering::Release);
            }
        }
        Msg::Audio(cfg) => {
            ch.audio
                .send_replace(active && cfg.enabled && !cfg.lossless && cfg.channels == 2);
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
                ch.gate.reject("Clipboard unavailable: only approved text transfers up to 64 KiB are accepted.".into());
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
    fn text_is_validated_as_a_whole_before_delivery() {
        assert!(printable(" C++ @!~"));
        for mixed in ["ok中文", "user😀", "e\u{301}", "line\n", "x\0", "\u{7f}"] {
            assert!(!printable(mixed));
        }
    }

    fn test_channels() -> (Channels, mpsc::Receiver<Input>) {
        let (input, rx) = mpsc::channel(1);
        let (response, _) = mpsc::channel(2);
        let channels = Channels {
            ready: Arc::new(AtomicBool::new(true)),
            input,
            output: Default::default(),
            prompt: Default::default(),
            gate: InputGate::new(true, response.clone()),
            response,
            quality: watch::channel(Quality::default()).0,
            key: Default::default(),
            audio: watch::channel(false).0,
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
}
