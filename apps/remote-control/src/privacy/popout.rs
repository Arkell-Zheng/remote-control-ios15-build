use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
};

use anyhow::{Result, bail};

use crate::{
    i18n::tr,
    vdisplay::DisplayKind,
};

use super::{
    PrivacyController, PrivacyRequest,
    driver::confirmed_private_sibling,
};

// Switching to privacy revokes ordinary capture leases before touching Windows.
// A manual request may instead leave a proven virtual-only desktop unchanged.
pub(crate) fn begin_privacy_switch(request: PrivacyRequest, only_virtual: impl FnOnce() -> Result<bool>,
    close_children: impl FnOnce()) -> Result<bool> {
    if matches!(request, PrivacyRequest::Manual) && only_virtual()? { return Ok(false); }
    close_children();
    Ok(true)
}

/// Pure policy helper: decides whether an active privacy screen owned by
/// `owner_peer` should cancel its disconnect timer when `peer_id` connects.
pub(crate) fn should_cancel_grace(owner_peer: &str, connected_peer: &str) -> bool {
    !owner_peer.is_empty() && owner_peer == connected_peer
}

/// A trusted pop-out may wait briefly for Windows to finish changing layout.
/// Distinct from authentication rejection and from a missing parent session.
#[derive(Debug)]
pub(crate) struct LayoutNotReady;
impl std::fmt::Display for LayoutNotReady {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr("尚未确认主、副虚拟屏均独立且物理屏已关闭，未发送画面",
            "Private displays are not ready or a physical output is active; no picture was sent"))
    }
}
impl std::error::Error for LayoutNotReady {}

#[derive(Debug)]
pub(crate) struct PrivatePopoutNeedsGrant;

impl std::fmt::Display for PrivatePopoutNeedsGrant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(tr("此副窗未获得隐私屏授权。请用支持隐私副窗的新版主控重新连接，再点「新窗口」",
            "This window has no private display authorization. Reconnect with an updated controller that supports private pop-outs, then open a new window"))
    }
}

impl std::error::Error for PrivatePopoutNeedsGrant {}

pub(crate) fn private_sibling_allowed(healthy: bool, owner: &str, peer: &str, primary: &str, id: &str,
    expected: &str, grant: &str, parent_live: bool) -> bool {
    healthy && parent_live && owner == peer && !owner.is_empty() && !id.is_empty()
        && !primary.eq_ignore_ascii_case(id) && !grant.is_empty() && expected == grant
}

pub(super) fn pending_source(handoff: Option<&(String, Weak<AtomicBool>)>) -> Option<&str> {
    let (id, receipt) = handoff?;
    receipt.upgrade().filter(|r| !r.load(Ordering::Acquire)).map(|_| id.as_str())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CreateDisplayPolicy {
    pub persist_topology: bool,
}

/// Evaluates whether a remote peer may create a virtual display and whether
/// Windows CCD / registry topology changes should be persisted.
pub(crate) fn evaluate_create_display_policy(
    is_recovering: bool,
    privacy_active: bool,
    privacy_had_physical: bool,
    live_has_physical: bool,
    kind: DisplayKind,
) -> Result<CreateDisplayPolicy> {
    if is_recovering {
        bail!("正在恢复隐私屏前的显示布局，请稍后再新建虚拟屏");
    }
    if kind == DisplayKind::Auto && ((privacy_active && privacy_had_physical) || live_has_physical) {
        bail!("当前主机存在物理显示器，不能新建自动虚拟屏");
    }
    Ok(CreateDisplayPolicy {
        persist_topology: !privacy_active,
    })
}

impl PrivacyController {
    pub fn popout_grant(&self, peer: &str, conn: &iroh::endpoint::Connection) -> Option<crate::proto::Msg> {
        // A concurrent layout operation must not lose the only invitation. The
        // state lock binds it to this privacy generation; admission separately
        // acquires both transaction locks before it enables any output.
        let mut state = self.inner.state.lock().unwrap();
        let a = state.as_mut()?;
        // This is an invitation to request an exact output, not permission to transmit frames.
        if a.lock_failed || a.overlay_guard.is_some() || a.target_vdisp_id.is_empty()
            || a.owner_peer_id != peer || conn.close_reason().is_some()
            || !crate::host::unique_primary(peer, conn.stable_id())
        { return None; }
        if let Some((prior, _)) = &a.popout_parent && prior.stable_id() != conn.stable_id() {
            if prior.close_reason().is_none() { return None; }
            crate::host::close_private_popouts();
            a.popout_parent = None;
        }
        let (_, grant) = a.popout_parent.get_or_insert_with(||
            (conn.clone(), iroh::SecretKey::generate().public().to_string()));
        Some(crate::proto::Msg::PrivatePopout { grant: grant.clone(), primary: a.target_vdisp_id.clone() })
    }

    pub fn end_popout_parent(&self, sid: usize) {
        if !self.inner.state.lock().unwrap().as_ref().and_then(|a| a.popout_parent.as_ref())
            .is_some_and(|(c, _)| c.stable_id() == sid) { return; }
        let _op = self.inner.op_lock.lock().unwrap();
        let mut state = self.inner.state.lock().unwrap();
        if let Some(a) = state.as_mut()
            && a.popout_parent.as_ref().is_some_and(|(c, _)| c.stable_id() == sid) {
            a.popout_parent = None;
            crate::host::close_private_popouts();
        }
    }

    /// Keep the admission check and lease insertion in the same topology transaction.
    /// A marked private request is never reinterpreted as an ordinary detached request.
    pub fn admit_detached(&self, peer: &str, id: &str, grant: Option<&str>,
        register: impl FnOnce(Option<(&str, bool)>)) -> Result<()> {
        if grant.is_none() {
            return self.admit_with_topology(peer, id, grant, |_| unreachable!(), register);
        }
        let vd = self.inner.vdisplay.as_ref().ok_or(crate::monitors::DisplayUnavailable)?;
        // Hold the same lock as local settings, remote controls, and the expiry worker
        // through the CCD query and actual lease insertion. A host mutation closes
        // affected transports before touching the driver.
        vd.with_stable_topology(|| self.admit_with_topology(peer, id, grant, |primary|
            confirmed_private_sibling(vd, primary, id, peer).map(|_| ()).map_err(|_| LayoutNotReady.into()), register))
    }

    pub(super) fn admit_with_topology(&self, peer: &str, id: &str, grant: Option<&str>,
        verify_target: impl FnOnce(&str) -> Result<()>, register: impl FnOnce(Option<(&str, bool)>)) -> Result<()> {
        let _op = self.inner.op_lock.try_lock().map_err(|_| LayoutNotReady)?;
        let state = self.inner.state.lock().unwrap();
        match (state.as_ref(), grant) {
            (None, None) if self.inner.recovery.lock().unwrap().is_none() => register(None),
            (Some(a), None) if !peer.is_empty() && a.owner_peer_id == peer =>
                return Err(PrivatePopoutNeedsGrant.into()),
            (Some(a), Some(token)) => {
                let (parent, expected) = a.popout_parent.as_ref().ok_or(crate::monitors::DisplayUnavailable)?;
                if !private_sibling_allowed(!a.lock_failed, &a.owner_peer_id, peer,
                    &a.target_vdisp_id, id, expected, token, parent.close_reason().is_none()
                    && crate::host::unique_primary(peer, parent.stable_id())) {
                    return Err(crate::monitors::DisplayUnavailable.into());
                }
                let (primary, guard_mutations) = (a.target_vdisp_id.clone(), a.had_physical);
                let parent = parent.clone();
                drop(state); // op_lock still protects the generation; never hold state across a driver call.
                verify_target(&primary)?;
                if parent.close_reason().is_some() || !crate::host::unique_primary(peer, parent.stable_id()) {
                    return Err(crate::monitors::DisplayUnavailable.into());
                }
                register(Some((&primary, guard_mutations)));
            }
            _ => return Err(crate::monitors::DisplayUnavailable.into()),
        }
        Ok(())
    }

    /// The owner may select another verified private desktop without altering Windows'
    /// topology or the original recovery snapshot. Registration and close use this same lock.
    pub(crate) fn move_primary(&self, peer: &str, sid: usize, old: &str, target: &crate::proto::MonitorDesc, bound: &Arc<AtomicBool>, for_close: bool) -> Result<bool> {
        let _op = self.inner.op_lock.try_lock().map_err(|_| crate::monitors::DisplayUnavailable)?;
        {
            let state = self.inner.state.lock().unwrap();
            let a = state.as_ref().ok_or(crate::monitors::DisplayUnavailable)?;
            if a.retiring_target().is_some_and(|id| id != target.id) {
                bail!("正在切换屏幕，请稍后重试 / Display switch is still in progress");
            }
            if a.lock_failed || a.owner_peer_id != peer || a.target_vdisp_id != old
                || !crate::host::unique_primary(peer, sid) || (!for_close && crate::host::private_popout_uses(&target.id)) {
                return Err(crate::monitors::DisplayUnavailable.into());
            }
        }
        let vd = self.inner.vdisplay.as_ref().ok_or(crate::monitors::DisplayUnavailable)?;
        vd.with_stable_topology(|| {
            let display = vd.list().into_iter().find(|d| d.id == target.id && d.expires_at.is_none()
                && !matches!(&d.source, crate::vdisplay::DisplaySource::Remote { peer_id, .. } if peer_id != peer))
                .ok_or(crate::monitors::DisplayUnavailable)?;
            let device_path = crate::ccd::target_device_path(display.adapter_luid, display.target_id);
            if !confirmed_private_sibling(vd, old, &target.id, peer)?.eq_ignore_ascii_case(&target.name)
                || !crate::host::unique_primary(peer, sid) {
                return Err(crate::monitors::DisplayUnavailable.into());
            }
            if for_close { crate::host::rebind_private_popout_for_display(&target.id); }
            let mut state = self.inner.state.lock().unwrap();
            let a = state.as_mut().ok_or(crate::monitors::DisplayUnavailable)?;
            a.handoff = Some((old.to_owned(), Arc::downgrade(bound)));
            a.bind_target(&display, device_path);
            crate::host::update_private_witness(peer, old, &target.id);
            Ok(a.had_physical)
        })
    }
}
