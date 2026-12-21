//! macOS built-in virtual display manager powered by CoreGraphics
//! `CGVirtualDisplay`.
//!
//! Mirrors the Windows `VirtualDisplayManager` public API and lifecycle:
//! - Persistent displays created locally (Settings / CLI): persisted to
//!   `vdisplays.txt` next to `device.key` and restored on start.
//! - Temporary / Auto displays created by a remote controller: kept for
//!   `TEMP_GRACE_DURATION` (120 s) after disconnect so reconnects are seamless,
//!   then torn down automatically by the background reaper thread.
//! - Up to `MAX_VIRTUAL_DISPLAYS` (4) simultaneous virtual displays.

#![allow(dead_code)]

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};

use crate::{
    log, macsys, store,
    vdisplay_driver::{self, VirtualDisplayHandle},
};

#[derive(Clone, Copy)]
pub(crate) enum BuiltinHost { Local, Remote }

impl BuiltinHost {
    pub(crate) fn require(self, capability: vdisplay_driver::BuiltinCapability) -> Result<()> {
        use vdisplay_driver::BuiltinCapability::*;
        let (zh, en) = match (self, capability) {
            (_, Ready) => return Ok(()),
            (Self::Local, Unsupported) => ("当前 macOS 系统不支持内置虚拟屏", "This Mac does not support built-in virtual displays"),
            (Self::Local, Unavailable) => ("当前 macOS 会话无法使用内置虚拟屏", "Built-in virtual displays are unavailable in this macOS session"),
            (Self::Remote, Unsupported) => ("对方 macOS 系统不支持内置虚拟屏", "The remote Mac does not support built-in virtual displays"),
            (Self::Remote, Unavailable) => ("对方 macOS 会话无法使用内置虚拟屏", "Built-in virtual displays are unavailable in the remote macOS session"),
        };
        bail!("{}", crate::i18n::tr(zh, en))
    }
}

fn remote_restore_error_text(capability: vdisplay_driver::BuiltinCapability) -> Option<(&'static str, &'static str)> {
    use vdisplay_driver::BuiltinCapability::*;
    match capability {
        Ready => None,
        Unsupported => Some((
            "对方 macOS 系统不支持内置虚拟屏，无法恢复已记住的虚拟屏",
            "The remote Mac does not support built-in virtual displays; remembered displays could not be restored",
        )),
        Unavailable => Some((
            "对方当前的 macOS 会话无法使用内置虚拟屏，无法恢复已记住的虚拟屏",
            "Built-in virtual displays are unavailable in the current remote macOS session; remembered displays could not be restored",
        )),
    }
}

pub const MAX_VIRTUAL_DISPLAYS: usize = 4;
pub const MIN_LONG_SIDE: u16 = 1280;
pub const MAX_LONG_SIDE: u16 = 3840;
pub const MIN_SHORT_SIDE: u16 = 720;
pub const MAX_SHORT_SIDE: u16 = 2160;
pub const MIN_HZ: u16 = 60;
pub const MAX_HZ: u16 = 240;

pub const DEFAULT_WIDTH: u16 = 1920;
pub const DEFAULT_HEIGHT: u16 = 1080;
pub const DEFAULT_HZ: u16 = 60;

/// How long temporary/auto displays survive after the creating controller disconnects.
pub const TEMP_GRACE_DURATION: Duration = Duration::from_secs(120);

const REMOVE_WAIT_TIMEOUT: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayKind {
    Persistent,
    Temporary,
    Auto,
}

impl DisplayKind {
    pub fn as_str(self) -> &'static str {
        match self {
            DisplayKind::Persistent => "persistent",
            DisplayKind::Temporary => "temporary",
            DisplayKind::Auto => "auto",
        }
    }

    pub fn to_wire(self) -> u8 {
        match self {
            DisplayKind::Persistent => crate::proto::VDISP_KIND_PERSISTENT,
            DisplayKind::Temporary => crate::proto::VDISP_KIND_TEMP,
            DisplayKind::Auto => crate::proto::VDISP_KIND_AUTO,
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim() {
            "persistent" => Some(DisplayKind::Persistent),
            "temporary" => Some(DisplayKind::Temporary),
            "auto" => Some(DisplayKind::Auto),
            _ => None,
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            DisplayKind::Persistent => "常驻",
            DisplayKind::Temporary => "临时",
            DisplayKind::Auto => "自动",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DisplaySource {
    Local,
    Remote { peer_id: String, peer_name: String },
}

#[derive(Clone, Debug)]
pub struct VirtualDisplayInfo {
    /// 1-based display slot ("虚拟屏 1", "虚拟屏 2", ...), taking the smallest free number.
    pub slot: u8,
    /// Stable lowercase UUID v5 string derived from owner + slot.
    pub id: String,
    /// Human-readable macOS display identifier, e.g. `display:4`.
    pub device_name: String,
    /// CoreGraphics `CGDirectDisplayID`.
    pub target_id: u32,
    pub width: u16,
    pub height: u16,
    pub hz: u16,
    pub dpi_percent: u16,
    pub kind: DisplayKind,
    pub source: DisplaySource,
    /// For `Remote` displays, the per-peer slot index used to derive a deterministic ID.
    pub peer_slot: u8,
    /// Set when the creating controller disconnects; deleted once elapsed.
    pub expires_at: Option<Instant>,
}

impl VirtualDisplayInfo {
    pub fn expires_in_secs(&self) -> Option<u64> {
        self.expires_at
            .map(|t| t.saturating_duration_since(Instant::now()).as_secs())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriverState {
    NotInstalled,
    Installing,
    Installed,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPersistentDisplay {
    pub slot: u8,
    pub width: u16,
    pub height: u16,
    pub hz: u16,
    pub dpi_percent: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PersistentConfig {
    pub last_width: u16,
    pub last_height: u16,
    pub last_hz: u16,
    pub displays: Vec<SavedPersistentDisplay>,
}

impl Default for PersistentConfig {
    fn default() -> Self {
        Self {
            last_width: DEFAULT_WIDTH,
            last_height: DEFAULT_HEIGHT,
            last_hz: DEFAULT_HZ,
            displays: Vec::new(),
        }
    }
}

pub fn config_path(key_path: &Path) -> PathBuf {
    key_path.with_file_name("vdisplays.txt")
}

impl PersistentConfig {
    pub fn load(path: &Path) -> Self {
        let mut cfg = Self::default();
        let Ok(text) = std::fs::read_to_string(path) else {
            return cfg;
        };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let f: Vec<&str> = line.split('\t').collect();
            match f[0] {
                "last" if f.len() >= 4 => {
                    if let (Ok(w), Ok(h), Ok(raw_hz)) = (
                        f[1].parse::<u16>(),
                        f[2].parse::<u16>(),
                        f[3].parse::<u16>(),
                    ) && let Ok((w, h, hz)) = validate_spec(w, h, if raw_hz == 59 { 60 } else { raw_hz })
                    {
                        cfg.last_width = w;
                        cfg.last_height = h;
                        cfg.last_hz = hz;
                    }
                }
                "display" if f.len() >= 5 => {
                    if let (Ok(slot), Ok(w), Ok(h), Ok(raw_hz)) = (
                        f[1].parse::<u8>(),
                        f[2].parse::<u16>(),
                        f[3].parse::<u16>(),
                        f[4].parse::<u16>(),
                    ) && (1..=MAX_VIRTUAL_DISPLAYS as u8).contains(&slot)
                        && let Ok((w, h, hz)) = validate_spec(w, h, if raw_hz == 59 { 60 } else { raw_hz })
                    {
                        let dpi = f
                            .get(5)
                            .and_then(|s| s.parse::<u16>().ok())
                            .unwrap_or(0);
                        if !cfg.displays.iter().any(|d| d.slot == slot) {
                            cfg.displays.push(SavedPersistentDisplay {
                                slot,
                                width: w,
                                height: h,
                                hz,
                                dpi_percent: dpi,
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        cfg.displays.sort_by_key(|d| d.slot);
        cfg.displays.truncate(MAX_VIRTUAL_DISPLAYS);
        cfg
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let mut out = String::from("# remote-control virtual displays v1\n");
        out += &format!(
            "last\t{}\t{}\t{}\n",
            self.last_width, self.last_height, self.last_hz
        );
        for d in &self.displays {
            out += &format!(
                "display\t{}\t{}\t{}\t{}\t{}\n",
                d.slot, d.width, d.height, d.hz, d.dpi_percent
            );
        }
        store::write_atomic(path, out.as_bytes())
    }

    pub fn next_free_slot(&self) -> Option<u8> {
        (1..=MAX_VIRTUAL_DISPLAYS as u8)
            .find(|s| !self.displays.iter().any(|d| d.slot == *s))
    }
}

/// Validates and normalizes a custom virtual display specification:
/// - Long side: 1280..=3840, short side: 720..=2160 (both landscape and portrait allowed)
/// - Refresh rate: 60..=240 Hz
/// - Odd width or height is rounded down by 1 (video encoders require even dimensions)
pub fn validate_spec(width: u16, height: u16, hz: u16) -> Result<(u16, u16, u16)> {
    let long = width.max(height);
    let short = width.min(height);
    if !(MIN_LONG_SIDE..=MAX_LONG_SIDE).contains(&long)
        || !(MIN_SHORT_SIDE..=MAX_SHORT_SIDE).contains(&short)
    {
        bail!(
            "{width}×{height} 不支持：长边要 {MIN_LONG_SIDE}–{MAX_LONG_SIDE}，短边要 {MIN_SHORT_SIDE}–{MAX_SHORT_SIDE}（横竖都行）"
        );
    }
    if !(MIN_HZ..=MAX_HZ).contains(&hz) {
        bail!("刷新率范围：{} 到 {} Hz", MIN_HZ, MAX_HZ);
    }
    Ok((width & !1, height & !1, hz))
}

/// Deterministic UUID v5 string and 32-bit serial for a locally created persistent virtual display.
fn derive_persistent_identity(host_id: &str, slot: u8) -> (String, u32) {
    derive_identity(b"rc-vdisplay-persistent-v1", host_id.as_bytes(), slot)
}

/// Deterministic UUID v5 string and 32-bit serial for a controller-created virtual display.
fn derive_remote_identity(peer_id: &str, peer_slot: u8) -> (String, u32) {
    derive_identity(b"rc-vdisplay-remote-v1", peer_id.as_bytes(), peer_slot)
}

fn derive_identity(domain: &[u8], owner: &[u8], index: u8) -> (String, u32) {
    let mut h = Sha256::new();
    h.update(domain);
    h.update([0]);
    h.update(owner);
    h.update([0, index]);
    let d = h.finalize();
    let d1 = u32::from_be_bytes([d[0], d[1], d[2], d[3]]);
    let d2 = u16::from_be_bytes([d[4], d[5]]);
    let d3 = (u16::from_be_bytes([d[6], d[7]]) & 0x0FFF) | 0x5000;
    let mut d4 = [0u8; 8];
    d4.copy_from_slice(&d[8..16]);
    d4[0] = (d4[0] & 0x3F) | 0x80;
    let id = format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        d1, d2, d3, d4[0], d4[1], d4[2], d4[3], d4[4], d4[5], d4[6], d4[7],
    );
    let serial = if d1 == 0 { 1 } else { d1 };
    (id, serial)
}

/// What `reconcile_displays` changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReconcileReport {
    pub pruned_ephemeral: usize,
    pub restored_persistent: usize,
    pub failed_persistent: usize,
    pub refreshed_names: usize,
    pub skipped: bool,
}

impl ReconcileReport {
    pub fn changed(self) -> bool {
        self.pruned_ephemeral > 0
            || self.restored_persistent > 0
            || self.failed_persistent > 0
            || self.refreshed_names > 0
    }
}

/// The remembered displays a reconnecting controller got back.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct RestoreOutcome {
    pub snapshot: Vec<crate::proto::VdisplayMemoryEntry>,
    pub error: Option<String>,
}

/// The Windows viewer opens a 1280×720 placeholder on a no-display hint.
/// Set the platform before that hint, without advertising any real source.
pub(crate) fn no_display_info() -> crate::proto::Msg {
    crate::proto::Msg::Info {
        width: 1280,
        height: 720,
        encoder: String::new(),
        streaming: crate::proto::Streaming {
            host_mac: true,
            ..Default::default()
        },
    }
}

fn memory_entry_from_info(d: &VirtualDisplayInfo) -> crate::proto::VdisplayMemoryEntry {
    crate::proto::VdisplayMemoryEntry {
        id: d.id.clone(),
        spec: crate::proto::VdisplaySpec {
            width: d.width,
            height: d.height,
            hz: d.hz,
            dpi_percent: d.dpi_percent,
        },
        saved_index: None,
    }
}

struct RestorePlan {
    existing: Vec<crate::proto::VdisplayMemoryEntry>,
    to_create: Vec<(u8, crate::proto::VdisplaySpec)>,
    skipped_due_to_limit: usize,
}

fn plan_remote_restore(
    displays: &[VirtualDisplayInfo],
    peer_id: &str,
    requested: &[crate::proto::VdisplaySpec],
    max_total: usize,
) -> RestorePlan {
    let mut existing: Vec<crate::proto::VdisplayMemoryEntry> = displays
        .iter()
        .filter(|d| {
            d.kind == DisplayKind::Temporary
                && matches!(&d.source, DisplaySource::Remote { peer_id: owner, .. } if owner == peer_id)
        })
        .take(crate::proto::MAX_REMEMBERED_VDISPLAYS)
        .map(memory_entry_from_info)
        .collect();
    let req = &requested[..requested.len().min(crate::proto::MAX_REMEMBERED_VDISPLAYS)];
    let mut matched_req = vec![false; req.len()];

    // Pass 1: exact (w, h, hz, dpi_percent) match.
    for (i, want) in req.iter().enumerate() {
        if let Some(entry) = existing
            .iter_mut()
            .find(|e| e.saved_index.is_none() && e.spec == *want)
        {
            entry.saved_index = Some(i as u8);
            matched_req[i] = true;
        }
    }
    // Pass 2: fallback (w, h, hz) match when DPI was adjusted.
    for (i, want) in req.iter().enumerate() {
        if matched_req[i] {
            continue;
        }
        if let Some(entry) = existing.iter_mut().find(|e| {
            e.saved_index.is_none()
                && e.spec.width == want.width
                && e.spec.height == want.height
                && e.spec.hz == want.hz
        }) {
            entry.saved_index = Some(i as u8);
            matched_req[i] = true;
        }
    }

    let free_slots = max_total.saturating_sub(displays.len());
    let mut to_create = Vec::new();
    let mut skipped_due_to_limit = 0;
    for (i, want) in req.iter().enumerate() {
        if matched_req[i] {
            continue;
        }
        if to_create.len() < free_slots {
            to_create.push((i as u8, *want));
        } else {
            skipped_due_to_limit += 1;
        }
    }
    RestorePlan {
        existing,
        to_create,
        skipped_due_to_limit,
    }
}

fn next_free_persistent_slot(
    displays: &[VirtualDisplayInfo],
    saved: &[SavedPersistentDisplay],
) -> Option<u8> {
    (1..=MAX_VIRTUAL_DISPLAYS as u8)
        .find(|s| !displays.iter().any(|d| d.slot == *s) && !saved.iter().any(|d| d.slot == *s))
}

fn next_free_remote_slot(
    displays: &[VirtualDisplayInfo],
    saved: &[SavedPersistentDisplay],
) -> Option<u8> {
    next_free_persistent_slot(displays, saved)
        .or_else(|| (1..=MAX_VIRTUAL_DISPLAYS as u8).find(|s| !displays.iter().any(|d| d.slot == *s)))
}

fn next_free_peer_slot(displays: &[VirtualDisplayInfo], peer_id: &str) -> u8 {
    for idx in 0..MAX_VIRTUAL_DISPLAYS as u8 {
        // A transferred display keeps its live CoreGraphics identity. Don't reuse
        // the original creator's ID while that display still exists.
        let (id, _) = derive_remote_identity(peer_id, idx);
        let used = displays.iter().any(|d| d.id == id);
        if !used {
            return idx;
        }
    }
    0
}

/// Metadata only. The caller is responsible for authorizing the handoff.
fn transfer_remote_infos<'a>(
    displays: impl Iterator<Item = &'a mut VirtualDisplayInfo>,
    from: &str,
    to: &str,
    to_name: &str,
) -> bool {
    if from.is_empty() || to.is_empty() || from == to { return false; }
    let next_name = if to_name.is_empty() { to } else { to_name };
    let mut changed = false;
    for d in displays {
        if d.kind != DisplayKind::Persistent
            && let DisplaySource::Remote { peer_id, peer_name } = &mut d.source
            && peer_id == from
        {
            to.clone_into(peer_id);
            // Keep the successor's readable device name; fall back to peer_id if empty.
            next_name.clone_into(peer_name);
            d.expires_at = None;
            changed = true;
        }
    }
    changed
}

/// Set a single disconnect deadline without extending it on repeated notices.
fn schedule_remote_expiry<'a>(
    displays: impl Iterator<Item = &'a mut VirtualDisplayInfo>,
    peer_id: &str,
    protected: &[String],
    deadline: Instant,
) -> bool {
    let mut changed = false;
    for d in displays {
        if d.kind != DisplayKind::Persistent
            && d.expires_at.is_none()
            && matches!(&d.source, DisplaySource::Remote { peer_id: owner, .. } if owner == peer_id)
            && !protected.contains(&d.id)
        {
            d.expires_at = Some(deadline);
            changed = true;
        }
    }
    changed
}

struct LiveDisplay {
    info: VirtualDisplayInfo,
    handle: VirtualDisplayHandle,
}

struct State {
    displays: Vec<LiveDisplay>,
    config: PersistentConfig,
}

struct ManagerInner {
    host_id: String,
    config_path: PathBuf,
    builtin_probe: Mutex<Option<(Instant, vdisplay_driver::BuiltinCapability)>>,
    /// Serializes mutating CoreGraphics display creation/removal without blocking state reads.
    op_lock: Mutex<()>,
    state: Mutex<State>,
    on_change: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    stop: AtomicBool,
    wake: Condvar,
    reaper: Mutex<Option<JoinHandle<()>>>,
    restore_thread: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Clone)]
pub struct VirtualDisplayManager {
    inner: Arc<ManagerInner>,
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
            builtin_probe: Mutex::new(None),
            op_lock: Mutex::new(()),
            state: Mutex::new(State {
                displays: Vec::new(),
                config,
            }),
            on_change: Mutex::new(on_change),
            stop: AtomicBool::new(false),
            wake: Condvar::new(),
            reaper: Mutex::new(None),
            restore_thread: Mutex::new(None),
        });
        let mgr = Self { inner };
        mgr.start_reaper();
        mgr
    }

    pub fn set_on_change(&self, cb: Arc<dyn Fn() + Send + Sync>) {
        *self.inner.on_change.lock().unwrap() = Some(cb);
    }

    fn notify(&self) {
        let cb = self.inner.on_change.lock().unwrap().clone();
        if let Some(cb) = cb {
            cb();
        }
    }

    fn start_reaper(&self) {
        let mgr = self.clone();
        let handle = thread::Builder::new()
            .name("vdisplay-reaper".into())
            .spawn(move || {
                let inner = &mgr.inner;
                let mut st = inner.state.lock().unwrap();
                while !inner.stop.load(Ordering::Relaxed) {
                    if st.displays.is_empty() {
                        st = inner.wake.wait(st).unwrap();
                        continue;
                    }
                    let now = Instant::now();
                    let has_terminated = st.displays.iter().any(|d| d.handle.is_terminated());
                    let expired: Vec<(String, Instant)> = st
                        .displays
                        .iter()
                        .filter_map(|d| {
                            let deadline = d.info.expires_at?;
                            (deadline <= now).then(|| (d.info.id.clone(), deadline))
                        })
                        .collect();
                    drop(st);

                    if has_terminated && !inner.stop.load(Ordering::Relaxed) {
                        match mgr.reconcile_displays() {
                            Ok(rep) if rep.changed() => {
                                log!("vdisplay: reaper reconciled terminated displays: {rep:?}");
                            }
                            Ok(_) => {}
                            Err(e) => log!("vdisplay: reaper reconcile failed: {e:#}"),
                        }
                    }

                    for (id, deadline) in expired {
                        if inner.stop.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Err(e) = mgr.close_if_grace_expired(&id, deadline) {
                            log!("vdisplay: failed to remove expired display {id}: {e:#}");
                        }
                    }

                    st = inner.state.lock().unwrap();
                    if !inner.stop.load(Ordering::Relaxed) {
                        st = inner.wake.wait_timeout(st, Duration::from_secs(1)).unwrap().0;
                    }
                }
            })
            .ok();
        *self.inner.reaper.lock().unwrap() = handle;
    }

    fn close_if_grace_expired(&self, id: &str, deadline: Instant) -> Result<()> {
        let changed = {
            let _op = self.inner.op_lock.lock().unwrap();
            let should_close = self
                .inner
                .state
                .lock()
                .unwrap()
                .displays
                .iter()
                .any(|d| d.info.id == id && d.info.expires_at == Some(deadline));
            if should_close {
                self.close_by_id_locked(id)?.1
            } else {
                false
            }
        };
        if changed {
            self.notify();
        }
        Ok(())
    }

    pub fn cleanup_expired(&self) -> Result<()> {
        let now = Instant::now();
        let expired: Vec<(String, Instant)> = self
            .inner
            .state
            .lock()
            .unwrap()
            .displays
            .iter()
            .filter_map(|d| {
                let deadline = d.info.expires_at?;
                (deadline <= now).then(|| (d.info.id.clone(), deadline))
            })
            .collect();
        for (id, deadline) in expired {
            self.close_if_grace_expired(&id, deadline)?;
        }
        Ok(())
    }

    pub fn has_active_physical_output(&self) -> bool {
        let Ok(active) = macsys::try_active_displays() else {
            return true;
        };
        let virtual_ids: Vec<u32> = self
            .inner
            .state
            .lock()
            .unwrap()
            .displays
            .iter()
            .filter(|d| !d.handle.is_terminated())
            .map(|d| d.info.target_id)
            .collect();
        active.into_iter().any(|id| !virtual_ids.contains(&id))
    }

    /// Restores saved persistent virtual displays from `vdisplays.txt` in a background thread.
    pub fn restore_persistent(&self) {
        let prev = {
            let mut slot = self.inner.restore_thread.lock().unwrap();
            if self.inner.stop.load(Ordering::Acquire) {
                return;
            }
            if slot.as_ref().is_some_and(|h| !h.is_finished()) {
                return;
            }
            let prev = slot.take();
            let mgr = self.clone();
            match thread::Builder::new()
                .name("vdisplay-restore".into())
                .spawn(move || {
                    let saved = mgr.inner.state.lock().unwrap().config.displays.clone();
                    if saved.is_empty() || !vdisplay_driver::driver_installed() {
                        return;
                    }
                    log!("vdisplay: restoring {} persistent virtual display(s)", saved.len());
                    for d in saved {
                        if mgr.inner.stop.load(Ordering::Acquire) {
                            break;
                        }
                        if let Err(e) = mgr.create_persistent(
                            Some(d.slot),
                            d.width,
                            d.height,
                            d.hz,
                            d.dpi_percent,
                        ) {
                            log!("vdisplay: failed to restore persistent slot {}: {e:#}", d.slot);
                        }
                    }
                }) {
                Ok(handle) => *slot = Some(handle),
                Err(e) => log!("vdisplay: could not start persistent restore: {e:#}"),
            }
            prev
        };
        if let Some(prev) = prev {
            let _ = prev.join();
        }
    }

    /// Settings uses the native capability directly, not a driver installation result.
    pub(crate) fn builtin_capability(&self, fresh: bool) -> vdisplay_driver::BuiltinCapability {
        let mut cache = self.inner.builtin_probe.lock().unwrap();
        if !fresh && let Some((at, capability)) = *cache && at.elapsed() < Duration::from_secs(2) {
            return capability;
        }
        let capability = vdisplay_driver::probe_builtin();
        *cache = Some((Instant::now(), capability));
        capability
    }

    /// The existing remote protocol has no separate built-in capability token.
    pub fn driver_state(&self, fresh: bool) -> DriverState {
        match self.builtin_capability(fresh) {
            vdisplay_driver::BuiltinCapability::Ready => DriverState::Installed,
            _ => DriverState::NotInstalled,
        }
    }

    pub fn list(&self) -> Vec<VirtualDisplayInfo> {
        let mut list: Vec<VirtualDisplayInfo> = self
            .inner
            .state
            .lock()
            .unwrap()
            .displays
            .iter()
            .filter(|d| !d.handle.is_terminated())
            .map(|d| d.info.clone())
            .collect();
        list.sort_by_key(|d| d.slot);
        list
    }

    pub fn list_live(&self) -> Vec<VirtualDisplayInfo> {
        let Ok(active) = macsys::try_active_displays() else {
            return self.list();
        };
        let mut list: Vec<VirtualDisplayInfo> = self
            .inner
            .state
            .lock()
            .unwrap()
            .displays
            .iter()
            .filter(|d| !d.handle.is_terminated() && active.contains(&d.info.target_id))
            .map(|d| d.info.clone())
            .collect();
        list.sort_by_key(|d| d.slot);
        list
    }

    pub fn last_local_spec(&self) -> (u16, u16, u16) {
        let st = self.inner.state.lock().unwrap();
        (st.config.last_width, st.config.last_height, st.config.last_hz)
    }

    /// Reconciles tracked displays and saved persistent entries against live CoreGraphics
    /// active displays:
    /// - Prunes terminated or missing `Temporary` / `Auto` displays.
    /// - Re-creates missing or terminated `Persistent` displays from `vdisplays.txt`.
    pub fn reconcile_displays(&self) -> Result<ReconcileReport> {
        let _op = self.inner.op_lock.lock().unwrap();
        if self.inner.stop.load(Ordering::Acquire) || !vdisplay_driver::driver_installed() {
            return Ok(ReconcileReport {
                skipped: true,
                ..Default::default()
            });
        }
        let active = macsys::try_active_displays()?;
        let mut report = ReconcileReport::default();
        let mut to_restore: Vec<SavedPersistentDisplay> = Vec::new();
        let mut dropped_handles: Vec<VirtualDisplayHandle> = Vec::new();

        {
            let mut st = self.inner.state.lock().unwrap();
            let mut kept = Vec::with_capacity(st.displays.len());
            let mut live_slots = Vec::new();

            for entry in std::mem::take(&mut st.displays) {
                let alive =
                    !entry.handle.is_terminated() && active.contains(&entry.info.target_id);
                if alive {
                    live_slots.push(entry.info.slot);
                    kept.push(entry);
                } else if entry.info.kind == DisplayKind::Persistent {
                    if !st.config.displays.iter().any(|s| s.slot == entry.info.slot) {
                        to_restore.push(SavedPersistentDisplay {
                            slot: entry.info.slot,
                            width: entry.info.width,
                            height: entry.info.height,
                            hz: entry.info.hz,
                            dpi_percent: entry.info.dpi_percent,
                        });
                    }
                    dropped_handles.push(entry.handle);
                } else {
                    log!(
                        "vdisplay: reconcile pruned inactive {:?} slot {} ({}) {}",
                        entry.info.kind,
                        entry.info.slot,
                        entry.info.id,
                        entry.info.device_name
                    );
                    dropped_handles.push(entry.handle);
                    report.pruned_ephemeral += 1;
                }
            }
            st.displays = kept;

            to_restore.truncate(MAX_VIRTUAL_DISPLAYS.saturating_sub(live_slots.len()));
            let mut live_count = live_slots.len() + to_restore.len();
            for s in &st.config.displays {
                if live_slots.contains(&s.slot) || to_restore.iter().any(|p| p.slot == s.slot) {
                    continue;
                }
                if live_count >= MAX_VIRTUAL_DISPLAYS {
                    break;
                }
                to_restore.push(s.clone());
                live_count += 1;
            }
        }

        // Release dead handles outside the state lock.
        drop(dropped_handles);

        to_restore.sort_by_key(|d| d.slot);
        for saved in to_restore {
            if self.inner.stop.load(Ordering::Acquire) {
                break;
            }
            let (id, serial) = derive_persistent_identity(&self.inner.host_id, saved.slot);
            let name = format!("Remote Control Virtual {}", saved.slot);
            log!(
                "vdisplay: reconcile restoring persistent slot {} ({}x{}@{}Hz)",
                saved.slot,
                saved.width,
                saved.height,
                saved.hz
            );
            match self.spawn_handle(&name, serial, saved.width, saved.height, saved.hz, saved.dpi_percent) {
                Ok(handle) => {
                    if self.inner.stop.load(Ordering::Acquire) {
                        let display_id = handle.display_id();
                        drop(handle);
                        let _ = vdisplay_driver::wait_display_removed(
                            display_id,
                            Duration::from_millis(500),
                        );
                        break;
                    }
                    let display_id = handle.display_id();
                    let info = VirtualDisplayInfo {
                        slot: saved.slot,
                        id,
                        device_name: format!("display:{display_id}"),
                        target_id: display_id,
                        width: saved.width,
                        height: saved.height,
                        hz: saved.hz,
                        dpi_percent: saved.dpi_percent,
                        kind: DisplayKind::Persistent,
                        source: DisplaySource::Local,
                        peer_slot: 0,
                        expires_at: None,
                    };
                    let mut st = self.inner.state.lock().unwrap();
                    st.displays.retain(|d| d.info.slot != saved.slot);
                    st.displays.push(LiveDisplay { info: info.clone(), handle });
                    st.displays.sort_by_key(|d| d.info.slot);
                    report.restored_persistent += 1;
                }
                Err(e) => {
                    log!(
                        "vdisplay: reconcile failed to restore persistent slot {}: {e:#}",
                        saved.slot
                    );
                    report.failed_persistent += 1;
                }
            }
        }

        drop(_op);
        if report.changed() {
            self.inner.wake.notify_all();
            self.notify();
        }
        Ok(report)
    }

    fn spawn_handle(
        &self,
        name: &str,
        serial: u32,
        width: u16,
        height: u16,
        hz: u16,
        dpi_percent: u16,
    ) -> Result<VirtualDisplayHandle> {
        let inner = Arc::downgrade(&self.inner);
        let on_term: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if let Some(inner) = inner.upgrade() {
                inner.wake.notify_all();
            }
        });
        vdisplay_driver::create_virtual_display(
            name,
            serial,
            width,
            height,
            hz,
            dpi_percent,
            Some(on_term),
        )
    }

    /// Creates a locally owned persistent virtual display (Settings page / CLI).
    pub fn add_persistent(&self, width: u16, height: u16, hz: u16) -> Result<VirtualDisplayInfo> {
        let (w, h, hz) = validate_spec(width, height, hz)?;
        self.create_persistent(None, w, h, hz, 0)
    }

    fn create_persistent(
        &self,
        restore_slot: Option<u8>,
        w: u16,
        h: u16,
        hz: u16,
        dpi_percent: u16,
    ) -> Result<VirtualDisplayInfo> {
        let _op = self.inner.op_lock.lock().unwrap();
        if self.inner.stop.load(Ordering::Acquire) {
            bail!("虚拟屏管理器已停止");
        }
        BuiltinHost::Local.require(vdisplay_driver::probe_builtin())?;
        let slot = {
            let st = self.inner.state.lock().unwrap();
            let infos: Vec<VirtualDisplayInfo> = st.displays.iter().map(|d| d.info.clone()).collect();
            if let Some(slot) = restore_slot
                && let Some(existing) = infos.iter().find(|d| d.slot == slot)
            {
                if existing.kind == DisplayKind::Persistent && existing.source == DisplaySource::Local {
                    return Ok(existing.clone());
                }
                bail!("虚拟屏槽位 {} 已被占用", slot);
            }
            if infos.len() >= MAX_VIRTUAL_DISPLAYS {
                bail!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS);
            }
            restore_slot
                .or_else(|| next_free_persistent_slot(&infos, &st.config.displays))
                .ok_or_else(|| anyhow!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS))?
        };

        let (id, serial) = derive_persistent_identity(&self.inner.host_id, slot);
        let name = format!("Remote Control Virtual {slot}");
        let handle = self.spawn_handle(&name, serial, w, h, hz, dpi_percent)?;
        if self.inner.stop.load(Ordering::Acquire) {
            let display_id = handle.display_id();
            drop(handle);
            let _ = vdisplay_driver::wait_display_removed(display_id, Duration::from_millis(500));
            bail!("虚拟屏管理器已停止");
        }
        let display_id = handle.display_id();
        let info = VirtualDisplayInfo {
            slot,
            id,
            device_name: format!("display:{display_id}"),
            target_id: display_id,
            width: w,
            height: h,
            hz,
            dpi_percent,
            kind: DisplayKind::Persistent,
            source: DisplaySource::Local,
            peer_slot: 0,
            expires_at: None,
        };

        {
            let mut st = self.inner.state.lock().unwrap();
            st.displays.push(LiveDisplay {
                info: info.clone(),
                handle,
            });
            st.displays.sort_by_key(|d| d.info.slot);
            if restore_slot.is_none() {
                st.config.last_width = w;
                st.config.last_height = h;
                st.config.last_hz = hz;
                upsert_persistent_config(&mut st.config, &info, &self.inner.config_path);
            }
        }
        log!(
            "vdisplay: created persistent slot {} ({}) on {} {}x{}@{}Hz",
            info.slot,
            info.id,
            info.device_name,
            info.width,
            info.height,
            info.hz
        );
        drop(_op);
        self.inner.wake.notify_all();
        self.notify();
        Ok(info)
    }

    /// Creates a controller-owned temporary or auto virtual display.
    #[allow(clippy::too_many_arguments)]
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
        let (w, h, hz) = validate_spec(width, height, hz)?;
        let _op = self.inner.op_lock.lock().unwrap();
        if self.inner.stop.load(Ordering::Acquire) {
            bail!("虚拟屏管理器已停止");
        }
        BuiltinHost::Remote.require(vdisplay_driver::probe_builtin())?;
        let (slot, peer_slot) = {
            let st = self.inner.state.lock().unwrap();
            let infos: Vec<VirtualDisplayInfo> = st.displays.iter().map(|d| d.info.clone()).collect();
            if infos.len() >= MAX_VIRTUAL_DISPLAYS {
                bail!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS);
            }
            let slot = next_free_remote_slot(&infos, &st.config.displays)
                .ok_or_else(|| anyhow!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS))?;
            let peer_slot = next_free_peer_slot(&infos, peer_id);
            (slot, peer_slot)
        };

        let (id, serial) = derive_remote_identity(peer_id, peer_slot);
        let name = format!("Remote Control Virtual {slot}");
        let handle = self.spawn_handle(&name, serial, w, h, hz, dpi_percent)?;
        if self.inner.stop.load(Ordering::Acquire) {
            let display_id = handle.display_id();
            drop(handle);
            let _ = vdisplay_driver::wait_display_removed(display_id, Duration::from_millis(500));
            bail!("虚拟屏管理器已停止");
        }
        let display_id = handle.display_id();
        let info = VirtualDisplayInfo {
            slot,
            id,
            device_name: format!("display:{display_id}"),
            target_id: display_id,
            width: w,
            height: h,
            hz,
            dpi_percent,
            kind,
            source: DisplaySource::Remote {
                peer_id: peer_id.to_string(),
                peer_name: peer_name.to_string(),
            },
            peer_slot,
            expires_at: None,
        };

        {
            let mut st = self.inner.state.lock().unwrap();
            st.displays.push(LiveDisplay {
                info: info.clone(),
                handle,
            });
            st.displays.sort_by_key(|d| d.info.slot);
        }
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
        drop(_op);
        self.inner.wake.notify_all();
        self.notify();
        Ok(info)
    }

    pub fn close_by_slot(&self, slot: u8) -> Result<VirtualDisplayInfo> {
        let _op = self.inner.op_lock.lock().unwrap();
        let live_id = {
            let st = self.inner.state.lock().unwrap();
            st.displays
                .iter()
                .find(|d| d.info.slot == slot)
                .map(|d| d.info.id.clone())
        };
        if let Some(id) = live_id {
            let (closed, changed) = self.close_by_id_locked(&id)?;
            drop(_op);
            if changed {
                self.notify();
            }
            return closed.with_context(|| format!("虚拟屏不存在: {id}"));
        }
        // Allow removing a saved persistent slot that failed to attach.
        let (id, _) = derive_persistent_identity(&self.inner.host_id, slot);
        let saved = {
            let mut st = self.inner.state.lock().unwrap();
            remove_persistent_config(&mut st.config, slot, &self.inner.config_path)?
                .with_context(|| format!("没有序号为 {slot} 的虚拟屏"))?
        };
        drop(_op);
        self.notify();
        Ok(VirtualDisplayInfo {
            slot: saved.slot,
            id,
            device_name: String::new(),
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

    pub(crate) fn privacy_target_display_id(&self) -> Option<String> {
        None
    }

    pub fn close_by_id(&self, id: &str) -> Result<VirtualDisplayInfo> {
        self.close_by_id_if_present(id)?
            .with_context(|| format!("虚拟屏不存在: {id}"))
    }

    /// Applies a 1x (100%) or 2x (200%) HiDPI scale in-place on a live virtual display.
    pub fn set_dpi(&self, id: &str, dpi_percent: u16) -> Result<()> {
        anyhow::ensure!(
            matches!(dpi_percent, 100 | 200),
            "{}",
            crate::i18n::tr("macOS 虚拟屏仅支持 100% 或 200% 缩放", "macOS virtual displays only support 100% or 200% scaling")
        );
        {
            let _op = self.inner.op_lock.lock().unwrap();
            let mut st = self.inner.state.lock().unwrap();
            let pos = st
                .displays
                .iter()
                .position(|d| !d.handle.is_terminated() && d.info.id.eq_ignore_ascii_case(id))
                .with_context(|| format!("虚拟屏不存在: {id}"))?;
            let (w, h, hz) = {
                let d = &st.displays[pos];
                (d.info.width, d.info.height, d.info.hz)
            };
            st.displays[pos].handle.apply_dpi(w, h, hz, dpi_percent)?;
            st.displays[pos].info.dpi_percent = dpi_percent;
            let info = st.displays[pos].info.clone();
            if info.kind == DisplayKind::Persistent {
                upsert_persistent_config(&mut st.config, &info, &self.inner.config_path);
            }
        }
        self.notify();
        Ok(())
    }

    pub fn close_by_id_if_present(&self, id: &str) -> Result<Option<VirtualDisplayInfo>> {
        let (closed, changed) = {
            let _op = self.inner.op_lock.lock().unwrap();
            self.close_by_id_locked(id)?
        };
        if changed {
            self.notify();
        }
        Ok(closed)
    }

    fn close_by_id_locked(&self, id: &str) -> Result<(Option<VirtualDisplayInfo>, bool)> {
        let removed = {
            let mut st = self.inner.state.lock().unwrap();
            let Some(pos) = st
                .displays
                .iter()
                .position(|d| d.info.id.eq_ignore_ascii_case(id))
            else {
                return Ok((None, false));
            };
            let entry = st.displays.remove(pos);
            if entry.info.kind == DisplayKind::Persistent {
                if let Err(e) =
                    remove_persistent_config(&mut st.config, entry.info.slot, &self.inner.config_path)
                {
                    log!("vdisplay: failed to remove persistent slot {} from config: {e:#}", entry.info.slot);
                }
            }
            entry
        };
        let display_id = removed.handle.display_id();
        // Dropping the handle releases the CGVirtualDisplay object and destroys the display.
        drop(removed.handle);
        if !vdisplay_driver::wait_display_removed(display_id, REMOVE_WAIT_TIMEOUT) {
            log!("vdisplay: display {display_id} still listed after drop timeout");
        }
        log!(
            "vdisplay: closed slot {} ({}) {}",
            removed.info.slot,
            removed.info.id,
            removed.info.device_name
        );
        Ok((Some(removed.info), true))
    }

    /// Returns live temporary displays currently owned by `peer_id`.
    pub fn owned_temporary_snapshot(&self, peer_id: &str) -> Vec<crate::proto::VdisplayMemoryEntry> {
        let st = self.inner.state.lock().unwrap();
        st.displays
            .iter()
            .filter(|d| {
                !d.handle.is_terminated()
                    && d.info.kind == DisplayKind::Temporary
                    && matches!(&d.info.source, DisplaySource::Remote { peer_id: owner, .. } if owner == peer_id)
            })
            .take(crate::proto::MAX_REMEMBERED_VDISPLAYS)
            .map(|d| memory_entry_from_info(&d.info))
            .collect()
    }

    /// Returns live temporary displays currently owned by `peer_id`, preserving
    /// `saved_index` matches against `requested` remembered specs without creating displays.
    pub fn owned_temporary_snapshot_matched(
        &self,
        peer_id: &str,
        requested: &[crate::proto::VdisplaySpec],
    ) -> Vec<crate::proto::VdisplayMemoryEntry> {
        let infos = self.list();
        plan_remote_restore(&infos, peer_id, requested, infos.len()).existing
    }

    /// Restores missing remembered temporary displays for `peer_id` on reconnect,
    /// respecting the host-wide 4-display cap without evicting existing displays.
    pub fn restore_remote_displays(
        &self,
        peer_id: &str,
        peer_name: &str,
        requested: &[crate::proto::VdisplaySpec],
        should_cancel: impl Fn() -> bool,
    ) -> RestoreOutcome {
        let req = &requested[..requested.len().min(crate::proto::MAX_REMEMBERED_VDISPLAYS)];
        if req.is_empty() {
            return RestoreOutcome {
                snapshot: self.owned_temporary_snapshot(peer_id),
                error: None,
            };
        }
        if let Some((zh, en)) = remote_restore_error_text(vdisplay_driver::probe_builtin()) {
            return RestoreOutcome {
                snapshot: self.owned_temporary_snapshot(peer_id),
                error: Some(crate::i18n::tr(zh, en).into()),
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
            match self.add_remote(
                peer_id,
                peer_name,
                DisplayKind::Temporary,
                spec.width,
                spec.height,
                spec.hz,
                spec.dpi_percent,
            ) {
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
                if let DisplaySource::Remote { peer_id: owner, .. } = &d.info.source
                    && owner == peer_id
                    && d.info.expires_at.take().is_some()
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

    /// After an authorized handoff, invalidate even a reaper deadline it already
    /// collected. close_if_grace_expired checks it under the same operation lock.
    pub(crate) fn transfer_owner(&self, from: &str, to: &str, to_name: &str) {
        let changed = {
            let _op = self.inner.op_lock.lock().unwrap();
            let mut st = self.inner.state.lock().unwrap();
            transfer_remote_infos(st.displays.iter_mut().map(|d| &mut d.info), from, to, to_name)
        };
        if changed { self.notify(); }
    }

    /// Starts the 2-minute deletion grace timer for temporary/auto displays owned by `peer_id`.
    pub fn on_peer_disconnected(&self, peer_id: &str, protected: &[String]) {
        let changed = {
            let _op = self.inner.op_lock.lock().unwrap();
            if crate::host::peer_has_desktop(peer_id) {
                return;
            }
            let deadline = Instant::now() + TEMP_GRACE_DURATION;
            let mut st = self.inner.state.lock().unwrap();
            schedule_remote_expiry(st.displays.iter_mut().map(|d| &mut d.info), peer_id, protected, deadline)
        };
        if changed {
            log!(
                "vdisplay: started {}s grace timer for peer {peer_id}",
                TEMP_GRACE_DURATION.as_secs()
            );
            self.inner.wake.notify_all();
            self.notify();
        }
    }

    /// Closes every active virtual display. When `clear_persistent_config` is true,
    /// persisted persistent-display entries are also cleared.
    pub fn close_all(&self, clear_persistent_config: bool) {
        let _op = self.inner.op_lock.lock().unwrap();
        let items = {
            let mut st = self.inner.state.lock().unwrap();
            let items = std::mem::take(&mut st.displays);
            if clear_persistent_config {
                st.config.displays.clear();
                let _ = st.config.save(&self.inner.config_path);
            }
            items
        };
        let ids: Vec<u32> = items.iter().map(|d| d.handle.display_id()).collect();
        drop(items);
        for id in &ids {
            let _ = vdisplay_driver::wait_display_removed(*id, Duration::from_millis(500));
        }
        drop(_op);
        if !ids.is_empty() {
            self.notify();
        }
    }

    pub fn install_driver(&self) -> Result<()> {
        // Preserve the legacy completion notification, but never cache install errors.
        let result = vdisplay_driver::install_driver();
        self.notify();
        result
    }

    pub fn uninstall_driver(&self) -> Result<()> {
        vdisplay_driver::uninstall_driver()
    }

    /// Stops the background threads and releases all virtual displays cleanly.
    pub fn shutdown(&self, _keep_persistent: bool) {
        self.inner.stop.store(true, Ordering::SeqCst);
        drop(self.inner.state.lock().unwrap());
        self.inner.wake.notify_all();
        if let Some(h) = self.inner.restore_thread.lock().unwrap().take() {
            let _ = h.join();
        }
        if let Some(h) = self.inner.reaper.lock().unwrap().take() {
            let _ = h.join();
        }
        self.close_all(false);
    }
}

fn upsert_persistent_config(cfg: &mut PersistentConfig, info: &VirtualDisplayInfo, path: &Path) {
    let entry = SavedPersistentDisplay {
        slot: info.slot,
        width: info.width,
        height: info.height,
        hz: info.hz,
        dpi_percent: info.dpi_percent,
    };
    if let Some(existing) = cfg.displays.iter_mut().find(|d| d.slot == info.slot) {
        *existing = entry;
    } else {
        cfg.displays.push(entry);
    }
    cfg.displays.sort_by_key(|d| d.slot);
    if let Err(e) = cfg.save(path) {
        log!("vdisplay: failed to save {}: {e:#}", path.display());
    }
}

fn remove_persistent_config(
    cfg: &mut PersistentConfig,
    slot: u8,
    path: &Path,
) -> Result<Option<SavedPersistentDisplay>> {
    let Some(pos) = cfg.displays.iter().position(|d| d.slot == slot) else {
        return Ok(None);
    };
    let mut next = cfg.clone();
    let removed = next.displays.remove(pos);
    next.save(path)
        .with_context(|| format!("保存虚拟屏配置失败: {}", path.display()))?;
    *cfg = next;
    Ok(Some(removed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote_info(peer: &str, idx: u8, kind: DisplayKind, expires_at: Option<Instant>) -> VirtualDisplayInfo {
        VirtualDisplayInfo {
            slot: idx + 1, id: derive_remote_identity(peer, idx).0,
            device_name: format!("display:{idx}"), target_id: u32::from(idx),
            width: 1920, height: 1080, hz: 60, dpi_percent: 100, kind,
            source: DisplaySource::Remote { peer_id: peer.into(), peer_name: format!("name-{peer}") },
            peer_slot: idx, expires_at,
        }
    }

    #[test]
    fn transfer_owner_preserves_identity_and_other_displays() {
        let expiry = Some(Instant::now());
        let mut displays = vec![
            remote_info("old", 0, DisplayKind::Temporary, expiry),
            remote_info("old", 1, DisplayKind::Auto, None),
            remote_info("old", 2, DisplayKind::Persistent, expiry),
            remote_info("other", 0, DisplayKind::Temporary, expiry),
            remote_info("local", 0, DisplayKind::Auto, expiry),
        ];
        displays[4].source = DisplaySource::Local;
        let before = displays.clone();
        assert!(transfer_remote_infos(displays.iter_mut(), "old", "new", "MacBook-Pro"));
        for i in 0..displays.len() {
            assert_eq!(displays[i].id, before[i].id);
            assert_eq!(displays[i].target_id, before[i].target_id);
            if i < 2 {
                assert_eq!(displays[i].source, DisplaySource::Remote {
                    peer_id: "new".into(), peer_name: "MacBook-Pro".into(),
                });
                assert_eq!(displays[i].expires_at, None);
            } else {
                assert_eq!(displays[i].source, before[i].source);
                assert_eq!(displays[i].expires_at, before[i].expires_at);
            }
        }
        assert!(!transfer_remote_infos(displays.iter_mut(), "old", "new", "MacBook-Pro"));
        assert_eq!(next_free_peer_slot(&displays, "old"), 3);
        // Those immutable IDs are the former creator's, not the successor's.
        assert_eq!(next_free_peer_slot(&displays, "new"), 0);

        // Empty successor name falls back to peer_id rather than retaining the former peer's name.
        assert!(transfer_remote_infos(displays.iter_mut(), "new", "third", ""));
        assert_eq!(displays[0].source, DisplaySource::Remote {
            peer_id: "third".into(), peer_name: "third".into(),
        });
    }

    #[test]
    fn revoked_peer_expiry_only_schedules_owned_unprotected_temporary_displays_once() {
        let prior = Instant::now();
        let expiry = prior + TEMP_GRACE_DURATION;
        let mut displays = [
            remote_info("revoked", 0, DisplayKind::Temporary, None),
            remote_info("revoked", 1, DisplayKind::Auto, None),
            remote_info("revoked", 2, DisplayKind::Persistent, None),
            remote_info("other", 0, DisplayKind::Temporary, None),
            remote_info("revoked", 3, DisplayKind::Temporary, None),
            remote_info("revoked", 4, DisplayKind::Auto, None),
            remote_info("revoked", 5, DisplayKind::Temporary, Some(prior)),
        ];
        displays[4].source = DisplaySource::Local;
        let protected = [displays[5].id.clone()];
        assert!(schedule_remote_expiry(displays.iter_mut(), "revoked", &protected, expiry));
        assert!(!schedule_remote_expiry(displays.iter_mut(), "revoked", &protected, expiry + TEMP_GRACE_DURATION));
        assert_eq!(displays.map(|d| d.expires_at),
            [Some(expiry), Some(expiry), None, None, None, None, Some(prior)]);
    }

    #[test]
    fn transfer_owner_noop_preserves_grace_without_notification() {
        let expiry = Some(Instant::now());
        let mut entry = remote_info("old", 0, DisplayKind::Temporary, expiry);
        let original = entry.source.clone();
        for (from, to) in [("old", "old"), ("", "new"), ("old", ""), ("unknown", "new")] {
            assert!(!transfer_remote_infos(std::iter::once(&mut entry), from, to, "New Mac"));
            assert_eq!(entry.expires_at, expiry);
            assert_eq!(entry.source, original);
        }

        // Exercise the manager entry point: no display handles, no native display.
        let notified = Arc::new(AtomicBool::new(false));
        let flag = notified.clone();
        let manager = VirtualDisplayManager::new("test".into(), PathBuf::new(), Some(Arc::new(
            move || { flag.store(true, Ordering::SeqCst); }
        )));
        manager.transfer_owner("missing", "new", "New Mac");
        manager.shutdown(false);
        assert!(!notified.load(Ordering::SeqCst));
    }

    #[test]
    fn virtual_display_identity_is_deterministic() {
        let (id1, s1) = derive_persistent_identity("host-a", 1);
        let (id2, s2) = derive_persistent_identity("host-a", 1);
        let (id3, s3) = derive_persistent_identity("host-a", 2);
        assert_eq!(id1, id2);
        assert_eq!(s1, s2);
        assert_ne!(id1, id3);
        assert_ne!(s1, s3);
        assert_eq!(id1.len(), 36);

        let (r1, _) = derive_remote_identity("peer-x", 0);
        let (r2, _) = derive_remote_identity("peer-y", 0);
        assert_ne!(r1, r2);
    }

    #[test]
    fn validate_spec_checks_bounds_and_rounds_odd_dimensions() {
        assert_eq!(validate_spec(1920, 1080, 60).unwrap(), (1920, 1080, 60));
        assert_eq!(validate_spec(1921, 1081, 120).unwrap(), (1920, 1080, 120));
        assert_eq!(validate_spec(1080, 1920, 60).unwrap(), (1080, 1920, 60));
        assert!(validate_spec(800, 600, 60).is_err());
        assert!(validate_spec(1920, 1080, 30).is_err());
        assert!(validate_spec(1920, 1080, 300).is_err());
    }

    #[test]
    fn mode_params_and_physical_size_scale_for_hidpi() {
        assert_eq!(vdisplay_driver::mode_params(1920, 1080, 100), (0, 1920, 1080));
        assert_eq!(vdisplay_driver::mode_params(1920, 1080, 150), (0, 1920, 1080));
        assert_eq!(vdisplay_driver::mode_params(1920, 1080, 200), (0, 1920, 1080));
        assert_eq!(vdisplay_driver::mode_params(2560, 1440, 150), (1, 1280, 720));
        assert_eq!(vdisplay_driver::mode_params(1440, 2560, 150), (1, 720, 1280));
        assert_eq!(vdisplay_driver::mode_params(3840, 2160, 200), (1, 1920, 1080));
        assert_eq!(vdisplay_driver::mode_params(2160, 3840, 200), (1, 1080, 1920));
        assert_eq!(vdisplay_driver::mode_params(2561, 1440, 200), (0, 2561, 1440));
        let mm_1x = vdisplay_driver::size_in_millimeters(1920, 1080, false);
        let mm_2x = vdisplay_driver::size_in_millimeters(3840, 2160, true);
        assert_eq!(mm_1x.width, mm_2x.width);
        assert_eq!(mm_1x.height, mm_2x.height);
    }

    #[test]
    fn builtin_vdisplay_create_preflight_reports_scope_and_reason() {
        use vdisplay_driver::BuiltinCapability::*;
        for (host, zh, en) in [(BuiltinHost::Local, "当前", "this"), (BuiltinHost::Remote, "对方", "remote")] {
            assert!(host.require(Ready).is_ok());
            let unsupported = host.require(Unsupported).unwrap_err().to_string().to_lowercase();
            let unavailable = host.require(Unavailable).unwrap_err().to_string().to_lowercase();
            assert!(unsupported.contains(zh) || unsupported.contains(en));
            assert!(unavailable.contains(zh) || unavailable.contains(en));
            assert!(unsupported.contains("系统不支持") || unsupported.contains("does not support"));
            assert!(unavailable.contains("会话无法使用") || unavailable.contains("session"));
        }
    }

    #[test]
    fn builtin_vdisplay_remote_restore_reports_reason_in_both_languages() {
        use vdisplay_driver::BuiltinCapability::*;
        assert_eq!(remote_restore_error_text(Ready), None);
        for (state, zh_reason, en_reason) in [
            (Unsupported, "对方 macOS 系统不支持", "remote Mac does not support"),
            (Unavailable, "对方当前的 macOS 会话无法使用", "unavailable in the current remote macOS session"),
        ] {
            let (zh, en) = remote_restore_error_text(state).expect("restore must report the failure");
            assert!(zh.contains(zh_reason) && zh.contains("无法恢复已记住的虚拟屏"));
            assert!(en.contains(en_reason) && en.contains("remembered displays could not be restored"));
        }
    }

    #[test]
    fn builtin_vdisplay_legacy_install_leaves_capability_cache_untouched() {
        use vdisplay_driver::BuiltinCapability::*;
        let path = std::env::temp_dir().join(format!("rc-vdisp-cache-test-{}.txt", std::process::id()));
        let mgr = VirtualDisplayManager::new("test-host".into(), path, None);
        for capability in [Unsupported, Unavailable, Ready] {
            let stamp = Instant::now();
            *mgr.inner.builtin_probe.lock().unwrap() = Some((stamp, capability));
            assert_eq!(mgr.builtin_capability(false), capability);
            // This compatibility request performs only a read-only platform probe.
            let _ = mgr.install_driver();
            assert_eq!(*mgr.inner.builtin_probe.lock().unwrap(), Some((stamp, capability)));
        }
        mgr.shutdown(false);
    }

    #[test]
    fn on_change_callback_can_reenter_manager_without_deadlock() {
        let tmp = std::env::temp_dir().join(format!(
            "rc-vdisp-reenter-test-{}.txt",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);

        let mgr = VirtualDisplayManager::new("test-host".into(), tmp.clone(), None);
        let reentered = Arc::new(AtomicBool::new(false));
        let mgr_cb = mgr.clone();
        let reentered_cb = reentered.clone();
        mgr.set_on_change(Arc::new(move || {
            if reentered_cb.swap(true, Ordering::SeqCst) {
                return;
            }
            let _ = mgr_cb.list();
            mgr_cb.on_peer_connected("reenter-peer");
            let _ = mgr_cb.reconcile_displays().expect("reconcile_displays");
        }));

        let (tx, rx) = std::sync::mpsc::channel();
        let mgr_worker = mgr.clone();
        let worker = thread::spawn(move || {
            let res = mgr_worker.install_driver();
            let _ = tx.send(res);
        });

        // The legacy request may legitimately return unavailable on this Mac.
        // Its completion callback must allow re-entry in either case.
        let _request_result = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("on_change callback deadlocked re-entering VirtualDisplayManager");
        let _ = worker.join();
        assert!(reentered.load(Ordering::SeqCst));

        mgr.shutdown(false);
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn live_cg_virtual_display_lifecycle_and_monitor_enumeration() {
        let tmp = std::env::temp_dir().join(format!(
            "rc-vdisp-test-{}.txt",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&tmp);
        let mgr = VirtualDisplayManager::new("test-host".into(), tmp.clone(), None);
        assert_eq!(mgr.driver_state(true), DriverState::Installed);

        // Create a real 1920x1080@60Hz CGVirtualDisplay.
        let info = mgr
            .add_remote("test-peer", "Test Peer", DisplayKind::Temporary, 1920, 1080, 60, 100)
            .expect("create CGVirtualDisplay");
        let display_id = info.target_id;
        assert_ne!(display_id, 0);
        assert_eq!(info.slot, 1);
        assert_eq!(info.device_name, format!("display:{display_id}"));

        // Always tear down on drop even if an assertion fails.
        struct Cleanup<'a>(&'a VirtualDisplayManager, PathBuf);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                self.0.shutdown(false);
                let _ = std::fs::remove_file(&self.1);
            }
        }
        let _cleanup = Cleanup(&mgr, tmp);

        // Verify it is present in CGGetActiveDisplayList with expected dimensions.
        let active = macsys::try_active_displays().expect("try_active_displays");
        assert!(
            active.contains(&display_id),
            "display {display_id} not in active list {active:?}"
        );
        let bounds = macsys::display_bounds(display_id);
        let pixels = macsys::display_pixels(display_id);
        assert_eq!((bounds.width(), bounds.height()), (1920, 1080));
        assert_eq!(pixels, (1920, 1080));

        // Verify mac/monitors.rs enumerates it and marks it as a virtual display.
        let sel = crate::monitors::Selection::default();
        crate::monitors::set_vdisplay_manager(&sel, Some(mgr.clone()));
        let mons = crate::monitors::probe(&sel);
        let found = mons
            .iter()
            .find(|m| m.id == info.id)
            .expect("virtual display not found in monitors::probe");
        assert!(found.is_virtual);
        assert_eq!(found.slot, 1);
        assert_eq!(found.kind, crate::proto::VDISP_KIND_TEMP);
        assert_eq!(found.name, display_id.to_string());
        assert_eq!((found.width, found.height), (1920, 1080));

        // Close it and verify it disappears from CGGetActiveDisplayList.
        let closed = mgr
            .close_by_id(&info.id)
            .expect("close virtual display");
        assert_eq!(closed.target_id, display_id);
        assert!(mgr.list().is_empty());
        let active_after = macsys::try_active_displays().expect("try_active_displays after close");
        assert!(
            !active_after.contains(&display_id),
            "display {display_id} still active after close: {active_after:?}"
        );
    }
}
