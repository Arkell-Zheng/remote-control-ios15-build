//! macOS plumbing shared by the `mac/` modules: the display rectangle the
//! host maps input into, CoreGraphics display queries, permission checks and
//! a few CoreFoundation helpers. Only the permission UI uses NSWorkspace.

#![allow(dead_code)]

use std::ffi::c_void;

/// A rectangle on the global desktop, in points (CoreGraphics global display
/// coordinates: origin at the top-left of the main display, y down). The same
/// field names as Win32's `RECT` so the shared host code reads the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

pub type CGDirectDisplayID = u32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}

impl CGRect {
    pub fn to_rect(self) -> Rect {
        Rect {
            left: self.origin.x.round() as i32,
            top: self.origin.y.round() as i32,
            right: (self.origin.x + self.size.width).round() as i32,
            bottom: (self.origin.y + self.size.height).round() as i32,
        }
    }
}

pub type CFTypeRef = *const c_void;
pub type CFStringRef = *const c_void;
pub type CFDictionaryRef = *const c_void;
pub type CFArrayRef = *const c_void;
pub type CGDisplayModeRef = *const c_void;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    pub fn CGMainDisplayID() -> CGDirectDisplayID;
    pub fn CGGetActiveDisplayList(max: u32, displays: *mut CGDirectDisplayID, count: *mut u32) -> i32;
    fn CGGetOnlineDisplayList(max: u32, displays: *mut CGDirectDisplayID, count: *mut u32) -> i32;
    pub(crate) fn CGDisplayIsActive(display: CGDirectDisplayID) -> u32;
    pub(crate) fn CGDisplayMirrorsDisplay(display: CGDirectDisplayID) -> CGDirectDisplayID;
    pub fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    pub fn CGDisplayPixelsWide(display: CGDirectDisplayID) -> usize;
    pub fn CGDisplayPixelsHigh(display: CGDirectDisplayID) -> usize;
    pub fn CGDisplayRotation(display: CGDirectDisplayID) -> f64;
    pub fn CGDisplayIsBuiltin(display: CGDirectDisplayID) -> u32;
    pub fn CGDisplayIsMain(display: CGDirectDisplayID) -> u32;
    pub fn CGDisplayIsAsleep(display: CGDirectDisplayID) -> u32;
    pub fn CGDisplayCopyDisplayMode(display: CGDirectDisplayID) -> CGDisplayModeRef;
    pub fn CGDisplayCopyAllDisplayModes(display: CGDirectDisplayID, options: CFDictionaryRef) -> CFArrayRef;
    pub fn CGDisplaySetDisplayMode(display: CGDirectDisplayID, mode: CGDisplayModeRef, options: CFDictionaryRef) -> i32;
    pub fn CGDisplayModeGetWidth(mode: CGDisplayModeRef) -> usize;
    pub fn CGDisplayModeGetHeight(mode: CGDisplayModeRef) -> usize;
    pub fn CGDisplayModeGetRefreshRate(mode: CGDisplayModeRef) -> f64;
    pub fn CGDisplayModeGetPixelWidth(mode: CGDisplayModeRef) -> usize;
    pub fn CGDisplayModeGetPixelHeight(mode: CGDisplayModeRef) -> usize;
    pub fn CGDisplayModeIsUsableForDesktopGUI(mode: CGDisplayModeRef) -> bool;
    pub fn CGDisplayModeRelease(mode: CGDisplayModeRef);
    pub static kCGDisplayShowDuplicateLowResolutionModes: CFStringRef;
    pub fn CGDisplayVendorNumber(display: CGDirectDisplayID) -> u32;
    pub fn CGDisplayModelNumber(display: CGDirectDisplayID) -> u32;
    pub fn CGDisplaySerialNumber(display: CGDirectDisplayID) -> u32;
    pub fn CGPreflightScreenCaptureAccess() -> bool;
    pub fn CGRequestScreenCaptureAccess() -> bool;
    pub fn CGPreflightPostEventAccess() -> bool;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    pub fn AXIsProcessTrusted() -> bool;
    pub fn AXIsProcessTrustedWithOptions(options: CFDictionaryRef) -> bool;
    pub static kAXTrustedCheckOptionPrompt: CFStringRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
    pub static kCFBooleanTrue: CFTypeRef;
    pub static kCFTypeDictionaryKeyCallBacks: c_void;
    pub static kCFTypeDictionaryValueCallBacks: c_void;
    pub fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_cb: *const c_void,
        value_cb: *const c_void,
    ) -> CFDictionaryRef;
}

/// Callers deciding whether a display exists must not turn a failed query
/// or a potentially truncated list into an authoritative snapshot.
pub(crate) fn try_active_displays() -> anyhow::Result<Vec<CGDirectDisplayID>> {
    let mut ids = [0u32; 64];
    let mut n = 0u32;
    let status = unsafe { CGGetActiveDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) };
    let mut v = checked_displays(status, &ids, n as usize)
        .map_err(|e| e.context("CGGetActiveDisplayList"))?;
    let main = unsafe { CGMainDisplayID() };
    v.sort_by_key(|&d| d != main);
    Ok(v)
}

/// Online displays also include sleeping screens and hardware mirrors.
pub(crate) fn try_online_displays() -> anyhow::Result<Vec<CGDirectDisplayID>> {
    let mut ids = [0u32; 64];
    let mut n = 0u32;
    let status = unsafe { CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut n) };
    checked_displays(status, &ids, n as usize).map_err(|e| e.context("CGGetOnlineDisplayList"))
}

pub(crate) fn online_displays() -> Vec<CGDirectDisplayID> {
    try_online_displays().unwrap_or_else(|e| {
        crate::log!("display query failed: {e:#}");
        Vec::new()
    })
}

fn checked_displays(status: i32, ids: &[u32], count: usize) -> anyhow::Result<Vec<u32>> {
    anyhow::ensure!(status == 0, "display query failed ({status})");
    anyhow::ensure!(count < ids.len(), "incomplete display list");
    let ids = &ids[..count];
    anyhow::ensure!(ids.iter().enumerate().all(|(i, &id)| id != 0 && !ids[..i].contains(&id)),
        "invalid display list");
    Ok(ids.to_vec())
}

/// Best-effort compatibility for cursor and encoder diagnostics only.
pub fn active_displays() -> Vec<CGDirectDisplayID> {
    try_active_displays().unwrap_or_default()
}

#[test]
fn only_successful_empty_queries_are_headless() {
    assert!(checked_displays(0, &[0], 0).unwrap().is_empty());
    assert!(checked_displays(1000, &[0], 0).is_err());
    assert!(checked_displays(0, &[1, 1, 0], 2).is_err());
    assert!(checked_displays(0, &[1, 2], 2).is_err());
    assert_eq!(checked_displays(0, &[4, 2, 0], 2).unwrap(), [4, 2]);
}

/// Normalizes CoreGraphics display rotation degrees into `0..360`.
pub fn normalize_rotation(deg: f64) -> u16 {
    if !deg.is_finite() {
        return 0;
    }
    (deg.round() as i32).rem_euclid(360) as u16
}

/// Aligns mode pixel dimensions with the display's rotated bounds orientation.
pub fn orient_pixels(pw: u32, ph: u32, bw: i32, bh: i32, rotation_deg: f64) -> (u32, u32) {
    let rot = normalize_rotation(rotation_deg);
    if matches!(rot, 90 | 270) && bw > 0 && bh > 0 && pw != ph && bw != bh && (pw > ph) != (bw > bh) {
        (ph, pw)
    } else {
        (pw, ph)
    }
}

/// Bounds in points on the global desktop.
pub fn display_bounds(d: CGDirectDisplayID) -> Rect {
    unsafe { CGDisplayBounds(d) }.to_rect()
}

/// Size in pixels of the display's current mode (Retina: twice its points).
/// Returns oriented pixel dimensions and refresh rate from a single `CGDisplayCopyDisplayMode` call.
pub fn display_pixels_and_hz(d: CGDirectDisplayID) -> ((u32, u32), u32) {
    let (pw, ph, hz) = unsafe {
        let mode = CGDisplayCopyDisplayMode(d);
        if mode.is_null() {
            (CGDisplayPixelsWide(d) as u32, CGDisplayPixelsHigh(d) as u32, 60)
        } else {
            let r = (
                CGDisplayModeGetPixelWidth(mode) as u32,
                CGDisplayModeGetPixelHeight(mode) as u32,
                {
                    let rate = CGDisplayModeGetRefreshRate(mode);
                    if rate >= 1.0 { rate.round() as u32 } else { 60 }
                },
            );
            CGDisplayModeRelease(mode);
            r
        }
    };
    let b = display_bounds(d);
    let rot = unsafe { CGDisplayRotation(d) };
    (orient_pixels(pw, ph, b.width(), b.height(), rot), hz)
}

pub fn display_pixels(d: CGDirectDisplayID) -> (u32, u32) {
    display_pixels_and_hz(d).0
}

#[test]
fn orient_pixels_swaps_unrotated_mode_dimensions_for_quarter_turns() {
    assert_eq!(normalize_rotation(0.0), 0);
    assert_eq!(normalize_rotation(45.0), 45);
    assert_eq!(normalize_rotation(90.0), 90);
    assert_eq!(normalize_rotation(180.0), 180);
    assert_eq!(normalize_rotation(270.0), 270);
    assert_eq!(normalize_rotation(-90.0), 270);
    assert_eq!(normalize_rotation(360.0), 0);
    assert_eq!(normalize_rotation(f64::NAN), 0);
    assert_eq!(normalize_rotation(f64::INFINITY), 0);
    assert_eq!(normalize_rotation(f64::NEG_INFINITY), 0);

    // 0, 180, non-right, and non-finite angles keep pixel dimensions as reported.
    assert_eq!(orient_pixels(3840, 2160, 1920, 1080, 0.0), (3840, 2160));
    assert_eq!(orient_pixels(3840, 2160, 1920, 1080, 180.0), (3840, 2160));
    assert_eq!(orient_pixels(3840, 2160, 1080, 1920, 45.0), (3840, 2160));
    assert_eq!(orient_pixels(3840, 2160, 1080, 1920, f64::INFINITY), (3840, 2160));
    assert_eq!(orient_pixels(3840, 2160, 1080, 1920, f64::NEG_INFINITY), (3840, 2160));

    // 90 and 270 degrees swap landscape mode pixels to match portrait bounds.
    assert_eq!(orient_pixels(3840, 2160, 1080, 1920, 90.0), (2160, 3840));
    assert_eq!(orient_pixels(3840, 2160, 1080, 1920, 270.0), (2160, 3840));
    assert_eq!(orient_pixels(3840, 2160, 1080, 1920, -90.0), (2160, 3840));

    // Already-oriented modes are not swapped a second time.
    assert_eq!(orient_pixels(2160, 3840, 1080, 1920, 90.0), (2160, 3840));
    assert_eq!(orient_pixels(2160, 3840, 1080, 1920, 270.0), (2160, 3840));

    // Degenerate bounds (non-positive width or height) never swap.
    assert_eq!(orient_pixels(3840, 2160, 0, 1920, 90.0), (3840, 2160));
    assert_eq!(orient_pixels(3840, 2160, 1080, 0, 90.0), (3840, 2160));
    assert_eq!(orient_pixels(3840, 2160, -1080, 1920, 90.0), (3840, 2160));
    assert_eq!(orient_pixels(3840, 2160, 1080, -1920, 270.0), (3840, 2160));

    // Square modes and square bounds remain unchanged.
    assert_eq!(orient_pixels(2048, 2048, 1024, 1024, 90.0), (2048, 2048));
    assert_eq!(orient_pixels(2048, 2048, 1024, 1024, 270.0), (2048, 2048));
    assert_eq!(orient_pixels(3840, 2160, 1080, 1080, 90.0), (3840, 2160));
    assert_eq!(orient_pixels(2160, 3840, 1080, 1080, 270.0), (2160, 3840));
}

/// Refresh rate in Hz; 60 when the display does not say (most built-in panels
/// report 0, ProMotion ones 120).
pub fn display_hz(d: CGDirectDisplayID) -> u32 {
    display_pixels_and_hz(d).1
}

static DISPLAY_CONFIG_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static DISPLAY_RECONFIG_ONCE: std::sync::Once = std::sync::Once::new();
static DISPLAY_RECONFIG_NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static DISPLAY_RECONFIG_WAKES: std::sync::Mutex<Vec<(u64, std::sync::Arc<dyn Fn() + Send + Sync>)>> =
    std::sync::Mutex::new(Vec::new());

unsafe extern "C-unwind" fn on_display_reconfig(
    _display: objc2_core_graphics::CGDirectDisplayID,
    _flags: objc2_core_graphics::CGDisplayChangeSummaryFlags,
    _user_info: *mut c_void,
) {
    DISPLAY_CONFIG_GEN.fetch_add(1, std::sync::atomic::Ordering::AcqRel);
    let wakes: Vec<_> = DISPLAY_RECONFIG_WAKES
        .lock()
        .map(|g| g.iter().map(|(_, w)| std::sync::Arc::clone(w)).collect())
        .unwrap_or_default();
    for wake in wakes {
        wake();
    }
}

pub fn ensure_display_reconfig_watch() {
    DISPLAY_RECONFIG_ONCE.call_once(|| {
        unsafe {
            let _ = objc2_core_graphics::CGDisplayRegisterReconfigurationCallback(
                Some(on_display_reconfig),
                std::ptr::null_mut(),
            );
        }
    });
}

pub fn display_config_gen() -> u64 {
    DISPLAY_CONFIG_GEN.load(std::sync::atomic::Ordering::Acquire)
}

pub struct DisplayReconfigWakeGuard {
    id: u64,
}

impl Drop for DisplayReconfigWakeGuard {
    fn drop(&mut self) {
        if let Ok(mut wakes) = DISPLAY_RECONFIG_WAKES.lock() {
            wakes.retain(|(id, _)| *id != self.id);
        }
    }
}

pub fn register_display_reconfig_wake(wake: std::sync::Arc<dyn Fn() + Send + Sync>) -> DisplayReconfigWakeGuard {
    ensure_display_reconfig_watch();
    let id = DISPLAY_RECONFIG_NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut wakes) = DISPLAY_RECONFIG_WAKES.lock() {
        wakes.push((id, wake));
    }
    DisplayReconfigWakeGuard { id }
}

/// Snapshot of a `CGDisplayMode` used to restore a physical display's prior mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayModeSpec {
    pub pt_w: usize,
    pub pt_h: usize,
    pub px_w: usize,
    pub px_h: usize,
    pub hz: f64,
}

unsafe fn mode_spec(mode: CGDisplayModeRef) -> DisplayModeSpec {
    unsafe {
        DisplayModeSpec {
            pt_w: CGDisplayModeGetWidth(mode),
            pt_h: CGDisplayModeGetHeight(mode),
            px_w: CGDisplayModeGetPixelWidth(mode),
            px_h: CGDisplayModeGetPixelHeight(mode),
            hz: CGDisplayModeGetRefreshRate(mode),
        }
    }
}

fn current_display_mode(d: CGDirectDisplayID) -> Option<DisplayModeSpec> {
    unsafe {
        let mode = CGDisplayCopyDisplayMode(d);
        if mode.is_null() {
            return None;
        }
        let spec = mode_spec(mode);
        CGDisplayModeRelease(mode);
        Some(spec)
    }
}

fn copy_all_display_modes(d: CGDirectDisplayID) -> Option<crate::macmedia::Cf> {
    unsafe {
        let keys = [kCGDisplayShowDuplicateLowResolutionModes as *const c_void];
        let values = [kCFBooleanTrue];
        let opts = crate::macmedia::Cf(CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const c_void,
        ));
        if opts.is_null() {
            return None;
        }
        let arr = crate::macmedia::Cf(CGDisplayCopyAllDisplayModes(d, opts.ptr()));
        (!arr.is_null()).then_some(arr)
    }
}

fn usable_modes(arr: &crate::macmedia::Cf) -> Vec<(CGDisplayModeRef, DisplayModeSpec)> {
    unsafe {
        let count = crate::macmedia::CFArrayGetCount(arr.ptr()).max(0);
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let mode = crate::macmedia::CFArrayGetValueAtIndex(arr.ptr(), i) as CGDisplayModeRef;
            if mode.is_null() || !CGDisplayModeIsUsableForDesktopGUI(mode) {
                continue;
            }
            let spec = mode_spec(mode);
            if spec.pt_w > 0 && spec.pt_h > 0 && spec.px_w > 0 && spec.px_h > 0 {
                out.push((mode, spec));
            }
        }
        out
    }
}

fn native_size(modes: &[(CGDisplayModeRef, DisplayModeSpec)]) -> Option<(usize, usize)> {
    modes
        .iter()
        .filter(|(_, m)| m.px_w == m.pt_w && m.px_h == m.pt_h)
        .max_by_key(|(_, m)| m.px_w.saturating_mul(m.px_h))
        .or_else(|| modes.iter().max_by_key(|(_, m)| m.px_w.saturating_mul(m.px_h)))
        .map(|(_, m)| (m.px_w, m.px_h))
}

fn aspect_matches(pt_w: usize, pt_h: usize, nat_w: usize, nat_h: usize) -> bool {
    if pt_w == 0 || pt_h == 0 || nat_w == 0 || nat_h == 0 {
        return false;
    }
    let lhs = (pt_w as u128) * (nat_h as u128);
    let rhs = (pt_h as u128) * (nat_w as u128);
    lhs.abs_diff(rhs) * 50 <= (pt_h as u128) * (nat_w as u128)
}

/// Maps a mode's logical point width relative to the display's native pixel width
/// onto the nearest standard `DPI_SCALE_STEPS` entry (`0` when out of range).
pub fn scale_percent_for_mode(native_pw: usize, pt_w: usize) -> u16 {
    if native_pw == 0 || pt_w == 0 {
        return 0;
    }
    let raw = (native_pw as f64 / pt_w as f64) * 100.0;
    let steps = crate::proto::DPI_SCALE_STEPS;
    if raw < steps[0] as f64 * 0.85 || raw > *steps.last().unwrap() as f64 * 1.15 {
        return 0;
    }
    *steps
        .iter()
        .min_by(|&&a, &&b| (a as f64 - raw).abs().total_cmp(&(b as f64 - raw).abs()))
        .unwrap()
}

/// Queries `(current_dpi, min_dpi, max_dpi)` for a physical display.
/// Returns `(current_dpi, 0, 0)` when no adjustable HiDPI scaling range exists.
pub fn display_dpi_info(d: CGDirectDisplayID) -> (u16, u16, u16) {
    let Some(cur) = current_display_mode(d) else { return (0, 0, 0); };
    let Some(arr) = copy_all_display_modes(d) else { return (0, 0, 0); };
    let modes = usable_modes(&arr);
    let Some((nat_w, nat_h)) = native_size(&modes) else { return (0, 0, 0); };
    let cur_pct = scale_percent_for_mode(nat_w, cur.pt_w);
    if cur_pct == 0 {
        return (0, 0, 0);
    }
    let (mut min_pct, mut max_pct) = (u16::MAX, 0u16);
    for (_, m) in &modes {
        if !aspect_matches(m.pt_w, m.pt_h, nat_w, nat_h) {
            continue;
        }
        let pct = scale_percent_for_mode(nat_w, m.pt_w);
        if pct == 0 {
            continue;
        }
        if pct > 100 && m.px_w <= m.pt_w {
            continue;
        }
        min_pct = min_pct.min(pct);
        max_pct = max_pct.max(pct);
    }
    if min_pct < max_pct {
        (cur_pct, min_pct, max_pct)
    } else {
        (cur_pct, 0, 0)
    }
}

/// Switches a physical display to the best matching mode for `percent` and returns
/// the mode that was active beforehand so callers can restore it.
pub fn set_display_dpi(d: CGDirectDisplayID, percent: u16) -> anyhow::Result<DisplayModeSpec> {
    let prev = current_display_mode(d).ok_or_else(|| anyhow::anyhow!("cannot read current display mode"))?;
    let arr = copy_all_display_modes(d).ok_or_else(|| anyhow::anyhow!("cannot enumerate display modes"))?;
    let modes = usable_modes(&arr);
    let (nat_w, nat_h) = native_size(&modes).ok_or_else(|| anyhow::anyhow!("no usable display modes"))?;
    let want = percent as f64;
    let best = modes
        .iter()
        .filter(|(_, m)| aspect_matches(m.pt_w, m.pt_h, nat_w, nat_h))
        .filter(|(_, m)| {
            let pct = scale_percent_for_mode(nat_w, m.pt_w);
            pct > 0 && (percent == 100 || m.px_w > m.pt_w)
        })
        .min_by(|(_, a), (_, b)| {
            let key = |m: &DisplayModeSpec| {
                let pct = scale_percent_for_mode(nat_w, m.pt_w);
                let step_diff = pct.abs_diff(percent);
                let hidpi_penalty = u8::from((percent == 100) != (m.px_w == m.pt_w));
                let raw = (nat_w as f64 / m.pt_w as f64) * 100.0;
                let raw_diff = ((raw - want).abs() * 100.0).round() as u32;
                let hz_diff = ((m.hz - prev.hz).abs() * 100.0).round() as u32;
                (step_diff, hidpi_penalty, raw_diff, hz_diff)
            };
            key(a).cmp(&key(b))
        })
        .map(|&(mode, _)| mode)
        .ok_or_else(|| anyhow::anyhow!("no display mode matching {percent}%"))?;
    let status = unsafe { CGDisplaySetDisplayMode(d, best, std::ptr::null()) };
    anyhow::ensure!(status == 0, "CGDisplaySetDisplayMode failed ({status})");
    Ok(prev)
}

/// Restores a physical display to a previously captured `DisplayModeSpec`.
pub fn restore_display_mode(d: CGDirectDisplayID, spec: DisplayModeSpec) -> anyhow::Result<()> {
    let arr = copy_all_display_modes(d).ok_or_else(|| anyhow::anyhow!("cannot enumerate display modes"))?;
    let modes = usable_modes(&arr);
    let best = modes
        .iter()
        .filter(|(_, m)| {
            m.pt_w == spec.pt_w && m.pt_h == spec.pt_h && m.px_w == spec.px_w && m.px_h == spec.px_h
        })
        .min_by(|(_, a), (_, b)| (a.hz - spec.hz).abs().total_cmp(&(b.hz - spec.hz).abs()))
        .map(|&(mode, _)| mode)
        .ok_or_else(|| {
            anyhow::anyhow!(
                "saved display mode {}x{} ({}x{}px) unavailable",
                spec.pt_w,
                spec.pt_h,
                spec.px_w,
                spec.px_h
            )
        })?;
    let status = unsafe { CGDisplaySetDisplayMode(d, best, std::ptr::null()) };
    anyhow::ensure!(status == 0, "CGDisplaySetDisplayMode restore failed ({status})");
    Ok(())
}

#[test]
fn scale_percent_for_mode_maps_native_and_hidpi_modes() {
    assert_eq!(scale_percent_for_mode(3840, 3840), 100);
    assert_eq!(scale_percent_for_mode(3840, 3008), 125);
    assert_eq!(scale_percent_for_mode(3840, 2560), 150);
    assert_eq!(scale_percent_for_mode(3840, 1920), 200);
    assert_eq!(scale_percent_for_mode(3024, 1512), 200);
    assert_eq!(scale_percent_for_mode(3024, 1800), 175);
    assert_eq!(scale_percent_for_mode(3024, 1352), 225);
    assert_eq!(scale_percent_for_mode(0, 1920), 0);
    assert_eq!(scale_percent_for_mode(1920, 0), 0);
    assert_eq!(scale_percent_for_mode(1920, 3840), 0);
}

/// Whether this process may read the screen (Screen Recording permission).
pub fn can_capture_screen() -> bool {
    unsafe { CGPreflightScreenCaptureAccess() }
}

/// Asks for Screen Recording permission once (the system shows its prompt the
/// first time; later it only opens nothing). Returns whether it is granted.
pub fn request_capture_screen() -> bool {
    unsafe { CGRequestScreenCaptureAccess() }
}

/// Whether this process may post keyboard and mouse events (Accessibility).
pub fn can_post_events() -> bool {
    unsafe { AXIsProcessTrusted() || CGPreflightPostEventAccess() }
}

/// One explicit prompt per click. AX's return value is the state *before* the
/// asynchronous prompt, not a refusal; do not follow it with a second request.
pub fn request_post_events() -> bool {
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt as *const c_void];
        let values = [kCFBooleanTrue];
        let dict = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const c_void,
        );
        if dict.is_null() {
            return false;
        }
        let ok = AXIsProcessTrustedWithOptions(dict);
        CFRelease(dict);
        ok || CGPreflightPostEventAccess()
    }
}

/// Lobby: (Screen Recording, Accessibility). Never use this cache to authorize input.
pub fn host_permissions() -> (bool, bool) {
    read_host_permissions(false)
}

/// A manual recheck or a return from Settings must not see the last cached value.
pub fn refresh_host_permissions() -> (bool, bool) {
    read_host_permissions(true)
}

fn read_host_permissions(force: bool) -> (bool, bool) {
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };
    static LAST: Mutex<Option<(Instant, (bool, bool))>> = Mutex::new(None);
    let mut g = LAST.lock().unwrap();
    if !force && let Some((at, v)) = *g && at.elapsed() < Duration::from_secs(2) {
        return v;
    }
    let v = (can_capture_screen(), can_post_events());
    *g = Some((Instant::now(), v));
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostPermission {
    Screen,
    Input,
}

impl HostPermission {
    fn service(self) -> &'static str {
        match self {
            Self::Screen => "ScreenCapture",
            Self::Input => "Accessibility",
        }
    }

    pub fn request(self) -> bool {
        match self {
            Self::Screen => can_capture_screen() || request_capture_screen(),
            Self::Input => can_post_events() || request_post_events(),
        }
    }

    pub fn open_settings(self) -> anyhow::Result<()> {
        use objc2_foundation::{NSString, NSURL};
        let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
        let opened = self.open_pane(objc2::available!(macos = 13.0), |url| {
            NSURL::URLWithString(&NSString::from_str(url)).is_some_and(|url| workspace.openURL(&url))
        });
        anyhow::ensure!(opened, "Could not open Privacy & Security");
        Ok(())
    }

    // Launch Services confirms a handoff, not which row Settings displayed.
    // Only try the legacy pane if the modern handoff failed, never on a timer.
    fn open_pane(self, modern: bool, mut open: impl FnMut(&str) -> bool) -> bool {
        let mut go = |pane: &str| open(&format!("x-apple.systempreferences:{pane}?Privacy_{}", self.service()));
        (modern && go("com.apple.settings.PrivacySecurity.extension")) || go("com.apple.preference.security")
    }

    /// Only after explicit confirmation for this one permission; never re-prompt here.
    pub fn reset(self) -> anyhow::Result<()> {
        running_app()?;
        let status = std::process::Command::new("/usr/bin/tccutil")
            .args(["reset", self.service(), BUNDLE_ID])
            .status()?;
        anyhow::ensure!(status.success(), "Could not reset {} ({status})", self.service());
        Ok(())
    }
}

const BUNDLE_ID: &str = "com.rc.remote-control";

/// Do not point at another installed copy or reset its permissions from a bare CLI.
fn running_app() -> anyhow::Result<objc2::rc::Retained<objc2_foundation::NSURL>> {
    let bundle = objc2_foundation::NSBundle::mainBundle();
    anyhow::ensure!(
        bundle.bundleIdentifier().is_some_and(|id| id.to_string() == BUNDLE_ID)
            && bundle.bundlePath().to_string().ends_with(".app"),
        "Launch Remote Control.app first"
    );
    Ok(bundle.bundleURL())
}

pub fn reveal_running_app() -> anyhow::Result<()> {
    let selection = objc2_foundation::NSArray::from_retained_slice(&[running_app()?]);
    objc2_app_kit::NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&selection);
    Ok(())
}

#[cfg(test)]
#[test]
fn permission_links_only_retry_failed_handoffs_and_keep_the_selected_permission() {
    for (item, name) in [(HostPermission::Screen, "ScreenCapture"), (HostPermission::Input, "Accessibility")] {
        let modern = format!("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_{name}");
        let legacy = format!("x-apple.systempreferences:com.apple.preference.security?Privacy_{name}");
        for (use_modern, first_ok, expected) in [
            (true, true, vec![&modern]),
            (true, false, vec![&modern, &legacy]),
            (false, true, vec![&legacy]),
        ] {
            let mut calls = Vec::new();
            assert!(item.open_pane(use_modern, |url| {
                calls.push(url.to_owned());
                first_ok || calls.len() == 2
            }));
            assert_eq!(calls.iter().collect::<Vec<_>>(), expected);
        }
        assert!(!item.open_pane(true, |_| false));
    }
}

/// Logs which of the two permissions are missing (the lobby shows the way to them).
pub fn log_host_permissions() {
    let (screen, input) = host_permissions();
    crate::log!(
        "macOS permissions: screen recording {}, accessibility {}",
        if screen { "granted" } else { "missing" },
        if input { "granted" } else { "missing" }
    );
}

/// Being controlled needs Screen Recording (the picture, system sound) and
/// Accessibility (keyboard and mouse): asks for whichever is missing, so the
/// system's prompts come when the Mac goes online, not when someone connects.
pub fn ask_host_permissions() {
    let screen = can_capture_screen() || request_capture_screen();
    let input = can_post_events() || request_post_events();
    crate::log!(
        "macOS permissions: screen recording {}, accessibility {}",
        if screen { "granted" } else { "missing (System Settings > Privacy & Security > Screen & System Audio Recording)" },
        if input { "granted" } else { "missing (System Settings > Privacy & Security > Accessibility)" }
    );
}

/// Runs `f` on a thread of its own while the main thread runs its event loop
/// (so AppKit views like `ctlbar` and pasteboard lazy providers receive events),
/// and gives back what `f` returns.
pub fn with_main_run_loop<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    use std::sync::{Arc, atomic::{AtomicBool, Ordering}};

    if let Some(mtm) = objc2::MainThreadMarker::new() {
        use objc2::rc::autoreleasepool;
        use objc2_app_kit::{
            NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType,
        };
        use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSPoint};

        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        app.finishLaunching();

        struct WakeAppOnExit(Arc<AtomicBool>);
        impl Drop for WakeAppOnExit {
            fn drop(&mut self) {
                self.0.store(true, Ordering::Release);
                dispatch2::DispatchQueue::main().exec_async(|| {
                    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
                    let app = NSApplication::sharedApplication(mtm);
                    if let Some(ev) = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
                        NSEventType::ApplicationDefined,
                        NSPoint::new(0.0, 0.0),
                        NSEventModifierFlags::empty(),
                        0.0,
                        0,
                        None,
                        0,
                        0,
                        0,
                    ) {
                        app.postEvent_atStart(&ev, true);
                    }
                });
            }
        }

        let finished = Arc::new(AtomicBool::new(false));
        let wake = WakeAppOnExit(finished.clone());
        let node = std::thread::Builder::new()
            .name("node".into())
            .stack_size(8 << 20)
            .spawn(move || {
                let _wake_on_return_or_panic = wake;
                f()
            })
            .expect("starting the node thread");

        let mode = unsafe { NSDefaultRunLoopMode };
        while !finished.load(Ordering::Acquire) {
            autoreleasepool(|_| {
                let until = NSDate::distantFuture();
                if let Some(ev) = app.nextEventMatchingMask_untilDate_inMode_dequeue(NSEventMask::Any, Some(&until), mode, true)
                    && !finished.load(Ordering::Acquire)
                {
                    app.sendEvent(&ev);
                }
            });
        }
        return node.join().unwrap_or_else(|_| panic!("the node thread ended without an answer"));
    }

    use objc2_core_foundation::{
        kCFRunLoopDefaultMode, CFRetained, CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext,
    };

    struct WakeOnExit {
        finished: Arc<AtomicBool>,
        source: CFRetained<CFRunLoopSource>,
        run_loop: CFRetained<CFRunLoop>,
    }
    // These retained handles are only used to signal/wake from the worker;
    // installing, servicing and removing the source stay on its owning thread.
    unsafe impl Send for WakeOnExit {}
    impl Drop for WakeOnExit {
        fn drop(&mut self) {
            self.finished.store(true, Ordering::Release);
            self.source.signal();
            self.run_loop.wake_up();
        }
    }

    unsafe extern "C-unwind" fn perform(_: *mut c_void) {}
    let mut context = CFRunLoopSourceContext {
        version: 0,
        info: std::ptr::null_mut(),
        retain: None,
        release: None,
        copyDescription: None,
        equal: None,
        hash: None,
        schedule: None,
        cancel: None,
        perform: Some(perform),
    };
    let run_loop = CFRunLoop::current().expect("getting the current run loop");
    let source = unsafe { CFRunLoopSource::new(None, 0, &mut context) }
        .expect("creating the node exit source");
    let finished = Arc::new(AtomicBool::new(false));
    let wake = WakeOnExit {
        finished: finished.clone(),
        source: source.clone(),
        run_loop: run_loop.clone(),
    };
    let node = std::thread::Builder::new()
        .name("node".into())
        .stack_size(8 << 20)
        .spawn(move || {
            let _wake_on_return_or_panic = wake;
            f()
        })
        .expect("starting the node thread");

    let mode = unsafe { kCFRunLoopDefaultMode };
    run_loop.add_source(Some(&source), mode);
    while !finished.load(Ordering::Acquire) {
        // A version-zero signal stays pending across the check/enter gap.
        // Return after a handled source instead of stopping unrelated nested loops.
        CFRunLoop::run_in_mode(mode, f64::MAX, true);
    }
    run_loop.remove_source(Some(&source), mode);
    node.join().unwrap_or_else(|_| panic!("the node thread ended without an answer"))
}

#[cfg(test)]
mod main_run_loop_tests {
    use super::with_main_run_loop;
    use std::sync::mpsc;
    use std::time::Duration;

    fn bounded(f: impl FnOnce() + Send + 'static) {
        let (tx, rx) = mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            f();
            drop(tx);
        });
        assert!(matches!(
            rx.recv_timeout(Duration::from_secs(10)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ), "run loop did not finish");
        thread.join().unwrap();
    }

    #[test]
    fn serves_default_mode_while_worker_waits() {
        use block2::RcBlock;
        use objc2_core_foundation::{kCFRunLoopDefaultMode, CFRunLoop};
        bounded(|| {
            let (tx, rx) = mpsc::channel();
            let event = RcBlock::new(move || { let _ = tx.send(42); });
            let mode = unsafe { kCFRunLoopDefaultMode }.unwrap();
            let run_loop = CFRunLoop::current().unwrap();
            unsafe { run_loop.perform_block(Some(mode.as_ref()), Some(&event)) };
            assert_eq!(with_main_run_loop(move || rx.recv().unwrap()), 42);
        });
    }

    #[test]
    fn idle_loop_reaches_a_blocking_wait() {
        use block2::RcBlock;
        use objc2_core_foundation::{
            kCFRunLoopDefaultMode, CFRunLoop, CFRunLoopActivity, CFRunLoopObserver,
        };
        bounded(|| {
            let (tx, rx) = mpsc::channel();
            let about_to_sleep = RcBlock::new(move |_: *mut CFRunLoopObserver, _: CFRunLoopActivity| {
                let _ = tx.send(());
            });
            let observer = unsafe {
                CFRunLoopObserver::with_handler(
                    None, CFRunLoopActivity::BeforeWaiting.bits(), false, 0, Some(&about_to_sleep),
                )
            }.unwrap();
            let run_loop = CFRunLoop::current().unwrap();
            let mode = unsafe { kCFRunLoopDefaultMode };
            // An observer alone doesn't keep an empty mode alive.
            run_loop.add_observer(Some(&observer), mode);
            with_main_run_loop(move || rx.recv().unwrap());
            run_loop.remove_observer(Some(&observer), mode);
        });
    }

    #[test]
    fn fast_returns_do_not_lose_the_exit_signal() {
        bounded(|| {
            for n in 0..64 {
                assert_eq!(with_main_run_loop(move || n), n);
            }
        });
    }

    #[test]
    fn worker_panic_keeps_the_original_error() {
        bounded(|| {
            let error = std::panic::catch_unwind(|| with_main_run_loop(|| panic!("worker")))
                .expect_err("worker panic was swallowed");
            assert_eq!(error.downcast_ref::<&str>(), Some(&"the node thread ended without an answer"));
            assert_eq!(with_main_run_loop(|| 7), 7);
        });
    }
}

/// Mach absolute time in nanoseconds (the clock ScreenCaptureKit and
/// CoreMedia stamp frames with).
pub fn host_time_ns() -> u64 {
    #[repr(C)]
    struct TimebaseInfo {
        numer: u32,
        denom: u32,
    }
    unsafe extern "C" {
        fn mach_absolute_time() -> u64;
        fn mach_timebase_info(info: *mut TimebaseInfo) -> i32;
    }
    static TB: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    let (n, d) = *TB.get_or_init(|| {
        let mut i = TimebaseInfo { numer: 1, denom: 1 };
        unsafe { mach_timebase_info(&mut i) };
        (i.numer.max(1), i.denom.max(1))
    });
    let t = unsafe { mach_absolute_time() };
    (t as u128 * n as u128 / d as u128) as u64
}

/// The computer's name as the Sharing settings show it ("Fernando's MacBook Pro").
pub fn computer_name() -> String {
    let out = std::process::Command::new("/usr/sbin/scutil").arg("--get").arg("ComputerName").output();
    if let Ok(o) = out
        && o.status.success()
    {
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if !s.is_empty() {
            return s;
        }
    }
    hostname()
}

pub fn hostname() -> String {
    let mut buf = [0u8; 256];
    if unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) } == 0 {
        let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let s = String::from_utf8_lossy(&buf[..n]).to_string();
        return s.trim_end_matches(".local").to_string();
    }
    "Mac".into()
}

/// `hw.model`, e.g. `MacBookPro18,3` or `Mac15,8`.
pub fn hw_model() -> String {
    let mut size: libc::size_t = 0;
    let name = c"hw.model";
    unsafe {
        if libc::sysctlbyname(name.as_ptr(), std::ptr::null_mut(), &mut size, std::ptr::null_mut(), 0) != 0 || size == 0 {
            return String::new();
        }
        let mut buf = vec![0u8; size];
        if libc::sysctlbyname(name.as_ptr(), buf.as_mut_ptr() as *mut c_void, &mut size, std::ptr::null_mut(), 0) != 0 {
            return String::new();
        }
        let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        String::from_utf8_lossy(&buf[..n]).to_string()
    }
}

/// Whether this Mac has a battery (a laptop): `pmset` lists an internal one.
pub fn has_battery() -> bool {
    let model = hw_model();
    if model.starts_with("MacBook") {
        return true;
    }
    std::process::Command::new("/usr/bin/pmset")
        .args(["-g", "batt"])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains("InternalBattery"))
        .unwrap_or(false)
}

/// The logged-in user's home folder.
pub fn home_dir() -> std::path::PathBuf {
    std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
}

// ---- one line of text into a picture (CoreText), for the QR card's caption

#[link(name = "CoreText", kind = "framework")]
unsafe extern "C" {
    fn CTFontCreateWithName(name: CFStringRef, size: f64, matrix: *const c_void) -> CFTypeRef;
    fn CTLineCreateWithAttributedString(s: CFTypeRef) -> CFTypeRef;
    fn CTLineGetTypographicBounds(line: CFTypeRef, ascent: *mut f64, descent: *mut f64, leading: *mut f64) -> f64;
    fn CTLineDraw(line: CFTypeRef, ctx: *mut c_void);
    static kCTFontAttributeName: CFStringRef;
    static kCTForegroundColorAttributeName: CFStringRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(cs: *mut c_void);
    fn CGBitmapContextCreate(data: *mut c_void, w: usize, h: usize, bpc: usize, bpr: usize, cs: *mut c_void, info: u32) -> *mut c_void;
    fn CGContextRelease(ctx: *mut c_void);
    fn CGContextSetTextPosition(ctx: *mut c_void, x: f64, y: f64);
    fn CGColorCreateGenericRGB(r: f64, g: f64, b: f64, a: f64) -> CFTypeRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringCreateWithBytes(alloc: *const c_void, bytes: *const u8, len: isize, encoding: u32, external: bool) -> CFStringRef;
    fn CFAttributedStringCreate(alloc: *const c_void, s: CFStringRef, attrs: CFDictionaryRef) -> CFTypeRef;
}

pub fn cf_string(s: &str) -> CFStringRef {
    unsafe { CFStringCreateWithBytes(std::ptr::null(), s.as_ptr(), s.len() as isize, 0x0800_0100, false) }
}

/// Draws `text` centred on one line into an opaque RGBA picture `w`×`h`
/// (`bottom_pad` pixels kept free at the bottom), `px` pixels high.
pub fn draw_text_line(rgba: &mut [u8], w: usize, h: usize, bottom_pad: usize, text: &str, px: f64, bold: bool, rgb: (u8, u8, u8)) {
    if w == 0 || h == 0 || !px.is_finite() || px <= 0.0 {
        return;
    }
    let Some(stride) = w.checked_mul(4) else { return };
    let Some(required) = stride.checked_mul(h) else { return };
    if required > rgba.len() { return; }

    // Each Create result owns a +1 reference. Early failures unwind the prefix already created.
    struct Owned(CFTypeRef);
    impl Owned {
        fn new(ptr: CFTypeRef) -> Option<Self> { (!ptr.is_null()).then(|| Self(ptr)) }
    }
    impl Drop for Owned {
        fn drop(&mut self) { unsafe { CFRelease(self.0) }; }
    }

    unsafe {
        let Some(name) = Owned::new(cf_string(if bold { "PingFangSC-Semibold" } else { "PingFangSC-Regular" })) else { return };
        let Some(font) = Owned::new(CTFontCreateWithName(name.0, px, std::ptr::null())) else { return };
        let Some(color) = Owned::new(CGColorCreateGenericRGB(rgb.0 as f64 / 255.0, rgb.1 as f64 / 255.0, rgb.2 as f64 / 255.0, 1.0)) else { return };
        let keys = [kCTFontAttributeName, kCTForegroundColorAttributeName];
        if keys.iter().any(|k| k.is_null()) { return; }
        let values = [font.0, color.0];
        let Some(attrs) = Owned::new(CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            2,
            &kCFTypeDictionaryKeyCallBacks as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const c_void,
        )) else { return };
        let Some(s) = Owned::new(cf_string(text)) else { return };
        let Some(astr) = Owned::new(CFAttributedStringCreate(std::ptr::null(), s.0, attrs.0)) else { return };
        let Some(line) = Owned::new(CTLineCreateWithAttributedString(astr.0)) else { return };
        let (mut ascent, mut descent, mut leading) = (0.0, 0.0, 0.0);
        let width = CTLineGetTypographicBounds(line.0, &mut ascent, &mut descent, &mut leading);
        if !width.is_finite() || !ascent.is_finite() || !descent.is_finite() { return; }

        let cs = CGColorSpaceCreateDeviceRGB();
        if cs.is_null() { return; }
        // kCGImageAlphaPremultipliedLast: RGBA, as the picture is (opaque here).
        let ctx = CGBitmapContextCreate(rgba.as_mut_ptr().cast(), w, h, 8, stride, cs, 1);
        CGColorSpaceRelease(cs);
        if ctx.is_null() { return; }

        // CoreGraphics counts y up from the bottom row.
        let x = ((w as f64 - width) / 2.0).max(0.0);
        let bottom = bottom_pad.min(h);
        let mid = bottom as f64 + (h - bottom) as f64 / 2.0;
        let y = mid - (ascent - descent) / 2.0;
        CGContextSetTextPosition(ctx, x, y);
        CTLineDraw(line.0, ctx);
        CGContextRelease(ctx);
    }
}
