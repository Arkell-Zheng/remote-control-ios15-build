use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use windows::{
    Win32::{
        Devices::Display::QDC_ALL_PATHS,
        Foundation::LUID,
        Graphics::Gdi::DISPLAYCONFIG_PATH_ACTIVE,
        System::SystemInformation::GetTickCount64,
    },
    core::GUID,
};

use super::{
    config::{
        DisplayKind, DisplaySource, DriverState, MAX_VIRTUAL_DISPLAYS, PersistentConfig,
        TEMP_GRACE_DURATION, VirtualDisplayInfo, derive_persistent_guid, derive_remote_guid,
        guid_to_string, validate_spec,
    },
    driver::{
        AttachGuard, AttachTopology, attach_sudo_display, capture_icons_if_user_desktop, sudo_ping,
        release_sudo_if_idle, sudo_remove_display, without_sudo_handle,
    },
    reconcile::{
        PersistentSlot, ReconcileReport, RestoreOutcome, close_live_display_if_present,
        close_privacy_temporary_inner, memory_entry_from_info, next_free_peer_slot,
        next_free_remote_slot, persistent_slot, plan_reconcile, plan_remote_restore,
        remove_persistent_config, upsert_persistent_config,
    },
    topology::{
        ActivePath, CloseLayout, RetainedOutput, TargetKey, attaching_device_names_for,
        confirm_path_removed, list_active_paths, list_active_paths_result, path_key,
        repair_and_confirm, wait_path_removed_with_ping,
    },
};
use crate::{
    ccd::{query_display_config_raw, same_luid},
    log, vdisplay_driver,
};

pub(super) type ClosingDisplay = (GUID, Option<Arc<CloseLayout>>, Option<crate::desktop_icons::Snapshot>);

pub(super) struct State {
    pub(super) displays: Vec<VirtualDisplayInfo>,
    // Driver acknowledged removal; keep the slot reserved pending Windows' topology update.
    pub(super) closing: Vec<ClosingDisplay>,
    // Number of in-flight virtual display attach operations not yet committed to `displays`.
    pub(super) attaching_count: usize,
    // CCD target keys already created by SudoVDA during in-flight attach operations.
    pub(super) attaching_targets: Vec<TargetKey>,
    pub(super) config: PersistentConfig,
    /// `Some(Installing)` or `Some(Failed(_))` overrides live probe; `None` probes driver live.
    pub(super) driver_override: Option<DriverState>,
    /// Cached result of `vdisplay_driver::driver_installed()` so frequent UI snapshots don't hit SetupAPI.
    pub(super) driver_probe_cache: Option<(Instant, bool)>,
}

pub(super) struct ManagerInner {
    pub(super) host_id: String,
    pub(super) config_path: PathBuf,
    /// Serializes mutating driver / display operations without blocking state reads.
    pub(super) op_lock: Mutex<()>,
    pub(super) state: Mutex<State>,
    pub(super) on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Optional gate returning `false` while background display reconciliation
    /// must not run (e.g. while privacy screen is active with physical monitors off).
    pub(super) display_gate: Mutex<Option<std::sync::Weak<crate::privacy::Inner>>>,
    pub(super) restore_pending: AtomicBool,
    pub(super) stop: AtomicBool,
    /// Wakes the watchdog when a display is added or on shutdown.
    pub(super) wake: std::sync::Condvar,
    pub(super) watchdog: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone)]
pub struct VirtualDisplayManager {
    pub(super) inner: Arc<ManagerInner>,
}

impl VirtualDisplayManager {
    pub fn new(
        host_id: String,
        config_path: PathBuf,
        on_change: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Self {
        let config = PersistentConfig::load(&config_path);
        let inner = Arc::new(ManagerInner {
            host_id,
            config_path,
            op_lock: Mutex::new(()),
            state: Mutex::new(State {
                displays: Vec::new(),
                closing: Vec::new(),
                attaching_count: 0,
                attaching_targets: Vec::new(),
                config,
                driver_override: None,
                driver_probe_cache: None,
            }),
            on_change: Mutex::new(on_change),
            display_gate: Mutex::new(None),
            restore_pending: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            wake: std::sync::Condvar::new(),
            watchdog: Mutex::new(None),
        });
        let mgr = Self { inner };
        mgr.start_watchdog();
        mgr
    }

    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.inner.on_change.lock().unwrap() = Some(cb);
    }

    pub(crate) fn bind_display_gate(&self, gate: std::sync::Weak<crate::privacy::Inner>) {
        *self.inner.display_gate.lock().unwrap() = Some(gate);
    }

    fn background<T>(
        &self,
        expired: Option<&str>,
        op: impl FnOnce(bool) -> Result<T>,
    ) -> Result<Option<T>> {
        // Never take the privacy operation lock while holding the driver lock.
        let gate = self.inner.display_gate.lock().unwrap().clone();
        match gate {
            None => op(false).map(Some),
            Some(gate) => crate::privacy::PrivacyController::background(&gate, self, expired, op),
        }
    }

    fn notify(&self) {
        release_sudo_if_idle(&self.inner.state.lock().unwrap());
        let cb = self.inner.on_change.lock().unwrap().clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    fn start_watchdog(&self) {
        let mgr = self.clone();
        let expiry_running = Arc::new(AtomicBool::new(false));
        let handle = thread::Builder::new()
            .name("vdisplay-watchdog".into())
            .spawn(move || {
                let inner = &mgr.inner;
                let mut st = inner.state.lock().unwrap();
                let mut last_ping_failed = false;
                let mut last_tick_ms: Option<u64> = None;
                while !inner.stop.load(Ordering::Relaxed) {
                    // No display to keep alive: sleep until one is added.
                    if st.displays.is_empty() {
                        last_ping_failed = false;
                        last_tick_ms = None;
                        st = inner.wake.wait(st).unwrap();
                        continue;
                    }
                    let now = Instant::now();
                    let has_auto = st.displays.iter().any(|d| d.kind == DisplayKind::Auto);
                    let expired: Vec<_> = st
                        .displays
                        .iter()
                        .filter_map(|d| {
                            let deadline = d.expires_at?;
                            (deadline <= now).then(|| (d.id.clone(), deadline))
                        })
                        .collect();
                    drop(st);

                    // `GetTickCount64` is monotonic and advances across S3/S4/Modern Standby
                    // without jumping on NTP or wall-clock changes.
                    let tick_ms = unsafe { GetTickCount64() };
                    let gap_ms = last_tick_ms.map_or(0, |prev| tick_ms.saturating_sub(prev));
                    last_tick_ms = Some(tick_ms);
                    let mut need_reconcile = gap_ms >= 2500;

                    match sudo_ping() {
                        Ok(()) => {
                            if last_ping_failed {
                                last_ping_failed = false;
                                need_reconcile = true;
                            }
                        }
                        Err(e) => {
                            last_ping_failed = true;
                            log!("vdisplay: watchdog ping failed: {e:#}");
                        }
                    }

                    if need_reconcile && !last_ping_failed && !inner.stop.load(Ordering::Relaxed) {
                        log!("vdisplay: watchdog detected ping recovery or {gap_ms} ms stall; reconciling displays");
                        match mgr.reconcile_displays() {
                            Ok(rep) if rep.changed() => {
                                log!("vdisplay: watchdog reconcile finished: {rep:?}");
                            }
                            Ok(_) => {}
                            Err(e) => log!("vdisplay: watchdog reconcile failed: {e:#}"),
                        }
                        last_tick_ms = Some(unsafe { GetTickCount64() });
                    }

                    if has_auto && !last_ping_failed && !inner.stop.load(Ordering::Relaxed)
                        && let Err(e) = mgr.retire_auto_if_physical()
                    {
                        log!("vdisplay: auto display cleanup deferred: {e:#}");
                    }

                    if !expired.is_empty() && !expiry_running.swap(true, Ordering::AcqRel) {
                        let mgr_exp = mgr.clone();
                        let flag = expiry_running.clone();
                        let spawn_res = thread::Builder::new()
                            .name("vdisplay-expiry".into())
                            .spawn(move || {
                                for (id, deadline) in expired {
                                    if let Err(e) = mgr_exp.close_if_grace_expired(&id, deadline) {
                                        log!("vdisplay: failed to remove expired display {id}: {e:#}");
                                    }
                                    let _ = sudo_ping();
                                }
                                flag.store(false, Ordering::Release);
                            });
                        if spawn_res.is_err() {
                            expiry_running.store(false, Ordering::Release);
                        }
                    }

                    st = inner.state.lock().unwrap();
                    if !inner.stop.load(Ordering::Relaxed) {
                        st = inner.wake.wait_timeout(st, Duration::from_secs(1)).unwrap().0;
                    }
                }
            })
            .ok();
        *self.inner.watchdog.lock().unwrap() = handle;
    }

    pub fn restore_persistent(&self) {
        self.inner.restore_pending.store(true, Ordering::Release);
        self.spawn_pending_restore();
    }

    pub(crate) fn cancel_persistent_restore(&self) {
        self.inner.restore_pending.store(false, Ordering::Release);
    }

    fn spawn_pending_restore(&self) {
        if !self.inner.restore_pending.load(Ordering::Acquire) { return; }
        let Some(gate) = self.inner.display_gate.lock().unwrap().clone() else { return; };
        if let Err(e) = thread::Builder::new()
            .name("vdisplay-restore".into())
            .spawn(move || crate::privacy::PrivacyController::restore_persistent(&gate))
        {
            log!("vdisplay: could not start persistent restore: {e:#}");
        }
    }

    /// Startup and recovery may race. Only the worker holding the idle privacy gate can claim the request.
    pub(crate) fn restore_persistent_locked(&self) {
        if !self.inner.restore_pending.swap(false, Ordering::AcqRel) { return; }
        let saved = self.inner.state.lock().unwrap().config.displays.clone();
        if saved.is_empty() || !vdisplay_driver::driver_installed() { return; }
        log!("vdisplay: restoring {} persistent virtual display(s)", saved.len());
        for d in saved {
            if let Err(e) =
                self.create_persistent(Some(d.slot), d.width, d.height, d.hz, d.dpi_percent, true)
            {
                log!("vdisplay: failed to restore persistent slot {}: {e:#}", d.slot);
            }
        }
    }

    /// The driver's state. `fresh` probes the driver now (before acting on
    /// it); otherwise a probe up to 2 s old serves, so frequent UI snapshots
    /// don't hit SetupAPI.
    pub fn driver_state(&self, fresh: bool) -> DriverState {
        {
            let st = self.inner.state.lock().unwrap();
            if let Some(ov) = st.driver_override.clone() {
                return ov;
            }
            if !fresh
                && let Some((at, installed)) = st.driver_probe_cache
                && at.elapsed() < Duration::from_secs(2)
            {
                return if installed {
                    DriverState::Installed
                } else {
                    DriverState::NotInstalled
                };
            }
        }
        let installed = vdisplay_driver::driver_installed();
        self.inner.state.lock().unwrap().driver_probe_cache = Some((Instant::now(), installed));
        if installed {
            DriverState::Installed
        } else {
            DriverState::NotInstalled
        }
    }

    pub fn list(&self) -> Vec<VirtualDisplayInfo> {
        let mut list = self.inner.state.lock().unwrap().displays.clone();
        list.sort_by_key(|d| d.slot);
        list
    }

    /// Returns currently active virtual displays with live GDI device names
    /// resolved via CCD `(adapter_luid, target_id)`. Inactive/ghost entries are
    /// omitted so recycled `\\.\DISPLAYx` names can never mislabel physical monitors.
    /// Falls back to `list()` if the CCD query fails transiently.
    pub fn list_live(&self) -> Vec<VirtualDisplayInfo> {
        let Ok(active_paths) = list_active_paths_result() else {
            return self.list();
        };
        self.list_live_with_paths(&active_paths)
    }

    pub(crate) fn list_live_with_paths(&self, active_paths: &[ActivePath]) -> Vec<VirtualDisplayInfo> {
        let mut st = self.inner.state.lock().unwrap();
        let mut live = Vec::with_capacity(st.displays.len());
        for d in &mut st.displays {
            if let Some(p) = active_paths
                .iter()
                .find(|p| same_luid(p.adapter_luid, d.adapter_luid) && p.target_id == d.target_id)
            {
                if !d.device_name.eq_ignore_ascii_case(&p.device_name) {
                    log!(
                        "vdisplay: slot {} ({}) GDI name changed {} -> {}",
                        d.slot,
                        d.id,
                        d.device_name,
                        p.device_name
                    );
                    d.device_name = p.device_name.clone();
                }
                live.push(d.clone());
            }
        }
        live.sort_by_key(|d| d.slot);
        live
    }

    /// Number of tracked virtual displays currently active in Windows CCD.
    /// Falls back to the in-memory count if the CCD query fails transiently.
    pub fn active_display_count(&self) -> usize {
        self.list_live().len()
    }

    pub(crate) fn is_attaching(&self) -> bool {
        self.inner.state.lock().unwrap().attaching_count > 0
    }

    pub(crate) fn attaching_device_names(&self) -> Vec<String> {
        let targets = {
            let st = self.inner.state.lock().unwrap();
            if st.attaching_targets.is_empty() {
                return Vec::new();
            }
            st.attaching_targets.clone()
        };
        attaching_device_names_for(&targets, &list_active_paths())
    }

    /// Reconciles tracked displays and saved persistent entries against Windows CCD's
    /// live active paths:
    /// - Refreshes GDI `device_name` for still-active displays whose `\\.\DISPLAYx` changed.
    /// - Prunes dead `Temporary` / `Auto` ghost entries (with best-effort driver removal).
    /// - Re-attaches missing or CCD-inactive `Persistent` displays from `vdisplays.txt`
    ///   without discarding their saved config if a transient attach attempt fails.
    ///
    /// Skipped while the display controller is private or busy, so recovery cannot wake physical
    /// displays or overwrite Windows' persistent CCD database with a physical-off topology.
    pub fn reconcile_displays(&self) -> Result<ReconcileReport> {
        Ok(self
            .background(None, |_| self.reconcile_displays_inner(true, true))?
            .unwrap_or(ReconcileReport {
                skipped: true,
                ..Default::default()
            }))
    }

    /// Reconciles displays on behalf of `PrivacyController::enable` (which already holds
    /// its own transition lock before disabling physical displays, so it bypasses the
    /// background privacy guard while still serializing on `self.inner.op_lock`).
    pub(crate) fn reconcile_displays_now(&self, persist_topology: bool) -> Result<ReconcileReport> {
        self.reconcile_displays_inner(!persist_topology, persist_topology)
    }

    fn reconcile_displays_inner(
        &self,
        explicit_attach: bool,
        persist_topology: bool,
    ) -> Result<ReconcileReport> {
        let _op = self.inner.op_lock.lock().unwrap();
        let installed = vdisplay_driver::driver_installed();
        self.inner.state.lock().unwrap().driver_probe_cache = Some((Instant::now(), installed));
        if !installed {
            return Ok(ReconcileReport::default());
        }
        let _ = crate::desktop::follow();
        let active_paths = list_active_paths_result()?;

        let plan = {
            let st = self.inner.state.lock().unwrap();
            plan_reconcile(&st.displays, &st.config.displays, &active_paths, &st.closing)
        };
        if plan.is_empty() {
            return Ok(ReconcileReport::default());
        }

        let mut report = ReconcileReport::default();
        let mut ephemeral_to_remove: Vec<VirtualDisplayInfo> = Vec::new();
        {
            let mut st = self.inner.state.lock().unwrap();
            for (id, new_name) in &plan.name_updates {
                if let Some(d) = st.displays.iter_mut().find(|d| d.id == *id)
                    && !d.device_name.eq_ignore_ascii_case(new_name)
                {
                    log!(
                        "vdisplay: reconcile updated slot {} ({}) device name {} -> {}",
                        d.slot,
                        d.id,
                        d.device_name,
                        new_name
                    );
                    d.device_name = new_name.clone();
                    report.refreshed_names += 1;
                }
            }
            if !plan.prune_ephemeral_ids.is_empty() {
                let mut remaining = Vec::with_capacity(st.displays.len());
                for d in std::mem::take(&mut st.displays) {
                    if plan.prune_ephemeral_ids.iter().any(|id| id == &d.id) {
                        ephemeral_to_remove.push(d);
                    } else {
                        remaining.push(d);
                    }
                }
                st.displays = remaining;
                release_sudo_if_idle(&st);
            }
        }

        for ghost in ephemeral_to_remove {
            log!(
                "vdisplay: reconcile pruned inactive {:?} slot {} ({}) {}",
                ghost.kind,
                ghost.slot,
                ghost.id,
                ghost.device_name
            );
            let _ = sudo_remove_display(ghost.guid);
            report.pruned_ephemeral += 1;
        }

        for saved in plan.restore_persistent {
            let guid = derive_persistent_guid(&self.inner.host_id, saved.slot);
            log!(
                "vdisplay: reconcile restoring persistent slot {} ({}x{}@{}Hz)",
                saved.slot,
                saved.width,
                saved.height,
                saved.hz
            );
            let mut attach_guard = AttachGuard::enter(&self.inner.state);
            match attach_sudo_display(
                &self.list(),
                saved.width,
                saved.height,
                saved.hz,
                saved.dpi_percent,
                guid,
                explicit_attach,
                AttachTopology::for_add(persist_topology),
                None,
                Some(&mut attach_guard),
            ) {
                Ok(hw) => {
                    let info = VirtualDisplayInfo {
                        slot: saved.slot,
                        id: guid_to_string(&guid),
                        guid,
                        device_name: hw.device_name,
                        adapter_luid: hw.adapter_luid,
                        target_id: hw.target_id,
                        width: hw.width,
                        height: hw.height,
                        hz: hw.hz,
                        dpi_percent: hw.dpi_percent,
                        kind: DisplayKind::Persistent,
                        source: DisplaySource::Local,
                        peer_slot: 0,
                        expires_at: None,
                    };
                    attach_guard.commit(|st| {
                        st.displays.retain(|d| d.slot != saved.slot);
                        st.displays.push(info.clone());
                        st.displays.sort_by_key(|d| d.slot);
                    });
                    log!(
                        "vdisplay: reconcile restored persistent slot {} ({}) on {} {}x{}@{}Hz",
                        info.slot,
                        info.id,
                        info.device_name,
                        info.width,
                        info.height,
                        info.hz
                    );
                    report.restored_persistent += 1;
                }
                Err(e) => {
                    drop(attach_guard);
                    log!(
                        "vdisplay: reconcile failed to restore persistent slot {}: {e:#} (keeping saved config for retry)",
                        saved.slot
                    );
                    // Remove any dead ghost entry from live state without touching `st.config.displays`
                    // so callers do not reuse a stale record and future reconciles will retry.
                    let mut st = self.inner.state.lock().unwrap();
                    let before = st.displays.len();
                    st.displays
                        .retain(|d| !(d.slot == saved.slot && d.kind == DisplayKind::Persistent));
                    release_sudo_if_idle(&st);
                    if st.displays.len() != before {
                        report.failed_persistent += 1;
                    }
                }
            }
        }

        if report.changed() {
            self.inner.wake.notify_all();
            self.notify();
        }
        Ok(report)
    }

    pub(crate) fn check_driver_alive(&self) -> Result<()> {
        sudo_ping().context("Virtual display driver did not respond")
    }

    pub(crate) fn with_stable_topology<T>(&self, f: impl FnOnce() -> Result<T>) -> Result<T> {
        let _op = self
            .inner
            .op_lock
            .try_lock()
            .map_err(|_| crate::privacy::LayoutNotReady)?;
        f()
    }

    pub(crate) fn lock_for_dpi(&self) -> std::sync::MutexGuard<'_, ()> {
        self.inner.op_lock.lock().unwrap()
    }

    // Caller holds the display operation lock through target validation and readback.
    pub(crate) fn set_virtual_dpi(&self, id: &str, path: &ActivePath, percent: u16) -> Result<()> {
        let mut st = self.inner.state.lock().unwrap();
        let display = st
            .displays
            .iter_mut()
            .find(|d| {
                d.id == id
                    && same_luid(d.adapter_luid, path.adapter_luid)
                    && d.target_id == path.target_id
            })
            .context("Virtual display is no longer active")?;
        let current = path.dpi().context("Windows scaling unavailable")?.0;
        if percent != 0 {
            path.apply_dpi(percent, current, None)?;
        }
        display.dpi_percent = if percent == 0 { current } else { percent };
        if display.kind == DisplayKind::Persistent {
            let (slot, dpi) = (display.slot, display.dpi_percent);
            st.config
                .displays
                .iter_mut()
                .find(|d| d.slot == slot)
                .context("Persistent display entry missing")?
                .dpi_percent = dpi;
            st.config.save(&self.inner.config_path)?;
        }
        Ok(())
    }

    pub fn last_local_spec(&self) -> (u16, u16, u16) {
        let st = self.inner.state.lock().unwrap();
        (st.config.last_width, st.config.last_height, st.config.last_hz)
    }

    /// Creates a locally owned persistent virtual display (Settings page / CLI).
    pub fn add_persistent(
        &self,
        width: u16,
        height: u16,
        hz: u16,
        persist_topology: bool,
    ) -> Result<VirtualDisplayInfo> {
        let (w, h, hz) = validate_spec(width, height, hz)?;
        self.create_persistent(None, w, h, hz, 0, persist_topology)
    }

    fn create_persistent(
        &self,
        restore_slot: Option<u8>,
        w: u16,
        h: u16,
        hz: u16,
        dpi_percent: u16,
        persist_topology: bool,
    ) -> Result<VirtualDisplayInfo> {
        let _op = self.inner.op_lock.lock().unwrap();
        if !vdisplay_driver::driver_installed() {
            bail!("未安装虚拟屏驱动（请先运行 vdisplay install 或在插件页安装）");
        }
        let slot = {
            let st = self.inner.state.lock().unwrap();
            match persistent_slot(&st.displays, &st.config.displays, restore_slot)? {
                PersistentSlot::Free(slot) => slot,
                PersistentSlot::Restored(existing) => return Ok(existing.clone()),
            }
        };

        let guid = derive_persistent_guid(&self.inner.host_id, slot);
        let mut attach_guard = AttachGuard::enter(&self.inner.state);
        let hw = attach_sudo_display(
            &self.list(),
            w,
            h,
            hz,
            dpi_percent,
            guid,
            true,
            AttachTopology::for_add(persist_topology),
            None,
            Some(&mut attach_guard),
        )?;
        let info = VirtualDisplayInfo {
            slot,
            id: guid_to_string(&guid),
            guid,
            device_name: hw.device_name,
            adapter_luid: hw.adapter_luid,
            target_id: hw.target_id,
            width: hw.width,
            height: hw.height,
            hz: hw.hz,
            dpi_percent: hw.dpi_percent,
            kind: DisplayKind::Persistent,
            source: DisplaySource::Local,
            peer_slot: 0,
            expires_at: None,
        };

        attach_guard.commit(|st| {
            st.displays.push(info.clone());
            st.displays.sort_by_key(|d| d.slot);
            if restore_slot.is_none() {
                st.config.last_width = w;
                st.config.last_height = h;
                st.config.last_hz = hz;
                upsert_persistent_config(st, &info, &self.inner.config_path);
            }
        });
        log!(
            "vdisplay: created persistent slot {} ({}) on {} {}x{}@{}Hz",
            info.slot,
            info.id,
            info.device_name,
            info.width,
            info.height,
            info.hz
        );
        self.inner.wake.notify_all();
        self.notify();
        Ok(info)
    }

    /// Creates a controller-owned temporary or auto virtual display.
    pub fn add_remote(
        &self,
        peer_id: &str,
        peer_name: &str,
        kind: DisplayKind,
        width: u16,
        height: u16,
        hz: u16,
        dpi_percent: u16,
    ) -> Result<VirtualDisplayInfo> {
        self.add_remote_inner(peer_id, peer_name, kind, width, height, hz, dpi_percent, AttachTopology::Persist)
    }

    pub(crate) fn prepare_private_display(&self, peer: &str, name: &str, spec: crate::proto::VdisplaySpec)
        -> Result<VirtualDisplayInfo>
    {
        self.add_remote_inner(peer, name, DisplayKind::Temporary, spec.width, spec.height, spec.hz,
            spec.dpi_percent, AttachTopology::PreparePrivacy)
    }

    pub fn add_remote_with_options(
        &self,
        peer_id: &str,
        peer_name: &str,
        kind: DisplayKind,
        width: u16,
        height: u16,
        hz: u16,
        dpi_percent: u16,
        persist_topology: bool,
    ) -> Result<VirtualDisplayInfo> {
        if persist_topology {
            return self.add_remote(peer_id, peer_name, kind, width, height, hz, dpi_percent);
        }
        self.add_remote_inner(peer_id, peer_name, kind, width, height, hz, dpi_percent, AttachTopology::Private)
    }

    fn add_remote_inner(&self, peer_id: &str, peer_name: &str, kind: DisplayKind,
        width: u16, height: u16, hz: u16, dpi_percent: u16, topology: AttachTopology,
    ) -> Result<VirtualDisplayInfo> {
        let (w, h, hz) = validate_spec(width, height, hz)?;
        let icon_snap = capture_icons_if_user_desktop();
        let _op = self.inner.op_lock.lock().unwrap();
        if !vdisplay_driver::driver_installed() {
            bail!("对方未安装虚拟屏驱动");
        }
        let (slot, peer_slot) = {
            let st = self.inner.state.lock().unwrap();
            if st.displays.len() >= MAX_VIRTUAL_DISPLAYS {
                bail!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS);
            }
            let slot = next_free_remote_slot(&st.displays, &st.config.displays)
                .ok_or_else(|| anyhow!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS))?;
            let peer_slot = next_free_peer_slot(&st.displays, peer_id);
            (slot, peer_slot)
        };

        let guid = derive_remote_guid(peer_id, peer_slot);
        let mut attach_guard = AttachGuard::enter(&self.inner.state);
        let hw = attach_sudo_display(
            &self.list(),
            w,
            h,
            hz,
            dpi_percent,
            guid,
            true,
            topology,
            Some(icon_snap),
            Some(&mut attach_guard),
        )?;
        let info = VirtualDisplayInfo {
            slot,
            id: guid_to_string(&guid),
            guid,
            device_name: hw.device_name,
            adapter_luid: hw.adapter_luid,
            target_id: hw.target_id,
            width: hw.width,
            height: hw.height,
            hz: hw.hz,
            dpi_percent: hw.dpi_percent,
            kind,
            source: DisplaySource::Remote {
                peer_id: peer_id.to_string(),
                peer_name: peer_name.to_string(),
            },
            peer_slot,
            expires_at: None,
        };

        attach_guard.commit(|st| {
            st.displays.push(info.clone());
            st.displays.sort_by_key(|d| d.slot);
        });
        log!(
            "vdisplay: created {:?} slot {} ({}) for {} on {} {}x{}@{}Hz (dpi={})",
            info.kind,
            info.slot,
            info.id,
            peer_name,
            info.device_name,
            info.width,
            info.height,
            info.hz,
            info.dpi_percent
        );
        self.inner.wake.notify_all();
        self.notify();
        Ok(info)
    }

    pub fn close_by_slot(
        &self,
        slot: u8,
        private: bool,
        check: impl FnOnce(&str) -> Result<()>,
    ) -> Result<VirtualDisplayInfo> {
        let live_id = {
            let st = self.inner.state.lock().unwrap();
            st.displays
                .iter()
                .find(|d| d.slot == slot)
                .map(|d| d.id.clone())
        };
        if let Some(id) = live_id {
            check(&id)?;
            return self
                .close_by_id_if_present(&id, private)?
                .with_context(|| format!("虚拟屏不存在: {id}"));
        }
        let guid = derive_persistent_guid(&self.inner.host_id, slot);
        check(&guid_to_string(&guid))?;
        // If a saved persistent slot failed to attach and is not currently in `st.displays`,
        // still allow removing it cleanly from `vdisplays.txt` and best-effort from the driver.
        let _op = self.inner.op_lock.lock().unwrap();
        let saved = {
            let mut st = self.inner.state.lock().unwrap();
            if st.displays.iter().any(|d| d.slot == slot) {
                bail!("虚拟屏状态已变化，请重试 / Display changed; retry");
            }
            remove_persistent_config(&mut st, slot, &self.inner.config_path)?
                .with_context(|| format!("没有序号为 {slot} 的虚拟屏"))?
        };
        let _ = sudo_remove_display(guid);
        self.notify();
        Ok(VirtualDisplayInfo {
            slot: saved.slot,
            id: guid_to_string(&guid),
            guid,
            device_name: String::new(),
            adapter_luid: LUID::default(),
            target_id: 0,
            width: saved.width,
            height: saved.height,
            hz: saved.hz,
            dpi_percent: saved.dpi_percent,
            kind: DisplayKind::Persistent,
            source: DisplaySource::Local,
            peer_slot: 0,
            expires_at: None,
        })
    }

    /// Strict, idempotent teardown of the temporary monitor owned by a privacy
    /// transition. Keep the record on driver error if Windows CCD still shows
    /// the target active; prune it when CCD confirms the target is already gone
    /// (e.g. SudoVDA crashed and Windows retired the virtual output).
    pub(crate) fn close_privacy_temporary_if_present(&self, id: &str) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        close_privacy_temporary_inner(
            &self.inner.state,
            &self.inner.config_path,
            id,
            |d| {
                sudo_remove_display(d.guid)
                    .context("关闭临时隐私屏失败 / Could not remove temporary privacy display")
            },
            confirm_path_removed,
            || self.notify(),
        )
    }

    pub(super) fn close_if_grace_expired(&self, id: &str, deadline: Instant) -> Result<()> {
        self.background(Some(id), |private| {
            let _op = self.inner.op_lock.lock().unwrap();
            if self
                .inner
                .state
                .lock()
                .unwrap()
                .displays
                .iter()
                .any(|d| d.id == id && d.expires_at == Some(deadline))
            {
                self.close_by_id_if_present_locked_with_icons(id, None, private)?;
            }
            Ok(())
        })?;
        Ok(())
    }

    pub fn close_by_id_if_present(&self, id: &str, private: bool) -> Result<Option<VirtualDisplayInfo>> {
        let pre_icons = capture_icons_if_user_desktop();
        let _op = self.inner.op_lock.lock().unwrap();
        self.close_by_id_if_present_locked_with_icons(id, Some(pre_icons), private)
    }

    fn close_by_id_if_present_locked_with_icons(
        &self,
        id: &str,
        pre_icons: Option<Option<crate::desktop_icons::Snapshot>>,
        private: bool,
    ) -> Result<Option<VirtualDisplayInfo>> {
        let _ = crate::desktop::follow();
        let Some((removed, icons)) = close_live_display_if_present(
            &self.inner.state,
            &self.inner.config_path,
            id,
            |item| {
                let icons = pre_icons.unwrap_or_else(capture_icons_if_user_desktop);
                let managed = self.list();
                let guard = CloseLayout::prepare(item, &managed, private)?;
                if let Err(e) = sudo_remove_display(item.guid) {
                    if guard.as_ref().is_some_and(|g| g.detached) {
                        // Reattach only our still-present target; don't replay the old desktop over a hotplug.
                        let target = RetainedOutput {
                            key: TargetKey::from_parts(item.adapter_luid, item.target_id),
                            managed: true,
                        };
                        repair_and_confirm(&[target])
                            .context("Driver remove failed; could not restore the original virtual display")?;
                    }
                    return Err(e.context("驱动未能关闭虚拟屏 / Driver could not close display"));
                }
                Ok((guard.map(Arc::new), icons))
            },
            |item| {
                let guard = self
                    .inner
                    .state
                    .lock()
                    .unwrap()
                    .closing
                    .iter()
                    .find(|c| c.0 == item.guid)
                    .and_then(|c| c.1.clone());
                if let Some(guard) = guard {
                    let key = TargetKey::from_parts(item.adapter_luid, item.target_id);
                    if guard.detached {
                        // Our own modeset made the target inactive; only actual connector departure
                        // now proves Windows processed the asynchronous driver unplug.
                        wait_path_removed_with_ping(
                            Duration::from_millis(1500),
                            || {
                                let (all, _) = query_display_config_raw(QDC_ALL_PATHS)?;
                                Ok(all.iter().any(|p| {
                                    path_key(p) == key
                                        && (p.targetInfo.targetAvailable.as_bool()
                                            || p.flags & DISPLAYCONFIG_PATH_ACTIVE != 0)
                                }))
                            },
                            || {
                                let _ = sudo_ping();
                            },
                        )?;
                    } else {
                        confirm_path_removed(item)?;
                    }
                    // A deliberate privacy toggle supersedes the previous mode's layout.
                    if private == guard.private {
                        guard.finish()?;
                    }
                } else {
                    confirm_path_removed(item)?;
                }
                Ok(())
            },
            || self.notify(),
        )?
        else {
            return Ok(None);
        };
        crate::desktop_icons::schedule_restore(icons);
        log!(
            "vdisplay: closed slot {} ({}) {}",
            removed.slot,
            removed.id,
            removed.device_name
        );
        Ok(Some(removed))
    }

    /// Returns live temporary displays currently owned by `peer_id`.
    pub fn owned_temporary_snapshot(&self, peer_id: &str) -> Vec<crate::proto::VdisplayMemoryEntry> {
        let st = self.inner.state.lock().unwrap();
        st.displays
            .iter()
            .filter(|d| {
                d.kind == DisplayKind::Temporary
                    && matches!(&d.source, DisplaySource::Remote { peer_id: owner, .. } if owner == peer_id)
            })
            .take(crate::proto::MAX_REMEMBERED_VDISPLAYS)
            .map(memory_entry_from_info)
            .collect()
    }

    /// Returns live temporary displays currently owned by `peer_id`, preserving
    /// `saved_index` matches against `requested` remembered specs without creating displays.
    pub fn owned_temporary_snapshot_matched(
        &self,
        peer_id: &str,
        requested: &[crate::proto::VdisplaySpec],
    ) -> Vec<crate::proto::VdisplayMemoryEntry> {
        let st = self.inner.state.lock().unwrap();
        plan_remote_restore(&st.displays, peer_id, requested, st.displays.len()).existing
    }

    /// Restores missing remembered temporary displays for `peer_id` on reconnect,
    /// respecting the host-wide 4-display cap without evicting existing displays.
    pub fn restore_remote_displays(
        &self,
        peer_id: &str,
        peer_name: &str,
        requested: &[crate::proto::VdisplaySpec],
        should_cancel: impl Fn() -> bool,
        mut create: impl FnMut(crate::proto::VdisplaySpec) -> Result<VirtualDisplayInfo>,
    ) -> RestoreOutcome {
        let req = &requested[..requested.len().min(crate::proto::MAX_REMEMBERED_VDISPLAYS)];
        if req.is_empty() {
            return RestoreOutcome {
                snapshot: self.owned_temporary_snapshot(peer_id),
                error: None,
            };
        }
        if !vdisplay_driver::driver_installed() {
            return RestoreOutcome {
                snapshot: self.owned_temporary_snapshot(peer_id),
                error: Some(
                    crate::i18n::tr(
                        "对方未安装虚拟屏驱动，无法恢复已记住的虚拟屏",
                        "Virtual display driver not installed; could not restore remembered displays",
                    )
                    .into(),
                ),
            };
        }
        let plan = plan_remote_restore(&self.list(), peer_id, req, MAX_VIRTUAL_DISPLAYS);
        let mut snapshot = plan.existing;
        let mut matched = snapshot.iter().filter(|e| e.saved_index.is_some()).count();
        let mut first_err: Option<String> = None;
        for (idx, spec) in plan.to_create {
            if should_cancel() {
                log!(
                    "vdisplay: cancelled remaining remembered restore for {peer_name} after disconnect"
                );
                break;
            }
            match create(spec) {
                Ok(info) => {
                    let mut entry = memory_entry_from_info(&info);
                    entry.saved_index = Some(idx);
                    snapshot.push(entry);
                    matched += 1;
                }
                Err(e) => {
                    log!("vdisplay: failed to restore remembered slot {idx} for {peer_name}: {e:#}");
                    first_err.get_or_insert_with(|| format!("{e:#}"));
                }
            }
        }
        let error = if matched < req.len() {
            if plan.skipped_due_to_limit > 0 && first_err.is_none() {
                Some(format!(
                    "{} {matched}/{}",
                    crate::i18n::tr(
                        "虚拟屏名额不足，已恢复",
                        "Virtual display limit reached; restored"
                    ),
                    req.len(),
                ))
            } else if let Some(err) = first_err {
                Some(format!(
                    "{} {matched}/{} ({err})",
                    crate::i18n::tr("部分虚拟屏未能恢复，已恢复", "Restored"),
                    req.len(),
                ))
            } else {
                Some(format!(
                    "{} {matched}/{}",
                    crate::i18n::tr("已恢复虚拟屏", "Restored virtual displays"),
                    req.len(),
                ))
            }
        } else {
            None
        };
        RestoreOutcome { snapshot, error }
    }

    /// Cancels the 2-minute deletion grace timer for all temporary/auto displays owned by `peer_id`.
    pub fn on_peer_connected(&self, peer_id: &str) {
        let mut changed = false;
        {
            let _op = self.inner.op_lock.lock().unwrap();
            let mut st = self.inner.state.lock().unwrap();
            for d in &mut st.displays {
                if let DisplaySource::Remote { peer_id: owner, .. } = &d.source
                    && owner == peer_id
                    && d.expires_at.take().is_some()
                {
                    changed = true;
                }
            }
        }
        if changed {
            log!("vdisplay: cancelled grace timer for reconnected peer {peer_id}");
            self.notify();
        }
    }

    /// Transfers ownership of non-persistent remote virtual displays during an authorized desktop takeover.
    pub(crate) fn transfer_owner(&self, from: &str, to: &str, to_name: &str) {
        if from == to {
            return;
        }
        let next_name = if to_name.is_empty() { to } else { to_name };
        let mut changed = false;
        {
            let _op = self.inner.op_lock.lock().unwrap();
            let mut st = self.inner.state.lock().unwrap();
            for d in &mut st.displays {
                if let DisplaySource::Remote { peer_id, peer_name } = &mut d.source
                    && peer_id == from
                {
                    *peer_id = to.to_owned();
                    *peer_name = next_name.to_owned();
                    if d.kind != DisplayKind::Persistent && d.expires_at.take().is_some() {
                        // Adopted by the successor; its disconnect will arm expiry.
                    }
                    changed = true;
                }
            }
        }
        if changed {
            log!("vdisplay: transferred remote display ownership {from} -> {to}");
            self.notify();
        }
    }

    /// Starts the 2-minute deletion grace timer for temporary/auto displays owned by `peer_id`.
    pub fn on_peer_disconnected(&self, peer_id: &str, protected: &[String]) {
        let mut changed = false;
        {
            let _op = self.inner.op_lock.lock().unwrap();
            // A reconnect may register before this idle notification acquires the display lock.
            if crate::host::peer_has_desktop(peer_id) {
                return;
            }
            let deadline = Instant::now() + TEMP_GRACE_DURATION;
            let mut st = self.inner.state.lock().unwrap();
            for d in &mut st.displays {
                if d.kind != DisplayKind::Persistent
                    && d.expires_at.is_none()
                    && let DisplaySource::Remote { peer_id: owner, .. } = &d.source
                    && owner == peer_id
                    && !protected.iter().any(|id| id == &d.id)
                {
                    d.expires_at = Some(deadline);
                    changed = true;
                }
            }
        }
        if changed {
            log!(
                "vdisplay: started {}s grace timer for peer {peer_id}",
                TEMP_GRACE_DURATION.as_secs()
            );
            self.notify();
        }
    }

    /// Both recovery paths call this only after the layout is verified and the marker cleared.
    pub(crate) fn resume_idle_expiry(&self) {
        self.spawn_pending_restore();
        let owners = {
            let st = self.inner.state.lock().unwrap();
            st.displays
                .iter()
                .filter_map(|d| match &d.source {
                    DisplaySource::Remote { peer_id, .. }
                        if d.kind != DisplayKind::Persistent && d.expires_at.is_none() =>
                    {
                        Some(peer_id.clone())
                    }
                    _ => None,
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        for peer in owners {
            self.on_peer_disconnected(&peer, &[]);
        }
    }

    fn retire_auto_if_physical(&self) -> Result<()> {
        let mut retired = Vec::new();
        let result = self.background(None, |_| {
            // Recheck both the slot and the live replacement under the display + driver locks.
            let Ok(_op) = self.inner.op_lock.try_lock() else { return Ok(()); };
            if crate::desktop::active_rdp_session() { return Ok(()); }
            crate::desktop::follow()?;
            let managed = self.list();
            let (paths, modes) = crate::ccd::query_active_config()?;
            if crate::privacy::physical_output_ready(&paths, &modes, &managed) {
                for d in managed.iter().filter(|d| d.kind == DisplayKind::Auto) {
                    if let Some(removed) = self.close_by_id_if_present_locked_with_icons(&d.id, None, false)? {
                        retired.push(removed.id);
                    }
                }
            }
            Ok(())
        });
        // Notify only confirmed removals, outside the display and driver locks.
        for id in retired {
            crate::host::close_detached_for_display(&id);
            log!("vdisplay: physical output returned; removed auto display {id}");
        }
        result.map(|_| ())
    }

    /// Closes every active virtual display. When `clear_persistent_config` is true
    /// (e.g. driver uninstall), persisted persistent-display entries are also cleared.
    pub fn close_all(&self, clear_persistent_config: bool) {
        let _op = self.inner.op_lock.lock().unwrap();
        let items = {
            let mut st = self.inner.state.lock().unwrap();
            st.closing.clear();
            let items = std::mem::take(&mut st.displays);
            release_sudo_if_idle(&st);
            if clear_persistent_config {
                st.config.displays.clear();
                let _ = st.config.save(&self.inner.config_path);
            }
            items
        };
        for item in &items {
            if let Err(e) = sudo_remove_display(item.guid) {
                log!("vdisplay: close_all remove {} failed: {e:#}", item.id);
            }
        }
        if !items.is_empty() {
            thread::sleep(Duration::from_millis(150));
            self.notify();
        }
    }

    /// Installs the SudoVDA driver and updates `driver_state`.
    pub fn install_driver(&self) -> Result<()> {
        let _op = self.inner.op_lock.lock().unwrap();
        {
            let mut st = self.inner.state.lock().unwrap();
            st.driver_override = Some(DriverState::Installing);
        }
        self.notify();
        crate::host::before_display_driver_write();
        let res = without_sudo_handle(vdisplay_driver::install_driver);
        {
            let mut st = self.inner.state.lock().unwrap();
            st.driver_override = match &res {
                Ok(()) => None,
                Err(e) => Some(DriverState::Failed(format!("{e:#}"))),
            };
            st.driver_probe_cache = Some((Instant::now(), res.is_ok()));
        }
        self.notify();
        res
    }

    /// Closes all virtual displays (clearing persistent entries) and uninstalls SudoVDA.
    pub fn uninstall_driver(&self) -> Result<()> {
        self.close_all(true);
        let _op = self.inner.op_lock.lock().unwrap();
        crate::host::before_display_driver_write();
        let res = without_sudo_handle(vdisplay_driver::uninstall_driver);
        {
            let mut st = self.inner.state.lock().unwrap();
            st.driver_override = None;
            st.driver_probe_cache = Some((Instant::now(), vdisplay_driver::driver_installed()));
        }
        self.notify();
        res
    }

    /// Stops the watchdog thread and removes displays.
    ///
    /// When `keep_persistent` is true (service helper restart / handoff), only
    /// temporary and auto displays go: the next process would not know them,
    /// so they would never expire. Persistent ones stay for the next process
    /// to claim within SudoVDA's 3 s watchdog without a flicker; on a real
    /// service stop the watchdog removes them after ~3 s. Otherwise all go.
    pub fn shutdown(&self, keep_persistent: bool) {
        self.inner.stop.store(true, Ordering::SeqCst);
        // Taking the lock first means the watchdog is either before its stop
        // check or already waiting, so the wakeup is not lost.
        drop(self.inner.state.lock().unwrap());
        self.inner.wake.notify_all();
        if let Some(h) = self.inner.watchdog.lock().unwrap().take() {
            let _ = h.join();
        }
        if !keep_persistent {
            self.close_all(false);
            return;
        }
        let _op = self.inner.op_lock.lock().unwrap();
        let gone: Vec<VirtualDisplayInfo> = {
            let mut st = self.inner.state.lock().unwrap();
            let (gone, kept) = std::mem::take(&mut st.displays)
                .into_iter()
                .partition(|d| d.kind != DisplayKind::Persistent);
            st.displays = kept;
            release_sudo_if_idle(&st);
            gone
        };
        // No waiting for the path to go (`close_by_id`): the next process may
        // not start until this one is done.
        for d in &gone {
            match sudo_remove_display(d.guid) {
                Ok(()) => log!(
                    "vdisplay: removed {} slot {} ({}) before handing over",
                    d.kind.as_str(),
                    d.slot,
                    d.id
                ),
                Err(e) => log!("vdisplay: remove {} before handing over failed: {e:#}", d.id),
            }
        }
    }
}
