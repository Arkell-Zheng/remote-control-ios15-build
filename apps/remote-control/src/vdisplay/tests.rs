use std::{
    path::PathBuf,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

use anyhow::bail;
use windows::{
    Win32::{
        Devices::Display::{
            DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_PATH_INFO,
            SDC_SAVE_TO_DATABASE, SET_DISPLAY_CONFIG_FLAGS,
        },
        Foundation::{LUID, POINTL, RECT},
        Graphics::Gdi::{DISPLAYCONFIG_PATH_ACTIVE, DISPLAYCONFIG_PATH_MODE_IDX_INVALID},
    },
    core::GUID,
};

use super::{config::*, driver::*, manager::*, reconcile::*, topology::*};
use crate::ccd::{normalize_topology_positions, same_luid};

fn rect(left: i32, top: i32, width: i32, height: i32) -> RECT {
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

#[test]
fn extend_retry_depends_on_the_observed_layout_not_success_alone() {
    for rc in [0, 31] {
        assert!(retry_unconfirmed_extend(rc, false));
        assert!(!retry_unconfirmed_extend(rc, true));
    }
    for rc in [5, 50, 87] {
        assert!(!retry_unconfirmed_extend(rc, false));
        assert!(!retry_unconfirmed_extend(rc, true));
    }
}

#[test]
fn free_source_retry_preserves_the_original_path_or_does_nothing() {
    use windows::Win32::{
        Devices::Display::{
            DISPLAYCONFIG_MODE_INFO_TYPE_TARGET, DISPLAYCONFIG_RATIONAL,
            DISPLAYCONFIG_SOURCE_MODE, DISPLAYCONFIG_TARGET_MODE,
        },
        Graphics::Gdi::DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE,
    };

    let luid = LUID { LowPart: 7, HighPart: 0 };
    let out = SudoAddOut { adapter_luid: luid, target_id: 265 };
    let mut hdmi = DISPLAYCONFIG_PATH_INFO::default();
    hdmi.flags = DISPLAYCONFIG_PATH_ACTIVE | DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE;
    hdmi.sourceInfo.adapterId = luid;
    hdmi.sourceInfo.id = 0;
    hdmi.sourceInfo.Anonymous.modeInfoIdx = 0xffff; // mode 0, no clone group
    hdmi.targetInfo.adapterId = luid;
    hdmi.targetInfo.id = 18;
    hdmi.targetInfo.Anonymous.modeInfoIdx = 0x1ffff; // mode 1, no desktop-image entry
    hdmi.targetInfo.targetAvailable = true.into();
    let mut mirror = hdmi;
    mirror.targetInfo.id = out.target_id;
    let mut spare = mirror;
    spare.flags &= !DISPLAYCONFIG_PATH_ACTIVE;
    spare.sourceInfo.id = 2;
    let mut src = DISPLAYCONFIG_MODE_INFO {
        infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
        id: 0,
        adapterId: luid,
        ..Default::default()
    };
    src.Anonymous.sourceMode = DISPLAYCONFIG_SOURCE_MODE {
        width: 3840,
        height: 2160,
        ..Default::default()
    };
    let mut tgt = DISPLAYCONFIG_MODE_INFO {
        infoType: DISPLAYCONFIG_MODE_INFO_TYPE_TARGET,
        id: 18,
        adapterId: luid,
        ..Default::default()
    };
    let mut target_mode = DISPLAYCONFIG_TARGET_MODE::default();
    target_mode.targetVideoSignalInfo.vSyncFreq = DISPLAYCONFIG_RATIONAL {
        Numerator: 60_000,
        Denominator: 1001,
    };
    tgt.Anonymous.targetMode = target_mode;
    let modes = [src, tgt];
    let before = [BeforeDisplay {
        path: ActivePath {
            placeholder: false,
            device_name: "HDMI".into(),
            source_adapter_luid: luid,
            source_id: 0,
            adapter_luid: luid,
            target_id: 18,
        },
        mode: Some(DisplayModeInfo {
            rect: rect(0, 0, 3840, 2160),
            width: 3840,
            height: 2160,
            hz: 60,
        }),
    }];
    let plan = free_source_plan(&[hdmi, mirror, spare], &modes, &before, &out).unwrap();
    assert_eq!(plan.len(), 2);
    assert_eq!(
        (plan[0].targetInfo.id, plan[0].sourceInfo.id, plan[0].flags),
        (18, 0, hdmi.flags)
    );
    assert_eq!(unsafe { plan[0].targetInfo.Anonymous.modeInfoIdx }, 0x1ffff);
    assert_eq!((plan[1].targetInfo.id, plan[1].sourceInfo.id), (265, 2));
    assert_eq!(
        unsafe { plan[1].sourceInfo.Anonymous.modeInfoIdx },
        DISPLAYCONFIG_PATH_MODE_IDX_INVALID
    );
    assert_eq!(
        unsafe { plan[1].targetInfo.Anonymous.modeInfoIdx },
        DISPLAYCONFIG_PATH_MODE_IDX_INVALID
    );
    assert!(free_source_plan(&[hdmi, mirror], &modes, &before, &out).is_err());
    let mut bad = spare;
    bad.sourceInfo.id = hdmi.sourceInfo.id;
    assert!(free_source_plan(&[hdmi, mirror, bad], &modes, &before, &out).is_err());
    bad = spare;
    bad.sourceInfo.adapterId.LowPart += 1;
    assert!(free_source_plan(&[hdmi, mirror, bad], &modes, &before, &out).is_err());
    assert!(free_source_plan(&[hdmi, mirror, spare], &modes[..1], &before, &out).is_err());
    assert!(free_source_plan(&[hdmi, mirror, spare], &modes, &[], &out).is_err());
    let mut other = hdmi;
    other.targetInfo.id += 1;
    assert!(free_source_plan(&[hdmi, mirror, spare, other], &modes, &before, &out).is_err());
}

#[test]
fn reconnect_invalidates_a_collected_grace_expiry() {
    let deadline = Instant::now();
    let display = VirtualDisplayInfo {
        slot: 1,
        id: "test-display".into(),
        guid: GUID::from_u128(0),
        device_name: String::new(),
        adapter_luid: LUID::default(),
        target_id: 0,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
        kind: DisplayKind::Temporary,
        peer_slot: 0,
        source: DisplaySource::Remote {
            peer_id: "peer".into(),
            peer_name: String::new(),
        },
        expires_at: Some(deadline),
    };
    // No background thread, live driver, or real topology. Exercise the actual
    // reconnect/disconnect transitions after the watchdog has taken its snapshot.
    let mgr = VirtualDisplayManager {
        inner: Arc::new(ManagerInner {
            host_id: String::new(),
            config_path: PathBuf::new(),
            op_lock: Mutex::new(()),
            state: Mutex::new(State {
                displays: vec![display],
                closing: vec![],
                attaching_count: 0,
                attaching_targets: vec![],
                config: Default::default(),
                driver_override: None,
                driver_probe_cache: None,
            }),
            on_change: Mutex::new(None),
            display_gate: Mutex::new(None),
            restore_pending: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            wake: std::sync::Condvar::new(),
            watchdog: Mutex::new(None),
        }),
    };
    mgr.on_peer_connected("peer");
    mgr.close_if_grace_expired("test-display", deadline).unwrap();
    assert_eq!(mgr.inner.state.lock().unwrap().displays[0].expires_at, None);
    mgr.on_peer_disconnected("peer", &[]);
    mgr.close_if_grace_expired("test-display", deadline).unwrap();
    assert!(mgr.inner.state.lock().unwrap().displays[0].expires_at.unwrap() > deadline);

    mgr.on_peer_connected("peer");
    mgr.on_peer_disconnected("peer", &["test-display".into()]);
    assert_eq!(mgr.inner.state.lock().unwrap().displays[0].expires_at, None);
    mgr.resume_idle_expiry();
    let resumed = mgr.inner.state.lock().unwrap().displays[0].expires_at.unwrap();
    mgr.resume_idle_expiry();
    assert_eq!(
        mgr.inner.state.lock().unwrap().displays[0].expires_at,
        Some(resumed)
    );
    mgr.on_peer_connected("peer");
    mgr.close_if_grace_expired("test-display", resumed).unwrap();
    assert_eq!(mgr.inner.state.lock().unwrap().displays[0].expires_at, None);
}

#[test]
fn issue31_requested_mode_requires_real_matching_observation() {
    assert!(require_attached_mode(None, 2560, 1440, 120).is_err());
    assert!(require_attached_mode(Some(mode(0, 0, 1920, 1080, 60)), 2560, 1440, 120).is_err());
    assert!(require_attached_mode(Some(mode(0, 0, 2560, 1440, 0)), 2560, 1440, 120).is_err());
    assert!(require_attached_mode(Some(mode(0, 0, 2560, 1440, 119)), 2560, 1440, 120).is_ok());
    assert!(require_attached_mode(Some(mode(0, 0, 2560, 1440, 121)), 2560, 1440, 120).is_err());
}

#[test]
fn issue31_do_not_apply_modes_to_shared_or_missing_targets() {
    let p = ActivePath {
        placeholder: false,
        device_name: "DISPLAY-A".into(),
        adapter_luid: LUID::default(),
        target_id: 10,
        source_adapter_luid: LUID::default(),
        source_id: 1,
    };
    let key = TargetKey::from_path(&p);
    let mut other = p.clone();
    other.target_id = 11;
    other.device_name = "DISPLAY-B".into();
    assert!(independent_path(&[other.clone()], key).is_none());
    assert!(independent_path(&[p.clone(), other.clone()], key).is_none());
    other.source_id = 2;
    assert!(independent_path(&[p.clone(), other.clone()], key).is_some());
    other.device_name = "display-a".into();
    assert!(independent_path(&[p, other], key).is_none());
}

fn key(id: u32) -> TargetKey {
    TargetKey {
        luid_low: 1,
        luid_high: 0,
        target_id: id,
    }
}

fn mode(left: i32, top: i32, width: u32, height: u32, hz: u32) -> DisplayModeInfo {
    DisplayModeInfo {
        rect: rect(left, top, width as i32, height as i32),
        width,
        height,
        hz,
    }
}

#[test]
fn validate_spec_checks_ranges_and_rounds_odd_down() {
    assert_eq!(validate_spec(1920, 1080, 60).unwrap(), (1920, 1080, 60));
    assert_eq!(validate_spec(3440, 1440, 100).unwrap(), (3440, 1440, 100));
    assert_eq!(validate_spec(3840, 2160, 240).unwrap(), (3840, 2160, 240));
    // Portrait allowed
    assert_eq!(validate_spec(1080, 2400, 120).unwrap(), (1080, 2400, 120));
    // Odd dimensions rounded down by 1
    assert_eq!(validate_spec(1921, 1081, 75).unwrap(), (1920, 1080, 75));
    assert_eq!(validate_spec(1281, 721, 60).unwrap(), (1280, 720, 60));

    // Out of range
    assert!(validate_spec(1024, 768, 60).is_err());
    assert!(validate_spec(1280, 600, 60).is_err());
    assert!(validate_spec(4096, 2160, 60).is_err());
    assert!(validate_spec(3840, 2400, 60).is_err());
    assert!(validate_spec(1920, 1080, 59).is_err());
    assert!(validate_spec(1920, 1080, 241).is_err());
}

#[test]
fn persistent_add_uses_free_slot_and_restore_never_claims_a_remote_display() {
    let make = |slot, kind, source| VirtualDisplayInfo {
        slot,
        kind,
        source,
        id: String::new(),
        guid: GUID::from_u128(0),
        device_name: String::new(),
        adapter_luid: LUID::default(),
        target_id: 0,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 125,
        peer_slot: 0,
        expires_at: None,
    };
    let mut active = vec![make(
        1,
        DisplayKind::Temporary,
        DisplaySource::Remote {
            peer_id: "peer".into(),
            peer_name: String::new(),
        },
    )];
    let saved_unrestored = vec![SavedPersistentDisplay {
        slot: 2,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
    }];
    // New persistent and remote slots avoid colliding with an un-restored saved slot 2.
    assert!(matches!(
        persistent_slot(&active, &saved_unrestored, None).unwrap(),
        PersistentSlot::Free(3)
    ));
    assert_eq!(next_free_remote_slot(&active, &saved_unrestored), Some(3));
    assert!(matches!(
        persistent_slot(&active, &[], None).unwrap(),
        PersistentSlot::Free(2)
    ));
    assert!(persistent_slot(&active, &[], Some(1)).is_err());
    assert!(matches!(
        persistent_slot(&active, &[], Some(4)).unwrap(),
        PersistentSlot::Free(4)
    ));
    for slot in 2..=MAX_VIRTUAL_DISPLAYS as u8 {
        active.push(make(slot, DisplayKind::Persistent, DisplaySource::Local));
    }
    assert!(persistent_slot(&active, &[], None).is_err());
    assert!(matches!(
        persistent_slot(&active, &[], Some(3)).unwrap(),
        PersistentSlot::Restored(existing) if std::ptr::eq(existing, &active[2])
    ));
}

#[test]
fn plan_reconcile_prunes_ephemeral_restores_persistent_and_refreshes_names() {
    let luid = LUID { LowPart: 42, HighPart: 0 };
    let make_disp = |slot: u8, id: &str, kind, dev: &str, target_id: u32| VirtualDisplayInfo {
        slot,
        id: id.into(),
        guid: GUID::from_u128(slot as u128),
        device_name: dev.into(),
        adapter_luid: luid,
        target_id,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
        kind,
        source: if kind == DisplayKind::Persistent {
            DisplaySource::Local
        } else {
            DisplaySource::Remote {
                peer_id: "p1".into(),
                peer_name: "peer".into(),
            }
        },
        peer_slot: 0,
        expires_at: None,
    };

    // Slot 1: persistent ghost (in displays & saved, not active)
    // Slot 2: persistent missing from displays (e.g. previous restore failed), still in saved
    // Slot 3: persistent active, but Windows renamed \\.\DISPLAY18 -> \\.\DISPLAY22
    // Slot 4: temporary ghost (not active) -> must be pruned
    let displays = vec![
        make_disp(1, "p1", DisplayKind::Persistent, r"\\.\DISPLAY17", 261),
        make_disp(3, "p3", DisplayKind::Persistent, r"\\.\DISPLAY18", 263),
        make_disp(4, "t4", DisplayKind::Temporary, r"\\.\DISPLAY19", 264),
    ];
    let saved = vec![
        SavedPersistentDisplay {
            slot: 1,
            width: 1920,
            height: 1080,
            hz: 60,
            dpi_percent: 100,
        },
        SavedPersistentDisplay {
            slot: 2,
            width: 2560,
            height: 1440,
            hz: 120,
            dpi_percent: 125,
        },
        SavedPersistentDisplay {
            slot: 3,
            width: 1920,
            height: 1080,
            hz: 60,
            dpi_percent: 100,
        },
    ];
    let active_paths = vec![ActivePath {
        placeholder: false,
        device_name: r"\\.\DISPLAY22".into(),
        source_adapter_luid: luid,
        adapter_luid: luid,
        source_id: 2,
        target_id: 263,
    }];

    let plan = plan_reconcile(&displays, &saved, &active_paths, &[]);
    assert_eq!(plan.name_updates, vec![("p3".into(), r"\\.\DISPLAY22".into())]);
    assert_eq!(plan.prune_ephemeral_ids, vec!["t4".to_string()]);
    assert_eq!(
        plan.restore_persistent,
        vec![
            SavedPersistentDisplay {
                slot: 1,
                width: 1920,
                height: 1080,
                hz: 60,
                dpi_percent: 100,
            },
            SavedPersistentDisplay {
                slot: 2,
                width: 2560,
                height: 1440,
                hz: 120,
                dpi_percent: 125,
            },
        ]
    );
}

#[test]
fn raw_close_confirmation_distinguishes_absence_from_visibility_or_query_failure() {
    let luid = LUID { LowPart: 4, HighPart: 7 };
    let mut path = DISPLAYCONFIG_PATH_INFO::default(); // no display name lookup
    path.targetInfo.adapterId = luid;
    path.targetInfo.id = 17;
    let paths = [path];
    assert!(raw_target_present(&paths, luid, 17));
    assert!(!raw_target_present(&paths, luid, 18));
    assert!(!raw_target_present(
        &paths,
        LUID { LowPart: 4, HighPart: 8 },
        17
    ));
    assert!(wait_path_removed(Duration::ZERO, || Ok(false)).is_ok());
    assert!(
        wait_path_removed(Duration::ZERO, || Ok(true))
            .unwrap_err()
            .to_string()
            .contains("still active")
    );
    let err = wait_path_removed(Duration::ZERO, || bail!("injected CCD error")).unwrap_err();
    assert!(format!("{err:#}").contains("injected CCD error"));
}

#[test]
fn acknowledged_close_retries_confirmation_without_removing_or_restoring_again() {
    let path = std::env::temp_dir().join(format!("rc-vdisp-pending-{}.txt", std::process::id()));
    let info = VirtualDisplayInfo {
        slot: 3,
        id: "p3".into(),
        guid: GUID::from_u128(3),
        device_name: "DISPLAY3".into(),
        adapter_luid: LUID::default(),
        target_id: 3,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
        kind: DisplayKind::Persistent,
        source: DisplaySource::Local,
        peer_slot: 0,
        expires_at: None,
    };
    let state = Mutex::new(State {
        displays: vec![info.clone()],
        closing: vec![],
        attaching_count: 0,
        attaching_targets: vec![],
        config: PersistentConfig::default(),
        driver_override: None,
        driver_probe_cache: None,
    });
    upsert_persistent_config(&mut state.lock().unwrap(), &info, &path);
    assert_eq!(PersistentConfig::load(&path).displays.len(), 1);
    let calls = std::cell::Cell::new(0);
    let original = vec![("pre-close".to_owned(), 11, 22)];
    for query_failed in [false, true] {
        let result = close_live_display_if_present(
            &state,
            &path,
            "P3",
            |_| {
                calls.set(calls.get() + 1);
                Ok((None, Some(original.clone())))
            },
            |_| {
                wait_path_removed(Duration::ZERO, || {
                    if query_failed {
                        bail!("topology unavailable")
                    } else {
                        Ok(true)
                    }
                })
            },
            || panic!("close did not finish"),
        );
        assert!(result.is_err());
        let st = state.lock().unwrap();
        assert_eq!(st.displays.len(), 1);
        assert_eq!(st.closing[0].2.as_ref(), Some(&original));
        assert_eq!(
            st.closing.iter().map(|c| c.0).collect::<Vec<_>>(),
            [info.guid]
        );
        assert!(plan_reconcile(&st.displays, &st.config.displays, &[], &st.closing).is_empty());
        assert!(PersistentConfig::load(&path).displays.is_empty()); // no restore on restart
    }
    let done = close_live_display_if_present(
        &state,
        &path,
        "p3",
        |_| panic!("duplicate remove"),
        |_| Ok(()),
        || assert!(state.try_lock().unwrap().displays.is_empty()),
    )
    .unwrap().unwrap();
    assert_eq!(done.0.guid, info.guid);
    assert_eq!(done.1, Some(original));
    assert!(state.lock().unwrap().closing.is_empty());
    assert_eq!(calls.get(), 1);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn explicit_close_keeps_retryable_records_on_driver_or_config_failure() {
    let dir = std::env::temp_dir().join(format!("rc-vdisp-close-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vdisplays.txt");
    let info = VirtualDisplayInfo {
        slot: 2,
        id: "p2".into(),
        guid: GUID::from_u128(2),
        device_name: "DISPLAY2".into(),
        adapter_luid: LUID::default(),
        target_id: 2,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
        kind: DisplayKind::Persistent,
        source: DisplaySource::Local,
        peer_slot: 0,
        expires_at: None,
    };
    let state = Mutex::new(State {
        displays: vec![info.clone()],
        closing: vec![],
        attaching_count: 0,
        attaching_targets: vec![],
        config: PersistentConfig::default(),
        driver_override: None,
        driver_probe_cache: None,
    });
    upsert_persistent_config(&mut state.lock().unwrap(), &info, &path);
    let original = std::fs::read(&path).unwrap();

    let error = close_live_display(
        &state,
        &path,
        "P2",
        |_| {
            assert!(state.try_lock().is_ok());
            bail!("injected driver error")
        },
        |_| panic!("failed removal must not be confirmed"),
        || panic!("driver failure must not publish a removal"),
    )
    .unwrap_err();
    assert!(error.to_string().contains("injected driver error"));
    assert_eq!(state.lock().unwrap().displays.len(), 1);
    assert_eq!(state.lock().unwrap().config.displays.len(), 1);
    assert_eq!(std::fs::read(&path).unwrap(), original);

    // A path below an ordinary file cannot be saved. Keep the slot marked closing
    // until a retry can save it; reconciliation must not put the screen back.
    let bad = path.join("impossible");
    let notified = std::cell::Cell::new(false);
    let error = close_live_display(
        &state,
        &bad,
        "p2",
        |_| Ok(()),
        |_| Ok(()),
        || {
            assert_eq!(
                state.try_lock().unwrap().closing.iter().map(|c| c.0).collect::<Vec<_>>(),
                [info.guid]
            );
            notified.set(true);
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("saving failed"));
    assert!(notified.get());
    {
        let mut st = state.lock().unwrap();
        assert!(remove_persistent_config(&mut st, 2, &bad).is_err());
        assert_eq!(st.config.displays.len(), 1);
        assert!(plan_reconcile(&st.displays, &st.config.displays, &[], &st.closing).is_empty());
    }
    assert_eq!(std::fs::read(&path).unwrap(), original);
    close_live_display(
        &state,
        &path,
        "p2",
        |_| panic!("already removed"),
        |_| Ok(()),
        || {},
    )
    .unwrap();
    assert!(PersistentConfig::load(&path).displays.is_empty());
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn privacy_temporary_close_prunes_dead_ghost_only_when_ccd_confirms_absent() {
    let dir = std::env::temp_dir().join(format!("rc-vdisp-temp-close-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vdisplays.txt");
    let info = VirtualDisplayInfo {
        slot: 1,
        id: "temp-1".into(),
        guid: GUID::from_u128(11),
        device_name: "DISPLAY9".into(),
        adapter_luid: LUID::default(),
        target_id: 9,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
        kind: DisplayKind::Temporary,
        source: DisplaySource::Remote {
            peer_id: "p1".into(),
            peer_name: "P1".into(),
        },
        peer_slot: 0,
        expires_at: None,
    };
    let state = Mutex::new(State {
        displays: vec![info.clone()],
        closing: vec![],
        attaching_count: 0,
        attaching_targets: vec![],
        config: PersistentConfig::default(),
        driver_override: None,
        driver_probe_cache: None,
    });
    let notified = std::cell::Cell::new(0);
    // 1. Driver error while CCD still reports display active -> error preserved, record kept.
    let err = close_privacy_temporary_inner(
        &state,
        &path,
        "temp-1",
        |_| bail!("driver crashed 0x8007050B"),
        |_| bail!("still active in CCD"),
        || notified.set(notified.get() + 1),
    )
    .unwrap_err();
    assert!(err.to_string().contains("0x8007050B"));
    assert_eq!(state.lock().unwrap().displays.len(), 1);
    assert_eq!(notified.get(), 0);

    // 2. Driver error when CCD confirms virtual display is already gone -> dead ghost pruned, Ok(()).
    close_privacy_temporary_inner(
        &state,
        &path,
        "temp-1",
        |_| bail!("driver crashed 0x8007050B"),
        |_| Ok(()),
        || notified.set(notified.get() + 1),
    )
    .unwrap();
    assert!(state.lock().unwrap().displays.is_empty());
    assert_eq!(notified.get(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn upsert_and_remove_persistent_config_preserve_unrestored_slots() {
    let dir = std::env::temp_dir().join(format!("rc-vdisp-upsert-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vdisplays.txt");

    let mut st = State {
        displays: Vec::new(),
        closing: vec![],
        attaching_count: 0,
        attaching_targets: Vec::new(),
        config: PersistentConfig {
            last_width: 1920,
            last_height: 1080,
            last_hz: 60,
            displays: vec![
                SavedPersistentDisplay {
                    slot: 1,
                    width: 1920,
                    height: 1080,
                    hz: 60,
                    dpi_percent: 100,
                },
                SavedPersistentDisplay {
                    slot: 2,
                    width: 2560,
                    height: 1440,
                    hz: 120,
                    dpi_percent: 125,
                },
            ],
        },
        driver_override: None,
        driver_probe_cache: None,
    };
    let slot3 = VirtualDisplayInfo {
        slot: 3,
        id: "p3".into(),
        guid: GUID::from_u128(3),
        device_name: r"\\.\DISPLAY20".into(),
        adapter_luid: LUID::default(),
        target_id: 3,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
        kind: DisplayKind::Persistent,
        source: DisplaySource::Local,
        peer_slot: 0,
        expires_at: None,
    };
    // Even though slots 1 & 2 are not currently in `st.displays`, adding slot 3
    // and later removing slot 3 must preserve saved slots 1 & 2 in `vdisplays.txt`.
    upsert_persistent_config(&mut st, &slot3, &path);
    assert_eq!(PersistentConfig::load(&path).displays.len(), 3);
    remove_persistent_config(&mut st, 3, &path).unwrap();
    let reloaded = PersistentConfig::load(&path);
    assert_eq!(reloaded.displays.len(), 2);
    assert_eq!(reloaded.displays[0].slot, 1);
    assert_eq!(reloaded.displays[1].slot, 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn plan_remote_restore_fills_missing_slots_and_respects_cap() {
    let mk = |slot: u8,
              id: &str,
              kind: DisplayKind,
              source: DisplaySource,
              w: u16,
              h: u16,
              hz: u16,
              dpi: u16| VirtualDisplayInfo {
        slot,
        id: id.into(),
        guid: GUID::from_u128(slot as u128),
        device_name: format!(r"\\.\DISPLAY{slot}"),
        adapter_luid: LUID::default(),
        target_id: slot as u32,
        width: w,
        height: h,
        hz,
        dpi_percent: dpi,
        kind,
        source,
        peer_slot: slot.saturating_sub(1),
        expires_at: None,
    };
    let peer_a = || DisplaySource::Remote {
        peer_id: "peer-a".into(),
        peer_name: "A".into(),
    };
    let peer_b = || DisplaySource::Remote {
        peer_id: "peer-b".into(),
        peer_name: "B".into(),
    };
    let spec_a = crate::proto::VdisplaySpec {
        width: 2560,
        height: 1440,
        hz: 120,
        dpi_percent: 125,
    };
    let spec_b = crate::proto::VdisplaySpec {
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
    };
    let spec_c = crate::proto::VdisplaySpec {
        width: 1280,
        height: 720,
        hz: 60,
        dpi_percent: 100,
    };

    // 2 alive (one with clamped DPI 100 vs saved 125) out of 3 remembered -> only create the 3rd.
    let displays = vec![
        mk(1, "d1", DisplayKind::Temporary, peer_a(), 2560, 1440, 120, 100),
        mk(2, "d2", DisplayKind::Temporary, peer_a(), 1920, 1080, 60, 100),
    ];
    let plan = plan_remote_restore(&displays, "peer-a", &[spec_a, spec_b, spec_c], MAX_VIRTUAL_DISPLAYS);
    assert_eq!(plan.existing.len(), 2);
    assert_eq!(plan.existing[0].saved_index, Some(0));
    assert_eq!(plan.existing[1].saved_index, Some(1));
    assert_eq!(plan.to_create, vec![(2, spec_c)]);
    assert_eq!(plan.skipped_due_to_limit, 0);

    // Host-wide cap: 2 persistent + 1 other peer = 3 occupied -> only 1 free slot, never evict.
    let busy = vec![
        mk(1, "p1", DisplayKind::Persistent, DisplaySource::Local, 1920, 1080, 60, 100),
        mk(2, "p2", DisplayKind::Persistent, DisplaySource::Local, 1920, 1080, 60, 100),
        mk(3, "b1", DisplayKind::Temporary, peer_b(), 1920, 1080, 60, 100),
    ];
    let plan = plan_remote_restore(&busy, "peer-a", &[spec_a, spec_b, spec_c], MAX_VIRTUAL_DISPLAYS);
    assert!(plan.existing.is_empty());
    assert_eq!(plan.to_create, vec![(0, spec_a)]);
    assert_eq!(plan.skipped_due_to_limit, 2);
}

#[test]
fn reconcile_skips_when_guard_blocks() {
    let dir = std::env::temp_dir().join(format!("rc-vdisp-guard-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mgr = VirtualDisplayManager::new("host-guard".into(), dir.join("vdisplays.txt"), None);
    mgr.bind_display_gate(std::sync::Weak::new());
    let rep = mgr.reconcile_displays().unwrap();
    assert!(rep.skipped);
    assert!(!rep.changed());
    mgr.shutdown(false);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn issue52_persistent_restore_survives_a_closed_gate_and_is_consumed_once() {
    use std::sync::atomic::Ordering;
    let dir = std::env::temp_dir().join(iroh::SecretKey::generate().public().to_string());
    let vd = VirtualDisplayManager::new("restore".into(), dir.join("vdisplays.txt"), None);
    let pending = || vd.inner.restore_pending.load(Ordering::Acquire);
    vd.bind_display_gate(std::sync::Weak::new());
    vd.restore_persistent();
    assert!(pending());

    // A live, idle gate can now claim the startup work. Empty config never probes the driver.
    let _privacy = crate::privacy::PrivacyController::new(dir.join("device.key"), false, Some(vd.clone()));
    vd.resume_idle_expiry();
    let deadline = Instant::now() + Duration::from_secs(2);
    while pending() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(!pending());
    vd.resume_idle_expiry();
    assert!(!pending());
    vd.shutdown(false);
}

#[test]
fn deterministic_guids_are_stable_and_distinct() {
    let p1a = derive_persistent_guid("host-abc", 1);
    let p1b = derive_persistent_guid("host-abc", 1);
    let p2 = derive_persistent_guid("host-abc", 2);
    let r1 = derive_remote_guid("peer-xyz", 0);
    let r2 = derive_remote_guid("peer-xyz", 1);
    assert_eq!(p1a, p1b);
    assert_ne!(p1a, p2);
    assert_ne!(p1a, r1);
    assert_ne!(r1, r2);
    assert_eq!(guid_to_string(&p1a).len(), 36);
}

#[test]
fn persistent_config_round_trips() {
    let dir = std::env::temp_dir().join(format!("rc-vdisp-cfg-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vdisplays.txt");

    let cfg = PersistentConfig {
        last_width: 2560,
        last_height: 1440,
        last_hz: 144,
        displays: vec![
            SavedPersistentDisplay {
                slot: 1,
                width: 2560,
                height: 1440,
                hz: 60,
                dpi_percent: 0,
            },
            SavedPersistentDisplay {
                slot: 3,
                width: 1920,
                height: 1080,
                hz: 120,
                dpi_percent: 125,
            },
        ],
    };
    cfg.save(&path).unwrap();
    let loaded = PersistentConfig::load(&path);
    assert_eq!(loaded, cfg);
    assert_eq!(loaded.next_free_slot(), Some(2));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn layout_plan_keeps_valid_remembered_placement() {
    let p1 = rect(0, 0, 2560, 1440);
    let p2 = rect(2560, -666, 1440, 2560);
    let before = vec![(key(1), p1), (key(2), p2)];
    let others = vec![
        (key(1), r"\\.\DISPLAY1".into(), p1),
        (key(2), r"\\.\DISPLAY2".into(), p2),
    ];
    // Virtual display arrived at (4000, 0) matching requested mode -> no-op.
    let plan = plan_display_layout(
        &before,
        &others,
        Some(mode(4000, 0, 1920, 1080, 60)),
        1920,
        1080,
        60,
    );
    assert!(plan.is_empty());
    // Remembered alignment with vertical monitor P2 (top=-300 >= min_top=-666) -> also no-op.
    let plan = plan_display_layout(
        &before,
        &others,
        Some(mode(4000, -300, 1920, 1080, 60)),
        1920,
        1080,
        60,
    );
    assert!(plan.is_empty());
}

#[test]
fn layout_plan_moves_virtual_display_out_of_negative_origin() {
    let p1 = rect(0, 0, 1920, 1080);
    let before = vec![(key(1), p1)];
    let others = vec![(key(1), r"\\.\DISPLAY1".into(), p1)];

    // Virtual display placed left of primary at (-2400, 0): reposition without touching P1.
    let plan = plan_display_layout(
        &before,
        &others,
        Some(mode(-2400, 0, 2400, 1080, 120)),
        2400,
        1080,
        120,
    );
    assert!(plan.other_moves.is_empty());
    assert_eq!(
        plan.vdisp_change,
        Some(VirtualDisplayChange {
            x: 1920,
            y: 0,
            set_primary: false,
            apply_mode: false,
        })
    );

    // Virtual display placed above primary at (0, -1080): reposition to right edge.
    let plan = plan_display_layout(
        &before,
        &others,
        Some(mode(0, -1080, 1920, 1080, 60)),
        1920,
        1080,
        60,
    );
    assert!(plan.other_moves.is_empty());
    assert_eq!(
        plan.vdisp_change,
        Some(VirtualDisplayChange {
            x: 1920,
            y: 0,
            set_primary: false,
            apply_mode: false,
        })
    );
}

#[test]
fn layout_plan_restores_primary_when_virtual_display_steals_origin() {
    let before = vec![(key(1), rect(0, 0, 2560, 1440))];
    // Windows put the virtual display at (0, 0) and pushed physical primary to (2400, 0).
    let others = vec![(key(1), r"\\.\DISPLAY1".into(), rect(2400, 0, 2560, 1440))];
    let plan = plan_display_layout(
        &before,
        &others,
        Some(mode(0, 0, 2400, 1080, 120)),
        2400,
        1080,
        120,
    );
    assert_eq!(
        plan.other_moves,
        vec![DisplayMove {
            device_name: r"\\.\DISPLAY1".into(),
            x: 0,
            y: 0,
            set_primary: true,
            restore_size: None,
        }]
    );
    assert_eq!(
        plan.vdisp_change,
        Some(VirtualDisplayChange {
            x: 2560,
            y: 0,
            set_primary: false,
            apply_mode: false,
        })
    );
}

#[test]
fn layout_plan_restores_shifted_physical_and_closes_gap() {
    let before = vec![(key(1), rect(0, 0, 2560, 1440))];
    // Suppose a woken screen temporarily took (0,0) and pushed P1 to (1920,0) and V1 to (4480,0).
    let others = vec![(key(1), r"\\.\DISPLAY1".into(), rect(1920, 0, 2560, 1440))];
    let plan = plan_display_layout(
        &before,
        &others,
        Some(mode(4480, 0, 1920, 1080, 60)),
        1920,
        1080,
        60,
    );
    assert_eq!(
        plan.other_moves,
        vec![DisplayMove {
            device_name: r"\\.\DISPLAY1".into(),
            x: 0,
            y: 0,
            set_primary: true,
            restore_size: None,
        }]
    );
    // V1 is pulled flush to P1's restored right edge (2560, 0) rather than left floating at 4480.
    assert_eq!(
        plan.vdisp_change,
        Some(VirtualDisplayChange {
            x: 2560,
            y: 0,
            set_primary: false,
            apply_mode: false,
        })
    );
}

#[test]
fn layout_plan_handles_headless_host() {
    // Headless host with matching mode at (0, 0): no-op.
    let plan = plan_display_layout(&[], &[], Some(mode(0, 0, 1920, 1080, 60)), 1920, 1080, 60);
    assert!(plan.is_empty());
    // Headless host with wrong resolution at (0, 0): apply mode only, stay at (0, 0).
    let plan = plan_display_layout(&[], &[], Some(mode(0, 0, 1024, 768, 60)), 1920, 1080, 60);
    assert_eq!(
        plan.vdisp_change,
        Some(VirtualDisplayChange {
            x: 0,
            y: 0,
            set_primary: false,
            apply_mode: true,
        })
    );
    // Headless host where virtual display arrived unattached: set primary at (0, 0).
    let plan = plan_display_layout(&[], &[], None, 1920, 1080, 60);
    assert_eq!(
        plan.vdisp_change,
        Some(VirtualDisplayChange {
            x: 0,
            y: 0,
            set_primary: true,
            apply_mode: true,
        })
    );
}

#[test]
fn close_live_display_if_present_is_idempotent_after_completed_removal() {
    let dir = std::env::temp_dir().join(format!("rc-vdisp-idemp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("vdisplays.txt");
    let info = VirtualDisplayInfo {
        slot: 2,
        id: "v2".into(),
        guid: GUID::from_u128(22),
        device_name: r"\\.\DISPLAY22".into(),
        adapter_luid: LUID::default(),
        target_id: 22,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
        kind: DisplayKind::Temporary,
        source: DisplaySource::Remote {
            peer_id: "p1".into(),
            peer_name: "P1".into(),
        },
        peer_slot: 0,
        expires_at: None,
    };
    let state = Mutex::new(State {
        displays: vec![info.clone()],
        closing: vec![],
        attaching_count: 0,
        attaching_targets: vec![],
        config: PersistentConfig::default(),
        driver_override: None,
        driver_probe_cache: None,
    });
    let remove_calls = std::cell::Cell::new(0);
    let first = close_live_display_if_present(
        &state,
        &path,
        "v2",
        |_| {
            remove_calls.set(remove_calls.get() + 1);
            Ok((None, None))
        },
        |_| Ok(()),
        || {},
    )
    .unwrap();
    assert_eq!(first.as_ref().map(|(d, _)| d.id.as_str()), Some("v2"));
    assert_eq!(remove_calls.get(), 1);
    assert!(state.lock().unwrap().displays.is_empty());

    let second = close_live_display_if_present(
        &state,
        &path,
        "v2",
        |_| panic!("second idempotent close must not call driver remove"),
        |_| panic!("second idempotent close must not call confirm"),
        || panic!("second idempotent close must not notify"),
    )
    .unwrap();
    assert!(second.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn close_layout_preserves_rog_outputs_and_excludes_hotplug_and_last_screen() {
    let path = |gpu, id, on, attached: bool| {
        let mut p = DISPLAYCONFIG_PATH_INFO::default();
        p.targetInfo.adapterId.LowPart = gpu;
        p.targetInfo.id = id;
        p.targetInfo.targetAvailable = attached.into();
        p.flags = if on { DISPLAYCONFIG_PATH_ACTIVE } else { 0 };
        p
    };
    // One physical and four virtual outputs; two dormant physical targets, an
    // alternate inactive route to the active output, and an unplugged connector.
    let all = [
        path(1, 44, true, true),
        path(2, 21, true, true),
        path(2, 18, true, true),
        path(2, 19, true, true),
        path(2, 20, true, true),
        path(1, 45, false, true),
        path(1, 46, false, true),
        path(1, 44, false, true),
        path(1, 47, false, false),
        path(1, 21, false, true),
    ];
    let target = path_key(&all[1]);
    let (guard, keep) = CloseLayout::plan(&all, target, &[], false).unwrap();
    assert_eq!(
        keep.iter().map(path_key).collect::<Vec<_>>(),
        [all[0], all[2], all[3], all[4]]
            .iter()
            .map(path_key)
            .collect::<Vec<_>>()
    );
    assert_eq!(
        guard.dormant,
        [all[5], all[6], all[9]]
            .iter()
            .map(path_key)
            .collect::<Vec<_>>()
    );
    assert!(CloseLayout::plan(&all[1..2], target, &[], false).is_none());
    assert!(CloseLayout::plan(&[all[1], path(1, 4, true, false)], target, &[], false).is_none());
}

#[test]
fn normalize_topology_positions_reanchors_origin_and_compacts_gap_for_virtual_and_plain_modes() {
    use windows::Win32::Graphics::Gdi::DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE;
    let make_mode = |x: i32, y: i32, w: u32, h: u32| {
        let mut m = DISPLAYCONFIG_MODE_INFO::default();
        m.infoType = DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE;
        m.Anonymous.sourceMode.width = w;
        m.Anonymous.sourceMode.height = h;
        m.Anonymous.sourceMode.position = POINTL { x, y };
        m
    };

    // Case 1: QDC_VIRTUAL_MODE_AWARE (sourceModeInfoIdx in high 16 bits); woken physical at (0,0)
    // was stripped, leaving virtual display at (2880, 0). Must re-anchor to (0, 0).
    let mut p_vma = DISPLAYCONFIG_PATH_INFO::default();
    p_vma.flags = DISPLAYCONFIG_PATH_ACTIVE | DISPLAYCONFIG_PATH_SUPPORT_VIRTUAL_MODE;
    p_vma.sourceInfo.Anonymous.modeInfoIdx = (1u32 << 16) | 0x0003;
    let mut modes_vma = vec![
        make_mode(0, 0, 2880, 1800),
        make_mode(2880, 0, 2560, 1440),
    ];
    normalize_topology_positions(&[p_vma], &mut modes_vma);
    assert_eq!(
        unsafe { modes_vma[1].Anonymous.sourceMode.position },
        POINTL { x: 0, y: 0 }
    );

    // Case 2: Plain modeInfoIdx; middle display stripped leaving a horizontal gap and no (0,0).
    let mut p1 = DISPLAYCONFIG_PATH_INFO::default();
    p1.flags = DISPLAYCONFIG_PATH_ACTIVE;
    p1.sourceInfo.Anonymous.modeInfoIdx = 1;
    let mut p2 = DISPLAYCONFIG_PATH_INFO::default();
    p2.flags = DISPLAYCONFIG_PATH_ACTIVE;
    p2.sourceInfo.Anonymous.modeInfoIdx = 2;
    let mut modes_plain = vec![
        make_mode(0, 0, 1920, 1080),
        make_mode(1920, 0, 2560, 1440),
        make_mode(6400, 0, 1920, 1080),
    ];
    normalize_topology_positions(&[p1, p2], &mut modes_plain);
    assert_eq!(
        unsafe { modes_plain[1].Anonymous.sourceMode.position },
        POINTL { x: 0, y: 0 }
    );
    assert_eq!(
        unsafe { modes_plain[2].Anonymous.sourceMode.position },
        POINTL { x: 2560, y: 0 }
    );

    // Case 3: Corner-only touching monitors must align to share a positive-length edge.
    let mut modes_corner = vec![
        make_mode(0, 0, 1920, 1080),
        make_mode(0, 0, 1920, 1080),
        make_mode(1920, 1080, 1920, 1080),
    ];
    normalize_topology_positions(&[p1, p2], &mut modes_corner);
    assert_eq!(
        unsafe { modes_corner[1].Anonymous.sourceMode.position },
        POINTL { x: 0, y: 0 }
    );
    assert_eq!(
        unsafe { modes_corner[2].Anonymous.sourceMode.position },
        POINTL { x: 1920, y: 0 }
    );
}

#[test]
fn find_dropped_before_targets_and_build_restore_paths_reattaches_vanished_physical() {
    let phys_luid = LUID { LowPart: 10, HighPart: 0 };
    let virt_luid = LUID { LowPart: 99, HighPart: 0 };
    let phys_rog = TargetKey::from_parts(phys_luid, 300);
    let v1 = TargetKey::from_parts(virt_luid, 1);
    let v2 = TargetKey::from_parts(virt_luid, 2);

    let before = vec![phys_rog, v1];
    let current_active = vec![v1, v2];
    let dropped = find_dropped_before_targets(&before, &current_active);
    assert_eq!(dropped, vec![phys_rog]);

    let mk_path = |adapter: LUID, source_id: u32, target_id: u32, active: bool, available: bool| {
        let mut p = DISPLAYCONFIG_PATH_INFO::default();
        p.sourceInfo.adapterId = adapter;
        p.sourceInfo.id = source_id;
        p.sourceInfo.Anonymous.modeInfoIdx = 0;
        p.targetInfo.adapterId = adapter;
        p.targetInfo.id = target_id;
        p.targetInfo.Anonymous.modeInfoIdx = 1;
        p.targetInfo.targetAvailable = available.into();
        if active {
            p.flags = DISPLAYCONFIG_PATH_ACTIVE;
        }
        p
    };

    let all_paths = vec![
        mk_path(phys_luid, 0, 300, false, true),
        mk_path(phys_luid, 1, 300, false, true),
        mk_path(virt_luid, 0, 1, true, true),
        mk_path(virt_luid, 1, 2, true, true),
    ];
    // Both connectors still exist, but only one can use the sole free source.
    // A partial plan may never be presented as recovery of both outputs.
    let other = TargetKey::from_parts(phys_luid, 301);
    let conflict = [
        mk_path(phys_luid, 0, 300, false, true),
        mk_path(phys_luid, 0, 301, false, true),
    ];
    assert!(
        build_restore_dropped_paths(&conflict, &[phys_rog, other], &[]).is_none(),
        "partial restore must not count as complete"
    );
    let flexible = [
        conflict[0],
        mk_path(phys_luid, 1, 300, false, true),
        conflict[1],
    ];
    let full = build_restore_dropped_paths(&flexible, &[phys_rog, other], &[]).unwrap();
    assert_eq!(full.iter().map(|p| p.sourceInfo.id).collect::<Vec<_>>(), [1, 0]);
    let unplugged = [mk_path(phys_luid, 0, 300, false, false)];
    let physical = RetainedOutput {
        key: phys_rog,
        managed: false,
    };
    let managed = RetainedOutput {
        key: phys_rog,
        managed: true,
    };
    assert!(missing_retained(&[physical], &unplugged).is_empty());
    assert_eq!(missing_retained(&[managed], &unplugged), [phys_rog]);
    assert_eq!(missing_retained(&[physical], &[]), [phys_rog]); // ambiguous, do not declare success
    assert_eq!(missing_retained(&[physical], &flexible), [phys_rog]);
    assert!(missing_retained(&[physical], &full).is_empty());
    // Private recovery must not actively keep an incidental physical fallback.
    let mixed = [
        mk_path(phys_luid, 0, 300, true, true),
        mk_path(virt_luid, 0, 1, false, true),
        mk_path(virt_luid, 1, 2, true, true),
    ];
    let private = build_restore_dropped_paths(&mixed, &[v1], &[v1, v2]).unwrap();
    assert_eq!(private.len(), 2);
    assert!(
        private
            .iter()
            .all(|p| same_luid(p.targetInfo.adapterId, virt_luid))
    );
    let keep_active = vec![phys_rog, v1, v2];
    let restored = build_restore_dropped_paths(&all_paths, &dropped, &keep_active)
        .expect("must build restore path set containing phys_rog, v1, and v2");
    assert_eq!(restored.len(), 3);
    let targets: Vec<TargetKey> = restored
        .iter()
        .map(|p| TargetKey::from_parts(p.targetInfo.adapterId, p.targetInfo.id))
        .collect();
    assert!(targets.contains(&phys_rog));
    assert!(targets.contains(&v1));
    assert!(targets.contains(&v2));
    for p in &restored {
        assert_ne!(p.flags & DISPLAYCONFIG_PATH_ACTIVE, 0);
    }
    // Restored path must have invalid mode indices so Windows picks a valid mode cleanly.
    let restored_phys = restored
        .iter()
        .find(|p| TargetKey::from_parts(p.targetInfo.adapterId, p.targetInfo.id) == phys_rog)
        .unwrap();
    assert_eq!(
        unsafe { restored_phys.sourceInfo.Anonymous.modeInfoIdx },
        DISPLAYCONFIG_PATH_MODE_IDX_INVALID
    );
    assert_eq!(
        unsafe { restored_phys.targetInfo.Anonymous.modeInfoIdx },
        DISPLAYCONFIG_PATH_MODE_IDX_INVALID
    );
    // No duplicate (source adapter, source id) pairs.
    for i in 0..restored.len() {
        for j in (i + 1)..restored.len() {
            let clash = same_luid(restored[i].sourceInfo.adapterId, restored[j].sourceInfo.adapterId)
                && restored[i].sourceInfo.id == restored[j].sourceInfo.id;
            assert!(!clash, "source IDs collided between path {i} and path {j}");
        }
    }
}

#[test]
fn turn_off_woken_flags_omits_database_save_when_not_persisting() {
    let normal = turn_off_woken_flags(true);
    let privacy = turn_off_woken_flags(false);
    assert_ne!(normal & SDC_SAVE_TO_DATABASE, SET_DISPLAY_CONFIG_FLAGS(0));
    assert_eq!(privacy & SDC_SAVE_TO_DATABASE, SET_DISPLAY_CONFIG_FLAGS(0));
}

#[test]
fn wait_path_removed_with_ping_keeps_driver_alive_during_slow_teardown() {
    let mut polls = 0u32;
    let mut pings = 0u32;
    let res = wait_path_removed_with_ping(
        Duration::from_millis(1200),
        || {
            polls += 1;
            Ok(polls < 12)
        },
        || {
            pings += 1;
        },
    );
    assert!(res.is_ok());
    assert!(pings >= 1, "slow teardown polling must invoke sudo_ping keepalive");
}

#[test]
fn patch_ccd_modes_for_layout_moves_primary_and_restores_drifted_size() {
    let mut p_phys = DISPLAYCONFIG_PATH_INFO::default();
    p_phys.flags = DISPLAYCONFIG_PATH_ACTIVE;
    p_phys.sourceInfo.Anonymous.modeInfoIdx = 0;
    p_phys.targetInfo.Anonymous.modeInfoIdx = 10;

    let mut p_v1 = DISPLAYCONFIG_PATH_INFO::default();
    p_v1.flags = DISPLAYCONFIG_PATH_ACTIVE;
    p_v1.sourceInfo.Anonymous.modeInfoIdx = 1;
    p_v1.targetInfo.Anonymous.modeInfoIdx = 11;

    let mut p_v2 = DISPLAYCONFIG_PATH_INFO::default();
    p_v2.flags = DISPLAYCONFIG_PATH_ACTIVE;
    p_v2.sourceInfo.Anonymous.modeInfoIdx = 2;
    p_v2.targetInfo.Anonymous.modeInfoIdx = 12;

    let mut m0 = DISPLAYCONFIG_MODE_INFO {
        infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
        ..Default::default()
    };
    m0.Anonymous.sourceMode.width = 3840;
    m0.Anonymous.sourceMode.height = 2160;
    m0.Anonymous.sourceMode.position = POINTL { x: 6400, y: 0 };

    let mut m1 = DISPLAYCONFIG_MODE_INFO {
        infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
        ..Default::default()
    };
    m1.Anonymous.sourceMode.width = 3840;
    m1.Anonymous.sourceMode.height = 2160;
    m1.Anonymous.sourceMode.position = POINTL { x: 0, y: 0 };

    let mut m2 = DISPLAYCONFIG_MODE_INFO {
        infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
        ..Default::default()
    };
    m2.Anonymous.sourceMode.width = 2560;
    m2.Anonymous.sourceMode.height = 1440;
    m2.Anonymous.sourceMode.position = POINTL { x: 3840, y: 0 };

    let mut paths = vec![p_phys, p_v1, p_v2];
    let mut modes = vec![m0, m1, m2];
    let names = vec![
        r"\\.\DISPLAY44".to_string(),
        r"\\.\DISPLAY18".to_string(),
        r"\\.\DISPLAY19".to_string(),
    ];
    let plan = LayoutPlan {
        other_moves: vec![
            DisplayMove {
                device_name: r"\\.\DISPLAY18".into(),
                x: 3840,
                y: 0,
                set_primary: false,
                restore_size: Some((2560, 1440)),
            },
            DisplayMove {
                device_name: r"\\.\DISPLAY44".into(),
                x: 0,
                y: 0,
                set_primary: true,
                restore_size: None,
            },
        ],
        vdisp_change: Some(VirtualDisplayChange {
            x: 6400,
            y: 0,
            set_primary: false,
            apply_mode: false,
        }),
    };

    assert!(patch_ccd_modes_for_layout(
        &mut paths,
        &mut modes,
        &names,
        r"\\.\DISPLAY19",
        2560,
        1440,
        &plan,
    ));
    unsafe {
        assert_eq!(modes[0].Anonymous.sourceMode.position, POINTL { x: 0, y: 0 });
        assert_eq!(
            (
                modes[0].Anonymous.sourceMode.width,
                modes[0].Anonymous.sourceMode.height
            ),
            (3840, 2160)
        );
        assert_eq!(
            modes[1].Anonymous.sourceMode.position,
            POINTL { x: 3840, y: 0 }
        );
        assert_eq!(
            (
                modes[1].Anonymous.sourceMode.width,
                modes[1].Anonymous.sourceMode.height
            ),
            (2560, 1440)
        );
        assert_eq!(
            paths[1].targetInfo.Anonymous.modeInfoIdx,
            DISPLAYCONFIG_PATH_MODE_IDX_INVALID
        );
        assert_eq!(
            modes[2].Anonymous.sourceMode.position,
            POINTL { x: 6400, y: 0 }
        );
    }
}

#[test]
fn plan_other_hz_restores_detects_drifted_refresh_rates_only() {
    let k1 = TargetKey {
        luid_low: 1,
        luid_high: 0,
        target_id: 1,
    };
    let k2 = TargetKey {
        luid_low: 1,
        luid_high: 0,
        target_id: 2,
    };
    let k3 = TargetKey {
        luid_low: 1,
        luid_high: 0,
        target_id: 3,
    };
    let k4 = TargetKey {
        luid_low: 1,
        luid_high: 0,
        target_id: 4,
    };
    let k_new = TargetKey {
        luid_low: 1,
        luid_high: 0,
        target_id: 9,
    };

    let before = vec![(k1, 180), (k2, 180), (k3, 59), (k4, 0)];
    let current = vec![
        (k1, r"\\.\DISPLAY33".to_string(), 60),
        (k2, r"\\.\DISPLAY34".to_string(), 120),
        (k3, r"\\.\DISPLAY1".to_string(), 60),
        (k4, r"\\.\DISPLAY2".to_string(), 60),
        (k_new, r"\\.\DISPLAY35".to_string(), 180),
    ];

    assert_eq!(
        plan_other_hz_restores(&before, &current),
        vec![
            (r"\\.\DISPLAY33".to_string(), 180),
            (r"\\.\DISPLAY34".to_string(), 180),
        ]
    );
}

#[test]
fn attach_guard_tracks_and_clears_on_commit_and_drop() {
    let state = Mutex::new(State {
        displays: Vec::new(),
        closing: Vec::new(),
        attaching_count: 0,
        attaching_targets: Vec::new(),
        config: PersistentConfig::default(),
        driver_override: None,
        driver_probe_cache: None,
    });
    let target = TargetKey {
        luid_low: 7,
        luid_high: 0,
        target_id: 42,
    };
    let info = VirtualDisplayInfo {
        slot: 1,
        id: "v1".into(),
        guid: GUID::from_u128(1),
        device_name: r"\\.\DISPLAY2".into(),
        adapter_luid: LUID { LowPart: 7, HighPart: 0 },
        target_id: 42,
        width: 1920,
        height: 1080,
        hz: 60,
        dpi_percent: 100,
        kind: DisplayKind::Temporary,
        source: DisplaySource::Local,
        peer_slot: 0,
        expires_at: None,
    };

    // Commit clears attaching_count and attaching_targets in the same lock as displays push.
    let mut guard = AttachGuard::enter(&state);
    assert_eq!(state.lock().unwrap().attaching_count, 1);
    guard.register_target(target);
    assert_eq!(state.lock().unwrap().attaching_targets, vec![target]);
    guard.commit(|st| st.displays.push(info.clone()));
    {
        let st = state.lock().unwrap();
        assert_eq!(st.attaching_count, 0);
        assert!(st.attaching_targets.is_empty());
        assert_eq!(st.displays.len(), 1);
    }

    // Drop without commit automatically cleans up on error/rollback.
    {
        let mut guard = AttachGuard::enter(&state);
        guard.register_target(target);
        assert_eq!(state.lock().unwrap().attaching_count, 1);
        assert_eq!(state.lock().unwrap().attaching_targets, vec![target]);
    }
    let st = state.lock().unwrap();
    assert_eq!(st.attaching_count, 0);
    assert!(st.attaching_targets.is_empty());
}

#[test]
fn attaching_device_names_maps_only_registered_targets() {
    let target = TargetKey {
        luid_low: 7,
        luid_high: 0,
        target_id: 42,
    };
    let other = TargetKey {
        luid_low: 7,
        luid_high: 0,
        target_id: 99,
    };
    let paths = vec![
        ActivePath {
            placeholder: false,
            device_name: r"\\.\DISPLAY1".into(),
            source_adapter_luid: LUID { LowPart: 7, HighPart: 0 },
            adapter_luid: LUID { LowPart: 7, HighPart: 0 },
            source_id: 0,
            target_id: 99,
        },
        ActivePath {
            placeholder: false,
            device_name: r"\\.\DISPLAY2".into(),
            source_adapter_luid: LUID { LowPart: 7, HighPart: 0 },
            adapter_luid: LUID { LowPart: 7, HighPart: 0 },
            source_id: 1,
            target_id: 42,
        },
    ];
    assert!(attaching_device_names_for(&[], &paths).is_empty());
    assert_eq!(
        attaching_device_names_for(&[target], &paths),
        vec![r"\\.\DISPLAY2".to_string()]
    );
    assert_eq!(
        attaching_device_names_for(&[target, other], &paths),
        vec![r"\\.\DISPLAY1".to_string(), r"\\.\DISPLAY2".to_string()]
    );
}
