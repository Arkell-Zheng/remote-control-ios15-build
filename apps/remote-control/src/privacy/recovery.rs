use std::{
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use windows::Win32::{
    Devices::Display::{
        DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL, DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_WIRED,
        DISPLAYCONFIG_PATH_INFO, DISPLAYCONFIG_RATIONAL, DISPLAYCONFIG_VIDEO_SIGNAL_INFO,
        SDC_ALLOW_CHANGES, SDC_APPLY, SDC_TOPOLOGY_EXTEND, SDC_TOPOLOGY_INTERNAL,
        SDC_USE_DATABASE_CURRENT, SDC_USE_SUPPLIED_DISPLAY_CONFIG,
    },
    Foundation::ERROR_SUCCESS,
};

use crate::{
    ccd::{normalize_topology_positions, query_active_config, same_luid, set_display_config, source_rect},
    desktop_icons,
    log,
    vdisplay::{self, VirtualDisplayInfo},
};

use super::{
    PrivacyController,
    driver::{
        ActiveTargetKey, collect_active_targets, extra_is_restored, is_headless_placeholder_path,
        lock_workstation_and_wait, path_is_virtual, target_is_active,
    },
    restore_incomplete,
};

/// Recovery file stored next to `device.key`.
pub fn recovery_path(key_path: &Path) -> PathBuf {
    key_path.with_file_name("privacy-restore.json")
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct RecoveryMarker {
    pub(super) version: u32,
    pub(super) had_physical: bool,
    pub(super) created_vdisp_id: Option<String>,
    /// Raw little-endian bytes of `DISPLAYCONFIG_PATH_INFO` slice captured before privacy mode.
    pub(super) paths_hex: String,
    /// Raw little-endian bytes of `DISPLAYCONFIG_MODE_INFO` slice captured before privacy mode.
    pub(super) modes_hex: String,
    /// Desktop icon layout captured before privacy mode so crash recovery also restores icons.
    #[serde(default)]
    pub(super) icon_snap: Option<desktop_icons::Snapshot>,
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if !b.len().is_multiple_of(2) {
        return None;
    }
    let val = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(b.len() / 2);
    for chunk in b.chunks_exact(2) {
        out.push((val(chunk[0])? << 4) | val(chunk[1])?);
    }
    Some(out)
}

pub(super) fn structs_to_hex<T: Copy>(items: &[T]) -> String {
    let bytes = unsafe {
        std::slice::from_raw_parts(items.as_ptr() as *const u8, std::mem::size_of_val(items))
    };
    encode_hex(bytes)
}

pub(super) fn structs_from_hex<T: Copy + Default>(hex: &str) -> Option<Vec<T>> {
    let bytes = decode_hex(hex)?;
    let elem = size_of::<T>();
    if elem == 0 || !bytes.len().is_multiple_of(elem) {
        return None;
    }
    let count = bytes.len() / elem;
    let mut out = vec![T::default(); count];
    if count > 0 {
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), out.as_mut_ptr() as *mut u8, bytes.len());
        }
    }
    Some(out)
}

impl PrivacyController {
    pub(super) fn retry_recovery(&self, lock_first: bool) -> Result<()> {
        self.recover_if_needed(lock_first).map_err(|e| anyhow!("{}: {e:#}", restore_incomplete()))
    }

    /// Restores physical displays if a previous run exited uncleanly with privacy mode active.
    pub(super) fn recover_if_needed(&self, lock_first: bool) -> Result<()> {
        self.recover_from_marker(lock_first, false)
    }

    pub(super) fn recover_from_marker(&self, lock_first: bool, passive: bool) -> Result<()> {
        let path = &self.inner.recovery_file;
        if !path.try_exists()? {
            if self.inner.recovery.lock().unwrap().is_some() {
                bail!("隐私屏的原布局记录丢失 / Original display recovery record is missing");
            }
            return Ok(());
        }
        log!("privacy: found stale recovery file {}; restoring physical displays", path.display());
        let marker = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str::<RecoveryMarker>(&s).ok());
        let _ = crate::desktop::follow();
        let pause = desktop_icons::pause_auto_guard();
        let managed = self.inner.vdisplay.as_ref().map(|vd| vd.list()).unwrap_or_default();
        let pending = self.inner.recovery.lock().unwrap().clone();
        let owned_teardown = !passive && pending.as_ref().is_some_and(|p| p.owner.is_some());
        // Only a stale record or new connection needs a passive preflight. Active teardown
        // must still be able to lock and restore when the current desktop cannot be queried.
        let (before, before_modes) = if owned_teardown { Default::default() } else { query_active_config()? };
        let physical_visible = |paths: &[DISPLAYCONFIG_PATH_INFO]| paths.iter().any(|p|
            !is_headless_placeholder_path(p) && !path_is_virtual(p, &managed));
        let Some(m) = marker else {
            if !physical_visible(&before) {
                self.lock_for_recovery(lock_first)?;
                restore_display_config(None, None);
            }
            bail!("隐私屏恢复记录无法读取 / Could not read the saved display layout");
        };
        let recovered_icons = m.icon_snap;
        let raw_paths = structs_from_hex::<DISPLAYCONFIG_PATH_INFO>(&m.paths_hex).context("Invalid recovery path array")?;
        let raw_modes = structs_from_hex::<DISPLAYCONFIG_MODE_INFO>(&m.modes_hex).context("Invalid recovery mode array")?;
        let (paths, modes) = if m.had_physical {
            physical_recovery_snapshot(&raw_paths, &raw_modes, &managed)
        } else {
            (raw_paths, raw_modes)
        };
        let temporary = m.created_vdisp_id.as_deref();
        if m.had_physical && physical_visible(&before) {
            let temp = temporary.and_then(|id| managed.iter().find(|d| d.id.eq_ignore_ascii_case(id)));
            if temporary.is_some() && self.inner.vdisplay.is_none() {
                bail!("无法核实临时隐私屏 / Cannot verify the temporary privacy display");
            }
            let baseline: Vec<_> = before.iter().copied().filter(|p|
                !temp.is_some_and(|d| same_luid(p.targetInfo.adapterId, d.adapter_luid) && p.targetInfo.id == d.target_id)
            ).collect();
            let complete = |ps: &[DISPLAYCONFIG_PATH_INFO], ms: &[DISPLAYCONFIG_MODE_INFO]|
                !ps.is_empty() && ps.iter().all(|p| source_rect(p, ms).is_some()
                    && (path_is_virtual(p, &managed) || target_signal(p, ms).is_some()));
            if !complete(&baseline, &before_modes) || !complete(&paths, &modes) {
                bail!("无法核实物理屏实际信号；未改动显示配置 / Physical output timing unavailable; display settings left unchanged");
            }
            let matches = |p: &[DISPLAYCONFIG_PATH_INFO], q: &[DISPLAYCONFIG_MODE_INFO]|
                same_saved_layout_with_managed(&paths, &modes, p, q, &managed);
            let ready = check_saved_layout(&paths, &modes, &before, &before_modes, &managed)
                .inspect_err(|diff| log!("privacy: saved layout mismatch: {diff:#}")).is_ok();
            let want = collect_active_targets(&paths);
            let live_phys: Vec<_> = baseline.iter().copied().filter(|p| !path_is_virtual(p, &managed)).collect();
            let live = collect_active_targets(&live_phys);
            // Startup and reconnect may only observe a mismatched visible desktop.
            let may_restore = !passive && !live.is_empty() && live.iter().all(|id| want.contains(id));
            if !ready && !passive && !may_restore { bail!(LAYOUT_MISMATCH); }
            let temp_slice = temp.map(std::slice::from_ref).unwrap_or_default();
            let baseline_managed: Vec<_> = managed.iter().filter(|d| temp.is_none_or(|t| d.id != t.id)).cloned().collect();
            if (ready && temp.is_some()) || (!ready && may_restore) {
                log_recovery_outputs("before", &before, &before_modes);
                self.lock_for_recovery(lock_first)?;
            }
            let mut requested_targets = &[][..];
            recover_visible_layout(ready, temp.is_some(), may_restore,
                |rollback| {
                    if rollback {
                        let (current, current_modes) = query_active_config()?;
                        log_recovery_outputs("before rollback", &current, &current_modes);
                        let original = collect_active_targets(&before);
                        if !rollback_covers_targets(&collect_active_targets(&current), &original, requested_targets) {
                            bail!("检测到新显示器；未覆盖当前布局 / New output attached; refusing to overwrite its layout");
                        }
                        apply_exact_layout("rollback", &baseline, &before_modes)
                    } else {
                        if let (Some(d), Some(vd)) = (temp, &self.inner.vdisplay) {
                            vd.close_privacy_temporary_if_present(&d.id)?;
                        }
                        if !ready {
                            requested_targets = &want;
                            apply_exact_layout("restore", &paths, &modes)?;
                        }
                        Ok(())
                    }
                },
                |rollback| query_active_config().ok().map(|(p, q)| {
                    if rollback { same_saved_layout_with_managed(&baseline, &before_modes, &p, &q, temp_slice) }
                    else if passive && !ready {
                        physical_visible(&p) && complete(&p, &q) && matches(&p, &q)
                    } else { matches(&p, &q) && (!ready || same_saved_layout_with_managed(&baseline, &before_modes, &p, &q, &baseline_managed)) }
                }),
                || thread::sleep(Duration::from_millis(250)))?;
        } else {
            self.lock_for_recovery(lock_first)?;
            self.restore_after_privacy(m.had_physical, &paths, &modes, temporary)?;
        }
        drop(pause);
        self.clear_recovery_file()?;
        *self.inner.recovery.lock().unwrap() = None;
        if let Some(vd) = &self.inner.vdisplay { vd.resume_idle_expiry(); }
        self.restore_idle_dpi_locked();
        desktop_icons::schedule_restore_when_unlocked(recovered_icons, true);
        Ok(())
    }

    fn lock_for_recovery(&self, lock_first: bool) -> Result<()> {
        if lock_first && !lock_workstation_and_wait(self.inner.service) {
            bail!("未确认 Windows 已锁定，未执行显示恢复 / Windows lock not confirmed");
        }
        let _ = crate::desktop::follow();
        Ok(())
    }

    pub(super) fn clear_recovery_file(&self) -> Result<()> {
        if let Err(e) = std::fs::remove_file(&self.inner.recovery_file)
            && e.kind() != std::io::ErrorKind::NotFound {
            return Err(e).context("Restored layout, but could not clear recovery journal");
        }
        Ok(())
    }

    pub(super) fn restore_after_privacy(&self, had_physical: bool, paths: &[DISPLAYCONFIG_PATH_INFO],
        modes: &[DISPLAYCONFIG_MODE_INFO], temporary: Option<&str>) -> Result<()> {
        // An exact application of the entry snapshot turns off screens added since entry.
        // Save only live, managed, non-privacy-owned extras. A failed retry must not
        // silently forget them after Windows has already dropped them from its live set.
        let mut keep = Vec::new();
        if had_physical {
            let managed = self.inner.vdisplay.as_ref().map(|vd| vd.list()).unwrap_or_default();
            let saved = collect_active_targets(paths);
            let candidates: Vec<_> = managed.iter().filter(|d| !target_is_active(d, &saved)
                && !temporary.is_some_and(|t| d.id.eq_ignore_ascii_case(t))).collect();
            let previous = self.inner.recovery.lock().unwrap().as_ref().and_then(|p| p.keep_extra.clone());
            let ids = match previous {
                Some(ids) => ids,
                None => {
                    let ids = if candidates.is_empty() { Vec::new() } else {
                        let (live, live_modes) = query_active_config()?;
                        candidates.iter().filter(|d| extra_is_restored(d, false, &live, &live_modes)).map(|d|
                            (d.id.clone(), extra_is_restored(d, true, &live, &live_modes))).collect()
                    };
                    if let Some(p) = self.inner.recovery.lock().unwrap().as_mut() { p.keep_extra = Some(ids.clone()); }
                    ids
                }
            };
            for (id, independent) in ids {
                if let Some(d) = candidates.iter().copied().find(|d| d.id == id) {
                    keep.push((d.clone(), independent));
                } else {
                    log!("privacy: additional virtual display {id} is no longer available");
                }
            }
            // Do not reapply the snapshot when the physical desktop is already correct.
            let (live, live_modes) = query_active_config()?;
            keep_new_outputs(paths, &live, &managed)?;
            if let Err(diff) = check_saved_layout(paths, modes, &live, &live_modes, &managed) {
                log!("privacy: restoring physical layout: {diff}");
                restore_display_config(Some(paths), Some(modes));
            }
        }
        if let (Some(id), Some(vd)) = (temporary, &self.inner.vdisplay) {
            let managed = vd.list();
            if had_physical && managed.iter().any(|d| d.id.eq_ignore_ascii_case(id)) {
                // A locked/unavailable desktop can reject the first restore. Do not
                // unplug the only visible target just because SetDisplayConfig returned.
                let deadline = Instant::now() + Duration::from_millis(1200);
                loop {
                    if query_active_config().is_ok_and(|(live, _)| original_physical_visible(paths, &live, &managed)) { break; }
                    if Instant::now() >= deadline {
                        bail!("原物理屏还未激活；保留临时屏和恢复记录 / No original physical output is active; keeping the temporary display");
                    }
                    thread::sleep(Duration::from_millis(100));
                }
            }
            vd.close_privacy_temporary_if_present(id)?;
        }
        if had_physical {
            let managed = self.inner.vdisplay.as_ref().map(|vd| vd.list()).unwrap_or_default();
            let mut last_error = None;
            let mut observe = || match query_active_config() {
                Ok((p, m)) => {
                    let result = check_saved_layout(paths, modes, &p, &m, &managed);
                    let ready = result.is_ok();
                    if let Err(e) = result { last_error = Some(e); }
                    Some(ready)
                }
                Err(e) => { last_error = Some(e); None }
            };
            let wait = || thread::sleep(Duration::from_millis(250));
            if !settle_saved_layout(&mut observe, || {
                if let Err(e) = query_active_config().and_then(|(live, _)| keep_new_outputs(paths, &live, &managed))
                    .and_then(|()| apply_exact_layout("physical restore retry", paths, modes)) {
                    log!("privacy: physical restore retry: {e:#}");
                }
            }, wait) {
                return Err(last_error.unwrap_or_else(|| anyhow!("unstable readback")).context("原显示器布局未稳定恢复，已保留恢复记录 / Original layout did not stabilize"));
            }
            // Physical layout is settled. Never renegotiate its modes to attach an optional output.
            for (d, independent) in &keep {
                if !vdisplay::activate_inactive_target(d.adapter_luid, d.target_id, false)
                    || !query_active_config().is_ok_and(|(p, m)| extra_is_restored(d, *independent, &p, &m)) {
                    log!("privacy: additional virtual display {} target {}:{}:{} could not be restored independently",
                        d.id, d.adapter_luid.HighPart, d.adapter_luid.LowPart, d.target_id);
                }
            }
            if !keep.is_empty() && !settle_saved_layout(observe, || {}, wait) {
                return Err(last_error.unwrap_or_else(|| anyhow!("unstable readback")).context("附加屏激活后物理布局未稳定，已保留恢复记录 / Physical layout after attaching additional displays"));
            }
        }
        Ok(())
    }
}

fn keep_new_outputs(saved: &[DISPLAYCONFIG_PATH_INFO], live: &[DISPLAYCONFIG_PATH_INFO], managed: &[VirtualDisplayInfo]) -> Result<()> {
    if let Some(p) = live.iter().find(|p| !path_is_virtual(p, managed) && !is_headless_placeholder_path(p)
        && !saved.iter().any(|s| same_luid(s.targetInfo.adapterId, p.targetInfo.adapterId) && s.targetInfo.id == p.targetInfo.id)) {
        let t = p.targetInfo;
        bail!("new physical output target={}:{}:{}; refusing to overwrite it", t.adapterId.HighPart, t.adapterId.LowPart, t.id);
    }
    Ok(())
}

pub(crate) fn original_physical_visible(saved: &[DISPLAYCONFIG_PATH_INFO], live: &[DISPLAYCONFIG_PATH_INFO],
    managed: &[VirtualDisplayInfo]) -> bool {
    saved.iter().filter(|p| !path_is_virtual(p, managed) && !is_headless_placeholder_path(p)).any(|p| live.iter().any(|q|
        same_luid(p.targetInfo.adapterId, q.targetInfo.adapterId) && p.targetInfo.id == q.targetInfo.id))
}

fn same_refresh(want: DISPLAYCONFIG_RATIONAL, got: DISPLAYCONFIG_RATIONAL) -> bool {
    if want.Numerator == 0 || want.Denominator == 0 { return true; }
    if got.Numerator == 0 || got.Denominator == 0 { return false; }
    let a = f64::from(want.Numerator) / f64::from(want.Denominator);
    let b = f64::from(got.Numerator) / f64::from(got.Denominator);
    (a - b).abs() <= a * 0.002 // e.g. 59.94 and 60, never 30 and 60
}

pub(super) fn target_signal(p: &DISPLAYCONFIG_PATH_INFO, modes: &[DISPLAYCONFIG_MODE_INFO]) -> Option<DISPLAYCONFIG_VIDEO_SIGNAL_INFO> {
    let idx = unsafe { p.targetInfo.Anonymous.modeInfoIdx } as usize;
    let m = modes.get(idx)?;
    if m.infoType != DISPLAYCONFIG_MODE_INFO_TYPE_TARGET || m.id != p.targetInfo.id
        || !same_luid(m.adapterId, p.targetInfo.adapterId) { return None; }
    let s = unsafe { m.Anonymous.targetMode.targetVideoSignalInfo };
    (s.activeSize.cx != 0 && s.activeSize.cy != 0 && s.vSyncFreq.Numerator != 0
        && s.vSyncFreq.Denominator != 0).then_some(s)
}

fn path_is_saved_virtual(path: &DISPLAYCONFIG_PATH_INFO, vdisps: &[VirtualDisplayInfo]) -> bool {
    path_is_virtual(path, vdisps)
        || matches!(
            path.targetInfo.outputTechnology,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_WIRED
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL
        )
}

/// Strip managed or indirect virtual displays from the physical recovery snapshot so
/// closing or changing an optional virtual screen can never block restoring the physical
/// desktop. Compacts any gap left by a removed middle virtual display and anchors `(0, 0)`
/// when a virtual display was previously primary.
pub(crate) fn physical_recovery_snapshot(
    paths: &[DISPLAYCONFIG_PATH_INFO],
    modes: &[DISPLAYCONFIG_MODE_INFO],
    managed: &[VirtualDisplayInfo],
) -> (Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>) {
    let phys: Vec<DISPLAYCONFIG_PATH_INFO> = paths
        .iter()
        .copied()
        .filter(|p| !path_is_saved_virtual(p, managed) && !is_headless_placeholder_path(p))
        .collect();
    if phys.is_empty() {
        return (paths.to_vec(), modes.to_vec());
    }
    let mut out_modes = modes.to_vec();
    normalize_topology_positions(&phys, &mut out_modes);
    (phys, out_modes)
}

/// GDI numbering and CCD array order can change when the temporary VDA disappears.
/// Verify original target identity and desktop geometry, not path count/API success.
/// Extra live paths are permitted ONLY when they are managed SudoVDA virtual displays.
/// Managed/indirect virtual outputs in legacy snapshots are optional when physical outputs exist.
pub(crate) fn same_saved_layout_with_managed(saved: &[DISPLAYCONFIG_PATH_INFO], saved_modes: &[DISPLAYCONFIG_MODE_INFO],
    now: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO], managed: &[VirtualDisplayInfo]) -> bool {
    check_saved_layout(saved, saved_modes, now, modes, managed).is_ok()
}

pub(super) fn check_saved_layout(
    saved: &[DISPLAYCONFIG_PATH_INFO],
    saved_modes: &[DISPLAYCONFIG_MODE_INFO],
    now: &[DISPLAYCONFIG_PATH_INFO],
    modes: &[DISPLAYCONFIG_MODE_INFO],
    managed: &[VirtualDisplayInfo],
) -> Result<()> {
    let required: Vec<&DISPLAYCONFIG_PATH_INFO> = saved
        .iter()
        .filter(|p| !path_is_saved_virtual(p, managed))
        .collect();
    let expected: Vec<&DISPLAYCONFIG_PATH_INFO> = if required.is_empty() {
        saved.iter().collect()
    } else {
        required
    };
    if expected.is_empty() { bail!("no targets in recovery snapshot"); }
    let virtual_at_origin = now.iter().any(|q| {
        path_is_virtual(q, managed) && source_rect(q, modes).is_some_and(|(x, y, _, _)| x == 0 && y == 0)
    });
    let saved_has_origin = expected.iter().any(|p| {
        source_rect(p, saved_modes).is_some_and(|(x, y, _, _)| x == 0 && y == 0)
    });
    let live_expected_has_origin = expected.iter().any(|p| {
        now.iter().any(|q| {
            same_luid(p.targetInfo.adapterId, q.targetInfo.adapterId)
                && p.targetInfo.id == q.targetInfo.id
                && source_rect(q, modes).is_some_and(|(x, y, _, _)| x == 0 && y == 0)
        })
    });
    let (dx, dy) = if virtual_at_origin || (!saved_has_origin && live_expected_has_origin) {
        expected.first().and_then(|p| {
            let (sx, sy, _, _) = source_rect(p, saved_modes)?;
            let q = now.iter().find(|q| {
                same_luid(p.targetInfo.adapterId, q.targetInfo.adapterId) && p.targetInfo.id == q.targetInfo.id
            })?;
            let (lx, ly, _, _) = source_rect(q, modes)?;
            Some((lx - sx, ly - sy))
        }).unwrap_or((0, 0))
    } else {
        (0, 0)
    };
    let same_target = |p: &DISPLAYCONFIG_PATH_INFO, q: &DISPLAYCONFIG_PATH_INFO|
        same_luid(p.targetInfo.adapterId, q.targetInfo.adapterId) && p.targetInfo.id == q.targetInfo.id;
    for p in &expected {
        let id = p.targetInfo;
        let error = |field: &str| anyhow!("target={}:{}:{} differs: {field}", id.adapterId.HighPart, id.adapterId.LowPart, id.id);
        let q = now.iter().find(|q| same_target(p, q)).ok_or_else(|| error("missing output"))?;
        let (x,y,w,h) = source_rect(p, saved_modes).ok_or_else(|| error("saved source mode"))?;
        let (lx,ly,lw,lh) = source_rect(q, modes).ok_or_else(|| error("live source mode"))?;
        let (x, y) = (x + dx, y + dy);
        let rate_error = |field: &str, want: DISPLAYCONFIG_RATIONAL, got: DISPLAYCONFIG_RATIONAL|
            error(&format!("{field}: expected {}/{}, got {}/{}", want.Numerator, want.Denominator, got.Numerator, got.Denominator));
        if (w,h) != (lw,lh) { return Err(error(&format!("resolution: expected {w}x{h}, got {lw}x{lh}"))); }
        if (x,y) != (lx,ly) { return Err(error(&format!("position: expected ({x},{y}), got ({lx},{ly})"))); }
        if id.rotation != q.targetInfo.rotation {
            return Err(error(&format!("rotation: expected {}, got {}", id.rotation.0, q.targetInfo.rotation.0)));
        }
        if !same_refresh(id.refreshRate, q.targetInfo.refreshRate) {
            return Err(rate_error("refresh rate", id.refreshRate, q.targetInfo.refreshRate));
        }
        if !path_is_virtual(p, managed) {
            let want = target_signal(p, saved_modes).ok_or_else(|| error("saved target signal"))?;
            let got = target_signal(q, modes).ok_or_else(|| error("target signal"))?;
            if want.activeSize != got.activeSize {
                return Err(error(&format!("signal resolution: expected {}x{}, got {}x{}",
                    want.activeSize.cx, want.activeSize.cy, got.activeSize.cx, got.activeSize.cy)));
            }
            if want.scanLineOrdering != got.scanLineOrdering {
                return Err(error(&format!("scan order: expected {}, got {}", want.scanLineOrdering.0, got.scanLineOrdering.0)));
            }
            if !same_refresh(want.vSyncFreq, got.vSyncFreq) {
                return Err(rate_error("signal refresh rate", want.vSyncFreq, got.vSyncFreq));
            }
        }
    }
    if let Some(q) = now.iter().find(|q| !expected.iter().any(|p| same_target(p,q)) && !path_is_virtual(q, managed)) {
        let t = q.targetInfo;
        bail!("unexpected output target={}:{}:{}", t.adapterId.HighPart, t.adapterId.LowPart, t.id);
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn same_saved_layout(saved: &[DISPLAYCONFIG_PATH_INFO], saved_modes: &[DISPLAYCONFIG_MODE_INFO],
    now: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO]) -> bool {
    same_saved_layout_with_managed(saved, saved_modes, now, modes, &[])
}

/// Seven consecutive observations at 250ms spacing include a full 1.5s after
/// the last mismatch. One exact retry after two mismatches; never loop forever.
pub(crate) fn settle_saved_layout(mut observe: impl FnMut() -> Option<bool>, repair: impl FnMut(), wait: impl FnMut()) -> bool {
    let mut repair = Some(repair);
    let mut wait = wait;
    let (mut stable, mut missing) = (0, 0);
    for i in 0..20 {
        match observe() {
            Some(true) => { stable += 1; missing = 0; if stable >= 7 { return true; } }
            Some(false) => {
                stable = 0; missing += 1;
                if missing >= 2 && let Some(mut fix) = repair.take() { fix(); }
            }
            None => { stable = 0; missing = 0; }
        }
        if i < 19 { wait(); }
    }
    false
}

// A strict restore can itself wake an originally inactive target before its mode is verified.
pub(super) fn rollback_covers_targets(live: &[ActiveTargetKey], before: &[ActiveTargetKey], requested: &[ActiveTargetKey]) -> bool {
    live.iter().all(|t| before.contains(t) || requested.contains(t))
}

const LAYOUT_MISMATCH: &str = "原显示器布局不匹配；请在被控机恢复原显示模式后重连 / Restore the original display mode locally, then reconnect";

pub(super) fn recover_visible_layout(
    matches: bool, retire_temporary: bool, may_restore: bool, mut apply: impl FnMut(bool) -> Result<()>,
    mut observe: impl FnMut(bool) -> Option<bool>, mut wait: impl FnMut(),
) -> Result<()> {
    if !retire_temporary && (matches || !may_restore) {
        // A previous helper's SudoVDA output may outlive it by ~3 s; wait for seven good samples without writing.
        if settle_saved_layout(|| observe(false), || {}, &mut wait) { return Ok(()); }
        if matches { bail!("原显示器布局未稳定；未改动当前显示配置 / Original layout unstable; current settings left unchanged"); }
    }
    if !matches && !may_restore { bail!(LAYOUT_MISMATCH); }
    let attempt = apply(false).and_then(|()| {
        if !settle_saved_layout(|| observe(false), || {}, &mut wait) {
            bail!("原显示器布局未稳定恢复 / Original display layout did not stabilize");
        }
        Ok(())
    });
    if let Err(e) = attempt {
        if observe(true) != Some(true) || !settle_saved_layout(|| observe(true), || {}, &mut wait) {
            apply(true).map_err(|rollback| anyhow!("{e:#}; display rollback failed: {rollback:#}"))?;
            if !settle_saved_layout(|| observe(true), || {}, &mut wait) {
                bail!("{e:#}; display rollback did not stabilize");
            }
        }
        return Err(e);
    }
    Ok(())
}

#[test]
fn issue52_passive_recovery_accepts_a_late_stable_match_without_writing() {
    let mut samples = 0;
    recover_visible_layout(false, false, false,
        |_| panic!("passive recovery must not apply or roll back"),
        |_| { samples += 1; Some(samples > 12) }, || {}).unwrap();
    assert_eq!(samples, 19, "three seconds of drift, then seven matching observations");
}

#[test]
fn issue52_passive_recovery_exhausts_its_budget_without_writing() {
    for owned_temp in [false, true] {
        let mut waits = 0;
        let err = recover_visible_layout(false, owned_temp, false,
            |_| panic!("do not retire a temporary display or overwrite the desktop"),
            |_| Some(owned_temp), || waits += 1).unwrap_err();
        assert_eq!(waits, if owned_temp { 0 } else { 19 });
        assert_eq!(err.to_string(), LAYOUT_MISMATCH);
    }
}

fn log_recovery_outputs(stage: &str, paths: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO]) {
    for p in paths {
        if let (Some((_, _, w, h)), Some(s)) = (source_rect(p, modes), target_signal(p, modes)) {
            log!("privacy: {stage} target={} desktop={w}x{h} signal={}x{} @ {}/{}",
                p.targetInfo.id, s.activeSize.cx, s.activeSize.cy, s.vSyncFreq.Numerator, s.vSyncFreq.Denominator);
        }
    }
}

fn apply_exact_layout(operation: &str, paths: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO]) -> Result<()> {
    let rc = set_display_config(Some(paths), Some(modes), SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG);
    log!("privacy: exact {operation} SetDisplayConfig={rc}");
    if rc != ERROR_SUCCESS.0 as i32 { bail!("SetDisplayConfig {operation} failed: {rc}"); }
    Ok(())
}

fn apply_saved_layout(paths: &[DISPLAYCONFIG_PATH_INFO], modes: &[DISPLAYCONFIG_MODE_INFO]) -> bool {
    if paths.is_empty() { return false; }
    let rc = set_display_config(Some(paths), Some(modes), SDC_APPLY | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES);
    log!("privacy: saved fallback SetDisplayConfig={rc}");
    rc == ERROR_SUCCESS.0 as i32
}

/// Restores the physical display layout from `saved_paths`/`saved_modes`, falling
/// back to Windows' CCD database (`SDC_USE_DATABASE_CURRENT`) and then built-in
/// extend/internal topologies so the host can never remain dark.
/// Returns `true` if `SetDisplayConfig` succeeded.
fn restore_display_config(
    saved_paths: Option<&[DISPLAYCONFIG_PATH_INFO]>,
    saved_modes: Option<&[DISPLAYCONFIG_MODE_INFO]>,
) -> bool {
    if let (Some(paths), Some(modes)) = (saved_paths, saved_modes)
        && !paths.is_empty()
    {
        if apply_exact_layout("restore", paths, modes).is_ok() || apply_saved_layout(paths, modes) { return true; }
        log!("privacy: saved SetDisplayConfig restore failed; trying SDC_USE_DATABASE_CURRENT");
    }
    let rc = set_display_config(None, None, SDC_APPLY | SDC_USE_DATABASE_CURRENT);
    if rc == ERROR_SUCCESS.0 as i32 {
        return true;
    }
    log!("privacy: SDC_USE_DATABASE_CURRENT returned {rc}; trying SDC_TOPOLOGY_EXTEND / INTERNAL");
    // Note: SDC_TOPOLOGY_* flags must NOT be combined with SDC_ALLOW_CHANGES (returns ERROR_INVALID_PARAMETER 87).
    let rc_ext = set_display_config(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND);
    if rc_ext == ERROR_SUCCESS.0 as i32 {
        return true;
    }
    let rc_int = set_display_config(None, None, SDC_APPLY | SDC_TOPOLOGY_INTERNAL);
    if rc_int == ERROR_SUCCESS.0 as i32 {
        return true;
    }
    log!("privacy: fallback topology restore returned ext={rc_ext}, int={rc_int}");
    false
}

/// Pure helper: whether `disable` should spawn the background unlock-restore
/// watcher after `SetDisplayConfig` failed on the Winlogon desktop.
pub(crate) fn should_spawn_unlock_restore(restored: bool, had_physical: bool, lock_first: bool) -> bool {
    !restored && had_physical && lock_first
}
