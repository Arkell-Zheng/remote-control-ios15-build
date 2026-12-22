//! Layered custom-drawn unlock dialog matching `consent.rs` (solid rounded card,
//! 1px hairline border, Gaussian drop shadow, 160ms ease-out open animation) for
//! entering a password or triggering a saved-vault one-click unlock when a remote
//! host is locked.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HGLOBAL, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GW_OWNER, GetCursorPos, GetWindow,
    GetWindowRect, IDC_ARROW, IDC_HAND, IDC_IBEAM, IsWindow, IsWindowVisible, KillTimer,
    LoadCursorW, MSG, PostMessageW, RegisterClassW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetCursor, SetTimer, SetWindowPos, ShowWindow, WM_CAPTURECHANGED, WM_CHAR,
    WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_SETCURSOR, WM_SETFOCUS, WM_SETTINGCHANGE, WM_TIMER, WNDCLASSW,
    WS_EX_LAYERED, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::gdi::{Canvas, ease_out, rgb};
use crate::i18n::tr;
use crate::proto::{
    Msg, UNLOCK_CURTAIN_TIMEOUT, UNLOCK_DISABLED, UNLOCK_INVALID, UNLOCK_RATE_LIMITED,
    UNLOCK_STILL_LOCKED,
};
use crate::theme;

use super::{WM_APP_UNLOCK_DIALOG, hwnd, picture, send};

const CLASS: PCWSTR = w!("remote-control-unlock-dialog");

/// Card geometry in window units (96 DPI), matching `consent.rs`.
const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 216.0;
const RADIUS: f32 = 12.0;
const PAD: f32 = 22.0;
/// Room around the card for its Gaussian shadow.
const SIDE: f32 = 44.0;
const TOP: f32 = 26.0;
const BOTTOM: f32 = 66.0;

const OPEN_ANIM: Duration = Duration::from_millis(160);
const TIMER_CARET: usize = 1;
const TIMER_ANIM: usize = 2;
const CARET_MS: u32 = 530;
const MAX_PASSWORD_CHARS: usize = 256;
const CF_UNICODETEXT: u32 = 13;

enum Action {
    Open,
    Success,
    Error(String),
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    Close,
    Input,
    Eye,
    Remember,
    Saved,
    Unlock,
}

/// Colors matching `consent.rs` in each theme (solid card so text stays sharp).
struct Look {
    bg: COLORREF,
    title: COLORREF,
    body: COLORREF,
    muted: COLORREF,
    input_bg: COLORREF,
    input_edge: COLORREF,
    hover_bg: COLORREF,
    primary: [COLORREF; 3],
    secondary: ([COLORREF; 3], COLORREF),
    accent: COLORREF,
    error: COLORREF,
    white: COLORREF,
    edge: ([f32; 3], f32),
    shadow: (f32, f32, f32),
}

fn look() -> Look {
    let is_light = theme::light();
    let derived = theme::derive_theme(theme::axes(), is_light);
    let (p_base, p_hover, p_fg) = if derived.tinted {
        (
            theme::rgb_u32(derived.btn_primary),
            theme::rgb_u32(derived.btn_hover),
            theme::rgb_u32(derived.on_accent),
        )
    } else if is_light {
        (0x6b6d71, 0x5e6164, 0xffffff)
    } else {
        (0xa8abae, 0xb6b9bd, 0x101214)
    };
    let accent = if derived.tinted {
        p_base
    } else if is_light {
        0x167be8
    } else {
        0x5b9cff
    };
    let primary = [rgb(p_base), rgb(p_hover), rgb(p_fg)];
    if is_light {
        Look {
            bg: rgb(0xfbfbfc),
            title: rgb(0x1d1d1f),
            body: rgb(0x727277),
            muted: rgb(0x8e8e93),
            input_bg: rgb(0xffffff),
            input_edge: rgb(0xd2d4dc),
            hover_bg: rgb(0xedeff3),
            primary,
            secondary: ([rgb(0xf0f1f4), rgb(0xe5e7ec), rgb(0x1d1d1f)], rgb(0xd5d8e0)),
            accent: rgb(accent),
            error: rgb(0xd92d20),
            white: rgb(0xffffff),
            edge: ([0.0; 3], 0.12),
            shadow: (0.22, 16.0, 40.0),
        }
    } else {
        Look {
            bg: rgb(0x24252c),
            title: rgb(0xf5f5f7),
            body: rgb(0xa3a4ad),
            muted: rgb(0x767883),
            input_bg: rgb(0x1b1c22),
            input_edge: rgb(0x3a3c47),
            hover_bg: rgb(0x31333d),
            primary,
            secondary: ([rgb(0x31333d), rgb(0x3c3f4b), rgb(0xf5f5f7)], rgb(0x464956)),
            accent: rgb(accent),
            error: rgb(0xff6b63),
            white: rgb(0xffffff),
            edge: ([255.0; 3], 0.10),
            shadow: (0.45, 18.0, 48.0),
        }
    }
}

fn dpi_k(hwnd: HWND) -> f32 {
    unsafe { GetDpiForWindow(hwnd) }.max(96) as f32 / 96.0
}

fn card_size(dpi: f32) -> (i32, i32) {
    (((WIDTH + 2.0 * SIDE) * dpi).round() as i32, ((HEIGHT + TOP + BOTTOM) * dpi).round() as i32)
}

/// Maps card coordinates (window units, origin at card top-left) into the
/// offscreen bitmap, scaled around the card center for the open animation.
struct Geo {
    cx: f32,
    cy: f32,
    k: f32,
}

impl Geo {
    fn new(dpi: f32, scale: f32) -> Self {
        Self {
            cx: (SIDE + WIDTH / 2.0) * dpi,
            cy: (TOP + HEIGHT / 2.0) * dpi,
            k: dpi * scale,
        }
    }

    fn x(&self, u: f32) -> f32 {
        self.cx + (u - WIDTH / 2.0) * self.k
    }

    fn y(&self, v: f32) -> f32 {
        self.cy + (v - HEIGHT / 2.0) * self.k
    }

    fn rect(&self, [l, t, r, b]: [f32; 4]) -> RECT {
        RECT {
            left: self.x(l).round() as i32,
            top: self.y(t).round() as i32,
            right: self.x(r).round() as i32,
            bottom: self.y(b).round() as i32,
        }
    }

    fn back(&self, px: f32, py: f32) -> (f32, f32) {
        ((px - self.cx) / self.k + WIDTH / 2.0, (py - self.cy) / self.k + HEIGHT / 2.0)
    }
}

const R_TITLE: [f32; 4] = [PAD, 20.0, WIDTH - PAD - 30.0, 40.5];
const R_SUBTITLE: [f32; 4] = [PAD, 43.0, WIDTH - PAD - 30.0, 62.0];
const R_CLOSE: [f32; 4] = [WIDTH - PAD - 24.0, 17.0, WIDTH - PAD + 2.0, 43.0];
const R_INPUT: [f32; 4] = [PAD, 74.0, WIDTH - PAD, 110.0];
const R_EYE: [f32; 4] = [WIDTH - PAD - 32.0, 78.0, WIDTH - PAD - 4.0, 106.0];
const R_INPUT_TEXT: [f32; 4] = [PAD + 11.0, 74.0, WIDTH - PAD - 36.0, 110.0];
const R_CHECK_BOX: [f32; 4] = [PAD, 122.0, PAD + 15.0, 137.0];
const R_CHECK_LABEL: [f32; 4] = [PAD + 23.0, 119.5, WIDTH - PAD, 139.5];
const R_CHECK_HIT: [f32; 4] = [PAD, 118.0, WIDTH - PAD, 141.0];
const R_STATUS: [f32; 4] = [PAD, 144.0, WIDTH - PAD, 163.0];
const R_SAVED_BTN: [f32; 4] = [PAD, 168.0, PAD + 104.0, 198.0];
const R_UNLOCK_BTN: [f32; 4] = [WIDTH - PAD - 92.0, 168.0, WIDTH - PAD, 198.0];

fn hit_rect([l, t, r, b]: [f32; 4], x: f32, y: f32) -> bool {
    x >= l && x < r && y >= t && y < b
}

fn hit_card(x: f32, y: f32) -> bool {
    hit_rect([0.0, 0.0, WIDTH, HEIGHT], x, y)
}

fn hit_test(x: f32, y: f32, has_saved: bool) -> Option<Hit> {
    if hit_rect(R_CLOSE, x, y) {
        Some(Hit::Close)
    } else if hit_rect(R_EYE, x, y) {
        Some(Hit::Eye)
    } else if hit_rect(R_INPUT, x, y) {
        Some(Hit::Input)
    } else if hit_rect(R_CHECK_HIT, x, y) {
        Some(Hit::Remember)
    } else if has_saved && hit_rect(R_SAVED_BTN, x, y) {
        Some(Hit::Saved)
    } else if hit_rect(R_UNLOCK_BTN, x, y) {
        Some(Hit::Unlock)
    } else {
        None
    }
}

struct DialogData {
    at: (i32, i32),
    size: (i32, i32),
    anim: Option<Instant>,
    drag: Option<(POINT, (i32, i32))>,
    password: String,
    pending_save: Option<(String, String)>,
    high_surrogate: Option<u16>,
    reveal: bool,
    remember: bool,
    select_all: bool,
    focused: bool,
    caret_on: bool,
    status: String,
    is_error: bool,
    hover: Option<Hit>,
    pressed: Option<Hit>,
    tracking_mouse: bool,
    has_saved: bool,
}

impl Default for DialogData {
    fn default() -> Self {
        Self {
            at: (0, 0),
            size: (1, 1),
            anim: None,
            drag: None,
            password: String::new(),
            pending_save: None,
            high_surrogate: None,
            reveal: false,
            remember: false,
            select_all: false,
            focused: false,
            caret_on: true,
            status: String::new(),
            is_error: false,
            hover: None,
            pressed: None,
            tracking_mouse: false,
            has_saved: false,
        }
    }
}

impl DialogData {
    fn clear_password(&mut self) {
        crate::unlock_vault::wipe_string(&mut self.password);
        self.high_surrogate = None;
        self.select_all = false;
    }

    fn clear_pending_save(&mut self) {
        if let Some((_, mut secret)) = self.pending_save.take() {
            crate::unlock_vault::wipe_string(&mut secret);
        }
    }

    fn motion(&self) -> (f32, f32, bool) {
        let Some(since) = self.anim else { return (1.0, 1.0, false) };
        let t = since.elapsed().as_secs_f32() / OPEN_ANIM.as_secs_f32();
        if t >= 1.0 {
            return (1.0, 1.0, false);
        }
        let e = ease_out(t);
        (0.98 + 0.02 * e, e, true)
    }
}

static PENDING: Mutex<VecDeque<Action>> = Mutex::new(VecDeque::new());
static DIALOG_OPEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(crate) struct UnlockDialogState {
    hwnd: Cell<HWND>,
    data: RefCell<DialogData>,
}

impl UnlockDialogState {
    pub(crate) fn new() -> Self {
        Self {
            hwnd: Cell::new(HWND::default()),
            data: RefCell::new(DialogData::default()),
        }
    }
}

fn post(action: Action) {
    PENDING.lock().unwrap().push_back(action);
    let owner = hwnd();
    if !owner.is_invalid() {
        unsafe {
            let _ = PostMessageW(Some(owner), WM_APP_UNLOCK_DIALOG, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn open() {
    post(Action::Open);
}

pub fn on_result(ok: bool, reason: u8) {
    if ok {
        post(Action::Success);
    } else if reason == UNLOCK_DISABLED {
        post(Action::Close);
    } else {
        post(Action::Error(reason_text(reason).to_owned()));
    }
}

pub fn close() {
    post(Action::Close);
}

pub fn is_active() -> bool {
    DIALOG_OPEN.load(std::sync::atomic::Ordering::Acquire)
}

pub(super) fn wants_msg(msg: &MSG) -> bool {
    if !is_active() {
        return false;
    }
    let dlg = super::ui_ctx().unlock.hwnd.get();
    !dlg.is_invalid() && msg.hwnd == dlg
}

pub(super) fn hide_for_boss() {
    hide_dialog(true);
}

pub(super) fn process_on_ui(owner: HWND) {
    loop {
        let Some(action) = PENDING.lock().unwrap().pop_front() else { break };
        match action {
            Action::Open => show_dialog(owner, None, false),
            Action::Success => {
                commit_pending_save();
                hide_dialog(true);
            }
            Action::Error(msg) => {
                super::ui_ctx().unlock.data.borrow_mut().clear_pending_save();
                show_dialog(owner, Some(&msg), true);
            }
            Action::Close => hide_dialog(false),
        }
    }
}

pub(super) fn destroy_on_ui() {
    PENDING.lock().unwrap().clear();
    let state = &super::ui_ctx().unlock;
    let h = state.hwnd.replace(HWND::default());
    if !h.is_invalid() && unsafe { IsWindow(Some(h)).as_bool() } {
        unsafe { let _ = DestroyWindow(h); }
    } else {
        DIALOG_OPEN.store(false, std::sync::atomic::Ordering::Release);
        if let Ok(mut d) = state.data.try_borrow_mut() {
            d.clear_password();
            d.clear_pending_save();
            d.anim = None;
            d.drag = None;
        }
    }
}

fn commit_pending_save() {
    let pending = super::ui_ctx().unlock.data.borrow_mut().pending_save.take();
    if let Some((dev_id, mut secret)) = pending {
        let auto = crate::unlock_vault::list_meta().get(&dev_id).map_or(true, |m| m.auto);
        if let Err(e) = crate::unlock_vault::save(&dev_id, &secret, false, auto) {
            crate::log!("unlock vault save failed: {e:#}");
        }
        crate::unlock_vault::wipe_string(&mut secret);
    }
}

fn reason_text(reason: u8) -> &'static str {
    match reason {
        UNLOCK_RATE_LIMITED => tr("尝试过于频繁，请稍后重试", "Too many attempts, try again shortly"),
        UNLOCK_CURTAIN_TIMEOUT => tr("等待锁屏响应超时", "Lock screen did not respond in time"),
        UNLOCK_STILL_LOCKED | UNLOCK_INVALID => {
            tr("密码不正确或解锁失败，请重试", "Incorrect password or unlock failed")
        }
        _ => tr("远程解锁失败", "Remote unlock failed"),
    }
}

fn has_saved_vault() -> bool {
    crate::quality::current_device_id()
        .is_some_and(|id| crate::unlock_vault::list_meta().contains_key(&id))
}

fn reset_caret(hwnd: HWND, d: &mut DialogData) {
    d.caret_on = true;
    if d.focused {
        unsafe {
            let _ = SetTimer(Some(hwnd), TIMER_CARET, CARET_MS, None);
        }
    }
}

fn present(hwnd: HWND) {
    let ctx = super::ui_ctx();
    let Ok(mut d) = ctx.unlock.data.try_borrow_mut() else { return };
    if d.size.0 <= 1 || d.size.1 <= 1 {
        return;
    }
    let moving = draw(hwnd, &mut d);
    if !moving {
        unsafe { let _ = KillTimer(Some(hwnd), TIMER_ANIM); }
    }
}

fn show_dialog(owner: HWND, status: Option<&str>, is_error: bool) {
    if super::boss_hidden() {
        return;
    }
    let Some(dlg) = ensure_dialog(owner) else { return };
    let ctx = super::ui_ctx();
    let was_visible = unsafe { IsWindowVisible(dlg).as_bool() };
    {
        let mut d = ctx.unlock.data.borrow_mut();
        d.status = status.unwrap_or("").to_owned();
        d.is_error = is_error;
        d.has_saved = has_saved_vault();
        let dpi = dpi_k(dlg);
        d.size = card_size(dpi);
        if !was_visible {
            d.reveal = false;
            d.hover = None;
            d.pressed = None;
            d.drag = None;
            d.caret_on = true;
            d.anim = Some(Instant::now());
            let mut r = RECT::default();
            let target = if !picture().is_invalid() { picture() } else { owner };
            if unsafe { GetWindowRect(target, &mut r) }.is_ok() {
                let cx = (r.left + r.right) / 2;
                let cy = (r.top + r.bottom) / 2;
                d.at = (
                    cx - ((SIDE + WIDTH / 2.0) * dpi).round() as i32,
                    cy - ((TOP + HEIGHT / 2.0) * dpi).round() as i32,
                );
            }
        }
        draw(dlg, &mut d);
    }

    unsafe {
        if !was_visible {
            let _ = SetTimer(Some(dlg), TIMER_ANIM, 10, None);
        }
        let _ = ShowWindow(dlg, SW_SHOW);
        DIALOG_OPEN.store(true, std::sync::atomic::Ordering::Release);
        let _ = SetFocus(Some(dlg));
    }
}

fn hide_dialog(clear_pending: bool) {
    let ctx = super::ui_ctx();
    let dlg = ctx.unlock.hwnd.get();
    DIALOG_OPEN.store(false, std::sync::atomic::Ordering::Release);
    if let Ok(mut d) = ctx.unlock.data.try_borrow_mut() {
        d.clear_password();
        if clear_pending {
            d.clear_pending_save();
        }
        d.status.clear();
        d.is_error = false;
        d.hover = None;
        d.pressed = None;
        d.drag = None;
        d.anim = None;
        d.focused = false;
    }
    if !dlg.is_invalid() && unsafe { IsWindow(Some(dlg)).as_bool() } {
        unsafe {
            let _ = KillTimer(Some(dlg), TIMER_CARET);
            let _ = KillTimer(Some(dlg), TIMER_ANIM);
            let _ = ShowWindow(dlg, SW_HIDE);
        }
    }
}

fn ensure_dialog(owner: HWND) -> Option<HWND> {
    let state = &super::ui_ctx().unlock;
    unsafe {
        let existing = state.hwnd.get();
        if !existing.is_invalid()
            && IsWindow(Some(existing)).as_bool()
            && GetWindow(existing, GW_OWNER).ok() == Some(owner)
        {
            return Some(existing);
        }
        if !existing.is_invalid() && IsWindow(Some(existing)).as_bool() {
            let _ = DestroyWindow(existing);
        }
        let inst: HINSTANCE = GetModuleHandleW(None).ok()?.into();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(dlg_proc),
            hInstance: inst,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            hIcon: theme::icon(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassW(&wc);

        let dlg = CreateWindowExW(
            WS_EX_LAYERED,
            CLASS,
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            Some(owner),
            None,
            Some(inst),
            None,
        )
        .ok()?;

        state.hwnd.set(dlg);
        Some(dlg)
    }
}

fn submit_typed(dlg: HWND) {
    let ctx = super::ui_ctx();
    let secret = {
        let mut d = ctx.unlock.data.borrow_mut();
        if d.password.is_empty() {
            d.is_error = true;
            d.status = tr("请输入密码", "Please enter a password").to_owned();
            drop(d);
            present(dlg);
            return;
        }
        let secret = d.password.clone();
        d.clear_password();
        d.clear_pending_save();
        if d.remember && let Some(dev_id) = crate::quality::current_device_id() {
            d.pending_save = Some((dev_id, secret.clone()));
        }
        d.is_error = false;
        d.status = tr("正在解锁...", "Unlocking...").to_owned();
        secret
    };
    present(dlg);

    send(Msg::Unlock {
        secret,
        is_pin: false,
        auto: false,
    });
}

fn trigger_saved_unlock(dlg: HWND) {
    if super::input::request_manual_unlock() {
        let ctx = super::ui_ctx();
        let mut d = ctx.unlock.data.borrow_mut();
        d.clear_pending_save();
        d.is_error = false;
        d.status = tr("正在解锁...", "Unlocking...").to_owned();
        drop(d);
        present(dlg);
    }
}

fn paste_clipboard(dlg: HWND) {
    let pasted = unsafe {
        if OpenClipboard(Some(dlg)).is_err() {
            return;
        }
        let mut out = String::new();
        if let Ok(h) = GetClipboardData(CF_UNICODETEXT) {
            let ptr = GlobalLock(HGLOBAL(h.0)) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while len < MAX_PASSWORD_CHARS * 2 && *ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                out = String::from_utf16_lossy(slice)
                    .chars()
                    .filter(|&c| c != '\r' && c != '\n' && !c.is_control())
                    .collect();
                let _ = GlobalUnlock(HGLOBAL(h.0));
            }
        }
        let _ = CloseClipboard();
        out
    };
    if pasted.is_empty() {
        return;
    }
    let ctx = super::ui_ctx();
    let mut d = ctx.unlock.data.borrow_mut();
    if d.select_all {
        d.clear_password();
    }
    let cur = d.password.chars().count();
    for ch in pasted.chars().take(MAX_PASSWORD_CHARS.saturating_sub(cur)) {
        d.password.push(ch);
    }
    if d.is_error {
        d.is_error = false;
        d.status.clear();
    }
    reset_caret(dlg, &mut d);
    drop(d);
    present(dlg);
}

fn draw(hwnd: HWND, d: &mut DialogData) -> bool {
    let (scale, opacity, moving) = d.motion();
    if !moving {
        d.anim = None;
    }
    let lk = look();
    let dpi = dpi_k(hwnd);
    let g = Geo::new(dpi, scale);
    let (w, h) = d.size;
    let mut c = Canvas::offscreen(w, h, lk.bg);
    let px = |v: f32| (v * g.k).round() as i32;
    let pf = |v: f32| v * g.k;

    let f_title = c.font_weight(px(15.0), 600);
    let f_body = c.font(px(13.0), false);
    let f_small = c.font(px(12.5), false);

    // Title & subtitle (matching consent.rs 15px 600 + 13px regular).
    c.text(&g.rect(R_TITLE), tr("解锁远程设备", "Unlock Remote Device"), f_title, lk.title, false);
    c.text(
        &g.rect(R_SUBTITLE),
        tr("远程设备已锁屏，请输入解锁密码", "Remote device is locked. Enter password"),
        f_body,
        lk.body,
        false,
    );

    // Top-right close × button.
    let close_r = g.rect(R_CLOSE);
    let close_hot = d.hover == Some(Hit::Close) || d.pressed == Some(Hit::Close);
    if close_hot {
        c.round(&close_r, px(6.0), Some(lk.hover_bg), None);
    }
    let cx = (close_r.left + close_r.right) as f32 * 0.5;
    let cy = (close_r.top + close_r.bottom) as f32 * 0.5;
    let arm = pf(4.5);
    let close_col = if close_hot { lk.title } else { lk.body };
    c.lines(&[(cx - arm, cy - arm), (cx + arm, cy + arm)], pf(1.5), close_col);
    c.lines(&[(cx + arm, cy - arm), (cx - arm, cy + arm)], pf(1.5), close_col);

    // Password input well.
    let input_r = g.rect(R_INPUT);
    let input_text_r = g.rect(R_INPUT_TEXT);
    let edge_w = g.k.round().max(1.0) as i32;
    let input_outline = if d.focused { (lk.accent, edge_w) } else { (lk.input_edge, edge_w) };
    c.round(&input_r, px(7.0), Some(lk.input_bg), Some(input_outline));

    let draw_selection = |c: &Canvas, content_w: i32| {
        if d.select_all {
            let sel = RECT {
                left: input_text_r.left - px(2.0),
                top: input_text_r.top + px(7.0),
                right: (input_text_r.left + content_w + px(4.0)).min(input_text_r.right),
                bottom: input_text_r.bottom - px(7.0),
            };
            c.round_alpha(&sel, px(4.0), Some((lk.accent, 0.24)), None);
        }
    };

    let avail_w = (input_text_r.right - input_text_r.left).max(1);
    let caret_x = if d.password.is_empty() {
        let mut ph_r = input_text_r;
        ph_r.left += px(3.0);
        c.text(&ph_r, tr("输入密码...", "Enter password..."), f_body, lk.muted, false);
        input_text_r.left
    } else if !d.reveal {
        let count = d.password.chars().count() as i32;
        let step = px(10.0).max(6);
        let r = px(3.0).max(2);
        let max_dots = ((avail_w - px(4.0)) / step).max(1);
        let shown = count.min(max_dots);
        let total_w = (shown - 1) * step + r * 2;
        draw_selection(&c, total_w);
        let cy = (input_text_r.top + input_text_r.bottom) / 2;
        for i in 0..shown {
            c.circle(input_text_r.left + r + i * step, cy, r, Some(lk.title), None);
        }
        (input_text_r.left + total_w + px(3.0)).min(input_text_r.right - px(1.0))
    } else {
        let visible = tail_fitting(&c, &d.password, f_body, avail_w - px(2.0));
        let tw = c.text_width(visible, f_body);
        draw_selection(&c, tw);
        c.text(&input_text_r, visible, f_body, lk.title, false);
        (input_text_r.left + tw + px(1.0)).min(input_text_r.right - px(1.0))
    };

    if d.focused && d.caret_on && !d.select_all {
        let caret = RECT {
            left: caret_x,
            top: input_text_r.top + px(9.0),
            right: caret_x + edge_w,
            bottom: input_text_r.bottom - px(9.0),
        };
        c.fill(&caret, lk.accent);
    }

    // Reveal-password eye toggle.
    let eye_r = g.rect(R_EYE);
    let eye_hot = d.hover == Some(Hit::Eye) || d.pressed == Some(Hit::Eye);
    if eye_hot {
        c.round(&eye_r, px(6.0), Some(lk.hover_bg), None);
    }
    draw_eye_icon(&c, &eye_r, pf, d.reveal, if eye_hot || d.reveal { lk.title } else { lk.muted });

    // Remember-password checkbox.
    let cb_r = g.rect(R_CHECK_BOX);
    let rem_hot = d.hover == Some(Hit::Remember) || d.pressed == Some(Hit::Remember);
    if d.remember {
        c.round(&cb_r, px(4.0), Some(lk.accent), None);
        let l = cb_r.left as f32;
        let t = cb_r.top as f32;
        let s = (cb_r.right - cb_r.left) as f32;
        c.lines(
            &[
                (l + s * 0.24, t + s * 0.52),
                (l + s * 0.44, t + s * 0.72),
                (l + s * 0.78, t + s * 0.30),
            ],
            pf(1.7),
            lk.white,
        );
    } else {
        c.round(
            &cb_r,
            px(4.0),
            if rem_hot { Some(lk.hover_bg) } else { None },
            Some((if rem_hot { lk.accent } else { lk.input_edge }, edge_w)),
        );
    }
    c.text(
        &g.rect(R_CHECK_LABEL),
        tr("记住密码（下次自动解锁）", "Remember (auto-unlock next time)"),
        f_small,
        if rem_hot { lk.title } else { lk.body },
        false,
    );

    // Status / error line.
    if !d.status.is_empty() {
        c.text(&g.rect(R_STATUS), &d.status, f_small, if d.is_error { lk.error } else { lk.body }, false);
    }

    // Optional saved-vault button.
    if d.has_saved {
        let lit = d.hover == Some(Hit::Saved) || d.pressed == Some(Hit::Saved);
        let ([fill, fill_lit, fg], outline_col) = lk.secondary;
        let b = g.rect(R_SAVED_BTN);
        c.round(&b, px(7.0), Some(if lit { fill_lit } else { fill }), Some((outline_col, edge_w)));
        c.text(&b, tr("一键解锁", "Use Saved"), f_body, fg, true);
    }

    // Primary Unlock button (matching consent.rs Allow button).
    let ok_lit = d.hover == Some(Hit::Unlock) || d.pressed == Some(Hit::Unlock);
    let [p_fill, p_hover, p_fg] = lk.primary;
    let ok_r = g.rect(R_UNLOCK_BTN);
    c.round(&ok_r, px(7.0), Some(if ok_lit { p_hover } else { p_fill }), None);
    c.text(&ok_r, tr("解锁", "Unlock"), f_body, p_fg, true);

    let card = [g.x(0.0), g.y(0.0), g.x(WIDTH), g.y(HEIGHT)];
    c.present_card_layered(hwnd, d.at, card, RADIUS, g.k, lk.edge, lk.shadow, opacity);
    moving
}

fn tail_fitting<'a>(c: &Canvas, s: &'a str, font: windows::Win32::Graphics::Gdi::HFONT, max_w: i32) -> &'a str {
    if c.text_width(s, font) <= max_w {
        return s;
    }
    for (idx, _) in s.char_indices() {
        let sub = &s[idx..];
        if c.text_width(sub, font) <= max_w {
            return sub;
        }
    }
    ""
}

fn draw_eye_icon(c: &Canvas, r: &RECT, pf: impl Fn(f32) -> f32, revealed: bool, color: COLORREF) {
    let cx = (r.left + r.right) as f32 * 0.5;
    let cy = (r.top + r.bottom) as f32 * 0.5;
    let rx = pf(6.8);
    let ry = pf(4.0);
    c.lines(
        &[
            (cx - rx, cy),
            (cx - rx * 0.45, cy - ry),
            (cx + rx * 0.45, cy - ry),
            (cx + rx, cy),
            (cx + rx * 0.45, cy + ry),
            (cx - rx * 0.45, cy + ry),
            (cx - rx, cy),
        ],
        pf(1.3),
        color,
    );
    c.circle(cx.round() as i32, cy.round() as i32, pf(1.8).round().max(1.0) as i32, Some(color), None);
    if !revealed {
        c.lines(&[(cx - pf(5.5), cy + pf(5.0)), (cx + pf(5.5), cy - pf(5.0))], pf(1.4), color);
    }
}

fn mouse_xy(lp: LPARAM) -> (i32, i32) {
    ((lp.0 & 0xffff) as i16 as i32, ((lp.0 >> 16) & 0xffff) as i16 as i32)
}

fn card_xy(hwnd: HWND, scale: f32, x: i32, y: i32) -> (f32, f32) {
    Geo::new(dpi_k(hwnd), scale).back(x as f32 + 0.5, y as f32 + 0.5)
}

unsafe extern "system" fn dlg_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_SETTINGCHANGE => {
            present(hwnd);
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let ctx = super::ui_ctx();
            ctx.unlock.data.borrow_mut().size = card_size(dpi_k(hwnd));
            present(hwnd);
            LRESULT(0)
        }
        WM_SETFOCUS => {
            let ctx = super::ui_ctx();
            let mut d = ctx.unlock.data.borrow_mut();
            d.focused = true;
            reset_caret(hwnd, &mut d);
            drop(d);
            present(hwnd);
            LRESULT(0)
        }
        WM_KILLFOCUS => {
            let ctx = super::ui_ctx();
            let mut d = ctx.unlock.data.borrow_mut();
            d.focused = false;
            d.caret_on = false;
            drop(d);
            unsafe { let _ = KillTimer(Some(hwnd), TIMER_CARET); }
            present(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_ANIM => {
            present(hwnd);
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_CARET => {
            let ctx = super::ui_ctx();
            let mut d = ctx.unlock.data.borrow_mut();
            if d.focused {
                d.caret_on = !d.caret_on;
                drop(d);
                present(hwnd);
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            let mut pt = POINT::default();
            let hit = unsafe { GetCursorPos(&mut pt).is_ok() && ScreenToClient(hwnd, &mut pt).as_bool() }
                .then(|| {
                    let ctx = super::ui_ctx();
                    let d = ctx.unlock.data.borrow();
                    let (cx, cy) = card_xy(hwnd, d.motion().0, pt.x, pt.y);
                    hit_test(cx, cy, d.has_saved)
                })
                .flatten();
            let id = match hit {
                Some(Hit::Input) => IDC_IBEAM,
                Some(Hit::Close | Hit::Eye | Hit::Remember | Hit::Saved | Hit::Unlock) => IDC_HAND,
                None => IDC_ARROW,
            };
            unsafe {
                if let Ok(c) = LoadCursorW(None, id) {
                    let _ = SetCursor(Some(c));
                }
            }
            LRESULT(1)
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_xy(lp);
            let ctx = super::ui_ctx();
            let mut d = ctx.unlock.data.borrow_mut();
            if let Some((start_pt, start_at)) = d.drag {
                let mut cur = POINT::default();
                if unsafe { GetCursorPos(&mut cur) }.is_ok() {
                    let nx = start_at.0 + (cur.x - start_pt.x);
                    let ny = start_at.1 + (cur.y - start_pt.y);
                    d.at = (nx, ny);
                    unsafe {
                        let _ = SetWindowPos(hwnd, None, nx, ny, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                }
                return LRESULT(0);
            }
            if !d.tracking_mouse {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe { let _ = TrackMouseEvent(&mut t); }
                d.tracking_mouse = true;
            }
            let (cx, cy) = card_xy(hwnd, d.motion().0, x, y);
            let hit = hit_test(cx, cy, d.has_saved);
            if d.hover != hit {
                d.hover = hit;
                drop(d);
                present(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            let ctx = super::ui_ctx();
            let mut d = ctx.unlock.data.borrow_mut();
            d.tracking_mouse = false;
            if d.hover.take().is_some() {
                drop(d);
                present(hwnd);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let (x, y) = mouse_xy(lp);
            let (hit, in_card, at) = {
                let ctx = super::ui_ctx();
                let d = ctx.unlock.data.borrow();
                let (cx, cy) = card_xy(hwnd, d.motion().0, x, y);
                (hit_test(cx, cy, d.has_saved), hit_card(cx, cy), d.at)
            };
            unsafe { let _ = SetFocus(Some(hwnd)); }
            match hit {
                Some(Hit::Input) => {
                    let ctx = super::ui_ctx();
                    let mut d = ctx.unlock.data.borrow_mut();
                    d.select_all = false;
                    reset_caret(hwnd, &mut d);
                    drop(d);
                    present(hwnd);
                }
                Some(btn) => {
                    super::ui_ctx().unlock.data.borrow_mut().pressed = Some(btn);
                    unsafe { let _ = SetCapture(hwnd); }
                    present(hwnd);
                }
                None if in_card => {
                    let mut pt = POINT::default();
                    if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                        super::ui_ctx().unlock.data.borrow_mut().drag = Some((pt, at));
                        unsafe { let _ = SetCapture(hwnd); }
                    }
                }
                None => {}
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            let (x, y) = mouse_xy(lp);
            let (was_drag, action) = {
                let ctx = super::ui_ctx();
                let mut d = ctx.unlock.data.borrow_mut();
                if d.drag.take().is_some() {
                    (true, None)
                } else {
                    let pressed = d.pressed.take();
                    let (cx, cy) = card_xy(hwnd, d.motion().0, x, y);
                    let hit = hit_test(cx, cy, d.has_saved);
                    d.hover = hit;
                    (false, pressed.filter(|p| Some(*p) == hit))
                }
            };
            unsafe { let _ = ReleaseCapture(); }
            if was_drag {
                return LRESULT(0);
            }
            match action {
                Some(Hit::Close) => hide_dialog(true),
                Some(Hit::Eye) => {
                    let ctx = super::ui_ctx();
                    let mut d = ctx.unlock.data.borrow_mut();
                    d.reveal = !d.reveal;
                    reset_caret(hwnd, &mut d);
                    drop(d);
                    present(hwnd);
                }
                Some(Hit::Remember) => {
                    let ctx = super::ui_ctx();
                    let mut d = ctx.unlock.data.borrow_mut();
                    d.remember = !d.remember;
                    drop(d);
                    present(hwnd);
                }
                Some(Hit::Saved) => trigger_saved_unlock(hwnd),
                Some(Hit::Unlock) => submit_typed(hwnd),
                Some(Hit::Input) | None => present(hwnd),
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            let ctx = super::ui_ctx();
            let mut d = ctx.unlock.data.borrow_mut();
            d.drag = None;
            if d.pressed.take().is_some() {
                drop(d);
                present(hwnd);
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = VIRTUAL_KEY(wp.0 as u16);
            let ctrl = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) } < 0;
            match vk {
                VK_RETURN => {
                    submit_typed(hwnd);
                    return LRESULT(0);
                }
                VK_ESCAPE => {
                    hide_dialog(true);
                    return LRESULT(0);
                }
                VK_BACK => {
                    let ctx = super::ui_ctx();
                    let mut d = ctx.unlock.data.borrow_mut();
                    if ctrl || d.select_all {
                        d.clear_password();
                    } else {
                        d.password.pop();
                    }
                    reset_caret(hwnd, &mut d);
                    drop(d);
                    present(hwnd);
                    return LRESULT(0);
                }
                VK_DELETE => {
                    let ctx = super::ui_ctx();
                    let mut d = ctx.unlock.data.borrow_mut();
                    if d.select_all {
                        d.clear_password();
                        reset_caret(hwnd, &mut d);
                        drop(d);
                        present(hwnd);
                    }
                    return LRESULT(0);
                }
                VIRTUAL_KEY(0x41) if ctrl => {
                    let ctx = super::ui_ctx();
                    let mut d = ctx.unlock.data.borrow_mut();
                    if !d.password.is_empty() {
                        d.select_all = true;
                        drop(d);
                        present(hwnd);
                    }
                    return LRESULT(0);
                }
                VIRTUAL_KEY(0x56) if ctrl => {
                    paste_clipboard(hwnd);
                    return LRESULT(0);
                }
                _ => {}
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        WM_CHAR => {
            let unit = wp.0 as u16;
            if unit < 0x20 || unit == 0x7f {
                return LRESULT(0);
            }
            let ctx = super::ui_ctx();
            let mut d = ctx.unlock.data.borrow_mut();
            let ch = if (0xD800..=0xDBFF).contains(&unit) {
                d.high_surrogate = Some(unit);
                return LRESULT(0);
            } else if (0xDC00..=0xDFFF).contains(&unit) {
                let Some(hi) = d.high_surrogate.take() else { return LRESULT(0) };
                let cp = 0x10000 + (((hi as u32 - 0xD800) << 10) | (unit as u32 - 0xDC00));
                char::from_u32(cp)
            } else {
                d.high_surrogate = None;
                char::from_u32(unit as u32)
            };
            if let Some(ch) = ch {
                if d.select_all {
                    d.clear_password();
                }
                if d.password.chars().count() < MAX_PASSWORD_CHARS {
                    d.password.push(ch);
                }
                if d.is_error {
                    d.is_error = false;
                    d.status.clear();
                }
                reset_caret(hwnd, &mut d);
                drop(d);
                present(hwnd);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            hide_dialog(true);
            LRESULT(0)
        }
        WM_DESTROY => {
            let state = &super::ui_ctx().unlock;
            if let Ok(mut d) = state.data.try_borrow_mut() {
                d.clear_password();
                d.clear_pending_save();
                d.anim = None;
                d.drag = None;
            }
            if state.hwnd.get() == hwnd {
                state.hwnd.set(HWND::default());
            }
            DIALOG_OPEN.store(false, std::sync::atomic::Ordering::Release);
            unsafe {
                let _ = KillTimer(Some(hwnd), TIMER_CARET);
                let _ = KillTimer(Some(hwnd), TIMER_ANIM);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}
