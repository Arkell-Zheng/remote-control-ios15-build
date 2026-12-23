//! Linux viewer window: winit 0.30 + egui 0.35 + egui-wgpu 0.35 single-pass presenter.
//!
//! Renders decoded NV12/I420 frames and premultiplied RGBA cursor overlays via
//! `video.wgsl` and composites the custom caption bar / fullscreen capsule in the
//! same render pass. Handles HiDPI physical-pixel pointer mapping, Set-1 keyboard
//! routing + IME text commits, locked/confined game mouse, and detached popouts.

use std::{
    cell::RefCell,
    collections::HashMap,
    os::{
        fd::AsRawFd,
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process::Child,
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use egui::{Pos2, ViewportId};
use egui_wgpu::wgpu;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalPosition},
    error::ExternalError,
    event::{
        DeviceEvent, DeviceId, ElementState, Ime, MouseButton, MouseScrollDelta, Touch, TouchPhase, WindowEvent,
    },
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
    platform::scancode::PhysicalKeyExtScancode,
    window::{CursorGrabMode, Fullscreen, Window, WindowId},
};

use crate::{
    codec::{Picture, PixelFormat},
    cursor::CursorImage,
    hotkeys::{Action, Hotkeys},
    keys::{self, KeyRouter, Mods, Route},
    linux_keys, log,
    popout_link::Pipe,
    proto::{
        MAX_REMEMBERED_VDISPLAYS, MonitorDesc, Msg, VdisplayMemoryEntry, VdisplayMemoryEvent,
        VdisplaySpec, WIN_WATCH_LIST, WIN_WATCH_OFF, WindowDesc,
    },
    theme,
    toolbar::{self, ToolbarUi},
    view::{
        CtrlTx,
        render::{
            PresentAck, VIDEO_FLAG_SRGB_TARGET, VIDEO_WGSL,
            VideoUniforms, cursor_to_rgba,
            frame_slot, with_present_epoch,
        },
    },
    winit_util::{init_wgpu, keycode_to_vk, load_cjk_font, resize_cursor, resize_edge, winit_theme},
};

#[path = "liquid_glass.rs"]
mod liquid_glass;

/// One-line toggle for the WGSL Liquid Glass backdrop on the floating fullscreen
/// capsule and toolbar popups. Set to `false` to revert to plain egui panels.
pub(crate) const ENABLE_LIQUID_GLASS: bool = true;

const ESC_HOLD_MS: u64 = 1000;

#[derive(Clone, Default)]
pub struct Handle {
    closed: Arc<AtomicBool>,
}

pub struct WindowState {
    pub ctrl: CtrlTx,
    pub stream: Mutex<(u32, u32)>,
    pub closed: AtomicBool,
    pub focused: Arc<AtomicBool>,
    pub input: bool,
    pub hook_test: bool,
    pub title: Mutex<String>,
}

impl WindowState {
    pub fn new(ctrl: CtrlTx, stream: (u32, u32), input: bool, hook_test: bool) -> Arc<WindowState> {
        Arc::new(WindowState {
            ctrl,
            stream: Mutex::new(stream),
            closed: AtomicBool::new(false),
            focused: Arc::new(AtomicBool::new(false)),
            input,
            hook_test,
            title: Mutex::default(),
        })
    }
}

#[derive(Clone, Copy, Debug)]
enum WinCmd {
    Frame,
    Repaint,
    RepaintAt(Instant),
    RefreshChrome,
    ToggleFullscreen,
    ToggleGameMouse,
    SetGameMouse(bool),
    RemoteGameMouseHint(bool),
    GameMouseReset,
    SyncLockKeys,
    Close,
}

pub(crate) static STATE: OnceLock<Arc<WindowState>> = OnceLock::new();
static HANDLE: OnceLock<Handle> = OnceLock::new();
static INITIAL_SIZE: Mutex<(u32, u32)> = Mutex::new((1280, 720));
static PROXY: Mutex<Option<EventLoopProxy<WinCmd>>> = Mutex::new(None);
static HOTKEYS: LazyLock<Mutex<Hotkeys>> =
    LazyLock::new(|| Mutex::new(Hotkeys::load_for_key(&crate::net::default_key_path())));
static FULLSCREEN: AtomicBool = AtomicBool::new(false);
static CAPTURED: AtomicBool = AtomicBool::new(true);
static HOST_CURSOR: Mutex<Option<(u16, u16)>> = Mutex::new(None);
static CURSOR_WAKE: Mutex<Option<Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);
static VDRIVER: Mutex<(u8, String)> = Mutex::new((0, String::new()));
static VDISP_ERR: Mutex<Option<String>> = Mutex::new(None);
static NO_DISPLAY: AtomicBool = AtomicBool::new(false);
static PRIVACY_SCREEN: AtomicBool = AtomicBool::new(false);
static PRIVACY_PHYSICAL: AtomicBool = AtomicBool::new(false);
static PRIVACY_ALLOWED: AtomicBool = AtomicBool::new(true);
static PRIVACY_ERR: Mutex<Option<String>> = Mutex::new(None);
static PRIVACY_REQUEST: Mutex<Option<(bool, Instant)>> = Mutex::new(None);
static MONITORS: Mutex<(usize, Vec<MonitorDesc>)> = Mutex::new((0, Vec::new()));
static REMOTE_WINDOWS: Mutex<(u64, Vec<WindowDesc>)> = Mutex::new((0, Vec::new()));
static VDISP_MEMORY: LazyLock<Mutex<VdisplayMemoryState>> = LazyLock::new(Mutex::default);
static SESSION_MONITOR_DPI: LazyLock<Mutex<HashMap<String, u16>>> = LazyLock::new(Mutex::default);
static PENDING_MONITOR_DPI: LazyLock<Mutex<HashMap<String, u16>>> = LazyLock::new(Mutex::default);

#[derive(Default)]
struct VdisplayMemoryState {
    supported: bool,
    owned: Vec<VdisplayMemoryEntry>,
}

// Detached pop-out window tracking
static DETACHED_DISPLAY: OnceLock<String> = OnceLock::new();
const FAILED_SHOW: Duration = Duration::from_secs(10);

struct TrackedChild {
    child: Child,
    _pipe: Pipe,
    shown: bool,
    failed: bool,
}

static DETACHED_CHILDREN: LazyLock<Mutex<HashMap<String, TrackedChild>>> =
    LazyLock::new(Mutex::default);
static DETACHED_FAILED: LazyLock<Mutex<Vec<(String, Instant)>>> = LazyLock::new(Mutex::default);

fn send_cmd(cmd: WinCmd) {
    if let Some(proxy) = PROXY.lock().unwrap().as_ref() {
        let _ = proxy.send_event(cmd);
    }
}

#[derive(Default)]
pub(crate) struct Cursors {
    pub shapes: HashMap<u32, CursorImage>,
    pub current: Option<u32>,
    pub hidden: bool,
    pub generation: u64,
}

pub(crate) static CURSORS: Mutex<Option<Cursors>> = Mutex::new(None);

pub(crate) enum CursorChoice {
    Arrow,
    Hidden,
    Image(CursorImage),
}

impl Cursors {
    pub(crate) fn choice(&self) -> CursorChoice {
        if self.hidden {
            CursorChoice::Hidden
        } else if let Some(img) = self.current.and_then(|id| self.shapes.get(&id)) {
            CursorChoice::Image(img.clone())
        } else {
            CursorChoice::Arrow
        }
    }
}

pub fn init_hotkeys(key: &Path) {
    *HOTKEYS.lock().unwrap() = Hotkeys::load_for_key(key);
}

pub fn initial_client_size(stream: (u32, u32)) -> (u32, u32) {
    let w = stream.0.clamp(640, 1600);
    let h = stream.1.clamp(400, 1000);
    (w, h)
}

pub fn create(state: Arc<WindowState>, title: &str, size: (u32, u32)) -> Result<Handle> {
    *state.title.lock().unwrap() = title.to_owned();
    CAPTURED.store(state.input, Ordering::Release);
    *INITIAL_SIZE.lock().unwrap() = (size.0.max(640), size.1.max(400));
    init_state(state)?;
    let handle = Handle::default();
    let _ = HANDLE.set(handle.clone());
    Ok(handle)
}

pub fn run_loop() {
    if let Err(e) = run_loop_inner() {
        log!("Linux viewer window error: {e:#}");
    }
    close();
    close_all_detached(Duration::from_secs(2));
}

fn run_loop_inner() -> Result<()> {
    let event_loop = EventLoop::<WinCmd>::with_user_event().build()?;
    let proxy = event_loop.create_proxy();
    *PROXY.lock().unwrap() = Some(proxy.clone());
    let mut app = ViewerApp::new(proxy);
    event_loop.run_app(&mut app)?;
    *PROXY.lock().unwrap() = None;
    app.error.map_or(Ok(()), Err)
}

pub fn close() {
    if let Some(s) = STATE.get() {
        s.closed.store(true, Ordering::Release);
    }
    if let Some(h) = HANDLE.get() {
        h.closed.store(true, Ordering::Release);
    }
    frame_slot().close();
    send_cmd(WinCmd::Close);
}

pub fn fullscreen() -> bool {
    FULLSCREEN.load(Ordering::Acquire)
}

pub fn toggle_fullscreen() {
    send_cmd(WinCmd::ToggleFullscreen);
}

pub fn refresh_chrome() {
    send_cmd(WinCmd::RefreshChrome);
}

pub fn cursor_changed() {
    send_cmd(WinCmd::Repaint);
}

pub fn set_preview_mode() {}

pub fn set_cursor_dump(_dir: PathBuf) {}

pub fn set_cursor_wake(cb: Arc<dyn Fn() + Send + Sync>) {
    *CURSOR_WAKE.lock().unwrap() = Some(cb);
}

pub fn set_host_cursor(pos: Option<(u16, u16)>) {
    let changed = {
        let mut g = HOST_CURSOR.lock().unwrap();
        let changed = *g != pos;
        *g = pos;
        changed
    };
    if changed {
        if let Some(cb) = CURSOR_WAKE.lock().unwrap().clone() {
            cb();
        }
        send_cmd(WinCmd::Repaint);
    }
}

pub fn set_vdriver_status(status: u8, error: String) {
    *VDRIVER.lock().unwrap() = (status, error);
    crate::toolbar::refresh();
}

pub fn vdriver_status() -> (u8, String) {
    VDRIVER.lock().unwrap().clone()
}

pub fn set_vdisplay_error(msg: String) {
    *VDISP_ERR.lock().unwrap() = Some(msg);
    crate::toolbar::refresh();
}

pub fn vdisplay_error() -> Option<String> {
    VDISP_ERR.lock().unwrap().clone()
}

pub fn clear_vdisplay_error() {
    *VDISP_ERR.lock().unwrap() = None;
}

pub fn set_no_display(on: bool) {
    if NO_DISPLAY.swap(on, Ordering::SeqCst) != on {
        if on {
            game_mouse::release();
        }
        crate::toolbar::refresh();
    }
}

pub fn no_display() -> bool {
    NO_DISPLAY.load(Ordering::SeqCst)
}

pub fn set_privacy_screen(on: bool, error: String, allowed: bool, physical: bool) {
    *PRIVACY_REQUEST.lock().unwrap() = None;
    PRIVACY_SCREEN.store(on, Ordering::SeqCst);
    PRIVACY_PHYSICAL.store(on && physical, Ordering::SeqCst);
    PRIVACY_ALLOWED.store(allowed, Ordering::SeqCst);
    *PRIVACY_ERR.lock().unwrap() = (!error.is_empty()).then_some(error);
    crate::toolbar::refresh();
}

pub fn privacy_screen() -> bool {
    PRIVACY_SCREEN.load(Ordering::SeqCst)
}

pub fn privacy_physical() -> bool {
    PRIVACY_PHYSICAL.load(Ordering::SeqCst)
}

pub fn privacy_allowed() -> bool {
    PRIVACY_ALLOWED.load(Ordering::SeqCst)
}

pub fn privacy_error() -> Option<String> {
    PRIVACY_ERR.lock().unwrap().clone()
}

pub fn pending_privacy() -> Option<bool> {
    let mut request = PRIVACY_REQUEST.lock().unwrap();
    if request.is_some_and(|(_, when)| when.elapsed().as_secs() >= 15) {
        *request = None;
        *PRIVACY_ERR.lock().unwrap() = Some(
            crate::i18n::tr("主机尚未确认，请重试", "No confirmation from host. Try again.").into(),
        );
    }
    request.map(|(on, _)| on)
}

pub fn request_privacy_screen(on: bool) {
    if pending_privacy().is_some() {
        return;
    }
    *PRIVACY_ERR.lock().unwrap() = None;
    let prefer_physical = !crate::quality::current().privacy_overlay();
    if STATE
        .get()
        .is_some_and(|s| s.ctrl.send(Msg::SetPrivacyScreen { on, prefer_physical }).is_ok())
    {
        *PRIVACY_REQUEST.lock().unwrap() = Some((on, Instant::now()));
    }
}

pub fn clear_privacy_error() {
    *PRIVACY_ERR.lock().unwrap() = None;
}

pub fn try_send_ctrl(msg: Msg) -> bool {
    STATE
        .get()
        .is_some_and(|s| !s.closed.load(Ordering::Acquire) && s.ctrl.send(msg).is_ok())
}

pub fn move_window_to_monitor(hwnd: u64, monitor: usize) {
    if input() && hwnd != 0 && monitor <= u8::MAX as usize {
        send_ctrl(Msg::MoveWindowToMonitor { hwnd, monitor: monitor as u8 });
    }
}

pub fn send_ctrl(msg: Msg) {
    if let Some(s) = STATE.get() {
        let _ = s.ctrl.send(msg);
    }
}

pub(crate) fn send_input(msg: Msg) {
    if let Some(s) = STATE.get()
        && s.input
    {
        let _ = s.ctrl.send(msg);
    }
}

pub fn monitors_list() -> (usize, Vec<MonitorDesc>) {
    MONITORS.lock().unwrap().clone()
}

pub fn set_remote_windows(list: Vec<WindowDesc>) {
    {
        let mut snapshot = REMOTE_WINDOWS.lock().unwrap();
        snapshot.0 = snapshot.0.wrapping_add(1);
        snapshot.1 = list;
    }
    crate::toolbar::refresh();
}

static REMOTE_LOCKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static REMOTE_CAN_UNLOCK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static UNLOCK_FEEDBACK: Mutex<Option<(bool, String, std::time::Instant)>> = Mutex::new(None);
const UNLOCK_FEEDBACK_TTL: std::time::Duration = std::time::Duration::from_secs(6);

pub fn set_remote_lock_state(locked: bool, can_unlock: bool) {
    REMOTE_LOCKED.store(locked, std::sync::atomic::Ordering::Release);
    REMOTE_CAN_UNLOCK.store(locked && can_unlock, std::sync::atomic::Ordering::Release);
    if !locked {
        let mut g = UNLOCK_FEEDBACK.lock().unwrap();
        if g.as_ref().is_some_and(|(ok, _, _)| !ok) {
            *g = None;
        }
    }
    crate::toolbar::refresh();
}

pub fn remote_locked() -> bool {
    REMOTE_LOCKED.load(std::sync::atomic::Ordering::Acquire)
}

pub fn remote_can_unlock() -> bool {
    REMOTE_CAN_UNLOCK.load(std::sync::atomic::Ordering::Acquire)
}

pub fn unlock_feedback() -> Option<(bool, String)> {
    let mut g = UNLOCK_FEEDBACK.lock().unwrap();
    if let Some((ok, msg, when)) = g.as_ref() {
        if when.elapsed() < UNLOCK_FEEDBACK_TTL {
            return Some((*ok, msg.clone()));
        }
        *g = None;
    }
    None
}

fn set_unlock_feedback(ok: bool, msg: String) {
    *UNLOCK_FEEDBACK.lock().unwrap() = Some((ok, msg, std::time::Instant::now()));
    crate::toolbar::refresh();
}

pub(crate) fn wipe_string(s: &mut String) {
    // SAFETY: writing zeros to every byte preserves UTF-8 validity and avoids dead-store elimination.
    unsafe {
        for b in s.as_bytes_mut() {
            std::ptr::write_volatile(b, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    s.clear();
}

pub fn submit_unlock_password(mut secret: String) {
    if secret.is_empty() {
        return;
    }
    let sent = if let Some(s) = STATE.get() {
        match s.ctrl.send(Msg::Unlock {
            secret: std::mem::take(&mut secret),
            is_pin: false,
            auto: false,
        }) {
            Ok(()) => true,
            Err(err) => {
                if let Msg::Unlock { mut secret, .. } = err.0.msg {
                    wipe_string(&mut secret);
                }
                false
            }
        }
    } else {
        wipe_string(&mut secret);
        false
    };
    if sent {
        set_unlock_feedback(
            true,
            crate::i18n::tr("已发送解锁请求…", "Unlock request sent…").to_owned(),
        );
    } else {
        set_unlock_feedback(
            false,
            crate::i18n::tr("连接未就绪，未能发送解锁请求", "Connection not ready — unlock not sent").to_owned(),
        );
    }
}

pub fn on_unlock_result(ok: bool, reason: u8) {
    use crate::i18n::tr;
    use crate::proto::{
        UNLOCK_CURTAIN_TIMEOUT, UNLOCK_DISABLED, UNLOCK_INVALID, UNLOCK_NOT_LOCKED, UNLOCK_OK,
        UNLOCK_RATE_LIMITED, UNLOCK_STILL_LOCKED,
    };
    let msg = match (ok, reason) {
        (true, UNLOCK_OK) => tr("远程解锁成功", "Remote unlock succeeded"),
        (true, UNLOCK_NOT_LOCKED) => tr("对方已处于解锁状态", "Remote device is already unlocked"),
        (false, UNLOCK_DISABLED) => tr("对方未启用远程解锁或缺少权限", "Remote unlock is disabled or missing permission"),
        (false, UNLOCK_RATE_LIMITED) => tr("解锁尝试过于频繁，请稍后重试", "Too many unlock attempts — try again later"),
        (false, UNLOCK_CURTAIN_TIMEOUT) => tr("对方锁屏界面未就绪，请重试", "Remote lock screen did not respond — try again"),
        (false, UNLOCK_STILL_LOCKED) => tr("解锁未成功，请检查密码", "Unlock failed — check password"),
        (false, UNLOCK_INVALID) => tr("密码格式无效", "Invalid password format"),
        (true, _) => tr("远程解锁成功", "Remote unlock succeeded"),
        (false, _) => tr("远程解锁失败", "Remote unlock failed"),
    };
    set_unlock_feedback(ok, msg.to_owned());
}

pub fn remote_windows() -> Vec<WindowDesc> {
    REMOTE_WINDOWS.lock().unwrap().1.clone()
}

pub fn request_remote_windows(on: bool) {
    send_ctrl(Msg::WatchWindows { mode: if on { WIN_WATCH_LIST } else { WIN_WATCH_OFF } });
}

pub fn select_monitor_index(index: usize) {
    let (current, list) = monitors_list();
    if index == current || index > u8::MAX as usize || list.get(index).is_none() {
        return;
    }
    let _ = try_send_ctrl(Msg::SelectMonitor { index: index as u8 });
}

pub fn set_monitors(current: usize, list: &[MonitorDesc]) {
    *MONITORS.lock().unwrap() = (current, list.to_vec());
    let mut pending = PENDING_MONITOR_DPI.lock().unwrap();
    for m in list {
        if pending.get(&m.id) == Some(&m.dpi_percent) {
            pending.remove(&m.id);
            remember_confirmed_dpi(&m.id, m.dpi_percent);
        }
    }
    drop(pending);
    cursor_changed();
    if !list.is_empty() {
        set_no_display(false);
    }
    crate::toolbar::refresh();
}

pub fn pick_monitor(key: keys::MonitorKey) {
    let (current, count) = {
        let g = MONITORS.lock().unwrap();
        (g.0, g.1.len())
    };
    let index = match key {
        keys::MonitorKey::Pick(i) => i as usize,
        keys::MonitorKey::Prev => crate::monitors::cycle(current, count, -1),
        keys::MonitorKey::Next => crate::monitors::cycle(current, count, 1),
    };
    log!("asking for display {} of {count} ({key:?})", index + 1);
    select_monitor_index(index);
}

pub fn set_stream(size: (u32, u32)) {
    if let Some(s) = STATE.get() {
        let mut stream = s.stream.lock().unwrap();
        if *stream == size {
            return;
        }
        *stream = size;
        drop(stream);
        log!("stream now {}x{}", size.0, size.1);
        cursor_changed();
    }
}

pub fn stream_size() -> (u32, u32) {
    STATE.get().map_or((1, 1), |s| *s.stream.lock().unwrap())
}

pub fn remote_cursor(m: Msg) {
    let mut g = CURSORS.lock().unwrap();
    let c = g.get_or_insert_with(Cursors::default);
    match m {
        Msg::CursorShape { id, image } => {
            if !image.valid() {
                return;
            }
            if c.shapes.len() >= 512 {
                c.shapes.clear();
            }
            c.shapes.insert(id, image);
            c.current = Some(id);
            c.hidden = false;
        }
        Msg::CursorUse { id } => {
            c.current = Some(id);
            c.hidden = false;
        }
        Msg::CursorHidden => c.hidden = true,
        _ => return,
    }
    c.generation += 1;
    drop(g);
    cursor_changed();
}

pub fn name() -> String {
    STATE.get().map(|s| s.title.lock().unwrap().clone()).unwrap_or_default()
}

pub fn monitors() -> (usize, usize) {
    let m = MONITORS.lock().unwrap();
    (m.0, m.1.len())
}

pub fn input() -> bool {
    STATE.get().is_some_and(|s| s.input)
}

pub fn send_sas() {
    send_input(Msg::ReleaseAll);
    send_ctrl(Msg::SendSas);
}

pub fn send_chord(scans: &[u16]) {
    send_input(Msg::ReleaseAll);
    for &scan in scans {
        send_input(Msg::Key { scan, down: true });
    }
    for &scan in scans.iter().rev() {
        send_input(Msg::Key { scan, down: false });
    }
}

pub fn disconnect() {
    send_input(Msg::ReleaseAll);
    close();
}

pub fn release_remote_keys() {
    send_input(Msg::ReleaseAll);
}

pub fn release_mouse_capture() {
    game_mouse::release();
}

pub fn captured() -> bool {
    input() && CAPTURED.load(Ordering::Acquire)
}

pub(crate) fn init_state(state: Arc<WindowState>) -> Result<()> {
    STATE.set(state).map_err(|_| anyhow!("the session window was already made"))
}

pub fn is_closed() -> bool {
    STATE.get().is_some_and(|s| s.closed.load(Ordering::Acquire))
}

pub fn reset_session_monitor_dpi() {
    PENDING_MONITOR_DPI.lock().unwrap().clear();
    SESSION_MONITOR_DPI.lock().unwrap().clear();
}

pub(crate) fn active_monitor_dpi(monitor_id: &str, pref: &crate::quality::VdisplayPref) -> u16 {
    if let Some(&dpi) = SESSION_MONITOR_DPI.lock().unwrap().get(monitor_id) {
        return dpi;
    }
    if pref.remember_monitor_dpi {
        pref.monitor_dpi.get(monitor_id).copied().unwrap_or(0)
    } else {
        0
    }
}

fn apply_set_monitor_dpi(
    sess: &mut HashMap<String, u16>,
    pref: &mut crate::quality::VdisplayPref,
    monitor_id: &str,
    dpi_percent: u16,
) {
    if dpi_percent == 0 {
        sess.remove(monitor_id);
        pref.monitor_dpi.remove(monitor_id);
    } else {
        sess.insert(monitor_id.to_string(), dpi_percent);
        if pref.remember_monitor_dpi {
            pref.monitor_dpi.insert(monitor_id.to_string(), dpi_percent);
        }
    }
}

fn apply_toggle_remember_monitor_dpi(
    sess: &mut HashMap<String, u16>,
    pref: &mut crate::quality::VdisplayPref,
    next_on: bool,
) {
    pref.remember_monitor_dpi = next_on;
    if next_on {
        for (id, &dpi) in sess.iter() {
            if dpi != 0 {
                pref.monitor_dpi.insert(id.clone(), dpi);
            }
        }
    } else {
        for (id, &dpi) in &pref.monitor_dpi {
            if dpi != 0 {
                sess.entry(id.clone()).or_insert(dpi);
            }
        }
        pref.monitor_dpi.clear();
    }
}

pub fn toggle_remember_monitor_dpi() -> bool {
    let Some(dev) = crate::quality::current_device_id() else {
        return false;
    };
    let mut next_on = false;
    let mut sess = SESSION_MONITOR_DPI.lock().unwrap();
    crate::quality::save_vdisp_pref(&dev, |p| {
        next_on = !p.remember_monitor_dpi;
        apply_toggle_remember_monitor_dpi(&mut sess, p, next_on);
    });
    drop(sess);
    crate::toolbar::refresh();
    next_on
}

pub fn set_monitor_dpi(monitor_id: String, dpi_percent: u16) {
    if !input() {
        return;
    }
    let (current, mirrored) = {
        let (idx, list) = &*MONITORS.lock().unwrap();
        let Some(m) = list.get(*idx).filter(|m| m.id == monitor_id) else {
            return;
        };
        if dpi_percent != 0 && !supports_dpi(m, dpi_percent) {
            return;
        }
        (m.dpi_percent, m.dpi_min_percent == 0)
    };
    let mut pending = PENDING_MONITOR_DPI.lock().unwrap();
    pending.remove(&monitor_id);
    if dpi_percent == 0 || dpi_percent == current {
        remember_confirmed_dpi(&monitor_id, dpi_percent);
    } else {
        pending.insert(monitor_id.clone(), dpi_percent);
    }
    if !mirrored && !try_send_ctrl(Msg::SetMonitorDpi { monitor_id: monitor_id.clone(), dpi_percent }) {
        pending.remove(&monitor_id);
    }
}

fn remember_confirmed_dpi(id: &str, dpi: u16) {
    let Some(dev) = crate::quality::current_device_id() else {
        return;
    };
    let mut sess = SESSION_MONITOR_DPI.lock().unwrap();
    crate::quality::save_vdisp_pref(&dev, |p| apply_set_monitor_dpi(&mut sess, p, id, dpi));
}

pub(crate) fn supports_dpi(m: &MonitorDesc, dpi: u16) -> bool {
    m.dpi_min_percent != 0
        && (m.dpi_min_percent..=m.dpi_max_percent).contains(&dpi)
        && crate::proto::DPI_SCALE_STEPS.contains(&dpi)
}

pub fn vdisplay_memory_supported() -> bool {
    VDISP_MEMORY.lock().unwrap().supported
}

fn apply_vdisplay_memory_event(
    owned: &mut Vec<VdisplayMemoryEntry>,
    remembered: &mut Vec<VdisplaySpec>,
    remember_on: bool,
    event: VdisplayMemoryEvent,
) -> bool {
    match event {
        VdisplayMemoryEvent::Snapshot(entries) => {
            for entry in entries {
                if let Some(existing) = owned.iter_mut().find(|e| e.id.eq_ignore_ascii_case(&entry.id)) {
                    *existing = entry;
                } else {
                    owned.push(entry);
                }
            }
            false
        }
        VdisplayMemoryEvent::Created { id, spec } => {
            if let Some(existing) = owned.iter_mut().find(|e| e.id.eq_ignore_ascii_case(&id)) {
                existing.spec = spec;
                return false;
            }
            let before = remembered.len();
            let mut saved_index = None;
            if remember_on {
                saved_index = remembered
                    .iter()
                    .enumerate()
                    .filter(|(i, s)| {
                        (s.width, s.height, s.hz) == (spec.width, spec.height, spec.hz)
                            && !owned.iter().any(|e| e.saved_index == Some(*i as u8))
                    })
                    .min_by_key(|(_, s)| s.dpi_percent != spec.dpi_percent)
                    .map(|(i, _)| i as u8);
                if saved_index.is_none() && before < MAX_REMEMBERED_VDISPLAYS {
                    saved_index = Some(before as u8);
                    remembered.push(spec);
                }
            }
            owned.push(VdisplayMemoryEntry { id, spec, saved_index });
            remembered.len() != before
        }
        VdisplayMemoryEvent::Closed { id } => {
            let Some(pos) = owned.iter().position(|e| e.id.eq_ignore_ascii_case(&id)) else {
                return false;
            };
            let removed = owned.remove(pos);
            if !remember_on {
                return false;
            }
            let Some(rm_idx) = removed.saved_index.map(usize::from).filter(|&i| i < remembered.len()) else {
                return false;
            };
            remembered.remove(rm_idx);
            for e in owned.iter_mut() {
                if let Some(si) = &mut e.saved_index
                    && usize::from(*si) > rm_idx
                {
                    *si -= 1;
                }
            }
            true
        }
    }
}

fn apply_toggle_remember_vdisplays(
    owned: &mut [VdisplayMemoryEntry],
    remembered: &mut Vec<VdisplaySpec>,
    next_on: bool,
) {
    if next_on {
        *remembered = owned.iter().take(MAX_REMEMBERED_VDISPLAYS).map(|e| e.spec).collect();
        for (i, e) in owned.iter_mut().enumerate() {
            e.saved_index = (i < MAX_REMEMBERED_VDISPLAYS).then_some(i as u8);
        }
    }
}

pub fn on_vdisplay_memory(event: VdisplayMemoryEvent) {
    let mut g = VDISP_MEMORY.lock().unwrap();
    if matches!(event, VdisplayMemoryEvent::Snapshot(_)) {
        g.supported = true;
    }
    let remember_on = crate::quality::remember_vdisplays();
    let mut remembered = crate::quality::remembered_vdisplays();
    if apply_vdisplay_memory_event(&mut g.owned, &mut remembered, remember_on, event) {
        crate::quality::set_remembered_vdisplays(remembered);
    }
    drop(g);
    crate::toolbar::refresh();
}

pub fn reset_vdisplay_memory() {
    let mut g = VDISP_MEMORY.lock().unwrap();
    g.supported = false;
    g.owned.clear();
}

pub fn toggle_remember_vdisplays() -> bool {
    let mut g = VDISP_MEMORY.lock().unwrap();
    let next_on = !crate::quality::remember_vdisplays();
    if next_on && !g.supported {
        return false;
    }
    let mut remembered = Vec::new();
    apply_toggle_remember_vdisplays(&mut g.owned, &mut remembered, next_on);
    crate::quality::set_remember_vdisplays(next_on, next_on.then_some(remembered));
    drop(g);
    crate::toolbar::refresh();
    next_on
}

pub fn enable_lock_keys(enabled: bool) {
    if enabled {
        send_cmd(WinCmd::SyncLockKeys);
    }
}

pub(crate) const START_GRACE: Duration = Duration::from_secs(120);

// Only a private launch waits for a picture. The preparation worker owns the listener
// for exactly that wait; --parent carries its address to the spawned child.
thread_local! {
    static READY_LISTENER: RefCell<Option<(isize, UnixListener)>> = const { RefCell::new(None) };
}
static READY_PARENT: OnceLock<isize> = OnceLock::new();

fn ready_address(parent: isize) -> std::io::Result<SocketAddr> {
    SocketAddr::from_abstract_name(format!("remote-control.popout-ready.{parent}"))
}

pub fn set_parent(parent: isize) {
    if parent != 0 {
        let _ = READY_PARENT.set(parent);
    }
}

pub(crate) fn notify_first_present() {
    if let Some(&parent) = READY_PARENT.get()
        && let Err(e) = ready_address(parent).and_then(|addr| UnixStream::connect_addr(&addr))
    {
        log!("notify popout first present: {e}");
    }
}

fn ready_from(listener: &UnixListener, pid: u32) -> bool {
    let Ok((stream, _)) = listener.accept() else { return false };
    // SO_PEERCRED identifies the connecting process, not a PID supplied by it.
    let mut cred = std::mem::MaybeUninit::<libc::ucred>::uninit();
    let mut len = size_of::<libc::ucred>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, cred.as_mut_ptr().cast(), &mut len)
    };
    rc == 0 && unsafe { cred.assume_init() }.pid as u32 == pid
}

pub fn set_detached(display: &str) {
    let _ = DETACHED_DISPLAY.set(display.to_owned());
}

pub fn detached() -> bool {
    DETACHED_DISPLAY.get().is_some()
}

pub fn pinned_display() -> Option<String> {
    DETACHED_DISPLAY.get().cloned()
}

pub fn this_window() -> isize {
    READY_LISTENER.with_borrow(|slot| slot.as_ref().map_or(0, |(parent, _)| *parent))
}

pub fn track_detached(display: String, child: Child, pipe: Pipe) {
    let mut map = DETACHED_CHILDREN.lock().unwrap();
    map.retain(|_, entry| entry.child.try_wait().ok().flatten().is_none());
    // Only private pop-outs wait on READY_LISTENER (`this_window() != 0`);
    // ordinary pop-outs don't report readiness back and should not stay "Opening".
    map.insert(display, TrackedChild { child, _pipe: pipe, shown: this_window() == 0, failed: false });
}

pub fn tracked_child(display: &str) -> Option<u32> {
    let mut map = DETACHED_CHILDREN.lock().unwrap();
    map.retain(|_, entry| entry.child.try_wait().ok().flatten().is_none());
    map.get(display).map(|entry| entry.child.id())
}

pub fn focus_tracked_child(_pid: u32, _display: &str) {}

pub fn opening_ids() -> Vec<String> {
    let mut map = DETACHED_CHILDREN.lock().unwrap();
    let mut newly_failed = Vec::new();
    map.retain(|display, entry| match entry.child.try_wait() {
        Ok(None) => true,
        Ok(Some(code)) => {
            if !code.success() && !entry.shown {
                newly_failed.push(display.clone());
            }
            false
        }
        Err(_) => false,
    });
    let opening = map
        .iter()
        .filter(|(_, entry)| !entry.shown && !entry.failed)
        .map(|(display, _)| display.clone())
        .collect();
    drop(map);
    if !newly_failed.is_empty() {
        let now = Instant::now();
        let mut f = DETACHED_FAILED.lock().unwrap();
        for display in newly_failed {
            f.push((display, now));
        }
    }
    opening
}

pub fn failed_ids() -> Vec<String> {
    let mut f = DETACHED_FAILED.lock().unwrap();
    f.retain(|(_, at)| at.elapsed() < FAILED_SHOW);
    f.iter().map(|(d, _)| d.clone()).collect()
}

pub fn preparing_display(
    _label: &str,
    open: impl FnOnce(&dyn Fn() -> bool) -> Result<()>,
) -> Result<()> {
    let parent = (getrandom::u64().map_err(|e| anyhow!("popout readiness address: {e}"))? as isize
        & isize::MAX) | 1;
    let listener = UnixListener::bind_addr(&ready_address(parent)?)?;
    listener.set_nonblocking(true)?;
    READY_LISTENER.replace(Some((parent, listener)));
    let result = open(&is_closed);
    READY_LISTENER.take();
    result
}

pub fn show_popout_error(_label: &str, message: String) {
    set_vdisplay_error(message);
}

pub fn starting_child_shown(pid: u32) -> Option<bool> {
    let mut map = DETACHED_CHILDREN.lock().unwrap();
    let entry = map.values_mut().find(|e| e.child.id() == pid)?;
    if entry.failed || !matches!(entry.child.try_wait(), Ok(None)) {
        return None;
    }
    let shown = READY_LISTENER.with_borrow(|slot| {
        slot.as_ref().is_some_and(|(_, listener)| ready_from(listener, pid))
    });
    if shown {
        entry.shown = true;
    }
    Some(shown)
}

pub fn cancel_starting_child(pid: u32) {
    let mut map = DETACHED_CHILDREN.lock().unwrap();
    map.retain(|_, entry| {
        if entry.child.id() == pid {
            let _ = entry.child.kill();
            let _ = entry.child.wait();
            false
        } else {
            true
        }
    });
}

pub fn mark_failed(display: &str) {
    if let Some(entry) = DETACHED_CHILDREN.lock().unwrap().get_mut(display) {
        entry.failed = true;
    }
    DETACHED_FAILED.lock().unwrap().push((display.to_string(), Instant::now()));
}

pub fn close_all_detached(timeout: Duration) {
    let mut children: Vec<TrackedChild> =
        DETACHED_CHILDREN.lock().unwrap().drain().map(|(_, v)| v).collect();
    if children.is_empty() {
        return;
    }
    // Dropping `_pipe` signals EOF on child stdin so popout children shut down cleanly.
    let mut procs: Vec<Child> = children.drain(..).map(|t| t.child).collect();
    let deadline = Instant::now() + timeout;
    loop {
        procs.retain_mut(|c| c.try_wait().ok().flatten().is_none());
        if procs.is_empty() || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    for mut c in procs {
        let _ = c.kill();
        let _ = c.wait();
    }
}

pub(crate) mod game_mouse {
    use super::*;

    static ACTIVE: AtomicBool = AtomicBool::new(false);
    static CONNECTED: AtomicBool = AtomicBool::new(false);
    static HINT_STREAM: AtomicU32 = AtomicU32::new(1);

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) enum AutoAction {
        #[default]
        None,
        StartAuto,
        Stop,
    }

    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub(super) struct AutoState {
        pub(super) remote_want: bool,
        pub(super) auto_suppressed: bool,
        pub(super) manual: bool,
        pub(super) rearm_on_click: bool,
    }

    impl AutoState {
        pub(super) fn on_remote(&mut self, want: bool, is_active: bool) -> AutoAction {
            if want {
                self.remote_want = true;
                if self.should_sync_auto(is_active) {
                    AutoAction::StartAuto
                } else {
                    AutoAction::None
                }
            } else {
                self.remote_want = false;
                self.auto_suppressed = false;
                if is_active && !self.manual {
                    AutoAction::Stop
                } else {
                    AutoAction::None
                }
            }
        }

        pub(super) fn on_manual_start(&mut self, is_active: bool) {
            self.rearm_on_click = false;
            self.auto_suppressed = false;
            if is_active {
                self.manual = true;
            }
        }

        pub(super) fn on_manual_release(&mut self, release_input: bool, is_active: bool) {
            self.rearm_on_click =
                release_input && (is_active || self.remote_want || self.rearm_on_click);
            if self.remote_want {
                self.auto_suppressed = true;
            }
        }

        pub(super) fn take_rearm(&mut self) -> bool {
            if !self.rearm_on_click {
                return false;
            }
            self.rearm_on_click = false;
            self.auto_suppressed = false;
            true
        }

        pub(super) fn on_stop(&mut self) {
            self.manual = false;
        }

        pub(super) fn on_reset(&mut self) {
            *self = Self::default();
        }

        pub(super) fn should_sync_auto(&self, is_active: bool) -> bool {
            self.remote_want && !self.auto_suppressed && !self.rearm_on_click && !is_active
        }
    }

    pub(crate) fn active() -> bool {
        ACTIVE.load(Ordering::Acquire)
    }

    pub(super) fn is_connected() -> bool {
        CONNECTED.load(Ordering::Acquire)
    }

    pub(super) fn set_active_flag(on: bool) {
        ACTIVE.store(on, Ordering::Release);
    }

    pub(crate) fn toggle() {
        send_cmd(WinCmd::ToggleGameMouse);
    }

    pub(crate) fn request_start() {
        send_cmd(WinCmd::SetGameMouse(true));
    }

    pub(crate) fn release() {
        send_cmd(WinCmd::SetGameMouse(false));
    }

    pub(crate) fn accepts_motion(relative: bool, tick: Option<u32>, now: u64) -> bool {
        let on = active();
        if relative != on {
            return false;
        }
        tick.is_none_or(|t| u64::from((now as u32).wrapping_sub(t)) <= now)
    }

    pub(crate) fn connected(on: bool) {
        CONNECTED.store(on, Ordering::Release);
        if !on {
            send_cmd(WinCmd::GameMouseReset);
        }
    }

    pub(crate) fn begin_hint_stream() -> u32 {
        HINT_STREAM.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(crate) fn remote_hint(stream: u32, want: bool) {
        if stream != HINT_STREAM.load(Ordering::Acquire) || !CONNECTED.load(Ordering::Acquire) {
            return;
        }
        send_cmd(WinCmd::RemoteGameMouseHint(want));
    }
}

// ---------------------------------------------------------------------------
// Letterbox geometry and pointer mapping
// ---------------------------------------------------------------------------

/// Computes the aspect-preserving letterbox rect `[x, y, w, h]` in physical pixels.
fn letterbox_rect(container: [f32; 4], src: (u32, u32)) -> [f32; 4] {
    let [cx, cy, cw, ch] = container;
    if cw <= 0.0 || ch <= 0.0 || src.0 == 0 || src.1 == 0 {
        return [cx, cy, cw.max(0.0), ch.max(0.0)];
    }
    let sw = src.0 as f32;
    let sh = src.1 as f32;
    let scale = (cw / sw).min(ch / sh);
    let dw = (sw * scale).round().clamp(1.0, cw);
    let dh = (sh * scale).round().clamp(1.0, ch);
    let dx = cx + ((cw - dw) * 0.5).floor();
    let dy = cy + ((ch - dh) * 0.5).floor();
    [dx, dy, dw, dh]
}

/// Maps a physical-pixel cursor position against the physical letterbox rect to `(0..=65535, 0..=65535)`.
fn map_physical_pointer(pos: (f64, f64), video_rect: [f32; 4]) -> Option<(u16, u16)> {
    let [vx, vy, vw, vh] = video_rect;
    if vw <= 0.0 || vh <= 0.0 {
        return None;
    }
    let rx = (pos.0 as f32 - vx) / vw;
    let ry = (pos.1 as f32 - vy) / vh;
    if !(0.0..=1.0).contains(&rx) || !(0.0..=1.0).contains(&ry) {
        return None;
    }
    let x = (rx.clamp(0.0, 1.0) * 65535.0).round() as u16;
    let y = (ry.clamp(0.0, 1.0) * 65535.0).round() as u16;
    Some((x, y))
}

// ---------------------------------------------------------------------------
// Single-pass wgpu + egui-wgpu presenter
// ---------------------------------------------------------------------------

struct VideoGpu {
    pipeline: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    sampler_nearest: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    t_y: wgpu::Texture,
    t_u_or_uv: wgpu::Texture,
    t_v: wgpu::Texture,
    t_cursor: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    srgb_target: bool,
    src_size: (u32, u32),
    format: PixelFormat,
    full_range: bool,
    frame_epoch: Option<u64>,
    cursor_gen: u64,
    cursor_size: (u32, u32),
    cursor_disp_size: (u32, u32),
    cursor_hotspot: (i32, i32),
    cursor_visible: bool,
    cursor_hidden: bool,
    cursor_nearest: bool,
}

impl VideoGpu {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("linux video.wgsl"),
            source: wgpu::ShaderSource::Wgsl(VIDEO_WGSL.into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("video pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(target_format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let bgl = pipeline.get_bind_group_layout(0);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("video linear sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let sampler_nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("cursor nearest sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("video uniforms"),
            size: std::mem::size_of::<VideoUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let t_y = make_tex(device, "y", 1, 1, wgpu::TextureFormat::R8Unorm).expect("1x1 y tex");
        let t_u_or_uv =
            make_tex(device, "u_or_uv", 1, 1, wgpu::TextureFormat::R8Unorm).expect("1x1 uv tex");
        let t_v = make_tex(device, "v", 1, 1, wgpu::TextureFormat::R8Unorm).expect("1x1 v tex");
        let t_cursor =
            make_tex(device, "cursor", 1, 1, wgpu::TextureFormat::Rgba8Unorm).expect("1x1 cursor");
        queue.write_texture(
            t_cursor.as_image_copy(),
            &[0u8, 0, 0, 0],
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: None },
            t_cursor.size(),
        );
        let bind_group = make_bind_group(
            device,
            &bgl,
            &uniform_buf,
            &sampler,
            &sampler,
            &t_y,
            &t_u_or_uv,
            &t_v,
            &t_cursor,
        );
        Self {
            pipeline,
            bgl,
            sampler,
            sampler_nearest,
            uniform_buf,
            t_y,
            t_u_or_uv,
            t_v,
            t_cursor,
            bind_group,
            srgb_target: target_format.is_srgb(),
            src_size: (1, 1),
            format: PixelFormat::I420,
            full_range: false,
            frame_epoch: None,
            cursor_gen: 0,
            cursor_size: (1, 1),
            cursor_disp_size: (1, 1),
            cursor_hotspot: (0, 0),
            cursor_visible: false,
            cursor_hidden: false,
            cursor_nearest: false,
        }
    }

    fn upload_picture(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, pic: &Picture, epoch: u64) -> bool {
        let (w, h) = (pic.width, pic.height);
        let max_dim = device.limits().max_texture_dimension_2d;
        if w == 0 || h == 0 || w > max_dim || h > max_dim {
            if w > max_dim || h > max_dim {
                log!("dropping oversized video frame {w}x{h} (max_texture_dimension_2d={max_dim})");
            }
            return false;
        }
        let cw = w.div_ceil(2);
        let ch = h.div_ceil(2);
        let need_realloc = self.frame_epoch.is_none()
            || self.src_size != (w, h)
            || self.format != pic.format;
        if need_realloc {
            let Some(t_y) = make_tex(device, "y", w, h, wgpu::TextureFormat::R8Unorm) else {
                return false;
            };
            let (t_u_or_uv, t_v) = match pic.format {
                PixelFormat::Nv12 => {
                    let Some(uv) = make_tex(device, "uv", cw, ch, wgpu::TextureFormat::Rg8Unorm)
                    else {
                        return false;
                    };
                    let Some(v) = make_tex(device, "v_dummy", 1, 1, wgpu::TextureFormat::R8Unorm)
                    else {
                        return false;
                    };
                    (uv, v)
                }
                PixelFormat::I420 => {
                    let Some(u) = make_tex(device, "u", cw, ch, wgpu::TextureFormat::R8Unorm) else {
                        return false;
                    };
                    let Some(v) = make_tex(device, "v", cw, ch, wgpu::TextureFormat::R8Unorm) else {
                        return false;
                    };
                    (u, v)
                }
            };
            self.t_y = t_y;
            self.t_u_or_uv = t_u_or_uv;
            self.t_v = t_v;
            self.src_size = (w, h);
            self.format = pic.format;
            self.rebuild_bind_group(device);
        }
        self.full_range = pic.full_range;
        self.frame_epoch = Some(epoch);

        let (y_data, y_stride) = pic.plane(0);
        write_plane(queue, &self.t_y, y_data, y_stride);
        let (u_data, u_stride) = pic.plane(1);
        write_plane(queue, &self.t_u_or_uv, u_data, u_stride);
        if pic.format == PixelFormat::I420 {
            let (v_data, v_stride) = pic.plane(2);
            write_plane(queue, &self.t_v, v_data, v_stride);
        }
        true
    }

    fn sync_cursor(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let snapshot = {
            let g = CURSORS.lock().unwrap();
            g.as_ref().and_then(|c| {
                (c.generation != self.cursor_gen).then(|| (c.generation, c.choice()))
            })
        };
        let Some((generation, choice)) = snapshot else {
            return;
        };
        self.cursor_gen = generation;
        match choice {
            CursorChoice::Hidden => {
                self.cursor_visible = false;
                self.cursor_hidden = true;
            }
            CursorChoice::Arrow => {
                self.cursor_visible = false;
                self.cursor_hidden = false;
            }
            CursorChoice::Image(img) => {
                let ov = cursor_to_rgba(&img);
                let (w, h) = (ov.width, ov.height);
                let mut rebind = false;
                if self.t_cursor.width() != w || self.t_cursor.height() != h {
                    let Some(tex) =
                        make_tex(device, "cursor", w, h, wgpu::TextureFormat::Rgba8Unorm)
                    else {
                        log!("dropping oversized cursor texture {w}x{h}");
                        self.cursor_visible = false;
                        self.cursor_hidden = false;
                        return;
                    };
                    self.t_cursor = tex;
                    rebind = true;
                }
                if self.cursor_nearest != ov.nearest {
                    self.cursor_nearest = ov.nearest;
                    rebind = true;
                }
                if rebind {
                    self.rebuild_bind_group(device);
                }
                queue.write_texture(
                    self.t_cursor.as_image_copy(),
                    &ov.rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: None,
                    },
                    self.t_cursor.size(),
                );
                let (disp_w, disp_h) = img.display_size();
                self.cursor_size = (w, h);
                self.cursor_disp_size = (u32::from(disp_w).max(1), u32::from(disp_h).max(1));
                self.cursor_hotspot = (img.hot_x as i32, img.hot_y as i32);
                self.cursor_visible = true;
                self.cursor_hidden = false;
            }
        }
    }

    fn update_uniforms(
        &self,
        queue: &wgpu::Queue,
        dst_rect: [f32; 4],
        local_cursor_pos: Option<(f64, f64)>,
        game_mouse: bool,
    ) {
        let cursor_rect = if !game_mouse && self.cursor_visible {
            let pos = local_cursor_pos.or_else(|| {
                HOST_CURSOR.lock().unwrap().map(|(hx, hy)| {
                    (
                        dst_rect[0] as f64 + (hx as f64 / 65535.0) * dst_rect[2] as f64,
                        dst_rect[1] as f64 + (hy as f64 / 65535.0) * dst_rect[3] as f64,
                    )
                })
            });
            pos.map(|(cx, cy)| {
                let (current, list) = monitors_list();
                let stream_w = self.src_size.0.max(1) as f32;
                let stream_h = self.src_size.1.max(1) as f32;
                let stream_aspect = stream_w / stream_h;
                let (desktop_w, desktop_h) = list
                    .get(current)
                    .map(|m| (m.width, m.height))
                    .filter(|&(mw, mh)| mw > 0 && mh > 0)
                    .filter(|&(mw, mh)| {
                        let ma = mw as f32 / mh as f32;
                        (ma - stream_aspect).abs() <= stream_aspect * 0.03
                    })
                    .map_or((stream_w, stream_h), |(mw, mh)| (mw as f32, mh as f32));
                let sx = dst_rect[2] / desktop_w;
                let sy = dst_rect[3] / desktop_h;
                let cw = (self.cursor_disp_size.0 as f32 * sx).round().max(4.0);
                let ch = (self.cursor_disp_size.1 as f32 * sy).round().max(4.0);
                let hot_x = (self.cursor_hotspot.0 as f32 * cw / self.cursor_size.0.max(1) as f32).round();
                let hot_y = (self.cursor_hotspot.1 as f32 * ch / self.cursor_size.1.max(1) as f32).round();
                [(cx as f32).round() - hot_x, (cy as f32).round() - hot_y, cw, ch]
            })
        } else {
            None
        };
        let mut uniforms = VideoUniforms::new(
            self.src_size,
            (self.t_y.width(), self.t_y.height()),
            (self.t_u_or_uv.width(), self.t_u_or_uv.height()),
            dst_rect,
            self.format,
            self.full_range,
            cursor_rect,
        );
        if self.srgb_target {
            uniforms.flags |= VIDEO_FLAG_SRGB_TARGET;
        }
        queue.write_buffer(&self.uniform_buf, 0, uniforms.as_bytes());
    }

    fn rebuild_bind_group(&mut self, device: &wgpu::Device) {
        let cursor_sampler = if self.cursor_nearest { &self.sampler_nearest } else { &self.sampler };
        self.bind_group = make_bind_group(
            device,
            &self.bgl,
            &self.uniform_buf,
            &self.sampler,
            cursor_sampler,
            &self.t_y,
            &self.t_u_or_uv,
            &self.t_v,
            &self.t_cursor,
        );
    }
}

fn make_tex(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> Option<wgpu::Texture> {
    let max_dim = device.limits().max_texture_dimension_2d;
    if width == 0 || height == 0 || width > max_dim || height > max_dim {
        return None;
    }
    Some(device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    }))
}

fn write_plane(queue: &wgpu::Queue, tex: &wgpu::Texture, data: &[u8], stride: u32) {
    queue.write_texture(
        tex.as_image_copy(),
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(stride),
            rows_per_image: None,
        },
        tex.size(),
    );
}

#[allow(clippy::too_many_arguments)]
fn make_bind_group(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    cursor_sampler: &wgpu::Sampler,
    t_y: &wgpu::Texture,
    t_u_or_uv: &wgpu::Texture,
    t_v: &wgpu::Texture,
    t_cursor: &wgpu::Texture,
) -> wgpu::BindGroup {
    let vy = t_y.create_view(&Default::default());
    let vu = t_u_or_uv.create_view(&Default::default());
    let vv = t_v.create_view(&Default::default());
    let vc = t_cursor.create_view(&Default::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("video bind group"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&vy) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&vu) },
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(&vv) },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&vc) },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::Sampler(cursor_sampler),
            },
        ],
    })
}

const WINDOW_CORNER_RADIUS_PT: f32 = 12.0;

const WINDOW_FRAME_WGSL: &str = r#"
struct FrameUniforms {
    rect_info: vec4<f32>,
    target_info: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: FrameUniforms;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 3.0, -1.0),
        vec2<f32>(-1.0,  3.0),
    );
    var out: VsOut;
    let xy = p[idx];
    out.pos = vec4<f32>(xy, 0.0, 1.0);
    out.uv = vec2<f32>(xy.x * 0.5 + 0.5, 0.5 - xy.y * 0.5);
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(lo, hi, c > vec3<f32>(0.04045));
}

fn rounded_rect_sdf(pos: vec2<f32>, size: vec2<f32>, radius: f32) -> f32 {
    let half = size * 0.5;
    let r = min(max(radius, 0.0), min(half.x, half.y));
    let q = abs(pos - half) - (half - vec2<f32>(r));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_window_rim(i: VsOut) -> @location(0) vec4<f32> {
    if u.rect_info.w > 0.5 {
        discard;
    }
    let sdf = rounded_rect_sdf(i.pos.xy, u.rect_info.xy, u.rect_info.z);
    let w = max(1.0, u.target_info.w * 0.75);
    if sdf > 0.75 || sdf < -(2.0 * w + 0.75) {
        discard;
    }
    let is_light = u.target_info.z > 0.5;
    let outer_band = smoothstep(-w - 0.5, -w + 0.5, sdf) * smoothstep(0.5, -0.5, sdf);
    let outer_a = outer_band * select(0.55, 0.20, is_light);
    let inner_band = smoothstep(-2.0 * w - 0.5, -2.0 * w + 0.5, sdf) * smoothstep(-w + 0.5, -w - 0.5, sdf);
    let top_fade = mix(1.0, 0.48, smoothstep(0.0, 0.28, i.uv.y));
    let vert_fade = mix(top_fade, 0.26, smoothstep(0.72, 1.0, i.uv.y));
    let inner_a = inner_band * select(0.20, 0.85, is_light) * vert_fade;
    let out_a = clamp(outer_a + inner_a * (1.0 - outer_a), 0.0, 1.0);
    if out_a < 1e-4 {
        discard;
    }
    let straight_rgb = vec3<f32>((inner_a * (1.0 - outer_a)) / out_a);
    var out_rgb = straight_rgb;
    if u.target_info.x > 0.5 {
        out_rgb = srgb_to_linear(out_rgb);
    }
    if u.target_info.y > 0.5 {
        out_rgb = out_rgb * out_a;
    }
    return vec4<f32>(out_rgb, out_a);
}

@fragment
fn fs_corner_mask(i: VsOut) -> @location(0) vec4<f32> {
    if u.rect_info.z <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let sdf = rounded_rect_sdf(i.pos.xy, u.rect_info.xy, u.rect_info.z);
    let mask = smoothstep(0.5, -0.5, sdf);
    return vec4<f32>(0.0, 0.0, 0.0, mask);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct WindowFrameUniforms {
    rect_info: [f32; 4],
    target_info: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<WindowFrameUniforms>() == 32);

impl WindowFrameUniforms {
    fn as_bytes(&self) -> &[u8] {
        // SAFETY: `WindowFrameUniforms` is `#[repr(C)]` of `[f32; 4]` fields with no padding.
        unsafe {
            std::slice::from_raw_parts(
                (self as *const Self).cast::<u8>(),
                std::mem::size_of::<Self>(),
            )
        }
    }
}

struct WindowFrameGpu {
    rim_pipeline: wgpu::RenderPipeline,
    rim_bind_group: wgpu::BindGroup,
    mask_pipeline: wgpu::RenderPipeline,
    mask_bind_group: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    srgb_target: bool,
    premultiplied: bool,
}

impl WindowFrameGpu {
    fn new(device: &wgpu::Device, format: wgpu::TextureFormat, premultiplied: bool) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("linux viewer window frame"),
            source: wgpu::ShaderSource::Wgsl(WINDOW_FRAME_WGSL.into()),
        });
        let rim_blend = wgpu::BlendState {
            color: if premultiplied {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                }
            } else {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::SrcAlpha,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                }
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let rim_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewer window rim pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_window_rim"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(rim_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let mask_blend = wgpu::BlendState {
            color: if premultiplied {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::SrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                }
            } else {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                }
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::SrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let mask_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("viewer corner mask pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_corner_mask"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(mask_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewer window frame uniforms"),
            size: std::mem::size_of::<WindowFrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let rim_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer window rim bind group"),
            layout: &rim_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });
        let mask_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer corner mask bind group"),
            layout: &mask_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });
        Self {
            rim_pipeline,
            rim_bind_group,
            mask_pipeline,
            mask_bind_group,
            uniform_buf,
            srgb_target: format.is_srgb(),
            premultiplied,
        }
    }

    fn update(&self, queue: &wgpu::Queue, width: u32, height: u32, corner_radius_px: f32, ppp: f32) {
        let u = WindowFrameUniforms {
            rect_info: [width as f32, height as f32, corner_radius_px, 0.0],
            target_info: [
                if self.srgb_target { 1.0 } else { 0.0 },
                if self.premultiplied { 1.0 } else { 0.0 },
                if theme::light() { 1.0 } else { 0.0 },
                ppp,
            ],
        };
        queue.write_buffer(&self.uniform_buf, 0, u.as_bytes());
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'static>, width: u32, height: u32) {
        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, width, height);
        pass.set_pipeline(&self.rim_pipeline);
        pass.set_bind_group(0, &self.rim_bind_group, &[]);
        pass.draw(0..3, 0..1);
        pass.set_pipeline(&self.mask_pipeline);
        pass.set_bind_group(0, &self.mask_bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

struct GpuState {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    supported_modes: Vec<wgpu::PresentMode>,
    egui_renderer: egui_wgpu::Renderer,
    video: VideoGpu,
    glass: liquid_glass::LiquidGlass,
    window_frame: WindowFrameGpu,
    transparent: bool,
    device_lost: Arc<AtomicBool>,
}

fn pick_present_mode(modes: &[wgpu::PresentMode], fullscreen: bool) -> wgpu::PresentMode {
    if fullscreen && modes.contains(&wgpu::PresentMode::Mailbox) {
        wgpu::PresentMode::Mailbox
    } else if modes.contains(&wgpu::PresentMode::Fifo) {
        wgpu::PresentMode::Fifo
    } else {
        modes.first().copied().unwrap_or(wgpu::PresentMode::AutoVsync)
    }
}

fn should_recreate_surface(is_lost_variant: bool, device_lost: bool) -> bool {
    is_lost_variant || device_lost
}

impl GpuState {
    fn new(
        display: winit::event_loop::OwnedDisplayHandle,
        window: Arc<Window>,
        fullscreen: bool,
    ) -> Result<Self> {
        let size = window.inner_size();
        let (init, config) = init_wgpu(display, &window, wgpu::PowerPreference::HighPerformance, |init| {
            let mut config = init
                .surface
                .get_default_config(&init.adapter, size.width.max(1), size.height.max(1))
                .ok_or_else(|| anyhow!("surface not supported"))?;
            config.format = init.format;
            config.alpha_mode = if init.caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
                wgpu::CompositeAlphaMode::PreMultiplied
            } else if init.caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PostMultiplied) {
                wgpu::CompositeAlphaMode::PostMultiplied
            } else if init.caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Inherit) {
                wgpu::CompositeAlphaMode::Inherit
            } else {
                init.caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto)
            };
            config.present_mode = pick_present_mode(&init.caps.present_modes, fullscreen);
            config.desired_maximum_frame_latency = 1;
            init.surface.configure(&init.device, &config);
            Ok(config)
        })?;
        let info = init.adapter.get_info();
        let transparent = crate::winit_util::surface_transparent(info.backend, config.alpha_mode);
        let premultiplied = !matches!(config.alpha_mode, wgpu::CompositeAlphaMode::PostMultiplied);
        let device_lost = Arc::new(AtomicBool::new(false));
        let lost_flag = Arc::clone(&device_lost);
        init.device.set_device_lost_callback(move |reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                lost_flag.store(true, Ordering::Release);
                log!("Linux viewer GPU device lost ({reason:?}): {message}");
                send_cmd(WinCmd::Repaint);
            }
        });
        let egui_renderer =
            egui_wgpu::Renderer::new(&init.device, init.format, egui_wgpu::RendererOptions::default());
        let video = VideoGpu::new(&init.device, &init.queue, init.format);
        let glass = liquid_glass::LiquidGlass::new(&init.device, init.format);
        let window_frame = WindowFrameGpu::new(&init.device, init.format, premultiplied);
        log!(
            "Linux viewer GPU: {} ({:?}, fallback={}, present={:?}, alpha={:?}, transparent={})",
            info.name,
            info.backend,
            init.fallback,
            config.present_mode,
            config.alpha_mode,
            transparent
        );
        Ok(Self {
            surface: init.surface,
            device: init.device,
            queue: init.queue,
            config,
            supported_modes: init.caps.present_modes,
            egui_renderer,
            video,
            glass,
            window_frame,
            transparent,
            device_lost,
        })
    }

    fn is_device_lost(&self) -> bool {
        self.device_lost.load(Ordering::Acquire)
    }

    fn reconfigure(&mut self, w: u32, h: u32, fullscreen: bool) {
        let w = w.max(1);
        let h = h.max(1);
        let mode = pick_present_mode(&self.supported_modes, fullscreen);
        if self.config.width == w && self.config.height == h && self.config.present_mode == mode {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.config.present_mode = mode;
        self.surface.configure(&self.device, &self.config);
    }

    /// Single-pass render: video quad (`video.wgsl`) + egui toolbar/capsule in the same render pass.
    /// When `ENABLE_LIQUID_GLASS && !glass_rects.is_empty()`, renders video to a cached offscreen
    /// texture, blits to swapchain, composites the Liquid Glass backdrop, then renders egui.
    #[allow(clippy::too_many_arguments)]
    fn paint_single_pass(
        &mut self,
        window: &Window,
        frame: wgpu::SurfaceTexture,
        video_rect: [f32; 4],
        local_cursor_pos: Option<(f64, f64)>,
        game_mouse: bool,
        fullscreen: bool,
        maximized: bool,
        ppp: f32,
        textures: &egui::TexturesDelta,
        prims: &[egui::epaint::ClippedPrimitive],
        glass_rects: &[toolbar::GlassRect],
    ) {
        for (id, delta) in &textures.set {
            self.egui_renderer.update_texture(&self.device, &self.queue, *id, delta);
        }
        if self.video.frame_epoch.is_some() {
            self.video.update_uniforms(&self.queue, video_rect, local_cursor_pos, game_mouse);
        }
        let corner_radius_px = if !fullscreen && !maximized && self.transparent {
            WINDOW_CORNER_RADIUS_PT * ppp
        } else {
            0.0
        };
        if corner_radius_px > 0.0 {
            self.window_frame.update(
                &self.queue,
                self.config.width,
                self.config.height,
                corner_radius_px,
                ppp,
            );
        }

        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ppp,
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("linux viewer single-pass"),
        });
        let extra =
            self.egui_renderer.update_buffers(&self.device, &self.queue, &mut enc, prims, &screen);

        let clear_color = wgpu::Color { r: 0.03, g: 0.035, b: 0.045, a: 1.0 };
        let use_glass = ENABLE_LIQUID_GLASS && !glass_rects.is_empty();

        if use_glass {
            let rect_count = self.glass.prepare(
                &self.device,
                &self.queue,
                self.config.width,
                self.config.height,
                ppp,
                theme::light(),
                glass_rects,
            );
            if let Some(backdrop_view) = self.glass.backdrop_view() {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("viewer video offscreen pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: backdrop_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                if self.video.frame_epoch.is_some() {
                    pass.set_viewport(
                        0.0,
                        0.0,
                        self.config.width as f32,
                        self.config.height as f32,
                        0.0,
                        1.0,
                    );
                    pass.set_pipeline(&self.video.pipeline);
                    pass.set_bind_group(0, &self.video.bind_group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
            self.glass.blur_horizontal(&mut enc, rect_count);
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewer glass+egui pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            self.glass.render(&mut pass, self.config.width, self.config.height, rect_count);
            self.egui_renderer.render(&mut pass, prims, &screen);
            if corner_radius_px > 0.0 {
                self.window_frame.draw(&mut pass, self.config.width, self.config.height);
            }
        } else {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewer video+egui pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            if self.video.frame_epoch.is_some() {
                pass.set_viewport(
                    0.0,
                    0.0,
                    self.config.width as f32,
                    self.config.height as f32,
                    0.0,
                    1.0,
                );
                pass.set_pipeline(&self.video.pipeline);
                pass.set_bind_group(0, &self.video.bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            self.egui_renderer.render(&mut pass, prims, &screen);
            if corner_radius_px > 0.0 {
                self.window_frame.draw(&mut pass, self.config.width, self.config.height);
            }
        }

        self.queue.submit(extra.into_iter().chain([enc.finish()]));
        window.pre_present_notify();
        frame.present();
        for id in &textures.free {
            self.egui_renderer.free_texture(id);
        }
    }
}

// ---------------------------------------------------------------------------
// winit ApplicationHandler
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum TouchTarget { Chrome, Remote, Ignored }

fn accumulate_wheel(rem: &mut (f64, f64), delta: MouseScrollDelta, scale: f64) -> (i16, i16) {
    let (add_x, add_y) = match delta {
        MouseScrollDelta::LineDelta(x, y) => (-f64::from(x) * 120.0, f64::from(y) * 120.0),
        MouseScrollDelta::PixelDelta(PhysicalPosition { x, y }) => {
            let s = if scale > 0.0 { scale } else { 1.0 };
            (-x / s * 2.5, y / s * 2.5)
        }
    };
    let fx = rem.0 + add_x;
    let fy = rem.1 + add_y;
    let ix = fx.trunc();
    let iy = fy.trunc();
    *rem = (fx - ix, fy - iy);
    (ix as i16, iy as i16)
}

struct ActiveViewer {
    // Declared before `window` so `smithay_clipboard::Clipboard` drops while `wl_display` is still valid.
    _wayland_clipboard: Option<crate::clipboard::WaylandClipboardGuard>,
    window: Arc<Window>,
    ctx: egui::Context,
    egui_state: egui_winit::State,
    gpu: GpuState,
    toolbar: ToolbarUi,
    router: KeyRouter,
    mod_swap: crate::keys::ModSwapLatch,
    modifiers: ModifiersState,
    cursor_phys: Option<(f64, f64)>,
    video_rect_phys: [f32; 4],
    fullscreen: bool,
    minimize_requested: bool,
    game_mouse: bool,
    game_auto: game_mouse::AutoState,
    local_cursor_visible: bool,
    chrome_buttons: u8,
    remote_buttons: u8,
    local_keys: std::collections::HashSet<PhysicalKey>,
    touch: Option<(u64, TouchTarget)>,
    rel_rem: (f64, f64),
    wheel_rem: (f64, f64),
    esc_down_at: Option<Instant>,
    next_repaint: Option<Instant>,
}

struct ViewerApp {
    proxy: EventLoopProxy<WinCmd>,
    active: Option<ActiveViewer>,
    error: Option<anyhow::Error>,
}

impl ViewerApp {
    fn new(proxy: EventLoopProxy<WinCmd>) -> Self {
        Self { proxy, active: None, error: None }
    }

    fn init_viewer(&self, el: &ActiveEventLoop) -> Result<ActiveViewer> {
        let (w, h) = *INITIAL_SIZE.lock().unwrap();
        let title = name();
        let start_full = FULLSCREEN.load(Ordering::Acquire);
        let attrs = Window::default_attributes()
            .with_title(if title.is_empty() { "Remote Control".to_owned() } else { title })
            .with_inner_size(LogicalSize::new(w as f64, h as f64))
            .with_min_inner_size(LogicalSize::new(480.0, 320.0))
            .with_decorations(false)
            .with_transparent(true)
            .with_theme(Some(winit_theme()))
            .with_fullscreen(start_full.then_some(Fullscreen::Borderless(None)));
        let window = Arc::new(el.create_window(attrs).context("create Linux viewer window")?);
        let wayland_clipboard = window.display_handle().ok().and_then(|h| match h.as_raw() {
            RawDisplayHandle::Wayland(wl) => {
                // SAFETY: `_wayland_clipboard` is dropped before `window` in `ActiveViewer`.
                Some(unsafe { crate::clipboard::attach_wayland(wl.display.as_ptr()) })
            }
            _ => None,
        });
        window.set_ime_allowed(true);

        let gpu = GpuState::new(el.owned_display_handle(), window.clone(), start_full)?;
        let ctx = egui::Context::default();
        ctx.set_visuals(if theme::light() { egui::Visuals::light() } else { egui::Visuals::dark() });
        ctx.style_mut_of(egui::Theme::Dark, |s| s.interaction.tooltip_delay = 0.5);
        ctx.style_mut_of(egui::Theme::Light, |s| s.interaction.tooltip_delay = 0.5);

        let proxy = self.proxy.clone();
        ctx.set_request_repaint_callback(move |info| {
            if info.delay.is_zero() {
                let _ = proxy.send_event(WinCmd::Repaint);
            } else if let Some(at) = Instant::now().checked_add(info.delay) {
                let _ = proxy.send_event(WinCmd::RepaintAt(at));
            }
        });

        // Load system CJK font synchronously before first paint to avoid tofu flash.
        if let Some(font) = load_cjk_font() {
            let mut defs = egui::FontDefinitions::default();
            defs.font_data.insert("CJK".into(), Arc::new(font));
            for fam in defs.families.values_mut() {
                fam.push("CJK".into());
            }
            ctx.set_fonts(defs);
        }

        let egui_state = egui_winit::State::new(
            ctx.clone(),
            ViewportId::ROOT,
            el,
            Some(window.scale_factor() as f32),
            Some(winit_theme()),
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );

        let wake_proxy = self.proxy.clone();
        frame_slot().attach_presenter(Arc::new(move || {
            let _ = wake_proxy.send_event(WinCmd::Frame);
        }));

        Ok(ActiveViewer {
            _wayland_clipboard: wayland_clipboard,
            window,
            ctx,
            egui_state,
            gpu,
            toolbar: ToolbarUi::new(),
            router: KeyRouter::default(),
            mod_swap: crate::keys::ModSwapLatch::default(),
            modifiers: ModifiersState::empty(),
            cursor_phys: None,
            video_rect_phys: [0.0; 4],
            fullscreen: start_full,
            minimize_requested: false,
            game_mouse: false,
            game_auto: game_mouse::AutoState::default(),
            local_cursor_visible: true,
            chrome_buttons: 0,
            remote_buttons: 0,
            local_keys: std::collections::HashSet::new(),
            touch: None,
            rel_rem: (0.0, 0.0),
            wheel_rem: (0.0, 0.0),
            esc_down_at: None,
            next_repaint: None,
        })
    }
}

impl ActiveViewer {
    fn schedule_repaint(&mut self, when: Instant) {
        self.next_repaint = Some(self.next_repaint.map_or(when, |old| old.min(when)));
    }

    fn is_focused(&self) -> bool {
        STATE.get().is_some_and(|s| s.focused.load(Ordering::Acquire))
    }

    fn pointer_over_video(&self) -> bool {
        !self.pointer_in_chrome()
            && !self.toolbar.has_popup()
            && self
                .cursor_phys
                .is_some_and(|p| map_physical_pointer(p, self.video_rect_phys).is_some())
    }

    fn sync_os_cursor(&mut self) {
        let hide = self.game_mouse
            || (self.is_focused()
                && captured()
                && self.pointer_over_video()
                && (self.gpu.video.cursor_visible || self.gpu.video.cursor_hidden));
        let want_visible = !hide;
        if self.local_cursor_visible != want_visible {
            self.local_cursor_visible = want_visible;
            self.window.set_cursor_visible(want_visible);
        }
    }

    fn minimize(&mut self) {
        self.minimize_requested = true;
        frame_slot().set_minimized(true);
        self.window.set_minimized(true);
    }

    fn set_fullscreen(&mut self, on: bool) {
        if self.fullscreen == on {
            return;
        }
        self.fullscreen = on;
        FULLSCREEN.store(on, Ordering::Release);
        self.window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
        let sz = self.window.inner_size();
        self.gpu.reconfigure(sz.width, sz.height, on);
        self.window.request_redraw();
    }

    fn start_game_mouse(&mut self, manual: bool) -> bool {
        if self.game_mouse {
            if manual {
                self.game_auto.on_manual_start(true);
            }
            return true;
        }
        if !game_mouse::is_connected()
            || !captured()
            || !self.is_focused()
            || no_display()
            || self.gpu.video.frame_epoch.is_none()
            || self.toolbar.has_popup()
        {
            return false;
        }
        if !manual && !self.pointer_over_video() {
            return false;
        }
        if let Err(e) = grab_relative(&self.window) {
            log!("Linux game mouse grab failed: {e}");
            return false;
        }
        self.game_mouse = true;
        self.rel_rem = (0.0, 0.0);
        self.esc_down_at = None;
        self.game_auto.manual = manual;
        if manual {
            self.game_auto.auto_suppressed = false;
            self.game_auto.rearm_on_click = false;
        }
        game_mouse::set_active_flag(true);
        set_host_cursor(None);
        self.sync_os_cursor();
        self.window.request_redraw();
        true
    }

    fn stop_game_mouse(&mut self) {
        self.game_auto.on_stop();
        if !self.game_mouse {
            return;
        }
        let _ = self.window.set_cursor_grab(CursorGrabMode::None);
        self.game_mouse = false;
        self.rel_rem = (0.0, 0.0);
        self.esc_down_at = None;
        game_mouse::set_active_flag(false);
        self.sync_os_cursor();
        self.window.request_redraw();
    }

    fn manual_release_game_mouse(&mut self, release_input: bool) {
        let was_active = self.game_mouse;
        self.game_auto.on_manual_release(release_input, was_active);
        self.stop_game_mouse();
    }

    fn on_remote_game_mouse_hint(&mut self, want: bool) {
        match self.game_auto.on_remote(want, self.game_mouse) {
            game_mouse::AutoAction::StartAuto => {
                self.start_game_mouse(false);
            }
            game_mouse::AutoAction::Stop => {
                self.stop_game_mouse();
            }
            game_mouse::AutoAction::None => {}
        }
    }

    fn sync_auto_game_mouse(&mut self) {
        if self.game_auto.should_sync_auto(self.game_mouse) {
            self.start_game_mouse(false);
        }
    }

    fn release_input(&mut self) {
        self.manual_release_game_mouse(true);
        for scan in self.router.drain_remote() {
            let scan = self.mod_swap.map(scan, false, false);
            send_input(Msg::Key { scan, down: false });
        }
        self.mod_swap.clear();
        self.wheel_rem = (0.0, 0.0);
        self.remote_buttons = 0;
        self.touch = None;
        send_input(Msg::ReleaseAll);
        CAPTURED.store(false, Ordering::Release);
        self.sync_os_cursor();
        self.window.request_redraw();
    }

    fn resume_input(&mut self) {
        if input() {
            CAPTURED.store(true, Ordering::Release);
            self.sync_os_cursor();
            if self.game_auto.take_rearm() || self.game_auto.should_sync_auto(self.game_mouse) {
                self.start_game_mouse(false);
            }
            self.sync_lock_keys();
            self.window.request_redraw();
        }
    }

    fn sync_lock_keys(&self) {
        if !captured() || !self.is_focused() || self.toolbar.has_popup() {
            return;
        }
        let host_supported = crate::view::local().lock_keys_supported.load(Ordering::Acquire);
        if host_supported == 0 {
            return;
        }
        if let Some((valid, mask)) = crate::x11::viewer_lock_keys() {
            let valid = valid & host_supported;
            if valid != 0 {
                send_input(Msg::LockKeys { valid, mask: mask & valid });
            }
        }
    }

    fn compute_video_rect(&self) -> [f32; 4] {
        let size = self.window.inner_size();
        let scale = self.window.scale_factor() as f32;
        let caption_phys = (self.toolbar.caption_height(self.fullscreen) * scale).round();
        let container = [
            0.0,
            caption_phys,
            size.width as f32,
            (size.height as f32 - caption_phys).max(0.0),
        ];
        let src = if self.gpu.video.frame_epoch.is_some() {
            self.gpu.video.src_size
        } else {
            stream_size()
        };
        letterbox_rect(container, src)
    }

    fn draw(&mut self, el: &ActiveEventLoop, frame: wgpu::SurfaceTexture, suboptimal: bool) {
        let uploaded_ack = frame_slot().take_latest().and_then(|vf| {
            self.gpu.video.upload_picture(&self.gpu.device, &self.gpu.queue, &vf.pic, vf.epoch)
                .then_some((vf.frame, vf.complete_at, vf.host_us))
        });
        self.gpu.video.sync_cursor(&self.gpu.device, &self.gpu.queue);
        self.video_rect_phys = self.compute_video_rect();

        let mut raw = self.egui_state.take_egui_input(&self.window);
        let mut vp_info = egui::ViewportInfo::default();
        egui_winit::update_viewport_info(&mut vp_info, &self.ctx, &self.window, false);
        raw.viewports.insert(ViewportId::ROOT, vp_info);

        let mut tb_out = toolbar::ToolbarOutput::default();
        let mut out = self.ctx.run_ui(raw, |ui| {
            tb_out = self.toolbar.show(ui, &self.window, self.fullscreen);
        });
        if self.toolbar.has_popup() && self.game_mouse {
            self.stop_game_mouse();
        }
        self.sync_os_cursor();
        if !self.local_cursor_visible {
            out.platform_output.cursor_icon = egui::CursorIcon::None;
            out.platform_output.cursor_image = None;
        } else if !self.fullscreen
            && !self.window.is_maximized()
            && !self.game_mouse
            && let Some(pos) = self.cursor_phys
            && let Some(dir) = {
                let sz = self.window.inner_size();
                resize_edge(pos, (sz.width, sz.height), self.window.scale_factor())
            }
        {
            out.platform_output.cursor_icon = resize_cursor(dir);
            out.platform_output.cursor_image = None;
        }
        self.egui_state
            .handle_platform_output_with_event_loop(&self.window, el, out.platform_output);
        let prims = self.ctx.tessellate(out.shapes, out.pixels_per_point);

        let local_cursor_pos = if !self.game_mouse
            && self.is_focused()
            && captured()
            && self.pointer_over_video()
        {
            self.cursor_phys
        } else {
            None
        };

        with_present_epoch(|epoch| {
            if epoch & 1 != 0 || self.gpu.video.frame_epoch != Some(epoch) {
                self.gpu.video.frame_epoch = None;
            }
            self.gpu.paint_single_pass(
                &self.window,
                frame,
                self.video_rect_phys,
                local_cursor_pos,
                self.game_mouse,
                self.fullscreen,
                self.window.is_maximized(),
                out.pixels_per_point,
                &out.textures_delta,
                &prims,
                self.toolbar.glass_rects(),
            );
            if self.gpu.video.frame_epoch.is_some()
                && let Some((frame, complete_at, host_us)) = uploaded_ack
            {
                frame_slot().ack_presented(PresentAck {
                    frame,
                    complete_at,
                    host_us,
                    presented_at: Instant::now(),
                    gap_reset: frame_slot().take_gap_reset(),
                });
            }
        });
        if suboptimal {
            self.gpu.surface.configure(&self.gpu.device, &self.gpu.config);
        }

        if tb_out.start_drag {
            self.chrome_buttons = 0;
            crate::winit_util::release_stale_primary_pointer(&mut self.egui_state);
            self.window.request_redraw();
        }
        if tb_out.minimize {
            self.minimize();
        }
        if tb_out.toggle_fullscreen {
            self.set_fullscreen(!self.fullscreen);
        }
        if tb_out.toggle_game_mouse {
            if self.game_mouse {
                self.manual_release_game_mouse(false);
            } else {
                self.start_game_mouse(true);
            }
        }
        if tb_out.release_input {
            if captured() {
                self.release_input();
            } else {
                self.resume_input();
            }
        }
        if tb_out.close_window {
            disconnect();
            el.exit();
        }
    }

    fn pointer_logical(&self) -> Option<Pos2> {
        let (px, py) = self.cursor_phys?;
        let s = self.window.scale_factor();
        Some(Pos2::new((px / s) as f32, (py / s) as f32))
    }

    fn pointer_in_chrome(&self) -> bool {
        self.cursor_phys.is_some_and(|p| self.chrome_at(p))
    }

    fn chrome_at(&self, pos: (f64, f64)) -> bool {
        let s = self.window.scale_factor();
        let lp = Pos2::new((pos.0 / s) as f32, (pos.1 / s) as f32);
        let screen_w = self.window.inner_size().width as f32 / s as f32;
        self.toolbar.pointer_over_chrome(lp, self.fullscreen, screen_w)
    }

    fn canvas_point(&self, pos: (f64, f64)) -> Option<(u16, u16)> {
        if self.chrome_at(pos) { None } else { map_physical_pointer(pos, self.video_rect_phys) }
    }

    fn canvas_button(&mut self, button: MouseButton, down: bool, pos: Option<(f64, f64)>) -> bool {
        if down {
            let (closed_popup, collapsed_pill) = self.toolbar.dismiss(Instant::now(), self.fullscreen);
            if closed_popup || collapsed_pill { self.window.request_redraw(); }
            if closed_popup {
                self.sync_lock_keys();
                return false;
            }
            if input() && !captured() {
                self.resume_input();
                return false;
            }
        }
        let bit = mouse_button_bit(button);
        let Some(btn) = map_mouse_button(button) else { return false };
        if !captured() || (!down && self.remote_buttons & bit == 0) { return false; }
        if !self.game_mouse {
            if let Some((x, y)) = pos.and_then(|p| self.canvas_point(p)) {
                send_input(Msg::MouseMove { x, y });
            } else if down {
                return false;
            }
        }
        if down { self.remote_buttons |= bit; } else { self.remote_buttons &= !bit; }
        send_input(Msg::MouseButton { button: btn, down });
        true
    }

    fn touch_resize(&self, pos: (f64, f64)) -> bool {
        let sz = self.window.inner_size();
        if !self.fullscreen && !self.window.is_maximized() && !self.game_mouse
            && let Some(dir) = crate::winit_util::touch_resize_edge(pos, (sz.width, sz.height), self.window.scale_factor())
        {
            let _ = self.window.drag_resize_window(dir);
            return true;
        }
        false
    }

    // A native wl_touch sequence has no accompanying mouse click. Route its primary
    // contact by where it began; crossing chrome must never steal its button-up.
    fn wayland_touch_for_chrome(&mut self, touch: &Touch) -> bool {
        let pos = (touch.location.x, touch.location.y);
        if touch.phase == TouchPhase::Started {
            if self.touch.is_some() { return false; }
            let target = if self.chrome_at(pos) {
                TouchTarget::Chrome
            } else if self.touch_resize(pos) {
                TouchTarget::Ignored
            } else if !self.game_mouse && self.chrome_buttons == 0
                && self.remote_buttons & mouse_button_bit(MouseButton::Left) == 0
                && self.canvas_button(MouseButton::Left, true, Some(pos))
            {
                TouchTarget::Remote
            } else {
                TouchTarget::Ignored
            };
            self.touch = Some((touch.id, target));
            return target == TouchTarget::Chrome;
        }
        let Some((id, target)) = self.touch else { return false };
        if id != touch.id { return false; }
        let finished = matches!(touch.phase, TouchPhase::Ended | TouchPhase::Cancelled);
        if finished { self.touch = None; }
        if target == TouchTarget::Remote {
            if finished {
                let last = (touch.phase == TouchPhase::Ended).then_some(pos);
                self.canvas_button(MouseButton::Left, false, last);
            } else if captured() && !self.game_mouse && let Some((x, y)) = self.canvas_point(pos) {
                send_input(Msg::MouseMove { x, y });
            }
        }
        target == TouchTarget::Chrome
    }

    fn handle_key(&mut self, event: &winit::event::KeyEvent, el: &ActiveEventLoop) {
        let down = event.state == ElementState::Pressed;

        if down
            && !event.repeat
            && event.physical_key == PhysicalKey::Code(KeyCode::Escape)
            && self.toolbar.has_popup()
        {
            self.local_keys.insert(event.physical_key);
            self.toolbar.dismiss(Instant::now(), self.fullscreen);
            self.window.request_redraw();
            self.sync_lock_keys();
            return;
        }

        // Hold Esc >= 1s leaves game mouse even if shortcuts or OS key-repeat are disabled.
        if event.physical_key == PhysicalKey::Code(KeyCode::Escape) {
            if self.game_mouse {
                if down {
                    let start = *self.esc_down_at.get_or_insert_with(Instant::now);
                    let deadline = start + Duration::from_millis(ESC_HOLD_MS);
                    if Instant::now() >= deadline {
                        self.manual_release_game_mouse(false);
                    } else {
                        self.schedule_repaint(deadline);
                    }
                } else {
                    self.esc_down_at = None;
                }
            } else {
                self.esc_down_at = None;
            }
        }

        let Some(scancode) = event.physical_key.to_scancode() else {
            return;
        };
        let Some(scan) = linux_keys::set1(scancode) else {
            return;
        };
        let vk = match event.physical_key {
            PhysicalKey::Code(code) => u32::from(keycode_to_vk(code).unwrap_or(0)),
            PhysicalKey::Unidentified(_) => 0,
        };
        let mods = Mods {
            ctrl: self.modifiers.control_key(),
            alt: self.modifiers.alt_key(),
            shift: self.modifiers.shift_key(),
            win: self.modifiers.super_key(),
        };
        let hotkeys = *HOTKEYS.lock().unwrap();
        match self.router.route(vk, scan, down, mods, hotkeys) {
            Route::Shortcut(action) => match action {
                Action::Quit => {
                    disconnect();
                    el.exit();
                }
                Action::Fullscreen => self.set_fullscreen(!self.fullscreen),
                Action::Release => {
                    if captured() {
                        self.release_input();
                    } else {
                        self.resume_input();
                    }
                }
                Action::Sas => {
                    self.mod_swap.clear();
                    send_sas();
                }
                Action::GameMouse => {
                    if self.game_mouse {
                        self.manual_release_game_mouse(false);
                    } else {
                        self.start_game_mouse(true);
                    }
                }
                Action::Boss => {
                    self.release_input();
                    self.minimize();
                }
            },
            Route::Monitor(m) => pick_monitor(m),
            Route::Remote { scan, down } => {
                if captured() {
                    let q = crate::quality::current();
                    let swap = q.show_swap_ctrl_cmd() && !q.effective_swap_ctrl_cmd();
                    let scan = self.mod_swap.map(scan, down, swap);
                    send_input(Msg::Key { scan, down });
                }
            }
            Route::Local | Route::Drop => {}
        }
    }
}

impl ApplicationHandler<WinCmd> for ViewerApp {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.active.is_some() {
            return;
        }
        match self.init_viewer(el) {
            Ok(v) => {
                v.window.request_redraw();
                self.active = Some(v);
            }
            Err(e) => {
                self.error = Some(e);
                el.exit();
            }
        }
    }

    fn user_event(&mut self, el: &ActiveEventLoop, event: WinCmd) {
        let Some(v) = self.active.as_mut() else {
            if matches!(event, WinCmd::Close) {
                el.exit();
            }
            return;
        };
        match event {
            WinCmd::Frame | WinCmd::Repaint => v.window.request_redraw(),
            WinCmd::RepaintAt(when) => v.schedule_repaint(when),
            WinCmd::RefreshChrome => {
                v.ctx.set_visuals(if theme::light() {
                    egui::Visuals::light()
                } else {
                    egui::Visuals::dark()
                });
                v.window.set_theme(Some(winit_theme()));
                v.window.request_redraw();
            }
            WinCmd::ToggleFullscreen => v.set_fullscreen(!v.fullscreen),
            WinCmd::ToggleGameMouse => {
                if v.game_mouse {
                    v.manual_release_game_mouse(false);
                } else {
                    v.start_game_mouse(true);
                }
            }
            WinCmd::SetGameMouse(true) => {
                v.start_game_mouse(true);
            }
            WinCmd::SetGameMouse(false) => {
                v.manual_release_game_mouse(false);
            }
            WinCmd::RemoteGameMouseHint(want) => v.on_remote_game_mouse_hint(want),
            WinCmd::GameMouseReset => {
                v.game_auto.on_reset();
                v.stop_game_mouse();
            }
            WinCmd::SyncLockKeys => v.sync_lock_keys(),
            WinCmd::Close => el.exit(),
        }
    }

    fn device_event(&mut self, _el: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        let Some(v) = self.active.as_mut() else {
            return;
        };
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && v.game_mouse
            && v.is_focused()
            && captured()
        {
            let fx = dx + v.rel_rem.0;
            let fy = dy + v.rel_rem.1;
            let ix = fx.trunc() as i32;
            let iy = fy.trunc() as i32;
            v.rel_rem = (fx - ix as f64, fy - iy as f64);
            if ix != 0 || iy != 0 {
                send_input(Msg::MouseDelta {
                    dx: ix.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                    dy: iy.clamp(i16::MIN as i32, i16::MAX as i32) as i16,
                });
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(v) = self.active.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => {
                disconnect();
                el.exit();
            }
            WindowEvent::ThemeChanged(theme) => {
                if crate::theme::set_system_light(theme == winit::window::Theme::Light) {
                    v.ctx.set_visuals(if theme::light() {
                        egui::Visuals::light()
                    } else {
                        egui::Visuals::dark()
                    });
                    v.window.set_theme(Some(winit_theme()));
                }
                v.window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                v.next_repaint = None;
                let size = v.window.inner_size();
                if size.width == 0 || size.height == 0 {
                    return;
                }
                v.gpu.reconfigure(size.width, size.height, v.fullscreen);
                use wgpu::CurrentSurfaceTexture::*;
                // A failed acquisition must not consume the mailbox frame (or its ACK).
                // draw takes it only once this redraw owns a surface it will present.
                match v.gpu.surface.get_current_texture() {
                    Success(frame) => v.draw(el, frame, false),
                    Suboptimal(frame) => v.draw(el, frame, true),
                    Outdated => {
                        v.gpu.surface.configure(&v.gpu.device, &v.gpu.config);
                        v.window.request_redraw();
                    }
                    tex @ (Lost | Validation) => {
                        if should_recreate_surface(matches!(tex, Lost), v.gpu.is_device_lost()) {
                            if matches!(tex, Validation) {
                                log!("Linux viewer surface invalid after GPU device loss; recreating GPU state");
                            }
                            // init_wgpu owns the instance. Drop the old swapchain before recreating it.
                            let mut v = self.active.take().unwrap();
                            drop(v.gpu);
                            match GpuState::new(el.owned_display_handle(), v.window.clone(), v.fullscreen) {
                                Ok(gpu) => {
                                    v.gpu = gpu;
                                    // The toolbar's only texture is egui's font atlas.
                                    if v.ctx.cumulative_pass_nr() > 0 {
                                        let atlas = v.ctx.fonts(|fonts| fonts.image());
                                        v.ctx.tex_manager().write().set(
                                            egui::TextureId::default(),
                                            egui::epaint::ImageDelta::full(atlas, egui::TextureOptions::LINEAR),
                                        );
                                    }
                                    send_ctrl(Msg::NeedKey { epoch: 0 });
                                    v.window.request_redraw();
                                    self.active = Some(v);
                                }
                                Err(e) => {
                                    self.error = Some(e.context("recreate lost Linux viewer surface"));
                                    el.exit();
                                }
                            }
                        } else {
                            self.error = Some(anyhow!("invalid Linux viewer surface"));
                            el.exit();
                        }
                    }
                    Timeout => v.window.request_redraw(),
                    Occluded => {}
                }
            }
            WindowEvent::Resized(size) => {
                let minimized =
                    size.width == 0 || size.height == 0 || v.window.is_minimized().unwrap_or(v.minimize_requested);
                frame_slot().set_minimized(minimized);
                let _ = v.egui_state.on_window_event(&v.window, &event);
                v.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } => {
                let _ = v.egui_state.on_window_event(&v.window, &event);
                v.window.request_redraw();
            }
            WindowEvent::Occluded(occluded) => {
                frame_slot().set_minimized(occluded || v.window.is_minimized().unwrap_or(false));
                if !occluded {
                    v.minimize_requested = false;
                    v.window.request_redraw();
                }
            }
            WindowEvent::Focused(focused) => {
                if let Some(s) = STATE.get() {
                    s.focused.store(focused, Ordering::Release);
                }
                if !focused {
                    v.modifiers = ModifiersState::empty();
                    v.chrome_buttons = 0;
                    v.remote_buttons = 0;
                    v.local_keys.clear();
                    v.touch = None;
                    v.wheel_rem = (0.0, 0.0);
                    v.esc_down_at = None;
                    v.stop_game_mouse();
                    for scan in v.router.drain_remote() {
                        let scan = v.mod_swap.map(scan, false, false);
                        send_input(Msg::Key { scan, down: false });
                    }
                    v.mod_swap.clear();
                    send_input(Msg::ReleaseAll);
                } else {
                    v.minimize_requested = false;
                    frame_slot().set_minimized(false);
                    v.sync_auto_game_mouse();
                    v.sync_lock_keys();
                    crate::clipboard::sync_on_focus();
                }
                v.sync_os_cursor();
                let _ = v.egui_state.on_window_event(&v.window, &event);
                v.window.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => {
                v.modifiers = m.state();
                let _ = v.egui_state.on_window_event(&v.window, &event);
            }
            WindowEvent::CursorMoved { position, .. } => {
                v.cursor_phys = Some((position.x, position.y));
                let resp = v.egui_state.on_window_event(&v.window, &event);
                if resp.repaint {
                    v.window.request_redraw();
                }
                v.sync_os_cursor();
                if !v.game_mouse
                    && captured()
                    && v.chrome_buttons == 0
                    && !v.toolbar.is_dragging()
                    && !v.pointer_in_chrome()
                    && !v.toolbar.has_popup()
                {
                    if let Some((x, y)) = map_physical_pointer((position.x, position.y), v.video_rect_phys) {
                        send_input(Msg::MouseMove { x, y });
                        if v.gpu.video.cursor_visible && v.is_focused() {
                            v.window.request_redraw();
                        }
                        v.sync_auto_game_mouse();
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                v.cursor_phys = None;
                v.sync_os_cursor();
                if v.egui_state.on_window_event(&v.window, &event).repaint {
                    v.window.request_redraw();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = state == ElementState::Pressed;
                if button == MouseButton::Left && matches!(v.touch, Some((_, TouchTarget::Remote))) {
                    return;
                }
                // Borderless windowed edge resize (outer 6pt border takes priority over chrome).
                if down
                    && button == MouseButton::Left
                    && !v.fullscreen
                    && !v.window.is_maximized()
                    && !v.game_mouse
                    && let Some(pos) = v.cursor_phys
                {
                    let sz = v.window.inner_size();
                    if let Some(dir) =
                        resize_edge(pos, (sz.width, sz.height), v.window.scale_factor())
                    {
                        let _ = v.window.drag_resize_window(dir);
                        return;
                    }
                }

                let btn_bit = mouse_button_bit(button);
                let remote_up = !down && v.remote_buttons & btn_bit != 0;
                if !v.game_mouse && !remote_up {
                    if down {
                        if v.pointer_in_chrome() || v.chrome_buttons != 0 {
                            v.chrome_buttons |= btn_bit;
                            if v.egui_state.on_window_event(&v.window, &event).repaint {
                                v.window.request_redraw();
                            }
                            return;
                        }
                    } else if (v.chrome_buttons & btn_bit) != 0 {
                        v.chrome_buttons &= !btn_bit;
                        let _ = v.egui_state.on_window_event(&v.window, &event);
                        v.window.request_redraw();
                        return;
                    } else if v.pointer_in_chrome() {
                        if v.egui_state.on_window_event(&v.window, &event).repaint {
                            v.window.request_redraw();
                        }
                        return;
                    }
                }

                v.canvas_button(button, down, v.cursor_phys);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !v.game_mouse && v.pointer_in_chrome() {
                    if v.egui_state.on_window_event(&v.window, &event).repaint {
                        v.window.request_redraw();
                    }
                    return;
                }
                if captured() {
                    let (dx, dy) = accumulate_wheel(&mut v.wheel_rem, delta, v.window.scale_factor());
                    if dy != 0 {
                        send_input(Msg::Wheel { delta: dy, horizontal: false });
                    }
                    if dx != 0 {
                        send_input(Msg::Wheel { delta: dx, horizontal: true });
                    }
                }
            }
            WindowEvent::PinchGesture { delta, phase, .. } => {
                if !v.game_mouse && v.pointer_in_chrome() {
                    return;
                }
                if captured() && delta.is_finite() {
                    let phase = match phase {
                        TouchPhase::Started => crate::proto::MAGNIFY_BEGAN,
                        TouchPhase::Moved => crate::proto::MAGNIFY_CHANGED,
                        TouchPhase::Ended => crate::proto::MAGNIFY_ENDED,
                        TouchPhase::Cancelled => crate::proto::MAGNIFY_CANCELLED,
                    };
                    let d = (delta * 10_000.0).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16;
                    send_input(Msg::Magnify { phase, delta: d });
                }
            }
            WindowEvent::KeyboardInput { event: ref key_ev, is_synthetic: false, .. } => {
                let down = key_ev.state == ElementState::Pressed;
                let local_focus = v.ctx.egui_wants_keyboard_input();
                let owned_key = if down {
                    v.local_keys.contains(&key_ev.physical_key)
                } else {
                    v.local_keys.remove(&key_ev.physical_key)
                };
                if local_focus || owned_key {
                    if down {
                        v.local_keys.insert(key_ev.physical_key);
                    }
                    if v.egui_state.on_window_event(&v.window, &event).repaint {
                        v.window.request_redraw();
                    }
                } else {
                    v.handle_key(key_ev, el);
                }
            }
            WindowEvent::Ime(ref ime) => {
                if v.ctx.egui_wants_keyboard_input() {
                    if v.egui_state.on_window_event(&v.window, &event).repaint {
                        v.window.request_redraw();
                    }
                } else if let Ime::Commit(text) = ime && captured() && !text.is_empty() {
                    send_input(Msg::TextInput { text: text.clone() });
                }
            }
            WindowEvent::Touch(ref touch) => {
                if v.window.window_handle().is_ok_and(|h| matches!(h.as_raw(), RawWindowHandle::Wayland(_))) {
                    if !v.wayland_touch_for_chrome(touch) { return; }
                } else if touch.phase == TouchPhase::Started && v.touch_resize((touch.location.x, touch.location.y)) {
                    return;
                }
                let cancelled = touch.phase == TouchPhase::Cancelled;
                if v.egui_state.on_window_event(&v.window, &event).repaint {
                    v.window.request_redraw();
                }
                if cancelled {
                    crate::winit_util::release_stale_primary_pointer(&mut v.egui_state);
                    v.window.request_redraw();
                }
            }
            other => {
                if v.egui_state.on_window_event(&v.window, &other).repaint {
                    v.window.request_redraw();
                }
            }
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if is_closed() {
            el.exit();
            return;
        }
        let Some(v) = self.active.as_mut() else {
            return;
        };
        let now = Instant::now();
        let esc_deadline =
            v.esc_down_at.filter(|_| v.game_mouse).map(|t| t + Duration::from_millis(ESC_HOLD_MS));
        if esc_deadline.is_some_and(|d| now >= d) {
            v.manual_release_game_mouse(false);
        }
        let esc_wait =
            v.esc_down_at.filter(|_| v.game_mouse).map(|t| t + Duration::from_millis(ESC_HOLD_MS));
        let (pill_deadline, pill_changed) = v.toolbar.next_deadline(now, v.fullscreen, v.pointer_logical());
        let repaint_due = v.next_repaint.is_some_and(|at| now >= at);
        if repaint_due {
            v.next_repaint = None;
        }
        if pill_changed || repaint_due {
            v.window.request_redraw();
        }
        let next = v.next_repaint.into_iter().chain(pill_deadline).chain(esc_wait).min();
        el.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

// ---------------------------------------------------------------------------
// Input helpers
// ---------------------------------------------------------------------------

fn grab_relative(window: &Window) -> Result<(), ExternalError> {
    // winit's X11 backend implements Confined, not Locked. Never downgrade Wayland denials.
    match window.set_cursor_grab(CursorGrabMode::Locked) {
        Err(ExternalError::NotSupported(_))
            if window.window_handle().is_ok_and(|w| {
                matches!(w.as_raw(), RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_))
            }) =>
        {
            window.set_cursor_grab(CursorGrabMode::Confined)
        }
        result => result,
    }
}

fn mouse_button_bit(b: MouseButton) -> u8 {
    match b {
        MouseButton::Left => 1 << 0,
        MouseButton::Right => 1 << 1,
        MouseButton::Middle => 1 << 2,
        MouseButton::Back => 1 << 3,
        MouseButton::Forward => 1 << 4,
        MouseButton::Other(_) => 1 << 5,
    }
}

fn map_mouse_button(b: MouseButton) -> Option<u8> {
    Some(match b {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
        MouseButton::Back => 3,
        MouseButton::Forward => 4,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_lock_state_tracks_locked_and_unlock_capability() {
        set_remote_lock_state(false, false);
        assert!(!remote_locked());
        assert!(!remote_can_unlock());

        set_remote_lock_state(true, true);
        assert!(remote_locked());
        assert!(remote_can_unlock());

        on_unlock_result(false, crate::proto::UNLOCK_STILL_LOCKED);
        assert!(unlock_feedback().is_some_and(|(ok, _)| !ok));

        set_remote_lock_state(false, true);
        assert!(!remote_locked());
        assert!(!remote_can_unlock());
        assert!(unlock_feedback().is_none());
    }

    #[test]
    fn letterbox_and_physical_pointer_mapping() {
        // 16:9 stream in 2000x1200 container with 51px caption bar (1.5x fractional HiDPI)
        let rect = letterbox_rect([0.0, 51.0, 2000.0, 1149.0], (1920, 1080));
        assert_eq!(rect, [0.0, 63.0, 2000.0, 1125.0]);
        assert_eq!(map_physical_pointer((1000.0, 62.0), rect), None);
        // Inside caption bar -> None
        assert_eq!(map_physical_pointer((1000.0, 20.0), rect), None);
        // Top-left corner of video -> (0, 0)
        assert_eq!(map_physical_pointer((rect[0] as f64, rect[1] as f64), rect), Some((0, 0)));
        // Bottom-right corner of video -> (65535, 65535)
        assert_eq!(
            map_physical_pointer(((rect[0] + rect[2]) as f64, (rect[1] + rect[3]) as f64), rect),
            Some((65535, 65535))
        );
    }

    #[test]
    fn wheel_accumulation_preserves_sub_unit_deltas_and_horizontal_sign() {
        let mut rem = (0.0, 0.0);
        // LineDelta: positive x in winit is scroll left, protocol positive is scroll right.
        assert_eq!(accumulate_wheel(&mut rem, MouseScrollDelta::LineDelta(1.0, 1.0), 1.0), (-120, 120));
        assert_eq!(rem, (0.0, 0.0));

        // PixelDelta: scale 2.0, small sub-unit increments accumulate instead of dropping.
        assert_eq!(
            accumulate_wheel(&mut rem, MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.4, 0.4)), 2.0),
            (0, 0)
        );
        assert_eq!(
            accumulate_wheel(&mut rem, MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.4, 0.4)), 2.0),
            (-1, 1)
        );
        assert!(rem.0.abs() < 1e-9 && rem.1.abs() < 1e-9);
    }

    #[test]
    fn private_popout_ready_requires_the_presenting_child() {
        use std::io::{Read, Write};
        use std::process::{Command, Stdio};
        const TOKEN: &str = "RC_TEST_POPOUT_READY_PARENT";
        if let Ok(token) = std::env::var(TOKEN) {
            set_parent(token.parse().unwrap());
            std::io::stdin().read_exact(&mut [0]).unwrap();
            notify_first_present();
            std::io::stderr().write_all(b"R").unwrap();
            std::io::stdin().read_exact(&mut [0]).unwrap();
            return;
        }
        preparing_display("", |_| {
            let parent = this_window();
            let mut child = Command::new(std::env::current_exe()?)
                .args(["--exact", "window::tests::private_popout_ready_requires_the_presenting_child"])
                .env(TOKEN, parent.to_string())
                .stdin(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
            let pid = child.id();
            let poll = || READY_LISTENER.with_borrow(|slot| ready_from(&slot.as_ref().unwrap().1, pid));
            assert!(!poll()); // Alive, still waiting for its picture.
            UnixStream::connect_addr(&ready_address(parent)?)?;
            assert!(!poll()); // Same listener, wrong PID.
            child.stdin.as_ref().unwrap().write_all(b"p")?;
            let mut ready = [0];
            child.stderr.as_mut().unwrap().read_exact(&mut ready)?;
            assert_eq!(&ready, b"R");
            assert!(child.try_wait()?.is_none() && poll());
            child.stdin.as_ref().unwrap().write_all(b"q")?;
            assert!(child.wait()?.success());
            Ok(())
        }).unwrap();
        assert_eq!(this_window(), 0);
    }

    #[test]
    fn present_mode_prefers_mailbox_in_fullscreen() {
        use wgpu::PresentMode::*;
        assert_eq!(pick_present_mode(&[Fifo, Mailbox], true), Mailbox);
        assert_eq!(pick_present_mode(&[Fifo], true), Fifo);
        assert_eq!(pick_present_mode(&[Fifo, Mailbox], false), Fifo);
    }

    #[test]
    fn vdisplay_memory_and_monitor_dpi_state_transitions() {
        let spec_a = VdisplaySpec { width: 1920, height: 1080, hz: 60, dpi_percent: 100 };
        let spec_b = VdisplaySpec { width: 2560, height: 1440, hz: 120, dpi_percent: 150 };
        let mut owned = Vec::new();
        let mut remembered = Vec::new();
        assert!(apply_vdisplay_memory_event(
            &mut owned,
            &mut remembered,
            true,
            VdisplayMemoryEvent::Created { id: "v1".into(), spec: spec_a },
        ));
        assert!(apply_vdisplay_memory_event(
            &mut owned,
            &mut remembered,
            true,
            VdisplayMemoryEvent::Created { id: "v2".into(), spec: spec_b },
        ));
        assert_eq!(remembered, vec![spec_a, spec_b]);
        assert!(apply_vdisplay_memory_event(
            &mut owned,
            &mut remembered,
            true,
            VdisplayMemoryEvent::Closed { id: "v1".into() },
        ));
        assert_eq!(remembered, vec![spec_b]);
        assert_eq!(owned[0].saved_index, Some(0));

        let mut toggled = Vec::new();
        apply_toggle_remember_vdisplays(&mut owned, &mut toggled, true);
        assert_eq!(toggled, vec![spec_b]);

        let mut sess = HashMap::new();
        let mut pref = crate::quality::VdisplayPref::default();
        apply_set_monitor_dpi(&mut sess, &mut pref, "m1", 150);
        assert_eq!(sess.get("m1"), Some(&150));
        assert!(pref.monitor_dpi.is_empty());
        apply_toggle_remember_monitor_dpi(&mut sess, &mut pref, true);
        assert!(pref.remember_monitor_dpi);
        assert_eq!(pref.monitor_dpi.get("m1"), Some(&150));
        apply_toggle_remember_monitor_dpi(&mut sess, &mut pref, false);
        assert!(!pref.remember_monitor_dpi);
        assert!(pref.monitor_dpi.is_empty());
        assert_eq!(sess.get("m1"), Some(&150));
        apply_set_monitor_dpi(&mut sess, &mut pref, "m1", 0);
        assert!(!sess.contains_key("m1"));
    }

    #[test]
    fn surface_recreation_recovers_device_lost_validation_only() {
        assert!(should_recreate_surface(true, false));
        assert!(should_recreate_surface(true, true));
        assert!(should_recreate_surface(false, true));
        assert!(!should_recreate_surface(false, false));
    }

    #[test]
    fn viewer_pipelines_compile_on_gles() {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::GL;
        let instance = wgpu::Instance::new(desc);
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
        })) else {
            return;
        };
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .expect("GL device");
        let val = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let fmt = wgpu::TextureFormat::Bgra8Unorm;
        let _video = VideoGpu::new(&device, &queue, fmt);
        let _glass = liquid_glass::LiquidGlass::new(&device, fmt);
        let _frame = WindowFrameGpu::new(&device, fmt, true);
        if let Some(err) = pollster::block_on(val.pop()) {
            panic!("GLES viewer pipeline validation failed: {err}");
        }
    }
}