//! macOS lock-screen auto-unlock executor and per-peer rate limiter.
//!
//! Pure-Rust password validation (`validate_password`) and rate-limiting
//! (`UnlockLimiter`) are unit-tested independently; the CoreGraphics HID
//! Unicode event injection path runs on macOS desktop builds.

use std::{
    collections::HashMap,
    ptr,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering, compiler_fence},
    },
    time::{Duration, Instant},
};

use rc_proto::proto::{
    UNLOCK_CURTAIN_TIMEOUT, UNLOCK_DISABLED, UNLOCK_INVALID, UNLOCK_NOT_LOCKED, UNLOCK_OK, UNLOCK_RATE_LIMITED,
    UNLOCK_STILL_LOCKED,
};

pub const MAX_PASSWORD_LEN: usize = 256;

const COOLDOWN_SECS: u64 = 30;
const LOCKOUT_THRESHOLD: u32 = 3;
const LOCKOUT_SECS: u64 = 300;

/// Volatile-wiping wrapper so plaintext passwords are zeroed on drop even on early return.
struct WipeString(String);

impl Drop for WipeString {
    fn drop(&mut self) {
        unsafe {
            for b in self.0.as_bytes_mut() {
                ptr::write_volatile(b, 0);
            }
        }
        compiler_fence(Ordering::SeqCst);
        self.0.clear();
    }
}

/// Process-wide guard preventing concurrent unlock attempts across multiple
/// connections or rapid reconnects from interleaving keystrokes.
static UNLOCK_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

struct InFlightGuard;

impl InFlightGuard {
    fn try_acquire() -> Option<Self> {
        UNLOCK_IN_FLIGHT
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .ok()
            .map(|_| Self)
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        UNLOCK_IN_FLIGHT.store(false, Ordering::Release);
    }
}

/// Validates that `password` is a non-empty UTF-8 string within `MAX_PASSWORD_LEN`
/// bytes and contains no Unicode control characters.
pub fn validate_password(password: &str) -> Result<(), u8> {
    if password.is_empty() || password.len() > MAX_PASSWORD_LEN || password.chars().any(char::is_control) {
        return Err(UNLOCK_INVALID);
    }
    Ok(())
}

#[derive(Default)]
struct PeerLimit {
    failures: u32,
    blocked_until: Option<Instant>,
}

/// In-memory per-peer unlock rate limiter:
/// - At most 1 automatic attempt per lock cycle (cleared when screen unlocks).
/// - Any failure enforces a 30-second cooldown for that peer.
/// - 3 consecutive failures enforce a 300-second (5-minute) lockout for that peer.
/// - A successful unlock clears the peer's failure count, cooldown, and lock-cycle auto flag.
#[derive(Default)]
pub struct UnlockLimiter {
    auto_attempted_while_locked: bool,
    peers: HashMap<String, PeerLimit>,
}

impl UnlockLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn check(&self, peer_id: &str, auto: bool) -> Result<(), u16> {
        self.check_at(peer_id, auto, Instant::now())
    }

    pub fn mark_auto_attempted(&mut self) {
        self.auto_attempted_while_locked = true;
    }

    pub fn on_unlocked(&mut self) {
        self.auto_attempted_while_locked = false;
    }

    pub fn record_failure(&mut self, peer_id: &str) {
        self.record_failure_at(peer_id, Instant::now());
    }

    pub fn record_success(&mut self, peer_id: &str) {
        self.auto_attempted_while_locked = false;
        self.peers.remove(peer_id);
    }

    fn check_at(&self, peer_id: &str, auto: bool, now: Instant) -> Result<(), u16> {
        if auto && self.auto_attempted_while_locked {
            return Err(1);
        }
        let Some(entry) = self.peers.get(peer_id) else {
            return Ok(());
        };
        let Some(until) = entry.blocked_until else {
            return Ok(());
        };
        if now >= until {
            return Ok(());
        }
        let rem = until.saturating_duration_since(now);
        let secs = rem.as_secs() + u64::from(rem.subsec_nanos() > 0);
        Err(secs.clamp(1, u16::MAX as u64) as u16)
    }

    fn record_failure_at(&mut self, peer_id: &str, now: Instant) {
        let entry = self.peers.entry(peer_id.to_string()).or_default();
        entry.failures = entry.failures.saturating_add(1);
        let wait = if entry.failures >= LOCKOUT_THRESHOLD {
            Duration::from_secs(LOCKOUT_SECS)
        } else {
            Duration::from_secs(COOLDOWN_SECS)
        };
        entry.blocked_until = Some(now + wait);
    }
}

fn global_limiter() -> &'static Mutex<UnlockLimiter> {
    static LIMITER: OnceLock<Mutex<UnlockLimiter>> = OnceLock::new();
    LIMITER.get_or_init(|| Mutex::new(UnlockLimiter::new()))
}

/// Resets the per-lock-cycle automatic unlock guard once the Mac is unlocked.
pub fn on_unlocked() {
    global_limiter().lock().unwrap().on_unlocked();
}

fn pre_unlock_result(state: crate::desktop::LockState) -> Option<(bool, u8)> {
    use crate::desktop::LockState;
    match state {
        LockState::Locked => None,
        LockState::Unlocked => {
            on_unlocked();
            Some((true, UNLOCK_NOT_LOCKED))
        }
        LockState::Unknown => Some((false, UNLOCK_CURTAIN_TIMEOUT)),
    }
}

/// Attempts to unlock the macOS lock screen on behalf of `peer_id`.
/// Returns `(ok, reason)` matching `Msg::UnlockResult { ok, reason }`.
/// Plaintext secrets are wiped from memory immediately after typing and never logged.
pub fn try_unlock(peer_id: &str, secret: String, auto: bool, allowed: bool) -> (bool, u8) {
    let secret = WipeString(secret);
    if !allowed {
        return (false, UNLOCK_DISABLED);
    }
    if validate_password(&secret.0).is_err() {
        return (false, UNLOCK_INVALID);
    }
    let Some(_in_flight) = InFlightGuard::try_acquire() else {
        return (false, UNLOCK_RATE_LIMITED);
    };
    if let Some(result) = pre_unlock_result(crate::desktop::lock_state()) {
        return result;
    }
    if !crate::macsys::can_post_events() {
        crate::log!("remote unlock: Accessibility permission not granted; cannot inject password");
        return (false, UNLOCK_DISABLED);
    }
    {
        let mut limiter = global_limiter().lock().unwrap();
        if limiter.check(peer_id, auto).is_err() {
            return (false, UNLOCK_RATE_LIMITED);
        }
        if auto {
            limiter.mark_auto_attempted();
        }
    }

    // Explicitly wake display (bypassing WAKE_ON_CONNECT) and wait up to 3s to light up, plus 350ms to settle.
    crate::power::wake_display_now(Duration::from_secs(10));
    let wake_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < wake_deadline {
        let asleep = unsafe { crate::macsys::CGDisplayIsAsleep(crate::macsys::CGMainDisplayID()) };
        if asleep == 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_millis(350));

    // Re-check lock state in case waking already revealed an unlocked session.
    if let Some(result) = pre_unlock_result(crate::desktop::lock_state()) {
        return result;
    }

    macos_hid::type_unlock_sequence(&secret.0);
    // Explicitly drop and volatile-wipe the password immediately after typing.
    drop(secret);

    // Poll lock state every 150ms for up to 3.5s.
    let poll_deadline = Instant::now() + Duration::from_millis(3500);
    while Instant::now() < poll_deadline {
        std::thread::sleep(Duration::from_millis(150));
        if crate::desktop::lock_state() == crate::desktop::LockState::Unlocked {
            global_limiter().lock().unwrap().record_success(peer_id);
            crate::log!("remote unlock succeeded (auto={auto})");
            return (true, UNLOCK_OK);
        }
    }

    global_limiter().lock().unwrap().record_failure(peer_id);
    crate::log!("remote unlock: session still locked after attempt (auto={auto})");
    (false, UNLOCK_STILL_LOCKED)
}

/// Wakes a sleeping display and sends a harmless Shift tap to dismiss a passwordless
/// screensaver (or screensaver within lock grace period). Returns `true` if the session
/// transitions to `LockState::Unlocked` within ~500ms; real password locks stay `Locked`.
pub fn dismiss_passwordless_screensaver() -> bool {
    if crate::desktop::lock_state() != crate::desktop::LockState::Locked
        || !crate::macsys::can_post_events()
    {
        return false;
    }
    crate::power::wake_display_now(Duration::from_secs(5));
    macos_hid::tap_shift();
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
        if crate::desktop::lock_state() == crate::desktop::LockState::Unlocked {
            return true;
        }
    }
    false
}

mod macos_hid {
    use std::{
        ffi::c_void,
        ptr,
        sync::atomic::{Ordering, compiler_fence},
        time::Duration,
    };

    type CGEventRef = *mut c_void;
    type CGEventSourceRef = *mut c_void;

    const K_CG_EVENT_SOURCE_STATE_HID: i32 = 1;
    const K_CG_HID_EVENT_TAP: u32 = 0;

    const KEY_RETURN: u16 = 0x24;
    const KEY_DELETE: u16 = 0x33;
    const KEY_SHIFT: u16 = 0x38;

    /// `kCGEventFlagMaskShift | NX_DEVICELSHIFTKEYMASK` for a real Shift FlagsChanged transition.
    const FLAG_SHIFT_LEFT: u64 = 0x0002_0000 | 0x0002;
    const CLEAR_DELETE_TAPS: usize = 64;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceCreate(state: i32) -> CGEventSourceRef;
        fn CGEventSourceSetLocalEventsSuppressionInterval(src: CGEventSourceRef, seconds: f64);
        fn CGEventSourceSetUserData(src: CGEventSourceRef, data: i64);
        fn CGEventCreateKeyboardEvent(src: CGEventSourceRef, key: u16, down: bool) -> CGEventRef;
        fn CGEventKeyboardSetUnicodeString(e: CGEventRef, len: usize, s: *const u16);
        fn CGEventSetFlags(e: CGEventRef, flags: u64);
        fn CGEventPost(tap: u32, e: CGEventRef);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    struct SourceGuard(CGEventSourceRef);

    impl Drop for SourceGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn is_screen_locked() -> bool {
        crate::desktop::lock_state() == crate::desktop::LockState::Locked
    }

    fn tap_key(src: CGEventSourceRef, keycode: u16) {
        for down in [true, false] {
            unsafe {
                let e = CGEventCreateKeyboardEvent(src, keycode, down);
                if !e.is_null() {
                    CGEventSetFlags(e, 0);
                    CGEventPost(K_CG_HID_EVENT_TAP, e);
                    CFRelease(e);
                }
            }
        }
    }

    fn tap_modifier(src: CGEventSourceRef, keycode: u16, down_flags: u64) {
        for (down, flags) in [(true, down_flags), (false, 0)] {
            unsafe {
                let e = CGEventCreateKeyboardEvent(src, keycode, down);
                if !e.is_null() {
                    CGEventSetFlags(e, flags);
                    CGEventPost(K_CG_HID_EVENT_TAP, e);
                    CFRelease(e);
                }
            }
        }
    }

    fn new_source() -> SourceGuard {
        let src = SourceGuard(unsafe { CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_HID) });
        if !src.0.is_null() {
            unsafe {
                CGEventSourceSetLocalEventsSuppressionInterval(src.0, 0.0);
                CGEventSourceSetUserData(src.0, crate::privacy::INJECTED_MARK);
            }
        }
        src
    }

    pub(super) fn tap_shift() {
        let src = new_source();
        tap_modifier(src.0, KEY_SHIFT, FLAG_SHIFT_LEFT);
    }

    pub(super) fn type_unlock_sequence(password: &str) {
        let src = new_source();

        // Wake screensaver or focus password field with a real Shift FlagsChanged transition.
        // Avoid Escape: it can re-sleep the display on an empty password field.
        tap_modifier(src.0, KEY_SHIFT, FLAG_SHIFT_LEFT);
        std::thread::sleep(Duration::from_millis(150));

        // If the host was only in a passwordless screensaver, the wake key already
        // dismissed it. Never send Delete into an unlocked desktop.
        if !is_screen_locked() {
            return;
        }

        // Clear any leftover input with layout-independent plain Delete taps
        // (avoids Cmd+A's ANSI 0x00 -> Cmd+Q on AZERTY and avoids modifier leakage).
        for _ in 0..CLEAR_DELETE_TAPS {
            if !is_screen_locked() {
                return;
            }
            tap_key(src.0, KEY_DELETE);
        }
        std::thread::sleep(Duration::from_millis(80));

        // Type each validated Unicode scalar via CoreGraphics Unicode injection.
        // Flags are explicitly zeroed so physical Caps Lock never alters input.
        for ch in password.chars() {
            if !is_screen_locked() {
                return;
            }
            let mut utf16 = [0u16; 2];
            let encoded = ch.encode_utf16(&mut utf16);
            for down in [true, false] {
                unsafe {
                    let e = CGEventCreateKeyboardEvent(src.0, 0, down);
                    if !e.is_null() {
                        CGEventSetFlags(e, 0);
                        CGEventKeyboardSetUnicodeString(e, encoded.len(), encoded.as_ptr());
                        CGEventPost(K_CG_HID_EVENT_TAP, e);
                        CFRelease(e);
                    }
                }
            }
            for u in &mut utf16 {
                unsafe { ptr::write_volatile(u, 0) };
            }
            compiler_fence(Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(20));
        }

        if !is_screen_locked() {
            return;
        }
        // Submit password.
        tap_key(src.0, KEY_RETURN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_confirmed_unlocked_state_reports_not_locked() {
        use crate::desktop::LockState::*;
        assert_eq!(pre_unlock_result(Locked), None);
        assert_eq!(pre_unlock_result(Unlocked), Some((true, UNLOCK_NOT_LOCKED)));
        assert_eq!(pre_unlock_result(Unknown), Some((false, UNLOCK_CURTAIN_TIMEOUT)));
    }

    #[test]
    fn validates_unicode_passwords_and_rejects_controls_empty_and_overlong() {
        // ASCII, accented Latin, CJK, and emoji (surrogate pair in UTF-16).
        assert!(validate_password("P@ssw0rd! #~`").is_ok());
        assert!(validate_password("café über").is_ok());
        assert!(validate_password("é").is_ok());
        assert!(validate_password("ü").is_ok());
        assert!(validate_password("密码123").is_ok());
        assert!(validate_password("😀").is_ok());
        assert!(validate_password("pass😀word").is_ok());

        // Byte-length boundary (MAX_PASSWORD_LEN = 256 UTF-8 bytes).
        assert!(validate_password(&"a".repeat(MAX_PASSWORD_LEN)).is_ok());
        assert_eq!(
            validate_password(&"a".repeat(MAX_PASSWORD_LEN + 1)),
            Err(UNLOCK_INVALID)
        );
        assert!(validate_password(&"密".repeat(85)).is_ok()); // 255 bytes
        assert_eq!(validate_password(&"密".repeat(86)), Err(UNLOCK_INVALID)); // 258 bytes

        // Empty and control characters (ASCII C0/DEL and Unicode C1).
        assert_eq!(validate_password(""), Err(UNLOCK_INVALID));
        for bad in ["\0", "\n", "\r", "\t", "\x1F", "\x7F", "pass\nword", "a\u{0085}b"] {
            assert_eq!(validate_password(bad), Err(UNLOCK_INVALID), "must reject {bad:?}");
        }
    }

    #[test]
    fn limiter_enforces_cooldown_lockout_auto_cycle_and_resets_on_success() {
        let mut limiter = UnlockLimiter::new();
        let t0 = Instant::now();

        assert_eq!(limiter.check_at("peer-1", true, t0), Ok(()));

        // Auto attempt is allowed at most once per lock cycle, while manual remains governed by cooldown.
        limiter.mark_auto_attempted();
        assert!(limiter.check_at("peer-1", true, t0).is_err());
        assert_eq!(limiter.check_at("peer-1", false, t0), Ok(()));
        limiter.on_unlocked();
        assert_eq!(limiter.check_at("peer-1", true, t0), Ok(()));

        // 1st failure -> 30s cooldown.
        limiter.record_failure_at("peer-1", t0);
        assert_eq!(limiter.check_at("peer-1", false, t0), Err(30));
        assert_eq!(limiter.check_at("peer-1", false, t0 + Duration::from_secs(15)), Err(15));
        assert_eq!(limiter.check_at("peer-1", false, t0 + Duration::from_secs(30)), Ok(()));
        // Other peers are unaffected.
        assert_eq!(limiter.check_at("peer-2", false, t0), Ok(()));

        // 2nd failure -> still 30s cooldown.
        let t1 = t0 + Duration::from_secs(31);
        limiter.record_failure_at("peer-1", t1);
        assert_eq!(limiter.check_at("peer-1", false, t1), Err(30));
        assert_eq!(limiter.check_at("peer-1", false, t1 + Duration::from_secs(30)), Ok(()));

        // 3rd consecutive failure -> 300s (5 min) lockout.
        let t2 = t1 + Duration::from_secs(31);
        limiter.record_failure_at("peer-1", t2);
        assert_eq!(limiter.check_at("peer-1", false, t2), Err(300));
        assert_eq!(limiter.check_at("peer-1", false, t2 + Duration::from_secs(299)), Err(1));
        assert_eq!(limiter.check_at("peer-1", false, t2 + Duration::from_secs(300)), Ok(()));

        // Success resets count, cooldown, and auto-attempt flag.
        limiter.mark_auto_attempted();
        limiter.record_success("peer-1");
        assert_eq!(limiter.check_at("peer-1", true, t2), Ok(()));

        // Next failure after reset is back to 30s (not 300s).
        limiter.record_failure_at("peer-1", t2);
        assert_eq!(limiter.check_at("peer-1", false, t2), Err(30));
    }

    #[test]
    fn in_flight_guard_rejects_concurrent_attempts_and_releases_on_drop() {
        let first = InFlightGuard::try_acquire();
        assert!(first.is_some(), "first acquire should succeed");
        assert!(
            InFlightGuard::try_acquire().is_none(),
            "concurrent acquire must be rejected while in-flight"
        );
        drop(first);
        let second = InFlightGuard::try_acquire();
        assert!(second.is_some(), "acquire after drop should succeed");
    }
}