//! macOS lock-screen auto-unlock executor and per-peer rate limiter.
//!
//! Pure-Rust keycode mapping (`ascii_to_mac_key`) and rate-limiting
//! (`UnlockLimiter`) are unit-tested independently; the CoreGraphics HID
//! event injection path runs on macOS desktop builds.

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
    UNLOCK_DISABLED, UNLOCK_INVALID, UNLOCK_NOT_LOCKED, UNLOCK_OK, UNLOCK_RATE_LIMITED,
    UNLOCK_STILL_LOCKED,
};

pub const MAX_PASSWORD_LEN: usize = 256;

const COOLDOWN_SECS: u64 = 30;
const LOCKOUT_THRESHOLD: u32 = 3;
const LOCKOUT_SECS: u64 = 300;

/// CoreGraphics modifier flag constants (`CGEventFlags`).
const FLAG_ALPHA_SHIFT: u64 = 0x0001_0000;
const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_COMMAND: u64 = 0x0010_0000;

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

/// Returns the explicit `CGEventFlags` mask for typing one password character.
/// Deliberately omits `kCGEventFlagMaskAlphaShift` (Caps Lock) and all other
/// inherited hardware modifiers so physical Caps Lock never inverts letter case.
fn key_event_flags(shift: bool) -> u64 {
    if shift { FLAG_SHIFT } else { 0 }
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

/// Maps printable ASCII (`0x20..=0x7E`) to a macOS US ANSI `CGKeyCode` and
/// whether Shift must be held. Rejects control characters and non-ASCII.
pub fn ascii_to_mac_key(ch: char) -> Result<(u16, bool), u8> {
    let pair = match ch {
        // Lowercase letters
        'a' => (0x00, false),
        's' => (0x01, false),
        'd' => (0x02, false),
        'f' => (0x03, false),
        'h' => (0x04, false),
        'g' => (0x05, false),
        'z' => (0x06, false),
        'x' => (0x07, false),
        'c' => (0x08, false),
        'v' => (0x09, false),
        'b' => (0x0B, false),
        'q' => (0x0C, false),
        'w' => (0x0D, false),
        'e' => (0x0E, false),
        'r' => (0x0F, false),
        'y' => (0x10, false),
        't' => (0x11, false),
        'o' => (0x1F, false),
        'u' => (0x20, false),
        'i' => (0x22, false),
        'p' => (0x23, false),
        'l' => (0x25, false),
        'j' => (0x26, false),
        'k' => (0x28, false),
        'n' => (0x2D, false),
        'm' => (0x2E, false),

        // Uppercase letters
        'A' => (0x00, true),
        'S' => (0x01, true),
        'D' => (0x02, true),
        'F' => (0x03, true),
        'H' => (0x04, true),
        'G' => (0x05, true),
        'Z' => (0x06, true),
        'X' => (0x07, true),
        'C' => (0x08, true),
        'V' => (0x09, true),
        'B' => (0x0B, true),
        'Q' => (0x0C, true),
        'W' => (0x0D, true),
        'E' => (0x0E, true),
        'R' => (0x0F, true),
        'Y' => (0x10, true),
        'T' => (0x11, true),
        'O' => (0x1F, true),
        'U' => (0x20, true),
        'I' => (0x22, true),
        'P' => (0x23, true),
        'L' => (0x25, true),
        'J' => (0x26, true),
        'K' => (0x28, true),
        'N' => (0x2D, true),
        'M' => (0x2E, true),

        // Digits and shifted symbols
        '1' => (0x12, false),
        '!' => (0x12, true),
        '2' => (0x13, false),
        '@' => (0x13, true),
        '3' => (0x14, false),
        '#' => (0x14, true),
        '4' => (0x15, false),
        '$' => (0x15, true),
        '5' => (0x17, false),
        '%' => (0x17, true),
        '6' => (0x16, false),
        '^' => (0x16, true),
        '7' => (0x1A, false),
        '&' => (0x1A, true),
        '8' => (0x1C, false),
        '*' => (0x1C, true),
        '9' => (0x19, false),
        '(' => (0x19, true),
        '0' => (0x1D, false),
        ')' => (0x1D, true),

        // Punctuation and shifted symbols
        '-' => (0x1B, false),
        '_' => (0x1B, true),
        '=' => (0x18, false),
        '+' => (0x18, true),
        '[' => (0x21, false),
        '{' => (0x21, true),
        ']' => (0x1E, false),
        '}' => (0x1E, true),
        '\\' => (0x2A, false),
        '|' => (0x2A, true),
        ';' => (0x29, false),
        ':' => (0x29, true),
        '\'' => (0x27, false),
        '"' => (0x27, true),
        ',' => (0x2B, false),
        '<' => (0x2B, true),
        '.' => (0x2F, false),
        '>' => (0x2F, true),
        '/' => (0x2C, false),
        '?' => (0x2C, true),
        '`' => (0x32, false),
        '~' => (0x32, true),

        // Space
        ' ' => (0x31, false),

        _ => return Err(UNLOCK_INVALID),
    };
    Ok(pair)
}

/// Validates that `password` is non-empty, within `MAX_PASSWORD_LEN` bytes,
/// and consists solely of mappable printable ASCII characters.
pub fn validate_password(password: &str) -> Result<(), u8> {
    if password.is_empty() || password.len() > MAX_PASSWORD_LEN {
        return Err(UNLOCK_INVALID);
    }
    for ch in password.chars() {
        ascii_to_mac_key(ch)?;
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
    if crate::desktop::lock_state() != crate::desktop::LockState::Locked {
        on_unlocked();
        return (true, UNLOCK_NOT_LOCKED);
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
    if crate::desktop::lock_state() != crate::desktop::LockState::Locked {
        on_unlocked();
        return (true, UNLOCK_NOT_LOCKED);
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

mod macos_hid {
    use super::{FLAG_COMMAND, ascii_to_mac_key, key_event_flags};
    use std::{ffi::c_void, time::Duration};

    type CGEventRef = *mut c_void;
    type CGEventSourceRef = *mut c_void;

    const K_CG_EVENT_SOURCE_STATE_HID: i32 = 1;
    const K_CG_HID_EVENT_TAP: u32 = 0;

    const KEY_A: u16 = 0x00;
    const KEY_RETURN: u16 = 0x24;
    const KEY_DELETE: u16 = 0x33;
    const KEY_ESCAPE: u16 = 0x35;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceCreate(state: i32) -> CGEventSourceRef;
        fn CGEventSourceSetLocalEventsSuppressionInterval(src: CGEventSourceRef, seconds: f64);
        fn CGEventSourceSetUserData(src: CGEventSourceRef, data: i64);
        fn CGEventCreateKeyboardEvent(src: CGEventSourceRef, key: u16, down: bool) -> CGEventRef;
        fn CGEventSetFlags(e: CGEventRef, flags: u64);
        fn CGEventPost(tap: u32, e: CGEventRef);
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(cf: *const c_void);
    }

    fn tap_key(src: CGEventSourceRef, keycode: u16, flags: u64) {
        for down in [true, false] {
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

    pub(super) fn type_unlock_sequence(password: &str) {
        let src = unsafe { CGEventSourceCreate(K_CG_EVENT_SOURCE_STATE_HID) };
        if !src.is_null() {
            unsafe {
                CGEventSourceSetLocalEventsSuppressionInterval(src, 0.0);
                CGEventSourceSetUserData(src, crate::privacy::INJECTED_MARK);
            }
        }

        // Focus password field.
        tap_key(src, KEY_ESCAPE, 0);
        std::thread::sleep(Duration::from_millis(150));

        // Clear any leftover input (Cmd+A then Delete).
        tap_key(src, KEY_A, FLAG_COMMAND);
        tap_key(src, KEY_DELETE, 0);
        std::thread::sleep(Duration::from_millis(80));

        // Type each validated ASCII character. `tap_key` calls `CGEventSetFlags(ev, flags)`
        // on every key-down and key-up event with only `FLAG_SHIFT` or `0` (explicitly
        // clearing `kCGEventFlagMaskAlphaShift` so physical Caps Lock never inverts case).
        for ch in password.chars() {
            if let Ok((keycode, shift)) = ascii_to_mac_key(ch) {
                let flags = key_event_flags(shift);
                tap_key(src, keycode, flags);
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        // Submit password.
        tap_key(src, KEY_RETURN, 0);

        if !src.is_null() {
            unsafe { CFRelease(src) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn all_95_printable_ascii_chars_map_uniquely() {
        let mut seen = HashSet::new();
        let mut count = 0usize;
        for byte in 0x20u8..=0x7Eu8 {
            let ch = byte as char;
            let mapped = ascii_to_mac_key(ch)
                .unwrap_or_else(|_| panic!("printable ASCII 0x{byte:02x} ({ch:?}) must map"));
            assert!(
                seen.insert(mapped),
                "duplicate (keycode, shift) {mapped:?} for 0x{byte:02x} ({ch:?})"
            );
            count += 1;
        }
        assert_eq!(count, 95);
        assert_eq!(seen.len(), 95);

        // Spot-check key symbols.
        assert_eq!(ascii_to_mac_key(' '), Ok((0x31, false)));
        assert_eq!(ascii_to_mac_key('a'), Ok((0x00, false)));
        assert_eq!(ascii_to_mac_key('A'), Ok((0x00, true)));
        assert_eq!(ascii_to_mac_key('~'), Ok((0x32, true)));
        assert_eq!(ascii_to_mac_key('!'), Ok((0x12, true)));
        assert_eq!(ascii_to_mac_key('?'), Ok((0x2C, true)));
        assert_eq!(ascii_to_mac_key('"'), Ok((0x27, true)));
        assert_eq!(ascii_to_mac_key('\\'), Ok((0x2A, false)));
        assert_eq!(ascii_to_mac_key('|'), Ok((0x2A, true)));
    }

    #[test]
    fn rejects_non_ascii_control_empty_and_overlong_passwords() {
        for bad in ['\0', '\n', '\r', '\t', '\x1F', '\x7F', '中', 'é', '😀'] {
            assert_eq!(ascii_to_mac_key(bad), Err(UNLOCK_INVALID));
        }
        assert_eq!(validate_password(""), Err(UNLOCK_INVALID));
        assert_eq!(validate_password("pass\nword"), Err(UNLOCK_INVALID));
        assert_eq!(validate_password("密码123"), Err(UNLOCK_INVALID));
        assert!(validate_password("P@ssw0rd! #~`").is_ok());
        assert!(validate_password(&"a".repeat(MAX_PASSWORD_LEN)).is_ok());
        assert_eq!(
            validate_password(&"a".repeat(MAX_PASSWORD_LEN + 1)),
            Err(UNLOCK_INVALID)
        );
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

    #[test]
    fn key_event_flags_never_inherit_caps_lock() {
        assert_eq!(key_event_flags(false), 0);
        assert_eq!(key_event_flags(true), FLAG_SHIFT);
        assert_eq!(key_event_flags(false) & FLAG_ALPHA_SHIFT, 0);
        assert_eq!(key_event_flags(true) & FLAG_ALPHA_SHIFT, 0);
    }
}