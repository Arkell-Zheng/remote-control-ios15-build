//! A confirmed viewer tap may request a keyboard hint for a normal, focused editor.
//! Only role, flags and opaque element identity are examined; never read field contents.
use std::{
    ffi::c_void,
    ptr,
    sync::{Arc, Condvar, Mutex, Weak, atomic::{AtomicBool, AtomicU64, Ordering}},
    thread,
    time::{Duration, Instant},
};

use iroh::endpoint::Connection;
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    macmedia::{Cf, cf_str},
    macsys::{self, CFTypeRef, CGPoint, Rect},
    pipeline::PipeShared, privacy::PrivacyController, proto::Msg,
};

type Out = UnboundedSender<(u64, Option<u64>, Msg)>;
const AGE: Duration = Duration::from_millis(650);
const ATTEMPTS_MS: [u64; 4] = [50, 120, 220, 350];
const AX_ERROR_NO_VALUE: i32 = -25212;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateSystemWide() -> CFTypeRef;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementCopyElementAtPosition(root: CFTypeRef, x: f32, y: f32, out: *mut CFTypeRef) -> i32;
    fn AXUIElementCopyAttributeValue(elem: CFTypeRef, key: CFTypeRef, out: *mut CFTypeRef) -> i32;
    fn AXUIElementCopyAttributeNames(elem: CFTypeRef, out: *mut CFTypeRef) -> i32;
    fn AXUIElementIsAttributeSettable(elem: CFTypeRef, key: CFTypeRef, value: *mut u8) -> i32;
    fn AXUIElementSetMessagingTimeout(elem: CFTypeRef, seconds: f32) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFGetTypeID(obj: CFTypeRef) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFArrayGetCount(arr: CFTypeRef) -> isize;
    fn CFArrayGetValueAtIndex(arr: CFTypeRef, idx: isize) -> CFTypeRef;
    fn CFEqual(a: CFTypeRef, b: CFTypeRef) -> u8;
    fn CFBooleanGetValue(value: CFTypeRef) -> bool;
    fn CFStringGetCString(value: CFTypeRef, buf: *mut u8, size: isize, encoding: u32) -> bool;
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreate(source: *mut c_void) -> *mut c_void;
    fn CGEventGetLocation(event: *mut c_void) -> CGPoint;
}

#[derive(Debug, PartialEq)]
pub(super) struct Screen {
    generation: u64,
    revision: u64,
    input_epoch: u64,
    cover_epoch: u64,
    rect: Rect,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Hit(CGPoint);

fn point_in(rect: Rect, p: CGPoint) -> Option<Hit> {
    // CG global coordinates and AX use desktop points, not backing-store pixels.
    // Negative origins are valid. Keep subpoint precision; do not scale Retina twice.
    (p.x >= f64::from(rect.left) && p.x < f64::from(rect.right)
        && p.y >= f64::from(rect.top) && p.y < f64::from(rect.bottom)).then_some(Hit(p))
}

impl Screen {
    pub(super) fn point(&self) -> Option<Hit> {
        // Unlike the generic cursor helper, a failed sample must not become (0, 0).
        let event = Cf(unsafe { CGEventCreate(ptr::null_mut()) });
        if event.is_null() { return None; }
        point_in(self.rect, unsafe { CGEventGetLocation(event.ptr().cast_mut()) })
    }
}

pub(super) fn paired(held: &mut Option<Screen>, up: Option<Screen>, posted: bool) -> Option<Screen> {
    let down = held.take()?;
    up.filter(|screen| posted && screen == &down)
}

pub(super) struct Session {
    conn: Connection,
    sh: Arc<PipeShared>,
    privacy: PrivacyController,
    out: Out,
    read_only: bool,
    closed: AtomicBool,
    input_epoch: AtomicU64,
    slot: Option<Arc<Latest<Job>>>,
}

impl Session {
    pub(super) fn new(conn: Connection, sh: Arc<PipeShared>, privacy: PrivacyController, out: Out, read_only: bool) -> Self {
        // Per session; never hold the pending-job lock across an AX call.
        let slot = (!read_only).then(|| {
            let slot = Arc::new(Latest::new());
            let worker = Arc::clone(&slot);
            thread::Builder::new().name("ime-target".into()).spawn(move || run(&worker)).ok().map(|_| slot)
        }).flatten();
        Self { conn, sh, privacy, out, read_only, closed: false.into(), input_epoch: 0.into(), slot }
    }

    pub(super) fn close(&self) {
        self.closed.store(true, Ordering::Release);
        if let Some(slot) = &self.slot { slot.clear(true); }
    }
    pub(super) fn invalidate(&self) {
        self.input_epoch.fetch_add(1, Ordering::AcqRel);
        if let Some(slot) = &self.slot { slot.clear(false); }
    }

    pub(super) fn screen(&self, generation: u64, rect: Rect) -> Option<Screen> {
        let s = &self.sh;
        if self.read_only || self.closed.load(Ordering::Acquire) || s.stop.load(Ordering::Acquire)
            || s.viewer_away.load(Ordering::Acquire) || s.no_display.load(Ordering::Acquire)
            || s.target_window.load(Ordering::Acquire) != 0 || s.target_window_changed.load(Ordering::Acquire)
            || !s.output.permits(generation) || *s.display.lock().ok()? != rect
            || self.conn.close_reason().is_some() || crate::privacy::cover_pid() != 0 { return None; }
        Some(Screen { generation, revision: crate::monitors::ready(&s.monitors, generation)?,
            input_epoch: self.input_epoch.load(Ordering::Acquire), cover_epoch: crate::privacy::cover_gen(), rect })
    }
    pub(super) fn matches(&self, screen: &Screen) -> bool {
        self.screen(screen.generation, screen.rect).as_ref() == Some(screen)
    }
}

impl Drop for Session {
    fn drop(&mut self) { self.close(); }
}

struct Job { session: Weak<Session>, screen: Screen, hit: Hit, seq: u32, at: Instant }

// Keep the optional pending job, its revision and shutdown under the same mutex:
// a wake cannot be lost between testing the predicate and entering the condvar.
struct Latest<T> { state: Mutex<Pending<T>>, changed: Condvar }
struct Pending<T> { job: Option<T>, revision: u64, stopped: bool }

impl<T> Latest<T> {
    fn new() -> Self {
        Self { state: Mutex::new(Pending { job: None, revision: 0, stopped: false }), changed: Condvar::new() }
    }
    fn put(&self, job: T) {
        let mut s = self.state.lock().unwrap();
        if s.stopped { return; }
        s.revision = s.revision.wrapping_add(1);
        s.job = Some(job);
        self.changed.notify_one();
    }
    fn clear(&self, stop: bool) {
        let mut s = self.state.lock().unwrap();
        s.stopped |= stop;
        s.revision = s.revision.wrapping_add(1);
        s.job = None;
        self.changed.notify_one();
    }
    fn next(&self) -> Option<(u64, T)> {
        let mut s = self.changed.wait_while(self.state.lock().unwrap(), |s| !s.stopped && s.job.is_none()).unwrap();
        Some((s.revision, s.job.take()?))
    }
    fn wait_until(&self, revision: u64, target: Instant) -> bool {
        let s = self.state.lock().unwrap();
        let (s, _) = self.changed.wait_timeout_while(s, target.saturating_duration_since(Instant::now()),
            |s| !s.stopped && s.revision == revision).unwrap();
        !s.stopped && s.revision == revision
    }
    fn publish_if_current(&self, revision: u64, send: impl FnOnce() -> bool) -> bool {
        let s = self.state.lock().unwrap();
        !s.stopped && s.revision == revision && send()
    }
}

pub(super) fn submit(session: Weak<Session>, screen: Screen, hit: Hit, seq: u32) {
    if seq != 0 && let Some(owner) = session.upgrade() && let Some(slot) = &owner.slot {
        slot.put(Job { session, screen, hit, seq, at: Instant::now() });
    }
}

impl Job {
    fn current(&self) -> Option<Arc<Session>> {
        let s = self.session.upgrade()?;
        if self.at.elapsed() >= AGE || !s.matches(&self.screen)
            || !crate::desktop::unlocked_for_access() || s.privacy.is_active() || s.privacy.is_recovering()
            || !unsafe { macsys::AXIsProcessTrusted() } || self.screen.point()? != self.hit { return None; }
        let (rev, Msg::Monitors { list, current }) = crate::monitors::ready_message(&s.sh.monitors, self.screen.generation)? else { return None; };
        (rev == self.screen.revision && list.get(current as usize).is_some()).then_some(s)
    }
}

// CF objects returned by a Create/Copy call (even a malformed provider result) are
// released through Cf. Check dynamic type before passing objects into a typed CF/AX call.
// Only kAXErrorNoValue denotes a listed optional attribute with no value.
fn ax_value<T>(rc: i32, decode: impl FnOnce() -> Option<T>) -> Option<Option<T>> {
    match rc {
        0 => Some(Some(decode()?)),
        AX_ERROR_NO_VALUE => Some(None),
        _ => None,
    }
}
fn copied_optional(ty: usize, call: impl FnOnce(*mut CFTypeRef) -> i32) -> Option<Option<Cf>> {
    let mut raw = ptr::null();
    let rc = call(&mut raw);
    let result = Cf(raw);
    ax_value(rc, || (!result.is_null() && unsafe { CFGetTypeID(raw) } == ty).then_some(result))
}
fn copied(ty: usize, call: impl FnOnce(*mut CFTypeRef) -> i32) -> Option<Cf> {
    copied_optional(ty, call)?
}
fn eq(a: &Cf, b: &Cf) -> bool { unsafe { CFEqual(a.ptr(), b.ptr()) != 0 } }
fn optional_attribute(el: &Cf, key: &str, ty: usize) -> Option<Option<Cf>> {
    let name = cf_str(key);
    if name.is_null() { return None; }
    copied_optional(ty, |out| unsafe { AXUIElementCopyAttributeValue(el.ptr(), name.ptr(), out) })
}
fn attribute(el: &Cf, key: &str, ty: usize) -> Option<Cf> { optional_attribute(el, key, ty)? }
fn optional_flag(el: &Cf, key: &str) -> Option<Option<bool>> {
    Some(optional_attribute(el, key, unsafe { CFBooleanGetTypeID() })?.map(|v| unsafe { CFBooleanGetValue(v.ptr()) }))
}
fn decode_tag(v: Cf) -> Option<String> {
    let mut buf = [0u8; 128]; // A role is a short identifier; never allocate a provider-specified length.
    if !unsafe { CFStringGetCString(v.ptr(), buf.as_mut_ptr(), buf.len() as isize, 0x0800_0100) } { return None; }
    Some(std::str::from_utf8(&buf[..buf.iter().position(|c| *c == 0)?]).ok()?.to_owned())
}
fn has(names: &Cf, key: &str) -> Option<bool> {
    let k = cf_str(key);
    if k.is_null() { return None; }
    let count = unsafe { CFArrayGetCount(names.ptr()) };
    if !(0..=256).contains(&count) { return None; }
    for i in 0..count {
        let item = unsafe { CFArrayGetValueAtIndex(names.ptr(), i) };
        if item.is_null() || unsafe { CFGetTypeID(item) != CFStringGetTypeID() } { return None; }
        if unsafe { CFEqual(item, k.ptr()) != 0 } { return Some(true); }
    }
    Some(false)
}

#[derive(Debug, PartialEq)]
enum Target { Editor, NonEditor, Unknown }
fn classify(role: &str, sub: &str, writable: bool, editable: Option<bool>) -> Target {
    if is_secure(role, sub) { return Target::Unknown; }
    if matches!(role, "AXButton" | "AXCheckBox" | "AXRadioButton") { return Target::NonEditor; }
    if editable == Some(false) { return Target::Unknown; }
    let native = matches!(role, "AXTextField" | "AXTextArea" | "AXSearchField" | "AXComboBox" | "AXTextInput")
        || matches!(sub, "AXSearchField" | "AXTextInput");
    if (native && (writable || editable == Some(true))) || (role == "AXWebArea" && editable == Some(true)) {
        Target::Editor
    } else { Target::Unknown }
}

fn describe(el: &Cf) -> Option<(Cf, String, String)> {
    if unsafe { AXUIElementSetMessagingTimeout(el.ptr(), 0.1) } != 0 { return None; }
    let names = copied(unsafe { CFArrayGetTypeID() }, |out| unsafe { AXUIElementCopyAttributeNames(el.ptr(), out) })?;
    let role = decode_tag(attribute(el, "AXRole", unsafe { CFStringGetTypeID() })?)?;
    let sub = if has(&names, "AXSubrole")?
        && let Some(v) = optional_attribute(el, "AXSubrole", unsafe { CFStringGetTypeID() })? {
        decode_tag(v)?
    } else { String::new() };
    (!is_secure(&role, &sub)).then_some((names, role, sub))
}

fn sample(job: &Job) -> Option<Option<Cf>> {
    let end = job.at + AGE;
    let root = Cf(unsafe { AXUIElementCreateSystemWide() });
    if root.is_null() { return None; }
    let elem_ty = unsafe { AXUIElementGetTypeID() };
    let at_point = || {
        let p = job.hit.0;
        if Instant::now() >= end { return None; }
        copied(elem_ty, |out| unsafe { AXUIElementCopyElementAtPosition(root.ptr(), p.x as f32, p.y as f32, out) })
    };
    let hit = at_point()?;
    // Never alter the timeout of the system-wide object. Only the worker waits on AX.
    let (hit_names, hit_role, hit_sub) = describe(&hit)?;
    let focused = attribute(&root, "AXFocusedUIElement", elem_ty)?;
    if unsafe { AXUIElementSetMessagingTimeout(focused.ptr(), 0.1) } != 0 { return None; }
    let (names, role, sub) = if eq(&hit, &focused) {
        (hit_names, hit_role, hit_sub)
    } else {
        // A text run inside a focused editor is common on the web. A shared
        // ancestor, another field in the same window or old focus is not proof.
        if !matches!(hit_role.as_str(), "AXStaticText" | "AXGroup")
            || !eq(&attribute(&hit, "AXParent", elem_ty)?, &focused) { return None; }
        describe(&focused)?
    };
    if !optional_flag(&focused, "AXEnabled")?? || Instant::now() >= end { return None; }
    let editable = if has(&names, "AXEditable")? { optional_flag(&focused, "AXEditable")? } else { None };
    let writable = if has(&names, "AXValue")? {
        let k = cf_str("AXValue");
        let mut yes = 0;
        if k.is_null() || unsafe { AXUIElementIsAttributeSettable(focused.ptr(), k.ptr(), &mut yes) } != 0 { return None; }
        yes == 1 // query only mutability; never copy AXValue
    } else { false };
    let verdict = classify(&role, &sub, writable, editable);
    if verdict == Target::Unknown || Instant::now() >= end
        || !eq(&hit, &at_point()?) || !eq(&focused, &attribute(&root, "AXFocusedUIElement", elem_ty)?) { return None; }
    Some((verdict == Target::Editor).then_some(focused))
}

// Windows ime_target::sample treats UIA_IsPasswordPropertyId on either the hit or
// focused editor as Unknown (no ImeTarget), not as an ordinary or cleared field.
fn is_secure(role: &str, sub: &str) -> bool {
    [role, sub].into_iter().any(|r| matches!(r, "AXSecureTextField" | "AXPasswordField"))
}

// Attempt times are offsets from the tap, not cumulative sleeps.
fn retry<T>(mut ready: impl FnMut(Duration) -> bool, mut probe: impl FnMut() -> Option<T>) -> Option<T> {
    for ms in ATTEMPTS_MS {
        if !ready(Duration::from_millis(ms)) { break; }
        if let Some(result) = probe() { return Some(result); }
    }
    None
}

fn run(slot: &Latest<Job>) {
    let mut last: Option<(Cf, u32)> = None;
    while let Some((revision, job)) = slot.next() {
        let Some(editor) = retry(
            |offset| slot.wait_until(revision, job.at + offset) && job.current().is_some(),
            || sample(&job),
        ) else { continue; };
        let Some(s) = job.current() else { continue; };
        let field = match (editor.as_ref(), last.as_ref()) {
            (None, _) => 0,
            (Some(new), Some((old, id))) if eq(new, old) => *id,
            _ => job.seq,
        };
        if slot.publish_if_current(revision, || job.at.elapsed() < AGE && s.out.send((
            job.screen.generation, Some(job.screen.revision), Msg::ImeTarget { seq: job.seq, field },
        )).is_ok()) {
            last = editor.map(|el| (el, field));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen(epoch: u64, rev: u64) -> Screen {
        Screen { generation: 4, revision: rev, input_epoch: epoch, cover_epoch: 0, rect: Rect::default() }
    }

    #[test]
    fn ime_target_no_value_is_not_an_ax_failure_or_a_malformed_value() {
        assert_eq!(ax_value(0, || Some("AXSecureTextField")), Some(Some("AXSecureTextField")));
        assert_eq!(ax_value(AX_ERROR_NO_VALUE, || -> Option<bool> { panic!("no value") }), Some(None));
        assert_eq!(ax_value(-25205, || -> Option<bool> { panic!("failed") }), None);
        assert_eq!(ax_value(0, || None::<bool>), None);
    }

    #[test]
    fn ime_target_latest_tap_replaces_pending_and_invalidates_sample() {
        let slot = Latest::new();
        slot.put(1);
        slot.put(2);
        let (old, value) = slot.next().unwrap();
        assert_eq!(value, 2);
        slot.put(3);
        assert!(!slot.wait_until(old, Instant::now()));
        assert!(!slot.publish_if_current(old, || panic!("stale publish")));
        let (new, value) = slot.next().unwrap();
        assert_eq!(value, 3);
        assert!(slot.publish_if_current(new, || true));
        slot.clear(false);
        assert!(!slot.wait_until(new, Instant::now()));
        slot.put(4);
        slot.clear(true);
        slot.put(5);
        assert!(slot.next().is_none());
    }

    #[test]
    fn ime_target_absolute_retry_offsets_stop_on_focus_or_cancellation() {
        let mut seen = Vec::new();
        let mut attempts = 0;
        let hit = retry(|t| { seen.push(t.as_millis()); true }, || {
            attempts += 1;
            (attempts == 3).then_some(7)
        });
        assert_eq!((hit, seen), (Some(7), vec![50, 120, 220]));
        let mut probes = 0;
        assert_eq!(retry(|t| t < Duration::from_millis(220), || { probes += 1; None::<()> }), None);
        assert_eq!(probes, 2);
        let mut all = Vec::new();
        assert_eq!(retry(|t| { all.push(t); t < AGE }, || None::<()>), None);
        assert_eq!(all, ATTEMPTS_MS.map(Duration::from_millis));
    }

    #[test]
    fn ime_target_close_wakes_an_idle_worker_and_replacement_wakes_a_timed_wait() {
        use std::sync::mpsc;
        let slot = Arc::new(Latest::new());
        slot.put(1);
        let (rev, _) = slot.next().unwrap();
        let w = Arc::clone(&slot);
        let (tx, rx) = mpsc::channel();
        let worker = thread::spawn(move || {
            tx.send(w.wait_until(rev, Instant::now() + Duration::from_secs(60))).unwrap();
            tx.send(w.next().is_some()).unwrap();
            tx.send(w.next().is_some()).unwrap();
        });
        slot.put(2);
        assert!(!rx.recv_timeout(Duration::from_secs(3)).unwrap());
        assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap());
        slot.clear(true);
        assert!(!rx.recv_timeout(Duration::from_secs(3)).unwrap());
        worker.join().unwrap();
    }

    #[test]
    fn ime_target_requires_a_pair_and_consumes_cancelled_contacts() {
        assert!(paired(&mut None, Some(screen(2, 7)), true).is_none());
        for (epoch, rev, posted) in [(3, 7, true), (2, 8, true), (2, 7, false)] {
            let mut held = Some(screen(2, 7));
            assert!(paired(&mut held, Some(screen(epoch, rev)), posted).is_none());
            assert!(held.is_none());
        }
        for changed in [Screen { generation: 8, ..screen(2, 7) }, Screen { cover_epoch: 9, ..screen(2, 7) },
            Screen { rect: Rect { left: -10, ..Rect::default() }, ..screen(2, 7) }] {
            assert!(paired(&mut Some(screen(2, 7)), Some(changed), true).is_none());
        }
        assert!(paired(&mut Some(screen(2, 7)), Some(screen(2, 7)), true).is_some());
    }

    #[test]
    fn ime_target_classifies_metadata_without_consulting_contents() {
        for role in ["AXTextArea", "AXTextField", "AXSearchField", "AXComboBox", "AXTextInput"] {
            assert_eq!(classify(role, "", true, None), Target::Editor);
            assert_eq!(classify(role, "", false, None), Target::Unknown);
        }
        assert_eq!(classify("AXWebArea", "", true, None), Target::Unknown);
        assert_eq!(classify("AXWebArea", "", false, Some(true)), Target::Editor);
        assert_eq!(classify("AXButton", "", false, None), Target::NonEditor);
        assert_eq!(classify("AXTextField", "", true, Some(false)), Target::Unknown);
        assert_eq!(classify("AXSecureTextField", "", true, Some(true)), Target::Unknown);
        assert_eq!(classify("AXTextField", "AXSecureTextField", true, Some(true)), Target::Unknown);
        assert_eq!(classify("AXTextField", "AXPasswordField", true, Some(true)), Target::Unknown);
        assert_eq!(classify("AXGroup", "", true, None), Target::Unknown);
    }

    #[test]
    fn ime_target_retina_and_negative_global_point_edges() {
        let r = Rect { left: -1280, top: -100, right: 0, bottom: 700 };
        let p = |x, y| point_in(r, CGPoint { x, y });
        assert!(p(-1280., -100.).is_some());
        assert!(p(-0.5, 699.5).is_some());
        assert!(p(0., 0.).is_none());
        assert!(p(-4., 700.).is_none());
        assert!(p(f64::NAN, 0.).is_none());
        assert!(p(-2., f64::INFINITY).is_none());
        assert_ne!(p(-2., 3.), p(-2.5, 3.));
    }
}
