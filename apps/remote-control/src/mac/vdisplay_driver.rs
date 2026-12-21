//! macOS built-in virtual display backend powered by CoreGraphics'
//! `CGVirtualDisplay` Objective-C API (macOS 11+).
//!
//! No external kernel extension or driver installation is required: the
//! classes are resolved dynamically at runtime via `AnyClass::get`, and each
//! virtual display lives as long as its retained `CGVirtualDisplay` instance
//! is held. Dropping `VirtualDisplayHandle` releases the Objective-C object
//! and destroys the virtual display cleanly.

#![allow(dead_code)]

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, bail};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{
    msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyClass, AnyObject},
    sel,
};
use objc2_core_foundation::{CGPoint, CGSize};
use objc2_foundation::{NSArray, NSString};

use crate::{
    log,
    macsys::{self, CGDirectDisplayID},
};

/// Distinct vendor/product IDs so our virtual displays are recognizable.
pub(crate) const RC_VIRTUAL_VENDOR_ID: u32 = 0x5243; // "RC"
pub(crate) const RC_VIRTUAL_PRODUCT_ID: u32 = 0x5644; // "VD"

const ATTACH_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(25);

// Ensure CoreGraphics is linked so the runtime classes are always loaded.
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {}

struct VirtualDisplayClasses {
    display: &'static AnyClass,
    descriptor: &'static AnyClass,
    settings: &'static AnyClass,
    mode: &'static AnyClass,
}

fn lookup_classes() -> Option<VirtualDisplayClasses> {
    Some(VirtualDisplayClasses {
        display: AnyClass::get(c"CGVirtualDisplay")?,
        descriptor: AnyClass::get(c"CGVirtualDisplayDescriptor")?,
        settings: AnyClass::get(c"CGVirtualDisplaySettings")?,
        mode: AnyClass::get(c"CGVirtualDisplayMode")?,
    })
}

pub fn is_elevated() -> bool {
    unsafe { libc::geteuid() == 0 }
}

/// Built-in macOS CoreGraphics virtual displays require no driver install;
/// returns `true` only when the full API and the display session are available.
pub fn driver_installed() -> bool {
    probe_builtin() == BuiltinCapability::Ready
}

/// Read-only local capability. Absence of the private API is not an installer error.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BuiltinCapability {
    Ready,
    Unsupported,
    Unavailable,
}

impl BuiltinCapability {
    pub(crate) fn lobby_status(self) -> &'static str {
        match self {
            Self::Ready => "installed", // existing ready token
            Self::Unsupported => "unsupported",
            Self::Unavailable => "unavailable",
        }
    }
}

// Only return the checked classes. Creation cannot continue with a partial API.
fn classify_builtin<T>(
    classes: Option<T>,
    supports: impl FnOnce(&T) -> bool,
    session_available: impl FnOnce() -> bool,
) -> Result<T, BuiltinCapability> {
    let classes = classes.filter(supports).ok_or(BuiltinCapability::Unsupported)?;
    if !session_available() {
        return Err(BuiltinCapability::Unavailable);
    }
    Ok(classes)
}

fn supports_required_selectors(api: &VirtualDisplayClasses) -> bool {
    let supports = |class: &AnyClass, selectors: &[objc2::runtime::Sel]| {
        selectors.iter().all(|&s| class.instance_method(s).is_some())
    };
    [api.display, api.descriptor, api.settings, api.mode].iter()
        .all(|class| class.class_method(sel!(alloc)).is_some())
        && supports(api.descriptor, &[
            sel!(init), sel!(setName:), sel!(setMaxPixelsWide:), sel!(setMaxPixelsHigh:),
            sel!(setSizeInMillimeters:), sel!(setVendorID:), sel!(setProductID:),
            sel!(setSerialNum:), sel!(setRedPrimary:), sel!(setGreenPrimary:),
            sel!(setBluePrimary:), sel!(setWhitePoint:), sel!(setQueue:),
            sel!(setTerminationHandler:),
        ])
        && supports(api.display, &[sel!(initWithDescriptor:), sel!(applySettings:), sel!(displayID)])
        && supports(api.mode, &[sel!(initWithWidth:height:refreshRate:)])
        && supports(api.settings, &[sel!(init), sel!(setHiDPI:), sel!(setModes:)])
}

fn ready_classes() -> Result<VirtualDisplayClasses, BuiltinCapability> {
    // Read-only, including on a headless Mac (a successful empty list is valid).
    classify_builtin(lookup_classes(), supports_required_selectors, || macsys::try_active_displays().is_ok())
}

pub(crate) fn probe_builtin() -> BuiltinCapability {
    ready_classes().map_or_else(|reason| reason, |_| BuiltinCapability::Ready)
}

pub fn check_install_supported() -> Result<()> {
    bail!("{}", crate::i18n::tr(
        "macOS 使用内置虚拟屏，没有可安装的驱动",
        "macOS uses built-in virtual displays; there is no driver to install",
    ))
}

pub fn selected_variant_label() -> Result<&'static str> {
    Ok("macOS CoreGraphics (CGVirtualDisplay)")
}

/// Compatibility for older callers. Never install anything or change probe state.
pub fn install_driver() -> Result<()> {
    if probe_builtin() == BuiltinCapability::Ready {
        return Ok(());
    }
    check_install_supported()
}

#[cfg(test)]
#[test]
fn builtin_vdisplay_probe_distinguishes_absent_api_from_failed_session_query() {
    use BuiltinCapability::*;
    let complete = |selectors: &[bool; 2]| selectors.iter().all(|&present| present);
    assert_eq!(classify_builtin(None, complete, || panic!("unneeded query")), Err(Unsupported));
    assert_eq!(classify_builtin(Some([true, false]), complete, || panic!("unneeded query")), Err(Unsupported));
    assert_eq!(classify_builtin(Some([true; 2]), complete, || false), Err(Unavailable));
    assert_eq!(classify_builtin(Some([true; 2]), complete, || true), Ok([true; 2]));
    assert_eq!([Ready, Unsupported, Unavailable].map(BuiltinCapability::lobby_status),
               ["installed", "unsupported", "unavailable"]);
}

#[cfg(test)]
#[test]
fn builtin_vdisplay_driver_rejects_present_class_without_mode_initializer() {
    // A real Objective-C class with no display-mode initializer; never allocate an object.
    let base = AnyClass::get(c"NSObject").unwrap();
    let mut api = lookup_classes().unwrap_or(VirtualDisplayClasses {
        display: base, descriptor: base, settings: base, mode: base,
    });
    api.mode = base;
    let result = classify_builtin(Some(api), supports_required_selectors, || panic!("unneeded query"));
    assert!(matches!(result, Err(BuiltinCapability::Unsupported)));
}

pub fn uninstall_driver() -> Result<()> {
    bail!(
        "{}",
        crate::i18n::tr(
            "macOS 使用系统内置虚拟屏，无需也不支持卸载",
            "macOS uses built-in system virtual displays and cannot be uninstalled",
        )
    )
}

/// Retained handle to a live `CGVirtualDisplay`.
///
/// Releasing the Objective-C object on `Drop` immediately tears down the
/// virtual display in WindowServer / CoreGraphics.
pub(crate) struct VirtualDisplayHandle {
    /// Retained `CGVirtualDisplay *` (+1 refcount owned by this handle).
    raw_display: *mut AnyObject,
    _queue: DispatchRetained<DispatchQueue>,
    display_id: CGDirectDisplayID,
    terminated: Arc<AtomicBool>,
}

// `CGVirtualDisplay` is reference-counted by the Objective-C runtime and safe
// to move across threads and release on any thread.
unsafe impl Send for VirtualDisplayHandle {}
unsafe impl Sync for VirtualDisplayHandle {}

impl VirtualDisplayHandle {
    pub(crate) fn display_id(&self) -> CGDirectDisplayID {
        self.display_id
    }

    pub(crate) fn is_terminated(&self) -> bool {
        self.terminated.load(Ordering::Acquire)
    }

    /// Updates HiDPI / point-resolution settings in-place via `applySettings:`
    /// without tearing down or recreating the virtual display.
    pub(crate) fn apply_dpi(&self, w: u16, h: u16, hz: u16, dpi_percent: u16) -> Result<()> {
        if self.raw_display.is_null() || self.is_terminated() {
            bail!("virtual display {} is no longer active", self.display_id);
        }
        if dpi_percent >= 150 && !supports_hidpi(w, h) {
            bail!(
                "{}",
                crate::i18n::tr(
                    "此虚拟屏分辨率不支持 HiDPI 缩放",
                    "Virtual display resolution does not support HiDPI scaling",
                )
            );
        }
        let classes = lookup_classes()
            .filter(supports_required_selectors)
            .ok_or_else(|| anyhow!("CGVirtualDisplay classes unavailable"))?;
        autoreleasepool(|_| unsafe {
            apply_display_settings(&classes, self.raw_display, w, h, hz, dpi_percent)
        })
    }
}

unsafe fn apply_display_settings(
    classes: &VirtualDisplayClasses,
    display: *mut AnyObject,
    w: u16,
    h: u16,
    hz: u16,
    dpi_percent: u16,
) -> Result<()> {
    let (hidpi, mode_w, mode_h) = mode_params(w, h, dpi_percent);
    unsafe {
        let settings_alloc: *mut AnyObject = msg_send![classes.settings, alloc];
        let settings_ptr: *mut AnyObject = msg_send![settings_alloc, init];
        let settings = Retained::from_raw(settings_ptr)
            .ok_or_else(|| anyhow!("CGVirtualDisplaySettings init returned nil"))?;
        let _: () = msg_send![&*settings, setHiDPI: hidpi];

        let mode_alloc: *mut AnyObject = msg_send![classes.mode, alloc];
        let mode_ptr: *mut AnyObject = msg_send![
            mode_alloc,
            initWithWidth: mode_w,
            height: mode_h,
            refreshRate: hz as f64,
        ];
        let mode = Retained::from_raw(mode_ptr)
            .ok_or_else(|| anyhow!("CGVirtualDisplayMode init returned nil"))?;
        let modes = NSArray::from_retained_slice(&[mode]);
        let _: () = msg_send![&*settings, setModes: &*modes];

        let applied: bool = msg_send![display, applySettings: &*settings];
        if !applied {
            bail!("CGVirtualDisplay applySettings failed for {w}x{h}@{hz}Hz (hiDPI={hidpi})");
        }
        Ok(())
    }
}

impl Drop for VirtualDisplayHandle {
    fn drop(&mut self) {
        if !self.raw_display.is_null() {
            let ptr = std::mem::replace(&mut self.raw_display, std::ptr::null_mut());
            autoreleasepool(|_| unsafe {
                drop(Retained::from_raw(ptr));
            });
        }
    }
}

/// Returns `true` when `CGVirtualDisplay` supports 2x HiDPI at `w × h`
/// (at least 2560×1440 in landscape or portrait, with even dimensions).
pub fn supports_hidpi(w: u16, h: u16) -> bool {
    w.max(h) >= 2560 && w.min(h) >= 1440 && w % 2 == 0 && h % 2 == 0
}

/// Computes `(hidpi_flag, mode_width, mode_height)` for `CGVirtualDisplaySettings`.
///
/// When `dpi_percent >= 150` and `supports_hidpi(width, height)` is true, we enable
/// HiDPI (`hiDPI = 1`) and pass half-resolution point dimensions so WindowServer
/// backs the display with the full `width x height` pixel framebuffer at 2x scale.
/// Smaller resolutions (such as 1920x1080) stay at 1x because WindowServer
/// silently downgrades them from 2x HiDPI.
pub(crate) fn mode_params(width: u16, height: u16, dpi_percent: u16) -> (u32, u32, u32) {
    if dpi_percent >= 150 && supports_hidpi(width, height) {
        (1, (width / 2) as u32, (height / 2) as u32)
    } else {
        (0, width as u32, height as u32)
    }
}

/// Computes a sensible physical screen size in millimeters (~96 logical PPI,
/// yielding ~23" for 1080p 1x or 4K 2x HiDPI).
pub(crate) fn size_in_millimeters(width: u16, height: u16, hidpi: bool) -> CGSize {
    let scale = if hidpi { 2.0 } else { 1.0 };
    let logical_w = (width as f64) / scale;
    let logical_h = (height as f64) / scale;
    CGSize {
        width: (logical_w * 25.4 / 96.0).round().max(100.0),
        height: (logical_h * 25.4 / 96.0).round().max(100.0),
    }
}

/// Creates a live `CGVirtualDisplay`, applies the requested resolution/refresh
/// mode, and waits until CoreGraphics reports it in `CGGetActiveDisplayList`.
pub(crate) fn create_virtual_display(
    name: &str,
    serial: u32,
    width: u16,
    height: u16,
    hz: u16,
    dpi_percent: u16,
    on_terminated: Option<Arc<dyn Fn() + Send + Sync>>,
) -> Result<VirtualDisplayHandle> {
    let classes = ready_classes().map_err(|reason| anyhow!("{}", match reason {
        BuiltinCapability::Unsupported => crate::i18n::tr(
            "此 Mac 不支持内置虚拟屏", "Built-in virtual displays are not supported on this Mac",
        ),
        _ => crate::i18n::tr(
            "当前会话无法使用内置虚拟屏", "Built-in virtual displays are unavailable in this session",
        ),
    }))?;

    let (hidpi, _, _) = mode_params(width, height, dpi_percent);
    let size_mm = size_in_millimeters(width, height, hidpi != 0);
    let queue_label = format!("com.rc.vdisplay.{serial}");
    let queue = DispatchQueue::new(&queue_label, None);
    let terminated = Arc::new(AtomicBool::new(false));
    let terminated_cb = terminated.clone();

    let handle = autoreleasepool(|_| -> Result<VirtualDisplayHandle> {
        unsafe {
            let desc_alloc: *mut AnyObject = msg_send![classes.descriptor, alloc];
            let desc_ptr: *mut AnyObject = msg_send![desc_alloc, init];
            let desc = Retained::from_raw(desc_ptr)
                .ok_or_else(|| anyhow!("CGVirtualDisplayDescriptor init returned nil"))?;

            let ns_name = NSString::from_str(name);
            let _: () = msg_send![&*desc, setName: &*ns_name];
            let _: () = msg_send![&*desc, setMaxPixelsWide: width as u32];
            let _: () = msg_send![&*desc, setMaxPixelsHigh: height as u32];
            let _: () = msg_send![&*desc, setSizeInMillimeters: size_mm];
            let _: () = msg_send![&*desc, setVendorID: RC_VIRTUAL_VENDOR_ID];
            let _: () = msg_send![&*desc, setProductID: RC_VIRTUAL_PRODUCT_ID];
            let _: () = msg_send![&*desc, setSerialNum: serial];
            let has_serial_number: bool = msg_send![&*desc, respondsToSelector: sel!(setSerialNumber:)];
            if has_serial_number {
                let _: () = msg_send![&*desc, setSerialNumber: serial];
            }
            // Standard sRGB color primaries & D65 white point.
            let _: () = msg_send![&*desc, setRedPrimary: CGPoint { x: 0.64, y: 0.33 }];
            let _: () = msg_send![&*desc, setGreenPrimary: CGPoint { x: 0.30, y: 0.60 }];
            let _: () = msg_send![&*desc, setBluePrimary: CGPoint { x: 0.15, y: 0.06 }];
            let _: () = msg_send![&*desc, setWhitePoint: CGPoint { x: 0.3127, y: 0.3290 }];

            let queue_ptr = (&*queue as *const DispatchQueue).cast::<AnyObject>();
            let _: () = msg_send![&*desc, setQueue: queue_ptr];

            let block = RcBlock::new(move |_display: *mut AnyObject, _error: *mut AnyObject| {
                terminated_cb.store(true, Ordering::Release);
                log!("vdisplay: macOS terminated virtual display (serial={serial:#x})");
                if let Some(cb) = &on_terminated {
                    cb();
                }
            });
            let _: () = msg_send![&*desc, setTerminationHandler: &*block];

            let disp_alloc: *mut AnyObject = msg_send![classes.display, alloc];
            let disp_ptr: *mut AnyObject = msg_send![disp_alloc, initWithDescriptor: &*desc];
            let disp = Retained::from_raw(disp_ptr)
                .ok_or_else(|| anyhow!("CGVirtualDisplay initWithDescriptor returned nil"))?;

            apply_display_settings(&classes, &*disp as *const AnyObject as *mut AnyObject, width, height, hz, dpi_percent)?;

            let display_id: CGDirectDisplayID = msg_send![&*disp, displayID];
            if display_id == 0 {
                bail!("CGVirtualDisplay returned displayID 0");
            }

            Ok(VirtualDisplayHandle {
                raw_display: Retained::into_raw(disp),
                _queue: queue,
                display_id,
                terminated,
            })
        }
    })?;

    // Wait briefly until CoreGraphics surfaces the new display in the active list
    // with non-zero bounds, matching Windows' post-attach confirmation.
    let deadline = Instant::now() + ATTACH_TIMEOUT;
    loop {
        if handle.is_terminated() {
            bail!("virtual display {} was terminated during startup", handle.display_id);
        }
        if is_display_active_and_ready(handle.display_id) {
            return Ok(handle);
        }
        if Instant::now() >= deadline {
            bail!(
                "timed out waiting for macOS virtual display {} ({width}x{height}@{hz}Hz) to become active",
                handle.display_id
            );
        }
        thread::sleep(POLL_INTERVAL);
    }
}

pub(crate) fn is_display_active_and_ready(display_id: CGDirectDisplayID) -> bool {
    let Ok(active) = macsys::try_active_displays() else {
        return false;
    };
    if !active.contains(&display_id) {
        return false;
    }
    let bounds = macsys::display_bounds(display_id);
    if bounds.width() <= 0 || bounds.height() <= 0 {
        return false;
    }
    unsafe {
        let mode = macsys::CGDisplayCopyDisplayMode(display_id);
        if mode.is_null() {
            return false;
        }
        let pw = macsys::CGDisplayModeGetPixelWidth(mode);
        let ph = macsys::CGDisplayModeGetPixelHeight(mode);
        macsys::CGDisplayModeRelease(mode);
        pw > 0 && ph > 0
    }
}

/// Polls until `display_id` disappears from `CGGetActiveDisplayList` or `timeout` elapses.
pub(crate) fn wait_display_removed(display_id: CGDirectDisplayID, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        match macsys::try_active_displays() {
            Ok(active) if !active.contains(&display_id) => return true,
            _ => {}
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL_INTERVAL);
    }
}
