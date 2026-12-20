use std::{
    ffi::c_void,
    sync::Mutex,
    thread,
    time::Duration,
};

use anyhow::{Context, Result, anyhow};
use windows::{
    Win32::{
        Devices::Display::SDC_APPLY,
        Devices::Display::SDC_TOPOLOGY_EXTEND,
        Foundation::{ERROR_DEVICE_NOT_CONNECTED, ERROR_INVALID_HANDLE, ERROR_SUCCESS, HANDLE, LUID, RECT},
        System::IO::DeviceIoControl,
    },
    core::GUID,
};

use super::{
    config::{VirtualDisplayInfo, serial_from_guid},
    manager::State,
    topology::{
        RetainedOutput, TargetKey, activate_inactive_target, apply_layout_plan,
        collect_other_displays, confirm_retained_outputs, confirm_target_removed, dormant_panels,
        independent_target_path, plan_display_layout, query_display_mode, repair_and_confirm,
        require_attached_mode, restore_other_display_hz, retry_clone_on_free_source,
        retry_unconfirmed_extend, snapshot_active_displays, turn_off_woken, update_retained_outputs,
        wait_for_extended_path, wait_for_target_path,
    },
};
use crate::{
    ccd::{self, DpiApply, apply_monitor_dpi, current_topology_is_clone, query_monitor_dpi, snap_dpi},
    log, vdisplay_driver,
};

const EDID_NAME: &[u8] = b"RC Virtual";

// SudoVDA CTL_CODE(FILE_DEVICE_UNKNOWN=0x22, func, METHOD_BUFFERED=0, FILE_ANY_ACCESS=0)
const IOCTL_SUDO_ADD: u32 = (0x22 << 16) | (0x800 << 2);
const IOCTL_SUDO_REMOVE: u32 = (0x22 << 16) | (0x801 << 2);
const IOCTL_SUDO_PING: u32 = (0x22 << 16) | (0x888 << 2);

#[repr(C)]
struct SudoAddParams {
    width: u32,
    height: u32,
    refresh_rate: u32,
    monitor_guid: GUID,
    device_name: [u8; 14],
    serial_number: [u8; 14],
}

#[repr(C)]
#[derive(Default)]
pub(super) struct SudoAddOut {
    pub(super) adapter_luid: LUID,
    pub(super) target_id: u32,
}

#[repr(C)]
struct SudoRemoveParams {
    monitor_guid: GUID,
}

pub(super) struct AttachGuard<'a> {
    state: &'a Mutex<State>,
    target: Option<TargetKey>,
    finished: bool,
}

impl<'a> AttachGuard<'a> {
    pub(super) fn enter(state: &'a Mutex<State>) -> Self {
        let mut st = state.lock().unwrap();
        st.attaching_count += 1;
        SUDO_DEVICE.lock().unwrap().retain = true;
        Self {
            state,
            target: None,
            finished: false,
        }
    }

    pub(super) fn register_target(&mut self, key: TargetKey) {
        let mut st = self.state.lock().unwrap();
        if let Some(prev) = self.target.replace(key)
            && prev != key
            && let Some(pos) = st.attaching_targets.iter().position(|k| *k == prev)
        {
            st.attaching_targets.swap_remove(pos);
        }
        if !st.attaching_targets.contains(&key) {
            st.attaching_targets.push(key);
        }
    }

    fn clear_locked(&mut self, st: &mut State) {
        if self.finished {
            return;
        }
        self.finished = true;
        st.attaching_count = st.attaching_count.saturating_sub(1);
        release_sudo_if_idle(st);
        if let Some(key) = self.target.take()
            && let Some(pos) = st.attaching_targets.iter().position(|k| *k == key)
        {
            st.attaching_targets.swap_remove(pos);
        }
    }

    pub(super) fn commit(mut self, f: impl FnOnce(&mut State)) {
        let mut st = self.state.lock().unwrap();
        f(&mut st);
        self.clear_locked(&mut st);
    }
}

impl Drop for AttachGuard<'_> {
    fn drop(&mut self) {
        if !self.finished {
            let mut st = self.state.lock().unwrap();
            self.clear_locked(&mut st);
        }
    }
}

pub(super) struct AttachedDisplay {
    pub(super) device_name: String,
    pub(super) adapter_luid: LUID,
    pub(super) target_id: u32,
    pub(super) width: u16,
    pub(super) height: u16,
    pub(super) hz: u16,
    pub(super) dpi_percent: u16,
}

pub(super) fn capture_icons_if_user_desktop() -> Option<crate::desktop_icons::Snapshot> {
    crate::desktop::user_desktop_shown()
        .then(crate::desktop_icons::capture)
        .flatten()
}

/// Attaching before isolation must preserve physical outputs on failure, but
/// must never save the intermediate, mixed layout.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AttachTopology { Persist, PreparePrivacy, Private }

impl AttachTopology {
    pub(super) fn for_add(persist: bool) -> Self {
        if persist { Self::Persist } else { Self::Private }
    }
}

pub(super) fn attach_sudo_display(
    managed: &[VirtualDisplayInfo],
    w: u16,
    h: u16,
    hz: u16,
    dpi_percent: u16,
    guid: GUID,
    allow_explicit_attach: bool,
    topology: AttachTopology,
    pre_icons: Option<Option<crate::desktop_icons::Snapshot>>,
    attach_guard: Option<&mut AttachGuard<'_>>,
) -> Result<AttachedDisplay> {
    // In service mode (SYSTEM), attach this thread to the active input desktop
    // (Default or Winlogon) so SetDisplayConfig / ChangeDisplaySettingsExW succeed
    // even on the login or lock screen.
    let _ = crate::desktop::follow();
    // A failed CCD read is not a headless desktop. Do not touch the driver
    // until we know which connected outputs this transaction must preserve.
    let persist_topology = topology == AttachTopology::Persist;
    let private = topology == AttachTopology::Private;
    let (before, retained) = snapshot_active_displays(managed, private)?;
    let dormant = (topology == AttachTopology::PreparePrivacy).then(dormant_panels).transpose()?;
    let icon_snap = if before.is_empty() {
        None
    } else {
        pre_icons.unwrap_or_else(capture_icons_if_user_desktop)
    };
    crate::host::before_display_driver_write();
    let out = sudo_add_display(w as u32, h as u32, hz as u32, guid)?;
    let mut expected = retained.clone();
    let vdisp_key = TargetKey::from_parts(out.adapter_luid, out.target_id);
    if let Some(guard) = attach_guard {
        guard.register_target(vdisp_key);
    }
    expected.push(RetainedOutput { key: vdisp_key, managed: true });
    // Only an already isolated session should drop physical retention anchors.
    let private_keep: Vec<_> = if private { expected.iter().map(|d| d.key).collect() } else { Vec::new() };

    let undo_wake = || turn_off_woken(&before, out.adapter_luid, out.target_id, persist_topology, dormant.as_deref());
    let rollback = |mut e: anyhow::Error, undo: bool| {
        if let Err(cleanup) = sudo_remove_display(guid)
            .and_then(|()| confirm_target_removed(out.adapter_luid, out.target_id)) {
            e = anyhow!("{e:#}; 未确认新虚拟屏已撤回 / Removal of the new virtual display was not confirmed: {cleanup:#}");
        }
        if undo && let Err(restore) = undo_wake() {
            e = anyhow!("{e:#}; could not undo display wake: {restore:#}");
        }
        crate::desktop_icons::schedule_restore(icon_snap.clone());
        // Free the failed new slot first, then try to recover the surviving
        // originals without overwriting the user's saved Windows topology.
        if !private && let Err(restore) = repair_and_confirm(&retained) {
            return anyhow!("{e:#}; 原显示器未能全部恢复 / Previous outputs not fully restored: {restore:#}");
        }
        e
    };
    let abort_attach = |e| rollback(e, false);
    let path = match wait_for_target_path(out.adapter_luid, out.target_id, Duration::from_millis(1200)) {
        Some(p) => p,
        None => {
            // Windows CCD may remember this SudoVDA target as inactive (e.g. after
            // privacy screen restored physical-only topology, DP HPD, or user chose
            // "Disconnect this display"). Prefer explicit target activation via
            // QDC_ALL_PATHS so we bypass stale Extend database entries and avoid
            // waking unrelated disabled physical panels.
            let _ = sudo_ping();
            let activated = activate_inactive_target(out.adapter_luid, out.target_id, true);
            let _ = sudo_ping();
            let maybe = if activated {
                wait_for_target_path(out.adapter_luid, out.target_id, Duration::from_millis(1500))
            } else {
                None
            };
            match maybe {
                Some(p) => p,
                None if !persist_topology => {
                    return Err(rollback(anyhow!("隐私屏开启期间未能激活新的虚拟屏（已跳过 Extend 以防唤醒物理屏）"), true));
                }
                None => {
                    log!(
                        "vdisplay: target {} did not appear active; falling back to Extend topology",
                        out.target_id
                    );
                    let rc = ccd::set_display_config(None, None, SDC_TOPOLOGY_EXTEND | SDC_APPLY);
                    if rc != ERROR_SUCCESS.0 as i32 {
                        log!("vdisplay: SetDisplayConfig(SDC_TOPOLOGY_EXTEND) returned {rc}");
                    }
                    let _ = sudo_ping();
                    match wait_for_target_path(out.adapter_luid, out.target_id, Duration::from_secs(3)) {
                        Some(p) => p,
                        None => {
                            // Remove it, or the driver keeps an orphan display nobody tracks.
                            return Err(rollback(anyhow!("SudoVDA 虚拟屏未在系统显示路径中出现"), true));
                        }
                    }
                }
            }
        }
    };
    // SudoVDA drops every display when no IOCTL comes for ~3 s, and the
    // watchdog only pings once this display is listed: ping along the way.
    let _ = sudo_ping();

    // Laptops often default a newly attached display to Clone mode: either same-adapter
    // (sharing DISPLAY1's GdiDeviceName) or cross-adapter (separate DISPLAYx with
    // DISPLAYCONFIG_TOPOLOGY_CLONE and unattached GDI state).
    let need_extend = independent_target_path(out.adapter_luid, out.target_id).is_none()
        || current_topology_is_clone()
        || query_display_mode(&path.device_name).is_none();
    if need_extend {
        if persist_topology {
            log!(
                "vdisplay: target {} on {} arrived cloned/unattached, switching to Extend topology",
                path.target_id,
                path.device_name
            );
            let rc = ccd::set_display_config(None, None, SDC_TOPOLOGY_EXTEND | SDC_APPLY);
            if rc != ERROR_SUCCESS.0 as i32 {
                log!("vdisplay: SetDisplayConfig(SDC_TOPOLOGY_EXTEND) returned {rc}");
            }
            let independent = wait_for_extended_path(out.adapter_luid, out.target_id, Duration::from_secs(3)).is_some();
            if retry_unconfirmed_extend(rc, independent) && allow_explicit_attach {
                log!("vdisplay: Extend returned {rc}, target {} still not independently attached; checking for a free source", out.target_id);
                match retry_clone_on_free_source(&before, &out) {
                    Ok(()) => { let _ = wait_for_extended_path(out.adapter_luid, out.target_id, Duration::from_secs(1)); }
                    Err(e) => log!("vdisplay: target {}: no independent retry after Windows {rc}: {e:#}", out.target_id),
                }
            }
        } else if allow_explicit_attach {
            log!("vdisplay: target {} arrived cloned/unattached during privacy; retrying on free source without Extend", out.target_id);
            match retry_clone_on_free_source(&before, &out) {
                Ok(()) => { let _ = wait_for_extended_path(out.adapter_luid, out.target_id, Duration::from_secs(1)); }
                Err(e) => log!("vdisplay: target {}: free-source attach during privacy failed: {e:#}", out.target_id),
            }
        }
        let _ = sudo_ping();
    }
    if undo_wake().map_err(&abort_attach)? {
        let _ = sudo_ping();
    }
    if update_retained_outputs(&retained, true, &private_keep).map_err(&abort_attach)? {
        thread::sleep(Duration::from_millis(120));
        let _ = sudo_ping();
    }
    // Extend or hot-plug can recycle the old GDI name. Never stage a mode on
    // a shared source or a name from before the topology transition.
    let path = independent_target_path(out.adapter_luid, out.target_id)
        .ok_or_else(|| abort_attach(anyhow!("未找到目标虚拟屏的独立显示路径，已取消设置模式")))?;

    // Reconcile display layout and requested virtual display mode in one atomic
    // commit: preserve the pre-attach primary monitor and physical coordinates,
    // prevent the virtual display from stealing (0, 0) or shifting the virtual
    // desktop origin into negative space, and apply requested resolution/Hz.
    let before_rects: Vec<(TargetKey, RECT)> = before
        .iter()
        .filter_map(|b| b.mode.map(|m| (TargetKey::from_path(&b.path), m.rect)))
        .collect();
    let vdisp_key = TargetKey::from_parts(out.adapter_luid, out.target_id);
    let current_others = collect_other_displays(&before_rects, vdisp_key, &path.device_name);
    let mode = query_display_mode(&path.device_name);
    let plan = plan_display_layout(
        &before_rects,
        &current_others,
        mode,
        w as u32,
        h as u32,
        hz as u32,
    );
    if !plan.is_empty() {
        if !plan.other_moves.is_empty() {
            let moved: Vec<String> = plan
                .other_moves
                .iter()
                .map(|m| {
                    format!(
                        "{}->({},{}){}",
                        m.device_name,
                        m.x,
                        m.y,
                        if m.set_primary { " [primary]" } else { "" }
                    )
                })
                .collect();
            log!("vdisplay: restoring pre-attach display layout: {}", moved.join(", "));
        }
        apply_layout_plan(&path.device_name, w as u32, h as u32, hz as u32, &plan, persist_topology)
            .map_err(&abort_attach)?;
        thread::sleep(Duration::from_millis(120));
        let _ = sudo_ping();
    }

    let settled = independent_target_path(out.adapter_luid, out.target_id)
        .ok_or_else(|| abort_attach(anyhow!("SudoVDA 虚拟屏未能保持独立扩展显示")))?;
    if restore_other_display_hz(&before, vdisp_key, &settled.device_name, persist_topology) {
        thread::sleep(Duration::from_millis(50));
        let _ = sudo_ping();
    }
    // Privacy applies scale to the final isolated source, not a mixed topology.
    if dpi_percent > 0 && topology != AttachTopology::PreparePrivacy {
        let snapped = snap_dpi(dpi_percent);
        match apply_monitor_dpi(settled.source_adapter_luid, settled.source_id, snapped, None) {
            DpiApply::Applied => {
                thread::sleep(Duration::from_millis(50));
            }
            DpiApply::Unchanged => {}
            DpiApply::Failed => {
                log!(
                    "vdisplay: set_monitor_dpi({snapped}%) returned false on {}",
                    settled.device_name
                );
            }
        }
    }
    // Keep unknown DPI as 0, not the requested value (Windows may clamp it).
    let applied_dpi = query_monitor_dpi(settled.source_adapter_luid, settled.source_id).unwrap_or(0);
    let mode = require_attached_mode(query_display_mode(&settled.device_name), w, h, hz)
        .map_err(&abort_attach)?;

    confirm_retained_outputs(&expected).map_err(&abort_attach)?;
    crate::desktop_icons::schedule_restore(icon_snap);

    Ok(AttachedDisplay {
        device_name: settled.device_name,
        adapter_luid: out.adapter_luid,
        target_id: out.target_id,
        width: mode.width as u16,
        height: mode.height as u16,
        // Use the same measured-rate convention as the monitor list (e.g. 59 -> 60).
        hz: crate::monitors::normalize_refresh_hz(mode.hz),
        dpi_percent: applied_dpi,
    })
}

struct DeviceCache {
    retain: bool,
    handle: Option<vdisplay_driver::OwnedHandle>,
}

static SUDO_DEVICE: Mutex<DeviceCache> = Mutex::new(DeviceCache { retain: false, handle: None });

pub(super) fn release_sudo_if_idle(st: &State) {
    if st.displays.is_empty() && st.attaching_count == 0 {
        let mut cache = SUDO_DEVICE.lock().unwrap();
        cache.retain = false;
        cache.handle = None;
    }
}

// Hold the same lock across PnP maintenance: an in-flight watchdog ping must
// finish first, and cannot reopen the device until the installer has returned.
pub(super) fn without_sudo_handle<T>(op: impl FnOnce() -> T) -> T {
    let mut cache = SUDO_DEVICE.lock().unwrap();
    cache.handle = None;
    op()
}

fn stale_device(error: &windows::core::Error) -> bool {
    [ERROR_INVALID_HANDLE, ERROR_DEVICE_NOT_CONNECTED].iter().any(|code| error.code() == code.to_hresult())
}

fn with_sudo_device<T>(mut ioctl: impl FnMut(HANDLE) -> windows::core::Result<T>) -> Result<T> {
    let mut cache = SUDO_DEVICE.lock().unwrap();
    if let Some(dev) = &cache.handle {
        let result = ioctl(dev.0);
        if !result.as_ref().is_err_and(stale_device) { return Ok(result?); }
        cache.handle = None;
    }
    let dev = vdisplay_driver::open_sudovda_device()?;
    let result = ioctl(dev.0);
    if cache.retain && !result.as_ref().is_err_and(stale_device) { cache.handle = Some(dev); }
    Ok(result?)
}

pub(crate) fn sudo_ping() -> Result<()> {
    let mut returned = 0;
    with_sudo_device(|h| unsafe {
        DeviceIoControl(h, IOCTL_SUDO_PING, None, 0, None, 0, Some(&mut returned), None)
    }).context("SudoVDA IOCTL_DRIVER_PING")
}

fn sudo_add_display(w: u32, h: u32, hz: u32, guid: GUID) -> Result<SudoAddOut> {
    let mut name = [0u8; 14];
    name[..EDID_NAME.len()].copy_from_slice(EDID_NAME);
    let serial = serial_from_guid(&guid);
    let params = SudoAddParams {
        width: w,
        height: h,
        refresh_rate: hz * 1000, // SudoVDA expects millihertz
        monitor_guid: guid,
        device_name: name,
        serial_number: serial,
    };
    let mut out = SudoAddOut::default();
    let mut returned: u32 = 0;
    with_sudo_device(|h| unsafe {
        DeviceIoControl(
            h,
            IOCTL_SUDO_ADD,
            Some(&params as *const _ as *const c_void),
            size_of::<SudoAddParams>() as u32,
            Some(&mut out as *mut _ as *mut c_void),
            size_of::<SudoAddOut>() as u32,
            Some(&mut returned),
            None,
        )
    }).context("SudoVDA IOCTL_ADD_VIRTUAL_DISPLAY")?;
    Ok(out)
}

pub(super) fn sudo_remove_display(guid: GUID) -> Result<()> {
    crate::host::before_display_driver_write();
    let params = SudoRemoveParams { monitor_guid: guid };
    let mut returned: u32 = 0;
    with_sudo_device(|h| unsafe {
        DeviceIoControl(
            h,
            IOCTL_SUDO_REMOVE,
            Some(&params as *const _ as *const c_void),
            size_of::<SudoRemoveParams>() as u32,
            None,
            0,
            Some(&mut returned),
            None,
        )
    }).context("SudoVDA IOCTL_REMOVE_VIRTUAL_DISPLAY")
}
