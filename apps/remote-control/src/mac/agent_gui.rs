//! macOS: agent GUI primitives (`remote-control windows / shot / ui …` sent to
//! this Mac). Matches the Windows `agent_gui.rs` JSON schema while using
//! ScreenCaptureKit (`SCScreenshotManager`) for screenshots, the macOS
//! Accessibility API (`AXUIElement`) for UI tree inspection & actions, and
//! `mac/inject.rs` for input injection.

#![allow(dead_code, non_upper_case_globals)]

use std::{
    collections::VecDeque,
    ffi::c_void,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};

use crate::{
    inject::Injector,
    macmedia::{
        CFArrayGetCount, CFArrayGetValueAtIndex, CFArrayRef, CFBooleanGetValue, CFGetTypeID, CFNumberGetValue,
        CFStringRef, CFTypeRef, Cf, cf_str, kCFNumberFloat64Type, kCFNumberSInt64Type, string_of,
    },
    macsck::{ShotTarget, capture_shot},
    macsys::{self, CGPoint, CGRect, CGSize, Rect},
    monitors,
    proto::MonitorDesc,
    vdisplay::VirtualDisplayManager,
    winlist::{self, AXUIElementRef, ax_bool, ax_copy_attr, ax_settable, ax_string},
};

const kAXValueCGPointType: u32 = 1;
const kAXValueCGSizeType: u32 = 2;
const AX_TIMEOUT_S: f32 = 0.5;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementSetAttributeValue(e: AXUIElementRef, attr: CFStringRef, value: CFTypeRef) -> i32;
    fn AXUIElementCopyActionNames(e: AXUIElementRef, out: *mut CFArrayRef) -> i32;
    fn AXUIElementPerformAction(e: AXUIElementRef, action: CFStringRef) -> i32;
    fn AXValueGetValue(v: CFTypeRef, ty: u32, out: *mut c_void) -> bool;
    fn AXUIElementSetMessagingTimeout(e: AXUIElementRef, seconds: f32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFStringGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
}

/// JSON request sent inside `term::Open::text` when `what == What::Gui`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GuiReq {
    Windows {
        #[serde(default)]
        filter: String,
        /// Optional wait timeout in ms: polls every 100ms until a matching window appears.
        #[serde(default)]
        wait_ms: u32,
    },
    Shot {
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        monitor: Option<u8>,
        #[serde(default)]
        region: Option<[i32; 4]>,
        #[serde(default = "default_max_width")]
        max_width: u32,
        #[serde(default)]
        vdisplay: bool,
        /// Output image format: `"jpg"` (default, fast & small) or `"png"`.
        #[serde(default = "default_shot_format")]
        format: String,
        /// JPEG quality 1..=100 (default 82).
        #[serde(default = "default_jpg_quality")]
        quality: u8,
    },
    UiTree {
        hwnd: u64,
        #[serde(default = "default_max_depth")]
        max_depth: usize,
        #[serde(default = "default_max_nodes")]
        max_nodes: usize,
    },
    UiInvoke {
        hwnd: u64,
        #[serde(default)]
        name: String,
        #[serde(default)]
        auto_id: String,
        #[serde(default)]
        control_type: String,
    },
    UiSetValue {
        hwnd: u64,
        #[serde(default)]
        name: String,
        #[serde(default)]
        auto_id: String,
        value: String,
    },
    UiClick {
        x: i32,
        y: i32,
        #[serde(default)]
        button: u8,
        #[serde(default)]
        double: bool,
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        bg: bool,
        #[serde(default)]
        vdisplay: bool,
    },
    UiType {
        text: String,
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        enter: bool,
        #[serde(default)]
        vdisplay: bool,
        /// Force raw Unicode key events instead of fast clipboard Cmd+V paste for long text.
        #[serde(default)]
        raw_keys: bool,
    },
    UiKey {
        combo: String,
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        vdisplay: bool,
    },
    UiScroll {
        x: i32,
        y: i32,
        delta: i16,
        #[serde(default)]
        horizontal: bool,
    },
    UiFocus {
        hwnd: u64,
        #[serde(default)]
        vdisplay: bool,
    },
}

fn default_max_width() -> u32 {
    1280
}
fn default_shot_format() -> String {
    "jpg".to_string()
}
fn default_jpg_quality() -> u8 {
    82
}
fn default_max_depth() -> usize {
    6
}
fn default_max_nodes() -> usize {
    120
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: u8,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
    pub is_virtual: bool,
    pub slot: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: u64,
    pub title: String,
    pub app_name: String,
    pub monitor: u8,
    pub minimized: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UiNodeInfo {
    pub id: String,
    pub control_type: String,
    pub name: String,
    pub auto_id: String,
    pub value: String,
    pub rect: [i32; 4],
    pub enabled: bool,
    pub patterns: Vec<String>,
    pub depth: usize,
}

/// Host execution result: JSON metadata + optional image binary payload (for `Shot`).
pub struct GuiResp {
    pub json: serde_json::Value,
    pub binary: Option<Vec<u8>>,
}

fn require_desktop() -> Result<()> {
    let env = crate::term_proc::env_state();
    if env != "desktop" {
        bail!("no active user desktop (host env={env}); use `exec`/`cp` for headless/locked control");
    }
    Ok(())
}

fn require_screen_permission() -> Result<()> {
    if !macsys::can_capture_screen() {
        bail!(
            "Screen Recording permission is required on macOS (grant access in System Settings -> Privacy & Security -> Screen & System Audio Recording)"
        );
    }
    Ok(())
}

fn require_input_permission() -> Result<()> {
    if !macsys::can_post_events() {
        bail!(
            "Accessibility permission is required on macOS (grant access in System Settings -> Privacy & Security -> Accessibility)"
        );
    }
    Ok(())
}

fn require_no_consent_prompt() -> Result<()> {
    if crate::consent::is_prompt_active() {
        bail!("refused while a local consent prompt is active on this Mac");
    }
    Ok(())
}

fn probe_monitors(vdisplay: Option<&VirtualDisplayManager>) -> Vec<MonitorDesc> {
    let sel = monitors::Selection::default();
    if let Some(mgr) = vdisplay {
        monitors::set_vdisplay_manager(&sel, Some(mgr.clone()));
    }
    monitors::probe(&sel)
}

fn find_virtual_monitor(mons: &[MonitorDesc]) -> Option<u8> {
    mons.iter().position(|m| m.is_virtual).map(|i| i as u8)
}

fn maybe_isolate_window(hwnd: u64, vdisplay: bool, mons: &[MonitorDesc]) -> Result<()> {
    if !vdisplay || hwnd == 0 {
        return Ok(());
    }
    let Some(vidx) = find_virtual_monitor(mons) else {
        bail!("--vdisplay requested, but no active virtual display found (create one via `remote-control vdisplay add 1920 1080`)");
    };
    winlist::move_window_to_monitor(hwnd, vidx, mons);
    std::thread::sleep(Duration::from_millis(80));
    Ok(())
}

fn virtual_screen_rect() -> Rect {
    let displays = macsys::active_displays();
    let mut iter = displays.into_iter().map(macsys::display_bounds).filter(|r| r.width() > 0 && r.height() > 0);
    let Some(mut acc) = iter.next() else {
        return macsys::display_bounds(unsafe { macsys::CGMainDisplayID() });
    };
    for r in iter {
        acc.left = acc.left.min(r.left);
        acc.top = acc.top.min(r.top);
        acc.right = acc.right.max(r.right);
        acc.bottom = acc.bottom.max(r.bottom);
    }
    acc
}

fn display_for_region(rx: i32, ry: i32, rw: i32, rh: i32) -> (u32, Rect) {
    let cx = rx + rw / 2;
    let cy = ry + rh / 2;
    let displays = macsys::active_displays();
    for d in &displays {
        let b = macsys::display_bounds(*d);
        if cx >= b.left && cx < b.right && cy >= b.top && cy < b.bottom {
            return (*d, b);
        }
    }
    let id = displays.into_iter().next().unwrap_or_else(|| unsafe { macsys::CGMainDisplayID() });
    (id, macsys::display_bounds(id))
}

fn send_key_combo(inj: &mut Injector, combo: &str) -> Result<()> {
    let scans = crate::keys::parse_key_combo(combo, true)?;
    for &sc in &scans {
        inj.key(sc, true);
        std::thread::sleep(Duration::from_millis(12));
    }
    for &sc in scans.iter().rev() {
        inj.key(sc, false);
        std::thread::sleep(Duration::from_millis(12));
    }
    Ok(())
}

fn paste_text_preserving_clipboard(inj: &mut Injector, text: &str) -> bool {
    let prev = crate::clipboard::get_text();
    if crate::clipboard::set_text(text.to_string()).is_err() {
        return false;
    }
    let ok = send_key_combo(inj, "cmd+v").is_ok();
    std::thread::sleep(Duration::from_millis(45));
    if let Some(old) = prev {
        let _ = crate::clipboard::set_text(old);
    }
    ok
}

fn inject_click(abs_x: i32, abs_y: i32, button: u8, double: bool) {
    let vrect = virtual_screen_rect();
    let mut inj = Injector::new(vrect);
    let (sx, sy) = crate::inject::desktop_to_stream(&vrect, f64::from(abs_x), f64::from(abs_y));
    inj.move_to(sx, sy);
    std::thread::sleep(Duration::from_millis(20));
    let clicks = if double { 2 } else { 1 };
    for i in 0..clicks {
        inj.button(button, true);
        std::thread::sleep(Duration::from_millis(20));
        inj.button(button, false);
        if i + 1 < clicks {
            std::thread::sleep(Duration::from_millis(45));
        }
    }
}

/// Executes one `GuiReq` on the host (blocking — call via `spawn_blocking`).
pub fn execute(req: GuiReq, vdisplay: Option<VirtualDisplayManager>) -> Result<GuiResp> {
    match req {
        GuiReq::Windows { filter, wait_ms } => {
            let env = crate::term_proc::env_state();
            if env != "desktop" {
                return Ok(GuiResp {
                    json: serde_json::json!({
                        "env": env,
                        "monitors": [],
                        "windows": [],
                    }),
                    binary: None,
                });
            }
            let q = filter.trim().to_ascii_lowercase();
            let deadline = Instant::now() + Duration::from_millis(u64::from(wait_ms.min(30_000)));
            let (mon_out, win_out) = loop {
                let mons = probe_monitors(vdisplay.as_ref());
                let raw_wins = winlist::enumerate(&mons);
                let mon_out: Vec<MonitorInfo> = mons
                    .iter()
                    .enumerate()
                    .map(|(i, m)| MonitorInfo {
                        index: i as u8,
                        name: m.name.clone(),
                        x: m.x,
                        y: m.y,
                        width: m.width,
                        height: m.height,
                        primary: m.primary,
                        is_virtual: m.is_virtual,
                        slot: m.slot,
                    })
                    .collect();
                let win_out: Vec<WindowInfo> = raw_wins
                    .into_iter()
                    .filter(|w| {
                        q.is_empty()
                            || w.title.to_ascii_lowercase().contains(&q)
                            || w.app_name.to_ascii_lowercase().contains(&q)
                    })
                    .map(|w| {
                        let (x, y, width, height) = winlist::window_frame(w.hwnd).unwrap_or_default();
                        WindowInfo {
                            hwnd: w.hwnd,
                            title: w.title,
                            app_name: w.app_name,
                            monitor: w.monitor,
                            minimized: w.minimized,
                            x,
                            y,
                            width,
                            height,
                        }
                    })
                    .collect();
                if !win_out.is_empty() || Instant::now() >= deadline {
                    break (mon_out, win_out);
                }
                std::thread::sleep(Duration::from_millis(100));
            };
            Ok(GuiResp {
                json: serde_json::json!({
                    "env": env,
                    "monitors": mon_out,
                    "windows": win_out,
                }),
                binary: None,
            })
        }
        GuiReq::Shot { hwnd, monitor, region, max_width, vdisplay: use_vd, format, quality } => {
            require_desktop()?;
            require_screen_permission()?;
            let want_jpg = matches!(format.trim().to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "");
            let quality = quality.clamp(10, 100);
            let mons = probe_monitors(vdisplay.as_ref());
            let (target, origin_x, origin_y) = if hwnd != 0 {
                maybe_isolate_window(hwnd, use_vd, &mons)?;
                let (ox, oy, _, _) = winlist::window_frame(hwnd).ok_or_else(|| anyhow!("window {hwnd} not found"))?;
                (ShotTarget::Window(hwnd as u32), ox, oy)
            } else if let Some([rx, ry, rw, rh]) = region {
                if rw <= 0 || rh <= 0 {
                    bail!("invalid region width/height: {rw}x{rh}");
                }
                let (disp_id, bounds) = display_for_region(rx, ry, rw, rh);
                let sr = CGRect {
                    origin: CGPoint { x: f64::from(rx - bounds.left), y: f64::from(ry - bounds.top) },
                    size: CGSize { width: f64::from(rw), height: f64::from(rh) },
                };
                (ShotTarget::Display { id: disp_id, source_rect: Some(sr) }, rx, ry)
            } else {
                let target_idx = if use_vd {
                    Some(find_virtual_monitor(&mons).ok_or_else(|| anyhow!("no active virtual display found"))?)
                } else {
                    monitor
                };
                let m = if let Some(idx) = target_idx {
                    mons.get(idx as usize)
                        .ok_or_else(|| anyhow!("monitor index {idx} out of range (0..{})", mons.len()))?
                } else {
                    mons.iter()
                        .find(|m| m.primary)
                        .or_else(|| mons.first())
                        .ok_or_else(|| anyhow!("no active display available"))?
                };
                let disp_id = m.name.parse::<u32>().unwrap_or_else(|_| unsafe { macsys::CGMainDisplayID() });
                (ShotTarget::Display { id: disp_id, source_rect: None }, m.x, m.y)
            };

            let shot = capture_shot(target, max_width, want_jpg, quality)?;
            let scale_x = if shot.width > 0 { shot.src_width as f64 / shot.width as f64 } else { 1.0 };
            let scale_y = if shot.height > 0 { shot.src_height as f64 / shot.height as f64 } else { 1.0 };
            Ok(GuiResp {
                json: serde_json::json!({
                    "format": shot.format,
                    "width": shot.width,
                    "height": shot.height,
                    "src_width": shot.src_width,
                    "src_height": shot.src_height,
                    "origin_x": origin_x,
                    "origin_y": origin_y,
                    "scale_x": scale_x,
                    "scale_y": scale_y,
                    "bytes": shot.bytes.len(),
                }),
                binary: Some(shot.bytes),
            })
        }
        GuiReq::UiTree { hwnd, max_depth, max_nodes } => {
            require_desktop()?;
            require_input_permission()?;
            let nodes = ax_tree(hwnd, max_depth.clamp(1, 16), max_nodes.clamp(1, 400))?;
            Ok(GuiResp {
                json: serde_json::json!({
                    "hwnd": hwnd,
                    "count": nodes.len(),
                    "nodes": nodes,
                }),
                binary: None,
            })
        }
        GuiReq::UiInvoke { hwnd, name, auto_id, control_type } => {
            require_desktop()?;
            require_input_permission()?;
            require_no_consent_prompt()?;
            let method = ax_invoke(hwnd, &name, &auto_id, &control_type)?;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true, "method": method }),
                binary: None,
            })
        }
        GuiReq::UiSetValue { hwnd, name, auto_id, value } => {
            require_desktop()?;
            require_input_permission()?;
            require_no_consent_prompt()?;
            ax_set_value(hwnd, &name, &auto_id, &value)?;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true }),
                binary: None,
            })
        }
        GuiReq::UiClick { x, y, button, double, hwnd, bg, vdisplay: use_vd } => {
            require_desktop()?;
            require_input_permission()?;
            require_no_consent_prompt()?;
            if bg {
                bail!("background post-message click (--bg) is not supported on macOS; omit --bg or use ui invoke");
            }
            let mons = probe_monitors(vdisplay.as_ref());
            if hwnd != 0 {
                maybe_isolate_window(hwnd, use_vd, &mons)?;
                winlist::bring_to_front(hwnd);
                std::thread::sleep(Duration::from_millis(60));
            }
            let (abs_x, abs_y) = if hwnd != 0 {
                if let Some((wx, wy, _, _)) = winlist::window_frame(hwnd) {
                    (wx + x, wy + y)
                } else {
                    (x, y)
                }
            } else {
                (x, y)
            };
            inject_click(abs_x, abs_y, button, double);
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true, "x": abs_x, "y": abs_y, "mode": "inject" }),
                binary: None,
            })
        }
        GuiReq::UiType { text, hwnd, enter, vdisplay: use_vd, raw_keys } => {
            require_desktop()?;
            require_input_permission()?;
            require_no_consent_prompt()?;
            let mons = probe_monitors(vdisplay.as_ref());
            if hwnd != 0 {
                maybe_isolate_window(hwnd, use_vd, &mons)?;
                winlist::bring_to_front(hwnd);
                std::thread::sleep(Duration::from_millis(50));
            }
            let mut inj = Injector::new(virtual_screen_rect());
            let char_count = text.chars().count();
            let used_paste = if !raw_keys && (char_count > 16 || text.contains('\n')) {
                paste_text_preserving_clipboard(&mut inj, &text)
            } else {
                false
            };
            if !used_paste {
                let chars: Vec<char> = text.chars().collect();
                for (i, chunk) in chars.chunks(12).enumerate() {
                    if i > 0 {
                        std::thread::sleep(Duration::from_millis(18));
                    }
                    let s: String = chunk.iter().collect();
                    inj.text(&s);
                }
            }
            if enter {
                std::thread::sleep(Duration::from_millis(25));
                send_key_combo(&mut inj, "enter")?;
            }
            Ok(GuiResp {
                json: serde_json::json!({
                    "ok": true,
                    "chars": char_count,
                    "mode": if used_paste { "clipboard_paste" } else { "unicode_keys" },
                }),
                binary: None,
            })
        }
        GuiReq::UiKey { combo, hwnd, vdisplay: use_vd } => {
            require_desktop()?;
            require_input_permission()?;
            require_no_consent_prompt()?;
            let mons = probe_monitors(vdisplay.as_ref());
            if hwnd != 0 {
                maybe_isolate_window(hwnd, use_vd, &mons)?;
                winlist::bring_to_front(hwnd);
                std::thread::sleep(Duration::from_millis(60));
            }
            let mut inj = Injector::new(virtual_screen_rect());
            send_key_combo(&mut inj, &combo)?;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true, "combo": combo }),
                binary: None,
            })
        }
        GuiReq::UiScroll { x, y, delta, horizontal } => {
            require_desktop()?;
            require_input_permission()?;
            require_no_consent_prompt()?;
            let vrect = virtual_screen_rect();
            let mut inj = Injector::new(vrect);
            let (sx, sy) = crate::inject::desktop_to_stream(&vrect, f64::from(x), f64::from(y));
            inj.move_to(sx, sy);
            std::thread::sleep(Duration::from_millis(15));
            inj.wheel(delta, horizontal);
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true }),
                binary: None,
            })
        }
        GuiReq::UiFocus { hwnd, vdisplay: use_vd } => {
            require_desktop()?;
            require_input_permission()?;
            require_no_consent_prompt()?;
            let mons = probe_monitors(vdisplay.as_ref());
            maybe_isolate_window(hwnd, use_vd, &mons)?;
            let ok = winlist::bring_to_front(hwnd);
            Ok(GuiResp {
                json: serde_json::json!({ "ok": ok, "hwnd": hwnd }),
                binary: None,
            })
        }
    }
}

// ---------------------------------------------------------------------------
// macOS Accessibility (AXUIElement) tree & action helpers
// ---------------------------------------------------------------------------

fn ax_window_for_hwnd(hwnd: u64) -> Result<Cf> {
    let info = winlist::window_by_id(hwnd).ok_or_else(|| anyhow!("window {hwnd} not found"))?;
    let win = winlist::ax_window(info.pid, &info.frame, &info.title)
        .ok_or_else(|| anyhow!("could not resolve Accessibility window for hwnd {hwnd} ({})", info.owner))?;
    unsafe { AXUIElementSetMessagingTimeout(win.ptr(), AX_TIMEOUT_S) };
    Ok(win)
}


fn ax_value_as_string(e: AXUIElementRef) -> String {
    let Some(v) = ax_copy_attr(e, "AXValue") else {
        return String::new();
    };
    let ty = unsafe { CFGetTypeID(v.ptr()) };
    if ty == unsafe { CFStringGetTypeID() } {
        return string_of(v.ptr()).unwrap_or_default();
    }
    if ty == unsafe { CFBooleanGetTypeID() } {
        return if unsafe { CFBooleanGetValue(v.ptr()) } { "true" } else { "false" }.to_string();
    }
    if ty == unsafe { CFNumberGetTypeID() } {
        let mut i = 0i64;
        if unsafe { CFNumberGetValue(v.ptr(), kCFNumberSInt64Type, &mut i as *mut i64 as *mut c_void) } {
            return i.to_string();
        }
        let mut f = 0f64;
        if unsafe { CFNumberGetValue(v.ptr(), kCFNumberFloat64Type, &mut f as *mut f64 as *mut c_void) } {
            return f.to_string();
        }
    }
    String::new()
}

fn ax_rect(e: AXUIElementRef) -> [i32; 4] {
    let mut pos = CGPoint::default();
    if let Some(p) = ax_copy_attr(e, "AXPosition") {
        unsafe { AXValueGetValue(p.ptr(), kAXValueCGPointType, &mut pos as *mut CGPoint as *mut c_void) };
    }
    let mut size = CGSize::default();
    if let Some(s) = ax_copy_attr(e, "AXSize") {
        unsafe { AXValueGetValue(s.ptr(), kAXValueCGSizeType, &mut size as *mut CGSize as *mut c_void) };
    }
    [
        pos.x.round() as i32,
        pos.y.round() as i32,
        size.width.round().max(0.0) as i32,
        size.height.round().max(0.0) as i32,
    ]
}

fn ax_actions(e: AXUIElementRef) -> Vec<String> {
    let mut arr: CFArrayRef = std::ptr::null();
    if unsafe { AXUIElementCopyActionNames(e, &mut arr) } != 0 || arr.is_null() {
        return Vec::new();
    }
    let arr = Cf(arr);
    let n = unsafe { CFArrayGetCount(arr.ptr()) };
    let mut out = Vec::with_capacity(n.max(0) as usize);
    for i in 0..n {
        let item = unsafe { CFArrayGetValueAtIndex(arr.ptr(), i) };
        if !item.is_null()
            && unsafe { CFGetTypeID(item) == CFStringGetTypeID() }
            && let Some(s) = string_of(item)
        {
            out.push(s);
        }
    }
    out
}

fn ax_children(e: AXUIElementRef, limit: usize) -> Vec<Cf> {
    if limit == 0 {
        return Vec::new();
    }
    let Some(arr) = ax_copy_attr(e, "AXChildren") else {
        return Vec::new();
    };
    if unsafe { CFGetTypeID(arr.ptr()) != CFArrayGetTypeID() } {
        return Vec::new();
    }
    let n = unsafe { CFArrayGetCount(arr.ptr()) }.max(0) as usize;
    let mut out = Vec::with_capacity(n.min(limit));
    for i in 0..n {
        if out.len() >= limit {
            break;
        }
        let item = unsafe { CFArrayGetValueAtIndex(arr.ptr(), i as isize) };
        if !item.is_null() {
            out.push(Cf::retain(item));
        }
    }
    out
}

fn map_ax_role(role: &str) -> &str {
    match role {
        "AXButton" => "Button",
        "AXCheckBox" => "CheckBox",
        "AXRadioButton" => "RadioButton",
        "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox" => "Edit",
        "AXStaticText" => "Text",
        "AXWindow" => "Window",
        "AXGroup" | "AXSplitGroup" | "AXScrollArea" => "Group",
        "AXMenuItem" => "MenuItem",
        "AXMenu" | "AXMenuBar" => "Menu",
        "AXLink" => "Hyperlink",
        "AXTabGroup" => "Tab",
        "AXPopUpButton" => "ComboBox",
        "AXList" | "AXTable" | "AXOutline" => "List",
        "AXRow" | "AXCell" => "ListItem",
        "AXToolbar" => "ToolBar",
        "AXSlider" => "Slider",
        "AXImage" => "Image",
        other => other.strip_prefix("AX").unwrap_or(other),
    }
}

fn ax_element_name(e: AXUIElementRef, role: &str) -> String {
    for attr in ["AXTitle", "AXDescription", "AXHelp"] {
        if let Some(s) = ax_string(e, attr)
            && !s.is_empty()
        {
            return s;
        }
    }
    if role == "AXStaticText" {
        return ax_value_as_string(e);
    }
    String::new()
}

fn ax_tree(hwnd: u64, max_depth: usize, max_nodes: usize) -> Result<Vec<UiNodeInfo>> {
    let root = ax_window_for_hwnd(hwnd)?;
    let mut nodes = Vec::new();
    let mut queue: VecDeque<(Cf, usize)> = VecDeque::new();
    queue.push_back((root, 0));

    while let Some((el, depth)) = queue.pop_front() {
        if nodes.len() >= max_nodes {
            break;
        }
        let ptr = el.ptr();
        let raw_role = ax_string(ptr, "AXRole").unwrap_or_default();
        let control_type = map_ax_role(&raw_role).to_string();
        let name = ax_element_name(ptr, &raw_role);
        let auto_id = ax_string(ptr, "AXIdentifier").unwrap_or_default();
        let value: String = ax_value_as_string(ptr).chars().take(120).collect();
        let rect = ax_rect(ptr);
        let enabled = ax_bool(ptr, "AXEnabled").unwrap_or(true);
        let actions = ax_actions(ptr);
        let mut patterns = Vec::new();
        if actions.iter().any(|a| a == "AXPress" || a == "AXConfirm") {
            patterns.push("Invoke".to_string());
        }
        if ax_settable(ptr, "AXValue") == Some(true) {
            patterns.push("Value".to_string());
        }
        if matches!(raw_role.as_str(), "AXCheckBox" | "AXRadioButton") {
            patterns.push("Toggle".to_string());
        }
        if actions.iter().any(|a| a == "AXShowMenu") {
            patterns.push("ExpandCollapse".to_string());
        }

        let idx = nodes.len();
        nodes.push(UiNodeInfo {
            id: format!("n{idx}"),
            control_type,
            name,
            auto_id,
            value,
            rect,
            enabled,
            patterns,
            depth,
        });

        let remaining = max_nodes.saturating_sub(nodes.len() + queue.len());
        if depth < max_depth && remaining > 0 {
            for child in ax_children(ptr, remaining) {
                queue.push_back((child, depth + 1));
            }
        }
    }
    Ok(nodes)
}

fn ax_find_matching(root: Cf, name: &str, auto_id: &str, control_type: &str) -> Option<Cf> {
    const MAX_VISITED: usize = 600;
    let name_q = name.trim().to_ascii_lowercase();
    let id_q = auto_id.trim().to_ascii_lowercase();
    let ct_q = control_type.trim().to_ascii_lowercase();

    let mut queue: VecDeque<(Cf, usize)> = VecDeque::new();
    queue.push_back((root, 0));
    let mut visited = 0usize;

    while let Some((el, depth)) = queue.pop_front() {
        if visited >= MAX_VISITED {
            break;
        }
        visited += 1;
        let ptr = el.ptr();
        let raw_role = ax_string(ptr, "AXRole").unwrap_or_default();
        let mapped_ct = map_ax_role(&raw_role).to_ascii_lowercase();
        let raw_ct = raw_role.to_ascii_lowercase();
        let el_name = ax_element_name(ptr, &raw_role).to_ascii_lowercase();
        let el_id = ax_string(ptr, "AXIdentifier").unwrap_or_default().to_ascii_lowercase();

        let id_ok = id_q.is_empty() || el_id == id_q;
        let ct_ok = ct_q.is_empty() || mapped_ct == ct_q || raw_ct == ct_q;
        let name_ok = name_q.is_empty() || el_name.contains(&name_q);

        if id_ok && ct_ok && name_ok {
            return Some(el);
        }
        let remaining = MAX_VISITED.saturating_sub(visited + queue.len());
        if depth < 12 && remaining > 0 {
            for child in ax_children(ptr, remaining) {
                queue.push_back((child, depth + 1));
            }
        }
    }
    None
}

fn ax_invoke(hwnd: u64, name: &str, auto_id: &str, control_type: &str) -> Result<&'static str> {
    if name.trim().is_empty() && auto_id.trim().is_empty() {
        bail!("specify --name or --id to identify the control to invoke");
    }
    let root = ax_window_for_hwnd(hwnd)?;
    let el = ax_find_matching(root, name, auto_id, control_type)
        .ok_or_else(|| anyhow!("no matching control found (name={name:?}, auto_id={auto_id:?}, type={control_type:?})"))?;

    for action in ["AXPress", "AXConfirm", "AXShowMenu"] {
        let key = cf_str(action);
        if unsafe { AXUIElementPerformAction(el.ptr(), key.ptr()) } == 0 {
            return Ok(action);
        }
    }
    let avail = ax_actions(el.ptr());
    bail!("control does not support AXPress/AXConfirm/AXShowMenu (available actions: {avail:?})")
}

fn ax_set_value(hwnd: u64, name: &str, auto_id: &str, value: &str) -> Result<()> {
    if name.trim().is_empty() && auto_id.trim().is_empty() {
        bail!("specify --name or --id to identify the control for set-value");
    }
    let root = ax_window_for_hwnd(hwnd)?;
    let el = ax_find_matching(root, name, auto_id, "")
        .ok_or_else(|| anyhow!("no matching control found (name={name:?}, auto_id={auto_id:?})"))?;

    let attr = cf_str("AXValue");
    let val = cf_str(value);
    let err = unsafe { AXUIElementSetAttributeValue(el.ptr(), attr.ptr(), val.ptr()) };
    if err != 0 {
        bail!("AXUIElementSetAttributeValue(AXValue) failed with AXError {err}");
    }
    Ok(())
}

/// Formats `UiTree` JSON response into a compact, token-efficient text tree for CLI output.
pub fn format_ui_tree(val: &serde_json::Value) -> String {
    let Some(nodes) = val.get("nodes").and_then(|v| v.as_array()) else {
        return String::new();
    };
    let mut out = String::new();
    for n in nodes {
        let id = n["id"].as_str().unwrap_or("");
        let ct = n["control_type"].as_str().unwrap_or("");
        let name = n["name"].as_str().unwrap_or("");
        let auto_id = n["auto_id"].as_str().unwrap_or("");
        let value = n["value"].as_str().unwrap_or("");
        let depth = n["depth"].as_u64().unwrap_or(0) as usize;
        let rect = n["rect"].as_array();
        let (x, y, w, h) = rect
            .and_then(|a| {
                Some((
                    a.first()?.as_i64()?,
                    a.get(1)?.as_i64()?,
                    a.get(2)?.as_i64()?,
                    a.get(3)?.as_i64()?,
                ))
            })
            .unwrap_or((0, 0, 0, 0));
        let pats: Vec<&str> = n["patterns"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        let indent = "  ".repeat(depth.min(8));
        out.push_str(&format!("{indent}[{id}] {ct}"));
        if !name.is_empty() {
            out.push_str(&format!(" \"{name}\""));
        }
        if !auto_id.is_empty() {
            out.push_str(&format!(" id={auto_id}"));
        }
        if !value.is_empty() {
            out.push_str(&format!(" val=\"{value}\""));
        }
        out.push_str(&format!(" ({x},{y} {w}x{h})"));
        if !pats.is_empty() {
            out.push_str(&format!(" [{}]", pats.join(",")));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ax_role_mapping_matches_uia_names() {
        assert_eq!(map_ax_role("AXButton"), "Button");
        assert_eq!(map_ax_role("AXTextField"), "Edit");
        assert_eq!(map_ax_role("AXStaticText"), "Text");
        assert_eq!(map_ax_role("AXCustomWidget"), "CustomWidget");
    }

    #[test]
    fn consent_prompt_guard_allows_when_idle() {
        assert!(require_no_consent_prompt().is_ok());
    }
}
