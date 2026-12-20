//! Real loopback QUIC sessions and device proofs; only the headless Windows display fixture is synthetic.
use super::*;
use crate::{host::private_fixture, monitors::Selection, pipeline::PipeShared, proto::{self, Msg}};
use iroh::{Endpoint, RelayMode, SecretKey, endpoint::Connection};

const ALPN: &[u8] = b"rc-issue34-test";

async fn endpoint() -> Endpoint {
    Endpoint::builder(iroh::endpoint::presets::Minimal).clear_ip_transports()
        .bind_addr("127.0.0.1:0").unwrap().alpns(vec![ALPN.to_vec()])
        .relay_mode(RelayMode::Disabled).bind().await.unwrap()
}

async fn connect(viewer: &Endpoint, host: &Endpoint) -> (Connection, Connection) {
    let addr = crate::net::dial_addr(host.id(), &host.bound_sockets(), &[]);
    let (a, b) = tokio::join!(viewer.connect(addr, ALPN), async { host.accept().await.unwrap().await.unwrap() });
    (a.unwrap(), b)
}

async fn send(conn: &Connection, msg: Msg) {
    let mut s = conn.open_uni().await.unwrap();
    s.write_all(&msg.encode()).await.unwrap();
    s.finish().unwrap();
}

async fn receive(conn: &Connection) -> Msg {
    proto::read_msg(&mut conn.accept_uni().await.unwrap()).await.unwrap()
}

#[tokio::test]
async fn issue34_loopback_child_is_scoped_to_one_authenticated_parent() {
    for had_physical in [false, true] {
    tokio::time::timeout(Duration::from_secs(15), async {
        let (host, main_ep, child_ep) = tokio::join!(endpoint(), endpoint(), endpoint());
        let (main, parent_conn) = connect(&main_ep, &host).await;
        let (popout, child_conn) = connect(&child_ep, &host).await;
        let device = SecretKey::generate();
        let parent_proof = crate::ident::issue(&device, main_ep.id());
        let owner = crate::ident::identify(parent_conn.remote_id(), &parent_proof).unwrap().to_string();
        let _parent = private_fixture::Primary::new(&parent_conn, &owner);
        let p = PrivacyController::new(PathBuf::from("issue34-loopback.key"), false, None);
        *p.inner.state.lock().unwrap() = Some(ActivePrivacy {
            popout_parent: None, owner_peer_id: owner.clone(), had_physical,
            target_vdisp_id: "A".into(), handoff: None, created_vdisp_id: None, saved_paths: vec![], saved_modes: vec![],
            target_device_path: None,
            icon_snap: None, auto_guard_pause: None, input_blocker: None, overlay_guard: None, lock_failed: false,
            resuppress_budget: ResuppressBudget::default(),
        });
        // A legacy controller speaks ordinary detached Hello. Reject it
        // without adding a lease, but distinguish it from a missing output.
        let legacy = p.admit_detached(&owner, "B", None, |_| panic!("legacy child admitted"))
            .unwrap_err();
        assert!(legacy.is::<PrivatePopoutNeedsGrant>());
        let other = p.admit_detached("different-device", "B", None, |_| panic!("other child admitted"))
            .unwrap_err();
        assert!(other.is::<crate::monitors::DisplayUnavailable>());
        send(&parent_conn, p.popout_grant(&owner, &parent_conn).unwrap()).await;
        let Msg::PrivatePopout { grant, primary } = receive(&main).await else { panic!("missing grant") };
        assert_eq!(primary, "A");
        send(&popout, Msg::PrivateHello { grant: grant.clone(),
            caps: proto::CAN_DETACHED_DISPLAY, proof: crate::ident::issue(&device, child_ep.id()),
            quality: Default::default(), vdisplay: VdisplayHello {
                last_display_id: "B".into(), ..Default::default()
            },
        }).await;
        let Msg::PrivateHello { proof, vdisplay, grant: token, .. } = receive(&child_conn).await else { panic!("missing hello") };
        let child_owner = crate::ident::identify(child_conn.remote_id(), &proof).unwrap().to_string();
        let id = vdisplay.last_display_id.as_str();
        let sh = Arc::new(PipeShared { monitors: Selection::detached(id.into()), ..Default::default() });
        let validate_fixture = |primary: &str| {
            assert_eq!(primary, "A");
            // Windows DXGI/CCD checks themselves have separate synthetic-path tests.
            assert_eq!(id, "B");
            Ok(())
        };
        let mut _child = None;
        p.admit_with_topology(&child_owner, id, Some(&token), validate_fixture, |private| {
            assert_eq!(private, Some(("A", had_physical)));
            _child = Some(private_fixture::scoped_child(&child_conn, &child_owner, id, private, sh.clone()));
        }).unwrap();
        assert_eq!(p.protected_display().as_deref(), Some("A"));
        assert_eq!(sh.monitors.active_id().as_deref(), Some("B"));
        assert_eq!(sh.monitors.needs_output_bound_capture(), had_physical);
        // Synthetic driver-write boundary; no Windows setting or display is touched.
        crate::host::before_display_driver_write();
        assert_eq!(sh.stop.load(Ordering::Acquire), had_physical);
        assert!(main.close_reason().is_none());
        p.end_popout_parent(parent_conn.stable_id());
        assert!(sh.stop.load(Ordering::Acquire));
        let expected = if had_physical { proto::CLOSE_PRIVACY_REBIND } else { proto::CLOSE_DISPLAY_UNAVAILABLE };
        let reason = popout.closed().await;
        assert!(matches!(reason, iroh::endpoint::ConnectionError::ApplicationClosed(ref ac)
            if ac.error_code.into_inner() == u64::from(expected)));
        assert!(p.admit_with_topology(&child_owner, id, Some(&token), validate_fixture, |_| panic!("stale grant")).is_err());
        assert!(main.close_reason().is_none());
    }).await.expect("loopback test timed out");
    }
}
