//! Combinatorial display / privacy / virtual-display / New-Window matrix tests.
//!
//! Runs 100% in-process against the production state-machine & layout-planning
//! functions without touching any real Win32 display API or occupying the main
//! desktop screen. Invoked by `remote-control-experiment-lab`:
//!   `python lab.py run display-matrix-sim`

use std::cell::Cell;

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_RATIONAL, DISPLAYCONFIG_ROTATION_IDENTITY, SDC_SAVE_TO_DATABASE,
    SET_DISPLAY_CONFIG_FLAGS,
};
use windows::Win32::Foundation::{LUID, POINTL, RECT};
use windows::Win32::Graphics::Gdi::{
    DISPLAYCONFIG_PATH_ACTIVE, DISPLAYCONFIG_PATH_MODE_IDX_INVALID,
};

use crate::sessions::{SessionRegistry, Window, window_links};
use crate::monitors::{self, Selection};
use crate::privacy::{
    evaluate_create_display_policy, is_headless_placeholder_path,
    needs_privacy_reapply_after_sibling_close, original_physical_visible,
    private_sibling_allowed, same_saved_layout_with_managed, settle_saved_layout,
};
use crate::proto::{MonitorDesc, Msg, VDISP_KIND_NONE, VDISP_KIND_TEMP};
use crate::vdisplay::{
    build_restore_dropped_paths, find_dropped_before_targets, plan_display_layout,
    turn_off_woken_flags, DisplayKind, DisplayModeInfo, DisplaySource, TargetKey,
    VirtualDisplayInfo,
};

fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

fn target(luid_low: u32, target_id: u32) -> TargetKey {
    TargetKey { luid_low, luid_high: 0, target_id }
}

fn mk_ccd_path(
    luid_low: u32,
    target_id: u32,
    mode_idx: u32,
    hz: u32,
    target_available: bool,
    status_flags: u32,
) -> DISPLAYCONFIG_PATH_INFO {
    let mut p = DISPLAYCONFIG_PATH_INFO::default();
    p.sourceInfo.adapterId = LUID { LowPart: luid_low, HighPart: 0 };
    p.sourceInfo.Anonymous.modeInfoIdx = mode_idx;
    p.targetInfo.adapterId = LUID { LowPart: luid_low, HighPart: 0 };
    p.targetInfo.id = target_id;
    p.targetInfo.rotation = DISPLAYCONFIG_ROTATION_IDENTITY;
    p.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL { Numerator: hz * 1000, Denominator: 1000 };
    p.targetInfo.targetAvailable = target_available.into();
    p.targetInfo.statusFlags = status_flags;
    p
}

fn mk_ccd_source_mode(luid_low: u32, x: i32, y: i32, w: u32, h: u32) -> DISPLAYCONFIG_MODE_INFO {
    let mut m = DISPLAYCONFIG_MODE_INFO::default();
    m.infoType = DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE;
    m.adapterId = LUID { LowPart: luid_low, HighPart: 0 };
    m.Anonymous.sourceMode.position = POINTL { x, y };
    m.Anonymous.sourceMode.width = w;
    m.Anonymous.sourceMode.height = h;
    m
}

fn mk_physical_path(
    modes: &mut Vec<DISPLAYCONFIG_MODE_INFO>, luid: u32, tid: u32, x: i32, y: i32, w: u32, h: u32, hz: u32,
) -> DISPLAYCONFIG_PATH_INFO {
    let mut path = mk_ccd_path(luid, tid, modes.len() as u32, hz, true, 0);
    modes.push(mk_ccd_source_mode(luid, x, y, w, h));
    path.targetInfo.Anonymous.modeInfoIdx = modes.len() as u32;
    let mut target = DISPLAYCONFIG_MODE_INFO {
        infoType: DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, adapterId: path.targetInfo.adapterId, id: tid, ..Default::default()
    };
    target.Anonymous.targetMode.targetVideoSignalInfo.activeSize.cx = w;
    target.Anonymous.targetMode.targetVideoSignalInfo.activeSize.cy = h;
    target.Anonymous.targetMode.targetVideoSignalInfo.vSyncFreq = path.targetInfo.refreshRate;
    modes.push(target);
    path
}

fn mk_managed_vdisp(id: &str, luid_low: u32, target_id: u32) -> VirtualDisplayInfo {
    VirtualDisplayInfo {
        slot: 1,
        id: id.to_string(),
        guid: windows::core::GUID::zeroed(),
        device_name: format!("\\\\.\\DISPLAY_{id}"),
        adapter_luid: LUID { LowPart: luid_low, HighPart: 0 },
        target_id,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
        kind: DisplayKind::Temporary,
        source: DisplaySource::Remote { peer_id: "owner".into(), peer_name: "Owner".into() },
        peer_slot: 1,
        expires_at: None,
    }
}

fn mk_monitor_desc(id: &str, name: &str, x: i32, y: i32, w: u32, h: u32, is_virtual: bool) -> MonitorDesc {
    MonitorDesc {
        id: id.to_string(),
        name: name.to_string(),
        x,
        y,
        width: w,
        height: h,
        hz: 60,
        primary: x == 0 && y == 0,
        is_virtual,
        rotation: 0,
        kind: if is_virtual { VDISP_KIND_TEMP } else { VDISP_KIND_NONE },
        slot: if is_virtual { 1 } else { 0 },
        ..Default::default()
    }
}

#[test]
fn issue11_auto_cleanup_requires_a_live_physical_replacement() {
    use crate::privacy::physical_output_ready;
    use windows::Win32::Devices::Display::DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL;
    let mut modes = Vec::new();
    let mut real = mk_physical_path(&mut modes, 1, 10, 0, 0, 1920, 1080, 60);
    let managed = mk_managed_vdisp("auto", 1, 10);
    assert!(physical_output_ready(&[real], &modes, &[]));
    assert!(!physical_output_ready(&[real], &modes, &[managed]));
    assert!(!physical_output_ready(&[real], &modes[..1], &[]));
    real.targetInfo.statusFlags = 0x4;
    assert!(!physical_output_ready(&[real], &modes, &[]));
    real.targetInfo.statusFlags = 0;
    real.targetInfo.outputTechnology = DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL;
    assert!(!physical_output_ready(&[real], &modes, &[]));
}

/// 1. 5 Host Profiles × Fail-Closed Headless Placeholder Detection.
#[test]
fn matrix_headless_placeholder_profiles_fail_closed() {
    const FORCED_BOOT: u32 = 0x0000_0004;
    const FORCED_PATH: u32 = 0x0000_0008;
    const FORCED_SYS: u32 = 0x0000_0010;

    // Profile A: Living-room headless server (Windows fake placeholder: targetAvailable == false)
    let p_headless_unavail = mk_ccd_path(1, 100, 0, 60, false, 0);
    assert!(is_headless_placeholder_path(&p_headless_unavail));

    // Profile B: Headless server with forced-availability boot/path/system flags
    for flag in [FORCED_BOOT, FORCED_PATH, FORCED_SYS, FORCED_BOOT | FORCED_SYS] {
        let p_forced = mk_ccd_path(1, 101, 0, 60, true, flag);
        assert!(
            is_headless_placeholder_path(&p_forced),
            "flag 0x{flag:x} must be classified as headless placeholder"
        );
    }

    // Profile C: Single physical monitor (targetAvailable == true, statusFlags == 0)
    let p_single_phys = mk_ccd_path(1, 200, 0, 60, true, 0);
    assert!(!is_headless_placeholder_path(&p_single_phys));

    // Profile D: Dual physical monitors (1080p + 4K on same GPU)
    let p_dual_a = mk_ccd_path(1, 200, 0, 60, true, 0);
    let p_dual_b = mk_ccd_path(1, 201, 1, 144, true, 0);
    assert!(!is_headless_placeholder_path(&p_dual_a));
    assert!(!is_headless_placeholder_path(&p_dual_b));

    // Profile E: ROG Hybrid GPU (iGPU LUID=10 physical + SudoVDA LUID=99 virtual)
    let p_rog_phys = mk_ccd_path(10, 300, 0, 240, true, 0);
    let p_rog_vdisp = mk_ccd_path(99, 1, 1, 60, true, 0);
    let managed = vec![mk_managed_vdisp("v1", 99, 1)];

    // Headless placeholder must NOT count as an original physical display visible!
    assert!(!original_physical_visible(&[p_headless_unavail], &[p_headless_unavail], &[]));
    let p_forced_boot = mk_ccd_path(1, 101, 0, 60, true, FORCED_BOOT);
    assert!(!original_physical_visible(&[p_forced_boot], &[p_forced_boot], &[]));

    // Real physical monitor visible -> true; hidden while only virtual is live -> false
    assert!(original_physical_visible(&[p_rog_phys, p_rog_vdisp], &[p_rog_phys, p_rog_vdisp], &managed));
    assert!(!original_physical_visible(&[p_rog_phys, p_rog_vdisp], &[p_rog_vdisp], &managed));
}

#[test]
fn manual_privacy_preserves_four_virtual_windows_without_weakening_automatic_privacy() {
    use crate::privacy::{PrivacyRequest::{Automatic, Manual}, begin_privacy_switch, only_managed_virtual_outputs};
    let mut paths = (1..=4).map(|n| mk_ccd_path(99, n, n - 1, 60, true, 0)).collect::<Vec<_>>();
    let managed = (1..=4).map(|n| mk_managed_vdisp(&format!("v{n}"), 99, n)).collect::<Vec<_>>();
    let closed = Cell::new(false);
    let start = |req, p: &[DISPLAYCONFIG_PATH_INFO], m: &[VirtualDisplayInfo]| {
        closed.set(false);
        let started = begin_privacy_switch(req, || Ok(only_managed_virtual_outputs(p, m)), || closed.set(true)).unwrap();
        assert_eq!(started, closed.get());
        started
    };
    assert!(!start(Manual, &paths, &managed), "no driver change or child eviction for a manual headless toggle");
    assert!(start(Automatic, &paths, &managed), "automatic privacy is a requirement, not a convenience");
    assert!(start(Manual, &[], &managed));
    assert!(start(Manual, &paths, &managed[..3]), "unknown target is not a virtual-only desktop");
    let mut ambiguous = managed.clone();
    ambiguous.push(managed[3].clone());
    assert!(start(Manual, &paths, &ambiguous));
    paths[0].targetInfo.statusFlags |= 0x4;
    assert!(start(Manual, &paths, &managed), "forced output is not positive proof");
    assert!(begin_privacy_switch(Manual, || anyhow::bail!("CCD unavailable"), || panic!("must not close")).is_err());
}

/// 2. Privacy Restore Matrix: {Single, Dual, ROG} × {0..3 extra managed virtual displays} × {clean vs leak/drift}.
#[test]
fn matrix_privacy_restore_with_0_to_3_managed_virtual_displays() {
    let profiles: Vec<(&str, Vec<(u32, u32, i32, i32, u32, u32, u32)>)> = vec![
        ("single_1080p", vec![(1, 10, 0, 0, 1920, 1080, 60)]),
        ("dual_1080p_4k", vec![(1, 10, 0, 0, 1920, 1080, 60), (1, 11, 1920, 0, 3840, 2160, 120)]),
        ("rog_igpu_dgpu", vec![(10, 20, 0, 0, 2560, 1600, 240), (20, 30, 2560, 0, 1920, 1080, 144)]),
    ];

    for (name, phys_specs) in profiles {
        let mut saved_paths = Vec::new();
        let mut saved_modes = Vec::new();
        for &(luid, tid, x, y, w, h, hz) in &phys_specs {
            saved_paths.push(mk_physical_path(&mut saved_modes, luid, tid, x, y, w, h, hz));
        }

        // Test 0..=3 extra managed virtual displays created during privacy mode
        for extra_vdisps in 0..=3u32 {
            let mut now_paths = saved_paths.clone();
            let mut now_modes = saved_modes.clone();
            let mut managed = Vec::new();

            for v in 0..extra_vdisps {
                let idx = now_modes.len() as u32;
                let tid = 900 + v;
                now_paths.push(mk_ccd_path(99, tid, idx, 60, true, 0));
                now_modes.push(mk_ccd_source_mode(99, 6000 + (v as i32) * 1920, 0, 1920, 1080));
                managed.push(mk_managed_vdisp(&format!("vd-{v}"), 99, tid));
            }

            assert!(
                same_saved_layout_with_managed(&saved_paths, &saved_modes, &now_paths, &now_modes, &managed),
                "profile={name} extra_vdisps={extra_vdisps} should accept clean restore with managed virtual displays"
            );

            // Injecting an UNMANAGED extra display must be REJECTED
            let mut leak_paths = now_paths.clone();
            let mut leak_modes = now_modes.clone();
            let leak_idx = leak_modes.len() as u32;
            leak_paths.push(mk_ccd_path(77, 777, leak_idx, 60, true, 0));
            leak_modes.push(mk_ccd_source_mode(77, 9999, 0, 1920, 1080));
            assert!(
                !same_saved_layout_with_managed(&saved_paths, &saved_modes, &leak_paths, &leak_modes, &managed),
                "profile={name} extra_vdisps={extra_vdisps} must reject unmanaged extra display"
            );

            // Drifting the first physical display's geometry must be REJECTED
            let mut drift_modes = now_modes.clone();
            drift_modes[0].Anonymous.sourceMode.position.x = 123;
            assert!(
                !same_saved_layout_with_managed(&saved_paths, &saved_modes, &now_paths, &drift_modes, &managed),
                "profile={name} extra_vdisps={extra_vdisps} must reject geometry drift"
            );

            // Changing refresh rate significantly (e.g. 60 -> 30) must be REJECTED
            let mut bad_hz_paths = now_paths.clone();
            bad_hz_paths[0].targetInfo.refreshRate =
                DISPLAYCONFIG_RATIONAL { Numerator: 30000, Denominator: 1000 };
            assert!(
                !same_saved_layout_with_managed(&saved_paths, &saved_modes, &bad_hz_paths, &now_modes, &managed),
                "profile={name} extra_vdisps={extra_vdisps} must reject refresh mismatch"
            );
        }
    }
}

/// 3. Layout Planner Matrix across 5 Host Topologies (Headless, Single, Dual, Negative-Left, ROG Clone-Reset).
#[test]
fn matrix_vdisplay_layout_plan_across_5_host_topologies() {
    // Topology 1: Headless host (no other displays) -> vdisp snaps to (0,0) primary
    let plan_headless = plan_display_layout(
        &[],
        &[],
        Some(DisplayModeInfo { rect: rect(1920, 0, 1920, 1080), width: 1920, height: 1080, hz: 60 }),
        1920,
        1080,
        60,
    );
    let vc = plan_headless.vdisp_change.expect("headless vdisp must snap to (0,0)");
    assert_eq!((vc.x, vc.y, vc.set_primary, vc.apply_mode), (0, 0, true, false));
    assert!(plan_headless.other_moves.is_empty());

    // Topology 2: Single 1080p physical, Windows accidentally puts vdisp overlapping at (0,0)
    let phys1 = target(1, 10);
    let plan_overlap = plan_display_layout(
        &[(phys1, rect(0, 0, 1920, 1080))],
        &[(phys1, "\\\\.\\DISPLAY1".into(), rect(0, 0, 1920, 1080))],
        Some(DisplayModeInfo { rect: rect(0, 0, 1920, 1080), width: 1920, height: 1080, hz: 60 }),
        1920,
        1080,
        60,
    );
    let vc2 = plan_overlap.vdisp_change.expect("overlapping vdisp must move right");
    assert_eq!((vc2.x, vc2.y, vc2.set_primary), (1920, 0, false));
    assert!(plan_overlap.other_moves.is_empty());

    // Topology 3: Dual horizontal 1080p + 4K -> vdisp goes flush to x = 1920 + 3840 = 5760
    let phys2 = target(1, 11);
    let plan_dual = plan_display_layout(
        &[(phys1, rect(0, 0, 1920, 1080)), (phys2, rect(1920, 0, 3840, 2160))],
        &[
            (phys1, "\\\\.\\DISPLAY1".into(), rect(0, 0, 1920, 1080)),
            (phys2, "\\\\.\\DISPLAY2".into(), rect(1920, 0, 3840, 2160)),
        ],
        None,
        2560,
        1440,
        120,
    );
    let vc3 = plan_dual.vdisp_change.expect("new vdisp on dual host must be placed at max_right");
    assert_eq!((vc3.x, vc3.y, vc3.set_primary, vc3.apply_mode), (5760, 0, false, true));

    // Topology 4: Negative-left secondary (-1920, 0) + Primary (0, 0) -> vdisp placed at x=1920 without shifting origin negative
    let plan_neg = plan_display_layout(
        &[(phys2, rect(-1920, 0, 1920, 1080)), (phys1, rect(0, 0, 1920, 1080))],
        &[
            (phys2, "\\\\.\\DISPLAY2".into(), rect(-1920, 0, 1920, 1080)),
            (phys1, "\\\\.\\DISPLAY1".into(), rect(0, 0, 1920, 1080)),
        ],
        Some(DisplayModeInfo { rect: rect(-3840, 0, 1920, 1080), width: 1920, height: 1080, hz: 60 }),
        1920,
        1080,
        60,
    );
    let vc4 = plan_neg.vdisp_change.expect("vdisp shifting virtual desktop further negative must move right");
    assert_eq!((vc4.x, vc4.y, vc4.set_primary), (1920, 0, false));

    // Topology 5: ROG dual-GPU clone-reset where Windows shifted physical primary to (1920,0) and vdisp stole (0,0)
    let rog_phys = target(10, 300);
    let plan_rog = plan_display_layout(
        &[(rog_phys, rect(0, 0, 2560, 1600))],
        &[(rog_phys, "\\\\.\\DISPLAY1".into(), rect(1920, 0, 2560, 1600))],
        Some(DisplayModeInfo { rect: rect(0, 0, 1920, 1080), width: 1920, height: 1080, hz: 60 }),
        1920,
        1080,
        60,
    );
    assert_eq!(plan_rog.other_moves.len(), 1, "physical primary must be restored to (0,0)");
    assert_eq!(plan_rog.other_moves[0].x, 0);
    assert_eq!(plan_rog.other_moves[0].y, 0);
    assert!(plan_rog.other_moves[0].set_primary);
    let vc5 = plan_rog.vdisp_change.expect("vdisp must vacate (0,0) to right of restored ROG panel");
    assert_eq!((vc5.x, vc5.y, vc5.set_primary), (2560, 0, false));
}

/// 4. Sequential Multi-Virtual-Display Stacking (1 -> 4 screens) on Headless & Physical Hosts.
#[test]
fn matrix_multi_vdisplay_stacking_1_to_4_displays() {
    for start_with_physical in [false, true] {
        let mut before: Vec<(TargetKey, RECT)> = Vec::new();
        let mut current: Vec<(TargetKey, String, RECT)> = Vec::new();

        if start_with_physical {
            let p = target(1, 1);
            let r = rect(0, 0, 1920, 1080);
            before.push((p, r));
            current.push((p, "\\\\.\\DISPLAY_PHYS".into(), r));
        }

        for n in 1..=4u32 {
            let plan = plan_display_layout(&before, &current, None, 1920, 1080, 60);
            let vc = plan.vdisp_change.expect("new vdisp must produce a change");
            let expected_x = if current.is_empty() {
                0
            } else {
                current.iter().map(|(_, _, r)| r.right).max().unwrap()
            };
            assert_eq!(vc.x, expected_x, "physical={start_with_physical} n={n}");
            assert_eq!(vc.y, 0);
            assert_eq!(vc.set_primary, current.is_empty());

            // Commit new virtual display into topology
            let new_rect = rect(vc.x, vc.y, 1920, 1080);
            let new_key = target(99, 100 + n);

            // Re-running planner with the committed steady-state mode must be a NO-OP (idempotent)
            let steady = plan_display_layout(
                &before,
                &current,
                Some(DisplayModeInfo { rect: new_rect, width: 1920, height: 1080, hz: 60 }),
                1920,
                1080,
                60,
            );
            assert!(
                steady.is_empty(),
                "physical={start_with_physical} n={n} steady-state re-plan must be empty, got {steady:?}"
            );

            before.push((new_key, new_rect));
            current.push((new_key, format!("\\\\.\\DISPLAY_V{n}"), new_rect));

            // Invariant: exactly one primary at (0,0) and zero pairwise overlap
            let primaries = current.iter().filter(|(_, _, r)| r.left == 0 && r.top == 0).count();
            assert_eq!(primaries, 1);
            for i in 0..current.len() {
                for j in (i + 1)..current.len() {
                    let a = current[i].2;
                    let b = current[j].2;
                    let overlap = a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
                    assert!(!overlap, "displays {i} and {j} overlapped: {a:?} vs {b:?}");
                }
            }
        }
    }
}

/// 5. Privacy Settle Recovery State Machine (immediate, flicker, 1-retry repair, hard fail).
#[test]
fn matrix_privacy_settle_recovery_state_machine() {
    // Case A: Immediately stable (7 consecutive true -> 0 repairs)
    let mut repairs = 0;
    let ok = settle_saved_layout(|| Some(true), || repairs += 1, || {});
    assert!(ok && repairs == 0);

    // Case B: Transient 1-frame flicker then stable (no repair needed)
    let seq_b = [Some(false), Some(true), Some(true), Some(true), Some(true), Some(true), Some(true), Some(true)];
    let mut i = 0;
    let mut repairs_b = 0;
    let ok_b = settle_saved_layout(
        || { let v = seq_b.get(i).copied().unwrap_or(Some(true)); i += 1; v },
        || repairs_b += 1,
        || {},
    );
    assert!(ok_b && repairs_b == 0);

    // Case C: 2 consecutive false triggers exactly 1 repair, then 7 consecutive true succeeds
    let step = Cell::new(0usize);
    let repairs_c = Cell::new(0usize);
    let ok_c = settle_saved_layout(
        || { step.set(step.get() + 1); Some(repairs_c.get() >= 1) },
        || repairs_c.set(repairs_c.get() + 1),
        || {},
    );
    assert!(ok_c && repairs_c.get() == 1 && step.get() >= 9);

    // Case D: Persistent mismatch retries at most ONCE and fails cleanly (never loops forever)
    let mut repairs_d = 0;
    let mut waits_d = 0;
    let ok_d = settle_saved_layout(|| Some(false), || repairs_d += 1, || waits_d += 1);
    assert!(!ok_d && repairs_d == 1 && waits_d <= 20);
}

/// 6. New Window (Pop-Out) Authorization Truth Table during Privacy Mode.
#[test]
fn matrix_new_window_popout_authorization_permutations() {
    let cases = [
        // (desc, healthy, owner, peer, primary, target, expected, grant, parent_live, expect_ok)
        ("valid_sibling", true, "peerA", "peerA", "v1", "v2", "tok123", "tok123", true, true),
        ("lock_unhealthy", false, "peerA", "peerA", "v1", "v2", "tok123", "tok123", true, false),
        ("wrong_peer", true, "peerA", "peerB", "v1", "v2", "tok123", "tok123", true, false),
        ("same_as_primary", true, "peerA", "peerA", "v1", "v1", "tok123", "tok123", true, false),
        ("empty_target", true, "peerA", "peerA", "v1", "", "tok123", "tok123", true, false),
        ("wrong_token", true, "peerA", "peerA", "v1", "v2", "tok123", "tok999", true, false),
        ("empty_token", true, "peerA", "peerA", "v1", "v2", "tok123", "", true, false),
        ("parent_dead_or_not_unique", true, "peerA", "peerA", "v1", "v2", "tok123", "tok123", false, false),
    ];

    for (desc, healthy, owner, peer, primary, target, expected, grant, parent_live, expect_ok) in cases {
        let got = private_sibling_allowed(healthy, owner, peer, primary, target, expected, grant, parent_live);
        assert_eq!(got, expect_ok, "case={desc}");
    }
}

/// 7. SessionRegistry reconnect + lock_on_disconnect Invariant.
#[tokio::test]
async fn matrix_peer_session_reconnect_and_replace_invariant() {
    let (_host, _viewer, links) = window_links(3).await;
    let (one, two, three) = (&links[0].1, &links[1].1, &links[2].1);
    let mut ps = SessionRegistry::new();

    // Primary #1 connects and enables lock_on_disconnect
    ps.register(one, 1, "peerA", Window::Primary);
    ps.set_lock_on_disconnect("peerA", true);
    assert!(ps.has_unique_primary("peerA", one.stable_id()));

    // Detached pop-out #2 connects
    ps.register(two, 1, "peerA", Window::Detached);
    assert!(ps.has_unique_primary("peerA", one.stable_id()));

    // Primary reconnects on new path (#3) -> replace_session removes #1 synchronously!
    ps.register(three, 1, "peerA", Window::Primary);
    assert!(ps.has_unique_primary("peerA", three.stable_id()));
    assert!(!ps.has_unique_primary("peerA", one.stable_id()));
    assert_eq!(ps.unregister(one.stable_id(), "peerA"), None);
    assert!(ps.has_unique_primary("peerA", three.stable_id()));
    assert!(two.close_reason().is_none());

    // Detached pop-out #2 closes -> still has primary #3, so must NOT trigger lock_on_disconnect
    assert_eq!(ps.unregister(two.stable_id(), "peerA"), None);
    assert!(ps.has_unique_primary("peerA", three.stable_id()));

    // Primary #3 finally disconnects -> consumes and returns Some(true) to trigger lock_on_disconnect once
    assert_eq!(ps.unregister(three.stable_id(), "peerA"), Some(true));
    // A late exit cannot request a second lock or start another grace period.
    assert_eq!(ps.unregister(three.stable_id(), "peerA"), None);
}

/// 8. Monitor Roster & Privacy Selection Invariants (normal vs private vs detached).
#[test]
fn matrix_monitor_selection_privacy_and_detached_roster() {
    let phys = mk_monitor_desc("phys-1", "ROG Panel", 0, 0, 2560, 1600, false);
    let v1 = mk_monitor_desc("vdisp-1", "Virtual 1", 0, 0, 1920, 1080, true);
    let v2 = mk_monitor_desc("vdisp-2", "Virtual 2", 1920, 0, 1920, 1080, true);

    // Normal mode allows physical + virtual rosters
    assert!(monitors::roster_allowed(false, &[phys.clone()]));
    assert!(monitors::roster_allowed(false, &[phys.clone(), v1.clone()]));

    // Privacy mode MUST allow pure-virtual rosters (1 or 2+ virtuals) and REJECT any physical leak
    assert!(monitors::roster_allowed(true, &[v1.clone()]));
    assert!(monitors::roster_allowed(true, &[v1.clone(), v2.clone()]));
    assert!(!monitors::roster_allowed(true, &[phys.clone(), v1.clone()]));
    assert!(monitors::private_index(&[], "vdisp-1").is_err());

    // private_index finds exact virtual display and returns DisplayUnavailable for missing or physical
    assert_eq!(monitors::private_index(&[v1.clone(), v2.clone()], "vdisp-2").ok(), Some(1));
    assert!(monitors::private_index(&[v1.clone(), v2.clone()], "vdisp-99").is_err());
    assert!(monitors::private_index(&[phys.clone(), v1.clone()], "phys-1").is_err());

    // publish_after_privacy tracks transitions accurately
    let mut is_priv = false;
    assert!(monitors::publish_after_privacy(
        &Msg::PrivacyScreenState { on: true, allowed: true, error: String::new() },
        &mut is_priv
    ));
    assert!(is_priv);
    assert!(monitors::publish_after_privacy(
        &Msg::PrivacyScreenState { on: false, allowed: true, error: String::new() },
        &mut is_priv
    ));
    assert!(!is_priv);

    // Detached Selection requires exact output binding
    let det = Selection::detached("vdisp-2".into());
    assert!(det.is_detached());
    assert!(det.requires_exact_output());
    assert_eq!(det.active_id().as_deref(), Some("vdisp-2"));
}

/// 9. Toolbar privacy_pending Gating Invariant (None vs Some(true) vs Some(false)).
#[test]
fn matrix_toolbar_privacy_pending_button_gating() {
    // Mirrors toolbar.rs & view.rs gating logic:
    // - Adding virtual display is blocked ONLY while privacy is actively enabling (Some(true))
    // - Opening New Window is blocked during ANY privacy transition (Some(true) or Some(false))
    let can_add_vdisp = |privacy_pending: Option<bool>| privacy_pending != Some(true);
    let can_open_new_window = |privacy_pending: Option<bool>| privacy_pending.is_none();

    assert!(can_add_vdisp(None));
    assert!(can_open_new_window(None));

    assert!(!can_add_vdisp(Some(true)));
    assert!(!can_open_new_window(Some(true)));

    assert!(can_add_vdisp(Some(false)));
    assert!(!can_open_new_window(Some(false)));
}

/// 10. End-to-End ROG Dual-GPU Sequence: Privacy ON -> Create 2nd VDisp -> New Window -> Privacy OFF.
#[tokio::test]
async fn matrix_dual_gpu_clone_attach_and_privacy_unlock_sequence() {
    let mut saved_modes = Vec::new();
    let rog_phys_path = mk_physical_path(&mut saved_modes, 10, 300, 0, 0, 2560, 1600, 240);
    let saved_paths = vec![rog_phys_path];

    // Step 1: Privacy enabled -> only vdisp1 (target 1) is live; original physical is hidden
    let v1_key = target(99, 1);
    let v1_rect = rect(0, 0, 1920, 1080);
    let v1_path = mk_ccd_path(99, 1, 0, 60, true, 0);
    let managed_v1 = mk_managed_vdisp("v1", 99, 1);
    assert!(!original_physical_visible(&saved_paths, &[v1_path], &[managed_v1.clone()]));

    // Step 2: User clicks "Add Virtual Display" during privacy -> creates independent v2 next to v1
    let plan_v2 = plan_display_layout(
        &[(v1_key, v1_rect)],
        &[(v1_key, "\\\\.\\DISPLAY_V1".into(), v1_rect)],
        None,
        1920,
        1080,
        60,
    );
    let vc = plan_v2.vdisp_change.expect("v2 must attach cleanly to the right of v1");
    assert_eq!((vc.x, vc.y, vc.set_primary), (1920, 0, false));
    let managed_v2 = mk_managed_vdisp("v2", 99, 2);

    // Step 3: User clicks "New Window" on v2 during privacy -> sibling authorization passes
    let (_host, _viewer, links) = window_links(1).await;
    let mut sessions = SessionRegistry::new();
    sessions.register(&links[0].1, 1, "peer-rog", Window::Primary);
    assert!(private_sibling_allowed(
        true,
        "peer-rog",
        "peer-rog",
        "v1",
        "v2",
        "grant-abc",
        "grant-abc",
        sessions.has_unique_primary("peer-rog", links[0].1.stable_id()),
    ));

    // Step 4: User disables Privacy -> physical ROG panel restores to (0,0) while persistent v2 remains attached
    let mut live_modes = saved_modes.clone();
    let v2_after_path = mk_ccd_path(99, 2, live_modes.len() as u32, 60, true, 0);
    live_modes.push(mk_ccd_source_mode(99, 2560, 0, 1920, 1080));
    let live_paths = vec![rog_phys_path, v2_after_path];

    assert!(
        same_saved_layout_with_managed(&saved_paths, &saved_modes, &live_paths, &live_modes, &[managed_v2]),
        "privacy exit must succeed when user-created managed v2 remains attached alongside restored ROG panel"
    );
}


/// 11. Regression for real headless server bug: attaching VDisp #2 causes Windows CCD
/// topology DB to silently reset VDisp #1 from 1280x720 to 1920x1080. `plan_display_layout`
/// must restore VDisp #1's pre-attach resolution (1280x720) AND place VDisp #2 flush at x=1280.
#[test]
fn matrix_vdisplay_restores_existing_mode_drifted_by_ccd_topology_db() {
    let v1 = target(99, 1);
    let before = vec![(v1, rect(0, 0, 1280, 720))];
    // After attaching VDisp #2, Windows CCD reloaded cached 1920x1080 on VDisp #1.
    let current_others = vec![(v1, "\\\\.\\DISPLAY3".into(), rect(0, 0, 1920, 1080))];
    let plan = plan_display_layout(
        &before,
        &current_others,
        Some(DisplayModeInfo { rect: rect(1920, 0, 1920, 1080), width: 1920, height: 1080, hz: 120 }),
        1920,
        1080,
        120,
    );
    assert_eq!(plan.other_moves.len(), 1);
    assert_eq!(plan.other_moves[0].device_name, "\\\\.\\DISPLAY3");
    assert_eq!(plan.other_moves[0].restore_size, Some((1280, 720)));
    assert!(plan.other_moves[0].set_primary);
    let vc = plan.vdisp_change.expect("VDisp #2 must pull flush to restored x=1280");
    assert_eq!((vc.x, vc.y, vc.set_primary), (1280, 0, false));
}

/// 12. Attaching a 2nd virtual display when Windows CCD drops the pre-attach physical display:
/// dropped physical target is detected and restored on a free source, `plan_display_layout`
/// keeps `phys_rog` primary at (0, 0), and `privacy::enable` sees `had_physical = true`.
#[test]
fn matrix_attach_second_vdisp_recovers_dropped_physical_and_keeps_had_physical_true() {
    let phys_rog = target(10, 300);
    let v1 = target(99, 1);
    let v2 = target(99, 2);

    // Before attaching v2: [phys_rog, v1] are active.
    let before_keys = vec![phys_rog, v1];
    // After attaching v2, Windows CCD applied a cached topology that dropped phys_rog, leaving [v1, v2].
    let current_after_attach = vec![v1, v2];
    let dropped = find_dropped_before_targets(&before_keys, &current_after_attach);
    assert_eq!(dropped, vec![phys_rog]);

    let mut p_phys = mk_ccd_path(10, 300, 0, 240, true, 0);
    p_phys.sourceInfo.id = 0;
    p_phys.flags = 0; // dropped (inactive)
    let mut p_v1 = mk_ccd_path(99, 1, 1, 60, true, 0);
    p_v1.sourceInfo.id = 0;
    p_v1.flags = DISPLAYCONFIG_PATH_ACTIVE;
    let mut p_v2 = mk_ccd_path(99, 2, 2, 60, true, 0);
    p_v2.sourceInfo.id = 1;
    p_v2.flags = DISPLAYCONFIG_PATH_ACTIVE;

    let all_paths = vec![p_phys, p_v1, p_v2];
    let keep_active = vec![phys_rog, v1, v2];
    let restored = build_restore_dropped_paths(&all_paths, &dropped, &keep_active)
        .expect("dropped physical display must be re-activated alongside v1 and v2");
    assert_eq!(restored.len(), 3);
    let restored_phys = restored
        .iter()
        .find(|p| p.targetInfo.adapterId.LowPart == 10 && p.targetInfo.id == 300)
        .expect("phys_rog must be present in restored path set");
    assert_ne!(restored_phys.flags & DISPLAYCONFIG_PATH_ACTIVE, 0);
    assert_eq!(unsafe { restored_phys.sourceInfo.Anonymous.modeInfoIdx }, DISPLAYCONFIG_PATH_MODE_IDX_INVALID);

    // Layout planner now sees phys_rog back in `current_others` and restores it as primary at (0, 0).
    let before_rects = vec![
        (phys_rog, rect(0, 0, 2560, 1600)),
        (v1, rect(2560, 0, 1920, 1080)),
    ];
    let current_others = vec![
        (phys_rog, r"\\.\DISPLAY44".into(), rect(1920, 0, 2560, 1600)),
        (v1, r"\\.\DISPLAY_V1".into(), rect(0, 0, 1920, 1080)),
    ];
    let plan = plan_display_layout(
        &before_rects,
        &current_others,
        Some(DisplayModeInfo { rect: rect(4480, 0, 1920, 1080), width: 1920, height: 1080, hz: 60 }),
        1920,
        1080,
        60,
    );
    let phys_move = plan
        .other_moves
        .iter()
        .find(|m| m.device_name == r"\\.\DISPLAY44")
        .expect("phys_rog must be moved back to (0, 0) primary");
    assert_eq!((phys_move.x, phys_move.y, phys_move.set_primary), (0, 0, true));

    // When privacy::enable subsequently snapshots active paths, phys_rog is visible -> had_physical = true.
    let managed = vec![mk_managed_vdisp("v1", 99, 1), mk_managed_vdisp("v2", 99, 2)];
    assert!(
        original_physical_visible(&restored, &restored, &managed),
        "privacy::enable must see restored physical display (had_physical = true)"
    );
}

/// 13. Closing a sibling virtual display during active privacy mode wakes a physical monitor:
/// `needs_privacy_reapply_after_sibling_close` detects the leak, and after re-suppression
/// `roster_allowed(true, ...)` and `private_index` remain valid.
#[test]
fn matrix_closing_sibling_vdisp_during_privacy_triggers_resuppression() {
    let p_phys = mk_ccd_path(10, 300, 0, 240, true, 0);
    let p_v1 = mk_ccd_path(99, 1, 1, 60, true, 0);
    let managed_remaining = vec![mk_managed_vdisp("v1", 99, 1)];

    // After closing sibling v2, Windows CCD wakes physical monitor alongside v1.
    let live_after_v2_close = vec![p_phys, p_v1];
    assert!(
        needs_privacy_reapply_after_sibling_close(true, &live_after_v2_close, &managed_remaining),
        "must detect woken physical display after closing sibling virtual display"
    );

    // Before re-suppression, privacy monitor roster rejects the physical leak.
    let phys_desc = mk_monitor_desc("phys-rog", "ROG Panel", 0, 0, 2560, 1600, false);
    let v1_desc = mk_monitor_desc("v1", "Virtual 1", 0, 0, 1920, 1080, true);
    assert!(!monitors::roster_allowed(true, &[phys_desc, v1_desc.clone()]));

    // After re-applying disable_physical_keep_virtual, only v1 remains active.
    let live_after_resuppress = vec![p_v1];
    assert!(!needs_privacy_reapply_after_sibling_close(
        true,
        &live_after_resuppress,
        &managed_remaining
    ));
    assert!(monitors::roster_allowed(true, &[v1_desc.clone()]));
    assert_eq!(monitors::private_index(&[v1_desc], "v1").ok(), Some(0));
}

/// 14. Creating a virtual display while privacy mode is active:
/// - rejects creation during recovery,
/// - rejects `Auto` virtual display when a physical monitor existed or is live,
/// - allows `Temporary` virtual display with `persist_topology = false`,
/// - and `turn_off_woken_flags(false)` omits `SDC_SAVE_TO_DATABASE` so Windows CCD
///   does not persist the privacy-mode topology into the user's normal layout.
#[test]
fn matrix_privacy_active_create_display_policy_and_non_persistent_flags() {
    // Recovery in progress blocks any new virtual display.
    assert!(evaluate_create_display_policy(true, true, true, false, DisplayKind::Temporary).is_err());

    // Auto virtual display is blocked if privacy suppressed a physical display or one is live.
    assert!(evaluate_create_display_policy(false, true, true, false, DisplayKind::Auto).is_err());
    assert!(evaluate_create_display_policy(false, false, false, true, DisplayKind::Auto).is_err());

    // Temporary virtual display during active privacy succeeds without persisting topology.
    let policy =
        evaluate_create_display_policy(false, true, true, false, DisplayKind::Temporary).unwrap();
    assert!(!policy.persist_topology);
    let flags = turn_off_woken_flags(policy.persist_topology);
    assert_eq!(flags & SDC_SAVE_TO_DATABASE, SET_DISPLAY_CONFIG_FLAGS(0));

    // Normal mode persists topology and includes SDC_SAVE_TO_DATABASE.
    let normal_policy =
        evaluate_create_display_policy(false, false, false, true, DisplayKind::Temporary).unwrap();
    assert!(normal_policy.persist_topology);
    let normal_flags = turn_off_woken_flags(normal_policy.persist_topology);
    assert_ne!(normal_flags & SDC_SAVE_TO_DATABASE, SET_DISPLAY_CONFIG_FLAGS(0));
}
