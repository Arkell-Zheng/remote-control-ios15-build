//! C ABI for the HarmonyOS NEXT controller app (`apps/rc-harmonyos`).
//!
//! One engine per process; every call is a no-op until [`rc_ohos_init`] succeeds, and
//! callbacks run on engine/background threads (never the ArkTS main thread).
//! The matching header is `apps/rc-harmonyos/entry/src/main/cpp/rc_ohos.h`; keep the two in sync.
//!
//! Strings passed in are NUL-terminated UTF-8 and borrowed only for the duration of the call.
//! Strings and byte slices passed to callbacks are valid only during the callback; copy what
//! you retain. Strings returned by `rc_ohos_*` functions must be freed with [`rc_ohos_string_free`].

use std::{
    ffi::{CStr, CString, c_char, c_void},
    net::{IpAddr, Ipv4Addr},
    path::PathBuf,
    sync::{Arc, Mutex, OnceLock, RwLock},
};

use rc_mobile::{
    doctor::{AndroidNetInfo, DoctorReport, Level},
    engine::{Engine, PasteResult},
};
use rc_viewer::session::Callback;

/// Callback table filled in by the C++ bridge (`bridge.cpp`).
/// `ctx` is handed back unchanged to every function.
/// All fields match `RcOhosCallbacks` in `rc_ohos.h` 1:1 (35 pointer-sized slots).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RcOhosCallbacks {
    pub ctx: *mut c_void,
    pub on_devices_updated: Option<extern "C" fn(ctx: *mut c_void, devices_json: *const c_char)>,
    pub on_session_state: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            state: *const c_char,
            message: *const c_char,
        ),
    >,
    pub on_stream_info: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            width: i32,
            height: i32,
            encoder: *const c_char,
            fps: i32,
            max_kbps: i32,
        ),
    >,
    pub on_monitors: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            monitors_json: *const c_char,
            current_index: i32,
        ),
    >,
    pub on_windows: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, windows_json: *const c_char),
    >,
    pub on_app_icon: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            app_key: *const c_char,
            png: *const u8,
            len: usize,
        ),
    >,
    pub on_window_thumb: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            hwnd: u64,
            png: *const u8,
            len: usize,
        ),
    >,
    pub on_stats: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            fps: i32,
            kbps: i32,
            rtt_ms: i32,
            path_kind: *const c_char,
        ),
    >,
    pub on_hint: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, code: i32, message: *const c_char),
    >,
    pub on_notice: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, message: *const c_char),
    >,
    pub on_cursor_shape: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            id: i32,
            width: i32,
            height: i32,
            disp_w: i32,
            disp_h: i32,
            hot_x: i32,
            hot_y: i32,
            rgba: *const u8,
            len: usize,
        ),
    >,
    pub on_cursor_use: Option<extern "C" fn(ctx: *mut c_void, session_token: u64, id: i32)>,
    pub on_cursor_hidden: Option<extern "C" fn(ctx: *mut c_void, session_token: u64)>,
    pub on_cursor_meta: Option<extern "C" fn(ctx: *mut c_void, session_token: u64, kind: i32)>,
    pub on_cursor_pos: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, visible: bool, x: i32, y: i32),
    >,
    pub on_ime_target: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, seq: u64, field: u64),
    >,
    pub on_relative_mouse: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, active: bool),
    >,
    pub on_touch_capability: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, supported: bool),
    >,
    pub on_host_mac: Option<extern "C" fn(ctx: *mut c_void, session_token: u64, mac: bool)>,
    pub on_vdriver_status: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, status: i32, error: *const c_char),
    >,
    pub on_vdisplay_error: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, message: *const c_char),
    >,
    pub on_gamepad_rumble: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            slot: i32,
            large_motor: i32,
            small_motor: i32,
        ),
    >,
    pub on_gamepad_driver_status: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, status: i32, error: *const c_char),
    >,
    pub on_privacy_screen_state: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            on: bool,
            error: *const c_char,
            allowed: bool,
            physical: bool,
        ),
    >,
    pub on_lock_state: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, locked: bool, can_unlock: bool),
    >,
    pub on_unlock_result: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, ok: bool, reason: i32),
    >,
    pub on_vdisplay_pref: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, pref_json: *const c_char),
    >,
    pub on_route_changed: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, relay_only: bool),
    >,
    pub on_video_frame: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            codec: i32,
            key: bool,
            width: i32,
            height: i32,
            host_us: i64,
            data: *const u8,
            len: usize,
        ),
    >,
    pub on_audio_state: Option<
        extern "C" fn(ctx: *mut c_void, session_token: u64, audio_json: *const c_char),
    >,
    pub on_audio_pcm: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            sample_rate: u32,
            channels: u8,
            pcm: *const i16,
            frames: usize,
        ),
    >,
    pub on_clipboard: Option<
        extern "C" fn(
            ctx: *mut c_void,
            session_token: u64,
            format: u8,
            data: *const u8,
            len: usize,
        ),
    >,
    pub on_file_pending: Option<extern "C" fn(ctx: *mut c_void, json: *const c_char)>,
    pub on_file_transfers_updated: Option<extern "C" fn(ctx: *mut c_void, json: *const c_char)>,
}

const _: () = assert!(size_of::<RcOhosCallbacks>() == 35 * size_of::<usize>());

// SAFETY: the host bridge promises `ctx` is thread-safe and remains valid for callbacks
// already in flight even when the callback table is replaced.
unsafe impl Send for RcOhosCallbacks {}
unsafe impl Sync for RcOhosCallbacks {}

struct CCallback(RwLock<RcOhosCallbacks>);

impl CCallback {
    fn current(&self) -> RcOhosCallbacks {
        *self.0.read().unwrap_or_else(|e| e.into_inner())
    }

    fn replace(&self, callbacks: RcOhosCallbacks) {
        *self.0.write().unwrap_or_else(|e| e.into_inner()) = callbacks;
    }
}

/// Converts a Rust string to a C string for callback arguments; interior NULs become empty.
fn cs(s: &str) -> CString {
    CString::new(s).unwrap_or_default()
}

impl Callback for CCallback {
    fn on_devices_updated(&self, devices_json: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_devices_updated {
            let j = cs(devices_json);
            f(cb.ctx, j.as_ptr());
        }
    }

    fn on_file_pending(&self, json: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_file_pending {
            let j = cs(json);
            f(cb.ctx, j.as_ptr());
        }
    }

    fn on_file_transfers_updated(&self, json: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_file_transfers_updated {
            let j = cs(json);
            f(cb.ctx, j.as_ptr());
        }
    }

    fn on_session_state(&self, session_token: u64, state: &str, message: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_session_state {
            let (s, m) = (cs(state), cs(message));
            f(cb.ctx, session_token, s.as_ptr(), m.as_ptr());
        }
    }

    fn on_stream_info(
        &self,
        session_token: u64,
        width: i32,
        height: i32,
        encoder: &str,
        fps: i32,
        max_kbps: i32,
    ) {
        let cb = self.current();
        if let Some(f) = cb.on_stream_info {
            let e = cs(encoder);
            f(cb.ctx, session_token, width, height, e.as_ptr(), fps, max_kbps);
        }
    }

    fn on_monitors(&self, session_token: u64, monitors_json: &str, current_index: i32) {
        let cb = self.current();
        if let Some(f) = cb.on_monitors {
            let j = cs(monitors_json);
            f(cb.ctx, session_token, j.as_ptr(), current_index);
        }
    }

    fn on_windows(&self, session_token: u64, windows_json: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_windows {
            let j = cs(windows_json);
            f(cb.ctx, session_token, j.as_ptr());
        }
    }

    fn on_app_icon(&self, session_token: u64, app_key: &str, png: &[u8]) {
        let cb = self.current();
        if let Some(f) = cb.on_app_icon {
            let k = cs(app_key);
            f(cb.ctx, session_token, k.as_ptr(), png.as_ptr(), png.len());
        }
    }

    fn on_window_thumb(&self, session_token: u64, hwnd: u64, png: &[u8]) {
        let cb = self.current();
        if let Some(f) = cb.on_window_thumb {
            f(cb.ctx, session_token, hwnd, png.as_ptr(), png.len());
        }
    }

    fn on_stats(&self, session_token: u64, fps: i32, kbps: i32, rtt_ms: i32, path_kind: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_stats {
            let p = cs(path_kind);
            f(cb.ctx, session_token, fps, kbps, rtt_ms, p.as_ptr());
        }
    }

    fn on_hint(&self, session_token: u64, code: i32, message: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_hint {
            let m = cs(message);
            f(cb.ctx, session_token, code, m.as_ptr());
        }
    }

    fn on_notice(&self, session_token: u64, message: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_notice {
            let m = cs(message);
            f(cb.ctx, session_token, m.as_ptr());
        }
    }

    fn on_cursor_shape(
        &self,
        session_token: u64,
        id: i32,
        width: i32,
        height: i32,
        disp_w: i32,
        disp_h: i32,
        hot_x: i32,
        hot_y: i32,
        rgba: &[u8],
    ) {
        let cb = self.current();
        if let Some(f) = cb.on_cursor_shape {
            f(
                cb.ctx,
                session_token,
                id,
                width,
                height,
                disp_w,
                disp_h,
                hot_x,
                hot_y,
                rgba.as_ptr(),
                rgba.len(),
            );
        }
    }

    fn on_cursor_use(&self, session_token: u64, id: i32) {
        let cb = self.current();
        if let Some(f) = cb.on_cursor_use {
            f(cb.ctx, session_token, id);
        }
    }

    fn on_cursor_hidden(&self, session_token: u64) {
        let cb = self.current();
        if let Some(f) = cb.on_cursor_hidden {
            f(cb.ctx, session_token);
        }
    }

    fn on_cursor_meta(&self, session_token: u64, kind: i32) {
        let cb = self.current();
        if let Some(f) = cb.on_cursor_meta {
            f(cb.ctx, session_token, kind);
        }
    }

    fn on_cursor_pos(&self, session_token: u64, visible: bool, x: i32, y: i32) {
        let cb = self.current();
        if let Some(f) = cb.on_cursor_pos {
            f(cb.ctx, session_token, visible, x, y);
        }
    }

    fn on_ime_target(&self, session_token: u64, seq: u32, field: u32) {
        let cb = self.current();
        if let Some(f) = cb.on_ime_target {
            f(cb.ctx, session_token, seq.into(), field.into());
        }
    }

    fn on_relative_mouse(&self, session_token: u64, active: bool) {
        let cb = self.current();
        if let Some(f) = cb.on_relative_mouse {
            f(cb.ctx, session_token, active);
        }
    }

    fn on_touch_capability(&self, session_token: u64, supported: bool) {
        let cb = self.current();
        if let Some(f) = cb.on_touch_capability {
            f(cb.ctx, session_token, supported);
        }
    }

    fn on_host_mac(&self, session_token: u64, mac: bool) {
        let cb = self.current();
        if let Some(f) = cb.on_host_mac {
            f(cb.ctx, session_token, mac);
        }
    }

    fn on_vdriver_status(&self, session_token: u64, status: i32, error: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_vdriver_status {
            let e = cs(error);
            f(cb.ctx, session_token, status, e.as_ptr());
        }
    }

    fn on_vdisplay_error(&self, session_token: u64, message: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_vdisplay_error {
            let m = cs(message);
            f(cb.ctx, session_token, m.as_ptr());
        }
    }

    fn on_gamepad_rumble(
        &self,
        session_token: u64,
        slot: i32,
        large_motor: i32,
        small_motor: i32,
    ) {
        let cb = self.current();
        if let Some(f) = cb.on_gamepad_rumble {
            f(cb.ctx, session_token, slot, large_motor, small_motor);
        }
    }

    fn on_gamepad_driver_status(&self, session_token: u64, status: i32, error: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_gamepad_driver_status {
            let e = cs(error);
            f(cb.ctx, session_token, status, e.as_ptr());
        }
    }

    fn on_privacy_screen_state(
        &self,
        session_token: u64,
        on: bool,
        error: &str,
        allowed: bool,
        physical: bool,
    ) {
        let cb = self.current();
        if let Some(f) = cb.on_privacy_screen_state {
            let e = cs(error);
            f(cb.ctx, session_token, on, e.as_ptr(), allowed, physical);
        }
    }

    fn on_lock_state(&self, session_token: u64, locked: bool, can_unlock: bool) {
        let cb = self.current();
        if let Some(f) = cb.on_lock_state {
            f(cb.ctx, session_token, locked, can_unlock);
        }
    }

    fn on_unlock_result(&self, session_token: u64, ok: bool, reason: u8) {
        let cb = self.current();
        if let Some(f) = cb.on_unlock_result {
            f(cb.ctx, session_token, ok, reason as i32);
        }
    }

    fn on_vdisplay_pref(&self, session_token: u64, pref_json: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_vdisplay_pref {
            let j = cs(pref_json);
            f(cb.ctx, session_token, j.as_ptr());
        }
    }

    fn on_route_changed(&self, session_token: u64, relay_only: bool) {
        let cb = self.current();
        if let Some(f) = cb.on_route_changed {
            f(cb.ctx, session_token, relay_only);
        }
    }

    fn on_video_frame(
        &self,
        session_token: u64,
        codec: i32,
        key: bool,
        width: i32,
        height: i32,
        host_us: i64,
        epoch: u32,
        frame: u32,
        data: &[u8],
    ) {
        let cb = self.current();
        if let Some(f) = cb.on_video_frame {
            f(
                cb.ctx,
                session_token,
                codec,
                key,
                width,
                height,
                host_us,
                data.as_ptr(),
                data.len(),
            );
        }
        if key && let Some(eng) = get_engine() {
            eng.on_key_decoded(session_token, epoch, frame);
        }
    }

    fn on_audio_state(&self, session_token: u64, audio_json: &str) {
        let cb = self.current();
        if let Some(f) = cb.on_audio_state {
            let j = cs(audio_json);
            f(cb.ctx, session_token, j.as_ptr());
        }
    }

    fn on_audio_pcm(&self, session_token: u64, sample_rate: i32, channels: i32, pcm16: &[u8]) {
        let cb = self.current();
        let Some(f) = cb.on_audio_pcm else { return };
        let channels = match channels {
            1 | 2 => channels as u8,
            _ => return,
        };
        let Ok(sample_rate) = u32::try_from(sample_rate) else { return };
        let bytes_per_frame = 2 * usize::from(channels);
        if sample_rate == 0 || pcm16.is_empty() || !pcm16.len().is_multiple_of(bytes_per_frame) {
            return;
        }
        // Engine delivers little-endian bytes; C++ borrows aligned native i16 samples.
        let pcm: Vec<i16> = pcm16
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        f(
            cb.ctx,
            session_token,
            sample_rate,
            channels,
            pcm.as_ptr(),
            pcm16.len() / bytes_per_frame,
        );
    }

    fn on_clipboard(&self, session_token: u64, format: u8, data: &[u8]) {
        let cb = self.current();
        let Some(f) = cb.on_clipboard else { return };
        if data.is_empty() {
            return;
        }
        f(cb.ctx, session_token, format, data.as_ptr(), data.len());
    }
}

type EngineState = (Arc<Engine>, Arc<CCallback>);
static ENGINE: OnceLock<Mutex<Option<EngineState>>> = OnceLock::new();
static INIT_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn engine_slot() -> &'static Mutex<Option<EngineState>> {
    ENGINE.get_or_init(|| Mutex::new(None))
}

fn init_lock() -> &'static Mutex<()> {
    INIT_LOCK.get_or_init(|| Mutex::new(()))
}

fn get_engine() -> Option<Arc<Engine>> {
    engine_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|(engine, _)| engine.clone())
}

#[cfg(target_env = "ohos")]
fn install_panic_hook() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::panic::set_hook(Box::new(|info| {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "rc-ohos panic: {info}");
        }));
    });
}

/// Runs the exported call inside an unwind boundary so Rust panics never cross the C ABI.
#[track_caller]
fn ffi<T>(fallback: impl FnOnce() -> T, call: impl FnOnce() -> T) -> T {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(call)) {
        Ok(value) => value,
        Err(_) => {
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr(),
                "rc-ohos: panic at FFI entry {}",
                std::panic::Location::caller()
            );
            fallback()
        }
    }
}

/// Borrowed C string to an owned Rust string; null becomes empty.
///
/// # Safety
/// `p` must be null or a valid NUL-terminated string.
unsafe fn rstr(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// Owned C string returned to the caller; must be freed with [`rc_ohos_string_free`].
fn out(s: &str) -> *mut c_char {
    cs(s).into_raw()
}

fn u16c(v: i32) -> u16 {
    v.clamp(0, u16::MAX as i32) as u16
}

fn i16c(v: i32) -> i16 {
    v.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

/// Frees a string returned by this library. Null is a no-op.
///
/// # Safety
/// `s` must be null or a pointer returned by this library that has not been freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_string_free(s: *mut c_char) {
    ffi(
        || (),
        || {
            if !s.is_null() {
                drop(unsafe { CString::from_raw(s) });
            }
        },
    )
}

fn pending_broadcasts() -> &'static Mutex<Vec<Ipv4Addr>> {
    static PENDING: OnceLock<Mutex<Vec<Ipv4Addr>>> = OnceLock::new();
    PENDING.get_or_init(|| Mutex::new(Vec::new()))
}

/// Starts the engine (or replaces callbacks on the running engine).
/// Returns "" on success, otherwise the error text.
///
/// # Safety
/// String arguments must be null or valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_init(
    files_dir: *const c_char,
    device_name: *const c_char,
    callbacks: RcOhosCallbacks,
) -> *mut c_char {
    ffi(
        || out("Engine initialization panicked"),
        || {
            #[cfg(target_env = "ohos")]
            install_panic_hook();

            let dir = PathBuf::from(unsafe { rstr(files_dir) });
            let name = unsafe { rstr(device_name) };
            let _init_guard = init_lock().lock().unwrap_or_else(|e| e.into_inner());
            let existing = engine_slot()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some((eng, cb)) = existing {
                drop(_init_guard);
                cb.replace(callbacks);
                eng.callback_replaced();
                return out("");
            }
            let cb = Arc::new(CCallback(RwLock::new(callbacks)));
            match Engine::start_deferred(dir, name, cb.clone(), false) {
                Ok((eng, notices)) => {
                    let eng = Arc::new(eng);
                    let cached_bcasts = pending_broadcasts()
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clone();
                    if !cached_bcasts.is_empty() {
                        eng.set_broadcast_addrs(cached_bcasts);
                    }
                    *engine_slot().lock().unwrap_or_else(|e| e.into_inner()) =
                        Some((eng.clone(), cb));
                    drop(_init_guard);
                    for msg in notices {
                        eng.emit_notice(&msg);
                    }
                    eng.refresh_devices();
                    out("")
                }
                Err(e) => out(&format!("{e:#}")),
            }
        },
    )
}

/// Feeds active system DNS servers from HarmonyOS into `rc_mobile::net_util`.
///
/// # Safety
/// `csv` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_dns_servers(csv: *const c_char) {
    ffi(
        || (),
        || {
            let raw = unsafe { rstr(csv) };
            let ips: Vec<IpAddr> = raw
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(str::trim)
                .filter_map(|s| s.parse::<IpAddr>().ok())
                .collect();
            if rc_mobile::net_util::set_ohos_dns_servers(ips) {
                if let Some(eng) = get_engine() {
                    eng.network_changed();
                }
            }
        },
    )
}

/// Extra LAN discovery broadcast/unicast targets, comma or whitespace separated IPv4 addresses.
///
/// # Safety
/// `csv` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_broadcasts(csv: *const c_char) {
    ffi(
        || (),
        || {
            let raw = unsafe { rstr(csv) };
            let addrs: Vec<Ipv4Addr> = raw
                .split(|c: char| c == ',' || c.is_whitespace())
                .map(str::trim)
                .filter_map(|s| s.parse::<Ipv4Addr>().ok())
                .collect();
            *pending_broadcasts()
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = addrs.clone();
            if let Some(eng) = get_engine() {
                eng.set_broadcast_addrs(addrs);
            }
        },
    )
}

/// # Safety
/// `csv` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_local_subnets(csv: *const c_char) {
    ffi(
        || (),
        || {
            let value = unsafe { rstr(csv) };
            if let Some(eng) = get_engine() {
                if eng.set_local_subnets(&value) {
                    eng.network_changed();
                }
            } else {
                let subnets = value
                    .split(',')
                    .filter_map(|s| {
                        let (ip, prefix) = s.trim().split_once('/')?;
                        let (ip, prefix) = (ip.parse::<Ipv4Addr>().ok()?, prefix.parse::<u8>().ok()?);
                        (16..=30).contains(&prefix).then_some((ip, prefix))
                    })
                    .collect();
                rc_mobile::net_util::set_local_v4_subnets(subnets);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_network_changed() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.network_changed();
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_on_foreground() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.on_foreground();
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_on_background() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.on_background();
            }
        },
    )
}

fn retitle_report(mut report: DoctorReport, platform: &str) -> DoctorReport {
    let mut text = String::with_capacity(report.plain_text.len());
    for (index, line) in report.plain_text.split_inclusive('\n').enumerate() {
        if index == 0 {
            if let Some(title) = line.strip_prefix("Remote Control Android ") {
                text.push_str(&format!("Remote Control {platform} {title}"));
                continue;
            }
        }
        if index == 1 && (line.starts_with("设备: ") || line.starts_with("Device: ")) {
            if let Some((device, version)) = line.rsplit_once(" · Android ") {
                text.push_str(&format!("{device} · {platform} {version}"));
                continue;
            }
        }
        if let Some(rest) = line.strip_prefix("app=Remote Control Android ") {
            text.push_str(&format!("app=Remote Control {platform} {rest}"));
            continue;
        }
        text.push_str(line);
    }
    report.plain_text = text;
    report
}

/// Read-only network check returning a JSON report. Free with [`rc_ohos_string_free`].
///
/// # Safety
/// Both arguments must be null or valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_diagnose_network(
    net_info_json: *const c_char,
    platform: *const c_char,
) -> *mut c_char {
    ffi(
        || {
            out(
                r#"{"ok":false,"level":"error","summary":"Engine panicked","elapsed_ms":0,"checks":[],"plain_text":""}"#,
            )
        },
        || {
            let raw = unsafe { rstr(net_info_json) };
            let mut platform = unsafe { rstr(platform) };
            if platform.is_empty() {
                platform = "HarmonyOS".into();
            }
            let mut info: AndroidNetInfo = serde_json::from_str(&raw).unwrap_or_default();
            if info.platform.is_empty() {
                info.platform = platform.clone();
            }
            let report = match get_engine() {
                Some(eng) => retitle_report(eng.diagnose_network(info), &platform),
                None => DoctorReport {
                    ok: false,
                    level: Level::Error,
                    summary: rc_mobile::i18n::tr("引擎尚未初始化", "Engine not initialized").into(),
                    elapsed_ms: 0,
                    checks: Vec::new(),
                    plain_text: if rc_mobile::i18n::is_english() {
                        format!(
                            "Remote Control {platform} network check failed: engine not initialized\n"
                        )
                    } else {
                        format!("Remote Control {platform} 网络检测失败：引擎尚未初始化\n")
                    },
                },
            };
            out(&serde_json::to_string(&report).unwrap_or_else(|_| {
                format!(
                    r#"{{"ok":false,"level":"error","summary":"{}","elapsed_ms":0,"checks":[],"plain_text":""}}"#,
                    rc_mobile::i18n::tr("序列化失败", "Serialization failed")
                )
            }))
        },
    )
}

/// # Safety
/// `name` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_device_name(name: *const c_char) {
    ffi(
        || (),
        || {
            let name = unsafe { rstr(name) };
            if let Some(eng) = get_engine() {
                eng.set_device_name(&name);
            }
        },
    )
}

/// # Safety
/// `lang` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_language(lang: *const c_char) {
    ffi(
        || (),
        || {
            let lang = unsafe { rstr(lang) };
            rc_mobile::i18n::set_lang(&lang);
            if let Some(eng) = get_engine() {
                eng.set_language(&lang);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_self_form(form: i32) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_self_form(form.clamp(0, u8::MAX as i32) as u8);
            }
        },
    )
}

/// # Safety
/// `id_hex` and `alias` must be null or valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_rename_device(id_hex: *const c_char, alias: *const c_char) {
    ffi(
        || (),
        || {
            let id = unsafe { rstr(id_hex) };
            let alias = unsafe { rstr(alias) };
            if let Some(eng) = get_engine() {
                eng.rename_device(&id, &alias);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_trigger_scan() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.trigger_scan();
            }
        },
    )
}

/// Adds a computer (`rc1...`) or a self-hosted relay (`rcr1...`). Free result with [`rc_ohos_string_free`].
///
/// # Safety
/// `text` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_paste_code(text: *const c_char) -> *mut c_char {
    ffi(
        || out(r#"{"ok":false,"kind":"none","message":"Engine panicked","device_id":null}"#),
        || {
            let code = unsafe { rstr(text) };
            let res = match get_engine() {
                Some(eng) => eng.paste_code(&code),
                None => PasteResult {
                    ok: false,
                    kind: "none".into(),
                    message: rc_mobile::i18n::tr("引擎尚未初始化", "Engine not initialized").into(),
                    device_id: None,
                },
            };
            out(&serde_json::to_string(&res).unwrap_or_else(|_| r#"{"ok":false}"#.into()))
        },
    )
}

/// Decodes an EasyTier room code to JSON (empty string on failure). Free with [`rc_ohos_string_free`].
///
/// # Safety
/// `code` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_decode_room(code: *const c_char) -> *mut c_char {
    ffi(
        || out(""),
        || {
            let code = unsafe { rstr(code) };
            let json = rc_mobile::easytier_plugin::decode_room(&code)
                .ok()
                .and_then(|r| serde_json::to_string(&r).ok())
                .unwrap_or_default();
            out(&json)
        },
    )
}

/// # Safety
/// `code` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_easytier(code: *const c_char) -> bool {
    ffi(
        || false,
        || {
            let code = unsafe { rstr(code) };
            get_engine().is_some_and(|e| e.set_easytier(&code).is_ok())
        },
    )
}

/// # Safety
/// `url` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_primary_relay(url: *const c_char) {
    ffi(
        || (),
        || {
            let url = unsafe { rstr(url) };
            if let Some(eng) = get_engine() {
                eng.set_primary_relay(url.trim());
            }
        },
    )
}

/// # Safety
/// `url` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_remove_own_relay(url: *const c_char) {
    ffi(
        || (),
        || {
            let url = unsafe { rstr(url) };
            if let Some(eng) = get_engine() {
                eng.remove_own_relay(url.trim());
            }
        },
    )
}

macro_rules! string_call {
    ($name:ident => $method:ident) => {
        /// # Safety
        /// `value` must be null or a valid NUL-terminated UTF-8 string.
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn $name(value: *const c_char) {
            ffi(
                || (),
                || {
                    let value = unsafe { rstr(value) };
                    if let Some(eng) = get_engine() {
                        eng.$method(&value);
                    }
                },
            )
        }
    };
}

string_call!(rc_ohos_remember_device => remember_device);
string_call!(rc_ohos_forget_device => forget_device);
string_call!(rc_ohos_agree_remember => agree_remember);
string_call!(rc_ohos_refuse_remember => refuse_remember);
string_call!(rc_ohos_cancel_remember => cancel_remember);
string_call!(rc_ohos_retry_device => retry_device);
string_call!(rc_ohos_close_virtual_display => close_virtual_display);

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_hevc_supported(supported: bool) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_hevc_supported(supported);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_fallback_to_h264(session_token: u64) -> bool {
    ffi(
        || false,
        || get_engine().is_some_and(|eng| eng.fallback_to_h264(session_token)),
    )
}

/// Returns "" on success, otherwise error text. Free with [`rc_ohos_string_free`].
///
/// # Safety
/// `id_hex` and `display_override` must be null or valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_connect(
    id_hex: *const c_char,
    fit_w: i32,
    fit_h: i32,
    fps: i32,
    relay_only: bool,
    screen_w: i32,
    screen_h: i32,
    screen_hz: i32,
    watch_windows: u8,
    session_token: u64,
    display_override: *const c_char,
) -> *mut c_char {
    ffi(
        || out("Engine connection panicked"),
        || {
            let id = unsafe { rstr(id_hex) };
            let display = (!display_override.is_null()).then(|| unsafe { rstr(display_override) });
            let res = match get_engine() {
                Some(eng) => eng.connect_with_initial_display(
                    &id,
                    u16c(fit_w),
                    u16c(fit_h),
                    fps.clamp(0, 120) as u8,
                    relay_only,
                    u16c(screen_w),
                    u16c(screen_h),
                    u16c(screen_hz),
                    watch_windows,
                    session_token,
                    display,
                ),
                None => Err(anyhow::anyhow!(
                    "{}",
                    rc_mobile::i18n::tr("引擎尚未初始化", "Engine not initialized")
                )),
            };
            match res {
                Ok(()) => out(""),
                Err(e) => out(&format!("{e:#}")),
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_confirm_initial_display(session_token: u64) -> bool {
    ffi(
        || false,
        || get_engine().is_some_and(|eng| eng.confirm_initial_display(session_token)),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_relay_only(relay_only: bool) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_relay_only(relay_only);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_disconnect() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.disconnect();
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_select_monitor(index: i32) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.select_monitor(index.clamp(0, 255) as u8);
            }
        },
    )
}

/// # Safety
/// `monitor_id` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_monitor_dpi(monitor_id: *const c_char, dpi_percent: i32) {
    ffi(
        || (),
        || {
            if let (Some(eng), Ok(dpi)) = (get_engine(), u16::try_from(dpi_percent)) {
                eng.set_monitor_dpi(unsafe { rstr(monitor_id) }, dpi);
            }
        },
    )
}

/// # Safety
/// `id_hex` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_remember_monitor_dpi(
    id_hex: *const c_char,
    session_token: u64,
    enabled: bool,
) {
    ffi(
        || (),
        || {
            let id = unsafe { rstr(id_hex) };
            if let Some(eng) = get_engine() {
                eng.set_remember_monitor_dpi(&id, session_token, enabled);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_watch_windows(mode: u8) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_watch_windows(mode.min(2));
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_focus_window(hwnd: u64) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.focus_window(hwnd);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_focus_window_for_preview(session_token: u64, hwnd: u64) {
    ffi(
        || (),
        || {
            if hwnd != 0
                && let Some(eng) = get_engine()
            {
                eng.focus_window_for_preview(session_token, hwnd);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_finish_live_preview_focus(session_token: u64) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.finish_live_preview_focus(session_token);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_move_window_to_monitor(hwnd: u64, monitor: i32) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.move_window_to_monitor(hwnd, monitor.clamp(0, 255) as u8);
            }
        },
    )
}

/// # Safety
/// `id_hex` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_create_virtual_display(
    id_hex: *const c_char,
    follow_controller: bool,
    width: i32,
    height: i32,
    hz: i32,
    mark_has_auto: bool,
    is_auto_kind: bool,
) {
    ffi(
        || (),
        || {
            let id = unsafe { rstr(id_hex) };
            if let Some(eng) = get_engine() {
                eng.create_virtual_display(
                    &id,
                    follow_controller,
                    u16c(width),
                    u16c(height),
                    u16c(hz),
                    mark_has_auto,
                    is_auto_kind,
                );
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_install_virtual_display_driver() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.install_virtual_display_driver();
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_install_gamepad_driver() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.install_gamepad_driver();
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_privacy_screen(on: bool) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_privacy_screen(on);
            }
        },
    )
}

/// # Safety
/// `id_hex` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_auto_privacy(
    id_hex: *const c_char,
    session_token: u64,
    on: bool,
) {
    ffi(
        || (),
        || {
            let id = unsafe { rstr(id_hex) };
            if let Some(eng) = get_engine() {
                eng.set_session_auto_privacy(&id, session_token, on);
            }
        },
    )
}

/// # Safety
/// `id_hex` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_privacy_overlay(
    id_hex: *const c_char,
    session_token: u64,
    overlay: bool,
) {
    ffi(
        || (),
        || {
            let id = unsafe { rstr(id_hex) };
            if let Some(eng) = get_engine() {
                eng.set_session_privacy_overlay(&id, session_token, overlay);
            }
        },
    )
}

/// # Safety
/// `id_hex` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_set_lock_on_disconnect(
    id_hex: *const c_char,
    session_token: u64,
    on: bool,
) {
    ffi(
        || (),
        || {
            let id = unsafe { rstr(id_hex) };
            if let Some(eng) = get_engine() {
                eng.set_lock_on_disconnect(&id, session_token, on);
            }
        },
    )
}

/// # Safety
/// `id_hex` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_send_lock_on_disconnect(
    id_hex: *const c_char,
    session_token: u64,
    on: bool,
) {
    ffi(
        || (),
        || {
            let id = unsafe { rstr(id_hex) };
            if let Some(eng) = get_engine() {
                eng.send_lock_on_disconnect(&id, session_token, on);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_request_keyframe() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.request_keyframe();
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_quality(
    fit_w: i32,
    fit_h: i32,
    short_side: i32,
    fps: i32,
    kbps: i32,
    yuv444: bool,
    auto_fps: bool,
) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_quality(
                    u16c(fit_w),
                    u16c(fit_h),
                    u16c(short_side),
                    fps.clamp(0, u8::MAX as i32) as u8,
                    kbps.max(0) as u32,
                    yuv444,
                    auto_fps,
                );
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_audio_enabled(enabled: bool) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_audio_allowed(enabled);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_audio_device_rate(rate_hz: i32) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_audio_device_rate(rate_hz);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_toggle_audio_enabled() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.toggle_audio_enabled();
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_audio_volume(volume: i32, commit: bool) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_audio_volume(volume, commit);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_host_audio_volume(volume: i32, commit: bool) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_host_audio_volume(volume, commit);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_toggle_host_audio_mute() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.toggle_host_audio_mute();
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_set_audio_options(lossless: bool, channels: i32) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.set_audio_options(lossless, channels);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_send_mouse_move(x: i32, y: i32) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.send_mouse_move(u16c(x), u16c(y));
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_send_mouse_delta(dx: i32, dy: i32) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.send_mouse_delta(i16c(dx), i16c(dy));
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_send_mouse_button(button: i32, down: bool) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.send_mouse_button(button.clamp(0, 4) as u8, down);
            }
        },
    )
}

/// # Safety
/// `words` must be null (when `len == 0`) or point to at least `len` readable `i32` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_send_touch_frame(words: *const i32, len: usize) {
    ffi(
        || (),
        || {
            use rc_proto::proto::{MAX_TOUCH_CONTACTS, TouchContact, TouchFrame};
            if words.is_null() || len == 0 || len > MAX_TOUCH_CONTACTS * 4 || !len.is_multiple_of(4)
            {
                return;
            }
            let slice = unsafe { std::slice::from_raw_parts(words, len) };
            let mut contacts = Vec::with_capacity(len / 4);
            for v in slice.chunks_exact(4) {
                let (Ok(id), Ok(raw_phase), Ok(x), Ok(y)) = (
                    u8::try_from(v[0]),
                    u8::try_from(v[1]),
                    u16::try_from(v[2]),
                    u16::try_from(v[3]),
                ) else {
                    return;
                };
                let Ok(phase) = raw_phase.try_into() else {
                    return;
                };
                contacts.push(TouchContact { id, phase, x, y });
            }
            if let (Ok(frame), Some(eng)) = (TouchFrame::new(contacts), get_engine()) {
                eng.send_touch_frame(frame);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_send_pen(
    phase: i32,
    x: i32,
    y: i32,
    pressure: i32,
    tilt_x: i32,
    tilt_y: i32,
    flags: i32,
) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.send_pen(
                    phase.clamp(0, 4) as u8,
                    u16c(x),
                    u16c(y),
                    pressure.clamp(0, 1024) as u16,
                    tilt_x.clamp(-90, 90) as i8,
                    tilt_y.clamp(-90, 90) as i8,
                    flags.clamp(0, 255) as u8,
                );
            }
        },
    )
}

#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn rc_ohos_send_gamepad_state(
    slot: i32,
    active_mask: i32,
    buttons: i32,
    lt: i32,
    rt: i32,
    lx: i32,
    ly: i32,
    rx: i32,
    ry: i32,
) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.send_gamepad_state(rc_proto::proto::GamepadState {
                    slot: slot.clamp(0, 3) as u8,
                    active_mask: active_mask.clamp(0, 0x0F) as u8,
                    buttons: buttons.clamp(0, u16::MAX as i32) as u16,
                    lt: lt.clamp(0, u8::MAX as i32) as u8,
                    rt: rt.clamp(0, u8::MAX as i32) as u8,
                    lx: i16c(lx),
                    ly: i16c(ly),
                    rx: i16c(rx),
                    ry: i16c(ry),
                });
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_send_wheel(delta: i32, horizontal: bool) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.send_wheel(i16c(delta), horizontal);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_send_key(scan: i32, down: bool) {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.send_key(scan.clamp(0, 0xFFFF) as u16, down);
            }
        },
    )
}

/// # Safety
/// `text` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_send_text(text: *const c_char) {
    ffi(
        || (),
        || {
            let s = unsafe { rstr(text) };
            if !s.is_empty()
                && let Some(eng) = get_engine()
            {
                eng.send_text(&s);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_ime_tap_up(token: u64, seq: u64) {
    ffi(
        || (),
        || {
            if let (Some(eng), Ok(seq)) = (get_engine(), u32::try_from(seq)) {
                eng.ime_tap_up(token, seq);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_ime_probe(session_id: u64, seq: i32, x: f32, y: f32) {
    ffi(
        || (),
        || {
            if let (Some(eng), Ok(seq)) = (get_engine(), u32::try_from(seq)) {
                eng.ime_probe(session_id, seq, x, y);
            }
        },
    )
}

/// # Safety
/// `secret` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_send_unlock(
    secret: *const c_char,
    is_pin: bool,
    auto_unlock: bool,
) {
    ffi(
        || (),
        || {
            let s = unsafe { rstr(secret) };
            if !s.is_empty()
                && let Some(eng) = get_engine()
            {
                eng.send_unlock(s, is_pin, auto_unlock);
            }
        },
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn rc_ohos_release_all() {
    ffi(
        || (),
        || {
            if let Some(eng) = get_engine() {
                eng.send_release_all();
            }
        },
    )
}

/// # Safety
/// `data` must point to at least `len` readable bytes when `len > 0`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_send_clipboard(format: u8, data: *const u8, len: usize) {
    ffi(
        || (),
        || {
            if data.is_null() || !rc_viewer::clipboard::validate_payload(format, len) {
                return;
            }
            let payload = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
            if let Some(eng) = get_engine() {
                eng.send_clipboard(format, payload);
            }
        },
    )
}

unsafe fn file_operation(json: *const c_char, op: rc_mobile::files::Operation) -> bool {
    ffi(
        || false,
        || {
            let json = unsafe { rstr(json) };
            get_engine().is_some_and(|eng| eng.file_operation(op, &json).is_ok())
        },
    )
}

/// # Safety
/// `json` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_send_files(json: *const c_char) -> bool {
    unsafe { file_operation(json, rc_mobile::files::Operation::SendFiles) }
}

/// # Safety
/// `json` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_send_file_text(json: *const c_char) -> bool {
    unsafe { file_operation(json, rc_mobile::files::Operation::SendText) }
}

/// # Safety
/// `json` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_pull_files(json: *const c_char) -> bool {
    unsafe { file_operation(json, rc_mobile::files::Operation::PullFiles) }
}

/// # Safety
/// `json` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_accept_files(json: *const c_char) -> bool {
    unsafe { file_operation(json, rc_mobile::files::Operation::AcceptFiles) }
}

/// # Safety
/// `json` must be null or a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn rc_ohos_decline_files(json: *const c_char) -> bool {
    unsafe { file_operation(json, rc_mobile::files::Operation::DeclineFiles) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callbacks_layout_matches_c_header() {
        use std::mem::{offset_of, size_of};
        assert_eq!(size_of::<RcOhosCallbacks>(), 35 * size_of::<usize>());
        let offsets = [
            offset_of!(RcOhosCallbacks, ctx),
            offset_of!(RcOhosCallbacks, on_devices_updated),
            offset_of!(RcOhosCallbacks, on_session_state),
            offset_of!(RcOhosCallbacks, on_stream_info),
            offset_of!(RcOhosCallbacks, on_monitors),
            offset_of!(RcOhosCallbacks, on_windows),
            offset_of!(RcOhosCallbacks, on_app_icon),
            offset_of!(RcOhosCallbacks, on_window_thumb),
            offset_of!(RcOhosCallbacks, on_stats),
            offset_of!(RcOhosCallbacks, on_hint),
            offset_of!(RcOhosCallbacks, on_notice),
            offset_of!(RcOhosCallbacks, on_cursor_shape),
            offset_of!(RcOhosCallbacks, on_cursor_use),
            offset_of!(RcOhosCallbacks, on_cursor_hidden),
            offset_of!(RcOhosCallbacks, on_cursor_meta),
            offset_of!(RcOhosCallbacks, on_cursor_pos),
            offset_of!(RcOhosCallbacks, on_ime_target),
            offset_of!(RcOhosCallbacks, on_relative_mouse),
            offset_of!(RcOhosCallbacks, on_touch_capability),
            offset_of!(RcOhosCallbacks, on_host_mac),
            offset_of!(RcOhosCallbacks, on_vdriver_status),
            offset_of!(RcOhosCallbacks, on_vdisplay_error),
            offset_of!(RcOhosCallbacks, on_gamepad_rumble),
            offset_of!(RcOhosCallbacks, on_gamepad_driver_status),
            offset_of!(RcOhosCallbacks, on_privacy_screen_state),
            offset_of!(RcOhosCallbacks, on_lock_state),
            offset_of!(RcOhosCallbacks, on_unlock_result),
            offset_of!(RcOhosCallbacks, on_vdisplay_pref),
            offset_of!(RcOhosCallbacks, on_route_changed),
            offset_of!(RcOhosCallbacks, on_video_frame),
            offset_of!(RcOhosCallbacks, on_audio_state),
            offset_of!(RcOhosCallbacks, on_audio_pcm),
            offset_of!(RcOhosCallbacks, on_clipboard),
            offset_of!(RcOhosCallbacks, on_file_pending),
            offset_of!(RcOhosCallbacks, on_file_transfers_updated),
        ];
        for (index, offset) in offsets.into_iter().enumerate() {
            assert_eq!(offset, index * size_of::<usize>());
        }
    }

    #[test]
    fn ffi_returns_fallback_after_panic() {
        assert_eq!(ffi(|| "error", || panic!("test unwind")), "error");
    }

    #[test]
    fn string_free_handles_null_and_owned() {
        unsafe { rc_ohos_string_free(std::ptr::null_mut()) };
        let s = out("hello");
        unsafe { rc_ohos_string_free(s) };
    }
}
