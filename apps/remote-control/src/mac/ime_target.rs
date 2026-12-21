//! Minimal, read-only macOS Accessibility (`AXUIElement`) focus detection after a confirmed tap.
//! No text or value is read and no window is activated. Provider failures mean no reply.

use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{
        Arc, Condvar, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use iroh::endpoint::Connection;
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    desktop,
    macmedia::{CFRelease, CFTypeRef, Cf},
    macsys::{CGPoint, Rect},
    pipeline::PipeShared,
    privacy::PrivacyController,
    proto::Msg,
    winlist::{self, AXUIElementRef, ax_bool, ax_copy_attr, ax_settable, ax_string},
};

type Sampled = UnboundedSender<(u64, Option<u64>, Msg)>;

const MAX_AGE: Duration = Duration::from_millis(700);
const ATTEMPTS: [u64; 4] = [35, 120, 260, 420];
const IDLE_EXIT: Duration = Duration::from_secs(5);
const AX_TIMEOUT_S: f32 = 0.15;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(src: *mut c_void) -> *mut c_void;
    fn CGEventGetLocation(e: *mut c_void) -> CGPoint;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFHash(cf: CFTypeRef) -> usize;
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateSystemWide() -> AXUIElementRef;
    fn AXUIElementSetMessagingTimeout(e: AXUIElementRef, seconds: f32) -> i32;
    fn AXUIElementGetPid(e: AXUIElementRef, pid: *mut i32) -> i32;
}

pub(crate) struct Session {
    conn: Connection,
    closed: AtomicBool,
    input_epoch: AtomicU64,
    sh: Arc<PipeShared>,
    privacy: PrivacyController,
    out: Sampled,
}

impl Session {
    pub(crate) fn new(conn: Connection, sh: Arc<PipeShared>, privacy: PrivacyController, out: Sampled) -> Self {
        Self { conn, sh, privacy, out, closed: AtomicBool::new(false), input_epoch: AtomicU64::new(0) }
    }

    pub(crate) fn invalidate(&self) {
        self.input_epoch.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    pub(crate) fn screen(&self, generation: u64, rect: Rect) -> Option<Screen> {
        let s = &self.sh;
        let window = s.target_window.load(Ordering::Acquire);
        if self.closed.load(Ordering::Acquire)
            || s.read_only
            || s.stop.load(Ordering::Acquire)
            || !s.output.permits(generation)
            || crate::monitors::ready(&s.monitors, generation).is_none()
            || s.viewer_away.load(Ordering::Acquire)
            || s.no_display.load(Ordering::Acquire)
            || *s.display.lock().unwrap() != rect
            || s.target_window_changed.load(Ordering::Acquire)
            || self.conn.close_reason().is_some()
            || self.privacy.is_active()
        {
            return None;
        }
        Some(Screen {
            generation,
            input_epoch: self.input_epoch.load(Ordering::Acquire),
            monitor: s.monitors.active_id()?,
            rect,
            window,
        })
    }

    pub(crate) fn matches(&self, screen: &Screen) -> bool {
        let current = *self.sh.display.lock().unwrap();
        self.screen(screen.generation, current).is_some_and(|s| s.matches(screen))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Screen {
    generation: u64,
    input_epoch: u64,
    monitor: String,
    rect: Rect,
    window: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Hit {
    x: i32,
    y: i32,
}

impl Hit {
    pub(crate) fn same_pos(self, other: Self) -> bool {
        self == other
    }
}

fn norm_to_point(rect: Rect, x: u16, y: u16) -> (i32, i32) {
    let w = (rect.right - rect.left - 1).max(0) as i64;
    let h = (rect.bottom - rect.top - 1).max(0) as i64;
    (
        rect.left + (x as i64 * w / 65535) as i32,
        rect.top + (y as i64 * h / 65535) as i32,
    )
}

fn cursor_point() -> Option<(i32, i32)> {
    unsafe {
        let e = CGEventCreate(std::ptr::null_mut());
        if e.is_null() {
            return None;
        }
        let p = CGEventGetLocation(e);
        CFRelease(e.cast());
        (p.x.is_finite() && p.y.is_finite()).then_some((p.x.round() as i32, p.y.round() as i32))
    }
}

impl Screen {
    pub(crate) fn point(&self) -> Option<Hit> {
        let (x, y) = cursor_point()?;
        self.hit_at(x, y)
    }

    pub(crate) fn hit_norm(&self, x: u16, y: u16) -> Option<Hit> {
        let (px, py) = norm_to_point(self.rect, x, y);
        self.hit_at(px, py)
    }

    pub(crate) fn matches(&self, other: &Screen) -> bool {
        let (a, b) = (self.rect, other.rect);
        self.generation == other.generation
            && self.input_epoch == other.input_epoch
            && self.monitor == other.monitor
            && self.window == other.window
            && (a == b
                || self.window != 0
                    && a.left.abs_diff(b.left) <= 2
                    && a.right.abs_diff(b.right) <= 2
                    && a.top.abs_diff(b.top) <= 2
                    && a.bottom.abs_diff(b.bottom) <= 2)
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<Hit> {
        let r = self.rect;
        ((r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)).then_some(Hit { x, y })
    }
}

pub(crate) fn paired(down: &mut Option<Screen>, up: Option<Screen>, inserted: bool) -> Option<Screen> {
    let down = down.take()?;
    up.filter(|s| inserted && s.matches(&down))
}

struct Job {
    session: Weak<Session>,
    screen: Screen,
    seq: u32,
    at: Instant,
    attempt: usize,
}

impl Job {
    fn current(&self) -> bool {
        self.at.elapsed() < MAX_AGE
            && self.session.upgrade().is_some_and(|s| s.matches(&self.screen))
            && desktop::user_desktop_shown()
            && !desktop::screen_locked()
    }
}

#[derive(Default)]
struct WorkerState {
    alive: bool,
    worker_gen: u64,
    retry: Option<Instant>,
    pending: HashMap<usize, Job>,
}

#[derive(Default)]
struct WorkerMgr {
    state: Mutex<WorkerState>,
    wake: Condvar,
}

struct WorkerGuard(Arc<WorkerMgr>, u64);

impl WorkerState {
    fn take_next(&mut self, now: Instant) -> Result<(usize, Job), Option<Duration>> {
        let (&key, time) = self
            .pending
            .iter()
            .map(|(k, j)| (k, j.at + Duration::from_millis(ATTEMPTS[j.attempt])))
            .min_by_key(|(_, time)| *time)
            .ok_or(None)?;
        if time > now {
            return Err(Some(time - now));
        }
        Ok((key, self.pending.remove(&key).unwrap()))
    }
}

impl Drop for WorkerGuard {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(|err| err.into_inner());
        if state.alive && state.worker_gen == self.1 {
            state.alive = false;
            state.retry = Some(Instant::now() + Duration::from_millis(150));
        }
    }
}

pub(crate) fn submit(session: Weak<Session>, screen: Screen, _hit: Hit, seq: u32) {
    static MANAGER: OnceLock<Arc<WorkerMgr>> = OnceLock::new();
    let mgr = MANAGER.get_or_init(Arc::default);
    let at = Instant::now();
    let mut state = mgr.state.lock().unwrap();
    state.pending.retain(|_, job| job.at.elapsed() < MAX_AGE);
    state.pending.insert(session.as_ptr() as usize, Job { session, screen, seq, at, attempt: 0 });
    if !state.alive && state.retry.is_none_or(|retry| retry <= at) {
        state.worker_gen = state.worker_gen.wrapping_add(1);
        let gen_id = state.worker_gen;
        state.alive = true;
        let worker = mgr.clone();
        if let Err(e) = thread::Builder::new().name("ime-target".into()).spawn(move || {
            let _guard = WorkerGuard(worker.clone(), gen_id);
            run(&worker);
        }) {
            state.alive = false;
            state.retry = Some(at + Duration::from_millis(150));
            crate::log!("ime target worker unavailable: {e}");
        }
    }
    mgr.wake.notify_one();
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FieldId {
    pid: i32,
    cf_hash: usize,
    role: String,
    subrole: Option<String>,
    identifier: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
enum Sample {
    Input(Option<FieldId>),
    NonInput,
}

fn identity(last: Option<&(FieldId, u32)>, id: Option<&FieldId>, seq: u32) -> u32 {
    last.filter(|(old, _)| Some(old) == id).map_or(seq, |(_, field)| *field)
}

fn run(mgr: &WorkerMgr) {
    let mut fields: HashMap<usize, (Weak<Session>, Option<(FieldId, u32)>)> = HashMap::new();
    loop {
        let (key, mut job) = {
            let mut s = mgr.state.lock().unwrap();
            let mut idle_since = Instant::now();
            loop {
                match s.take_next(Instant::now()) {
                    Ok(job) => break job,
                    Err(Some(wait)) => {
                        s = mgr.wake.wait_timeout(s, wait).unwrap().0;
                        idle_since = Instant::now();
                    }
                    Err(None) => {
                        let Some(rem) = IDLE_EXIT.checked_sub(idle_since.elapsed()) else {
                            s.alive = false;
                            s.retry = None;
                            return;
                        };
                        s = mgr.wake.wait_timeout(s, rem).unwrap().0;
                    }
                }
            }
        };
        if !job.current() {
            continue;
        }
        let deadline = job.at + MAX_AGE;
        let result = sample(job.screen.window, deadline);
        if !job.current() {
            continue;
        }
        let mut state = mgr.state.lock().unwrap();
        if state.pending.contains_key(&key) {
            continue;
        }
        let next_attempt = (job.attempt + 1..ATTEMPTS.len())
            .find(|&i| job.at + Duration::from_millis(ATTEMPTS[i]) > Instant::now());
        match result {
            Some(Sample::Input(id)) => {
                fields.retain(|_, (session, _)| session.strong_count() != 0);
                let last = &mut fields.entry(key).or_insert_with(|| (job.session.clone(), None)).1;
                let field = identity(last.as_ref(), id.as_ref(), job.seq);
                if let Some(session) = job.session.upgrade()
                    && session.out.send((job.screen.generation, None, Msg::ImeTarget { seq: job.seq, field })).is_ok()
                {
                    *last = id.map(|id| (id, field));
                }
            }
            Some(Sample::NonInput) if next_attempt.is_some() => {
                job.attempt = next_attempt.unwrap();
                state.pending.insert(key, job);
            }
            Some(Sample::NonInput) => {
                fields.retain(|_, (session, _)| session.strong_count() != 0);
                let last = &mut fields.entry(key).or_insert_with(|| (job.session.clone(), None)).1;
                if let Some(session) = job.session.upgrade()
                    && session.out.send((job.screen.generation, None, Msg::ImeTarget { seq: job.seq, field: 0 })).is_ok()
                {
                    *last = None;
                }
            }
            None => {
                if let Some(i) = next_attempt {
                    job.attempt = i;
                    state.pending.insert(key, job);
                }
            }
        }
    }
}

fn frontmost_pid() -> Option<i32> {
    autoreleasepool(|_| {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let pid = app.processIdentifier();
        (pid > 0).then_some(pid)
    })
}


/// Pure classifier for macOS Accessibility focus attributes.
fn classify_ax_role(
    role: &str,
    subrole: Option<&str>,
    enabled: Option<bool>,
    editable: Option<bool>,
    value_settable: Option<bool>,
    selected_text_settable: Option<bool>,
) -> bool {
    if enabled == Some(false) || editable == Some(false) {
        return false;
    }
    match role {
        "AXTextField" | "AXTextArea" | "AXSearchField" => {
            if subrole == Some("AXSecureTextField") {
                true
            } else {
                value_settable != Some(false) || selected_text_settable == Some(true)
            }
        }
        "AXComboBox" => {
            editable == Some(true) || value_settable == Some(true) || selected_text_settable == Some(true)
        }
        "AXWebArea" | "AXGroup" | "AXStaticText" | "AXGenericElement" | "AXUnknown" => {
            editable == Some(true) || selected_text_settable == Some(true)
        }
        _ => false,
    }
}

fn sample(window: u64, end: Instant) -> Option<Sample> {
    if !crate::macsys::can_post_events() || desktop::screen_locked() || Instant::now() >= end {
        return None;
    }
    let fg_pid = frontmost_pid()?;
    if window != 0 && winlist::window_by_id(window).map(|w| w.pid).filter(|&p| p > 0) != Some(fg_pid) {
        return None;
    }

    let sys_raw = unsafe { AXUIElementCreateSystemWide() };
    if sys_raw.is_null() {
        return None;
    }
    let sys = Cf(sys_raw);

    if Instant::now() >= end {
        return None;
    }
    let focused = ax_copy_attr(sys.ptr(), "AXFocusedUIElement")?;
    unsafe {
        let _ = AXUIElementSetMessagingTimeout(focused.ptr(), AX_TIMEOUT_S);
    }

    let mut el_pid = 0i32;
    if unsafe { AXUIElementGetPid(focused.ptr(), &mut el_pid) } != 0 || el_pid != fg_pid {
        return None;
    }

    if Instant::now() >= end {
        return None;
    }
    let role = ax_string(focused.ptr(), "AXRole")?;
    let subrole = ax_string(focused.ptr(), "AXSubrole");
    let enabled = ax_bool(focused.ptr(), "AXEnabled");
    let editable = ax_bool(focused.ptr(), "AXEditable");
    let value_settable = ax_settable(focused.ptr(), "AXValue");
    let selected_text_settable = ax_settable(focused.ptr(), "AXSelectedText");

    let result = if classify_ax_role(
        &role,
        subrole.as_deref(),
        enabled,
        editable,
        value_settable,
        selected_text_settable,
    ) {
        let identifier = ax_string(focused.ptr(), "AXIdentifier")
            .or_else(|| ax_string(focused.ptr(), "AXDOMIdentifier"));
        let cf_hash = unsafe { CFHash(focused.ptr()) };
        Sample::Input(Some(FieldId { pid: el_pid, cf_hash, role, subrole, identifier }))
    } else {
        Sample::NonInput
    };

    // Guard against frontmost app switch during sampling.
    if frontmost_pid() != Some(fg_pid) {
        return None;
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_target_up_requires_successful_down_on_same_generation_and_screen() {
        let screen = |generation, id: &str, window, n| Screen {
            generation,
            input_epoch: 0,
            monitor: id.into(),
            rect: Rect { left: n, top: n, right: n + 50, bottom: n + 50 },
            window,
        };
        assert!(paired(&mut None, Some(screen(2, "a", 0, 0)), true).is_none());
        for (gen_id, id, inserted) in [(4, "a", true), (2, "b", true), (2, "a", false)] {
            let mut held = Some(screen(2, "a", 0, 0));
            assert!(paired(&mut held, Some(screen(gen_id, id, 0, 0)), inserted).is_none());
            assert!(held.is_none());
        }
        let mut held = Some(screen(2, "a", 0, 0));
        let mut resumed = screen(2, "a", 0, 0);
        resumed.input_epoch += 1;
        assert!(paired(&mut held, Some(resumed), true).is_none());
        let mut held = Some(screen(2, "a", 1, 0));
        assert_eq!(paired(&mut held, Some(screen(2, "a", 1, 2)), true), Some(screen(2, "a", 1, 2)));
        assert!(held.is_none());
        let mut held = Some(screen(2, "a", 1, 0));
        assert!(paired(&mut held, Some(screen(2, "a", 1, 3)), true).is_none());
    }

    #[test]
    fn ime_target_norm_to_point_maps_edges_and_offset_monitors() {
        let r = Rect { left: -1920, top: 100, right: 0, bottom: 1180 };
        assert_eq!(norm_to_point(r, 0, 0), (-1920, 100));
        assert_eq!(norm_to_point(r, 65535, 65535), (-1, 1179));
        let (mx, my) = norm_to_point(r, 32768, 32768);
        assert!((r.left..r.right).contains(&mx));
        assert!((r.top..r.bottom).contains(&my));
    }

    #[test]
    fn ime_target_field_identity_reuse_and_change() {
        let id_a = FieldId {
            pid: 42,
            cf_hash: 0x1234,
            role: "AXTextField".into(),
            subrole: None,
            identifier: Some("search".into()),
        };
        let id_b = FieldId { cf_hash: 0x5678, ..id_a.clone() };
        let last = Some(&(id_a.clone(), 5));
        assert_eq!(identity(None, Some(&id_a), 5), 5);
        assert_eq!(identity(last, Some(&id_a), 6), 5);
        assert_eq!(identity(last, Some(&id_b), 6), 6);
        assert_eq!(identity(last, None, 6), 6);
    }

    #[test]
    fn ime_target_classify_ax_role_decision_table() {
        // Hard vetoes: disabled or explicitly non-editable.
        assert!(!classify_ax_role("AXTextField", None, Some(false), Some(true), Some(true), Some(true)));
        assert!(!classify_ax_role("AXTextField", None, Some(true), Some(false), Some(true), Some(true)));

        // Standard text inputs, secure password fields, and read-only text fields.
        assert!(classify_ax_role("AXTextField", None, Some(true), None, Some(true), None));
        assert!(classify_ax_role("AXTextArea", None, Some(true), None, None, None));
        assert!(classify_ax_role("AXSearchField", None, Some(true), None, Some(true), None));
        assert!(classify_ax_role("AXTextField", Some("AXSecureTextField"), Some(true), None, Some(false), Some(false)));
        assert!(!classify_ax_role("AXTextField", None, Some(true), None, Some(false), Some(false)));
        assert!(classify_ax_role("AXTextArea", None, Some(true), None, Some(false), Some(true)));

        // ComboBox: editable vs read-only picker.
        assert!(classify_ax_role("AXComboBox", None, Some(true), None, Some(true), None));
        assert!(!classify_ax_role("AXComboBox", None, Some(true), None, Some(false), Some(false)));
        assert!(!classify_ax_role("AXComboBox", None, Some(true), None, None, None));

        // Web/Electron contenteditable containers vs non-editable text.
        assert!(classify_ax_role("AXWebArea", None, Some(true), Some(true), None, None));
        assert!(classify_ax_role("AXGroup", None, Some(true), None, None, Some(true)));
        assert!(!classify_ax_role("AXWebArea", None, Some(true), None, None, None));
        assert!(!classify_ax_role("AXStaticText", None, Some(true), None, None, Some(false)));

        // Non-input UI chrome.
        for role in ["AXButton", "AXLink", "AXMenuItem", "AXCheckBox", "AXImage", "AXWindow", "AXTable"] {
            assert!(!classify_ax_role(role, None, Some(true), Some(true), Some(true), Some(true)));
        }
    }
}
