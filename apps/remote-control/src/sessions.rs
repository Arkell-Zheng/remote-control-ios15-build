//! Connections shared by desktop, terminal and file sessions. A host stop
//! or permission revocation must close all of them, even without a UI.
use crate::net;
use iroh::endpoint::Connection;

use std::{collections::BTreeSet, sync::Mutex};

pub(crate) static SESSIONS: Mutex<Vec<(Connection, usize)>> = Mutex::new(Vec::new());
static TAKEN_OVER: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());
pub(crate) const TAKEN_OVER_REASON: &[u8] = b"taken over by another device";

/// Closes every session with `code` (`net::CLOSE_*`), so viewers
/// learn why at once instead of at the idle timeout.
pub fn close_sessions(code: u32) {
    let reason: &[u8] = match code {
        net::CLOSE_SHUTDOWN => b"restarting or shutting down",
        net::CLOSE_DISCONNECTED => b"disconnected on the host",
        _ => b"host stopped",
    };
    for (c, _) in SESSIONS.lock().unwrap().drain(..) {
        c.close(code.into(), reason);
    }
}

pub fn session_count() -> usize {
    SESSIONS.lock().unwrap().len()
}

/// A shell, command or copy (`term`) counts as a session: 【断开】 and going away end it too.
pub fn track(conn: &Connection) {
    track_slot(conn, 0);
}

pub(crate) fn track_slot(conn: &Connection, slot: usize) {
    SESSIONS.lock().unwrap().push((conn.clone(), slot));
}

// Privacy ownership transfer can itself close a private child. Mark the old
// generation before transfer so even that child sees the takeover close reason.
#[cfg(win_mac_desktop)]
pub(crate) fn mark_taken_over_slot(slot: usize) {
    assert_ne!(slot, 0);
    let sessions = SESSIONS.lock().unwrap();
    let mut marked = TAKEN_OVER.lock().unwrap();
    marked.extend(sessions.iter().filter(|(_, s)| *s == slot).map(|(c, _)| c.stable_id()));
}

#[cfg(win_mac_desktop)]
pub(crate) fn is_taken_over(conn: &Connection) -> bool {
    is_taken_over_id(conn.stable_id())
}

#[cfg(win_mac_desktop)]
pub(crate) fn is_taken_over_id(stable_id: usize) -> bool {
    TAKEN_OVER.lock().unwrap().contains(&stable_id)
}

pub(crate) fn close_slot(slot: usize, code: u32) {
    close_registered_slot(&mut SESSIONS.lock().unwrap(), slot, code);
}

fn close_registered_slot(sessions: &mut Vec<(Connection, usize)>, slot: usize, code: u32) {
    if slot == 0 { return; }
    sessions.retain(|(conn, tracked)| {
        if *tracked != slot { return true; }
        let reason: &[u8] = if code == net::CLOSE_TAKEN_OVER {
            TAKEN_OVER.lock().unwrap().insert(conn.stable_id());
            TAKEN_OVER_REASON
        } else {
            b"host stopped"
        };
        conn.close(code.into(), reason);
        false
    });
}

pub(crate) fn take_taken_over(conn: &Connection) -> bool {
    TAKEN_OVER.lock().unwrap().remove(&conn.stable_id())
}

pub fn remove(conn: &Connection) -> bool {
    let mut sessions = SESSIONS.lock().unwrap();
    // A pooled connection may serve multiple streams. Only this use ended.
    if let Some(index) = sessions.iter().position(|(c, _)| c.stable_id() == conn.stable_id()) {
        sessions.swap_remove(index);
    }
    sessions.is_empty()
}

#[cfg(test)]
#[tokio::test]
async fn close_slot_isolates_windows_terminal_and_successor_and_consumes_marks() -> anyhow::Result<()> {
    use iroh::{Endpoint, EndpointAddr, RelayMode, endpoint::{presets::Minimal, ConnectionError}};

    let alpn = b"test/takeover";
    let bind = || Endpoint::builder(Minimal).clear_ip_transports().bind_addr("127.0.0.1:0").unwrap()
        .alpns(vec![alpn.to_vec()]).relay_mode(RelayMode::Disabled).bind();
    let server = bind().await?;
    let addr = EndpointAddr::new(server.id()).with_ip_addr(server.bound_sockets()[0]);
    let mut clients = Vec::new();
    let mut peers = Vec::new();
    let mut registry = Vec::new();
    // Different ephemeral window identities share one authenticated device slot.
    for slot in [71, 71, 72, 0] {
        let client = bind().await?;
        let (remote, host) = tokio::join!(client.connect(addr.clone(), alpn), async {
            server.accept().await.unwrap().await
        });
        let host = host?;
        registry.push((host.clone(), slot));
        peers.push((remote?, host));
        clients.push(client);
    }
    close_registered_slot(&mut registry, 0, net::CLOSE_TAKEN_OVER);
    assert_eq!(registry.len(), 4);
    close_registered_slot(&mut registry, 71, net::CLOSE_TAKEN_OVER);
    assert_eq!(registry.iter().map(|(_, s)| *s).collect::<Vec<_>>(), [72, 0]);
    for (remote, host) in &peers[..2] {
        let reason = tokio::time::timeout(std::time::Duration::from_secs(3), remote.closed()).await?;
        assert!(matches!(reason, ConnectionError::ApplicationClosed(c)
            if c.error_code.into_inner() == u64::from(net::CLOSE_TAKEN_OVER) && c.reason.as_ref() == TAKEN_OVER_REASON));
        assert!(take_taken_over(host));
        assert!(!take_taken_over(host));
    }
    for (remote, host) in &peers[2..] {
        assert!(remote.close_reason().is_none() && host.close_reason().is_none());
        assert!(!take_taken_over(host));
    }
    close_registered_slot(&mut registry, 72, net::CLOSE_DISCONNECTED);
    assert!(!take_taken_over(&peers[2].1));
    for client in clients { client.close().await; }
    server.close().await;
    Ok(())
}
