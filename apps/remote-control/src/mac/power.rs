//! macOS: keep the Mac and its display awake while someone is connected
//! (IOKit power assertions), and wake a sleeping display. While the lobby
//! runs in the background, a Mac on mains power does not go to sleep: the
//! display still goes dark and the screen still locks as set in System
//! Settings, but the Mac stays reachable (Windows: the service's helper).

use std::{
    ffi::c_void,
    process::{Child, Command, Stdio},
    sync::{Condvar, LazyLock, Mutex, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};

use objc2_core_foundation::{CFRetained, CFRunLoop, CFRunLoopRunResult, CFRunLoopSource, CFRunLoopSourceContext, kCFRunLoopDefaultMode};

use crate::log;

/// The lobby's "keep awake" setting (Windows: stay awake on mains power).
pub static STAY_AWAKE: AtomicBool = AtomicBool::new(true);

type IOPMAssertionID = u32;
type CFStringRef = *const c_void;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionCreateWithName(
        assertion_type: CFStringRef,
        level: u32,
        name: CFStringRef,
        id: *mut IOPMAssertionID,
    ) -> i32;
    fn IOPMAssertionRelease(id: IOPMAssertionID) -> i32;
    fn IOPMAssertionDeclareUserActivity(name: CFStringRef, user_type: u32, id: *mut IOPMAssertionID) -> i32;
    fn IOPSNotificationCreateRunLoopSource(callback: extern "C" fn(*mut c_void), context: *mut c_void) -> *mut CFRunLoopSource;
    fn IOPSCopyPowerSourcesInfo() -> *const c_void;
    fn IOPSGetProvidingPowerSourceType(snapshot: *const c_void) -> CFStringRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
    fn CFEqual(a: *const c_void, b: *const c_void) -> u8;
}

const K_IOPM_ASSERTION_LEVEL_ON: u32 = 255;

// Every successful create owns exactly one reference, including on an
// early return if the second allocation in assert() fails.
struct CfString(std::ptr::NonNull<c_void>);

impl CfString {
    // SAFETY: value is null or an owned CFString returned by a Create rule API.
    unsafe fn from_create(value: CFStringRef) -> Option<Self> {
        std::ptr::NonNull::new(value.cast_mut()).map(Self)
    }

    fn ptr(&self) -> CFStringRef { self.0.as_ptr() }
}

impl Drop for CfString {
    fn drop(&mut self) { unsafe { CFRelease(self.ptr()) } }
}

fn cfstr(s: &str) -> Option<CfString> {
    unsafe { CfString::from_create(crate::macsys::cf_string(s)) }
}

fn assert(kind: &str, why: &str) -> Option<IOPMAssertionID> {
    let k = cfstr(kind)?;
    let n = cfstr(why)?;
    let mut id = 0;
    let r = unsafe { IOPMAssertionCreateWithName(k.ptr(), K_IOPM_ASSERTION_LEVEL_ON, n.ptr(), &mut id) };
    (r == 0).then_some(id)
}

/// IOKit may omit the snapshot or source type on a desktop Mac.
fn sample_mains(ac: &CfString) -> Option<bool> {
    unsafe {
        let info = IOPSCopyPowerSourcesInfo();
        if info.is_null() { return None; }
        let kind = IOPSGetProvidingPowerSourceType(info);
        let mains = (!kind.is_null()).then(|| CFEqual(kind, ac.ptr()) != 0);
        CFRelease(info);
        mains
    }
}

struct MainsHold(IOPMAssertionID);

impl Drop for MainsHold {
    fn drop(&mut self) { unsafe { IOPMAssertionRelease(self.0) }; }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Supply { Off, Battery, Mains }

struct MainsPolicy<G> {
    last: Option<Supply>,
    held: Option<G>,
}

impl<G> MainsPolicy<G> {
    fn update(&mut self, enabled: bool, power_event: bool, sample: impl FnOnce() -> Option<bool>,
              acquire: impl FnOnce() -> Option<G>) -> Option<Supply> {
        if !power_event && self.last.is_some_and(|last| (last != Supply::Off) == enabled) {
            return None;
        }
        // With no reported source, keep the same policy as a desktop on AC.
        let next = if !enabled { Supply::Off } else if sample().unwrap_or(true) { Supply::Mains } else { Supply::Battery };
        if self.last == Some(next) { return None; }
        self.held = if next == Supply::Mains { acquire() } else { None };
        self.last = Some(next);
        Some(next)
    }
}

struct MainsNotifier {
    settings: CFRetained<CFRunLoopSource>,
    run_loop: CFRetained<CFRunLoop>,
}

// Only signal and wake from other threads. The watcher owns registration and callbacks.
unsafe impl Send for MainsNotifier {}
static MAINS_NOTIFIER: Mutex<Option<MainsNotifier>> = Mutex::new(None);
static POWER_CHANGED: AtomicBool = AtomicBool::new(true);

/// Writes the preference and wakes the owner of the existing system-sleep assertion.
pub fn set_stay_awake(on: bool) {
    STAY_AWAKE.store(on, Ordering::SeqCst);
    if let Some(wake) = MAINS_NOTIFIER.lock().unwrap().as_ref() {
        wake.settings.signal();
        wake.run_loop.wake_up();
    }
}

extern "C" fn power_changed(_: *mut c_void) { POWER_CHANGED.store(true, Ordering::Relaxed); }
unsafe extern "C-unwind" fn setting_changed(_: *mut c_void) {}

fn watch_mains() -> Result<(), &'static str> {
    let run_loop = CFRunLoop::current().ok_or("no run loop")?;
    let mode = unsafe { kCFRunLoopDefaultMode }.ok_or("no default run-loop mode")?;
    let ac = cfstr("AC Power").ok_or("cannot allocate AC power label")?;
    let mut ctx = CFRunLoopSourceContext {
        version: 0, info: std::ptr::null_mut(), retain: None, release: None, copyDescription: None,
        equal: None, hash: None, schedule: None, cancel: None, perform: Some(setting_changed),
    };
    let settings = unsafe { CFRunLoopSource::new(None, 0, &mut ctx) }.ok_or("cannot create settings source")?;
    // Create rule: retain this source until it is unscheduled.
    let power = unsafe { IOPSNotificationCreateRunLoopSource(power_changed, std::ptr::null_mut()) };
    let power = std::ptr::NonNull::new(power).ok_or("IOPSNotificationCreateRunLoopSource failed")?;
    let power = unsafe { CFRetained::from_raw(power) };
    run_loop.add_source(Some(&settings), Some(mode));
    run_loop.add_source(Some(&power), Some(mode));
    *MAINS_NOTIFIER.lock().unwrap() = Some(MainsNotifier { settings: settings.clone(), run_loop: run_loop.clone() });

    let mut policy = MainsPolicy { last: None, held: None };
    loop {
        let event = POWER_CHANGED.swap(false, Ordering::Relaxed);
        match policy.update(STAY_AWAKE.load(Ordering::SeqCst), event, || sample_mains(&ac), || {
            assert("PreventUserIdleSystemSleep", "remote-control: stay reachable on mains power").map(MainsHold)
        }) {
            Some(Supply::Mains) if policy.held.is_some() => log!("on mains power: no sleep while remote-control runs"),
            Some(Supply::Mains) => log!("on mains power: the Mac would not stay awake (IOPMAssertionCreateWithName failed)"),
            Some(Supply::Battery) => log!("on battery: sleeps as usual"),
            Some(Supply::Off) => log!("stay awake disabled: sleeps as usual"),
            None => {}
        }
        // Block until either the power-source notification or a setting change wakes the loop.
        let result = CFRunLoop::run_in_mode(Some(mode), f64::MAX, true);
        if matches!(result, CFRunLoopRunResult::Finished | CFRunLoopRunResult::Stopped) { break; }
    }
    MAINS_NOTIFIER.lock().unwrap().take();
    run_loop.remove_source(Some(&power), Some(mode));
    run_loop.remove_source(Some(&settings), Some(mode));
    Err("notification run loop stopped")
}

/// Keep only the system awake on mains; display sleep and screen locking remain unchanged.
pub fn stay_awake_on_mains() {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        if let Err(e) = std::thread::Builder::new().name("stay-awake".into()).spawn(|| {
            if let Err(e) = watch_mains() { log!("stay-awake notifications unavailable ({e}): sleeps as usual"); }
        }) { log!("stay-awake thread: {e}"); }
    });
}

#[cfg(test)]
mod mains_policy_tests {
    use super::{MainsPolicy, Supply};
    use std::cell::Cell;

    #[test]
    fn events_and_settings_acquire_once_and_release() {
        struct Hold<'a>(&'a Cell<u32>);
        impl Drop for Hold<'_> { fn drop(&mut self) { self.0.set(self.0.get() + 1); } }
        let releases = Cell::new(0);
        let mut policy = MainsPolicy { last: None, held: None };
        assert_eq!(policy.update(true, true, || Some(true), || Some(Hold(&releases))), Some(Supply::Mains));
        assert_eq!(policy.update(true, true, || Some(true), || panic!("duplicate assertion")), None);
        assert_eq!(policy.update(true, false, || panic!("idle IOKit query"), || unreachable!()), None);
        assert_eq!(policy.update(true, true, || Some(false), || unreachable!()), Some(Supply::Battery));
        assert_eq!(releases.get(), 1);
        assert_eq!(policy.update(false, false, || unreachable!(), || unreachable!()), Some(Supply::Off));
        assert_eq!(policy.update(false, true, || unreachable!(), || unreachable!()), None);
        assert_eq!(policy.update(true, false, || Some(true), || Some(Hold(&releases))), Some(Supply::Mains));
        assert_eq!(policy.update(false, false, || unreachable!(), || unreachable!()), Some(Supply::Off));
        assert_eq!(releases.get(), 2);
    }

    #[test]
    fn failed_acquisition_does_not_hold_an_assertion() {
        let mut policy = MainsPolicy { last: None, held: None };
        assert_eq!(policy.update(true, true, || Some(true), || None::<()>), Some(Supply::Mains));
        assert!(policy.held.is_none());
        assert_eq!(policy.update(true, true, || Some(false), || unreachable!()), Some(Supply::Battery));
        assert_eq!(policy.update(true, true, || Some(true), || Some(())), Some(Supply::Mains));
        assert!(policy.held.is_some());
        assert_eq!(policy.update(true, true, || None, || panic!("already on mains")), None);
        assert!(policy.held.is_some());
    }

    #[test]
    fn absent_snapshot_or_source_type_uses_mains_only_when_enabled() {
        let mut policy = MainsPolicy { last: None, held: None };
        assert_eq!(policy.update(false, true, || panic!("setting off"), || unreachable!()), Some(Supply::Off));
        assert_eq!(policy.update(true, false, || None, || Some(())), Some(Supply::Mains));
        assert!(policy.held.is_some());
        assert_eq!(policy.update(true, true, || Some(true), || panic!("duplicate assertion")), None);
        assert_eq!(policy.update(true, true, || Some(false), || unreachable!()), Some(Supply::Battery));
        assert!(policy.held.is_none());
        assert_eq!(policy.update(true, true, || None, || Some(())), Some(Supply::Mains));
        assert_eq!(policy.update(false, false, || unreachable!(), || unreachable!()), Some(Supply::Off));
        assert!(policy.held.is_none());
    }
}

static WAKE_ON_CONNECT: AtomicBool = AtomicBool::new(true);
static WAKE: LazyLock<(Mutex<WakeQueue>, Condvar)> = LazyLock::new(Default::default);

#[derive(Clone, Copy)]
enum WakeKind { Automatic, Explicit }

#[derive(Clone, Copy, Default)]
struct WakeRequests {
    automatic: Option<Instant>,
    explicit: Option<Instant>,
}

impl WakeRequests {
    fn add(&mut self, kind: WakeKind, until: Instant, auto_enabled: bool) -> bool {
        let slot = match kind {
            WakeKind::Automatic if !auto_enabled => return false,
            WakeKind::Automatic => &mut self.automatic,
            WakeKind::Explicit => &mut self.explicit,
        };
        *slot = (*slot).max(Some(until));
        true
    }

    fn until(self) -> Option<Instant> { self.automatic.max(self.explicit) }

    fn retain(&mut self, now: Instant, auto_enabled: bool, explicit_allowed: bool) {
        self.automatic = self.automatic.filter(|&t| auto_enabled && t > now);
        self.explicit = self.explicit.filter(|&t| explicit_allowed && t > now);
    }

    fn merge(&mut self, newer: Self) {
        self.automatic = self.automatic.max(newer.automatic);
        self.explicit = self.explicit.max(newer.explicit);
    }
}

#[derive(Default)]
struct WakeQueue {
    started: bool,
    cancel_auto: bool,
    pending: WakeRequests,
}

pub fn set_wake_on_connect(on: bool) {
    let (lock, cv) = &*WAKE;
    let mut queue = lock.lock().unwrap();
    WAKE_ON_CONNECT.store(on, Ordering::Release);
    if !on {
        queue.pending.automatic = None;
        queue.cancel_auto = true;
        cv.notify_one();
    }
}

pub fn wake_on_connect() -> bool {
    WAKE_ON_CONNECT.load(Ordering::Acquire)
}

pub fn wake_screen() {
    if wake_on_connect() {
        wake_display_for(Duration::from_secs(10));
    }
}

/// A connection or a pipeline retry must respect the host preference.
pub fn wake_display_for(duration: Duration) {
    enqueue_wake(duration, WakeKind::Automatic);
}

/// Explicit on-demand display wake.
/// Bypasses the automatic `WAKE_ON_CONNECT` toggle and works while locked.
pub fn wake_display_now(duration: std::time::Duration) {
    enqueue_wake(duration, WakeKind::Explicit);
}

/// Coalesce concurrent requests. No IOKit, CG or process calls on the caller.
fn enqueue_wake(duration: Duration, kind: WakeKind) {
    if duration.is_zero() { return; }
    let Some(until) = Instant::now().checked_add(duration) else { return };
    let (lock, cv) = &*WAKE;
    let mut queue = lock.lock().unwrap();
    if !queue.pending.add(kind, until, wake_on_connect()) { return; }
    if !queue.started {
        if let Err(e) = std::thread::Builder::new().name("display-wake".into()).spawn(wake_worker) {
            queue.pending = WakeRequests::default();
            log!("power: display wake worker unavailable: {e}");
            return;
        }
        queue.started = true;
    }
    cv.notify_one();
}

#[derive(Default)]
struct WakeLease {
    until: Option<Instant>,
    probe_at: Option<Instant>,
    failed: bool,
}

impl WakeLease {
    fn extend(&mut self, until: Instant, now: Instant, declared: bool) {
        self.until = self.until.max(Some(until));
        // Refreshing the hold must not keep pushing the first probe back.
        if !declared {
            self.failed = true;
            self.probe_at = Some(now);
        } else {
            self.probe_at.get_or_insert(now + Duration::from_millis(1200));
        }
    }

    fn next(&self, now: Instant, busy: bool) -> Option<Instant> {
        // Even after the lease ended, reap a late child without blocking new requests.
        if busy {
            let poll = now + Duration::from_millis(250);
            return Some(self.until.map_or(poll, |until| until.min(poll)));
        }
        let until = self.until?;
        Some(until.min(self.probe_at.unwrap_or(until)))
    }

    fn fallback_due(&mut self, now: Instant, busy: bool, asleep: impl FnOnce() -> bool) -> bool {
        if busy || self.probe_at.is_none_or(|at| now < at) { return false; }
        self.probe_at = None;
        std::mem::take(&mut self.failed) || asleep()
    }
}

fn declare_activity(held: &mut Option<IOPMAssertionID>) -> bool {
    let Some(name) = cfstr("remote-control: display wake") else { return false; };
    // IOPM takes the previous ID on renewal and may return another ID.
    let mut id = held.unwrap_or(0);
    let ok = unsafe { IOPMAssertionDeclareUserActivity(name.ptr(), 0 /* kIOPMUserActiveLocal */, &mut id) == 0 };
    if ok { *held = Some(id); }
    ok
}

const REAP_LIMIT: Duration = Duration::from_millis(100);

fn reap_before(deadline: Instant, mut probe: impl FnMut() -> std::io::Result<bool>) -> std::io::Result<bool> {
    loop {
        if probe()? { return Ok(true); }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() { return Ok(false); }
        std::thread::sleep(left.min(Duration::from_millis(10)));
    }
}

fn stop_helper(child: &mut Option<Child>) {
    let Some(c) = child.as_mut() else { return; };
    let _ = c.kill();
    // Keep the handle on timeout: later nonblocking polls can still reap it,
    // and we never launch overlapping caffeinate processes.
    match reap_before(Instant::now() + REAP_LIMIT, || c.try_wait().map(|status| status.is_some())) {
        Ok(true) => *child = None,
        Ok(false) => log!("power: caffeinate exit pending; will retry without blocking"),
        Err(e) => log!("power: cannot confirm caffeinate exit: {e}"),
    }
}

fn wake_worker() {
    let (lock, cv) = &*WAKE;
    let mut active = WakeRequests::default();
    let mut lease = WakeLease::default();
    let mut held = None;
    let mut child: Option<Child> = None;
    loop {
        let (cancel_auto, mut request) = {
            let mut queue = lock.lock().unwrap();
            if !queue.cancel_auto && queue.pending.until().is_none() {
                let now = Instant::now();
                queue = match lease.next(now, child.is_some()) {
                    Some(at) => cv.wait_timeout(queue, at.saturating_duration_since(now)).unwrap().0,
                    None => cv.wait(queue).unwrap(),
                };
            }
            (std::mem::take(&mut queue.cancel_auto), std::mem::take(&mut queue.pending))
        };

        let now = Instant::now();
        if child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(Some(_)))) {
            child = None;
        }
        if cancel_auto { active.automatic = None; }
        let auto_enabled = wake_on_connect();
        active.retain(now, auto_enabled, true);
        request.retain(now, auto_enabled, true);
        if lease.until.is_some() && active.until().is_none() {
            if let Some(id) = held.take() { unsafe { IOPMAssertionRelease(id) }; }
            stop_helper(&mut child);
            lease = WakeLease::default();
        }
        // A longer automatic request must not survive cancellation merely
        // because a shorter explicit request was coalesced with it.
        lease.until = active.until();
        let now = Instant::now();
        request.retain(now, wake_on_connect(), true);
        if let Some(until) = request.until() {
            active.merge(request);
            lease.extend(until, now, declare_activity(&mut held));
        }
        if lease.fallback_due(now, child.is_some(), crate::monitors::all_displays_asleep) {
            let now = Instant::now();
            let mut allowed = active;
            allowed.retain(now, wake_on_connect(), true);
            let Some(left) = allowed.until().and_then(|at| at.checked_duration_since(now)) else { continue; };
            if left.is_zero() { continue; }
            let secs = left.as_secs() + u64::from(left.subsec_nanos() != 0);
            match Command::new("/usr/bin/caffeinate").args(["-u", "-t"]).arg(secs.to_string())
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
            {
                Ok(c) => child = Some(c),
                Err(e) => log!("power: could not start caffeinate: {e}"),
            }
        }
    }
}

#[test]
fn cf_string_null_never_becomes_an_owned_reference() {
    assert!(unsafe { CfString::from_create(std::ptr::null()) }.is_none());
    let value = cfstr("synthetic").expect("ordinary CFString");
    assert!(!value.ptr().is_null());
}

#[test]
fn helper_reap_is_bounded_and_keeps_polling_after_lease() {
    let t = Instant::now();
    let mut probes = 0;
    assert!(!reap_before(t, || { probes += 1; Ok(false) }).unwrap());
    assert_eq!(probes, 1);
    assert!(reap_before(t, || Ok(true)).unwrap());
    assert!(reap_before(t, || Err(std::io::Error::other("synthetic"))).is_err());
    assert_eq!(WakeLease::default().next(t, true), Some(t + Duration::from_millis(250)));
}

#[test]
fn automatic_and_explicit_wakes_have_independent_deadlines() {
    let t = Instant::now();
    let end = t + Duration::from_secs(10);
    let later = t + Duration::from_secs(20);
    let mut requests = WakeRequests::default();
    assert!(!requests.add(WakeKind::Automatic, later, false));
    assert!(requests.add(WakeKind::Explicit, end, false));
    assert!(requests.add(WakeKind::Explicit, t, false));
    requests.retain(t, false, true);
    assert_eq!(requests.until(), Some(end));
    let mut automatic = WakeRequests::default();
    assert!(automatic.add(WakeKind::Automatic, later, true));
    requests.merge(automatic);
    assert_eq!(requests.until(), Some(later));
    requests.retain(t, false, true);
    assert_eq!(requests.until(), Some(end));
    requests.retain(end, true, true);
    assert_eq!(requests.until(), None);
}

#[test]
fn explicit_wake_does_not_authorize_access_or_extend_automatic_hold() {
    let t = Instant::now();
    let mut requests = WakeRequests::default();
    let auto_end = t + Duration::from_secs(1);
    requests.add(WakeKind::Automatic, auto_end, true);
    requests.add(WakeKind::Explicit, t + Duration::from_secs(10), false);
    requests.retain(t, true, false);
    assert_eq!(requests.until(), Some(auto_end));
    requests.retain(t, false, false);
    assert_eq!(requests.until(), None);
}

#[test]
fn wake_lease_coalesces_holds_without_delaying_fallback() {
    let mut lease = WakeLease::default();
    let t = Instant::now();
    let ms = |n| t + Duration::from_millis(n);
    assert_eq!(lease.next(t, false), None);
    lease.extend(ms(10000), t, true);
    lease.extend(ms(11000), ms(1000), true);
    lease.extend(ms(2000), ms(1100), true);
    assert_eq!(lease.next(ms(1100), false), Some(ms(1200)));
    assert!(!lease.fallback_due(ms(1199), false, || unreachable!()));
    assert!(lease.fallback_due(ms(1200), false, || true));
    assert!(!lease.fallback_due(ms(1300), false, || unreachable!()));
    assert_eq!(lease.next(ms(1300), false), Some(ms(11000)));
    lease.extend(ms(13000), ms(3000), false);
    assert!(!lease.fallback_due(ms(3000), true, || unreachable!()));
    assert!(lease.fallback_due(ms(3000), false, || unreachable!()));
    lease.extend(ms(15000), ms(5000), true);
    assert!(!lease.fallback_due(ms(6200), false, || false));
    assert_eq!(lease.next(ms(14999), true), Some(ms(15000)));
}

/// Keeps the system and display awake while alive (a session is streaming).
pub struct DisplayAwakeGuard {
    ids: Vec<IOPMAssertionID>,
}

impl DisplayAwakeGuard {
    pub fn enter() -> Self {
        let mut ids = Vec::new();
        ids.extend(assert("PreventUserIdleDisplaySleep", "remote-control: someone is connected"));
        if STAY_AWAKE.load(Ordering::Relaxed) {
            ids.extend(assert("PreventUserIdleSystemSleep", "remote-control: someone is connected"));
        }
        DisplayAwakeGuard { ids }
    }
}

impl Drop for DisplayAwakeGuard {
    fn drop(&mut self) {
        for id in self.ids.drain(..) {
            unsafe { IOPMAssertionRelease(id) };
        }
    }
}
