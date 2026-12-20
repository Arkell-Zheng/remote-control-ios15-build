//! Privacy screen (Option A): runs the desktop exclusively on a SudoVDA virtual
//! display while disabling all physical display paths via Windows CCD
//! (`SetDisplayConfig`) and blocking local physical mouse/keyboard input.
//!
//! Security & recovery guarantees:
//! - While enabled, `SetDisplayConfig` is called WITHOUT `SDC_SAVE_TO_DATABASE`
//!   so an unexpected power loss or reboot automatically restores the original
//!   physical topology from Windows' CCD database.
//! - A recovery marker (`privacy-restore.json`) is persisted next to `device.key`
//!   before disabling physical displays; on startup after a crash, physical
//!   displays are restored immediately.
//! - Active turn-off by the controller restores physical displays directly (no lock).
//! - Unexpected disconnect / drop waits `RECONNECT_GRACE` (12 s); if the same
//!   controller does not reconnect in time, Windows is locked (`LockWorkStation`)
//!   FIRST — and confirmed on the lock desktop — BEFORE physical displays are
//!   re-enabled, so bystanders never see the unlocked desktop.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use windows::Win32::Devices::Display::{DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO};

use crate::{
    ccd::{self, query_active_config, same_luid, source_device_name, source_rect},
    desktop_icons,
    i18n::tr,
    log,
    proto::{VdisplayHello, VdisplaySpec},
    vdisplay::{self, DisplayKind, DriverState, VirtualDisplayInfo, VirtualDisplayManager},
};

#[path = "../display.rs"]
mod display;
mod driver;
pub(crate) mod overlay;
mod popout;
mod recovery;
#[cfg(test)]
#[path = "../privacy_popout_tests.rs"]
mod privacy_popout_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
use windows::Win32::{
    Devices::Display::{
        DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL, DISPLAYCONFIG_RATIONAL,
    },
    Foundation::{LUID, POINTL},
    Graphics::Gdi::DISPLAYCONFIG_PATH_ACTIVE,
};
pub(crate) use driver::{
    ResuppressAction, ResuppressError, Resuppression, choose_virtual_spec, confirmed_handoff_source,
    confirmed_headless, physical_output_ready, confirmed_private_sibling, confirmed_private_source,
    is_headless_placeholder_path, only_managed_virtual_outputs, pick_privacy_virtual_display,
};
#[cfg(test)]
use driver::{
    ActiveTargetKey, confirm_or_suppress, confirmed_private_path, distinct_desktops,
    extra_is_restored, private_sibling_path, select_active_virtual_display,
};
use driver::{
    InputBlocker, collect_active_targets, ensure_private_output, independent_source,
    lock_workstation_and_wait, primary_physical_spec, privacy_path_index,
    private_virtual_metrics, virtual_output,
};
#[cfg(test)]
use driver::path_is_virtual;
pub(crate) use popout::{
    LayoutNotReady, PrivatePopoutNeedsGrant, begin_privacy_switch,
    evaluate_create_display_policy, should_cancel_grace,
};
use popout::pending_source;
pub use recovery::recovery_path;
pub(crate) use recovery::{physical_recovery_snapshot, should_spawn_unlock_restore};
#[cfg(test)]
pub(crate) use {
    driver::needs_privacy_reapply_after_sibling_close,
    popout::private_sibling_allowed,
    recovery::{original_physical_visible, same_saved_layout_with_managed, settle_saved_layout},
};
#[cfg(test)]
use recovery::{
    check_saved_layout, recover_visible_layout, rollback_covers_targets, same_saved_layout,
};
use recovery::{RecoveryMarker, boot_id, structs_to_hex, target_signal};

#[derive(Clone, Copy)]
pub(crate) enum PrivacyRequest { Manual, Automatic }

/// Grace period after an unexpected disconnect before locking & restoring physical displays.
pub const RECONNECT_GRACE: Duration = Duration::from_secs(12);
/// Shorter grace period when QUIC already waited `IDLE_TIMEOUT` (10 s) to detect silence.
pub const TIMEOUT_RECONNECT_GRACE: Duration = Duration::from_secs(4);

/// A saved custom size without permission to auto-create a headless display.
/// Older hosts ignore this mode (like 0); the Hello wire layout is unchanged.
pub(crate) const PRIVACY_CUSTOM_ONLY: u8 = 3;

pub(crate) fn preferred_spec(hello: &VdisplayHello) -> Option<VdisplaySpec> {
    match hello.auto_mode {
        1 => Some(hello.auto_spec),
        2 | PRIVACY_CUSTOM_ONLY => Some(hello.saved_spec),
        _ => None,
    }
}

const RESUPPRESS_WINDOW: Duration = Duration::from_secs(60);
const MAX_RESUPPRESSIONS_PER_WINDOW: usize = 3;

#[derive(Default)]
struct ResuppressBudget {
    writes: Vec<Instant>,
}

impl ResuppressBudget {
    fn prune(&mut self, now: Instant) {
        self.writes.retain(|&t| now.saturating_duration_since(t) < RESUPPRESS_WINDOW);
    }

    fn remaining(&mut self, now: Instant) -> usize {
        self.prune(now);
        MAX_RESUPPRESSIONS_PER_WINDOW.saturating_sub(self.writes.len())
    }

    fn try_consume(&mut self, now: Instant) -> bool {
        self.prune(now);
        if self.writes.len() >= MAX_RESUPPRESSIONS_PER_WINDOW {
            return false;
        }
        self.writes.push(now);
        true
    }
}

struct ActivePrivacy {
    /// Only this live primary connection can sponsor private secondary windows.
    popout_parent: Option<(iroh::endpoint::Connection, String)>,
    owner_peer_id: String,
    had_physical: bool,
    target_vdisp_id: String,
    target_device_path: Option<String>,
    // Prior source stays protected until the new exact capture opens (or the old session ends).
    handoff: Option<(String, Weak<AtomicBool>)>,
    created_vdisp_id: Option<String>,
    saved_paths: Vec<(DISPLAYCONFIG_PATH_INFO, Option<String>)>,
    saved_modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    icon_snap: Option<desktop_icons::Snapshot>,
    auto_guard_pause: Option<desktop_icons::AutoGuardPause>,
    input_blocker: Option<InputBlocker>,
    overlay_guard: Option<overlay::OverlayGuard>,
    lock_failed: bool,
    resuppress_budget: ResuppressBudget,
}

pub(crate) const RESTORE_INCOMPLETE: &[u8] = b"privacy display restore incomplete";

pub(crate) fn restore_incomplete() -> &'static str {
    tr("屏幕布局尚未恢复，远程画面已停止；请重新连接以重试",
       "Display restore incomplete. Remote video stopped; reconnect to retry")
}

#[derive(Clone)]
struct PendingRestore {
    owner: Option<String>, // None only for recovery after a process restart.
    target: Option<String>,
    lock_first: bool,
    keep_extra: Option<Vec<(String, bool)>>, // active user-created displays, remembered across in-process retries
}

impl ActivePrivacy {
    // Never carry the previous device identity across a handoff, even if a
    // self-healed display reuses the same slot GUID and its path is unavailable.
    fn bind_target(&mut self, target: &VirtualDisplayInfo, device_path: Option<String>) {
        self.target_vdisp_id.clone_from(&target.id);
        self.target_device_path = device_path;
    }

    fn remember_recovery_device(&mut self, peer: &str, id: &str, device: &str) {
        if self.owner_peer_id == peer && self.target_vdisp_id == id && self.target_device_path.is_none() {
            self.target_device_path = Some(device.to_owned());
        }
    }

    fn retiring_target(&self) -> Option<&str> { pending_source(self.handoff.as_ref()) }
}

pub(crate) struct Inner {
    recovery_file: PathBuf,
    service: bool,
    vdisplay: Option<VirtualDisplayManager>,
    op_lock: Mutex<()>,
    state: Mutex<Option<ActivePrivacy>>,
    recovery: Mutex<Option<PendingRestore>>,
    pending_lock_peer: Mutex<Option<String>>,
    // Distinct from timers: arming a grace period must not cancel an explicit disconnect.
    session_gen: AtomicU64,
    grace_gen: AtomicU64,
    recovery_gen: AtomicU64,
    overlay_mode: AtomicBool,
}

#[derive(Debug)]
struct PrivacyUnavailable(String);

impl std::error::Error for PrivacyUnavailable {}

impl std::fmt::Display for PrivacyUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}

#[derive(Clone)]
pub struct PrivacyController {
    inner: Arc<Inner>,
}

impl PrivacyController {
    pub fn new(key_path: PathBuf, service: bool, vdisplay: Option<VirtualDisplayManager>) -> Self {
        let recovery_file = recovery_path(&key_path);
        let ctrl = Self {
            inner: Arc::new(Inner {
                recovery_file,
                service,
                vdisplay,
                op_lock: Mutex::new(()),
                state: Mutex::new(None),
                recovery: Mutex::new(None),
                pending_lock_peer: Mutex::new(None),
                session_gen: AtomicU64::new(0),
                grace_gen: AtomicU64::new(0),
                recovery_gen: AtomicU64::new(0),
                overlay_mode: AtomicBool::new(false),
            }),
        };
        if let Some(vd) = &ctrl.inner.vdisplay { vd.bind_display_gate(Arc::downgrade(&ctrl.inner)); }
        if !cfg!(test) {
            if ctrl.inner.recovery_file.exists() {
                *ctrl.inner.recovery.lock().unwrap() = Some(PendingRestore {
                    owner: None,
                    target: None,
                    lock_first: true,
                    keep_extra: None,
                });
            }
            let bg = ctrl.clone();
            if let Err(e) = thread::Builder::new().name("rc-privacy-init".into()).spawn(move || bg.initialize()) {
                log!("privacy: could not start recovery: {e:#}");
            }
        }
        ctrl
    }

    fn initialize(&self) {
        let _op = self.inner.op_lock.lock().unwrap();
        if self.inner.state.lock().unwrap().is_none() && self.inner.recovery_file.exists() {
            if let Err(e) = self.recover_from_marker(false, true) {
                self.mark_restore_pending(None, None, true);
                log!("privacy: retained recovery file {}: {e:#}", self.inner.recovery_file.display());
            }
        }
        let file = self.pending_icons_file();
        if let Some(icons) = self.restore_idle_dpi_locked() {
            desktop_icons::schedule_restore_when_unlocked_persisted(Some(icons), true, Some(file));
        } else if !self.is_active() {
            desktop_icons::resume_pending_from_disk(&file);
        }
    }

    pub fn set_overlay_mode(&self, on: bool) {
        self.inner.overlay_mode.store(on, Ordering::Relaxed);
    }

    pub fn overlay_mode(&self) -> bool {
        self.inner.overlay_mode.load(Ordering::Relaxed)
    }

    pub fn is_overlay_active(&self) -> bool {
        self.inner
            .state
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|a| a.overlay_guard.is_some())
    }

    pub fn overlay_alive(&self) -> bool {
        self.inner
            .state
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|a| a.overlay_guard.as_ref().is_some_and(overlay::OverlayGuard::is_alive))
    }

    /// Immediately tears down an active overlay privacy session when protection
    /// is lost (e.g. Winlogon/UAC secure desktop switch or overlay process exit).
    pub fn disable_overlay_on_break(&self, reason: &str) {
        let _op = self.inner.op_lock.lock().unwrap();
        let active = {
            let mut st = self.inner.state.lock().unwrap();
            if st.as_ref().is_some_and(|a| a.overlay_guard.is_some()) {
                st.take()
            } else {
                None
            }
        };
        if let Some(mut a) = active {
            log!("privacy: overlay protection broken ({reason}); stopping overlay and input blocker");
            self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
            self.inner.session_gen.fetch_add(1, Ordering::SeqCst);
            drop(a.input_blocker.take());
            if let Some(mut guard) = a.overlay_guard.take() {
                guard.stop();
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.inner.state.lock().unwrap().is_some() || self.is_recovering()
    }

    // Only the active controller may interrupt its own privacy session.
    // A detached session or unfinished restoration has no safe handoff.
    #[cfg(windows)]
    pub(crate) fn blocks_remote_update(&self, controller: Option<&str>) -> bool {
        self.inner.state.lock().unwrap().as_ref()
            .is_some_and(|s| Some(s.owner_peer_id.as_str()) != controller)
            || self.is_recovering()
    }

    pub(crate) fn is_recovering(&self) -> bool {
        self.inner.recovery.lock().unwrap().is_some()
    }

    fn mark_restore_pending(&self, owner: Option<String>, target: Option<String>, lock_first: bool) {
        self.inner.session_gen.fetch_add(1, Ordering::SeqCst);
        *self.inner.recovery.lock().unwrap() = Some(PendingRestore { owner, target, lock_first, keep_extra: None });
        crate::host::stop_desktops_for_recovery();
        if lock_first { self.watch_recovery_on_unlock(); }
    }

    /// Transfers active/pending privacy ownership during an authorized desktop takeover.
    pub(crate) fn transfer_owner(&self, from: &str, to: &str, to_name: &str) {
        if from == to { return; }
        let _op = self.inner.op_lock.lock().unwrap();
        let mut active_changed = false;
        if let Some(a) = self.inner.state.lock().unwrap().as_mut()
            && a.owner_peer_id == from {
            // A private window's invitation belongs to its original live connection.
            if a.popout_parent.take().is_some() { crate::host::close_private_popouts(); }
            a.owner_peer_id = to.to_owned();
            active_changed = true;
        }
        let mut recovery_changed = false;
        if let Some(p) = self.inner.recovery.lock().unwrap().as_mut()
            && p.owner.as_deref() == Some(from) {
            p.owner = Some(to.to_owned());
            // The old unlock watcher must not do owned teardown on the successor's journal.
            // Keep the journal for prepare_primary's passive retry or explicit local recovery.
            self.inner.recovery_gen.fetch_add(1, Ordering::SeqCst);
            recovery_changed = true;
        }
        if active_changed || recovery_changed {
            self.inner.session_gen.fetch_add(1, Ordering::SeqCst);
        }
        let mut pending = self.inner.pending_lock_peer.lock().unwrap();
        let idle_changed = pending.as_deref() == Some(from);
        if idle_changed { *pending = None; }
        if active_changed || idle_changed {
            self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
        }
        if let Some(vd) = &self.inner.vdisplay {
            vd.transfer_owner(from, to, to_name);
        }
    }

    /// A new authenticated primary may retry its own interrupted restore. No
    /// desktop producer starts until restoration has been positively verified.
    pub(crate) fn prepare_primary(&self, peer: &str, trusted: bool) -> Result<bool> {
        let _op = self.inner.op_lock.lock().unwrap();
        let pending = self.inner.recovery.lock().unwrap().clone();
        if let Some(p) = pending {
            if !trusted || p.owner.as_deref().is_some_and(|id| id != peer) {
                bail!("{}", restore_incomplete());
            }
            self.recover_from_marker(p.lock_first, true)
                .map_err(|e| anyhow!("{}: {e:#}", restore_incomplete()))?;
        }
        if self.inner.state.lock().unwrap().as_ref().is_some_and(|a| a.owner_peer_id != peer) {
            bail!("{}", tr("另一台设备正在使用隐私屏", "Privacy screen belongs to a different controller"));
        }
        // Do not supersede a queued disconnect until handoff has succeeded.
        let prepared = |active| {
            self.inner.session_gen.fetch_add(1, Ordering::SeqCst);
            Ok(active)
        };
        if !self.on_peer_connected(peer) {
            return prepared(false);
        }
        if self.is_overlay_active() {
            if self.overlay_alive() && crate::desktop::user_desktop_shown() {
                return prepared(true);
            }
            log!("privacy: overlay not active or desktop switched on reconnect; disabling overlay privacy");
            self.disable_locked(false)?;
            bail!(
                "{}",
                tr(
                    "黑屏遮罩兼容模式已因桌面切换或遮罩退出而关闭，请重新连接",
                    "Black-screen overlay mode ended due to desktop switch or overlay exit. Please reconnect."
                )
            );
        }
        let Some(vd) = self.inner.vdisplay.clone() else {
            return prepared(true);
        };
        let Some(target_id) = self
            .inner
            .state
            .lock()
            .unwrap()
            .as_ref()
            .map(|a| a.target_vdisp_id.clone())
        else {
            return prepared(false);
        };
        if confirmed_private_source(&vd, &target_id).is_ok() {
            return prepared(true);
        }
        log!("privacy: active virtual display {target_id} missing on reconnect; reconciling");
        let _ = vd.reconcile_displays_now(false);
        if confirmed_private_source(&vd, &target_id).is_ok() {
            self.refresh_reconciled_target_device_path(&vd, &target_id);
            return prepared(true);
        }
        if vd.driver_state(true) == DriverState::Installed {
            let heal_snap = self.inner.state.lock().unwrap().as_ref().map(|a| {
                (
                    a.had_physical,
                    a.created_vdisp_id.clone(),
                    a.saved_paths.clone(),
                    a.saved_modes.clone(),
                    a.icon_snap.clone(),
                )
            });
            if let Some((had_physical, old_created_id, saved_paths, saved_modes, icon_snap)) = heal_snap
                && self.try_self_heal_active_privacy(
                    &vd,
                    peer,
                    &target_id,
                    had_physical,
                    old_created_id.as_deref(),
                    &saved_paths,
                    &saved_modes,
                    &icon_snap,
                )
            {
                return prepared(true);
            }
        }
        log!("privacy: could not recover virtual display {target_id} on reconnect; disabling privacy screen");
        self.disable_locked(true)?;
        bail!(
            "{}",
            tr(
                "隐私虚拟屏已异常断开，已恢复原显示器并锁屏，请重新连接",
                "Private virtual display disconnected unexpectedly; original displays restored and workstation locked. Please reconnect."
            )
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn try_self_heal_active_privacy(
        &self,
        vd: &VirtualDisplayManager,
        peer_id: &str,
        old_target_id: &str,
        had_physical: bool,
        old_created_id: Option<&str>,
        saved: &[(DISPLAYCONFIG_PATH_INFO, Option<String>)],
        saved_modes: &[DISPLAYCONFIG_MODE_INFO],
        icon_snap: &Option<desktop_icons::Snapshot>,
    ) -> bool {
        let (saved_paths, path_device_paths): (Vec<_>, Vec<_>) = saved.iter().cloned().unzip();
        // Preserve the original boot evidence even if querying the registry now fails.
        let original = match self.read_recovery_marker() {
            Ok(Some(marker)) => marker,
            Ok(None) => return false,
            Err(e) => { log!("privacy: could not read the original recovery record: {e:#}"); return false; }
        };
        let _ = crate::desktop::follow();
        let Ok((live_paths, _)) = query_active_config() else {
            return false;
        };
        let existing_vdisps = vd.list();
        let active_targets = collect_active_targets(&live_paths);
        let (new_target_vd, new_created_id) =
            if let Some(existing) = pick_privacy_virtual_display(&existing_vdisps, &active_targets, peer_id, |_| true).cloned() {
                let kept_created = old_created_id
                    .filter(|id| id.eq_ignore_ascii_case(&existing.id))
                    .map(str::to_owned);
                (existing, kept_created)
            } else {
                let phys_paths: Vec<&DISPLAYCONFIG_PATH_INFO> = saved_paths
                    .iter()
                    .filter(|p| !virtual_output(p, &existing_vdisps) && !is_headless_placeholder_path(p))
                    .collect();
                let primary_spec = primary_physical_spec(&phys_paths, saved_modes);
                let (width, height, hz) = choose_virtual_spec(primary_spec.0, primary_spec.1, primary_spec.2);
                let Ok(info) = vd.add_remote_with_options(peer_id, "", DisplayKind::Temporary, width, height, hz, primary_spec.3, false) else {
                    return false;
                };
                let id = info.id.clone();
                (info, Some(id))
            };
        if let Err(e) = ensure_private_output(vd, &new_target_vd.id, had_physical, saved) {
            log!("privacy: self-heal could not confirm target isolation: {e:#}");
            if let Some(cid) = &new_created_id {
                let _ = vd.close_privacy_temporary_if_present(cid);
            }
            return false;
        }
        let device_path = ccd::target_device_path(new_target_vd.adapter_luid, new_target_vd.target_id);
        let marker = RecoveryMarker {
            version: 1,
            had_physical,
            created_vdisp_id: new_created_id.clone(),
            paths_hex: structs_to_hex(&saved_paths),
            boot_id: original.boot_id,
            path_device_paths,
            modes_hex: structs_to_hex(saved_modes),
            icon_snap: icon_snap.clone(),
        };
        if let Err(e) = serde_json::to_vec(&marker)
            .map_err(anyhow::Error::from)
            .and_then(|json| crate::store::write_atomic(&self.inner.recovery_file, &json))
        {
            log!("privacy: self-heal failed to update recovery marker: {e:#}");
            if let Some(cid) = &new_created_id {
                let _ = vd.close_privacy_temporary_if_present(cid);
            }
            return false;
        }
        if let Some(a) = self.inner.state.lock().unwrap().as_mut() {
            a.bind_target(&new_target_vd, device_path);
            a.created_vdisp_id = new_created_id;
            a.handoff = None;
            a.popout_parent = None;
        }
        log!("privacy: self-healed active virtual display {old_target_id} -> {}", new_target_vd.id);
        true
    }

    fn refresh_reconciled_target_device_path(&self, vd: &VirtualDisplayManager, target_id: &str) {
        let device_path = vd.list().into_iter()
            .find(|d| d.id == target_id && d.expires_at.is_none())
            .and_then(|d| ccd::target_device_path(d.adapter_luid, d.target_id));
        if let Some(a) = self.inner.state.lock().unwrap().as_mut()
            && a.target_vdisp_id == target_id
        {
            a.target_device_path = device_path;
        }
    }

    // A rollback or a rejected owner is not evidence that the old capture is still authorized.
    pub(crate) fn resume_failed_enable(&self, err: &anyhow::Error, fence: &crate::video_tx::OutputFence,
        blocked: u64, before: &crate::proto::MonitorDesc, observe: impl FnOnce() -> Option<crate::proto::MonitorDesc>) {
        if err.is::<PrivacyUnavailable>() && let Ok(_op) = self.inner.op_lock.try_lock() && !self.is_active() {
            // A recycled GDI name alone does not identify the original physical monitor.
            fence.resume_verified(blocked, !before.id.is_empty() && before.id != before.name && observe().as_ref() == Some(before));
        }
    }

    /// Turns privacy screen ON: ensures 1 SudoVDA virtual display exists, saves
    /// the physical display layout + desktop icons + recovery marker, disables
    /// all physical display paths via `SetDisplayConfig`, and blocks local input.
    /// Returns the protected target, or None if a manual request found only virtual outputs.
    pub fn enable(&self, peer_id: &str, peer_name: &str, preferred: Option<VdisplaySpec>, request: PrivacyRequest, close_detached: impl FnOnce()) -> Result<Option<String>> {
        self.enable_inner(None, peer_id, peer_name, preferred, request, close_detached)
    }

    pub(crate) fn enable_for_session(&self, session_id: usize, peer_id: &str, peer_name: &str, preferred: Option<VdisplaySpec>, request: PrivacyRequest, close_detached: impl FnOnce()) -> Result<Option<String>> {
        self.enable_inner(Some(session_id), peer_id, peer_name, preferred, request, close_detached)
    }

    fn enable_inner(&self, session_id: Option<usize>, peer_id: &str, peer_name: &str, preferred: Option<VdisplaySpec>, request: PrivacyRequest, close_detached: impl FnOnce()) -> Result<Option<String>> {
        let _op = self.inner.op_lock.lock().unwrap();
        if let Some(sid) = session_id
            && (crate::sessions::is_taken_over_id(sid) || !crate::host::unique_primary(peer_id, sid))
        {
            bail!("{}", tr("会话已结束，已取消开启隐私屏", "Session ended; cancelled enabling privacy screen"));
        }
        if self.inner.recovery.lock().unwrap().is_some() { bail!("{}", restore_incomplete()); }
        let existing_active = {
            let st = self.inner.state.lock().unwrap();
            match st.as_ref() {
                Some(active) if active.owner_peer_id == peer_id => Some((
                    active.overlay_guard.is_some(),
                    active.target_vdisp_id.clone(),
                )),
                Some(_) => bail!(
                    "{}",
                    tr("另一台设备正在使用隐私屏", "Privacy screen is already active for another controller")
                ),
                None => None,
            }
        };
        if let Some((is_overlay, target_id)) = existing_active {
            let reenabled = |id| {
                self.inner.session_gen.fetch_add(1, Ordering::SeqCst);
                Ok(Some(id))
            };
            // Cancel any pending grace timer if re-enabled.
            self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
            if is_overlay {
                if self.overlay_alive() && crate::desktop::user_desktop_shown() {
                    return reenabled(String::new());
                }
                log!("privacy: overlay exited or desktop switched on enable; disabling");
                self.disable_locked(false)?;
                bail!(
                    "{}",
                    tr(
                        "黑屏遮罩窗口已失效，已关闭隐私屏，请重试",
                        "Black-screen overlay is no longer active; privacy screen was turned off. Please retry."
                    )
                );
            }
            if let Some(vd) = &self.inner.vdisplay
                && confirmed_private_source(vd, &target_id).is_err()
            {
                log!("privacy: active virtual display {target_id} missing on enable; reconciling");
                let _ = vd.reconcile_displays_now(false);
                if confirmed_private_source(vd, &target_id).is_ok() {
                    self.refresh_reconciled_target_device_path(vd, &target_id);
                    return reenabled(target_id);
                }
                if vd.driver_state(true) == DriverState::Installed {
                    let heal_snap = self.inner.state.lock().unwrap().as_ref().map(|a| {
                        (
                            a.had_physical,
                            a.created_vdisp_id.clone(),
                            a.saved_paths.clone(),
                            a.saved_modes.clone(),
                            a.icon_snap.clone(),
                        )
                    });
                    if let Some((had_physical, old_created_id, saved_paths, saved_modes, icon_snap)) = heal_snap
                        && self.try_self_heal_active_privacy(
                            vd,
                            peer_id,
                            &target_id,
                            had_physical,
                            old_created_id.as_deref(),
                            &saved_paths,
                            &saved_modes,
                            &icon_snap,
                        )
                    {
                        let healed_id = self.inner.state.lock().unwrap()
                            .as_ref()
                            .map(|a| a.target_vdisp_id.clone())
                            .unwrap_or(target_id);
                        return reenabled(healed_id);
                    }
                }
                log!("privacy: could not recover virtual display {target_id} on enable; disabling privacy screen");
                self.disable_locked(true)?;
                bail!(
                    "{}",
                    tr(
                        "隐私虚拟屏已异常断开，已恢复原显示器并锁屏，请重新连接",
                        "Private virtual display disconnected unexpectedly; original displays restored and workstation locked. Please reconnect."
                    )
                );
            }
            return reenabled(target_id);
        }

        // A previous failed restore owns its snapshot until it succeeds. Never
        // replace it with a photograph of the partially restored desktop.
        if let Err(e) = self.recover_if_needed(false) {
            self.mark_restore_pending(None, None, true);
            return Err(anyhow!("{}: {e:#}", restore_incomplete()));
        }

        if self.overlay_mode() {
            if !crate::desktop::user_desktop_shown() {
                bail!(PrivacyUnavailable(tr(
                    "黑屏遮罩兼容模式仅在已解锁的桌面会话中可用（不支持锁屏或 UAC 安全桌面）",
                    "Black-screen overlay compatibility mode is only available on an unlocked user desktop (not lock screen or UAC)",
                ).to_owned()));
            }
            close_detached();
            let guard = overlay::OverlayGuard::start(self.inner.service).map_err(|e| {
                PrivacyUnavailable(format!(
                    "{} ({e:#})",
                    tr("无法启动黑屏遮罩兼容模式", "Failed to start black-screen overlay compatibility mode")
                ))
            })?;
            let blocker = InputBlocker::start();
            self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
            self.inner.session_gen.fetch_add(1, Ordering::SeqCst);
            *self.inner.state.lock().unwrap() = Some(ActivePrivacy {
                popout_parent: None,
                owner_peer_id: peer_id.to_string(),
                had_physical: false,
                target_vdisp_id: String::new(),
                target_device_path: None,
                handoff: None,
                created_vdisp_id: None,
                saved_paths: Vec::new(),
                saved_modes: Vec::new(),
                icon_snap: None,
                auto_guard_pause: None,
                input_blocker: blocker,
                overlay_guard: Some(guard),
                lock_failed: false,
                resuppress_budget: ResuppressBudget::default(),
            });
            log!("privacy: enabled (black-screen overlay compatibility mode)");
            return Ok(Some(String::new()));
        }

        let Some(vd) = &self.inner.vdisplay else {
            bail!(PrivacyUnavailable(tr("当前模式不支持虚拟屏与隐私屏", "Virtual display manager is unavailable in this mode").to_owned()));
        };
        if vd.driver_state(true) != DriverState::Installed {
            bail!(PrivacyUnavailable(format!(
                "{}。{}",
                tr(
                    "需要先安装虚拟屏驱动（SudoVDA）才能开启隐私屏",
                    "Install the virtual display driver (SudoVDA) first to enable privacy screen",
                ),
                driver::overlay_compat_hint()
            )));
        }

        // Query the current input desktop, before closing any existing windows.
        crate::desktop::follow()?;
        if !begin_privacy_switch(request, || {
            vd.with_stable_topology(|| {
                let (paths, _) = query_active_config()?;
                Ok(only_managed_virtual_outputs(&paths, &vd.list()))
            })
        }, close_detached)? { return Ok(None); }

        // 1. Capture current desktop icons BEFORE changing anything, then pause
        //    vdisplay's automatic icon guard so privacy owns the full icon lifecycle.
        let icon_snap = desktop_icons::capture_now();
        let auto_guard_pause = desktop_icons::pause_auto_guard();

        // Reconcile virtual displays under `vd.op_lock` BEFORE querying topology:
        // - Serializes behind any in-flight `vdisplay-restore` or attach operation.
        // - No-ops in <0.2 ms when all displays already match Windows CCD.
        // - Restores missing/CCD-inactive persistent displays and prunes dead ghosts.
        match vd.reconcile_displays_now(true) {
            Ok(rep) if rep.changed() => {
                log!("privacy: reconciled virtual displays before enable: {rep:?}");
            }
            Ok(_) => {}
            Err(e) => {
                log!("privacy: reconcile before enable failed: {e:#}");
            }
        }

        let (saved_paths, saved_modes) = query_active_config()?;
        let existing_vdisps = vd.list();
        let active_targets = collect_active_targets(&saved_paths);

        let phys_paths: Vec<&DISPLAYCONFIG_PATH_INFO> = saved_paths
            .iter()
            .filter(|p| !virtual_output(p, &existing_vdisps) && !is_headless_placeholder_path(p))
            .collect();
        let had_physical = !phys_paths.is_empty();
        for p in &phys_paths {
            if source_rect(p, &saved_modes).is_none() || target_signal(p, &saved_modes).is_none() {
                bail!("target={}:{}:{}: missing physical source geometry or signal timing, not entering privacy mode",
                    p.targetInfo.adapterId.HighPart, p.targetInfo.adapterId.LowPart, p.targetInfo.id);
            }
        }
        let primary_spec = primary_physical_spec(&phys_paths, &saved_modes);
        // Bind physical identities before the driver can recycle a CCD target.
        let path_device_paths: Vec<_> = phys_paths.iter().map(|p|
            ccd::target_device_path(p.targetInfo.adapterId, p.targetInfo.id)).collect();

        // Reuse an existing usable virtual display (preferring one that matches
        // `preferred`, falling back to any active owned/local virtual display) so
        // privacy mode never creates an extra temporary screen when one exists.
        let (target_vd, created_vdisp_id) =
            if let Some(existing) = pick_privacy_virtual_display(&existing_vdisps, &active_targets, peer_id, |v| {
                preferred.is_none_or(|spec| saved_paths.iter().find(|p| {
                    same_luid(p.targetInfo.adapterId, v.adapter_luid) && p.targetInfo.id == v.target_id
                }).is_some_and(|p| {
                    source_device_name(p).is_some_and(|name| vdisplay::active_mode_matches(&name, spec))
                        && (spec.dpi_percent == 0 || ccd::query_monitor_dpi(
                            p.sourceInfo.adapterId, p.sourceInfo.id) == Some(spec.dpi_percent))
                }))
            }).cloned() {
                (existing, None)
            } else {
                let spec = preferred.unwrap_or_else(|| {
                    let (width, height, hz) = choose_virtual_spec(primary_spec.0, primary_spec.1, primary_spec.2);
                    VdisplaySpec { width, height, hz, dpi_percent: primary_spec.3 }
                });
                let info = vd.prepare_private_display(peer_id, peer_name, spec)?;
                let id = info.id.clone();
                (info, Some(id))
            };

        // 3. Persist recovery marker BEFORE disabling physical monitors.
        let (saved_paths, saved_modes) = physical_recovery_snapshot(&saved_paths, &saved_modes, &existing_vdisps);
        let saved: Vec<_> = saved_paths.iter().copied().zip(path_device_paths.iter().cloned()).collect();
        let marker = RecoveryMarker {
            version: 1,
            had_physical,
            created_vdisp_id: created_vdisp_id.clone(),
            boot_id: boot_id(),
            path_device_paths,
            paths_hex: structs_to_hex(&saved_paths),
            modes_hex: structs_to_hex(&saved_modes),
            icon_snap: icon_snap.clone(),
        };
        if let Err(e) = serde_json::to_vec(&marker).map_err(anyhow::Error::from)
            .and_then(|json| crate::store::write_atomic(&self.inner.recovery_file, &json))
        {
            if let Some(cid) = &created_vdisp_id { let _ = vd.close_by_id_if_present(cid, false); }
            return Err(e.context("无法保存隐私屏布局恢复记录 / Could not save display recovery data"));
        }

        // 4. Disable physical displays via CCD (without SDC_SAVE_TO_DATABASE).
        // Windows can assign a different source (and scale) when promoting this
        // target to primary. Preserve the user's live virtual scale, not its
        // creation-time cache or the physical panel's DPI.
        let reused = created_vdisp_id.is_none();
        let wanted_dpi = if reused && !had_physical {
            None
        } else if reused {
            vd.with_stable_topology(|| {
                let (paths, _) = query_active_config()?;
                let p = &paths[privacy_path_index(&paths, &target_vd)?];
                if !independent_source(&paths, p) { return Ok(None); }
                Ok(ccd::query_monitor_dpi(p.sourceInfo.adapterId, p.sourceInfo.id))
            }).ok().flatten()
        } else {
            Some(preferred.map_or(primary_spec.3, |s| s.dpi_percent)).filter(|dpi| *dpi != 0)
        };
        {
            let _ = crate::desktop::follow();
            if let Err(e) = ensure_private_output(vd, &target_vd.id, had_physical, &saved) {
                // Even a failed topology change can leave Windows part-way through it.
                // Verify before discarding the only copy of the pre-privacy layout.
                if let Err(restore_err) = self.restore_after_privacy(had_physical, &saved_paths, &saved_modes, created_vdisp_id.as_deref()) {
                    self.mark_restore_pending(Some(peer_id.to_owned()), Some(target_vd.id.clone()), false);
                    bail!("{}: {e:#}; {restore_err:#}", restore_incomplete());
                }
                if let Err(cleanup) = self.clear_recovery_file() {
                    self.mark_restore_pending(Some(peer_id.to_owned()), None, false);
                    return Err(cleanup);
                }
                drop(auto_guard_pause);
                desktop_icons::schedule_restore_when_unlocked(icon_snap, true);
                return Err(e);
            }
        }
        let target_device_path = ccd::target_device_path(target_vd.adapter_luid, target_vd.target_id);
        let metrics = private_virtual_metrics(vd, &target_vd, wanted_dpi, reused);
        if had_physical && metrics == Some((primary_spec.0, primary_spec.1, primary_spec.3))
        {
            // Keep icons in their original grid cells only if their scale and geometry still match.
            desktop_icons::schedule_restore_when_unlocked(icon_snap.clone(), false);
        }

        // 5. Block physical local mouse & keyboard while allowing injected remote input.
        let blocker = InputBlocker::start();
        self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
        let target_id = target_vd.id.clone();
        self.inner.session_gen.fetch_add(1, Ordering::SeqCst);
        *self.inner.state.lock().unwrap() = Some(ActivePrivacy {
            popout_parent: None,
            owner_peer_id: peer_id.to_string(),
            had_physical,
            target_vdisp_id: target_id.clone(),
            target_device_path,
            handoff: None,
            created_vdisp_id,
            saved_paths: saved,
            saved_modes,
            icon_snap,
            auto_guard_pause: Some(auto_guard_pause),
            input_blocker: blocker,
            overlay_guard: None,
            lock_failed: false,
            resuppress_budget: ResuppressBudget::default(),
        });
        log!(
            "privacy: enabled (virtual={} {}, primary={}x{}@{}Hz dpi={}%, had_physical={had_physical})",
            target_vd.device_name,
            target_vd.id,
            primary_spec.0,
            primary_spec.1,
            primary_spec.2,
            primary_spec.3
        );
        Ok(Some(target_id))
    }

    fn resuppress_budget_remaining(&self, peer: &str, id: &str) -> usize {
        let mut state = self.inner.state.lock().unwrap();
        state.as_mut()
            .filter(|a| a.owner_peer_id == peer && a.target_vdisp_id == id)
            .map_or(0, |a| a.resuppress_budget.remaining(Instant::now()))
    }

    // Called by the primary capture thread while its output fence is held.
    // Never acquire Selection here: restore and primary handoff use the reverse order.
    pub(crate) fn try_resuppress_bounced_physical(&self, seq: u64, peer: &str, id: &str,
        deadline: Instant, may_write: bool, current: impl Fn() -> bool) -> Result<Resuppression> {
        // The caller checks its exact connection, privacy session generation and output fence.
        let vd = self.inner.vdisplay.as_ref().ok_or(LayoutNotReady)?;
        let original = vd.list().into_iter().find(|d| d.id == id && d.expires_at.is_none()
            && !matches!(&d.source, vdisplay::DisplaySource::Remote { peer_id, .. } if peer_id != peer));
        // Debounce without holding either display lock. A replacement or an
        // intentional switch while we wait must not inherit this repair.
        thread::sleep(Duration::from_millis(180).min(deadline.saturating_duration_since(Instant::now())));
        let _op = self.inner.op_lock.try_lock().map_err(|_| LayoutNotReady)?;
        if self.is_recovering() || !current() {
            return Err(LayoutNotReady.into());
        }
        let (saved, target_device_path) = {
            let state = self.inner.state.lock().unwrap();
            let active = state.as_ref().ok_or(LayoutNotReady)?;
            if active.owner_peer_id != peer || active.target_vdisp_id != id
                || active.lock_failed || active.retiring_target().is_some() {
                return Err(LayoutNotReady.into());
            }
            (active.saved_paths.clone(), active.target_device_path.clone())
        };
        crate::host::rebind_private_popouts();
        let result = vd.with_stable_topology(|| {
            let original = original.ok_or_else(|| anyhow::Error::new(driver::ResuppressError::new(
                driver::ResuppressFailure::TargetChanged,
                anyhow!("privacy target no longer registered"),
            )))?;
            crate::desktop::follow().map_err(|e| anyhow::Error::new(driver::ResuppressError::new(
                driver::ResuppressFailure::DriverOrQuery,
                e,
            )))?;
            if Instant::now() >= deadline {
                // The debounce itself can consume the last of the original window.
                // A safe timeout is not a reason to lock and restore the workstation.
                driver::confirmed_recovery_source(vd, &original, false, target_device_path.as_deref())?;
                return Ok(None);
            }
            driver::resuppress_bounced_physical(
                vd,
                original,
                target_device_path.as_deref(),
                &saved,
                may_write,
                || current() && Instant::now() < deadline,
                || {
                    let mut state = self.inner.state.lock().unwrap();
                    state.as_mut().is_some_and(|a| {
                        a.owner_peer_id == peer && a.target_vdisp_id == id
                            && !a.lock_failed && a.retiring_target().is_none()
                            && a.resuppress_budget.try_consume(Instant::now())
                    })
                },
            ).map(Some)
        });
        match result {
            Ok(Some(outcome)) => {
                if let Some(device) = &outcome.verified_device
                    && let Some(a) = self.inner.state.lock().unwrap().as_mut()
                {
                    a.remember_recovery_device(peer, id, device);
                }
                Ok(outcome)
            }
            Ok(None) => Err(LayoutNotReady.into()),
            Err(e) if current() => {
                let reason = e.downcast_ref::<driver::ResuppressError>()
                    .map(|r| r.kind.stage())
                    .unwrap_or("ccd_lost");
                let remaining_ms = deadline.saturating_duration_since(Instant::now()).as_millis();
                let budget_remaining = self.resuppress_budget_remaining(peer, id);
                log!(
                    "privacy: recovery seq={seq} stage=abort reason={reason} remaining_ms={remaining_ms} budget_remaining={budget_remaining} detail={e:#}"
                );
                self.stop_for_lost_isolation(e)
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn owns_recovery_target(&self, peer: &str, id: &str, session: u64) -> bool {
        self.inner.state.lock().unwrap().as_ref().is_some_and(|a| {
            a.owner_peer_id == peer && a.target_vdisp_id == id && !a.lock_failed
                && a.retiring_target().is_none() && self.session_generation() == session
        }) && !self.is_recovering()
    }

    // Caller holds the Selection pin. Keep both topology guards until the final
    // source check and fence CAS, never across a wait or the lock-first stop.
    pub(crate) fn with_recovery_source<T>(&self, outcome: &Resuppression, handoff: bool,
        current: impl Fn() -> bool, check: impl FnOnce(&str) -> T) -> Result<T> {
        let _op = self.inner.op_lock.try_lock().map_err(|_| LayoutNotReady)?;
        if !current() { return Err(LayoutNotReady.into()); }
        let vd = self.inner.vdisplay.as_ref().ok_or(LayoutNotReady)?;
        vd.with_stable_topology(|| {
            let source = driver::confirmed_recovery_source(vd, &outcome.original, handoff, outcome.verified_device.as_deref())?;
            Ok(check(&source))
        })
    }

    // A previous owner can lose the session while waiting for the operation lock.
    // Re-check both the privacy generation and the exact connection/fence here.
    pub(crate) fn stop_for_recovery_isolation_loss(&self, peer: &str, id: &str, session: u64,
        current: impl Fn() -> bool) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        if !self.owns_recovery_target(peer, id, session) || !current() {
            return Err(LayoutNotReady.into());
        }
        self.stop_for_lost_isolation(crate::monitors::DisplayUnavailable.into())
    }

    /// Turns privacy screen OFF.
    /// - `lock_first = false`: active turn-off by controller (restores directly).
    /// - `lock_first = true`: disconnect grace expired / forced stop — locks Windows
    ///   FIRST so the unlocked desktop is never exposed on the physical monitor.
    pub fn disable(&self, lock_first: bool) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        self.disable_locked(lock_first)
    }

    pub fn disable_from_peer(&self, peer: &str, lock_first: bool) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        self.disable_from_peer_locked(peer, lock_first)
    }

    fn disable_from_peer_locked(&self, peer: &str, lock_first: bool) -> Result<()> {
        if lock_first && !self.is_active() { return Ok(()); }
        if self.inner.state.lock().unwrap().as_ref().is_some_and(|a| a.owner_peer_id != peer)
            || self.inner.recovery.lock().unwrap().as_ref().is_some_and(|p| p.owner.as_deref() != Some(peer)) {
            bail!("仅原主控可关闭隐私屏 / Only the owning controller may disable privacy screen");
        }
        self.disable_locked(lock_first)
    }

    fn disable_locked(&self, lock_first: bool) -> Result<()> {
        self.restore_locked(lock_first, false)
    }

    fn retain_if_unconfirmed(&self, mut active: ActivePrivacy, locked: bool,
        isolation_unknown: bool) -> Result<ActivePrivacy> {
        if !locked && (active.had_physical || isolation_unknown) {
            log!("privacy: could not confirm workstation lock; not restoring the saved layout");
            active.lock_failed = true;
            *self.inner.state.lock().unwrap() = Some(active);
            *self.inner.recovery.lock().unwrap() = None; // lock failed before touching the layout
            bail!(
                "{}",
                tr(
                    "未确认 Windows 已锁定，未恢复原显示布局",
                    "Could not confirm the Windows lock; original layout was not restored",
                )
            );
        }
        Ok(active)
    }

    fn restore_locked(&self, lock_first: bool, isolation_unknown: bool) -> Result<()> {
        if !lock_first && !isolation_unknown { crate::host::rebind_private_popouts(); }
        else { crate::host::close_private_popouts(); }
        let required_lock = self.inner.recovery.lock().unwrap().as_mut().map(|p| {
            p.lock_first |= lock_first;
            p.lock_first
        });
        if let Some(required) = required_lock { return self.retry_recovery(required); }
        self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
        let mut state = self.inner.state.lock().unwrap();
        let active = state.take();
        if let Some(a) = &active {
            // Publish the restriction before unlocking state: readers must not see OFF mid-restore.
            *self.inner.recovery.lock().unwrap() = Some(PendingRestore {
                owner: Some(a.owner_peer_id.clone()), target: Some(a.target_vdisp_id.clone()), lock_first, keep_extra: None,
            });
        }
        drop(state);
        let Some(mut active) = active else {
            return self.recover_if_needed(lock_first);
        };
        if active.overlay_guard.is_some() {
            log!("privacy: disabling black-screen overlay compatibility mode (lock_first={lock_first})");
            if lock_first {
                let _ = lock_workstation_and_wait(self.inner.service);
            }
            self.inner.session_gen.fetch_add(1, Ordering::SeqCst);
            drop(active.input_blocker.take());
            if let Some(mut guard) = active.overlay_guard.take() {
                guard.stop();
            }
            *self.inner.recovery.lock().unwrap() = None;
            log!("privacy: black-screen overlay disabled");
            return Ok(());
        }
        log!("privacy: disabling (lock_first={lock_first}, had_physical={})", active.had_physical);

        if lock_first {
            let locked = lock_workstation_and_wait(self.inner.service);
            active = self.retain_if_unconfirmed(active, locked, isolation_unknown)?;
            // In service mode (SYSTEM), attach this thread to the active input desktop
            // (Winlogon) so SetDisplayConfig succeeds directly on the lock screen.
            let _ = crate::desktop::follow();
        } else {
            // Even on manual turn-off / shutdown, follow the active input desktop in case
            // a UAC prompt or lock screen is currently shown in service mode.
            let _ = crate::desktop::follow();
        }

        // Failed lock attempts leave the original active session in place.
        self.inner.session_gen.fetch_add(1, Ordering::SeqCst);
        // Stop local physical input blocking before restoring displays.
        drop(active.input_blocker.take());

        let res = self.restore_active_snapshot(active.had_physical, &active.saved_paths,
            &active.saved_modes, active.created_vdisp_id.as_deref());
        drop(active.auto_guard_pause.take());
        if let Err(e) = res {
            log!("privacy: {e:#}; retaining original layout for retry");
            crate::host::stop_desktops_for_recovery();
            if should_spawn_unlock_restore(false, active.had_physical, lock_first) {
                self.watch_recovery_on_unlock();
            }
            return Err(anyhow!("{}: {e:#}", restore_incomplete()));
        }

        let pending_icons = self.pending_icons_file();
        if let Some(snap) = &active.icon_snap { desktop_icons::persist_pending(&pending_icons, snap)?; }
        self.clear_recovery_file()?;
        *self.inner.recovery.lock().unwrap() = None;
        self.inner.recovery_gen.fetch_add(1, Ordering::SeqCst);
        if let Some(vd) = &self.inner.vdisplay { vd.resume_idle_expiry(); }
        let icons = self.restore_idle_dpi_locked().or_else(|| active.icon_snap.take());
        desktop_icons::schedule_restore_when_unlocked_persisted(icons, true, Some(pending_icons));

        log!("privacy: disabled and displays restored");
        Ok(())
    }

    fn watch_recovery_on_unlock(&self) {
        let epoch = self.inner.recovery_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let ctrl = self.clone();
        if let Err(e) = thread::Builder::new().name("privacy-unlock-restore".into()).spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(300);
            let mut attempts = 0;
            while Instant::now() < deadline && ctrl.inner.recovery_gen.load(Ordering::SeqCst) == epoch {
                if crate::desktop::user_desktop_shown() && !crate::desktop::lock_screen_shown() {
                    {
                        let _op = ctrl.inner.op_lock.lock().unwrap();
                        if ctrl.inner.recovery_gen.load(Ordering::SeqCst) != epoch || !ctrl.is_recovering() { return; }
                        if !crate::desktop::user_desktop_shown() || crate::desktop::lock_screen_shown() { continue; }
                        match ctrl.recover_if_needed(false) {
                            Ok(()) => return,
                            Err(e) => log!("privacy: recover on unlock failed: {e:#}"),
                        }
                    }
                    attempts += 1;
                    if attempts >= 3 { return; }
                    thread::sleep(Duration::from_secs(1));
                } else {
                    thread::sleep(Duration::from_millis(500));
                }
            }
        }) { log!("privacy: could not watch for unlock recovery: {e:#}"); }
    }

    pub fn protected_display(&self) -> Option<String> {
        self.inner.state.lock().unwrap().as_ref().map(|a| a.target_vdisp_id.clone())
            .or_else(|| self.inner.recovery.lock().unwrap().as_ref().and_then(|p| p.target.clone()))
    }

    /// Keep the capture target AND displays the restore transaction still owns.
    /// A removed temporary ID can be reissued to a new, unrelated display in that slot.
    pub(crate) fn restore_targets(&self, vd: &VirtualDisplayManager) -> Vec<String> {
        let state = self.inner.state.lock().unwrap();
        let Some(a) = state.as_ref() else {
            return if self.is_recovering() { vd.list().into_iter().map(|d| d.id).collect() } else { Vec::new() };
        };
        let mut ids = vec![a.target_vdisp_id.clone()];
        ids.extend(a.created_vdisp_id.iter().cloned());
        ids.extend(a.retiring_target().map(str::to_owned));
        ids
    }

    pub fn lock_error(&self) -> String {
        if self.inner.state.lock().unwrap().as_ref().is_some_and(|a| a.lock_failed) {
            tr("未能确认锁屏，未恢复原显示布局", "Windows lock was not confirmed. Original display layout was not restored.").into()
        } else { String::new() }
    }

    /// Called when `peer_id` connects: cancels any pending disconnect grace timer
    /// (privacy screen or standalone lock-on-disconnect) if owned by `peer_id`.
    /// Returns `true` if privacy screen is currently active for `peer_id`.
    pub fn on_peer_connected(&self, peer_id: &str) -> bool {
        {
            let mut pending = self.inner.pending_lock_peer.lock().unwrap();
            if pending.as_deref().is_some_and(|p| should_cancel_grace(p, peer_id)) {
                *pending = None;
                self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
                log!("privacy: owner peer reconnected within grace period; cancelled pending disconnect lock");
            }
        }
        let active_for_peer = self
            .inner
            .state
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|a| should_cancel_grace(&a.owner_peer_id, peer_id));
        if active_for_peer {
            self.inner.grace_gen.fetch_add(1, Ordering::SeqCst);
            log!("privacy: owner peer reconnected within grace period; keeping privacy screen active");
        }
        active_for_peer
    }

    /// Locks the host workstation when `peer_id` disconnects with "lock on disconnect"
    /// enabled (without privacy screen active). Cancels if `peer_id` reconnects within `grace`.
    pub fn lock_on_disconnect(&self, peer_id: &str, grace: Duration) {
        let epoch = {
            let _op = self.inner.op_lock.lock().unwrap();
            if self.is_active() || crate::host::any_desktop_active() { return; }
            let mut pending = self.inner.pending_lock_peer.lock().unwrap();
            *pending = Some(peer_id.to_owned());
            self.inner.grace_gen.fetch_add(1, Ordering::SeqCst) + 1
        };
        let ctrl = self.clone();
        let peer = peer_id.to_owned();
        log!("privacy: lock-on-disconnect enabled; waiting {} s for reconnect", grace.as_secs());
        if let Err(e) = thread::Builder::new().name("disconnect-lock".into()).spawn(move || {
            let deadline = Instant::now() + grace;
            while Instant::now() < deadline {
                if ctrl.inner.grace_gen.load(Ordering::SeqCst) != epoch || crate::host::any_desktop_active() {
                    return;
                }
                thread::sleep(Duration::from_millis(200));
            }
            let Some(_op) = ctrl.claim_idle_disconnect(epoch, &peer) else { return; };
            if !lock_workstation_and_wait(ctrl.inner.service) {
                log!("privacy: disconnect lock not confirmed");
            }
        }) { log!("privacy: could not schedule disconnect lock: {e}"); }
    }

    fn claim_idle_disconnect(&self, epoch: u64, peer: &str) -> Option<std::sync::MutexGuard<'_, ()>> {
        // Hold the operation lock through the OS call, not just the final timer check.
        let op = self.inner.op_lock.lock().unwrap();
        let mut pending = self.inner.pending_lock_peer.lock().unwrap();
        if pending.as_deref() != Some(peer) || self.inner.grace_gen.load(Ordering::SeqCst) != epoch
            || self.is_active() || crate::host::any_desktop_active() { return None; }
        *pending = None;
        Some(op)
    }

    /// Called when `peer_id` has no remaining active desktop sessions:
    /// - `grace.is_zero()`: viewer intentionally closed the session, so lock
    ///   Windows and restore physical displays immediately without waiting.
    /// - `grace > 0`: wait `grace` for reconnect before locking and restoring
    ///   physical displays (`TIMEOUT_RECONNECT_GRACE` after QUIC idle timeout,
    ///   `RECONNECT_GRACE` for other unexpected drops / route switches).
    pub fn on_peer_disconnected(&self, peer_id: &str, grace: Duration) {
        let epoch = {
            let _op = self.inner.op_lock.lock().unwrap();
            let owns_privacy = self.inner.state.lock().unwrap().as_ref().is_some_and(|a| a.owner_peer_id == peer_id);
            if !owns_privacy || crate::host::peer_has_primary(peer_id) { return; }
            self.inner.grace_gen.fetch_add(1, Ordering::SeqCst) + 1
        };
        let ctrl = self.clone();
        let owner = peer_id.to_owned();
        let _ = thread::Builder::new().name("privacy-disconnect".into()).spawn(move || {
            let deadline = Instant::now() + grace;
            while Instant::now() < deadline {
                if ctrl.inner.grace_gen.load(Ordering::SeqCst) != epoch { return; }
                thread::sleep(Duration::from_millis(200));
            }
            ctrl.finish_disconnect(epoch, &owner);
        });
    }

    // Returning the guard makes it impossible for the caller to wait on a new
    // transaction after checking an old timer.
    fn current_disconnect(&self, epoch: u64, owner: &str) -> Option<std::sync::MutexGuard<'_, ()>> {
        let op = self.inner.op_lock.lock().unwrap();
        (self.inner.grace_gen.load(Ordering::SeqCst) == epoch
            && self.inner.state.lock().unwrap().as_ref().is_some_and(|a| a.owner_peer_id == owner)
            && !crate::host::peer_has_primary(owner)).then_some(op)
    }

    fn finish_disconnect(&self, epoch: u64, owner: &str) {
        let Some(_op) = self.current_disconnect(epoch, owner) else { return; };
        if let Err(e) = self.disable_locked(true) {
            log!("privacy: disconnect restore failed: {e:#}");
        }
    }

    // Snapshot under the node lock without waiting for a display operation.
    pub(crate) fn session_generation(&self) -> u64 {
        self.inner.session_gen.load(Ordering::SeqCst)
    }

    pub(crate) fn disconnect_generation(&self, generation: u64, peer: Option<&str>) -> Result<()> {
        // Check after acquiring the same lock as prepare_primary and enable.
        let _op = self.inner.op_lock.lock().unwrap();
        if self.session_generation() != generation || !self.is_active() { return Ok(()); }
        match peer {
            Some(id) => self.disable_from_peer_locked(id, true),
            None => self.disable_locked(true),
        }
    }

    /// Called when the host explicitly disconnects or revokes the active controller.
    pub fn on_host_disconnect(&self) {
        if self.is_active() && let Err(e) = self.disable(true) {
            log!("privacy: disconnect restore failed: {e:#}");
        }
    }

    /// Called when the node/service stops. On OS shutdown/reboot (`os_shutdown`),
    /// restores displays and removes the recovery marker without locking.
    pub fn shutdown(&self, os_shutdown: bool) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        if let Some(vd) = &self.inner.vdisplay { vd.cancel_persistent_restore(); }
        if os_shutdown && self.is_recovering() {
            self.recover_if_needed(false) // Windows itself is shutting down; no session can resume.
        } else if self.is_active() {
            self.disable_locked(!os_shutdown)
        } else {
            Ok(())
        }
    }
}

#[test]
fn privacy_init_releases_operation_lock_before_first_primary() {
    let key = std::env::temp_dir().join(iroh::SecretKey::generate().public().to_string()).join("device.key");
    let p = PrivacyController::new(key, false, None);
    let (tx, rx) = std::sync::mpsc::channel();
    let init = thread::spawn(move || {
        p.initialize();
        tx.send(p.prepare_primary("first", true)).unwrap();
    });
    assert!(!rx.recv_timeout(Duration::from_secs(5)).expect("privacy initialization stalled").unwrap());
    init.join().unwrap();
}

#[test]
fn privacy_host_disconnect_cannot_revoke_replacement_recovery() {
    let key = std::env::temp_dir().join(iroh::SecretKey::generate().public().to_string()).join("device.key");
    let p = PrivacyController::new(key, false, None);
    *p.inner.state.lock().unwrap() = Some(ActivePrivacy {
        owner_peer_id: "owner".into(), target_vdisp_id: "v1".into(), had_physical: true,
        target_device_path: None,
        popout_parent: None, handoff: None, created_vdisp_id: None, saved_paths: vec![],
        saved_modes: vec![], icon_snap: None, auto_guard_pause: None, input_blocker: None, overlay_guard: None, lock_failed: false,
        resuppress_budget: ResuppressBudget::default(),
    });
    let old = p.session_generation();
    assert!(p.prepare_primary("other", true).is_err());
    assert_eq!(old, p.session_generation());
    assert!(p.prepare_primary("owner", true).unwrap());
    assert_ne!(old, p.session_generation());
    p.inner.state.lock().unwrap().take();
    *p.inner.recovery.lock().unwrap() = Some(PendingRestore {
        owner: Some("owner".into()), target: None, lock_first: false, keep_extra: None,
    });
    // A missing marker is deliberate: no native lock/display work can run.
    p.disconnect_generation(old, None).unwrap();
    p.disconnect_generation(old, Some("owner")).unwrap();
    assert!(!p.inner.recovery.lock().unwrap().as_ref().unwrap().lock_first);
    let current = p.session_generation();
    assert!(p.disconnect_generation(current, Some("other")).is_err());
    assert!(!p.inner.recovery.lock().unwrap().as_ref().unwrap().lock_first);
    assert!(p.disconnect_generation(current, Some("owner")).is_err());
    assert!(p.inner.recovery.lock().unwrap().as_ref().unwrap().lock_first);
}
