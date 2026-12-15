use std::{
    cell::RefCell,
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
    Graphics::Gdi::ScreenToClient,
    UI::{
        HiDpi::GetDpiForWindow,
        WindowsAndMessaging::{
            DestroyCursor, GetClientRect, GetCursorPos, HCURSOR, HTCLIENT, PostMessageW, SendMessageW,
            SetCursor, WM_MOUSEMOVE, WM_SETCURSOR, WindowFromPoint,
        },
    },
};

use crate::{
    cursor::{self, CursorImage},
    log,
    proto::Msg,
    vp::letterbox,
};

use super::{PICTURE, STATE, WM_APP_CURSOR, active, current_monitor_wh, fullscreen, game_mouse, picture};

/// Maximum cached cursor images kept on the viewer (LRU).
const MAX_CURSORS: usize = 512;

/// Logical pixels from the top edge of the fullscreen picture where the local
/// arrow is always kept visible even when the host requests `Msg::CursorHidden`,
/// so the user can never fly blind while reaching the top fullscreen pill.
const FULLSCREEN_TOP_CURSOR_SAFE_PX: i32 = 20;

enum Shown {
    /// Nothing heard from the host yet: the local arrow.
    Local,
    Hidden,
    Remote(u32),
}

struct CursorStore {
    images: HashMap<u32, (CursorImage, u64)>,
    tick: u64,
    shown: Shown,
    evicted: Vec<u32>,
}

impl CursorStore {
    fn new() -> Self {
        Self { images: HashMap::new(), tick: 0, shown: Shown::Local, evicted: Vec::new() }
    }

    fn set_cursor_shape(&mut self, id: u32, image: CursorImage) {
        self.tick += 1;
        let t = self.tick;
        if self.images.contains_key(&id) {
            self.evicted.push(id);
        } else if self.images.len() >= MAX_CURSORS
            && let Some(old_id) = self.images.iter().min_by_key(|(_, (_, tk))| *tk).map(|(k, _)| *k)
        {
            self.images.remove(&old_id);
            self.evicted.push(old_id);
        }
        self.images.insert(id, (image, t));
        self.shown = Shown::Remote(id);
    }

    fn set_cursor_use(&mut self, id: u32) {
        self.tick += 1;
        let t = self.tick;
        if let Some((_, tk)) = self.images.get_mut(&id) {
            *tk = t;
        }
        self.shown = Shown::Remote(id);
    }
}

type CachedBgra = (u32, u16, u16, u16, u16, u16, u16, Arc<Vec<u8>>);

struct HostCursorState {
    /// Host-local cursor position in normalized stream coordinates (0..=65535), when not driven by controller.
    pos: Mutex<Option<(u16, u16)>>,
    dirty: AtomicBool,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Cached BGRA pixels for the currently active remote cursor shape `(shape_id, w, h, dw, dh, hx, hy, bgra)`.
    bgra_cache: Mutex<Option<CachedBgra>>,
}

impl HostCursorState {
    const fn new() -> Self {
        Self {
            pos: Mutex::new(None),
            dirty: AtomicBool::new(false),
            wake: Mutex::new(None),
            bgra_cache: Mutex::new(None),
        }
    }
}

/// Where `--cursor-dump` saves a picture of each cursor built (for tests).
static CURSOR_DUMP: OnceLock<PathBuf> = OnceLock::new();
/// The host's cursor images by id, filled from the network thread.
static CURSORS: LazyLock<Mutex<CursorStore>> = LazyLock::new(|| Mutex::new(CursorStore::new()));
static HOST_CURSOR_STATE: HostCursorState = HostCursorState::new();

thread_local! {
    /// Cursors built from the host's images, by id (`(scaled_w, scaled_h, HCURSOR)`).
    static BUILT: RefCell<HashMap<u32, (u16, u16, HCURSOR)>> = RefCell::default();
}

pub struct HostCursorOverlay {
    pub x_norm: u16,
    pub y_norm: u16,
    pub shape_id: u32,
    pub width: u16,
    pub height: u16,
    pub disp_w: u16,
    pub disp_h: u16,
    pub hot_x: u16,
    pub hot_y: u16,
    pub monitor_wh: Option<(u32, u32)>,
    pub bgra: Arc<Vec<u8>>,
}

pub fn set_cursor_dump(dir: PathBuf) {
    let _ = CURSOR_DUMP.set(dir);
}

/// Registers a callback invoked when the host-local cursor moves.
pub fn set_cursor_wake(cb: Arc<dyn Fn() + Send + Sync>) {
    *HOST_CURSOR_STATE.wake.lock().unwrap() = Some(cb);
}

pub fn set_host_cursor(pos: Option<(u16, u16)>) {
    let changed = {
        let mut g = HOST_CURSOR_STATE.pos.lock().unwrap();
        if *g == pos {
            false
        } else {
            *g = pos;
            true
        }
    };
    if changed {
        HOST_CURSOR_STATE.dirty.store(true, Ordering::Relaxed);
        if let Some(cb) = HOST_CURSOR_STATE.wake.lock().unwrap().clone() {
            cb();
        }
    }
}

pub fn take_host_cursor_dirty() -> bool {
    HOST_CURSOR_STATE.dirty.swap(false, Ordering::Relaxed)
}

pub fn host_cursor_overlay() -> Option<HostCursorOverlay> {
    if game_mouse::active() {
        return None;
    }
    let (x_norm, y_norm) = (*HOST_CURSOR_STATE.pos.lock().unwrap())?;
    let (shown_id, img_opt) = {
        let c = CURSORS.lock().unwrap();
        match c.shown {
            Shown::Hidden => return None,
            Shown::Local => (0u32, None),
            Shown::Remote(id) => (id, c.images.get(&id).map(|(img, _)| img.clone())),
        }
    };
    if let Some(img) = img_opt {
        let monitor_wh = current_monitor_wh();
        let mut cache = HOST_CURSOR_STATE.bgra_cache.lock().unwrap();
        if let Some((cid, w, h, dw, dh, hx, hy, ref px)) = *cache
            && cid == shown_id
        {
            return Some(HostCursorOverlay {
                x_norm,
                y_norm,
                shape_id: cid,
                width: w,
                height: h,
                disp_w: dw,
                disp_h: dh,
                hot_x: hx,
                hot_y: hy,
                monitor_wh,
                bgra: px.clone(),
            });
        }
        let (disp_w, disp_h) = img.display_size();
        let px = Arc::new(cursor::to_bgra(&img));
        *cache = Some((shown_id, img.width, img.height, disp_w, disp_h, img.hot_x, img.hot_y, px.clone()));
        return Some(HostCursorOverlay {
            x_norm,
            y_norm,
            shape_id: shown_id,
            width: img.width,
            height: img.height,
            disp_w,
            disp_h,
            hot_x: img.hot_x,
            hot_y: img.hot_y,
            monitor_wh,
            bgra: px,
        });
    }
    None
}

/// Target viewer cursor size in physical pixels so the cursor keeps the exact
/// proportion it has on the host's physical display inside the letterboxed picture.
pub fn viewer_cursor_target_size(
    disp_w: u16,
    disp_h: u16,
    stream: (u32, u32),
    client: (u32, u32),
    monitor_wh: Option<(u32, u32)>,
) -> (u16, u16) {
    let r = letterbox(stream, (client.0.max(1), client.1.max(1)));
    let pic_w = (r.right - r.left).max(1) as f64;
    let stream_w = stream.0.max(1) as f64;
    let stream_h = stream.1.max(1) as f64;
    let stream_aspect = stream_w / stream_h;
    let desktop_w = monitor_wh
        .filter(|&(mw, mh)| mw > 0 && mh > 0)
        .filter(|&(mw, mh)| {
            let ma = mw as f64 / mh as f64;
            (ma - stream_aspect).abs() <= stream_aspect * 0.03
        })
        .map_or(stream_w, |(mw, _)| mw as f64);
    let scale = (pic_w / desktop_w).max(0.01);
    let tw = ((disp_w.max(1) as f64) * scale).round().clamp(8.0, cursor::MAX_SIDE as f64) as u16;
    let th = ((disp_h.max(1) as f64) * scale).round().clamp(8.0, cursor::MAX_SIDE as f64) as u16;
    (tw, th)
}

/// A cursor message from the host (any thread).
pub fn remote_cursor(m: Msg) {
    let hidden = matches!(m, Msg::CursorHidden);
    {
        let mut c = CURSORS.lock().unwrap();
        match m {
            Msg::CursorShape { id, image } => {
                let (dw, dh) = image.display_size();
                log!(
                    "cursor {id}: {}x{} (host {}x{}) {}, hotspot ({}, {})",
                    image.width,
                    image.height,
                    dw,
                    dh,
                    if image.is_color() { "colour" } else { "monochrome" },
                    image.hot_x,
                    image.hot_y
                );
                c.set_cursor_shape(id, image);
            }
            Msg::CursorUse { id } => c.set_cursor_use(id),
            Msg::CursorHidden => {
                if !matches!(c.shown, Shown::Hidden) {
                    log!("cursor hidden");
                }
                c.shown = Shown::Hidden;
            }
            _ => return,
        }
    }
    if hidden {
        set_host_cursor(None);
    }
    let h = PICTURE.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), WM_APP_CURSOR, WPARAM(0), LPARAM(0));
        }
    }
}

/// Only hide the local pointer on `Msg::CursorHidden` in full screen; windowed
/// mode falls back to the local arrow so the user never flies blind.
pub(super) fn should_hide_cursor(is_fullscreen: bool) -> bool {
    is_fullscreen
}

fn should_hide_cursor_at(is_fullscreen: bool, cursor_y_in_pic: Option<i32>, top_safe_px: i32) -> bool {
    if !should_hide_cursor(is_fullscreen) {
        return false;
    }
    !matches!(cursor_y_in_pic, Some(y) if y <= top_safe_px)
}

fn hide_remote_cursor(is_fullscreen: bool, cursor_y: Option<i32>, safe_px: i32, manual_off: bool) -> bool {
    !manual_off && should_hide_cursor_at(is_fullscreen, cursor_y, safe_px)
}

fn drain_evicted_built(evicted: &[u32]) -> Vec<HCURSOR> {
    if evicted.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    BUILT.with_borrow_mut(|built| {
        for id in evicted {
            if let Some((_, _, h)) = built.remove(id) {
                out.push(h);
            }
        }
    });
    out
}

fn destroy_cursors(list: Vec<HCURSOR>) {
    for h in list {
        unsafe {
            let _ = DestroyCursor(h);
        }
    }
}

/// The cursor to show over the picture: None for the local arrow, Some(None) for no cursor.
/// Scaled strictly to the host's physical screen proportion inside the displayed video frame.
fn remote_hcursor() -> (Option<Option<HCURSOR>>, Vec<HCURSOR>) {
    let mut c = CURSORS.lock().unwrap();
    let evicted = std::mem::take(&mut c.evicted);
    let mut to_destroy = drain_evicted_built(&evicted);
    let id = match c.shown {
        Shown::Local => return (None, to_destroy),
        Shown::Hidden => {
            let pic = picture();
            let (cursor_y, safe_px) = if !pic.is_invalid() {
                let mut pt = POINT::default();
                let y = unsafe {
                    if GetCursorPos(&mut pt).is_ok() && ScreenToClient(pic, &mut pt).as_bool() {
                        Some(pt.y)
                    } else {
                        None
                    }
                };
                let dpi = unsafe { GetDpiForWindow(pic) }.max(96) as i32;
                (y, FULLSCREEN_TOP_CURSOR_SAFE_PX * dpi / 96)
            } else {
                (None, FULLSCREEN_TOP_CURSOR_SAFE_PX)
            };
            return (
                if hide_remote_cursor(fullscreen(), cursor_y, safe_px, game_mouse::show_arrow_after_manual_off()) {
                    Some(None)
                } else {
                    None
                },
                to_destroy,
            );
        }
        Shown::Remote(id) => id,
    };
    let stream = STATE.get().map(|s| *s.stream.lock().unwrap()).unwrap_or((1, 1));
    let mut pic_rect = RECT::default();
    let pic = picture();
    if !pic.is_invalid() {
        unsafe {
            let _ = GetClientRect(pic, &mut pic_rect);
        }
    }
    let client = (pic_rect.right.max(1) as u32, pic_rect.bottom.max(1) as u32);
    let mon_wh = current_monitor_wh();
    let res = BUILT.with_borrow_mut(|built| {
        let (img, _) = c.images.get(&id)?;
        let (disp_w, disp_h) = img.display_size();
        let (tw, th) = viewer_cursor_target_size(disp_w, disp_h, stream, client, mon_wh);
        if let Some(&(cw, ch, h)) = built.get(&id)
            && (cw, ch) == (tw, th)
        {
            return Some(Some(h));
        }
        match cursor::build_scaled(img, tw, th) {
            Ok(h) => {
                if let Some(dir) = CURSOR_DUMP.get() {
                    let scaled = cursor::scale_image(img, tw, th);
                    match cursor::dump(h, &scaled, &dir.join(format!("cursor-{id}.png"))) {
                        Ok(()) => log!("cursor {id} built at {}x{}, saved", scaled.width, scaled.height),
                        Err(e) => log!("cursor {id}: dump failed: {e:#}"),
                    }
                }
                if let Some((_, _, old)) = built.insert(id, (tw, th, h)) {
                    to_destroy.push(old);
                }
                Some(Some(h))
            }
            Err(e) => {
                log!("cursor {id}: {e:#}");
                None
            }
        }
    });
    (res, to_destroy)
}

/// Shows the current cursor now if the pointer is over the window, instead
/// of waiting for the next mouse move.
pub(super) fn refresh_cursor(hwnd: HWND) {
    let mut p = Default::default();
    unsafe {
        if GetCursorPos(&mut p).is_ok() && WindowFromPoint(p) == hwnd {
            SendMessageW(
                hwnd,
                WM_SETCURSOR,
                Some(WPARAM(hwnd.0 as usize)),
                Some(LPARAM((WM_MOUSEMOVE << 16 | HTCLIENT) as isize)),
            );
        }
    }
}

pub(super) fn set_cursor(lparam: LPARAM) -> bool {
    // Inactive or released input means the pointer is the local one again; watching
    // only (no input) still shows the host's cursor.
    let local = STATE.get().is_some_and(|s| s.input) && !active();
    if (lparam.0 & 0xffff) as u32 != HTCLIENT
        || local
        || crate::toolbar::has_modal_popup()
        || crate::toolbar::has_popup()
    {
        return false;
    }
    if game_mouse::active() {
        unsafe {
            SetCursor(None);
        }
        return true;
    }
    let (res, to_destroy) = remote_hcursor();
    let handled = match res {
        Some(h) => {
            unsafe { SetCursor(h) };
            true
        }
        None => false,
    };
    destroy_cursors(to_destroy);
    handled
}

pub(super) fn handle_app_cursor(hwnd: HWND) {
    if CURSOR_DUMP.get().is_some() {
        let (_, to_destroy) = remote_hcursor();
        destroy_cursors(to_destroy);
    }
    refresh_cursor(hwnd);
    let leftover = {
        let mut c = CURSORS.lock().unwrap();
        std::mem::take(&mut c.evicted)
    };
    destroy_cursors(drain_evicted_built(&leftover));
}

pub(super) fn clear_built_cursors() {
    BUILT.with_borrow_mut(|built| {
        for (_, (_, _, h)) in built.drain() {
            unsafe {
                let _ = DestroyCursor(h);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{should_hide_cursor_at, viewer_cursor_target_size};

    #[test]
    fn cursor_target_size_matches_host_physical_screen_proportion() {
        // PETERBOOK (2880x1920, 175% DPI, CursorBaseSize=48 -> disp=72x72)
        // viewed fullscreen on 2560x1440 monitor -> letterboxed picture is 2160x1440 (0.75x) -> 54x54.
        assert_eq!(
            viewer_cursor_target_size(72, 72, (2880, 1920), (2560, 1440), Some((2880, 1920))),
            (54, 54)
        );
        // Same host streamed at 720p (1080x720) in 2560x1440 fullscreen still uses 2880 monitor width -> 54x54.
        assert_eq!(
            viewer_cursor_target_size(72, 72, (1080, 720), (2560, 1440), Some((2880, 1920))),
            (54, 54)
        );
        // Local PC (2560x1440, 100% DPI, CursorBaseSize=48 -> disp=48x48) viewed fullscreen on 2560x1440 -> 48x48.
        assert_eq!(
            viewer_cursor_target_size(48, 48, (2560, 1440), (2560, 1440), Some((2560, 1440))),
            (48, 48)
        );
        // Windowed 85% (2176x1180 -> letterbox 1770x1180) of 2880x1920 -> 72 * 1770 / 2880 = 44.25 -> 44x44.
        assert_eq!(
            viewer_cursor_target_size(72, 72, (2880, 1920), (2176, 1180), Some((2880, 1920))),
            (44, 44)
        );
    }

    #[test]
    fn manual_off_uses_the_local_arrow_for_a_hidden_fullscreen_cursor() {
        assert!(!super::hide_remote_cursor(true, Some(300), 20, true));
        assert!(super::hide_remote_cursor(true, Some(300), 20, false));
        assert!(!super::hide_remote_cursor(true, Some(20), 20, false));
        assert!(!super::hide_remote_cursor(false, Some(300), 20, false));
    }

    #[test]
    fn fullscreen_hidden_cursor_stays_visible_in_top_safe_zone() {
        assert!(!should_hide_cursor_at(false, Some(0), 20));
        assert!(!should_hide_cursor_at(false, Some(500), 20));
        assert!(!should_hide_cursor_at(false, None, 20));
        assert!(!should_hide_cursor_at(true, Some(-2), 20));
        assert!(!should_hide_cursor_at(true, Some(0), 20));
        assert!(!should_hide_cursor_at(true, Some(20), 20));
        assert!(should_hide_cursor_at(true, Some(21), 20));
        assert!(should_hide_cursor_at(true, None, 20));
    }
}
