//! Attended Xorg host. Call only after the peer and this session have been
//! approved locally. A lock, layout change or loss of the session ends sharing.
#[path = "x11_clipboard.rs"]
mod clipboard;
#[path = "x11_image.rs"]
mod image;
#[path = "x11_input.rs"]
mod controls;

use std::{
    sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering}},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use tokio::sync::mpsc::{Receiver, Sender, error::TrySendError};
use x11rb::{
    connection::Connection,
    protocol::{
        Event as XEvent, screensaver::{self, ConnectionExt as _}, xproto::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

use crate::{host::{ClipboardWrite, Frame, Input}, input, proto::Msg, wayland::Locked};

fn native_display(session: &str, display: &str, wayland: bool) -> bool {
    let Some(number) = display.strip_prefix(':') else { return false };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    session == "x11" && !wayland && match number.split_once('.') {
        Some((server, screen)) => digits(server) && digits(screen),
        None => digits(number),
    }
}

fn local_session() -> Result<()> {
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let display = std::env::var("DISPLAY").unwrap_or_default();
    ensure!(native_display(&session, &display, std::env::var_os("WAYLAND_DISPLAY").is_some()),
        "Xorg sharing requires a local X11 session; Wayland must use the portal");
    Ok(())
}

fn screen_active(conn: &RustConnection, root: u32) -> Result<()> {
    let state = conn.screensaver_query_info(root)?.reply()?.state;
    ensure!(state == u8::from(screensaver::State::OFF) || state == u8::from(screensaver::State::DISABLED),
        Locked("X screen saver active"));
    Ok(())
}

// Subscribe before the synchronized initial sample. Any subsequent saver
// transition invalidates the grant, even if it is already off at the next frame.
fn watch_saver(conn: &RustConnection, root: u32) -> Result<()> {
    conn.screensaver_select_input(root, screensaver::Event::NOTIFY_MASK | screensaver::Event::CYCLE_MASK)?.check()?;
    screen_active(conn, root)?;
    check_display(conn)
}

fn check_display(conn: &RustConnection) -> Result<()> {
    while let Some(event) = conn.poll_for_event()? {
        match event {
            XEvent::RandrNotify(_) | XEvent::RandrScreenChangeNotify(_) =>
                bail!("Xorg monitor layout changed; authorize a new session"),
            XEvent::ScreensaverNotify(e) => {
                if e.state != screensaver::State::OFF
                    && e.state != screensaver::State::DISABLED
                {
                    bail!(Locked("X screen saver active"));
                }
            }
            XEvent::Error(e) => bail!("Xorg protocol error: {e:?}"),
            _ => {}
        }
    }
    Ok(())
}

// Only wire validation and unsupported keyboard/pointer capabilities are
// recoverable. X11 errors and a failed authorization check always propagate.
fn apply(
    controls: &mut controls::Controls<'_>, msg: &Msg, width: u16, height: u16,
    mut allowed: impl FnMut() -> Result<()>,
) -> Result<Option<String>> {
    let events = match input::translate(msg, width.into(), height.into()) {
        Ok(events) => events,
        Err(reason) => {
            allowed()?;
            return Ok(Some(reason.to_string()));
        }
    };
    Ok(match controls.dispatch(&events, allowed)? {
        controls::Delivery::Applied => None,
        controls::Delivery::Rejected(reason) => Some(reason.into()),
    })
}

pub fn run(
    control: bool,
    frames: Sender<Frame>,
    mut input: Receiver<Input>,
    stopped: Arc<AtomicBool>,
    clipboard: Option<Receiver<ClipboardWrite>>,
    local_clips: Sender<String>,
    ready: Arc<AtomicBool>,
    response: Sender<Msg>,
    target_fps: Arc<AtomicU32>,
) -> Result<()> {
    local_session()?;
    ensure!(control || clipboard.is_none(), "clipboard requires an explicit control grant");
    // One D-Bus connection for the grant. Keep the lock watcher running even
    // while this worker is blocked in X11 or dispatching a long input packet.
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build()?;
    let login = runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), async {
            let login = crate::wayland::Login::connect().await?;
            ensure!(login.active().await?, Locked("login session locked or inactive"));
            Ok::<_, anyhow::Error>(login)
        }).await
    }).context("login session check timed out")??;
    let mut revoked = runtime.spawn(async move { login.revoked().await });
    let (conn, screen) = RustConnection::connect(None)?;
    let screen = &conn.setup().roots[screen];
    let root = screen.root;
    ensure!(!conn.query_extension(b"XWAYLAND")?.reply()?.present, "XWayland is not a desktop capture backend");
    watch_saver(&conn, root)?;
    let image = image::Image::new(&conn, screen)?;
    let mut controls = control.then(|| controls::Controls::new(&conn, root)).transpose()?;
    if let Some(incoming) = clipboard {
        clipboard::Clipboard::spawn(incoming, local_clips, ready, stopped.clone())?;
    }
    let mut next_frame = Instant::now();
    let mut next_notice = next_frame;
    let mut next_saver_check = next_frame;
    while !stopped.load(Ordering::Acquire) && !frames.is_closed() && !input.is_closed() {
        let mut guard = |input: &Receiver<Input>| {
            ensure!(!stopped.load(Ordering::Acquire) && !frames.is_closed() && !input.is_closed(),
                "Xorg session ended");
            // Drain subscribed events before every input without an extra X round trip.
            check_display(&conn)?;
            if revoked.is_finished() {
                stopped.store(true, Ordering::Release);
                let result = runtime.block_on(&mut revoked).context("login monitor task failed")?;
                if let Err(error) = result {
                    crate::log!("X11 desktop authorization ended: {error:#}");
                    return Err(error);
                }
                bail!("login monitor stopped");
            }
            ensure!(!stopped.load(Ordering::Acquire) && !input.is_closed()
                && !frames.is_closed() && !response.is_closed(), "desktop authorization ended");
            Ok(())
        };
        let now = Instant::now();
        if now >= next_frame {
            if now >= next_saver_check {
                screen_active(&conn, root)?;
                next_saver_check = now + Duration::from_millis(500);
            }
            guard(&input)?;
            let fps = target_fps.load(Ordering::Relaxed).clamp(1, 144);
            let step = Duration::from_nanos(1_000_000_000 / u64::from(fps));
            next_frame += step;
            if next_frame <= Instant::now() {
                next_frame = Instant::now() + step;
            }
            match frames.try_reserve() {
                Ok(slot) => {
                    let frame = image.capture()?;
                    guard(&input)?;
                    slot.send(frame);
                }
                Err(TrySendError::Full(_)) => {} // Skip capture, never enqueue latency.
                Err(TrySendError::Closed(_)) => break,
            }
        }
        match input.try_recv() {
            Ok(Input::Pause(ack)) => {
                if let Some(controls) = &mut controls {
                    controls.pause()?;
                }
                guard(&input)?;
                let _ = ack.send(());
            }
            Ok(Input::Event(msg)) => {
                if let Some(controls) = &mut controls
                    && let Some(message) = apply(controls, &msg, image.width, image.height, || guard(&input))?
                    && Instant::now() >= next_notice
                {
                    // A repeated unsupported key must not block releases or flood the viewer.
                    if let Err(TrySendError::Closed(_)) = response.try_send(Msg::VirtualDisplayError { message }) {
                        break;
                    }
                    next_notice = Instant::now() + Duration::from_secs(1);
                }
            }
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => break,
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => {
                std::thread::sleep(next_frame.saturating_duration_since(Instant::now()).min(Duration::from_millis(2)));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::Event;

    #[test]
    fn no_wayland_or_tcp_fallback() {
        assert!(native_display("x11", ":10.0", false));
        assert!(!native_display("wayland", ":0", false));
        assert!(!native_display("x11", ":0", true));
        assert!(!native_display("x11", "localhost:10.0", false));
        assert!(!native_display("", ":1", false));
    }

    fn clipboard_roundtrip() -> Result<()> {
        use tokio::sync::mpsc;
        let (write, incoming) = mpsc::channel(2);
        let (local_tx, _before_write) = mpsc::channel(1);
        let ready = Arc::new(AtomicBool::new(false));
        let mut clip = clipboard::Clipboard::new(incoming, local_tx, ready.clone())?;
        let fixture = "Xvfb • 你好";
        let (applied, mut ack) = tokio::sync::oneshot::channel();
        assert!(write.try_send(ClipboardWrite { text: fixture.to_owned(), applied }).is_ok());
        clip.apply_incoming()?;
        let mut local_rx = ack.try_recv()?;
        // Self-written text must not echo back on poll.
        clip.poll_local()?;
        assert!(local_rx.try_recv().is_err());
        // External copying before readiness, and later while the channel is full.
        let mut other = arboard::Clipboard::new()?;
        assert_eq!(other.get_text()?, fixture);
        other.set_text("from-local-app")?;
        clip.poll_local()?;
        assert!(local_rx.try_recv().is_err());
        ready.store(true, Ordering::Release);
        clip.poll_local()?;
        other.set_text("newer-copy")?;
        clip.poll_local()?;
        assert_eq!(local_rx.try_recv().ok().as_deref(), Some("from-local-app"));
        clip.poll_local()?;
        assert_eq!(local_rx.try_recv().ok().as_deref(), Some("newer-copy"));
        clip.poll_local()?;
        assert!(local_rx.try_recv().is_err());

        // A real selection owner that never answers ConvertSelection.
        use x11rb::protocol::xproto::{CreateWindowAux, WindowClass};
        let (stall, screen) = RustConnection::connect(None)?;
        let window = stall.generate_id()?;
        stall.create_window(0, window, stall.setup().roots[screen].root, 0, 0, 1, 1, 0,
            WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?.check()?;
        let atom = stall.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
        stall.set_selection_owner(window, atom, x11rb::CURRENT_TIME)?.check()?;
        let start = Instant::now();
        clip.poll_local()?;
        assert!(start.elapsed() <= Duration::from_millis(500));
        assert!(matches!(stall.poll_for_event()?, Some(XEvent::SelectionRequest(_))));
        assert!(local_rx.is_empty());

        stall.set_selection_owner(window, atom, x11rb::CURRENT_TIME)?.check()?;
        let (applied, mut reply) = tokio::sync::oneshot::channel();
        let start = Instant::now();
        std::thread::scope(|scope| -> Result<()> {
            scope.spawn(|| {
                std::thread::sleep(Duration::from_millis(25));
                assert!(write.try_send(ClipboardWrite { text: "interrupt".into(), applied }).is_ok());
            });
            clip.poll_local()
        })?;
        clip.apply_incoming()?;
        assert!(reply.try_recv().is_ok());
        assert!(start.elapsed() < Duration::from_millis(250));
        assert_eq!(other.get_text()?, "interrupt");
        Ok(())
    }

    fn reject_only_one_request(controls: &mut controls::Controls<'_>) -> Result<()> {
        let send = |controls: &mut controls::Controls<'_>, msg: &Msg| apply(controls, msg, 640, 480, || Ok(()));
        for msg in [
            Msg::Key { scan: 0xffff, down: true },
            Msg::MouseButton { button: 5, down: true },
            Msg::TextInput { text: "valid prefix 中".into() },
        ] {
            assert!(send(controls, &msg)?.is_some());
        }
        let text = Msg::TextInput { text: "Ab!".into() };
        // Caps Lock makes this layout ambiguous. Reject the entire string,
        // then allow it again on this same control session once Caps is off.
        for expected_rejection in [true, false] {
            for down in [true, false] {
                assert!(send(controls, &Msg::Key { scan: 0x3a, down })?.is_none());
            }
            assert_eq!(send(controls, &text)?.is_some(), expected_rejection);
        }
        assert!(apply(controls, &text, 640, 480, || bail!("authorization revoked")).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires an isolated disposable Xvfb with RC_TEST_XVFB matching DISPLAY"]
    fn xvfb_shm_and_release() -> Result<()> {
        use x11rb::protocol::xproto::{CreateGCAux, Rectangle};
        local_session()?;
        ensure!(std::env::var("RC_TEST_XVFB")? == std::env::var("DISPLAY")?, "not a disposable display");
        let (conn, screen) = RustConnection::connect(None)?;
        let screen = &conn.setup().roots[screen];
        let root = screen.root;
        watch_saver(&conn, root)?;
        let image = image::Image::new(&conn, screen)?;
        let gc = conn.generate_id()?;
        conn.create_gc(gc, root, &CreateGCAux::new().foreground(0x123456))?.check()?;
        conn.poly_fill_rectangle(root, gc, &[Rectangle { x: 0, y: 0, width: 8, height: 8 }])?.check()?;
        let frame = image.capture()?;
        assert_eq!(&frame.bgra[..3], &[0x56, 0x34, 0x12]);
        let visible = frame.stride * frame.height as usize;
        assert_eq!(&frame.bgra[visible..], &[0; 16]);

        let pressed = || -> Result<bool> { Ok(conn.query_keymap()?.reply()?.keys[4] & 0x40 != 0) };
        assert!(!pressed()?);
        {
            let mut controls = controls::Controls::new(&conn, root)?;
            let key = Event::Key { code: 30, down: true };
            assert!(controls.dispatch(&[key], || bail!("revoked")).is_err());
            assert!(!pressed()?);
            reject_only_one_request(&mut controls)?;
            assert!(!pressed()?, "typed text must not leave a key down");
            controls.dispatch(&[Event::Move { x: 23.0, y: 37.0 }, key,
                Event::Button { code: 0x110, down: true }], || Ok(()))?;
            let pointer = conn.query_pointer(root)?.reply()?;
            assert_eq!((pointer.root_x, pointer.root_y), (23, 37));
            assert!(pointer.mask.contains(x11rb::protocol::xproto::KeyButMask::BUTTON1));
            assert!(pressed()?);
            controls.pause()?;
            assert!(!pressed()?, "a prompt must wait for releases");
            assert!(!conn.query_pointer(root)?.reply()?.mask.contains(x11rb::protocol::xproto::KeyButMask::BUTTON1));
            controls.dispatch(&[key, Event::Button { code: 0x110, down: true }], || Ok(()))?;
        }
        assert!(!pressed()?, "disconnect must release pressed keys");
        clipboard_roundtrip()?;
        assert!(!conn.query_pointer(root)?.reply()?.mask.contains(x11rb::protocol::xproto::KeyButMask::BUTTON1));
        // A complete saver cycle between two frames still invalidates the grant.
        use x11rb::protocol::xproto::ScreenSaver;
        check_display(&conn)?;
        conn.force_screen_saver(ScreenSaver::ACTIVE)?.check()?;
        conn.force_screen_saver(ScreenSaver::RESET)?.check()?;
        screen_active(&conn, root)?;
        assert!(check_display(&conn).unwrap_err().is::<Locked>(), "missed screen saver transition");
        Ok(())
    }
}
