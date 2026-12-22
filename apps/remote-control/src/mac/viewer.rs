//! macOS viewer: the session window (AppKit). The picture is a layer-backed
//! view whose layer commits the latest decoded IOSurface on the main thread.
//! Keyboard and mouse go to the host as on Windows. On a PC
//! the modifiers go where they sit: ⌘ is the Windows key, ⌃ is Ctrl, ⌥ is
//! Alt (or, with `Settings::cmd_as_ctrl`, ⌘ is Ctrl and ⌃ the Windows key);
//! a Mac host gets ⌘ as ⌘. Shortcuts with both ⌃ and ⌘ stay on the Mac (the
//! Session menu: full screen ⌃⌘F, Ctrl+Alt+Del ⌃⌘⌫, disconnect ⌃⌘W).

#![allow(dead_code)]

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    sync::{
        Arc, Mutex, mpsc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

#[path = "session_menu.rs"]
mod session_menu;
use session_menu::{Action, Row, SliderKind};

use anyhow::{Result, bail};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSApplication, NSApplicationActivationPolicy,
    NSApplicationPresentationOptions, NSBackingStoreType, NSBezelStyle, NSButton, NSCellImagePosition, NSColor,
    NSControlStateValueOff, NSControlStateValueOn, NSCursor, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType,
    NSFont, NSImage, NSMenu, NSMenuDelegate, NSMenuItem, NSMenuItemValidation, NSMenuToolbarItem, NSModalResponse,
    NSResponder, NSScreen, NSSlider, NSTextAlignment, NSTextField, NSToolbar, NSToolbarDelegate, NSToolbarDisplayMode,
    NSToolbarFlexibleSpaceItemIdentifier, NSToolbarItem, NSToolbarItemIdentifier, NSView, NSWindow, NSWindowDelegate,
    NSWindowStyleMask, NSWindowToolbarStyle,
};
use objc2_foundation::{NSArray, NSDate, NSDefaultRunLoopMode, NSNotification, NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CALayer, CATransaction, kCAGravityResizeAspect};

use crate::{
    i18n::tr,
    log,
    hotkeys::{Action as Shortcut, Hotkeys},
    keys::{self, KeyRouter, Mods, Route},
    lobby::{ViewerSocket, profile_id},
    macdecode::Picture,
    proto::Msg,
    window::{self, WindowState},
};

/// An opaque window generation, never an AppKit object pointer.
#[derive(Clone, Copy)]
pub struct Handle {
    generation: usize,
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    fn CVPixelBufferGetIOSurface(pb: *mut c_void) -> *mut c_void;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGAssociateMouseAndMouseCursorPosition(connected: u32) -> i32;
    fn CGDisplayHideCursor(display: u32) -> i32;
    fn CGDisplayShowCursor(display: u32) -> i32;
    fn CGMainDisplayID() -> u32;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

const K_CG_EVENT_SOURCE_STATE_HID: i32 = 1;
const K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT: u64 = 0x0001_0000;

fn local_caps_lock() -> bool {
    unsafe { CGEventSourceFlagsState(K_CG_EVENT_SOURCE_STATE_HID) & K_CG_EVENT_FLAG_MASK_ALPHA_SHIFT != 0 }
}

/// Only the main thread takes a job or updates the committed picture. A stale
/// handle or a delayed callback cannot consume work for a different window.
struct FrameSlot<P, J> {
    generation: usize,
    shown: Option<P>,
    pending: Option<(usize, J)>,
    scheduled: bool,
}

impl<P, J> FrameSlot<P, J> {
    const fn new(generation: usize) -> Self {
        Self { generation, shown: None, pending: None, scheduled: false }
    }

    fn enqueue(&mut self, generation: usize, ticket: usize, job: J) -> Option<bool> {
        if generation == 0 || generation != self.generation { return None; }
        self.pending = Some((ticket, job));
        Some(!std::mem::replace(&mut self.scheduled, true))
    }

    fn take(&mut self, generation: usize) -> Option<J> {
        if self.generation != generation { return None; }
        self.scheduled = false;
        self.pending.take().map(|(_, job)| job)
    }

    fn cancel(&mut self, generation: usize, ticket: usize) -> bool {
        if self.generation != generation || !self.pending.as_ref().is_some_and(|(t, _)| *t == ticket) {
            return false;
        }
        self.pending = None;
        true
    }
}

#[test]
fn macviewer_frame_slot_coalesces_and_cancels_only_the_matching_ticket() {
    let mut slot: FrameSlot<u8, u8> = FrameSlot::new(4);
    assert_eq!(slot.enqueue(0, 1, 10), None);
    assert_eq!(slot.enqueue(4, 1, 10), Some(true));
    assert_eq!(slot.enqueue(4, 2, 20), Some(false));
    assert!(!slot.cancel(4, 1));
    assert!(!slot.cancel(3, 2));
    assert_eq!(slot.take(3), None);
    assert_eq!(slot.take(4), Some(20));
    assert!(!slot.cancel(4, 2));
    assert_eq!(slot.enqueue(4, 3, 30), Some(true));
    assert!(slot.cancel(4, 3));
    // The cancelled ticket still has a dispatch block in flight.
    assert_eq!(slot.enqueue(4, 4, 40), Some(false));
    assert_eq!(slot.take(4), Some(40));
}

#[test]
fn macviewer_frame_slot_releases_displaced_and_closed_receipts() {
    let mut slot = FrameSlot::<(), _>::new(4);
    let (tx, first) = mpsc::sync_channel::<()>(1);
    assert_eq!(slot.enqueue(4, 1, tx), Some(true));
    let (tx, second) = mpsc::sync_channel::<()>(1);
    assert_eq!(slot.enqueue(4, 2, tx), Some(false));
    assert_eq!(first.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    slot = FrameSlot::new(5);
    assert_eq!(second.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    let (tx, third) = mpsc::sync_channel::<()>(1);
    assert_eq!(slot.enqueue(5, 3, tx), Some(true));
    assert!(slot.take(4).is_none());
    slot.take(5).unwrap().send(()).unwrap();
    assert_eq!(third.try_recv(), Ok(()));
}

struct Submission {
    picture: Picture,
    done: mpsc::SyncSender<ShowResult>,
}

static FRAMES: Mutex<FrameSlot<Picture, Submission>> = Mutex::new(FrameSlot::new(0));
static NEXT_ID: AtomicUsize = AtomicUsize::new(1);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ShowResult {
    Skipped,
    CommittedHidden,
    Presented,
}

fn commit_latest(generation: usize, _mtm: MainThreadMarker) {
    let Some(job) = FRAMES.lock().unwrap().take(generation) else { return };
    if CLOSED.load(Ordering::Acquire) || CLOSE_REQ.load(Ordering::Acquire) { return; }
    let layer = UI.with_borrow(|slot| {
        slot.as_ref().filter(|ui| ui.generation == generation).map(|ui| ui.layer.clone())
    });
    let Some(layer) = layer else { return };
    let surface = unsafe { CVPixelBufferGetIOSurface(job.picture.pixel_buffer()) };
    if surface.is_null() { return; }
    // Both the old and new pixel buffers stay alive through the transaction.
    CATransaction::begin();
    CATransaction::setDisableActions(true);
    unsafe { layer.setContents(Some(&*(surface as *const AnyObject))) };
    CATransaction::commit();
    FRAMES.lock().unwrap().shown = Some(job.picture);
    let hidden = MINIATURIZED.load(Ordering::Acquire) || CLOSED.load(Ordering::Acquire);
    let _ = job.done.send(if hidden { ShowResult::CommittedHidden } else { ShowResult::Presented });
}

impl Handle {
    // Separate from RESTORED: the UI and render loops both need this edge,
    // even if no picture arrived while the window was minimized.
    pub(crate) fn take_gap_reset(&self) -> bool {
        RESET_GAP.swap(false, Ordering::AcqRel)
    }

    pub(crate) fn shown_picture(&self) -> Option<Picture> {
        let slot = FRAMES.lock().unwrap();
        if slot.generation != self.generation || CLOSED.load(Ordering::Acquire) { return None; }
        slot.shown.as_ref().map(|p| Picture(p.0.clone()))
    }

    /// Reports a real commit, not merely acceptance into the main queue.
    pub fn show(&self, pic: Picture) -> ShowResult {
        if pic.pixel_buffer().is_null() || CLOSED.load(Ordering::Acquire) || CLOSE_REQ.load(Ordering::Acquire) {
            return ShowResult::Skipped;
        }
        let generation = self.generation;
        let ticket = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::sync_channel(1);
        let wake = FRAMES.lock().unwrap().enqueue(generation, ticket, Submission { picture: pic, done: tx });
        let Some(wake) = wake else { return ShowResult::Skipped };
        if let Some(mtm) = MainThreadMarker::new() {
            autoreleasepool(|_| commit_latest(generation, mtm));
        } else if wake {
            dispatch2::DispatchQueue::main().exec_async(move || {
                autoreleasepool(|_| commit_latest(generation, MainThreadMarker::new().expect("main queue")));
            });
        }
        // Never wait with a shared lock. Cancel a queued frame on timeout. If
        // AppKit already claimed it, only that short transaction decides its
        // result; a committed first frame must not be misreported as skipped.
        match rx.recv_timeout(std::time::Duration::from_millis(200)) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Disconnected) => ShowResult::Skipped,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if FRAMES.lock().unwrap().cancel(generation, ticket) { ShowResult::Skipped }
                else { rx.recv().unwrap_or(ShowResult::Skipped) }
            }
        }
    }
}

static CLOSE_REQ: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicBool = AtomicBool::new(false);
static FULLSCREEN_REQ: AtomicBool = AtomicBool::new(false);
static FULLSCREEN: AtomicBool = AtomicBool::new(false);
static TRANSITION: AtomicBool = AtomicBool::new(false);
static MINIATURIZED: AtomicBool = AtomicBool::new(false);
static RESTORED: AtomicBool = AtomicBool::new(false);
static RESET_GAP: AtomicBool = AtomicBool::new(false);
static CHROME_DIRTY: AtomicBool = AtomicBool::new(true);
static CURSOR_DIRTY: AtomicBool = AtomicBool::new(true);
static LOCK_KEYS_DIRTY: AtomicBool = AtomicBool::new(false);
static GAME_MOUSE_DIRTY: AtomicBool = AtomicBool::new(false);
static GAME_MOUSE_STOP_REQ: AtomicBool = AtomicBool::new(false);
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_minimized() -> bool {
    MINIATURIZED.load(Ordering::Acquire)
}

pub(crate) fn sync_lock_keys_soon() {
    LOCK_KEYS_DIRTY.store(true, Ordering::Release);
    wake_ui();
}

pub(crate) fn wake_game_mouse() {
    GAME_MOUSE_DIRTY.store(true, Ordering::Release);
    wake_ui();
}

pub(crate) fn stop_game_mouse() {
    GAME_MOUSE_STOP_REQ.store(true, Ordering::Release);
    wake_ui();
}

struct Ui {
    app: Retained<NSApplication>,
    generation: usize,
    layer: Retained<CALayer>,
    window: Retained<NSWindow>,
    view: Retained<PictureView>,
    target: Retained<Target>,
    viewer: Option<ViewerSocket>,
    sigterm: Option<SigtermGuard>,
    started_minimized: bool,
    /// What `menus` were last set up for (None: not yet).
    menus_mac: Option<bool>,
    cursor: Option<Retained<NSCursor>>,
    cursor_gen: u64,
}

/// Session menu items that depend on the host: a PC gets Ctrl+Alt+Del and
/// "⌘ acts as Ctrl", a Mac gets Force Quit and its shortcuts (which this Mac
/// would keep for itself if typed).
#[derive(Clone)]
struct HostMenus {
    sas: Retained<NSMenuItem>,
    pc_only: Vec<Retained<NSMenuItem>>,
    mac_only: Vec<Retained<NSMenuItem>>,
}

impl HostMenus {
    fn show(&self, mac: bool) {
        self.sas.setTitle(&NSString::from_str(if mac {
            tr("强制退出", "Force Quit")
        } else {
            tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del")
        }));
        for it in &self.pc_only {
            it.setHidden(mac);
        }
        for it in &self.mac_only {
            it.setHidden(!mac);
        }
    }
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

// ---- keyboard

/// A Mac key code as a PC set-1 scan code (the inverse of `inject::scan_to_mac`).
fn mac_to_scan(key: u16) -> Option<u16> {
    static TABLE: std::sync::OnceLock<Vec<u16>> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = vec![0u16; 128];
        let scans = (1u16..0x80).chain(0xE000u16..0xE080);
        for scan in scans {
            if let Some(m) = crate::inject::scan_to_mac(scan)
                && (m as usize) < t.len()
                && t[m as usize] == 0
            {
                t[m as usize] = scan;
            }
        }
        // Preferred where several PC keys land on one Mac key.
        t[0x6B] = 0x65; // F14
        t[0x68] = 0x70; // Kana
        t[0x69] = 0x64; // F13
        t
    });
    t.get(key as usize).copied().filter(|&s| s != 0)
}

/// Device-dependent modifier bits (which side), from IOKit's NX_DEVICE*KEYMASK.
fn modifier_bit(key: u16) -> Option<u64> {
    Some(match key {
        0x3B => 0x0001,  // left control
        0x38 => 0x0002,  // left shift
        0x3C => 0x0004,  // right shift
        0x37 => 0x0008,  // left command
        0x36 => 0x0010,  // right command
        0x3A => 0x0020,  // left option
        0x3D => 0x0040,  // right option
        0x3E => 0x2000,  // right control
        _ => return None,
    })
}

// AppKit preflight and KeyRouter must both filter via keys::shortcut
// before the router records a swallowed key-down.
#[test]
fn game_mouse_chord_triggers_shortcut_on_mac() {
    assert!(Shortcut::GameMouse.supported_on_current_platform());
    let keys = Hotkeys::default();
    let mods = Mods { ctrl: true, alt: true, shift: true, win: false };
    let vk = u32::from(b'G');
    assert_eq!(keys::shortcut(keys, vk, mods, true), Some(Shortcut::GameMouse));
    let mut router = KeyRouter::default();
    assert_eq!(router.appkit_down(vk, 0x22, false, mods, keys), (None, Route::Shortcut(Shortcut::GameMouse)));
    assert_eq!(router.appkit_down(vk, 0x22, true, mods, keys), (None, Route::Drop));
    assert_eq!(router.route(vk, 0x22, false, mods, keys), Route::Drop);
    let custom = keys.with(Shortcut::GameMouse, Some("Ctrl+Alt+Shift+K".parse().unwrap())).unwrap();
    assert_eq!(keys::shortcut(custom, b'K'.into(), mods, true), Some(Shortcut::GameMouse));
    assert_eq!(keys::shortcut(custom, b'Q'.into(), mods, true), Some(Shortcut::Quit));
}

const ESC_HOLD: Duration = Duration::from_secs(1);
const ESC_REPEAT_GAP: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Default)]
struct EscHold {
    since: Option<(Instant, Instant)>,
    fired: bool,
}

impl EscHold {
    fn on_esc(&mut self, down: bool, now: Instant) -> bool {
        if !down {
            *self = Self::default();
            return false;
        }
        let since = match self.since {
            Some((since, last)) if now.duration_since(last) <= ESC_REPEAT_GAP => since,
            _ => {
                self.fired = false;
                now
            }
        };
        self.since = Some((since, now));
        if self.fired || now.duration_since(since) < ESC_HOLD {
            return false;
        }
        self.fired = true;
        true
    }
}

thread_local! {
    static ROUTER: RefCell<KeyRouter> = RefCell::new(KeyRouter::default());
    static HOTKEYS: Cell<Hotkeys> = Cell::new(Hotkeys::default());
    static RESUME_CLICK: Cell<Option<u8>> = const { Cell::new(None) };
    static ESC_HOLD_STATE: Cell<EscHold> = const { Cell::new(EscHold { since: None, fired: false }) };
    static GAME_MOUSE_CURSOR_HIDDEN: Cell<bool> = const { Cell::new(false) };
    static GAME_MOUSE_MANUAL: Cell<bool> = const { Cell::new(false) };
    static GAME_MOUSE_REMOTE_WANT: Cell<bool> = const { Cell::new(false) };
    static GAME_MOUSE_AUTO_SUPPRESSED: Cell<bool> = const { Cell::new(false) };
    static NO_DISPLAY_PROMPTED: Cell<Option<u8>> = const { Cell::new(None) };
}

static PROFILE: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
static INPUT_RELEASED: AtomicBool = AtomicBool::new(false);
static MINIMIZE_LOCAL: AtomicBool = AtomicBool::new(false);

/// `Settings::cmd_as_ctrl`, and the settings file it is kept in.
static CMD_AS_CTRL: AtomicBool = AtomicBool::new(false);
static SETTINGS: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Local shortcuts use physical modifiers regardless of the PC command-key preference.
pub fn init_keys(key: &std::path::Path) {
    let _ = PROFILE.set(profile_id(key));
    let _ = SETTINGS.set(crate::store::settings_path(key));
    reload_hotkeys();
}

fn reload_hotkeys() {
    let Some(path) = SETTINGS.get() else { return };
    match crate::store::Settings::try_load(path) {
        Ok(Some(settings)) => {
            CMD_AS_CTRL.store(settings.cmd_as_ctrl, Ordering::Relaxed);
            HOTKEYS.set(settings.hotkeys);
        }
        Ok(None) => {}
        Err(e) => log!("settings: {e:#}"),
    }
}

fn set_cmd_as_ctrl(on: bool) -> Result<()> {
    if let Some(path) = SETTINGS.get() {
        crate::store::Settings::save_cmd_as_ctrl(path, on)?;
    }
    release_all();
    CMD_AS_CTRL.store(on, Ordering::Relaxed);
    Ok(())
}

/// The PC key a Mac key is sent as. `mac_to_scan` is the inverse of what a
/// Mac host does (Ctrl is ⌘, Win is ⌃), so a Mac host gets ⌘ as ⌘. A PC
/// gets the keys where they sit (⌘ is the Windows key, ⌃ is Ctrl), unless
/// ⌘ should act as Ctrl there (`cmd_as_ctrl`).
fn key_scan(key: u16) -> Option<u16> {
    let scan = mac_to_scan(key)?;
    let host_mac = crate::quality::streaming().is_some_and(|(_, s)| s.host_mac);
    if host_mac || CMD_AS_CTRL.load(Ordering::Relaxed) {
        return Some(scan);
    }
    Some(match scan {
        0x1D => 0xE05B,
        0xE01D => 0xE05C,
        0xE05B => 0x1D,
        0xE05C => 0xE01D,
        s => s,
    })
}

fn reset_keys() {
    ROUTER.with_borrow_mut(|router| {
        router.clear();
        router.reset_shortcuts();
    });
}

fn release_all() {
    reset_keys();
    window::send_input(Msg::ReleaseAll);
}

fn local_mods(ev: &NSEvent) -> Mods {
    let flags = ev.modifierFlags();
    Mods {
        ctrl: flags.contains(NSEventModifierFlags::Control),
        alt: flags.contains(NSEventModifierFlags::Option),
        shift: flags.contains(NSEventModifierFlags::Shift),
        win: flags.contains(NSEventModifierFlags::Command),
    }
}

fn custom_shortcut(ev: &NSEvent) -> Option<Shortcut> {
    let vk = crate::hotkeys::mac::vk(ev.keyCode())?;
    keys::shortcut(HOTKEYS.get(), vk.into(), local_mods(ev), true)
}

fn is_key_window() -> bool {
    UI.with(|cell| cell.try_borrow().ok().and_then(|ui| ui.as_ref().map(|u| u.window.isKeyWindow())).unwrap_or(false))
}

fn enter_game_mouse(manual: bool) {
    if !input_active()
        || window::is_closed()
        || window::no_display()
        || TRANSITION.load(Ordering::Acquire)
        || !is_key_window()
    {
        return;
    }
    if window::game_mouse::active() {
        if manual {
            GAME_MOUSE_MANUAL.set(true);
        }
        return;
    }
    unsafe { CGAssociateMouseAndMouseCursorPosition(0) };
    if !GAME_MOUSE_CURSOR_HIDDEN.replace(true) {
        unsafe { CGDisplayHideCursor(CGMainDisplayID()) };
    }
    window::game_mouse::set_active(true);
    GAME_MOUSE_MANUAL.set(manual);
    GAME_MOUSE_AUTO_SUPPRESSED.set(false);
    ESC_HOLD_STATE.set(EscHold::default());
    refresh_chrome();
}

fn leave_game_mouse(manual_release: bool) {
    if GAME_MOUSE_CURSOR_HIDDEN.replace(false) {
        unsafe { CGDisplayShowCursor(CGMainDisplayID()) };
    }
    if window::game_mouse::active() {
        unsafe { CGAssociateMouseAndMouseCursorPosition(1) };
        window::game_mouse::set_active(false);
    }
    GAME_MOUSE_MANUAL.set(false);
    if manual_release && GAME_MOUSE_REMOTE_WANT.get() {
        GAME_MOUSE_AUTO_SUPPRESSED.set(true);
    }
    ESC_HOLD_STATE.set(EscHold::default());
    reset_local_cursor();
    refresh_chrome();
}

fn handle_game_mouse_hint(want: bool) {
    GAME_MOUSE_REMOTE_WANT.set(want);
    if want {
        if !GAME_MOUSE_AUTO_SUPPRESSED.get() && !window::game_mouse::active() {
            enter_game_mouse(false);
        }
    } else {
        GAME_MOUSE_AUTO_SUPPRESSED.set(false);
        if window::game_mouse::active() && !GAME_MOUSE_MANUAL.get() {
            leave_game_mouse(false);
        }
    }
}

fn set_released(released: bool) {
    if released {
        release_all();
        leave_game_mouse(false);
    }
    INPUT_RELEASED.store(released, Ordering::Release);
    if let Some(s) = window::STATE.get() {
        s.focused.store(s.input && !released, Ordering::Relaxed);
    }
    if !released {
        window::sync_lock_keys_mask(local_caps_lock());
        if GAME_MOUSE_REMOTE_WANT.get() && !GAME_MOUSE_AUTO_SUPPRESSED.get() && !window::game_mouse::active() {
            enter_game_mouse(false);
        }
    }
    cursor_changed();
    refresh_chrome();
}

fn input_active() -> bool {
    window::input() && !INPUT_RELEASED.load(Ordering::Acquire)
}

fn run_shortcut(action: Shortcut) {
    if window::is_closed() { return; }
    match action {
        Shortcut::Boss => {
            release_all();
            leave_game_mouse(false);
            // Do not block AppKit on the lobby's request/reply socket.
            let result = std::thread::Builder::new().name("minimize-local".into()).spawn(|| {
                if !PROFILE.get().is_some_and(|&id| ViewerSocket::toggle(id)) {
                    MINIMIZE_LOCAL.store(true, Ordering::Release);
                    wake_ui();
                }
            });
            if result.is_err() { MINIMIZE_LOCAL.store(true, Ordering::Release); wake_ui(); }
        }
        Shortcut::Fullscreen => toggle_fullscreen(),
        Shortcut::Release if window::input() => set_released(true),
        Shortcut::Sas if input_active() => {
            reset_keys();
            window::send_sas();
        }
        Shortcut::GameMouse if input_active() && !window::no_display() => {
            if window::game_mouse::active() {
                leave_game_mouse(true);
            } else {
                enter_game_mouse(true);
            }
        }
        Shortcut::Quit => window::disconnect(),
        _ => {}
    }
}

// ---- pointer

/// Where the picture is in a view of `bounds` (the stream, fit and centred).
fn picture_rect(bounds: NSSize) -> NSRect {
    fit_picture(bounds, window::stream_size())
}

fn fit_picture(bounds: NSSize, (sw, sh): (u32, u32)) -> NSRect {
    if sw == 0 || sh == 0 { return NSRect::default(); }
    let (sw, sh) = (sw as f64, sh as f64);
    let scale = (bounds.width / sw).min(bounds.height / sh);
    let (w, h) = (sw * scale, sh * scale);
    NSRect::new(NSPoint::new((bounds.width - w) / 2.0, (bounds.height - h) / 2.0), NSSize::new(w, h))
}

// Only the layer's committed surface counts. The initial stream size can be
// a placeholder, and set_stream runs just after the layer transaction.
fn committed_size() -> Option<(u32, u32)> {
    use crate::macmedia::{CVPixelBufferGetHeight, CVPixelBufferGetWidth};
    let shown = FRAMES.try_lock().ok()?;
    let pb = shown.shown.as_ref()?.pixel_buffer();
    // SAFETY: the mailbox retains the committed buffer under the lock.
    Some(unsafe { (CVPixelBufferGetWidth(pb) as u32, CVPixelBufferGetHeight(pb) as u32) })
}

fn resume_hit(bounds: NSSize, committed: Option<(u32, u32)>, p: NSPoint) -> bool {
    let Some(size) = committed else { return false };
    let r = fit_picture(bounds, size);
    (r.origin.x..r.origin.x + r.size.width).contains(&p.x)
        && (r.origin.y..r.origin.y + r.size.height).contains(&p.y)
}

#[test]
fn resume_hit_excludes_letterbox_and_empty_frames() {
    let bounds = NSSize::new(1280.0, 720.0);
    let center = NSPoint::new(640.0, 360.0);
    assert!(!resume_hit(bounds, None, center));
    assert!(!resume_hit(bounds, Some((0, 720)), center));
    assert!(resume_hit(bounds, Some((1280, 720)), center));
    let hit = |x, y| resume_hit(bounds, Some((960, 720)), NSPoint::new(x, y));
    assert!(hit(160.0, 0.0));
    assert!(hit(640.0, 360.0));
    for (x, y) in [(159.0, 360.0), (1120.0, 360.0), (640.0, -1.0), (640.0, 720.0)] {
        assert!(!hit(x, y));
    }
}

/// A point in the view (flipped: y down) as a stream position.
fn to_stream(bounds: NSSize, p: NSPoint) -> (u16, u16) {
    let r = picture_rect(bounds);
    let nx = ((p.x - r.origin.x) / r.size.width.max(1.0)).clamp(0.0, 1.0);
    let ny = ((p.y - r.origin.y) / r.size.height.max(1.0)).clamp(0.0, 1.0);
    ((nx * 65535.0).round() as u16, (ny * 65535.0).round() as u16)
}

static SCROLL: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));

// ---- the picture view

define_class!(
    // SAFETY: NSView may be subclassed; no Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcPictureView"]
    struct PictureView;

    unsafe impl NSObjectProtocol for PictureView {}

    impl PictureView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _ev: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, ev: &NSEvent) {
            self.key(ev, true);
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, ev: &NSEvent) {
            self.key(ev, false);
        }

        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, ev: &NSEvent) -> bool {
            let mods = local_mods(ev);
            if (mods.ctrl && mods.win || INPUT_RELEASED.load(Ordering::Acquire)) && custom_shortcut(ev).is_none() {
                false // Leave AppKit menu equivalents available.
            } else {
                // ⌘ shortcuts go to the host, not to the menus.
                self.key(ev, true);
                true
            }
        }

        #[unsafe(method(flagsChanged:))]
        fn flags_changed(&self, ev: &NSEvent) {
            // AppKit may suppress a Command chord's keyUp. End the chord even if
            // this shortcut released input; late repeats must stay local.
            let key = ev.keyCode();
            let down = modifier_bit(key).map(|bit| (ev.modifierFlags().0 as u64) & bit != 0);
            if down == Some(false) {
                ROUTER.with_borrow_mut(KeyRouter::reset_shortcuts);
            }
            if INPUT_RELEASED.load(Ordering::Acquire) { return; }
            let Some(scan) = key_scan(key) else { return };
            if key == 0x39 {
                if window::lock_keys_enabled() {
                    let caps = ev.modifierFlags().contains(NSEventModifierFlags::CapsLock);
                    window::sync_lock_keys_mask(caps);
                } else {
                    // Caps Lock: one event per toggle.
                    window::send_input(Msg::Key { scan, down: true });
                    window::send_input(Msg::Key { scan, down: false });
                }
            } else if let Some(down) = down {
                window::send_input(Msg::Key { scan, down });
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, ev: &NSEvent) {
            self.pointer(ev);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, ev: &NSEvent) {
            self.pointer(ev);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, ev: &NSEvent) {
            self.pointer(ev);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, ev: &NSEvent) {
            self.pointer(ev);
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, ev: &NSEvent) {
            self.button(ev, 0, true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, ev: &NSEvent) {
            self.button(ev, 0, false);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, ev: &NSEvent) {
            self.button(ev, 1, true);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, ev: &NSEvent) {
            self.button(ev, 1, false);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, ev: &NSEvent) {
            let b = match ev.buttonNumber() {
                2 => 2,
                3 => 3,
                4 => 4,
                _ => return,
            };
            self.button(ev, b, true);
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, ev: &NSEvent) {
            let b = match ev.buttonNumber() {
                2 => 2,
                3 => 3,
                4 => 4,
                _ => return,
            };
            self.button(ev, b, false);
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll_wheel(&self, ev: &NSEvent) {
            if INPUT_RELEASED.load(Ordering::Acquire) { return; }
            // Windows units: 120 a notch (3 lines); content follows the
            // fingers as the Mac's own scrolling does.
            let k = if ev.hasPreciseScrollingDeltas() { 2.5 } else { 40.0 };
            let mut acc = SCROLL.lock().unwrap();
            acc.0 += ev.scrollingDeltaY() * k;
            acc.1 += -ev.scrollingDeltaX() * k;
            let (v, h) = (acc.0.trunc(), acc.1.trunc());
            acc.0 -= v;
            acc.1 -= h;
            drop(acc);
            if v != 0.0 {
                window::send_input(Msg::Wheel { delta: v.clamp(-32000.0, 32000.0) as i16, horizontal: false });
            }
            if h != 0.0 {
                window::send_input(Msg::Wheel { delta: h.clamp(-32000.0, 32000.0) as i16, horizontal: true });
            }
        }

        #[unsafe(method(resetCursorRects))]
        fn reset_cursor_rects(&self) {
            let cursor = UI.with(|cell| match cell.try_borrow() {
                Ok(ui) => ui.as_ref().and_then(|u| u.cursor.clone()),
                Err(_) => {
                    cursor_changed();
                    None
                }
            });
            if let Some(c) = cursor {
                self.addCursorRect_cursor(picture_rect(self.bounds().size), &c);
            }
        }
    }
);

impl PictureView {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }

    fn key(&self, ev: &NSEvent, down: bool) {
        let key = ev.keyCode();
        if key == 0x35 && window::game_mouse::active() {
            let mut hold = ESC_HOLD_STATE.get();
            let fired = hold.on_esc(down, Instant::now());
            ESC_HOLD_STATE.set(hold);
            if fired {
                leave_game_mouse(true);
            }
        }
        let Some(scan) = key_scan(key) else { return };
        let vk = u32::from(crate::hotkeys::mac::vk(key).unwrap_or(0));
        let mods = local_mods(ev);
        let repeat = down && ev.isARepeat();
        let (release, route) = ROUTER.with_borrow_mut(|r| {
            if down {
                r.appkit_down(vk, scan, repeat, mods, HOTKEYS.get())
            } else {
                (None, r.route(vk, scan, false, mods, HOTKEYS.get()))
            }
        });
        if let Some(scan) = release && !INPUT_RELEASED.load(Ordering::Acquire) {
            window::send_input(Msg::Key { scan, down: false });
        }
        match route {
            Route::Shortcut(action) => run_shortcut(action),
            Route::Monitor(m) if !window::is_closed() => {
                release_all();
                window::pick_monitor(m);
            }
            Route::Remote { scan, down } if !INPUT_RELEASED.load(Ordering::Acquire) => {
                window::send_input(Msg::Key { scan, down });
            }
            _ => {}
        }
    }

    fn pointer(&self, ev: &NSEvent) {
        if INPUT_RELEASED.load(Ordering::Acquire) { return; }
        if window::game_mouse::active() {
            let dx = ev.deltaX().round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
            let dy = ev.deltaY().round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
            if dx != 0 || dy != 0 {
                window::send_input(Msg::MouseDelta { dx, dy });
            }
            return;
        }
        let p = self.convertPoint_fromView(ev.locationInWindow(), None);
        let (x, y) = to_stream(self.bounds().size, p);
        window::send_input(Msg::MouseMove { x, y });
    }

    fn button(&self, ev: &NSEvent, button: u8, down: bool) {
        if INPUT_RELEASED.load(Ordering::Acquire) {
            if down && button == 0 && !TRANSITION.load(Ordering::Acquire) {
                let p = self.convertPoint_fromView(ev.locationInWindow(), None);
                if !resume_hit(self.bounds().size, committed_size(), p) { return; }
                reset_keys();
                RESUME_CLICK.set(Some(button));
                set_released(false);
            }
            return;
        }
        if RESUME_CLICK.get() == Some(button) {
            RESUME_CLICK.set(None);
            if !down { return; }
        }
        if !window::game_mouse::active() {
            self.pointer(ev);
        }
        window::send_input(Msg::MouseButton { button, down });
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Panel {
    Status,
    Displays,
    Picture,
    Sound,
    Pull,
}

impl Panel {
    fn title(self) -> &'static str {
        match self {
            Self::Status => tr("连接信息", "Connection Info"),
            Self::Displays => tr("显示器", "Displays"),
            Self::Picture => tr("画面", "Picture"),
            Self::Sound => tr("声音", "Sound"),
            Self::Pull => tr("拉窗口到当前屏", "Move Window to This Display"),
        }
    }
}

// Commands retain typed, immutable row values instead of indexing a stale snapshot.
define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcSessionMenuCommand"]
    #[ivars = Action]
    struct Command;
    unsafe impl NSObjectProtocol for Command {}
);

struct SliderRowState {
    kind: SliderKind,
    slider: RefCell<Option<Retained<NSSlider>>>,
    button: RefCell<Option<Retained<NSButton>>>,
    pct: RefCell<Option<Retained<NSTextField>>>,
}

define_class!(
    // SAFETY: NSView subclass on main thread; no Drop.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcSliderRowView"]
    #[ivars = SliderRowState]
    struct SliderRow;

    unsafe impl NSObjectProtocol for SliderRow {}

    impl SliderRow {
        #[unsafe(method(sliderChanged:))]
        fn slider_changed(&self, sender: &NSSlider) {
            let val = sender.doubleValue().round().clamp(0.0, 100.0) as u8;
            self.sync_ui(val, val == 0, false);
            let commit = NSApplication::sharedApplication(self.mtm())
                .currentEvent()
                .is_none_or(|ev| ev.r#type() == NSEventType::LeftMouseUp);
            match self.ivars().kind {
                SliderKind::Viewer => {
                    crate::audio::config::set_volume_live(val);
                    if commit {
                        crate::audio::config::commit_volume();
                    }
                }
                SliderKind::Host => {
                    if window::input() {
                        crate::audio::config::set_host_volume_live(val);
                        if commit {
                            crate::audio::config::commit_host_volume();
                        }
                    }
                }
            }
        }

        #[unsafe(method(muteClicked:))]
        fn mute_clicked(&self, _sender: &NSButton) {
            let (vol, muted) = match self.ivars().kind {
                SliderKind::Viewer => {
                    crate::audio::config::toggle_enabled();
                    let vol = crate::audio::config::display_volume();
                    (vol, !crate::audio::config::viewer_enabled() || vol == 0)
                }
                SliderKind::Host => {
                    if !window::input() {
                        return;
                    }
                    crate::audio::config::toggle_host_mute();
                    let vol = crate::audio::config::display_host_volume();
                    (vol, crate::audio::config::host_muted() || vol == 0)
                }
            };
            self.sync_ui(vol, muted, true);
        }
    }
);

fn sf_symbol(name: &str, desc: Option<&str>) -> Option<Retained<NSImage>> {
    let d = desc.map(NSString::from_str);
    NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), d.as_deref())
}

impl SliderRow {
    fn sync_ui(&self, vol: u8, muted: bool, update_slider: bool) {
        if update_slider
            && let Some(slider) = self.ivars().slider.borrow().as_ref()
        {
            slider.setDoubleValue(f64::from(vol));
        }
        if let Some(pct) = self.ivars().pct.borrow().as_ref() {
            pct.setStringValue(&NSString::from_str(&format!("{vol}%")));
        }
        if let Some(btn) = self.ivars().button.borrow().as_ref()
            && let Some(img) = sf_symbol(if muted { "speaker.slash" } else { "speaker.wave.2" }, None)
        {
            btn.setImage(Some(&img));
        }
    }

    fn new(
        mtm: MainThreadMarker,
        title: &str,
        kind: SliderKind,
        value: u8,
        enabled: bool,
        muted: bool,
    ) -> Retained<Self> {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(248.0, 48.0));
        let this = Self::alloc(mtm).set_ivars(SliderRowState {
            kind,
            slider: RefCell::new(None),
            button: RefCell::new(None),
            pct: RefCell::new(None),
        });
        let row: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };

        let btn = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str(title),
                Some(&*row),
                Some(sel!(muteClicked:)),
                mtm,
            )
        };
        btn.setFrame(NSRect::new(NSPoint::new(14.0, 24.0), NSSize::new(174.0, 20.0)));
        btn.setBordered(false);
        btn.setAlignment(NSTextAlignment::Left);
        btn.setImagePosition(NSCellImagePosition::ImageLeading);
        btn.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        btn.setEnabled(enabled);
        if let Some(img) = sf_symbol(if muted { "speaker.slash" } else { "speaker.wave.2" }, Some(title)) {
            btn.setImage(Some(&img));
        }
        row.addSubview(&btn);

        let pct = NSTextField::labelWithString(&NSString::from_str(&format!("{value}%")), mtm);
        pct.setFrame(NSRect::new(NSPoint::new(192.0, 24.0), NSSize::new(42.0, 18.0)));
        pct.setAlignment(NSTextAlignment::Right);
        pct.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        pct.setTextColor(Some(&NSColor::secondaryLabelColor()));
        row.addSubview(&pct);

        let slider = unsafe {
            NSSlider::sliderWithValue_minValue_maxValue_target_action(
                f64::from(value),
                0.0,
                100.0,
                Some(&*row),
                Some(sel!(sliderChanged:)),
                mtm,
            )
        };
        slider.setFrame(NSRect::new(NSPoint::new(14.0, 4.0), NSSize::new(220.0, 20.0)));
        slider.setContinuous(true);
        slider.setEnabled(enabled);
        row.addSubview(&slider);

        row.ivars().button.replace(Some(btn));
        row.ivars().pct.replace(Some(pct));
        row.ivars().slider.replace(Some(slider));
        row
    }
}

define_class!(
    // SAFETY: NSButton subclass on main thread; no Drop.
    #[unsafe(super(NSButton))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcSoundToolbarButton"]
    #[ivars = Retained<NSMenu>]
    struct SoundButton;

    unsafe impl NSObjectProtocol for SoundButton {}

    impl SoundButton {
        #[unsafe(method(openSoundMenu:))]
        fn open_sound_menu(&self, _sender: Option<&AnyObject>) {
            let pt = NSPoint::new(0.0, self.bounds().size.height);
            self.ivars().popUpMenuPositioningItem_atLocation_inView(None, pt, Some(self));
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, _ev: &NSEvent) {
            crate::audio::config::toggle_enabled();
        }
    }
);

impl SoundButton {
    fn new(mtm: MainThreadMarker, menu: Retained<NSMenu>) -> Retained<Self> {
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(36.0, 24.0));
        let this = Self::alloc(mtm).set_ivars(menu);
        let btn: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        #[allow(deprecated)]
        btn.setBezelStyle(NSBezelStyle::TexturedRounded);
        btn.setImagePosition(NSCellImagePosition::ImageOnly);
        unsafe {
            btn.setTarget(Some(&*btn));
            btn.setAction(Some(sel!(openSoundMenu:)));
        }
        btn
    }
}

#[derive(Default)]
struct TargetState {
    sessions: RefCell<Vec<HostMenus>>,
    badge: RefCell<Option<Retained<NSToolbarItem>>>,
    sound_item: RefCell<Option<Retained<NSToolbarItem>>>,
    sound_button: RefCell<Option<Retained<SoundButton>>>,
    watching: Cell<bool>,
    window_baseline: Cell<Option<u64>>,
    guide: Cell<Option<Retained<NSWindow>>>,
}

fn privacy_status() -> session_menu::PrivacyStatus {
    session_menu::privacy_status(session_menu::PrivacyState {
        input: window::input(),
        allowed: window::privacy_allowed(),
        pending: window::pending_privacy(),
        on: window::privacy_screen(),
        mac: crate::quality::host_mac(),
        driver: window::vdriver_status().0,
    })
}

fn privacy_mode() -> session_menu::PrivacyModeMenu {
    session_menu::privacy_mode(session_menu::PrivacyModeState {
        mac: crate::quality::host_mac(),
        input: window::input(),
        allowed: window::privacy_allowed(),
        pending: window::pending_privacy().is_some(),
        on: window::privacy_screen(),
        physical: window::privacy_physical(),
        overlay_pref: crate::quality::current().privacy_overlay(),
    })
}

/// Tags of the rows under "Privacy Screen" in a session menu (found again by
/// tag, also in a copy AppKit makes of a toolbar menu).
const PRIVACY_NOTE_TAG: isize = 0x5243_0100;
const PRIVACY_INSTALL_TAG: isize = 0x5243_0101;
const PRIVACY_MODE_SEP_TAG: isize = 0x5243_0102;
const PRIVACY_MODE_HEADER_TAG: isize = 0x5243_0103;
const PRIVACY_MODE_OVERLAY_TAG: isize = 0x5243_0104;
const PRIVACY_MODE_PHYSICAL_TAG: isize = 0x5243_0105;
const UNLOCK_NOW_TAG: isize = 0x5243_0106;
/// The "Privacy Screen" item's tag: what clicking it asks for, as shown when the
/// menu opened (the state may change before the click).
const PRIVACY_TURN_ON: isize = 1;
const PRIVACY_TURN_OFF: isize = 2;

fn update_privacy_rows(menu: &NSMenu) {
    let status = privacy_status();
    if let Some(note) = menu.itemWithTag(PRIVACY_NOTE_TAG) {
        note.setTitle(&NSString::from_str(status.note));
    }
    if let Some(install) = menu.itemWithTag(PRIVACY_INSTALL_TAG) {
        if let Some(title) = status.install {
            install.setTitle(&NSString::from_str(title));
        }
        install.setHidden(status.install.is_none());
    }
    let mode = privacy_mode();
    if let Some(sep) = menu.itemWithTag(PRIVACY_MODE_SEP_TAG) {
        sep.setHidden(!mode.visible);
    }
    if let Some(header) = menu.itemWithTag(PRIVACY_MODE_HEADER_TAG) {
        header.setTitle(&NSString::from_str(&mode.header));
        header.setHidden(!mode.visible);
    }
    if let Some(unlock) = menu.itemWithTag(UNLOCK_NOW_TAG) {
        unlock.setHidden(!(window::input() && window::remote_can_unlock()));
    }
}

/// Asks a Windows host to install its virtual display driver (as the Windows
/// viewer's "Install driver" button does).
fn install_driver() {
    if window::is_closed()
        || crate::quality::host_mac()
        || !window::input()
        || matches!(window::vdriver_status().0, crate::proto::VDRIVER_INSTALLED | crate::proto::VDRIVER_INSTALLING)
    {
        return;
    }
    window::clear_vdisplay_error();
    window::send_ctrl(Msg::VirtualDisplayDriverInstall);
}

// Preserve identity across language changes and AppKit's toolbar overflow copies:
// a private disabled, hidden item carries the stable tag along with the copied rows.
fn panel_tag(panel: Panel) -> isize {
    0x5243_0000 + panel as isize
}

fn panel_kind(menu: &NSMenu) -> Option<Panel> {
    [Panel::Status, Panel::Displays, Panel::Picture, Panel::Sound, Panel::Pull]
        .into_iter()
        .find(|panel| menu.itemWithTag(panel_tag(*panel)).is_some())
}

fn add_panel_tag(mtm: MainThreadMarker, menu: &NSMenu, kind: Panel) {
    let marker = item(mtm, "", None, "", None);
    marker.setTag(panel_tag(kind));
    marker.setEnabled(false);
    marker.setHidden(true);
    menu.addItem(&marker);
}

fn dynamic_menu(mtm: MainThreadMarker, target: &Target, kind: Panel) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(kind.title()));
    menu.setAutoenablesItems(false);
    add_panel_tag(mtm, &menu, kind);
    menu.setDelegate(Some(ProtocolObject::from_ref(target)));
    // AppKit treats an entirely empty submenu as disabled before asking its delegate.
    let placeholder = item(mtm, kind.title(), None, "", None);
    placeholder.setEnabled(false);
    menu.addItem(&placeholder);
    menu
}

fn add_rows(mtm: MainThreadMarker, dst: &NSMenu, target: &Target, rows: Vec<Row>) {
    for row in rows {
        match row {
            Row::Note(text) => {
                let it = item(mtm, &text, None, "", None);
                it.setEnabled(false);
                dst.addItem(&it);
            }
            Row::Option { title, action, checked, enabled } => {
                let this = Command::alloc(mtm).set_ivars(action);
                let command: Retained<Command> = unsafe { msg_send![super(this), init] };
                let it = item(mtm, &title, Some(sel!(applySessionChoice:)), "", Some(target));
                // SAFETY: Command is an NSObject, retained by this item for its lifetime.
                unsafe { it.setRepresentedObject(Some(&command)) };
                it.setState(if checked { NSControlStateValueOn } else { NSControlStateValueOff });
                it.setEnabled(enabled);
                dst.addItem(&it);
            }
            Row::Slider { title, kind, value, enabled, muted } => {
                let it = item(mtm, &title, None, "", None);
                let view = SliderRow::new(mtm, &title, kind, value, enabled, muted);
                it.setView(Some(&view));
                dst.addItem(&it);
            }
            Row::Group(title, children) => {
                let submenu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(&title));
                submenu.setAutoenablesItems(false);
                add_rows(mtm, &submenu, target, children);
                let it = item(mtm, &title, None, "", None);
                it.setSubmenu(Some(&submenu));
                dst.addItem(&it);
            }
            Row::Pull => {
                let it = item(mtm, Panel::Pull.title(), None, "", None);
                it.setSubmenu(Some(&dynamic_menu(mtm, target, Panel::Pull)));
                dst.addItem(&it);
            }
        }
    }
}

fn panel_rows(kind: Panel, window_baseline: Option<u64>) -> Vec<Row> {
    use crate::{audio::config as audio, quality};
    match kind {
        Panel::Picture => {
            let stream = quality::streaming();
            let sharp = stream.as_ref().is_some_and(|(_, s)| s.can444);
            let footer = stream.map_or_else(
                || tr("等对方发来画面…", "Waiting for remote display…").into(),
                |((w, h), s)| {
                    format!(
                        "{} {w}×{h} · {} fps · {} {:.1} Mbps{}",
                        tr("现在", "Now"),
                        s.fps,
                        tr("最高", "max"),
                        s.max_kbps as f64 / 1000.,
                        if s.yuv444 { tr(" · 文字清晰", " · Sharp text") } else { "" },
                    )
                },
            );
            session_menu::picture(quality::choice(), sharp, quality::line_offered(), footer)
        }
        Panel::Sound => {
            let c = audio::choice();
            let footer = if !c.enabled {
                tr("未传回本机", "Remote audio off").into()
            } else {
                format!(
                    "{} · {} · {:.1} kHz",
                    if c.lossless { "PCM" } else { "Opus" },
                    if c.channels == 1 { tr("单声道", "Mono") } else { tr("立体声", "Stereo") },
                    audio::active_rate_hz() as f64 / 1000.,
                )
            };
            let host_muted = audio::host_muted();
            let footer = if host_muted {
                format!("{footer} · {}", tr("对方已静音", "Host muted"))
            } else {
                footer
            };
            session_menu::sound(
                c,
                audio::display_volume(),
                audio::display_host_volume(),
                host_muted,
                window::input(),
                footer,
            )
        }
        Panel::Status => {
            let i = crate::toolbar::info();
            let title = if i.badge.is_empty() { tr("连接信息", "Connection Info").into() } else { i.badge };
            let mut rows = vec![Row::Note(title)];
            rows.extend(i.rows.into_iter().map(|(k, v)| Row::Note(format!("{k}   {v}"))));
            if let Some((_, feedback)) = window::unlock_feedback() {
                rows.push(Row::Note(feedback));
            }
            if let Some(why) = i.closed {
                rows.push(Row::Note(why));
            }
            rows
        }
        Panel::Pull => {
            let (idx, list) = window::monitors_list();
            let Some((revision, windows)) = window_baseline.and_then(window::remote_windows_since) else {
                return vec![Row::Note(tr("正在获取窗口…", "Loading windows…").into())];
            };
            let mut rows = if window::input() {
                session_menu::pull(idx, &list, &windows, revision)
            } else {
                vec![]
            };
            if rows.is_empty() {
                rows.push(Row::Note(tr("暂无可移动的窗口", "No Windows Available").into()));
            }
            rows
        }
        Panel::Displays => {
            let (current, list) = window::monitors_list();
            let pref = quality::current_device_id().map(|d| quality::vdisp_pref(&d)).unwrap_or_default();
            let scale = list.get(current).map_or(0, |m| window::active_monitor_dpi(&m.id, &pref));
            let (driver, driver_error) = window::vdriver_status();
            let mut rows: Vec<Row> = Vec::new();
            if let Some(err) = window::vdisplay_error() {
                rows.push(Row::Note(err));
                rows.push(Row::Option {
                    title: tr("忽略错误提示", "Dismiss Error").into(),
                    action: Action::DismissVdisplayError,
                    checked: false,
                    enabled: true,
                });
            }
            if let Some(err) = window::privacy_error() {
                rows.push(Row::Note(err));
                rows.push(Row::Option {
                    title: tr("忽略隐私屏提示", "Dismiss Privacy Notice").into(),
                    action: Action::DismissPrivacyError,
                    checked: false,
                    enabled: true,
                });
            }
            if !driver_error.is_empty() {
                rows.push(Row::Note(driver_error));
            }
            let mut opening = window::opening_ids();
            for id in crate::view::pending_popouts() {
                if !opening.contains(&id) {
                    opening.push(id);
                }
            }
            let failed = window::failed_ids();
            rows.extend(session_menu::displays(&session_menu::DisplayState {
                mac: quality::host_mac(),
                input: window::input(),
                current,
                list: &list,
                scale,
                remember: pref.remember_monitor_dpi,
                vdisp_mem_supported: window::vdisplay_memory_supported(),
                remember_vdisplays: pref.remember_vdisplays,
                remembered_vdisplay_count: pref.remembered_vdisplays.len(),
                privacy: window::privacy_screen() || window::pending_privacy().is_some(),
                privacy_physical: window::privacy_physical() || window::pending_privacy() == Some(true),
                can_switch: window::other_displays_selectable(&list),
                closing: &window::closing_displays(),
                driver,
                follow: quality::follow_vdisplay_spec(),
                detached: window::detached(),
                can_popout: crate::view::can_detach_display() && window::pending_privacy() != Some(false),
                opening: &opening,
                failed: &failed,
            }));
            rows
        }
    }
}

fn choose_session(action: &Action, window_baseline: Option<u64>) {
    use crate::{audio::config as audio, quality};
    use Action::*;
    if window::is_closed() {
        return;
    }
    match action {
        Res(r) => quality::choose(|c| c.res = *r),
        Fps(f) => quality::choose(|c| c.fps = *f),
        Rate(v) => quality::choose(|c| c.mbps = *v),
        Sharp(on) if quality::streaming().is_some_and(|(_, s)| s.can444) => quality::choose(|c| c.sharp = *on),
        Relay(on) if quality::line_offered() => quality::choose(|c| c.relay_only = *on),
        Sound(on) => audio::choose(|c| c.enabled = *on),
        Lossless(on) => audio::choose(|c| c.lossless = *on),
        Channels(n) => audio::choose(|c| c.channels = *n),
        Display(idx, id) => {
            let (_, ms) = window::monitors_list();
            // Legacy peers may omit IDs. In that case require the original row to still lack an ID.
            let i = if id.is_empty() {
                ms.get(*idx).filter(|m| m.id.is_empty()).map(|_| *idx)
            } else {
                ms.iter().position(|m| m.id == *id)
            };
            if let Some(i) = i {
                window::select_monitor_index(i);
            }
        }
        PopOut(id, label) => crate::view::detach_display(id.clone(), label.clone(), false),
        Dpi(id, d) if window::input() => window::set_monitor_dpi(id.clone(), *d),
        RememberDpi if window::input() => {
            window::toggle_remember_monitor_dpi();
        }
        RememberVdisplays if window::input() => {
            window::toggle_remember_vdisplays();
        }
        DismissVdisplayError => window::clear_vdisplay_error(),
        DismissPrivacyError => window::clear_privacy_error(),
        Move(hwnd, to, shown_revision) if window::input() => {
            let Some((revision, windows)) = window_baseline.and_then(window::remote_windows_since) else {
                return;
            };
            let (i, ms) = window::monitors_list();
            if revision == *shown_revision && ms.get(i).is_some_and(|m| m.id == *to)
                && windows.iter()
                    .any(|w| w.hwnd == *hwnd && usize::from(w.monitor) != i && usize::from(w.monitor) < ms.len())
            {
                window::move_window_to_monitor(*hwnd, i);
            }
        }
        Create(s, follow)
            if window::input()
                && window::vdriver_status().0 == crate::proto::VDRIVER_INSTALLED =>
        {
            let (_, monitors) = window::monitors_list();
            if monitors.iter().filter(|m| m.is_virtual).count() >= session_menu::HOST_VDISPLAY_LIMIT {
                return;
            }
            let s = if *follow { quality::follow_vdisplay_spec() } else { *s };
            if crate::vdisplay::validate_spec(s.width, s.height, s.hz).is_err() {
                return;
            }
            let auto = window::no_display();
            window::clear_vdisplay_error();
            if window::try_send_ctrl(Msg::VirtualDisplayCreate {
                width: s.width,
                height: s.height,
                hz: s.hz,
                dpi_percent: s.dpi_percent,
                auto,
            }) {
                if let Some(dev) = quality::current_device_id() {
                    quality::save_vdisp_pref(&dev, |p| {
                        p.auto_mode = *follow;
                        if auto {
                            p.has_auto = true
                        }
                        if !*follow {
                            p.custom_w = s.width;
                            p.custom_h = s.height;
                            p.custom_hz = s.hz;
                        }
                    });
                }
            } else {
                window::set_vdisplay_error(tr("未发送创建请求：连接已断开", "Disconnected; display creation was not sent").into());
            }
        }
        CustomVdisplay
            if window::input()
                && window::vdriver_status().0 == crate::proto::VDRIVER_INSTALLED =>
        {
            show_custom_vdisplay_dialog();
        }
        Close(id) => window::request_close_virtual(id),
        InstallDriver => install_driver(),
        _ => {}
    }
}

fn show_custom_vdisplay_dialog() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let owner = UI.with(|cell| {
        cell.try_borrow().ok().and_then(|ui| ui.as_ref().map(|ui| (ui.window.clone(), ui.target.clone())))
    });
    let Some((win, target)) = owner else { return };
    if window::is_closed() || win.attachedSheet().is_some() {
        return;
    }
    let pref = crate::quality::current_device_id()
        .map(|d| crate::quality::vdisp_pref(&d))
        .unwrap_or_default();
    let def_w = if pref.custom_w > 0 { pref.custom_w } else { 1920 };
    let def_h = if pref.custom_h > 0 { pref.custom_h } else { 1080 };
    let def_hz = if pref.custom_hz > 0 { pref.custom_hz } else { 60 };

    let accessory = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(260.0, 96.0)),
    );
    let make_row = |y: f64, label_text: &str, val: u16| -> Retained<NSTextField> {
        let lbl = NSTextField::labelWithString(&NSString::from_str(label_text), mtm);
        lbl.setFrame(NSRect::new(NSPoint::new(0.0, y + 2.0), NSSize::new(112.0, 20.0)));
        lbl.setAlignment(NSTextAlignment::Right);
        accessory.addSubview(&lbl);
        let field = NSTextField::initWithFrame(
            NSTextField::alloc(mtm),
            NSRect::new(NSPoint::new(120.0, y), NSSize::new(128.0, 24.0)),
        );
        field.setStringValue(&NSString::from_str(&val.to_string()));
        accessory.addSubview(&field);
        field
    };
    let w_field = make_row(66.0, tr("宽度（像素）", "Width (px)"), def_w);
    let h_field = make_row(34.0, tr("高度（像素）", "Height (px)"), def_h);
    let hz_field = make_row(2.0, tr("刷新率（Hz）", "Refresh Rate (Hz)"), def_hz);

    let alert = NSAlert::new(mtm);
    alert.setMessageText(&NSString::from_str(tr("自定义虚拟显示器", "Custom Virtual Display")));
    alert.setInformativeText(&NSString::from_str(tr(
        "输入分辨率与刷新率后点击创建。",
        "Enter resolution and refresh rate, then click Create.",
    )));
    alert.setAccessoryView(Some(&accessory));
    alert.addButtonWithTitle(&NSString::from_str(tr("创建", "Create")));
    alert.addButtonWithTitle(&NSString::from_str(tr("取消", "Cancel")));
    target.ivars().guide.set(Some(alert.window()));
    let block = block2::RcBlock::new(move |resp: NSModalResponse| {
        if resp != NSAlertFirstButtonReturn {
            return;
        }
        let parse = |f: &NSTextField| f.stringValue().to_string().trim().parse::<u16>().ok();
        let Some((w, h, hz)) = parse(&w_field).zip(parse(&h_field)).zip(parse(&hz_field)).map(|((w, h), hz)| (w, h, hz)) else {
            window::set_vdisplay_error(tr("请输入有效的宽度、高度和刷新率", "Enter valid width, height, and refresh rate").into());
            refresh_chrome();
            return;
        };
        match crate::vdisplay::validate_spec(w, h, hz) {
            Ok((w, h, hz)) => {
                let dpi_percent = crate::quality::follow_vdisplay_spec().dpi_percent;
                choose_session(
                    &Action::Create(crate::proto::VdisplaySpec { width: w, height: h, hz, dpi_percent }, false),
                    None,
                );
            }
            Err(e) => {
                window::set_vdisplay_error(e.to_string());
                refresh_chrome();
            }
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&win, Some(&*block));
    wake_ui();
}

const TOOL_IDS: [&str; 7] = ["rc.status", "rc.displays", "rc.picture", "rc.sound", "rc.session", "rc.full", "rc.leave"];

fn toolbar_ids() -> Retained<NSArray<NSToolbarItemIdentifier>> {
    let detached = window::detached();
    let mut ids: Vec<_> = TOOL_IDS
        .iter()
        .filter(|id| !detached || !matches!(**id, "rc.displays" | "rc.sound"))
        .map(|id| NSString::from_str(id))
        .collect();
    if let Some(pos) = ids.iter().position(|id| id.to_string() == "rc.full") {
        ids.insert(pos, NSString::from_str(&unsafe { NSToolbarFlexibleSpaceItemIdentifier }.to_string()));
    }
    NSArray::from_retained_slice(&ids)
}

fn set_badge_text(item: &NSToolbarItem, label: &NSString) {
    item.setLabel(label);
    // Some toolbar presentations display the control title rather than its label.
    // Older systems can still display the label without this optional setter.
    if item.respondsToSelector(sel!(setTitle:)) {
        item.setTitle(label);
    }
}

fn toolbar_item(target: &Target, id: &NSToolbarItemIdentifier, insert: bool) -> Option<Retained<NSToolbarItem>> {
    let mtm = target.mtm();
    let key = id.to_string();
    let (title, symbol, kind) = match key.as_str() {
        "rc.status" => (Panel::Status.title(), "waveform.path.ecg", Some(Panel::Status)),
        "rc.displays" => (Panel::Displays.title(), "display", Some(Panel::Displays)),
        "rc.picture" => (Panel::Picture.title(), "slider.horizontal.3", Some(Panel::Picture)),
        "rc.sound" => (Panel::Sound.title(), "speaker.wave.2", Some(Panel::Sound)),
        "rc.session" => (tr("会话", "Session"), "ellipsis.circle", None),
        "rc.full" => (tr("全屏", "Full Screen"), "arrow.up.left.and.arrow.down.right", None),
        "rc.leave" => (tr("断开连接", "Disconnect"), "xmark.circle", None),
        _ => return None,
    };
    let it = if key == "rc.sound" {
        let menu = dynamic_menu(mtm, target, Panel::Sound);
        let btn = SoundButton::new(mtm, menu);
        let item = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), id);
        item.setView(Some(&btn));
        update_sound_chrome(&item, &btn);
        if insert {
            target.ivars().sound_item.replace(Some(item.clone()));
            target.ivars().sound_button.replace(Some(btn));
        }
        item
    } else if kind.is_some() || key == "rc.session" {
        let button = NSMenuToolbarItem::initWithItemIdentifier(NSMenuToolbarItem::alloc(mtm), id);
        let menu = if let Some(k) = kind {
            dynamic_menu(mtm, target, k)
        } else {
            session(mtm, target, false, insert)
        };
        button.setMenu(&menu);
        button.setShowsIndicator(true);
        Retained::into_super(button)
    } else {
        let button = NSToolbarItem::initWithItemIdentifier(NSToolbarItem::alloc(mtm), id);
        unsafe {
            button.setTarget(Some(target));
            button.setAction(Some(if key == "rc.full" { sel!(toggleFull:) } else { sel!(disconnect:) }));
        }
        button
    };
    if key != "rc.sound" {
        it.setLabel(&NSString::from_str(title));
        it.setPaletteLabel(&NSString::from_str(title));
        it.setToolTip(Some(&NSString::from_str(title)));
        if let Some(img) = sf_symbol(symbol, Some(title)) {
            it.setImage(Some(&img));
        }
    } else {
        it.setPaletteLabel(&NSString::from_str(title));
        it.setToolTip(Some(&NSString::from_str(tr(
            "声音（右键静音）",
            "Sound (right-click to mute)",
        ))));
    }
    if insert && key == "rc.status" {
        let badge = crate::toolbar::info().badge;
        if !badge.is_empty() {
            set_badge_text(&it, &NSString::from_str(&badge));
        }
        target.ivars().badge.replace(Some(it.clone()));
    }
    Some(it)
}

fn update_sound_chrome(item: &NSToolbarItem, btn: &SoundButton) {
    let local_muted = !crate::audio::config::viewer_enabled();
    let host_muted = crate::audio::config::host_muted();
    let (symbol, badge) = if local_muted {
        ("speaker.slash", None)
    } else if host_muted {
        ("speaker.slash.fill", Some(tr("对方静音", "Host muted")))
    } else {
        ("speaker.wave.2", None)
    };
    let label = badge.unwrap_or_else(|| Panel::Sound.title());
    item.setLabel(&NSString::from_str(label));
    if let Some(img) = sf_symbol(symbol, Some(label)) {
        btn.setImage(Some(&img));
    }
    if let Some(text) = badge {
        btn.setTitle(&NSString::from_str(text));
        btn.setImagePosition(NSCellImagePosition::ImageLeading);
    } else {
        btn.setTitle(&NSString::from_str(""));
        btn.setImagePosition(NSCellImagePosition::ImageOnly);
    }
    btn.sizeToFit();
}

// ---- window delegate and menu actions

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcSessionTarget"]
    #[ivars = TargetState]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSMenuDelegate for Target {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            if let Some(kind) = panel_kind(menu) {
                menu.removeAllItems();
                add_panel_tag(self.mtm(), menu, kind);
                add_rows(self.mtm(), menu, self, panel_rows(kind, self.ivars().window_baseline.get()));
            } else {
                // A session menu (menubar or toolbar): its privacy rows.
                update_privacy_rows(menu);
            }
        }

        #[unsafe(method(menuWillOpen:))]
        fn menu_will_open(&self, menu: &NSMenu) {
            if panel_kind(menu) == Some(Panel::Displays)
                && window::input()
                && window::monitors().1 > 1
                && !self.ivars().watching.replace(true)
            {
                self.ivars().window_baseline.set(Some(window::remote_windows_revision()));
                window::request_remote_windows(true);
            }
        }

        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, menu: &NSMenu) {
            if panel_kind(menu) == Some(Panel::Displays) && self.ivars().watching.replace(false) {
                window::request_remote_windows(false);
            }
        }
    }

    unsafe impl NSToolbarDelegate for Target {
        #[unsafe(method_id(toolbarDefaultItemIdentifiers:))]
        fn default_ids(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            toolbar_ids()
        }

        #[unsafe(method_id(toolbarAllowedItemIdentifiers:))]
        fn allowed_ids(&self, _toolbar: &NSToolbar) -> Retained<NSArray<NSToolbarItemIdentifier>> {
            toolbar_ids()
        }

        #[unsafe(method_id(toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:))]
        fn item_for_id(
            &self,
            _bar: &NSToolbar,
            id: &NSToolbarItemIdentifier,
            insert: bool,
        ) -> Option<Retained<NSToolbarItem>> {
            toolbar_item(self, id, insert)
        }
    }

    unsafe impl NSMenuItemValidation for Target {
        /// The switches show what they are now each time the menu opens.
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let on = |b: bool| if b { NSControlStateValueOn } else { NSControlStateValueOff };
            let action = item.action();
            if action == Some(sel!(togglePrivacy:)) {
                let status = privacy_status();
                item.setTitle(&NSString::from_str(status.title));
                item.setState(on(window::privacy_screen()));
                item.setTag(if window::privacy_screen() { PRIVACY_TURN_OFF } else { PRIVACY_TURN_ON });
                status.enabled
            } else if action == Some(sel!(installDriver:)) {
                privacy_status().install.is_some()
            } else if action == Some(sel!(toggleAutoPrivacy:)) {
                let auto = crate::quality::current_device_id()
                    .is_some_and(|dev| crate::quality::vdisp_pref(&dev).auto_privacy);
                item.setState(on(auto));
                window::input() && window::privacy_allowed()
            } else if action == Some(sel!(toggleLockOnDisconnect:)) {
                item.setState(on(crate::quality::lock_on_disconnect()));
                window::input() && window::privacy_allowed() && !window::privacy_screen()
            } else if action == Some(sel!(selectPrivacyMode:)) {
                let mode = privacy_mode();
                let is_overlay = item.tag() == PRIVACY_MODE_OVERLAY_TAG;
                item.setHidden(!mode.visible);
                item.setState(on(if is_overlay { mode.overlay_selected } else { !mode.overlay_selected }));
                mode.enabled
            } else if action == Some(sel!(sendSas:)) {
                input_active()
            } else if action == Some(sel!(toggleGameMouse:)) {
                item.setState(on(window::game_mouse::active()));
                input_active() && !window::no_display()
            } else if action == Some(sel!(unlockNow:)) {
                input_active() && window::remote_can_unlock()
            } else if action == Some(sel!(sendShortcut:)) {
                input_active() && crate::quality::host_mac()
            } else if action == Some(sel!(toggleSharp:)) {
                item.setState(on(crate::quality::choice().sharp));
                crate::quality::streaming().is_some_and(|(_, s)| s.can444)
            } else if action == Some(sel!(toggleCmdAsCtrl:)) {
                item.setState(on(CMD_AS_CTRL.load(Ordering::Relaxed)));
                true
            } else {
                true
            }
        }
    }

    unsafe impl NSWindowDelegate for Target {
        #[unsafe(method(window:willUseFullScreenPresentationOptions:))]
        fn full_presentation(
            &self,
            _window: &NSWindow,
            options: NSApplicationPresentationOptions,
        ) -> NSApplicationPresentationOptions {
            let required = NSApplicationPresentationOptions::FullScreen
                | NSApplicationPresentationOptions::AutoHideMenuBar;
            if options.contains(required) {
                options | NSApplicationPresentationOptions::AutoHideToolbar
            } else {
                options
            }
        }

        #[unsafe(method(windowWillClose:))]
        fn window_will_close(&self, _n: &NSNotification) {
            if self.ivars().watching.replace(false) {
                window::request_remote_windows(false);
            }
            leave_game_mouse(false);
            release_all();
            reset_local_cursor();
            crate::audio::config::set_boss_muted(false);
            CLOSED.store(true, Ordering::SeqCst);
            if let Some(s) = window::STATE.get() {
                s.closed.store(true, Ordering::SeqCst);
            }
            wake_ui();
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn window_did_become_key(&self, _n: &NSNotification) {
            if let Some(s) = window::STATE.get() {
                s.focused.store(s.input && !INPUT_RELEASED.load(Ordering::Acquire), Ordering::Relaxed);
            }
            if input_active() {
                window::sync_lock_keys_mask(local_caps_lock());
                if GAME_MOUSE_REMOTE_WANT.get() && !GAME_MOUSE_AUTO_SUPPRESSED.get() && !window::game_mouse::active() {
                    enter_game_mouse(false);
                }
            }
            cursor_changed();
        }

        #[unsafe(method(windowDidResignKey:))]
        fn window_did_resign_key(&self, _n: &NSNotification) {
            // Keys held when the window loses the keyboard would stay down on the host.
            leave_game_mouse(false);
            release_all();
            RESUME_CLICK.set(None);
            reset_local_cursor();
            if let Some(s) = window::STATE.get() {
                s.focused.store(false, Ordering::Relaxed);
            }
        }

        #[unsafe(method(windowDidMiniaturize:))]
        fn window_did_miniaturize(&self, _n: &NSNotification) {
            leave_game_mouse(false);
            MINIATURIZED.store(true, Ordering::Release);
            reset_local_cursor();
        }

        #[unsafe(method(windowDidDeminiaturize:))]
        fn window_did_deminiaturize(&self, _n: &NSNotification) {
            RESET_GAP.store(true, Ordering::Release);
            MINIATURIZED.store(false, Ordering::Release);
            RESTORED.store(true, Ordering::Release);
            cursor_changed();
        }

        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn window_did_change_occlusion_state(&self, _n: &NSNotification) {
            // A hidden window may become visible without becoming key.
            wake_ui();
        }

        #[unsafe(method(windowDidEndSheet:))]
        fn window_did_end_sheet(&self, _n: &NSNotification) {
            self.ivars().guide.set(None);
            wake_ui();
        }

        #[unsafe(method(windowWillEnterFullScreen:))]
        fn window_will_enter_full_screen(&self, _n: &NSNotification) {
            TRANSITION.store(true, Ordering::Release);
            leave_game_mouse(false);
            release_all();
            reset_local_cursor();
        }

        #[unsafe(method(windowWillExitFullScreen:))]
        fn window_will_exit_full_screen(&self, _n: &NSNotification) {
            TRANSITION.store(true, Ordering::Release);
            leave_game_mouse(false);
            release_all();
            reset_local_cursor();
        }

        #[unsafe(method(windowDidFailToEnterFullScreen:))]
        fn failed_to_enter(&self, _win: &NSWindow) {
            TRANSITION.store(false, Ordering::Release);
            cursor_changed();
        }

        #[unsafe(method(windowDidFailToExitFullScreen:))]
        fn failed_to_exit(&self, _win: &NSWindow) {
            TRANSITION.store(false, Ordering::Release);
            cursor_changed();
        }

        #[unsafe(method(windowDidEnterFullScreen:))]
        fn window_did_enter_full_screen(&self, _n: &NSNotification) {
            FULLSCREEN.store(true, Ordering::SeqCst);
            TRANSITION.store(false, Ordering::Release);
            cursor_changed();
        }

        #[unsafe(method(windowDidExitFullScreen:))]
        fn window_did_exit_full_screen(&self, _n: &NSNotification) {
            // Finishing the transition resumes queued fullscreen and group work even without input.
            finish_fullscreen_exit(&FULLSCREEN, &TRANSITION, reset_and_mark_local_cursor, wake_ui);
        }

        #[unsafe(method(windowDidResize:))]
        fn window_did_resize(&self, n: &NSNotification) {
            // AppKit updates the cursor rectangles using the retained cursor during the drag.
            if n.object().and_then(|o| o.downcast::<NSWindow>().ok()).is_some_and(|w| w.inLiveResize()) {
                return;
            }
            cursor_changed();
        }

        #[unsafe(method(windowDidEndLiveResize:))]
        fn window_did_end_live_resize(&self, _n: &NSNotification) {
            // Rebuild at the final picture scale even if the last resize was delivered mid-drag.
            cursor_changed();
        }
    }

    impl Target {
        #[unsafe(method(applySessionChoice:))]
        fn apply_session_choice(&self, sender: &NSMenuItem) {
            if let Some(obj) = sender.representedObject()
                && let Some(cmd) = obj.downcast_ref::<Command>()
            {
                choose_session(cmd.ivars(), self.ivars().window_baseline.get());
            }
        }

        #[unsafe(method(shortcutGuide:))]
        fn shortcut_guide(&self, _sender: Option<&AnyObject>) {
            // Release the UI borrow before calling AppKit: presenting a sheet can re-enter the delegate.
            let owner = UI.with(|cell| {
                cell.try_borrow().ok().and_then(|ui| ui.as_ref().map(|ui| ui.window.clone()))
            });
            let Some(owner) = owner else { return };
            if window::is_closed() || owner.attachedSheet().is_some() {
                return;
            }
            let alert = NSAlert::new(self.mtm());
            alert.setMessageText(&NSString::from_str(tr("快捷键指南", "Keyboard Shortcuts")));
            let bindings = HOTKEYS.get();
            let mut shortcuts = String::new();
            for action in Shortcut::ALL {
                if !action.supported_on_current_platform() { continue; }
                let title = match action {
                    Shortcut::Boss => tr("隐藏 / 恢复本机窗口", "Hide / restore local windows"),
                    Shortcut::Fullscreen => tr("进入 / 退出全屏", "Toggle fullscreen"),
                    Shortcut::Release if window::input() => tr("释放键鼠，点击画面恢复", "Release input; click to resume"),
                    Shortcut::Sas if window::input() => if crate::quality::host_mac() {
                        tr("强制退出（⌥⌘Esc）", "Force Quit (⌥⌘Esc)")
                    } else {
                        tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del")
                    },
                    Shortcut::GameMouse if window::input() => tr("切换游戏鼠标", "Toggle game mouse"),
                    Shortcut::Quit => tr("断开连接", "Disconnect"),
                    _ => continue,
                };
                let key = bindings.get(action).map_or_else(|| tr("已禁用", "Disabled").to_owned(), |h| h.label());
                shortcuts.push_str(&format!("{title}   {key}\n"));
            }
            shortcuts.push_str(tr(
                "切换显示器   Ctrl+Option+Shift+← / → / 1–9\n菜单：⌃⌘F 全屏，⌃⌘W / ⌃⌘Q 断开",
                "Switch display   Ctrl+Option+Shift+← / → / 1–9\nMenu: ⌃⌘F full screen, ⌃⌘W / ⌃⌘Q disconnect",
            ));
            let keys = if crate::quality::host_mac() {
                tr("⌘、⌃、⌥ 原样发送到另一台 Mac。", "⌘, ⌃ and ⌥ retain their meanings on the remote Mac.")
            } else if CMD_AS_CTRL.load(Ordering::Relaxed) {
                tr(
                    "⌃⌘⌫ 发送 Ctrl+Alt+Del；⌘ → Ctrl，⌃ → Win，⌥ → Alt。",
                    "⌃⌘⌫ sends Ctrl+Alt+Del; ⌘ → Ctrl, ⌃ → Win, ⌥ → Alt.",
                )
            } else {
                tr(
                    "⌃⌘⌫ 发送 Ctrl+Alt+Del；⌘ → Win，⌃ → Ctrl，⌥ → Alt。",
                    "⌃⌘⌫ sends Ctrl+Alt+Del; ⌘ → Win, ⌃ → Ctrl, ⌥ → Alt.",
                )
            };
            alert.setInformativeText(&NSString::from_str(&format!("{shortcuts}\n\n{keys}")));
            alert.addButtonWithTitle(&NSString::from_str(tr("好", "OK")));
            self.ivars().guide.set(Some(alert.window()));
            alert.beginSheetModalForWindow_completionHandler(&owner, None);
            wake_ui();
        }

        #[unsafe(method(toggleFull:))]
        fn toggle_full(&self, _sender: Option<&AnyObject>) {
            toggle_fullscreen();
        }

        #[unsafe(method(sendSas:))]
        fn send_sas(&self, _sender: Option<&AnyObject>) {
            run_shortcut(Shortcut::Sas);
        }

        #[unsafe(method(toggleGameMouse:))]
        fn toggle_game_mouse(&self, _sender: Option<&AnyObject>) {
            run_shortcut(Shortcut::GameMouse);
        }

        #[unsafe(method(unlockNow:))]
        fn unlock_now(&self, _sender: Option<&AnyObject>) {
            if input_active() && window::remote_can_unlock() {
                let _ = window::request_manual_unlock();
            }
        }

        /// A Mac host's shortcut (`mac_keys::SHORTCUTS[tag]`).
        #[unsafe(method(sendShortcut:))]
        fn send_shortcut(&self, sender: Option<&NSMenuItem>) {
            if !input_active() || !crate::quality::host_mac() {
                return;
            }
            let Some(k) = sender.and_then(|it| crate::mac_keys::SHORTCUTS.get(it.tag().max(0) as usize)) else { return };
            release_all();
            for &scan in k.scans {
                window::send_input(Msg::Key { scan, down: true });
            }
            for &scan in k.scans.iter().rev() {
                window::send_input(Msg::Key { scan, down: false });
            }
        }

        #[unsafe(method(disconnect:))]
        fn disconnect(&self, _sender: Option<&AnyObject>) {
            window::disconnect();
        }

        #[unsafe(method(toggleSharp:))]
        fn toggle_sharp(&self, _sender: Option<&AnyObject>) {
            crate::quality::choose(|c| c.sharp = !c.sharp);
        }

        #[unsafe(method(togglePrivacy:))]
        fn toggle_privacy(&self, sender: Option<&NSMenuItem>) {
            let on = window::privacy_screen();
            // What the menu offered: if the host changed it meanwhile, do not
            // send the opposite of what was chosen.
            let want = match sender.map(|it| it.tag()) {
                Some(PRIVACY_TURN_ON) => true,
                Some(PRIVACY_TURN_OFF) => false,
                _ => !on,
            };
            if want != on && privacy_status().enabled {
                window::request_privacy_screen(want);
            }
        }

        #[unsafe(method(installDriver:))]
        fn install_driver_now(&self, _sender: Option<&AnyObject>) {
            install_driver();
        }

        /// A Terminal window with `remote-control shell` to the host (as the
        /// Windows viewer's "Open remote terminal"; the host decides whether to allow it).
        #[unsafe(method(openTerminal:))]
        fn open_terminal(&self, _sender: Option<&AnyObject>) {
            crate::term::open_for_session();
        }

        #[unsafe(method(toggleAutoPrivacy:))]
        fn toggle_auto_privacy(&self, _sender: Option<&AnyObject>) {
            if window::input() && window::privacy_allowed() {
                crate::quality::toggle_auto_privacy();
            }
        }

        #[unsafe(method(toggleLockOnDisconnect:))]
        fn toggle_lock_on_disconnect(&self, _sender: Option<&AnyObject>) {
            if window::input() && window::privacy_allowed() && !window::privacy_screen() {
                let on = crate::quality::toggle_lock_on_disconnect();
                window::send_ctrl(Msg::SetLockOnDisconnect { on });
            }
        }

        #[unsafe(method(selectPrivacyMode:))]
        fn select_privacy_mode(&self, sender: Option<&NSMenuItem>) {
            if !privacy_mode().enabled {
                return;
            }
            let overlay = match sender.map(|it| it.tag()) {
                Some(PRIVACY_MODE_OVERLAY_TAG) => true,
                Some(PRIVACY_MODE_PHYSICAL_TAG) => false,
                _ => return,
            };
            crate::quality::current().set_privacy_overlay(overlay);
        }

        #[unsafe(method(toggleCmdAsCtrl:))]
        fn toggle_cmd_as_ctrl(&self, sender: Option<&NSMenuItem>) {
            let on = !CMD_AS_CTRL.load(Ordering::Relaxed);
            if let Err(e) = set_cmd_as_ctrl(on) {
                log!("settings: {e:#}");
            } else if let Some(item) = sender {
                item.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
            }
        }

        #[unsafe(method(pickDisplay:))]
        fn pick_display(&self, sender: Option<&NSMenuItem>) {
            if let Some(item) = sender {
                window::select_monitor_index(item.tag().max(0) as usize);
            }
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(TargetState::default());
        unsafe { msg_send![super(this), init] }
    }
}

fn item(mtm: MainThreadMarker, title: &str, action: Option<Sel>, key: &str, target: Option<&Target>) -> Retained<NSMenuItem> {
    let it = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), action, &NSString::from_str(key))
    };
    if let Some(t) = target {
        unsafe { it.setTarget(Some(t)) };
    }
    it
}

fn build_menus(mtm: MainThreadMarker, app: &NSApplication, target: &Target) {
    let bar = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(""));
    let ctl_cmd = NSEventModifierFlags::Control | NSEventModifierFlags::Command;

    let app_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Remote Control"));
    app_menu.addItem(&item(mtm, tr("隐藏 Remote Control", "Hide Remote Control"), Some(sel!(hide:)), "h", None));
    let hide_others = item(mtm, tr("隐藏其他", "Hide Others"), Some(sel!(hideOtherApplications:)), "h", None);
    hide_others.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
    app_menu.addItem(&hide_others);
    app_menu.addItem(&item(mtm, tr("全部显示", "Show All"), Some(sel!(unhideAllApplications:)), "", None));
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    let quit = item(mtm, tr("断开并退出", "Disconnect and Quit"), Some(sel!(disconnect:)), "q", Some(target));
    quit.setKeyEquivalentModifierMask(ctl_cmd);
    app_menu.addItem(&quit);
    let app_item = item(mtm, "Remote Control", None, "", None);
    app_item.setSubmenu(Some(&app_menu));
    bar.addItem(&app_item);

    let panels: &[Panel] = if window::detached() {
        &[Panel::Picture]
    } else {
        &[Panel::Displays, Panel::Picture, Panel::Sound]
    };
    for &kind in panels {
        let it = item(mtm, kind.title(), None, "", None);
        it.setSubmenu(Some(&dynamic_menu(mtm, target, kind)));
        bar.addItem(&it);
    }
    let session = session(mtm, target, true, true);
    let session_item = item(mtm, tr("会话", "Session"), None, "", None);
    session_item.setSubmenu(Some(&session));
    bar.addItem(&session_item);

    let win_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("窗口", "Window")));
    win_menu.addItem(&item(mtm, tr("最小化", "Minimize"), Some(sel!(performMiniaturize:)), "m", None));
    win_menu.addItem(&item(mtm, tr("缩放", "Zoom"), Some(sel!(performZoom:)), "", None));
    win_menu.addItem(&NSMenuItem::separatorItem(mtm));
    win_menu.addItem(&item(mtm, tr("前置全部窗口", "Bring All to Front"), Some(sel!(arrangeInFront:)), "", None));
    let win_item = item(mtm, tr("窗口", "Window"), None, "", None);
    win_item.setSubmenu(Some(&win_menu));
    bar.addItem(&win_item);

    app.setMainMenu(Some(&bar));
    app.setWindowsMenu(Some(&win_menu));
}

fn session(mtm: MainThreadMarker, target: &Target, shortcuts: bool, keep: bool) -> Retained<NSMenu> {
    let ctl_cmd = NSEventModifierFlags::Control | NSEventModifierFlags::Command;
    let session = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("会话", "Session")));
    let full = item(
        mtm,
        tr("全屏", "Full Screen"),
        Some(sel!(toggleFull:)),
        if shortcuts { "f" } else { "" },
        Some(target),
    );
    full.setKeyEquivalentModifierMask(ctl_cmd);
    session.addItem(&full);
    let unlock = item(
        mtm,
        tr("一键解锁", "Unlock Now"),
        Some(sel!(unlockNow:)),
        "",
        Some(target),
    );
    unlock.setTag(UNLOCK_NOW_TAG);
    unlock.setHidden(!(window::input() && window::remote_can_unlock()));
    session.addItem(&unlock);
    let sas = item(
        mtm,
        tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"),
        Some(sel!(sendSas:)),
        if shortcuts { "\u{8}" } else { "" },
        Some(target),
    );
    sas.setKeyEquivalentModifierMask(ctl_cmd);
    session.addItem(&sas);
    let keys = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("发送快捷键", "Send Shortcut")));
    for (i, k) in crate::mac_keys::SHORTCUTS.iter().enumerate() {
        let it = item(mtm, &format!("{}（{}）", k.label(), k.mac), Some(sel!(sendShortcut:)), "", Some(target));
        it.setTag(i as isize);
        keys.addItem(&it);
    }
    let keys_item = item(mtm, tr("发送快捷键", "Send Shortcut"), None, "", None);
    keys_item.setSubmenu(Some(&keys));
    keys_item.setHidden(true);
    session.addItem(&keys_item);
    session.addItem(&item(
        mtm,
        tr("游戏鼠标", "Game Mouse"),
        Some(sel!(toggleGameMouse:)),
        "",
        Some(target),
    ));
    session.addItem(&item(
        mtm,
        tr("打开远程终端", "Open Remote Terminal"),
        Some(sel!(openTerminal:)),
        "",
        Some(target),
    ));
    session.addItem(&NSMenuItem::separatorItem(mtm));
    // The privacy screen, in the menubar's and the toolbar's session menu alike.
    session.addItem(&item(mtm, tr("隐私屏", "Privacy Screen"), Some(sel!(togglePrivacy:)), "", Some(target)));
    let note = item(mtm, "", None, "", None);
    note.setTag(PRIVACY_NOTE_TAG);
    note.setEnabled(false);
    note.setIndentationLevel(1);
    session.addItem(&note);
    let install = item(mtm, "", Some(sel!(installDriver:)), "", Some(target));
    install.setTag(PRIVACY_INSTALL_TAG);
    install.setIndentationLevel(1);
    session.addItem(&install);
    session.addItem(&item(
        mtm,
        tr("连接时自动开启隐私屏", "Privacy Screen on Connect"),
        Some(sel!(toggleAutoPrivacy:)),
        "",
        Some(target),
    ));
    session.addItem(&item(
        mtm,
        tr("断开后锁屏", "Lock on Disconnect"),
        Some(sel!(toggleLockOnDisconnect:)),
        "",
        Some(target),
    ));
    let mode_sep = NSMenuItem::separatorItem(mtm);
    mode_sep.setTag(PRIVACY_MODE_SEP_TAG);
    session.addItem(&mode_sep);
    let mode_header = item(mtm, tr("隐私方式", "Privacy mode"), None, "", None);
    mode_header.setTag(PRIVACY_MODE_HEADER_TAG);
    mode_header.setEnabled(false);
    session.addItem(&mode_header);
    let mode_overlay = item(
        mtm,
        tr("黑屏遮罩（兼容性强）", "Black-screen overlay (Best compatibility)"),
        Some(sel!(selectPrivacyMode:)),
        "",
        Some(target),
    );
    mode_overlay.setTag(PRIVACY_MODE_OVERLAY_TAG);
    mode_overlay.setIndentationLevel(1);
    session.addItem(&mode_overlay);
    let mode_physical = item(
        mtm,
        tr("物理熄屏", "Physical screen off"),
        Some(sel!(selectPrivacyMode:)),
        "",
        Some(target),
    );
    mode_physical.setTag(PRIVACY_MODE_PHYSICAL_TAG);
    mode_physical.setIndentationLevel(1);
    session.addItem(&mode_physical);
    session.addItem(&NSMenuItem::separatorItem(mtm));
    update_privacy_rows(&session);
    session.setDelegate(Some(ProtocolObject::from_ref(target)));
    let cmd = item(
        mtm,
        tr("⌘ 当作 Ctrl（Mac 习惯，控制 Windows 时）", "⌘ Acts as Ctrl (Mac Habits, on Windows)"),
        Some(sel!(toggleCmdAsCtrl:)),
        "",
        Some(target),
    );
    session.addItem(&cmd);
    let cmd_sep = NSMenuItem::separatorItem(mtm);
    session.addItem(&cmd_sep);
    let status_item = item(mtm, Panel::Status.title(), None, "", None);
    status_item.setSubmenu(Some(&dynamic_menu(mtm, target, Panel::Status)));
    session.addItem(&status_item);
    session.addItem(&item(
        mtm,
        tr("快捷键指南", "Keyboard Shortcuts"),
        Some(sel!(shortcutGuide:)),
        "",
        Some(target),
    ));
    let close = item(
        mtm,
        tr("断开连接", "Disconnect"),
        Some(sel!(disconnect:)),
        if shortcuts { "w" } else { "" },
        Some(target),
    );
    close.setKeyEquivalentModifierMask(ctl_cmd);
    session.addItem(&close);

    let items = HostMenus { sas, pc_only: vec![cmd, cmd_sep], mac_only: vec![keys_item] };
    items.show(crate::quality::host_mac());
    if keep {
        target.ivars().sessions.borrow_mut().push(items);
    }
    session
}

/// Makes the session window (on the main thread).
pub fn create(state: Arc<WindowState>, title: &str, client: (u32, u32)) -> Result<Handle> {
    let Some(mtm) = MainThreadMarker::new() else {
        bail!("the session window must be made on the main thread");
    };
    // Subscribe before asking the lobby: a viewer may have been connecting
    // when the boss key was pressed. Keep this same socket through run_loop.
    let (viewer, mut started_minimized) = if let Some(&profile) = PROFILE.get() {
        let socket = ViewerSocket::open(profile)?;
        (Some(socket), ViewerSocket::initial_minimized(profile)?)
    } else {
        (None, false)
    };
    let sigterm = if window::detached() {
        // Ignore default disposition and install the GCD SIGTERM source immediately.
        unsafe {
            libc::signal(libc::SIGTERM, libc::SIG_IGN);
        }
        Some(SigtermGuard::start())
    } else {
        None
    };
    *state.title.lock().unwrap() = title.to_string();
    window::init_state(state)?;
    let app = NSApplication::sharedApplication(mtm);
    // finishLaunching itself normally activates the app. Suppress that
    // implicit activation until the final socket poll decides visibility.
    if !app.setActivationPolicy(NSApplicationActivationPolicy::Prohibited) {
        bail!("cannot launch the viewer without activating it");
    }
    app.finishLaunching();
    if !app.setActivationPolicy(NSApplicationActivationPolicy::Regular) {
        bail!("cannot enable the session window");
    }
    let target = Target::new(mtm);
    build_menus(mtm, &app, &target);
    let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(client.0 as f64, client.1 as f64));
    let style = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable;
    let win = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect, style, NSBackingStoreType::Buffered, false)
    };
    unsafe { win.setReleasedWhenClosed(false) };
    win.setTitle(&NSString::from_str(title));
    win.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    win.setAcceptsMouseMovedEvents(true);
    let view = PictureView::new(mtm, rect);
    view.setWantsLayer(true);
    let layer = view.layer().ok_or_else(|| anyhow::anyhow!("the picture view has no layer"))?;
    layer.setContentsGravity(unsafe { kCAGravityResizeAspect });
    let black = objc2_core_graphics::CGColor::new_generic_gray(0.0, 1.0);
    layer.setBackgroundColor(Some(&black));
    let generation = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    win.setContentView(Some(&view));
    let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &NSString::from_str("RcSessionToolbar"));
    toolbar.setAllowsUserCustomization(false);
    toolbar.setDisplayMode(NSToolbarDisplayMode::IconAndLabel);
    toolbar.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    win.setToolbarStyle(NSWindowToolbarStyle::Unified);
    win.setToolbar(Some(&toolbar));
    win.setContentSize(rect.size);
    win.center();
    if let Some(socket) = &viewer {
        let (reload, latest) = socket.poll();
        if reload {
            reload_hotkeys();
        }
        if let Some(on) = latest {
            started_minimized = on;
        }
    }
    win.makeFirstResponder(Some(&view));
    if started_minimized {
        MINIATURIZED.store(true, Ordering::Release);
        crate::audio::config::set_boss_muted(true);
        win.orderOut(None);
    } else {
        win.makeKeyAndOrderFront(None);
        app.activate();
    }
    UI.with_borrow_mut(|ui| {
        *ui = Some(Ui {
            app, generation, layer, window: win, view, target, viewer, sigterm, started_minimized,
            menus_mac: None, cursor: None, cursor_gen: u64::MAX,
        });
    });
    *FRAMES.lock().unwrap() = FrameSlot::new(generation);
    Ok(Handle { generation })
}

pub fn picture() -> Handle {
    Handle { generation: FRAMES.lock().unwrap().generation }
}

/// 85% of the main screen, with the stream's aspect.
pub fn initial_client_size(stream: (u32, u32)) -> (u32, u32) {
    let avail = MainThreadMarker::new()
        .and_then(NSScreen::mainScreen)
        .map(|s| s.visibleFrame().size)
        .unwrap_or(NSSize::new(1280.0, 800.0));
    let (sw, sh) = (stream.0.max(1) as f64, stream.1.max(1) as f64);
    let scale = (avail.width * 0.85 / sw).min(avail.height * 0.85 / sh);
    (((sw * scale) as u32).max(320), ((sh * scale) as u32).max(180))
}

pub fn fullscreen() -> bool {
    FULLSCREEN.load(Ordering::SeqCst)
}

/// Wake nextEvent itself, not just a CFRunLoop source inside nextEvent.
fn wake_ui() {
    if WAKE_PENDING.swap(true, Ordering::AcqRel) { return; }
    dispatch2::DispatchQueue::main().exec_async(|| autoreleasepool(|_| {
        if !WAKE_PENDING.load(Ordering::Acquire) { return; }
        let mtm = MainThreadMarker::new().expect("main queue");
        let app = NSApplication::sharedApplication(mtm);
        #[allow(deprecated)]
        let ev = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined, NSPoint::new(0.0, 0.0), NSEventModifierFlags::empty(),
            0.0, 0, None, 0, 0, 0,
        );
        if let Some(ev) = ev { app.postEvent_atStart(&ev, false); }
    }));
}

/// Full screen on or off (any thread).
pub fn toggle_fullscreen() {
    FULLSCREEN_REQ.store(true, Ordering::SeqCst);
    wake_ui();
}

/// Closes the session window (any thread).
pub fn close() {
    CLOSE_REQ.store(true, Ordering::SeqCst);
    wake_ui();
}

/// The title and menus need updating (any thread).
pub fn refresh_chrome() {
    CHROME_DIRTY.store(true, Ordering::Release);
    wake_ui();
}

/// The host's cursor changed (any thread).
pub fn cursor_changed() {
    publish_cursor_change(&CURSOR_DIRTY, wake_ui);
}

fn publish_cursor_change(dirty: &AtomicBool, wake_ui: impl FnOnce()) {
    dirty.store(true, Ordering::Release);
    wake_ui();
}

fn finish_fullscreen_exit(
    fullscreen: &AtomicBool,
    transition: &AtomicBool,
    reset_and_mark_cursor: impl FnOnce(),
    wake_ui: impl FnOnce(),
) {
    fullscreen.store(false, Ordering::SeqCst);
    transition.store(false, Ordering::Release);
    reset_and_mark_cursor();
    wake_ui();
}

#[test]
fn macviewer_cursor_invalidation_is_visible_before_wake() {
    let dirty = AtomicBool::new(false);
    let wakes = Cell::new(0);
    for expected in 1..=2 {
        publish_cursor_change(&dirty, || {
            assert!(dirty.swap(false, Ordering::AcqRel));
            wakes.set(wakes.get() + 1);
        });
        assert_eq!(wakes.get(), expected);
    }
}

#[test]
fn macviewer_fullscreen_exit_wakes_after_transition_and_cursor_are_published() {
    let fullscreen = AtomicBool::new(true);
    let transition = AtomicBool::new(true);
    let dirty = AtomicBool::new(false);
    let wakes = Cell::new(0);
    finish_fullscreen_exit(&fullscreen, &transition, || {
        assert!(!fullscreen.load(Ordering::SeqCst));
        assert!(!transition.load(Ordering::Acquire));
        dirty.store(true, Ordering::Release);
    }, || {
        assert!(dirty.load(Ordering::Acquire));
        assert!(!fullscreen.load(Ordering::SeqCst));
        assert!(!transition.load(Ordering::Acquire));
        wakes.set(wakes.get() + 1);
    });
    assert_eq!(wakes.get(), 1);
}

fn update_chrome(win: &NSWindow, target: &Target) {
    let info = crate::toolbar::info();
    let mut title = window::name();
    if window::detached() {
        let (current, list) = window::monitors_list();
        let label = session_menu::monitor_label(&list, current);
        if !label.is_empty() && !title.contains(&label) {
            title = if title.is_empty() { label } else { format!("{title} · {label}") };
        }
    }
    if let Some(why) = &info.closed {
        title = format!("{title} — {why}");
    } else if window::no_display() {
        title = format!("{title} — {}", tr("对方没有可用显示器", "No display available"));
    } else if window::game_mouse::active() {
        title = format!("{title} — {}", tr("游戏鼠标已开启 · 长按 Esc 退出", "Game Mouse on · Hold Esc to leave"));
    } else if INPUT_RELEASED.load(Ordering::Acquire) {
        title = format!("{title} — {}", tr("键鼠已释放，点击画面恢复", "Input released; click the picture to resume"));
    } else if let Some((_, feedback)) = window::unlock_feedback() {
        title = format!("{title} — {feedback}");
    } else if !info.badge.is_empty() {
        title = format!("{title} — {}", info.badge);
    }
    win.setTitle(&NSString::from_str(&title));
    let status = target.ivars().badge.borrow().clone();
    if let Some(status) = status {
        let label = if info.badge.is_empty() { Panel::Status.title() } else { &info.badge };
        set_badge_text(&status, &NSString::from_str(label));
    }
    let sound_item = target.ivars().sound_item.borrow().clone();
    let sound_btn = target.ivars().sound_button.borrow().clone();
    if let (Some(item), Some(btn)) = (sound_item, sound_btn) {
        update_sound_chrome(&item, &btn);
    }
}

fn reset_and_mark_local_cursor() {
    NSCursor::arrowCursor().set();
    CURSOR_DIRTY.store(true, Ordering::Release);
}

fn reset_local_cursor() {
    reset_and_mark_local_cursor();
    wake_ui();
}

/// Snapshot the image before calling AppKit. A missing shape is not a hide request.
fn build_cursor(view: &PictureView) -> Option<Retained<NSCursor>> {
    use window::CursorChoice;
    if INPUT_RELEASED.load(Ordering::Acquire) {
        return Some(NSCursor::arrowCursor());
    }
    let choice = window::CURSORS.lock().unwrap().as_ref().map(window::Cursors::choice);
    let img = match choice {
        None | Some(CursorChoice::Arrow) => return Some(NSCursor::arrowCursor()),
        Some(CursorChoice::Hidden) => {
            let clear = cg_image_bgra(&[0; 4], 1, 1)?;
            let empty = NSImage::initWithCGImage_size(NSImage::alloc(), &clear, NSSize::new(1.0, 1.0));
            return Some(NSCursor::initWithImage_hotSpot(NSCursor::alloc(), &empty, NSPoint::new(0.0, 0.0)));
        }
        Some(CursorChoice::Image(img)) => img,
    };
    let pic = picture_rect(view.bounds().size);
    let (current, list) = window::monitors_list();
    let host_w = list.get(current).map(|m| m.width).filter(|&w| w > 0).unwrap_or(window::stream_size().0).max(1) as f64;
    let scale = pic.size.width / host_w;
    let (dw, dh) = img.display_size();
    let size = NSSize::new((dw as f64 * scale).max(4.0), (dh as f64 * scale).max(4.0));
    let bgra = crate::cursor::to_bgra(&img);
    let (w, h) = (img.width as usize, img.height as usize);
    let cg = cg_image_bgra(&bgra, w, h)?;
    let ns = NSImage::initWithCGImage_size(NSImage::alloc(), &cg, size);
    let hot = NSPoint::new(img.hot_x as f64 * size.width / w as f64, img.hot_y as f64 * size.height / h as f64);
    Some(NSCursor::initWithImage_hotSpot(NSCursor::alloc(), &ns, hot))
}

/// CFData owns its copy; the provider and image keep it alive for exactly as
/// long as needed. Retained references are released on every early return.
fn cg_image_bgra(px: &[u8], w: usize, h: usize) -> Option<objc2_core_foundation::CFRetained<objc2_core_graphics::CGImage>> {
    use objc2_core_foundation::CFData;
    use objc2_core_graphics::{
        CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo,
    };
    let stride = w.checked_mul(4)?;
    if px.is_empty() || stride.checked_mul(h)? != px.len() { return None; }
    let data = CFData::from_bytes(px);
    let provider = CGDataProvider::with_cf_data(Some(&data))?;
    let space = CGColorSpace::new_device_rgb()?;
    let info = CGBitmapInfo(CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0);
    // SAFETY: the owned data covers every row, and no decode array is supplied.
    unsafe {
        CGImage::new(w, h, 8, 32, stride, Some(&space), info, Some(&provider),
                     std::ptr::null(), false, CGColorRenderingIntent::RenderingIntentDefault)
    }
}

#[test]
fn cursor_pixels_are_owned_and_validated() {
    assert!(cg_image_bgra(&[0; 3], 1, 1).is_none());
    use objc2_core_graphics::{CGDataProvider, CGImage};
    let image = {
        let mut pixels = vec![1, 2, 3, 255];
        let cg = cg_image_bgra(&pixels, 1, 1).unwrap();
        pixels.fill(0);
        cg
    };
    let provider = CGImage::data_provider(Some(&image)).unwrap();
    let data = CGDataProvider::data(Some(&provider)).unwrap();
    assert_eq!(data.to_vec(), [1, 2, 3, 255]);
}

/// Only restore windows hidden by the user's boss-key shortcut. Native
/// fullscreen must finish exiting before AppKit can order out the window.
#[derive(Default)]
struct GroupWindows {
    requested: bool,
    hidden: bool,
    was_full: bool,
}

impl GroupWindows {
    fn update(&mut self, win: &NSWindow, target: &Target, request: Option<bool>) {
        if RESTORED.swap(false, Ordering::AcqRel) {
            win.setAlphaValue(1.0);
            if self.requested && request.is_none() && let Some(&profile) = PROFILE.get() {
                ViewerSocket::restored(profile);
            }
            self.requested = false;
            self.hidden = false;
            crate::audio::config::set_boss_muted(false);
        }
        if let Some(on) = request {
            self.requested = on;
        }
        if TRANSITION.load(Ordering::Acquire) { return; }
        if self.requested && !self.hidden {
            if let Some(sheet) = win.attachedSheet() {
                // End only our own sheet, once. AppKit detaches it asynchronously;
                // keep requested set and resume after the sheet is gone.
                if let Some(guide) = target.ivars().guide.take() && std::ptr::eq(&*guide, &*sheet) {
                    win.endSheet(&sheet);
                }
                return;
            }
            leave_game_mouse(false);
            release_all();
            reset_local_cursor();
            crate::audio::config::set_boss_muted(true);
            if fullscreen() {
                if self.was_full {
                    // AppKit declined the previous full screen exit.
                    *self = Self::default();
                    crate::audio::config::set_boss_muted(false);
                    return;
                }
                self.was_full = true;
                win.toggleFullScreen(None);
            } else {
                self.hidden = true;
                MINIATURIZED.store(true, Ordering::Release);
                win.orderOut(None);
            }
        } else if !self.requested {
            crate::audio::config::set_boss_muted(false);
            if std::mem::take(&mut self.hidden) {
                MINIATURIZED.store(false, Ordering::Release);
                RESET_GAP.store(true, Ordering::Release);
                win.setAlphaValue(1.0);
                win.makeKeyAndOrderFront(None);
                if let Some(mtm) = MainThreadMarker::new() {
                    NSApplication::sharedApplication(mtm).activate();
                }
            } else if win.isMiniaturized() {
                win.deminiaturize(None);
            }
            if self.was_full && win.isVisible() && !win.isMiniaturized() && !fullscreen() {
                self.was_full = false;
                win.toggleFullScreen(None);
            }
        }
    }
}

fn maybe_prompt_no_display(win: &NSWindow, target: &Target) {
    if !window::no_display() {
        NO_DISPLAY_PROMPTED.set(None);
        return;
    }
    if window::is_closed()
        || !window::input()
        || !win.isVisible()
        || win.isMiniaturized()
        || win.attachedSheet().is_some()
    {
        return;
    }
    let (driver, driver_err) = window::vdriver_status();
    let host_mac = crate::quality::host_mac();
    let create_vdisplay = driver == crate::proto::VDRIVER_INSTALLED;
    let can_install = !create_vdisplay && !host_mac && driver != crate::proto::VDRIVER_INSTALLING;
    if !create_vdisplay && !can_install {
        return;
    }
    if NO_DISPLAY_PROMPTED.get() == Some(driver) {
        return;
    }
    NO_DISPLAY_PROMPTED.set(Some(driver));
    let mtm = target.mtm();
    let alert = NSAlert::new(mtm);
    let (title, body, action_btn) = if create_vdisplay {
        (
            if host_mac {
                tr("对方 Mac 没有可用显示器", "No display available on the Mac")
            } else {
                tr("对方没有可用显示器", "No display available on remote PC")
            },
            tr("新建一块虚拟屏即可远程查看。", "Create a virtual display to continue.").to_owned(),
            tr("新建虚拟屏", "Create Virtual Display"),
        )
    } else if driver == crate::proto::VDRIVER_FAILED {
        (
            tr("虚拟屏驱动安装失败", "Virtual display driver install failed"),
            if driver_err.is_empty() {
                tr("请重试安装虚拟屏驱动。", "Please retry installing the virtual display driver.").to_owned()
            } else {
                driver_err
            },
            tr("重试安装", "Retry Install"),
        )
    } else {
        (
            tr("对方没有可用显示器", "No display available on remote PC"),
            tr("安装虚拟屏驱动后即可远程查看。", "Install the virtual display driver to continue.").to_owned(),
            tr("远程安装驱动", "Install Driver"),
        )
    };
    alert.setMessageText(&NSString::from_str(title));
    alert.setInformativeText(&NSString::from_str(&body));
    alert.addButtonWithTitle(&NSString::from_str(action_btn));
    alert.addButtonWithTitle(&NSString::from_str(tr("取消", "Cancel")));
    target.ivars().guide.set(Some(alert.window()));
    let block = block2::RcBlock::new(move |resp: NSModalResponse| {
        if resp == NSAlertFirstButtonReturn {
            if create_vdisplay {
                choose_session(&Action::Create(crate::quality::follow_vdisplay_spec(), true), None);
            } else {
                install_driver();
            }
        }
    });
    alert.beginSheetModalForWindow_completionHandler(win, Some(&*block));
    wake_ui();
}

#[derive(Default)]
struct Notices {
    reload: bool,
    minimize: Option<bool>,
}

impl Notices {
    fn merge(&mut self, (reload, minimize): (bool, Option<bool>)) {
        self.reload |= reload;
        if minimize.is_some() { self.minimize = minimize; }
    }
}

#[test]
fn macviewer_notices_keep_reload_and_latest_minimize_state() {
    let mut inbox = Notices::default();
    for msg in [(false, Some(false)), (true, None), (false, Some(true)), (false, None)] {
        inbox.merge(msg);
    }
    let first = std::mem::take(&mut inbox);
    assert_eq!((first.reload, first.minimize), (true, Some(true)));
    assert_eq!((inbox.reload, inbox.minimize), (false, None));
}

thread_local! {
    static SOCKET_PUMP_CTX: RefCell<Option<(Arc<ViewerSocket>, Arc<Mutex<Notices>>)>> = const { RefCell::new(None) };
}

extern "C" fn on_socket_readable(_ctx: *mut std::ffi::c_void) {
    SOCKET_PUMP_CTX.with_borrow(|slot| {
        if let Some((socket, inbox)) = slot {
            let notices = socket.poll();
            if notices != (false, None) {
                inbox.lock().unwrap().merge(notices);
                wake_ui();
            }
        }
    });
}

extern "C" fn on_socket_cancel(ctx: *mut std::ffi::c_void) {
    if !ctx.is_null() {
        // Released only after libdispatch guarantees no more event callbacks will run.
        unsafe { drop(Arc::from_raw(ctx.cast::<ViewerSocket>())); }
    }
}

extern "C" fn on_sigterm_dispatch(_ctx: *mut std::ffi::c_void) {
    CLOSE_REQ.store(true, Ordering::SeqCst);
    wake_ui();
}

struct SigtermGuard(Option<dispatch2::DispatchRetained<dispatch2::DispatchSource>>);

impl SigtermGuard {
    fn start() -> Self {
        use dispatch2::{DispatchObject, DispatchQueue, DispatchSource, _dispatch_source_type_signal};
        let main_q = DispatchQueue::main();
        let src = unsafe {
            DispatchSource::new(&_dispatch_source_type_signal as *const _ as *mut _, libc::SIGTERM as usize, 0, Some(main_q))
        };
        src.set_event_handler_f(on_sigterm_dispatch);
        src.activate();
        Self(Some(src))
    }
}

impl Drop for SigtermGuard {
    fn drop(&mut self) {
        if let Some(src) = self.0.take() {
            src.cancel();
        }
    }
}

// Event-driven GCD read/signal sources on the main queue (zero polling threads).
struct SocketPump {
    inbox: Arc<Mutex<Notices>>,
    read_source: Option<dispatch2::DispatchRetained<dispatch2::DispatchSource>>,
    _sigterm_source: Option<SigtermGuard>,
}

impl SocketPump {
    fn start(socket: Option<ViewerSocket>, sigterm_source: Option<SigtermGuard>) -> Self {
        use std::os::unix::io::AsRawFd;
        use dispatch2::{
            DispatchObject, DispatchQueue, DispatchSource,
            _dispatch_source_type_read,
        };
        let inbox = Arc::new(Mutex::new(Notices::default()));
        let mut pump = Self { inbox: inbox.clone(), read_source: None, _sigterm_source: sigterm_source };
        let main_q = DispatchQueue::main();
        if let Some(socket) = socket.map(Arc::new) {
            let fd = socket.as_raw_fd() as usize;
            SOCKET_PUMP_CTX.with_borrow_mut(|slot| *slot = Some((socket.clone(), inbox)));
            let src = unsafe {
                DispatchSource::new(&_dispatch_source_type_read as *const _ as *mut _, fd, 0, Some(main_q))
            };
            unsafe {
                src.set_context(Arc::into_raw(socket).cast_mut().cast());
            }
            src.set_event_handler_f(on_socket_readable);
            src.set_cancel_handler_f(on_socket_cancel);
            src.activate();
            pump.read_source = Some(src);
        }
        pump
    }

    fn take(&self) -> (bool, Option<bool>) {
        let notices = std::mem::take(&mut *self.inbox.lock().unwrap());
        (notices.reload, notices.minimize)
    }
}

impl Drop for SocketPump {
    fn drop(&mut self) {
        if let Some(src) = self.read_source.take() {
            src.cancel();
        }
        SOCKET_PUMP_CTX.with_borrow_mut(|slot| *slot = None);
    }
}

/// Runs the window's events until it is closed.
pub fn run_loop() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let (viewer, sigterm, started_minimized) = UI.with_borrow_mut(|slot| {
        let ui = slot.as_mut().expect("run_loop after create");
        (ui.viewer.take(), ui.sigterm.take(), ui.started_minimized)
    });
    let socket = SocketPump::start(viewer, sigterm);
    reload_hotkeys();
    let mut first = true;
    let mut group = GroupWindows {
        requested: started_minimized,
        hidden: started_minimized,
        was_full: false,
    };
    loop {
        autoreleasepool(|_| {
            let app = NSApplication::sharedApplication(mtm);
            if !std::mem::take(&mut first) {
                let until = NSDate::distantFuture();
                let mode = unsafe { NSDefaultRunLoopMode };
                if let Some(ev) = app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&until), mode, true) {
                    app.sendEvent(&ev);
                }
            }
            // Disarm before draining flags; a concurrent producer then either
            // belongs to this pass or posts another event for the next one.
            WAKE_PENDING.swap(false, Ordering::AcqRel);
            let mac = crate::quality::host_mac();
            let generation = window::CURSORS.lock().unwrap().as_ref().map_or(0, |c| c.generation);
            let work = UI.with_borrow_mut(|slot| {
                let ui = slot.as_mut()?;
                let changed = ui.menus_mac != Some(mac);
                ui.menus_mac = Some(mac);
                let cursor = CURSOR_DIRTY.swap(false, Ordering::AcqRel) || generation != ui.cursor_gen;
                ui.cursor_gen = generation;
                Some((ui.window.clone(), ui.view.clone(), ui.target.clone(), changed, cursor))
            });
            let Some((win, view, target, menus_changed, cursor_changed)) = work else { return };
            // All AppKit calls below may synchronously invoke delegates. No UI borrow
            // may span them, including while disposing of an old retained object.
            if CLOSED.load(Ordering::SeqCst) {
                return;
            }
            if CLOSE_REQ.swap(false, Ordering::SeqCst) {
                win.close();
                return;
            }
            let (reload, mut minimize) = socket.take();
            if reload {
                release_all();
                reload_hotkeys();
            }
            if MINIMIZE_LOCAL.swap(false, Ordering::AcqRel) {
                minimize = Some(!group.requested);
            }
            group.update(&win, &target, minimize);
            if GAME_MOUSE_STOP_REQ.swap(false, Ordering::AcqRel) {
                leave_game_mouse(false);
            }
            if GAME_MOUSE_DIRTY.swap(false, Ordering::AcqRel) {
                while let Some(want) = window::game_mouse::take_remote_hint() {
                    handle_game_mouse_hint(want);
                }
            }
            if LOCK_KEYS_DIRTY.swap(false, Ordering::AcqRel) && win.isKeyWindow() && input_active() {
                window::sync_lock_keys_mask(local_caps_lock());
            }
            maybe_prompt_no_display(&win, &target);
            if !TRANSITION.load(Ordering::Acquire) && FULLSCREEN_REQ.swap(false, Ordering::SeqCst)
                && !win.isMiniaturized() && !group.requested
            {
                win.toggleFullScreen(None);
            }
            if CHROME_DIRTY.swap(false, Ordering::AcqRel) {
                update_chrome(&win, &target);
            }
            if menus_changed {
                let menus = target.ivars().sessions.borrow().clone();
                for menu in menus {
                    menu.show(mac);
                }
            }
            if cursor_changed {
                let next = if win.isKeyWindow() && !TRANSITION.load(Ordering::Acquire) {
                    build_cursor(&view).or_else(|| Some(NSCursor::arrowCursor()))
                } else {
                    None
                };
                let old = UI.with_borrow_mut(|slot| slot.as_mut().and_then(|ui| std::mem::replace(&mut ui.cursor, next)));
                drop(old);
                win.invalidateCursorRectsForView(&view);
            }
        });
        if CLOSED.load(Ordering::SeqCst) {
            break;
        }
    }
    leave_game_mouse(false);
    crate::audio::config::set_boss_muted(false);
    drop(socket);
    // Invalidate the generation and abandon queued receipts before AppKit
    // releases its objects. A late dispatch block sees an empty generation.
    let mut old = std::mem::replace(&mut *FRAMES.lock().unwrap(), FrameSlot::new(0));
    drop(old.pending.take());
    let released = UI.with_borrow_mut(Option::take);
    drop(released);
    drop(old);
}
