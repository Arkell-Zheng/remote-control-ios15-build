//! macOS: the session window's state, shared with `view.rs` (same API as the
//! Windows `window.rs`). The AppKit window itself is in `mac/viewer.rs`.

#![allow(dead_code)]

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::Result;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};

use crate::{
    keys, log,
    proto::{MonitorDesc, Msg, WIN_WATCH_LIST, WIN_WATCH_OFF, WindowDesc},
    view::CtrlTx,
};

#[allow(unused_imports)]
pub use crate::macviewer::{Handle, close, create, fullscreen, initial_client_size, picture, refresh_chrome, release_all as release_remote_keys, run_loop, toggle_fullscreen};

pub struct WindowState {
    pub ctrl: CtrlTx,
    /// Size of the streamed picture, for mapping the pointer.
    pub stream: Mutex<(u32, u32)>,
    pub closed: AtomicBool,
    /// Whether the viewer window currently has input focus (gates gamepad polling).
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
            // Only windowDidBecomeKey enables gamepad input. A viewer may start minimized.
            focused: Arc::new(AtomicBool::new(false)),
            input,
            hook_test,
            title: Mutex::default(),
        })
    }
}

pub(crate) static STATE: OnceLock<Arc<WindowState>> = OnceLock::new();

static SESSION_MONITOR_DPI: LazyLock<Mutex<HashMap<String,u16>>> = LazyLock::new(Mutex::default);
static HOST_CURSOR: Mutex<Option<(u16, u16)>> = Mutex::new(None);
static CURSOR_DUMP: OnceLock<PathBuf> = OnceLock::new();
static VDRIVER: Mutex<(u8, String)> = Mutex::new((0, String::new()));
static VDISP_ERR: Mutex<Option<String>> = Mutex::new(None);
static NO_DISPLAY: AtomicBool = AtomicBool::new(false);
static PRIVACY_SCREEN: AtomicBool = AtomicBool::new(false);
static PRIVACY_PHYSICAL: AtomicBool = AtomicBool::new(false);
static PRIVACY_ALLOWED: AtomicBool = AtomicBool::new(true);
static PRIVACY_ERR: Mutex<Option<String>> = Mutex::new(None);
static PRIVACY_REQUEST: Mutex<Option<(bool, Instant)>> = Mutex::new(None);
static MONITORS: Mutex<(usize, Vec<MonitorDesc>)> = Mutex::new((0, Vec::new()));
// A row token is only valid for the particular list from which it was built.
static REMOTE_WINDOWS: Mutex<(u64, Vec<WindowDesc>)> = Mutex::new((0, Vec::new()));
static CLOSING_DISPLAYS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);

/// Host cursor IDs, ordered from least to most recently selected.
struct CursorCache<V, const CAP: usize>(VecDeque<(u32, V)>);

impl<V, const CAP: usize> Default for CursorCache<V, CAP> {
    fn default() -> Self { Self(VecDeque::new()) }
}

impl<V, const CAP: usize> CursorCache<V, CAP> {
    fn peek(&self, id: u32) -> Option<&V> {
        self.0.iter().rev().find(|(k, _)| *k == id).map(|(_, v)| v)
    }

    fn select(&mut self, id: u32) {
        if self.0.back().is_some_and(|(k, _)| *k == id) { return; }
        if let Some(i) = self.0.iter().rposition(|(k, _)| *k == id)
            && let Some(hit) = self.0.remove(i) {
            self.0.push_back(hit);
        }
    }

    fn insert(&mut self, id: u32, value: V) {
        if CAP == 0 { return; }
        if let Some(i) = self.0.iter().rposition(|(k, _)| *k == id) {
            self.0.remove(i);
        } else if self.0.len() == CAP {
            self.0.pop_front();
        }
        self.0.push_back((id, value));
    }
}

/// A missing shape uses the system arrow. Only CursorHidden makes it transparent.
#[derive(Default)]
pub(crate) struct Cursors {
    shapes: CursorCache<crate::cursor::CursorImage, 512>,
    pub current: Option<u32>,
    pub hidden: bool,
    /// Bumped on every change, so the window updates its cursor once.
    pub generation: u64,
}

pub(crate) static CURSORS: Mutex<Option<Cursors>> = Mutex::new(None);

pub(crate) enum CursorChoice {
    Arrow,
    Hidden,
    Image(crate::cursor::CursorImage),
}

impl Cursors {
    pub(crate) fn choice(&self) -> CursorChoice {
        if self.hidden {
            CursorChoice::Hidden
        } else if let Some(img) = self.current.and_then(|id| self.shapes.peek(id)) {
            CursorChoice::Image(img.clone())
        } else {
            CursorChoice::Arrow
        }
    }
}

#[test]
fn cursor_cache_promotes_hits_evicts_one_and_replaces_existing_ids() {
    let mut c = CursorCache::<_, 3>::default();
    for id in 1..=3 { c.insert(id, id); }
    c.select(1);
    c.select(1);
    c.select(99);
    c.insert(4, 4);
    assert_eq!((c.peek(1), c.peek(2), c.peek(3), c.peek(4)), (Some(&1), None, Some(&3), Some(&4)));
    c.insert(3, 30);
    c.insert(5, 5);
    assert_eq!((c.peek(1), c.peek(3), c.peek(4), c.peek(5)), (None, Some(&30), Some(&4), Some(&5)));
    assert_eq!(c.0.len(), 3);
}

#[test]
fn unknown_shape_does_not_hide_the_pointer() {
    let mut cursors = Cursors::default();
    assert!(matches!(cursors.choice(), CursorChoice::Arrow));
    cursors.current = Some(37);
    assert!(matches!(cursors.choice(), CursorChoice::Arrow));
    cursors.hidden = true;
    assert!(matches!(cursors.choice(), CursorChoice::Hidden));
}

pub fn set_preview_mode() {}

pub fn set_cursor_dump(dir: PathBuf) {
    let _ = CURSOR_DUMP.set(dir);
}

// Shared setup offers the decode queue; the AppKit overlay wakes the UI instead.
pub fn set_cursor_wake(_cb: Arc<dyn Fn() + Send + Sync>) {}

/// The host's own pointer, while someone moves it there (stream position).
pub fn set_host_cursor(pos: Option<(u16, u16)>) {
    let changed = {
        let mut g = HOST_CURSOR.lock().unwrap();
        let changed = *g != pos;
        *g = pos;
        changed
    };
    if changed {
        crate::macviewer::host_cursor_changed();
    }
}

pub(crate) fn host_cursor() -> Option<(u16, u16)> {
    if game_mouse::active() || no_display() { return None; }
    let pos = (*HOST_CURSOR.lock().unwrap())?;
    (!CURSORS.lock().unwrap().as_ref().is_some_and(|c| c.hidden)).then_some(pos)
}

pub fn set_vdriver_status(status: u8, error: String) {
    *VDRIVER.lock().unwrap() = (status, error);
    crate::toolbar::refresh();
}

pub fn vdriver_status() -> (u8, String) {
    VDRIVER.lock().unwrap().clone()
}

pub fn set_vdisplay_error(msg: String) {
    // The protocol has no per-screen error ID; on an error allow an explicit retry.
    CLOSING_DISPLAYS.lock().unwrap().clear();
    *VDISP_ERR.lock().unwrap() = Some(msg);
    crate::toolbar::refresh();
}

pub fn vdisplay_error() -> Option<String> {
    VDISP_ERR.lock().unwrap().clone()
}

pub fn clear_vdisplay_error() {
    if VDISP_ERR.lock().unwrap().take().is_some() {
        crate::toolbar::refresh();
    }
}

pub fn set_no_display(on: bool) {
    if NO_DISPLAY.swap(on, Ordering::SeqCst) != on {
        if on {
            set_host_cursor(None);
            crate::macviewer::stop_game_mouse();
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

/// A privacy screen request the host has not answered yet (dropped after 15 s).
pub fn pending_privacy() -> Option<bool> {
    let mut request = PRIVACY_REQUEST.lock().unwrap();
    if request.is_some_and(|(_, when)| when.elapsed().as_secs() >= 15) {
        *request = None;
        *PRIVACY_ERR.lock().unwrap() = Some(crate::i18n::tr("主机尚未确认，请重试", "No confirmation from host. Try again.").into());
    }
    request.map(|(on, _)| on)
}

pub fn request_privacy_screen(on: bool) {
    if pending_privacy().is_some() {
        return;
    }
    *PRIVACY_ERR.lock().unwrap() = None;
    let prefer_physical = !crate::quality::current().privacy_overlay();
    if STATE.get().is_some_and(|s| s.ctrl.send(Msg::SetPrivacyScreen { on, prefer_physical }).is_ok()) {
        *PRIVACY_REQUEST.lock().unwrap() = Some((on, Instant::now()));
    }
}

pub fn clear_privacy_error() {
    if PRIVACY_ERR.lock().unwrap().take().is_some() {
        crate::toolbar::refresh();
    }
}

pub fn try_send_ctrl(msg: Msg) -> bool {
    STATE.get().is_some_and(|s| !s.closed.load(Ordering::Acquire) && s.ctrl.send(msg).is_ok())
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

/// Input for the host's desktop (not sent when watching only).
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

pub fn remote_windows() -> Vec<WindowDesc> {
    REMOTE_WINDOWS.lock().unwrap().1.clone()
}

pub(crate) fn remote_windows_revision() -> u64 {
    REMOTE_WINDOWS.lock().unwrap().0
}

pub(crate) fn remote_windows_since(baseline: u64) -> Option<(u64, Vec<WindowDesc>)> {
    let snapshot = REMOTE_WINDOWS.lock().unwrap();
    (snapshot.0 != baseline).then(|| (snapshot.0, snapshot.1.clone()))
}

pub(crate) fn closing_displays() -> HashSet<String> {
    CLOSING_DISPLAYS.lock().unwrap().clone()
}

pub(crate) fn request_close_virtual(id: &str) {
    if id.is_empty() || !input() || is_closed() {
        return;
    }
    let (current, monitors) = monitors_list();
    if !monitors.iter().any(|m| m.is_virtual && m.id == id)
        || pending_privacy().is_some()
        || (privacy_screen() && (!other_displays_selectable(&monitors) || monitors.get(current).is_none_or(|m| m.id == id)))
    {
        return;
    }
    if !CLOSING_DISPLAYS.lock().unwrap().insert(id.to_owned()) {
        return;
    }
    clear_vdisplay_error();
    if !try_send_ctrl(Msg::VirtualDisplayClose { id: id.to_owned() }) {
        CLOSING_DISPLAYS.lock().unwrap().remove(id);
        *VDISP_ERR.lock().unwrap() = Some(crate::i18n::tr(
            "连接已断开，未发送关闭请求", "Disconnected; display closure was not sent",
        ).into());
    }
    crate::toolbar::refresh();
}

pub fn request_remote_windows(on: bool) {
    send_ctrl(Msg::WatchWindows { mode: if on { WIN_WATCH_LIST } else { WIN_WATCH_OFF } });
}

/// A Mac host covers all physical screens, so switching does not remove privacy.
/// Other hosts need private switching and a nonempty, all-virtual display list.
pub(crate) fn other_displays_selectable(list: &[MonitorDesc]) -> bool {
    displays_selectable(
        list,
        pending_privacy().is_some(),
        privacy_screen(),
        crate::quality::host_mac(),
        input(),
        privacy_allowed(),
        crate::view::local().private_switch.load(Ordering::Acquire),
    )
}

fn displays_selectable(
    list: &[MonitorDesc],
    pending: bool,
    privacy_on: bool,
    host_mac: bool,
    input: bool,
    privacy_allowed: bool,
    host_private_switch: bool,
) -> bool {
    !pending && (!privacy_on || host_mac || (input && privacy_allowed && host_private_switch
        && !list.is_empty() && list.iter().all(|m| m.is_virtual)))
}

pub fn select_monitor_index(index: usize) {
    let (current, list) = monitors_list();
    if index == current || index > u8::MAX as usize || list.get(index).is_none()
        || !other_displays_selectable(&list)
    {
        return;
    }
    // Wait for a host-reported selection rather than persisting a request that might fail.
    let _ = try_send_ctrl(Msg::SelectMonitor { index: index as u8 });
}

fn remember_reported_monitor(pref: &mut crate::quality::VdisplayPref, m: &MonitorDesc, host_mac: bool) {
    if !m.id.is_empty() && !m.is_privacy_auto && (!pref.auto_privacy || m.is_virtual || host_mac || pref.last_display_id.is_empty()) {
        m.id.clone_into(&mut pref.last_display_id);
    }
}

/// The host sent its display list (any thread, also before the window exists).
pub fn set_monitors(current: usize, list: &[MonitorDesc]) {
    let mut previous = MONITORS.lock().unwrap();
    if previous.0 != current || previous.1.get(previous.0).map(|m| &m.id) != list.get(current).map(|m| &m.id) {
        set_host_cursor(None);
    }
    *previous = (current, list.to_vec());
    drop(previous);
    crate::macviewer::cursor_changed();
    CLOSING_DISPLAYS.lock().unwrap().retain(|id| list.iter().any(|m| m.is_virtual && &m.id == id));
    if !list.is_empty() {
        NO_DISPLAY.store(false, Ordering::SeqCst);
        if let (Some(dev), Some(m)) = (crate::quality::current_device_id(), list.get(current)) {
            crate::quality::save_vdisp_pref(&dev, |p| remember_reported_monitor(p, m, crate::quality::host_mac()));
        }
    }
    crate::toolbar::refresh();
}

/// Asks the host for another display (hotkeys and `--script`).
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

/// Follow the committed layer even while minimized; only invalidate cursor
/// geometry when the stream dimensions actually change.
pub fn set_stream(size: (u32, u32)) {
    if let Some(s) = STATE.get() {
        let mut stream = s.stream.lock().unwrap();
        if *stream == size { return; }
        *stream = size;
        drop(stream);
        log!("stream now {}x{}", size.0, size.1);
        crate::macviewer::cursor_changed();
    }
}

pub fn stream_size() -> (u32, u32) {
    STATE.get().map_or((1, 1), |s| *s.stream.lock().unwrap())
}

/// A cursor message from the host (any thread).
pub fn remote_cursor(m: Msg) {
    let mut g = CURSORS.lock().unwrap();
    let c = g.get_or_insert_with(Cursors::default);
    match m {
        Msg::CursorShape { id, image } => {
            if !image.valid() {
                return;
            }
            if let Some(dir) = CURSOR_DUMP.get() {
                let _ = crate::cursor::dump(&image, &dir.join(format!("cursor-{id}.png")));
            }
            c.shapes.insert(id, image);
            c.current = Some(id);
            c.hidden = false;
        }
        Msg::CursorUse { id } => {
            c.shapes.select(id);
            c.current = Some(id);
            c.hidden = false;
        }
        Msg::CursorHidden => {
            c.hidden = true;
            set_host_cursor(None);
        }
        _ => return,
    }
    c.generation += 1;
    drop(g);
    crate::macviewer::cursor_changed();
}

/// The host's name, as the title shows it.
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

static REMOTE_CAN_UNLOCK: AtomicBool = AtomicBool::new(false);
static UNLOCK_DIALOG_ACTIVE: AtomicBool = AtomicBool::new(false);
static UNLOCK_DIALOG_CMD: Mutex<Option<UnlockDialogCmd>> = Mutex::new(None);
static PENDING_SAVE: Mutex<Option<(String, String)>> = Mutex::new(None);
static UNLOCK_FEEDBACK: Mutex<Option<(bool, String, Instant)>> = Mutex::new(None);
const UNLOCK_FEEDBACK_TTL: Duration = Duration::from_secs(6);

pub(crate) enum UnlockDialogCmd {
    Open { error: Option<String> },
    Close,
}

fn queue_unlock_cmd(slot: &mut Option<UnlockDialogCmd>, cmd: UnlockDialogCmd) {
    *slot = Some(cmd);
}

fn clear_pending_save_in(slot: &mut Option<(String, String)>) {
    if let Some((_dev_id, mut secret)) = slot.take() {
        crate::unlock_vault::wipe_string(&mut secret);
    }
}

pub(crate) fn clear_pending_save() {
    clear_pending_save_in(&mut PENDING_SAVE.lock().unwrap());
}

pub(crate) fn take_unlock_dialog_cmd() -> Option<UnlockDialogCmd> {
    UNLOCK_DIALOG_CMD.lock().unwrap().take()
}

pub(crate) fn set_unlock_dialog_active(active: bool) {
    UNLOCK_DIALOG_ACTIVE.store(active, Ordering::Release);
}

pub fn unlock_dialog_active() -> bool {
    UNLOCK_DIALOG_ACTIVE.load(Ordering::Acquire)
}

pub fn open_unlock_dialog() {
    open_unlock_dialog_with_error(None);
}

fn open_unlock_dialog_with_error(error: Option<String>) {
    if !UNLOCK_DIALOG_ACTIVE.load(Ordering::Acquire) {
        queue_unlock_cmd(&mut UNLOCK_DIALOG_CMD.lock().unwrap(), UnlockDialogCmd::Open { error });
        crate::macviewer::refresh_chrome();
    }
}

pub fn close_unlock_dialog() {
    queue_unlock_cmd(&mut UNLOCK_DIALOG_CMD.lock().unwrap(), UnlockDialogCmd::Close);
    crate::macviewer::refresh_chrome();
}

pub(crate) fn submit_unlock_password(mut secret: String, remember: bool) {
    if remember && let Some(dev_id) = crate::quality::current_device_id() {
        let mut g = PENDING_SAVE.lock().unwrap();
        clear_pending_save_in(&mut g);
        *g = Some((dev_id, secret.clone()));
    } else {
        clear_pending_save();
    }
    send_ctrl(Msg::Unlock {
        secret: std::mem::take(&mut secret),
        is_pin: false,
        auto: false,
    });
    crate::unlock_vault::wipe_string(&mut secret);
    set_unlock_feedback(
        true,
        crate::i18n::tr("已发送解锁请求…", "Unlock request sent…").to_owned(),
    );
}

pub fn set_remote_lock_state(locked: bool, can_unlock: bool) {
    let can = locked && can_unlock;
    REMOTE_CAN_UNLOCK.store(can, Ordering::Release);
    if !can {
        close_unlock_dialog();
    }
    if !locked {
        let mut g = UNLOCK_FEEDBACK.lock().unwrap();
        if g.as_ref().is_some_and(|(ok, _, _)| !ok) {
            *g = None;
        }
    }
    crate::toolbar::refresh();
}

pub fn remote_can_unlock() -> bool {
    REMOTE_CAN_UNLOCK.load(Ordering::Acquire)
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
    *UNLOCK_FEEDBACK.lock().unwrap() = Some((ok, msg, Instant::now()));
    crate::toolbar::refresh();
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
        (false, UNLOCK_DISABLED) => tr("对方未开启远程自动解锁或缺少辅助功能权限", "Remote auto-unlock is disabled or missing permission"),
        (false, UNLOCK_RATE_LIMITED) => tr("解锁尝试过于频繁，请稍后重试", "Too many unlock attempts — try again later"),
        (false, UNLOCK_CURTAIN_TIMEOUT) => tr("对方锁屏界面未就绪，请重试", "Remote lock screen did not respond — try again"),
        (false, UNLOCK_STILL_LOCKED) => tr("解锁未成功，请检查已保存的凭据", "Unlock failed — check saved credential"),
        (false, UNLOCK_INVALID) => tr("解锁凭据格式无效（不能为空、过长或包含控制字符）", "Invalid unlock credential (empty, too long, or contains control characters)"),
        (true, _) => tr("远程解锁成功", "Remote unlock succeeded"),
        (false, _) => tr("远程解锁失败", "Remote unlock failed"),
    };
    if ok {
        if let Some((dev_id, mut secret)) = PENDING_SAVE.lock().unwrap().take() {
            let auto = crate::unlock_vault::list_meta().get(&dev_id).map_or(true, |m| m.auto);
            if let Err(e) = crate::unlock_vault::save(&dev_id, &secret, false, auto) {
                crate::log!("unlock vault save failed: {e:#}");
            }
            crate::unlock_vault::wipe_string(&mut secret);
        }
        close_unlock_dialog();
        set_unlock_feedback(true, msg.to_owned());
    } else {
        clear_pending_save();
        set_unlock_feedback(false, msg.to_owned());
        if remote_can_unlock() && !unlock_dialog_active() {
            open_unlock_dialog_with_error(Some(msg.to_owned()));
        }
    }
}

/// Sends the locally saved unlock credential for the current host (manual trigger).
pub fn request_manual_unlock() -> bool {
    let Some(dev_id) = crate::quality::current_device_id() else { return false };
    let Some((mut secret, meta)) = crate::unlock_vault::decrypt(&dev_id) else {
        return false;
    };
    clear_pending_save();
    send_ctrl(Msg::Unlock {
        secret: std::mem::take(&mut secret),
        is_pin: meta.is_pin,
        auto: false,
    });
    crate::unlock_vault::wipe_string(&mut secret);
    set_unlock_feedback(
        true,
        crate::i18n::tr("已发送解锁请求…", "Unlock request sent…").to_owned(),
    );
    true
}

#[cfg(test)]
mod unlock_dialog_tests {
    use super::*;

    #[test]
    fn pending_save_is_wiped_on_clear_and_failure() {
        let mut slot = Some(("dev-1".to_owned(), "secret-pw".to_owned()));
        clear_pending_save_in(&mut slot);
        assert!(slot.is_none());

        *PENDING_SAVE.lock().unwrap() = Some(("dev-2".to_owned(), "wrong-pw".to_owned()));
        close_unlock_dialog();
        assert!(PENDING_SAVE.lock().unwrap().is_some());
        on_unlock_result(false, crate::proto::UNLOCK_STILL_LOCKED);
        assert!(PENDING_SAVE.lock().unwrap().is_none());
    }

    #[test]
    fn unlock_dialog_commands_merge_and_active_flag_toggles() {
        let mut cmd = None;
        queue_unlock_cmd(&mut cmd, UnlockDialogCmd::Open { error: None });
        assert!(matches!(cmd, Some(UnlockDialogCmd::Open { error: None })));

        queue_unlock_cmd(&mut cmd, UnlockDialogCmd::Open { error: Some("bad".into()) });
        assert!(matches!(cmd, Some(UnlockDialogCmd::Open { error: Some(ref e) }) if e == "bad"));

        queue_unlock_cmd(&mut cmd, UnlockDialogCmd::Close);
        assert!(matches!(cmd, Some(UnlockDialogCmd::Close)));

        set_unlock_dialog_active(false);
        assert!(!unlock_dialog_active());
        open_unlock_dialog();
        assert!(matches!(take_unlock_dialog_cmd(), Some(UnlockDialogCmd::Open { error: None })));
        assert!(take_unlock_dialog_cmd().is_none());

        set_unlock_dialog_active(true);
        assert!(unlock_dialog_active());
        open_unlock_dialog();
        assert!(take_unlock_dialog_cmd().is_none());

        close_unlock_dialog();
        assert!(matches!(take_unlock_dialog_cmd(), Some(UnlockDialogCmd::Close)));
        set_unlock_dialog_active(false);
        assert!(!unlock_dialog_active());

        set_remote_lock_state(true, true);
        assert!(take_unlock_dialog_cmd().is_none());
        set_remote_lock_state(false, false);
        assert!(matches!(take_unlock_dialog_cmd(), Some(UnlockDialogCmd::Close)));
        set_remote_lock_state(true, false);
        assert!(matches!(take_unlock_dialog_cmd(), Some(UnlockDialogCmd::Close)));
    }
}

/// Ctrl+Alt+Del on the host.
pub fn send_sas() {
    release_remote_keys();
    send_ctrl(Msg::SendSas);
}

pub fn disconnect() {
    release_remote_keys();
    close();
}

pub fn release_mouse_capture() {
    crate::macviewer::stop_game_mouse();
}

pub fn captured() -> bool {
    input()
}

pub(crate) fn init_state(state: Arc<WindowState>) -> Result<()> {
    STATE.set(state).map_err(|_| anyhow::anyhow!("the session window was already made"))
}

pub fn is_closed() -> bool {
    STATE.get().is_some_and(|s| s.closed.load(Ordering::Acquire))
}

pub fn gamepad_focus_state(self_focused: &AtomicBool) -> (bool, bool, u64) {
    let input_ok = input();
    let self_on = input_ok && self_focused.load(Ordering::Acquire);
    let child_pids: Vec<u32> = {
        let mut g = DETACHED_CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
        prune_detached(&mut g);
        g.iter().map(|d| d.child.id()).collect()
    };
    let has_siblings = !child_pids.is_empty();
    let sibling_on = !self_on && input_ok && has_siblings && {
        let front_pid = autoreleasepool(|_| {
            NSWorkspace::sharedWorkspace()
                .frontmostApplication()
                .map(|app| app.processIdentifier())
        });
        front_pid.is_some_and(|pid| pid > 0 && child_pids.contains(&(pid as u32)))
    };
    (self_on || sibling_on, has_siblings, 0)
}

pub(crate) fn supports_dpi(m: &MonitorDesc, dpi: u16) -> bool {
    crate::proto::dpi_steps_for(m).contains(&dpi)
}

pub fn reset_session_monitor_dpi() {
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
    if !input() { return; }
    let mirrored = {
        let (idx, list) = &*MONITORS.lock().unwrap();
        let Some(m) = list.get(*idx).filter(|m| m.id == monitor_id) else { return };
        if dpi_percent != 0 && !supports_dpi(m, dpi_percent) { return; }
        m.dpi_min_percent == 0
    };
    let Some(dev) = crate::quality::current_device_id() else { return };
    let mut sess = SESSION_MONITOR_DPI.lock().unwrap();
    crate::quality::save_vdisp_pref(&dev, |p| {
        apply_set_monitor_dpi(&mut sess, p, &monitor_id, dpi_percent);
    });
    drop(sess);
    if dpi_percent != 0 || !mirrored {
        send_ctrl(Msg::SetMonitorDpi { monitor_id, dpi_percent });
    }
}

#[cfg(test)]
mod dpi_tests {
    use super::*;

    #[test]
    fn privacy_switch_on_mac_allows_physical_screens_but_never_while_pending() {
        let physical = [MonitorDesc::default()];
        assert!(displays_selectable(&physical, false, true, true, false, false, false));
        let virtuals = [MonitorDesc { is_virtual: true, ..Default::default() }];
        for mac in [false, true] {
            assert!(displays_selectable(&physical, false, false, mac, false, false, false));
            for privacy_on in [false, true] {
                assert!(!displays_selectable(&virtuals, true, privacy_on, mac, true, true, true));
            }
        }
    }

    #[test]
    fn private_switch_on_other_hosts_requires_all_permissions_and_only_virtual_screens() {
        let mixed = [MonitorDesc { is_virtual: true, ..Default::default() }, MonitorDesc::default()];
        let virtuals = &mixed[..1];
        let selectable = |list: &[MonitorDesc], input, allowed, switch| {
            displays_selectable(list, false, true, false, input, allowed, switch)
        };
        assert!(selectable(virtuals, true, true, true));
        assert!(!selectable(virtuals, false, true, true));
        assert!(!selectable(virtuals, true, false, true));
        assert!(!selectable(virtuals, true, true, false));
        assert!(!selectable(&mixed, true, true, true));
        assert!(!selectable(&[], true, true, true));
    }

    #[test]
    fn remember_host_reported_physical_and_virtual_displays() {
        // auto privacy, Mac host, virtual display, previous ID, reported ID, expected ID
        for (auto_privacy, host_mac, is_virtual, previous, id, expected) in [
            (true, true, false, "old", "physical", "physical"),
            (true, false, false, "old", "physical", "old"),
            (true, false, false, "", "first", "first"),
            (true, false, true, "old", "virtual", "virtual"),
            (false, false, false, "old", "physical", "physical"),
            (false, false, false, "old", "", "old"),
            (true, true, false, "old", "", "old"),
        ] {
            let mut pref = crate::quality::VdisplayPref {
                auto_privacy, last_display_id: previous.into(), ..Default::default()
            };
            let monitor = MonitorDesc { id: id.into(), is_virtual, ..Default::default() };
            remember_reported_monitor(&mut pref, &monitor, host_mac);
            assert_eq!(pref.last_display_id, expected, "reported {id:?}, host_mac={host_mac}");
        }
    }

    #[test]
    fn remembering_and_restoring_preserve_session_override() {
        let mut session = HashMap::new();
        let mut pref = crate::quality::VdisplayPref::default();
        apply_toggle_remember_monitor_dpi(&mut session, &mut pref, false);
        apply_set_monitor_dpi(&mut session, &mut pref, "a", 125);
        assert!(pref.monitor_dpi.is_empty());
        apply_toggle_remember_monitor_dpi(&mut session, &mut pref, true);
        assert_eq!(pref.monitor_dpi.get("a"), Some(&125));
        pref.monitor_dpi.insert("b".into(), 150);
        apply_toggle_remember_monitor_dpi(&mut session, &mut pref, false);
        assert_eq!(session.get("b"), Some(&150));
        assert!(pref.monitor_dpi.is_empty());
        apply_set_monitor_dpi(&mut session, &mut pref, "b", 0);
        assert!(!session.contains_key("b"));
    }
}

// ---- virtual display memory

#[derive(Default)]
struct VdisplayMemoryState {
    supported: bool,
    owned: Vec<crate::proto::VdisplayMemoryEntry>,
}

static VDISP_MEMORY: LazyLock<Mutex<VdisplayMemoryState>> = LazyLock::new(Mutex::default);

pub fn vdisplay_memory_supported() -> bool {
    VDISP_MEMORY.lock().unwrap().supported
}

fn apply_vdisplay_memory_event(
    owned: &mut Vec<crate::proto::VdisplayMemoryEntry>,
    remembered: &mut Vec<crate::proto::VdisplaySpec>,
    remember_on: bool,
    event: crate::proto::VdisplayMemoryEvent,
) -> bool {
    match event {
        crate::proto::VdisplayMemoryEvent::Snapshot(entries) => {
            for entry in entries {
                if let Some(existing) = owned.iter_mut().find(|e| e.id.eq_ignore_ascii_case(&entry.id)) {
                    *existing = entry;
                } else {
                    owned.push(entry);
                }
            }
            false
        }
        crate::proto::VdisplayMemoryEvent::Created { id, spec } => {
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
                if saved_index.is_none() && before < crate::proto::MAX_REMEMBERED_VDISPLAYS {
                    saved_index = Some(before as u8);
                    remembered.push(spec);
                }
            }
            owned.push(crate::proto::VdisplayMemoryEntry { id, spec, saved_index });
            remembered.len() != before
        }
        crate::proto::VdisplayMemoryEvent::Closed { id } => {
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

pub fn on_vdisplay_memory(event: crate::proto::VdisplayMemoryEvent) {
    let mut g = VDISP_MEMORY.lock().unwrap();
    if matches!(event, crate::proto::VdisplayMemoryEvent::Snapshot(_)) {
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
    *VDISP_MEMORY.lock().unwrap() = VdisplayMemoryState::default();
    crate::toolbar::refresh();
}

pub fn toggle_remember_vdisplays() -> bool {
    let mut g = VDISP_MEMORY.lock().unwrap();
    let next_on = !crate::quality::remember_vdisplays();
    if next_on && !g.supported {
        return false;
    }
    let mut remembered = Vec::new();
    if next_on {
        remembered = g.owned.iter().take(crate::proto::MAX_REMEMBERED_VDISPLAYS).map(|e| e.spec).collect();
        for (i, e) in g.owned.iter_mut().enumerate() {
            e.saved_index = (i < crate::proto::MAX_REMEMBERED_VDISPLAYS).then_some(i as u8);
        }
    }
    crate::quality::set_remember_vdisplays(next_on, next_on.then_some(remembered));
    drop(g);
    crate::toolbar::refresh();
    next_on
}

// ---- lock keys sync (Caps Lock)

pub fn lock_keys_enabled() -> bool {
    crate::view::local().lock_keys_supported.load(Ordering::Acquire) & 1 != 0
}

pub fn enable_lock_keys(enabled: bool) {
    if enabled {
        crate::macviewer::sync_lock_keys_soon();
    }
}

pub(crate) fn sync_lock_keys_mask(caps_on: bool) {
    if lock_keys_enabled() && input() {
        send_input(Msg::LockKeys { valid: 1, mask: u8::from(caps_on) });
    }
}

// ---- pop-out display windows (child viewer processes)

struct DetachedChild {
    display: String,
    child: std::process::Child,
    _pipe: crate::popout_link::Pipe,
    since: Instant,
    shown: bool,
}

/// How long a pop-out window may take to show itself before its display counts as free again.
pub(crate) const START_GRACE: Duration = Duration::from_secs(120);

/// How long the menu says a window could not be opened.
const FAILED_SHOW: Duration = Duration::from_secs(10);

static PINNED: Mutex<Option<String>> = Mutex::new(None);
static DETACHED_CHILDREN: Mutex<Vec<DetachedChild>> = Mutex::new(Vec::new());
static DETACHED_FAILED: Mutex<Vec<(String, Instant)>> = Mutex::new(Vec::new());

pub fn set_parent(_parent: isize) {}

pub fn set_detached(display: &str) {
    *PINNED.lock().unwrap_or_else(|e| e.into_inner()) = Some(display.to_owned());
}

pub fn detached() -> bool {
    PINNED.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

pub fn pinned_display() -> Option<String> {
    PINNED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn this_window() -> isize {
    std::process::id() as isize
}

pub fn track_detached(display: String, mut child: std::process::Child, pipe: crate::popout_link::Pipe) {
    if is_closed() {
        let _ = child.kill();
        let _ = child.wait();
        return;
    }
    DETACHED_CHILDREN.lock().unwrap_or_else(|e| e.into_inner()).push(DetachedChild {
        display,
        child,
        _pipe: pipe,
        since: Instant::now(),
        shown: false,
    });
}

fn prune_detached(g: &mut Vec<DetachedChild>) {
    g.retain_mut(|d| {
        match d.child.try_wait() {
            Ok(None) => {}
            Ok(Some(code)) => {
                if !code.success() && !d.shown {
                    mark_failed(&d.display);
                }
                return false;
            }
            Err(_) => return false,
        }
        if d.shown || d.since.elapsed() < START_GRACE {
            return true;
        }
        if crate::winlist::pid_has_onscreen_window(d.child.id()) {
            d.shown = true;
            return true;
        }
        mark_failed(&d.display);
        let _ = d.child.kill();
        let _ = d.child.wait();
        false
    });
}

pub fn tracked_child(display: &str) -> Option<u32> {
    let mut g = DETACHED_CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
    prune_detached(&mut g);
    g.iter().find_map(|d| (d.display == display).then_some(d.child.id()))
}

pub fn opening_ids() -> Vec<String> {
    let mut g = DETACHED_CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
    prune_detached(&mut g);
    let mut out = Vec::new();
    for d in g.iter_mut() {
        if d.shown {
            continue;
        }
        if crate::winlist::pid_has_onscreen_window(d.child.id()) {
            d.shown = true;
        } else {
            out.push(d.display.clone());
        }
    }
    out
}

pub fn failed_ids() -> Vec<String> {
    let mut g = DETACHED_FAILED.lock().unwrap_or_else(|e| e.into_inner());
    g.retain(|(_, at)| at.elapsed() < FAILED_SHOW);
    g.iter().map(|(d, _)| d.clone()).collect()
}

pub fn focus_tracked_child(pid: u32, _display: &str) {
    autoreleasepool(|_| {
        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid as i32) {
            let _ = app.activateWithOptions(NSApplicationActivationOptions::empty());
        }
    });
}

pub fn preparing_display(_label: &str, open: impl FnOnce(&dyn Fn() -> bool) -> Result<()>) -> Result<()> {
    open(&is_closed)
}

pub fn show_popout_error(_label: &str, message: String) {
    set_vdisplay_error(message);
}

pub fn starting_child_shown(pid: u32) -> Option<bool> {
    let mut g = DETACHED_CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
    let d = g.iter_mut().find(|d| d.child.id() == pid)?;
    if !matches!(d.child.try_wait(), Ok(None)) {
        return None;
    }
    if d.shown {
        return Some(true);
    }
    drop(g);
    let shown = crate::winlist::pid_has_onscreen_window(pid);
    if shown {
        let mut g = DETACHED_CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(d) = g.iter_mut().find(|d| d.child.id() == pid) {
            d.shown = true;
        }
    }
    Some(shown)
}

pub fn cancel_starting_child(pid: u32) {
    let mut g = DETACHED_CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
    let Some(i) = g.iter().position(|d| d.child.id() == pid) else {
        return;
    };
    let mut d = g.swap_remove(i);
    drop(g);
    drop(d._pipe);
    if !matches!(d.child.try_wait(), Ok(None)) {
        return;
    }
    if unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) } == 0 {
        let deadline = Instant::now() + Duration::from_millis(500);
        while Instant::now() < deadline {
            if !matches!(d.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let _ = d.child.kill();
    let _ = d.child.wait();
}

pub fn mark_failed(display: &str) {
    DETACHED_FAILED.lock().unwrap_or_else(|e| e.into_inner()).push((display.to_string(), Instant::now()));
}

pub fn close_all_detached(timeout: Duration) {
    if detached() {
        return;
    }
    let children = std::mem::take(&mut *DETACHED_CHILDREN.lock().unwrap_or_else(|e| e.into_inner()));
    if children.is_empty() {
        return;
    }
    let mut closing = Vec::new();
    for DetachedChild { display, mut child, _pipe, .. } in children {
        drop(_pipe);
        if !matches!(child.try_wait(), Ok(None)) {
            continue;
        }
        let pid = child.id();
        if unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) } == 0 {
            closing.push((display, child));
        } else {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    let deadline = Instant::now() + timeout;
    while !closing.is_empty() && Instant::now() < deadline {
        closing.retain_mut(|(_, child)| matches!(child.try_wait(), Ok(None)));
        if !closing.is_empty() {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
    for (display, mut child) in closing {
        if matches!(child.try_wait(), Ok(None)) {
            log!("window for {display}: did not close in {}ms, ending it", timeout.as_millis());
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Relative (game) mouse state shared between the control session and AppKit UI.
pub(crate) mod game_mouse {
    use super::*;

    static MODE: AtomicU64 = AtomicU64::new(0);
    static CONNECTED: AtomicBool = AtomicBool::new(false);

    #[derive(Default)]
    struct Hint {
        stream: u32,
        want: bool,
        dirty: bool,
    }

    static HINT: Mutex<Hint> = Mutex::new(Hint { stream: 0, want: false, dirty: false });

    pub(crate) fn active() -> bool {
        MODE.load(Ordering::Acquire) & 1 != 0
    }

    pub(crate) fn set_active(on: bool) {
        set_host_cursor(None);
        if let Some(s) = STATE.get() {
            MODE.store((s.ctrl.elapsed_ms() << 1) | u64::from(on), Ordering::Release);
        } else {
            MODE.store(u64::from(on), Ordering::Release);
        }
    }

    pub(crate) fn accepts_motion(relative: bool, tick: Option<u32>, now: u64) -> bool {
        (!relative || CONNECTED.load(Ordering::Acquire)) && permits(MODE.load(Ordering::Acquire), relative, tick, now)
    }

    fn permits(mode: u64, relative: bool, tick: Option<u32>, now: u64) -> bool {
        if relative != (mode & 1 != 0) {
            return false;
        }
        let Some(tick) = tick else { return !relative };
        let age = (now as u32).wrapping_sub(tick) as u64;
        age <= now.saturating_sub(mode >> 1) && (!relative || age < 250)
    }

    pub(crate) fn connected(on: bool) {
        CONNECTED.store(on, Ordering::Release);
        if !on {
            begin_hint_stream();
        }
    }

    pub(crate) fn begin_hint_stream() -> u32 {
        set_host_cursor(None);
        let mut h = HINT.lock().unwrap();
        h.stream = h.stream.wrapping_add(1);
        h.want = false;
        h.dirty = true;
        let stream = h.stream;
        drop(h);
        crate::macviewer::wake_game_mouse();
        stream
    }

    pub(crate) fn remote_hint(stream: u32, want: bool) {
        let mut h = HINT.lock().unwrap();
        if h.stream != stream {
            return;
        }
        h.want = want;
        h.dirty = true;
        drop(h);
        crate::macviewer::wake_game_mouse();
    }

    pub(crate) fn take_remote_hint() -> Option<bool> {
        let mut h = HINT.lock().unwrap();
        if !h.dirty {
            return None;
        }
        h.dirty = false;
        Some(h.want)
    }
}
