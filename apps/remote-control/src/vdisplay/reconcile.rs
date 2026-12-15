use std::{
    path::Path,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result, bail};

use super::{
    config::{
        DisplayKind, DisplaySource, MAX_VIRTUAL_DISPLAYS, SavedPersistentDisplay,
        VirtualDisplayInfo,
    },
    manager::State,
    topology::{ActivePath, CloseLayout},
};
use crate::{ccd::same_luid, log};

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

pub(super) enum PersistentSlot<'a> {
    Free(u8),
    Restored(&'a VirtualDisplayInfo),
}

// Caller holds op_lock until the selected slot has been attached and recorded.
pub(super) fn persistent_slot<'a>(
    displays: &'a [VirtualDisplayInfo],
    saved: &[SavedPersistentDisplay],
    restore: Option<u8>,
) -> Result<PersistentSlot<'a>> {
    if let Some(slot) = restore
        && let Some(existing) = displays.iter().find(|d| d.slot == slot)
    {
        if existing.kind == DisplayKind::Persistent && existing.source == DisplaySource::Local {
            return Ok(PersistentSlot::Restored(existing));
        }
        bail!("虚拟屏槽位 {} 已被占用", slot);
    }
    if displays.len() < MAX_VIRTUAL_DISPLAYS
        && let Some(slot) = restore.or_else(|| next_free_persistent_slot(displays, saved))
    {
        return Ok(PersistentSlot::Free(slot));
    }
    bail!("最多 {} 块虚拟屏", MAX_VIRTUAL_DISPLAYS)
}

fn next_free_persistent_slot(
    displays: &[VirtualDisplayInfo],
    saved: &[SavedPersistentDisplay],
) -> Option<u8> {
    (1..=MAX_VIRTUAL_DISPLAYS as u8).find(|s| {
        !displays.iter().any(|d| d.slot == *s) && !saved.iter().any(|d| d.slot == *s)
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RestoreOutcome {
    pub snapshot: Vec<crate::proto::VdisplayMemoryEntry>,
    pub error: Option<String>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct RestorePlan {
    pub(super) existing: Vec<crate::proto::VdisplayMemoryEntry>,
    pub(super) to_create: Vec<(u8, crate::proto::VdisplaySpec)>,
    pub(super) skipped_due_to_limit: usize,
}

pub(super) fn memory_entry_from_info(d: &VirtualDisplayInfo) -> crate::proto::VdisplayMemoryEntry {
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

pub(super) fn plan_remote_restore(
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
        if let Some(entry) = existing.iter_mut().find(|e| e.saved_index.is_none() && e.spec == *want) {
            entry.saved_index = Some(i as u8);
            matched_req[i] = true;
        }
    }
    // Pass 2: fallback (w, h, hz) match when Windows clamped the requested DPI.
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
    RestorePlan { existing, to_create, skipped_due_to_limit }
}

pub(super) fn next_free_remote_slot(
    displays: &[VirtualDisplayInfo],
    saved: &[SavedPersistentDisplay],
) -> Option<u8> {
    next_free_persistent_slot(displays, saved)
        .or_else(|| (1..=MAX_VIRTUAL_DISPLAYS as u8).find(|s| !displays.iter().any(|d| d.slot == *s)))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct ReconcilePlan {
    pub(super) name_updates: Vec<(String, String)>,
    pub(super) prune_ephemeral_ids: Vec<String>,
    pub(super) restore_persistent: Vec<SavedPersistentDisplay>,
}

impl ReconcilePlan {
    pub(super) fn is_empty(&self) -> bool {
        self.name_updates.is_empty()
            && self.prune_ephemeral_ids.is_empty()
            && self.restore_persistent.is_empty()
    }
}

pub(super) fn plan_reconcile(
    displays: &[VirtualDisplayInfo],
    saved: &[SavedPersistentDisplay],
    active_paths: &[ActivePath],
    closing: &[super::manager::ClosingDisplay],
) -> ReconcilePlan {
    let mut plan = ReconcilePlan::default();
    let mut live_slots: Vec<u8> = Vec::new();
    let mut live_persistent_slots: Vec<u8> = Vec::new();

    for d in displays {
        if closing.iter().any(|c| c.0 == d.guid) {
            live_slots.push(d.slot); // Never reattach or prune a close awaiting confirmation.
            continue;
        }
        if let Some(p) = active_paths
            .iter()
            .find(|p| same_luid(p.adapter_luid, d.adapter_luid) && p.target_id == d.target_id)
        {
            live_slots.push(d.slot);
            if d.kind == DisplayKind::Persistent {
                live_persistent_slots.push(d.slot);
            }
            if !d.device_name.eq_ignore_ascii_case(&p.device_name) {
                plan.name_updates.push((d.id.clone(), p.device_name.clone()));
            }
        } else if d.kind == DisplayKind::Persistent {
            if !saved.iter().any(|s| s.slot == d.slot) {
                plan.restore_persistent.push(SavedPersistentDisplay {
                    slot: d.slot,
                    width: d.width,
                    height: d.height,
                    hz: d.hz,
                    dpi_percent: d.dpi_percent,
                });
            }
        } else {
            plan.prune_ephemeral_ids.push(d.id.clone());
        }
    }

    let mut live_count = live_slots.len();
    for s in saved {
        if live_persistent_slots.contains(&s.slot)
            || live_slots.contains(&s.slot)
            || plan.restore_persistent.iter().any(|p| p.slot == s.slot)
        {
            continue;
        }
        if live_count >= MAX_VIRTUAL_DISPLAYS {
            break;
        }
        plan.restore_persistent.push(s.clone());
        live_count += 1;
    }
    plan.restore_persistent.sort_by_key(|d| d.slot);
    plan
}

pub(super) fn next_free_peer_slot(displays: &[VirtualDisplayInfo], peer_id: &str) -> u8 {
    for idx in 0..MAX_VIRTUAL_DISPLAYS as u8 {
        let used = displays.iter().any(|d| {
            d.peer_slot == idx
                && matches!(&d.source, DisplaySource::Remote { peer_id: owner, .. } if owner == peer_id)
        });
        if !used {
            return idx;
        }
    }
    0
}

pub(super) fn upsert_persistent_config(st: &mut State, info: &VirtualDisplayInfo, path: &Path) {
    let entry = SavedPersistentDisplay {
        slot: info.slot,
        width: info.width,
        height: info.height,
        hz: info.hz,
        dpi_percent: info.dpi_percent,
    };
    if let Some(existing) = st.config.displays.iter_mut().find(|d| d.slot == info.slot) {
        *existing = entry;
    } else {
        st.config.displays.push(entry);
    }
    st.config.displays.sort_by_key(|d| d.slot);
    if let Err(e) = st.config.save(path) {
        log!("vdisplay: failed to save {}: {e:#}", path.display());
    }
}

pub(super) fn close_privacy_temporary_inner(
    state: &Mutex<State>,
    path: &Path,
    id: &str,
    remove: impl FnOnce(&VirtualDisplayInfo) -> Result<()>,
    mut confirm: impl FnMut(&VirtualDisplayInfo) -> Result<()>,
    mut notify: impl FnMut(),
) -> Result<()> {
    let item = state.lock().unwrap().displays.iter()
        .find(|d| d.id.eq_ignore_ascii_case(id)).cloned();
    let Some(item) = item else { return Ok(()) };
    if item.kind != DisplayKind::Temporary { bail!("拒绝移除非临时隐私屏: {id}"); }
    match close_live_display(state, path, id, remove, |d| confirm(d), || notify()) {
        Ok(_) => {
            log!("vdisplay: closed temporary privacy display {}", item.id);
            Ok(())
        }
        Err(e) => {
            if confirm(&item).is_ok() {
                {
                    let mut st = state.lock().unwrap();
                    st.displays.retain(|d| d.id != item.id);
                    st.closing.retain(|c| c.0 != item.guid);
                }
                notify();
                log!("vdisplay: pruned dead temporary privacy display {} after driver error: {e:#}", item.id);
                return Ok(());
            }
            Err(e)
        }
    }
}

/// Caller holds op_lock; never hold the state mutex across the driver call or notification.
pub(super) fn close_live_display(
    state: &Mutex<State>, path: &Path, id: &str,
    remove: impl FnOnce(&VirtualDisplayInfo) -> Result<()>,
    confirm: impl FnOnce(&VirtualDisplayInfo) -> Result<()>, notify: impl FnOnce(),
) -> Result<VirtualDisplayInfo> {
    close_live_display_if_present(state, path, id, |item| {
        remove(item)?;
        Ok((None, None))
    }, confirm, notify)?
        .map(|(item, _)| item)
        .with_context(|| format!("虚拟屏不存在: {id}"))
}

/// Idempotent variant of `close_live_display`: returns `Ok(None)` when `id` is already absent.
/// Caller holds op_lock; never hold the state mutex across the driver call or notification.
pub(super) fn close_live_display_if_present(
    state: &Mutex<State>, path: &Path, id: &str,
    remove: impl FnOnce(&VirtualDisplayInfo) -> Result<(Option<Arc<CloseLayout>>, Option<crate::desktop_icons::Snapshot>)>,
    confirm: impl FnOnce(&VirtualDisplayInfo) -> Result<()>, notify: impl FnOnce(),
) -> Result<Option<(VirtualDisplayInfo, Option<crate::desktop_icons::Snapshot>)>> {
    let (item, accepted) = {
        let st = state.lock().unwrap();
        let Some(d) = st.displays.iter().find(|d| d.id.eq_ignore_ascii_case(id)) else {
            return Ok(None);
        };
        (d.clone(), st.closing.iter().any(|c| c.0 == d.guid))
    };
    if !accepted {
        let (layout, icons) = remove(&item)?;
        state.lock().unwrap().closing.push((item.guid, layout, icons));
    }
    // Do not resurrect an acknowledged removal on restart. The live record is separate:
    // even after a successful driver call, it is retained until CCD proves absence.
    let saved = if item.kind == DisplayKind::Persistent {
        remove_persistent_config(&mut state.lock().unwrap(), item.slot, path)
    } else { Ok(None) };
    confirm(&item)?;
    if let Err(e) = saved {
        // The target is gone, but the stored slot could still trigger reconciliation.
        // Keep its close marker and allow the next click to retry the save.
        notify();
        return Err(e.context("虚拟屏已关闭，但未能保存配置 / Display closed, but saving failed"));
    }
    let icons = {
        let mut st = state.lock().unwrap();
        st.displays.retain(|d| d.id != item.id);
        st.closing.iter().position(|c| c.0 == item.guid)
            .and_then(|i| st.closing.swap_remove(i).2)
    };
    notify();
    Ok(Some((item, icons)))
}

pub(super) fn remove_persistent_config(st: &mut State, slot: u8, path: &Path) -> Result<Option<SavedPersistentDisplay>> {
    let Some(pos) = st.config.displays.iter().position(|d| d.slot == slot) else { return Ok(None) };
    let mut next = st.config.clone();
    let removed = next.displays.remove(pos);
    next.save(path).with_context(|| format!("保存虚拟屏配置失败: {}", path.display()))?;
    st.config = next;
    Ok(Some(removed))
}
