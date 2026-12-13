//! macOS: the Windows input-desktop and session tracking has no counterpart.
//! There is one desktop per logged-in user; the lock screen is detected so
//! the viewer can be told why the picture is black.

use std::time::Duration;

use anyhow::Result;

pub fn enable() {}

pub fn enabled() -> bool {
    false
}

pub fn follow() -> Result<Option<String>> {
    Ok(None)
}

#[allow(dead_code)]
pub fn follow_cached(_max_age: Duration) -> Result<Option<String>> {
    Ok(None)
}

/// The user's desktop is what the screen shows (not the lock screen).
pub fn user_desktop_shown() -> bool {
    !screen_locked()
}

/// The lock screen is up (Windows: so the session picks the main display).
pub fn lock_screen_shown() -> bool {
    screen_locked()
}

pub fn switched() -> bool {
    false
}

#[allow(dead_code)]
pub fn in_rdp_session() -> bool {
    false
}

pub fn session_is_active_rdp(_session_id: u32) -> bool {
    false
}

pub fn session_username(_session_id: u32) -> Option<String> {
    std::env::var("USER").ok()
}

pub fn active_rdp_session() -> bool {
    false
}

#[allow(dead_code)]
pub fn allow_rdp_pipe_session(
    _client_session: u32,
    _my_session: u32,
    _client_is_active_rdp: bool,
    _client_is_admin: bool,
    _my_user: Option<&str>,
    _client_user: Option<&str>,
) -> bool {
    true
}

/// `HINT_LOCKED` while the Mac shows its lock screen.
pub fn secure_screen_hint() -> u8 {
    if !crate::macsys::can_capture_screen() {
        crate::proto::HINT_MAC_PERMISSION
    } else if screen_locked() {
        crate::proto::HINT_LOCKED
    } else {
        crate::proto::HINT_NONE
    }
}

/// The session dictionary's `CGSSessionScreenIsLocked` key.
pub fn screen_locked() -> bool {
    session_state().1
}

/// (On the console, locked) from one Quartz snapshot. No dictionary is not a GUI session.
pub(crate) fn session_state() -> (bool, bool) {
    use std::ffi::c_void;
    type CFDictionaryRef = *const c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGSessionCopyCurrentDictionary() -> CFDictionaryRef;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFDictionaryGetValue(d: CFDictionaryRef, key: *const c_void) -> *const c_void;
        fn CFRelease(cf: *const c_void);
        fn CFBooleanGetValue(b: *const c_void) -> bool;
        fn CFGetTypeID(cf: *const c_void) -> usize;
        fn CFBooleanGetTypeID() -> usize;
    }
    unsafe {
        let d = CGSessionCopyCurrentDictionary();
        if d.is_null() {
            return (false, false);
        }
        let flag = |name| {
            let key = crate::macsys::cf_string(name);
            if key.is_null() { return false; }
            let v = CFDictionaryGetValue(d, key);
            CFRelease(key);
            !v.is_null() && CFGetTypeID(v) == CFBooleanGetTypeID() && CFBooleanGetValue(v)
        };
        // CGSession.h defines kCGSessionOnConsoleKey with the extra S in the CFString.
        let state = (flag("kCGSSessionOnConsoleKey"), flag("CGSSessionScreenIsLocked"));
        CFRelease(d);
        state
    }
}
