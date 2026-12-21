//! macOS sleep and wake via IOKit system power notifications, and log-out,
//! restart and power-off via AppKit's workspace notification.

use std::{
    ffi::c_void,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use super::notify_resume;
use crate::log;

type IoConnect = u32;
type IoNotificationPortRef = *mut c_void;
type IoServiceInterestCallback = extern "C" fn(refcon: *mut c_void, service: u32, msg_type: u32, arg: *mut c_void);

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IORegisterForSystemPower(
        refcon: *mut c_void,
        port: *mut IoNotificationPortRef,
        callback: IoServiceInterestCallback,
        notifier: *mut u32,
    ) -> IoConnect;
    fn IONotificationPortGetRunLoopSource(port: IoNotificationPortRef) -> *mut c_void;
    fn IOAllowPowerChange(kernel_port: IoConnect, notification_id: isize) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRunLoopGetCurrent() -> *mut c_void;
    fn CFRunLoopAddSource(rl: *mut c_void, source: *mut c_void, mode: *const c_void);
    fn CFRunLoopRun();
    static kCFRunLoopDefaultMode: *const c_void;
}

const K_IO_MESSAGE_CAN_SYSTEM_SLEEP: u32 = 0xe000_0270;
const K_IO_MESSAGE_SYSTEM_WILL_SLEEP: u32 = 0xe000_0280;
const K_IO_MESSAGE_SYSTEM_HAS_POWERED_ON: u32 = 0xe000_0300;

static ROOT_PORT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

extern "C" fn on_power(_refcon: *mut c_void, _service: u32, msg_type: u32, arg: *mut c_void) {
    match msg_type {
        K_IO_MESSAGE_CAN_SYSTEM_SLEEP | K_IO_MESSAGE_SYSTEM_WILL_SLEEP => unsafe {
            IOAllowPowerChange(ROOT_PORT.load(std::sync::atomic::Ordering::Relaxed), arg as isize);
        },
        K_IO_MESSAGE_SYSTEM_HAS_POWERED_ON => {
            log!("the Mac woke from sleep: refreshing network");
            notify_resume();
        }
        _ => {}
    }
}

pub(super) fn ensure_power_watch() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let _ = std::thread::Builder::new().name("power-watch".into()).spawn(|| unsafe {
            let mut port: IoNotificationPortRef = std::ptr::null_mut();
            let mut notifier = 0u32;
            let root = IORegisterForSystemPower(std::ptr::null_mut(), &mut port, on_power, &mut notifier);
            if root == 0 || port.is_null() {
                log!("sleep and wake notifications are not available");
                return;
            }
            ROOT_PORT.store(root, std::sync::atomic::Ordering::Relaxed);
            CFRunLoopAddSource(CFRunLoopGetCurrent(), IONotificationPortGetRunLoopSource(port), kCFRunLoopDefaultMode);
            CFRunLoopRun();
        });
    });
}

/// How long an `NSWorkspaceWillPowerOffNotification` remains valid for
/// classifying a subsequent SIGTERM as an OS logout/restart/power-off.
/// 90 s covers launchd's SIGTERM delivery during a normal macOS logout/shutdown
/// while expiring if the user cancels logout (e.g. an app vetoes termination).
const SHUTDOWN_NOTICE_WINDOW: Duration = Duration::from_secs(90);

/// Timestamp of the last `NSWorkspaceWillPowerOffNotification`. Recording only
/// the timestamp (without requesting goodbye) ensures a cancelled logout never
/// drops the privacy cover unlocked.
static SHUTDOWN_NOTIFIED_AT: Mutex<Option<Instant>> = Mutex::new(None);

fn is_shutdown_notice_fresh(notified_at: Option<Instant>, now: Instant) -> bool {
    notified_at.is_some_and(|at| now.saturating_duration_since(at) <= SHUTDOWN_NOTICE_WINDOW)
}

/// Whether the OS recently announced that the session or the Mac is going down.
/// Only within `SHUTDOWN_NOTICE_WINDOW` is a SIGTERM treated as an OS shutdown:
/// `kill`, `launchctl bootout` and Activity Monitor send SIGTERM too, and those
/// must lock the screen.
pub(super) fn os_shutdown_notified() -> bool {
    is_shutdown_notice_fresh(*SHUTDOWN_NOTIFIED_AT.lock().unwrap(), Instant::now())
}

fn on_will_power_off() {
    *SHUTDOWN_NOTIFIED_AT.lock().unwrap() = Some(Instant::now());
    log!("macOS announced log-out, restart or power-off; awaiting termination signal");
}

/// Watches for `NSWorkspaceWillPowerOffNotification` (log-out, restart and
/// power-off). IOKit's `kIOMessageSystemWillPowerOff` and `WillRestart` never
/// reach user space. AppKit posts the notification on the main thread, which
/// the lobby and `remote-control host` keep running; the observer only records
/// the timestamp so a cancelled logout never drops the privacy cover early.
/// A terminal host without an `NSApplication` event loop may miss this notification,
/// in which case it conservatively treats `SIGTERM` as a screen lock.
pub(super) fn ensure_shutdown_watch() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        objc2::rc::autoreleasepool(|_| {
            use objc2_app_kit::{NSWorkspace, NSWorkspaceWillPowerOffNotification};
            use objc2_foundation::NSNotification;

            let block = block2::RcBlock::new(|_n: std::ptr::NonNull<NSNotification>| on_will_power_off());
            let center = NSWorkspace::sharedWorkspace().notificationCenter();
            // SAFETY: no object filter and no queue (the block runs on the
            // posting thread); the block captures nothing and is Send.
            let token = unsafe {
                center.addObserverForName_object_queue_usingBlock(
                    Some(NSWorkspaceWillPowerOffNotification),
                    None,
                    None,
                    &block,
                )
            };
            // The observer lives as long as the process.
            std::mem::forget(token);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shutdown_notice_is_fresh_only_within_bounded_window() {
        let now = Instant::now();
        assert!(!is_shutdown_notice_fresh(None, now));
        assert!(is_shutdown_notice_fresh(Some(now), now));
        assert!(is_shutdown_notice_fresh(Some(now), now + SHUTDOWN_NOTICE_WINDOW));
        assert!(!is_shutdown_notice_fresh(Some(now), now + SHUTDOWN_NOTICE_WINDOW + Duration::from_secs(1)));
    }

    #[test]
    fn registering_the_shutdown_watch_neither_marks_nor_requests_a_shutdown() {
        ensure_shutdown_watch();
        ensure_shutdown_watch();
        assert!(!os_shutdown_notified());
        assert!(!super::super::requested());
    }
}
