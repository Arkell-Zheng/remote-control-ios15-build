//! Network helpers shared by the Windows app and Android: the public relays,
//! the QUIC transport settings, and what a connection's paths are.

use std::{
    net::{IpAddr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayUrl, TransportAddr,
    endpoint::{ConnectError, ConnectOptions, ConnectingError, Connection, ConnectionError, IdleTimeout, QuicTransportConfig},
};

pub use iroh::endpoint::PathId;
use rc_proto::proto::ALPN;
use crate::select::same_relay;

/// A file connection sends its device proof before any operation. A direct
/// connection with the device's own key sends an empty proof.
pub async fn send_file_identity(conn: &Connection, proof: &str) -> anyhow::Result<()> {
    anyhow::ensure!(proof.len() <= 1024, "file identity proof too long");
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut stream = conn.open_uni().await?;
        stream.write_all(proof.as_bytes()).await?;
        stream.finish()?;
        Ok::<_, anyhow::Error>(())
    }).await?
}

pub async fn read_file_identity(conn: &Connection) -> anyhow::Result<String> {
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut stream = conn.accept_uni().await?;
        Ok::<_, anyhow::Error>(String::from_utf8(stream.read_to_end(1024).await?)?)
    }).await?
}

/// The free public relays run by n0 (iroh's defaults), by the number a
/// connection code carries. They only help two devices meet and find a
/// direct way; video and input never go through them (see the Windows `host`).
pub const PUBLIC_RELAYS: [&str; 4] = [
    "https://use1-1.relay.n0.iroh.link./",
    "https://usw1-1.relay.n0.iroh.link./",
    "https://euc1-1.relay.n0.iroh.link./",
    "https://aps1-1.relay.n0.iroh.link./",
];

pub fn public_relays() -> Vec<RelayUrl> {
    PUBLIC_RELAYS.iter().map(|u| u.parse().expect("valid relay URL")).collect()
}

/// DNS names checked by the network doctors. Literal IPs and localhost need no lookup;
/// probe each other name once, on its first configured port, up to the six-name budget.
pub fn doctor_dns_targets(urls: &[RelayUrl]) -> impl Iterator<Item = (&str, u16)> {
    let mut seen = std::collections::HashSet::new();
    urls.iter().filter_map(move |url| {
        let host = url.domain()?.trim_end_matches('.');
        if host.eq_ignore_ascii_case("localhost")
            // Non-special URL schemes can report an IPv4 literal as a domain.
            || host.parse::<IpAddr>().is_ok()
            || !seen.insert(host.to_ascii_lowercase())
        {
            return None;
        }
        Some((host, url.port().unwrap_or(443)))
    }).take(6)
}

/// The number of a public relay, if `url` is one.
pub fn public_index(url: &RelayUrl) -> Option<u8> {
    let host = url.host_str()?.trim_end_matches('.');
    PUBLIC_RELAYS.iter().position(|p| p.contains(&format!("//{host}."))).map(|i| i as u8)
}

pub fn public_relay(n: u8) -> Option<RelayUrl> {
    PUBLIC_RELAYS.get(n as usize).map(|u| u.parse().expect("valid relay URL"))
}

pub fn has_self_hosted_relay(own: &[RelayUrl], extra: &[RelayUrl]) -> bool {
    !own.is_empty() || extra.iter().any(|u| public_index(u).is_none())
}

/// For relay-only connections, prefer the configured primary when it is listed.
pub fn self_hosted_relays(own: &[RelayUrl], extra: &[RelayUrl]) -> Vec<RelayUrl> {
    let mut out = Vec::new();
    for u in own.iter().chain(extra) {
        if public_index(u).is_none() && !out.contains(u) {
            out.push(u.clone());
        }
    }
    let primary = crate::select::primary();
    let only: Vec<_> = out.iter().filter(|u| primary.iter().any(|p| same_relay(p, u))).cloned().collect();
    if only.is_empty() { out } else { only }
}

/// A peer whose home is a self-hosted relay is looked for at the public
/// relays too only every this many failed tries.
pub const PUBLIC_EVERY_SELF_HOSTED: u32 = 4;

/// Whether try number `round` (0: the first) of a peer at `home` goes to
/// the public relays too: always when its home is unknown, every other try
/// when its home is a public relay, every `PUBLIC_EVERY_SELF_HOSTED` when it
/// is at a self-hosted relay (it falls back to the public ones only when
/// that relay is gone).
pub fn public_round(home: &[RelayUrl], round: u32) -> bool {
    if home.is_empty() {
        true
    } else if home.iter().any(|h| public_index(h).is_none()) {
        round % PUBLIC_EVERY_SELF_HOSTED == PUBLIC_EVERY_SELF_HOSTED - 1
    } else {
        round % 2 == 1
    }
}

/// Outgoing datagram queue. Large enough for a key frame many times the size
/// of a normal frame; the frame budget keeps it short the rest of the time.
pub const SEND_BUFFER: usize = 4 * 1024 * 1024;

/// A peer that sends nothing for this long is gone: a host killed or cut
/// off sends no close, and quinn's default of 30 s left the viewer showing a
/// frozen picture that long. It also bounds the handshake, and a relay can
/// stall for 2 s or more, so 10 s; the viewer notices a silent host sooner
/// (`view::HOST_SILENT`). Both ends use the shorter of their two values.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
const KEEP_ALIVE: Duration = Duration::from_secs(1);

/// The lobby endpoint (lobby links, keepers, and on Windows the host side of
/// sessions) pings far less: a lobby link pinging every second kept phones
/// awake all day. iroh still pings every path each 5 s on its own
/// (`HEARTBEAT_INTERVAL`), which keeps NAT bindings and relay paths alive, so
/// this mostly stops the extra connection-level pings. A device that vanishes
/// drops off the list after `MEET_IDLE_TIMEOUT`. Sessions and terminals are
/// dialed from their own endpoints with `transport_config()`, and QUIC uses the
/// shorter idle timeout of the two ends, so they keep 10 s and the dialer's 1 s pings.
pub const MEET_IDLE_TIMEOUT: Duration = Duration::from_secs(30);
const MEET_KEEP_ALIVE: Duration = Duration::from_secs(12);

/// BBR (phase 0: far less queueing than Cubic on WiFi) kept from collapsing
/// on a still screen (see `cc`), and a datagram queue that never drops a key frame.
/// Desktop sessions (and only they: an idle lobby link would ping all day) also
/// get fast direct-path failover, so a dead direct path hands over to the
/// relay in about 2 s (see `vendor/iroh/PATCHES.md`).
pub fn transport_config() -> QuicTransportConfig {
    transport(IDLE_TIMEOUT, KEEP_ALIVE, crate::cc::Floor::new())
}

/// For the lobby endpoint, see [`MEET_IDLE_TIMEOUT`].
pub fn meet_transport_config() -> QuicTransportConfig {
    meet_transport_config_with_floor(crate::cc::Floor::new())
}

/// For the lobby endpoint, sharing an explicit per-endpoint congestion floor handle.
pub fn meet_transport_config_with_floor(floor: crate::cc::Floor) -> QuicTransportConfig {
    transport(MEET_IDLE_TIMEOUT, MEET_KEEP_ALIVE, floor)
}

fn transport(idle: Duration, keep_alive: Duration, floor: crate::cc::Floor) -> QuicTransportConfig {
    iroh::endpoint::set_fast_failover_alpns([ALPN.to_vec()]);
    QuicTransportConfig::builder()
        .initial_rtt(Duration::from_millis(150))
        .congestion_controller_factory(crate::cc::factory_with_floor(floor))
        .datagram_send_buffer_size(SEND_BUFFER)
        .max_idle_timeout(Some(IdleTimeout::try_from(idle).expect("a few seconds fit")))
        .keep_alive_interval(keep_alive)
        .build()
}

/// Wait briefly for a relay connection when dialing without any direct IP addresses,
/// so QUIC's initial RTT timer does not absorb the relay TLS/auth setup latency.
pub async fn wait_relay_if_needed(ep: &Endpoint, has_direct: bool, has_relay: bool) {
    if !has_direct && has_relay {
        let _ = tokio::time::timeout(Duration::from_millis(1200), ep.online()).await;
    }
}

/// Whether a QUIC connection error came from an active peer/transport rejection
/// during handshake (e.g. a third-party Hysteria2 / HTTP/3 server at a stale IP
/// replying `CRYPTO_ERROR(120)` / `no_application_protocol`, wrong certificate,
/// version mismatch, or stateless reset) rather than a timeout or local close.
pub fn is_connection_handshake_abort(err: &ConnectionError) -> bool {
    matches!(
        err,
        ConnectionError::ConnectionClosed(_)
            | ConnectionError::TransportError(_)
            | ConnectionError::VersionMismatch
            | ConnectionError::Reset
    )
}

/// Whether an iroh [`ConnectingError`] indicates an active handshake abort.
pub fn is_connecting_handshake_abort(err: &ConnectingError) -> bool {
    match err {
        ConnectingError::ConnectionError { source, .. } => is_connection_handshake_abort(source),
        ConnectingError::HandshakeFailure { .. } => true,
        _ => false,
    }
}

/// Whether an iroh [`ConnectError`] indicates an active handshake abort that
/// could have been caused by a stale direct IP hitting another QUIC server.
pub fn is_handshake_abort(err: &ConnectError) -> bool {
    match err {
        ConnectError::Connecting { source, .. } => is_connecting_handshake_abort(source),
        ConnectError::Connection { source, .. } => is_connection_handshake_abort(source),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AddrBucket {
    LanV4,
    OverlayV4,
    WanV4,
    V6,
}

fn addr_bucket(addr: SocketAddr) -> AddrBucket {
    match addr.ip() {
        IpAddr::V4(v4) if v4.is_private() || v4.is_link_local() => AddrBucket::LanV4,
        IpAddr::V4(v4) if matches!(v4.octets(), [100, 64..=127, _, _]) => AddrBucket::OverlayV4,
        IpAddr::V4(_) => AddrBucket::WanV4,
        IpAddr::V6(_) => AddrBucket::V6,
    }
}

/// Records `addr` as the latest direct address for a peer, keeping at most one
/// address per bucket (LAN IPv4, CGNAT/overlay IPv4, WAN IPv4, IPv6; max 4
/// entries, newest first). Replacing older entries in the same bucket avoids
/// accumulating stale NAT or proxy ports across network switches while keeping
/// Tailscale/EasyTier `100.64.0.0/10` routes intact across WAN switches.
/// Returns `true` if `addrs` changed.
pub fn remember_direct_addr(addrs: &mut Vec<SocketAddr>, addr: SocketAddr) -> bool {
    let b = addr_bucket(addr);
    if addrs.first() == Some(&addr) && addrs.iter().skip(1).all(|a| addr_bucket(*a) != b) && addrs.len() <= 4 {
        return false;
    }
    addrs.retain(|a| addr_bucket(*a) != b);
    addrs.insert(0, addr);
    addrs.truncate(4);
    true
}

/// Whether `addrs` contains a direct local/overlay address that can respond
/// immediately without waiting for relay TLS/auth setup or QAD.
fn has_fast_local_addr(addrs: &[SocketAddr]) -> bool {
    addrs.iter().any(|a| match a.ip() {
        IpAddr::V4(v4) => {
            v4.is_private() || v4.is_loopback() || matches!(v4.octets(), [100, 64..=127, _, _])
        }
        IpAddr::V6(v6) => v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00,
    })
}

/// Whether `err` represents a QUIC handshake timeout rather than an active peer refusal.
pub fn is_connect_timeout(err: &ConnectError) -> bool {
    matches!(
        err,
        ConnectError::Connection {
            source: ConnectionError::TimedOut,
            ..
        } | ConnectError::Connecting {
            source: ConnectingError::ConnectionError {
                source: ConnectionError::TimedOut,
                ..
            },
            ..
        }
    )
}

/// Merges a verified live direct address and/or fresh LAN discovery address ahead
/// of `existing` candidate addresses while preserving distinct address buckets
/// (LAN IPv4, CGNAT/overlay IPv4, WAN IPv4, IPv6).
///
/// Replacing only matching buckets avoids appending stale NAT ports while ensuring
/// a new session endpoint (on a fresh UDP port that may not match a restricted WAN
/// NAT pinhole) still retains Overlay/IPv6/LAN fallback candidates.
pub fn merge_live_addrs(
    live: Option<SocketAddr>,
    lan: Option<SocketAddr>,
    existing: &[SocketAddr],
) -> Vec<SocketAddr> {
    let mut out = Vec::with_capacity(4);
    let mut buckets: Vec<AddrBucket> = Vec::with_capacity(4);
    let mut push_primary = |addr: SocketAddr| {
        if !out.contains(&addr) {
            out.push(addr);
            let b = addr_bucket(addr);
            if !buckets.contains(&b) {
                buckets.push(b);
            }
        }
    };
    if let Some(a) = live {
        push_primary(a);
    }
    if let Some(a) = lan {
        push_primary(a);
    }
    for &a in existing {
        let b = addr_bucket(a);
        if !buckets.contains(&b) && !out.contains(&a) {
            buckets.push(b);
            out.push(a);
        }
    }
    out
}

/// Result of [`connect_with_fallback`].
pub enum DialResult {
    Connected(Connection),
    Failed(ConnectError),
    TimedOut,
}

/// Outcome of [`connect_with_fallback`].
pub struct DialOutcome {
    pub result: DialResult,
    /// True when the initial attempt carrying direct IP candidates failed with an
    /// active handshake abort (e.g. `CRYPTO_ERROR 120` from an unrelated QUIC
    /// server at a stale IP) while the fallback attempt without those cached IPs
    /// did not — proving the cached direct addresses are stale/poisoned.
    pub poisoned_addrs: bool,
}

async fn dial_once(
    ep: &Endpoint,
    id: EndpointId,
    addrs: &[SocketAddr],
    relays: &[RelayUrl],
    alpn: &[u8],
    opts: Option<ConnectOptions>,
) -> Result<Connection, ConnectError> {
    // Only skip the brief relay warm-up wait when we have a fast local/overlay
    // candidate. A WAN-only NAT address on a cold session endpoint often needs
    // the relay + QAD to hole-punch across a fresh ephemeral UDP port.
    wait_relay_if_needed(ep, has_fast_local_addr(addrs), !relays.is_empty()).await;
    let mut transport: Vec<TransportAddr> = addrs.iter().copied().map(TransportAddr::Ip).collect();
    transport.extend(relays.iter().cloned().map(TransportAddr::Relay));
    let target = EndpointAddr::from_parts(id, transport);
    match opts {
        None => ep.connect(target, alpn).await,
        Some(opts) => {
            let connecting = ep.connect_with_opts(target, alpn, opts).await?;
            Ok(connecting.await?)
        }
    }
}

/// Dials `id` with `addrs` + `relays` under a shared `limit` deadline.
///
/// If `addrs` is non-empty and the initial QUIC handshake is actively aborted
/// (for instance, a third-party Hysteria2 / HTTP/3 server at a stale cached IP
/// replying `CRYPTO_ERROR(120)` before the real peer over relay completes TLS),
/// clears inactive cached IP paths for `id` on `ep` and immediately retries
/// using `fallback_addrs` + `relays` (typically relay-only, or fresh LAN when
/// no relays are configured).
///
/// If the initial attempt times out with cached IPs, inactive IP paths in the
/// endpoint's `RemoteStateActor` are also cleared in memory (without setting
/// `poisoned_addrs`, so an offline/asleep peer never wipes valid saved routes),
/// and if enough budget remains before `deadline` it falls back once without
/// the stale IPs.
#[allow(clippy::too_many_arguments)]
pub async fn connect_with_fallback(
    ep: &Endpoint,
    id: EndpointId,
    addrs: &[SocketAddr],
    relays: &[RelayUrl],
    fallback_addrs: &[SocketAddr],
    alpn: &[u8],
    limit: Duration,
    mut make_opts: impl FnMut() -> Option<ConnectOptions>,
) -> DialOutcome {
    let deadline = tokio::time::Instant::now() + limit;
    let first = match tokio::time::timeout_at(deadline, dial_once(ep, id, addrs, relays, alpn, make_opts())).await {
        Ok(Ok(conn)) => {
            return DialOutcome { result: DialResult::Connected(conn), poisoned_addrs: false };
        }
        Ok(Err(err)) => err,
        Err(_) => {
            if !addrs.is_empty() {
                ep.clear_ip_addrs(id).await;
            }
            return DialOutcome { result: DialResult::TimedOut, poisoned_addrs: false };
        }
    };
    let has_alt_route = !relays.is_empty() || (!fallback_addrs.is_empty() && fallback_addrs != addrs);
    if !addrs.is_empty() && is_connect_timeout(&first) {
        ep.clear_ip_addrs(id).await;
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if has_alt_route && remaining >= Duration::from_secs(2) {
            return match tokio::time::timeout_at(deadline, dial_once(ep, id, fallback_addrs, relays, alpn, make_opts())).await {
                Ok(Ok(conn)) => DialOutcome { result: DialResult::Connected(conn), poisoned_addrs: false },
                Ok(Err(err)) => DialOutcome { result: DialResult::Failed(err), poisoned_addrs: false },
                Err(_) => DialOutcome { result: DialResult::TimedOut, poisoned_addrs: false },
            };
        }
        return DialOutcome { result: DialResult::Failed(first), poisoned_addrs: false };
    }
    let can_fallback = !addrs.is_empty() && is_handshake_abort(&first) && has_alt_route;
    if !can_fallback {
        return DialOutcome { result: DialResult::Failed(first), poisoned_addrs: false };
    }
    ep.clear_ip_addrs(id).await;
    match tokio::time::timeout_at(deadline, dial_once(ep, id, fallback_addrs, relays, alpn, make_opts())).await {
        Ok(Ok(conn)) => DialOutcome { result: DialResult::Connected(conn), poisoned_addrs: true },
        Ok(Err(err)) => {
            let poisoned_addrs = !is_handshake_abort(&err);
            DialOutcome { result: DialResult::Failed(err), poisoned_addrs }
        }
        Err(_) => DialOutcome { result: DialResult::TimedOut, poisoned_addrs: true },
    }
}

/// Fast-drop, single-spike-resistant RTT filter (ms) for the lobby and session stats.
#[derive(Clone, Debug, Default)]
pub struct FastRtt {
    value: Option<f64>,
    prev_high: Option<f64>,
}

impl FastRtt {
    pub fn push(&mut self, sample_ms: f64) -> f64 {
        if !sample_ms.is_finite() || sample_ms <= 0.0 {
            return self.value.unwrap_or(0.0);
        }
        let next = match self.value {
            None => {
                self.prev_high = None;
                sample_ms
            }
            Some(cur) if sample_ms <= cur => {
                self.prev_high = None;
                // Snap/drop quickly toward lower real latency: 2 samples cover >90% of a spike.
                let w = if sample_ms < cur * 0.5 { 0.8 } else { 0.65 };
                w * sample_ms + (1.0 - w) * cur
            }
            // Ignore isolated single-packet spikes; only climb if elevated across consecutive samples.
            Some(cur) => match self.prev_high {
                None => {
                    self.prev_high = Some(sample_ms);
                    cur
                }
                Some(prev) => {
                    let sustained = sample_ms.min(prev);
                    self.prev_high = Some(sample_ms);
                    0.25 * sustained + 0.75 * cur
                }
            },
        };
        self.value = Some(next);
        next
    }

    pub fn get_i32(&self) -> Option<i32> {
        self.value.map(|v| v.round() as i32)
    }

    pub fn reset(&mut self) {
        self.value = None;
        self.prev_high = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    None,
    Direct,
    /// Through a self-hosted relay.
    Relay,
    /// Through a public relay: fine for meeting, not for video.
    Public,
}

impl PathKind {
    pub fn code(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Direct => 1,
            Self::Relay => 2,
            Self::Public => 3,
        }
    }

    pub fn from_code(c: u8) -> Self {
        match c {
            1 => Self::Direct,
            2 => Self::Relay,
            3 => Self::Public,
            _ => Self::None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Direct => "direct",
            Self::Relay => "relay",
            Self::Public => "public",
        }
    }
}

pub fn path_kind(addr: &TransportAddr) -> PathKind {
    match addr {
        TransportAddr::Relay(u) if public_index(u).is_some() => PathKind::Public,
        TransportAddr::Relay(_) => PathKind::Relay,
        _ => PathKind::Direct,
    }
}

pub fn selected_path(conn: &Connection) -> (PathKind, f64) {
    selected_path_sample(conn).map_or((PathKind::None, 0.0), |(_, kind, rtt)| (kind, rtt))
}

/// ID, kind and RTT from the same selected path. IDs are scoped to the connection.
pub fn selected_path_sample(conn: &Connection) -> Option<(PathId, PathKind, f64)> {
    conn.paths().iter().find(|p| p.is_selected()).map(|p| {
        (p.id(), path_kind(p.remote_addr()), p.rtt().as_secs_f64() * 1000.0)
    })
}

/// Whether the connection has a direct path open, selected or not.
pub fn has_direct_path(conn: &Connection) -> bool {
    conn.paths().iter().any(|p| matches!(p.remote_addr(), TransportAddr::Ip(_)))
}

/// Whether the connection has a path open through one of `relay`'s addresses.
pub fn through_relay(conn: &Connection, relay: &[RelayUrl]) -> bool {
    conn.paths().iter().any(|p| matches!(p.remote_addr(), TransportAddr::Relay(u) if relay.iter().any(|r| same_relay(r, u))))
}

/// The direct address the peer is talking from, if it talks directly.
pub fn direct_addr(conn: &Connection) -> Option<SocketAddr> {
    conn.paths().iter().find_map(|p| match p.remote_addr() {
        TransportAddr::Ip(sa) if p.is_selected() => Some(*sa),
        _ => None,
    })
}

/// Whether `ip` is a global unicast IPv6 address (2000::/3). ULA (`fc00::/7`),
/// link-local and the like are not.
pub fn is_public_v6(ip: &Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xe000) == 0x2000
}

/// The address IPv6 traffic to the internet would leave from, when that is
/// not a public one: the default IPv6 route goes through a gateway that is
/// not the one handing out the public prefix (a side router, often a
/// transparent proxy, or a VPN/TUN app handing out ULA). Packets from outside
/// still arrive at the public address, but the answers take the detour and
/// never come back as such. A device dialing such an address sends its
/// handshake on every path it knows, this device answers on the one that
/// arrived first (that one), and the handshake never completes, not even
/// through a relay; the dialing endpoint keeps the address and fails the same
/// way until it restarts. So such a device takes no part in IPv6. Checked
/// again when the network changes: a laptop started at home behind such a
/// router has IPv6 of its own on mobile data.
pub fn ipv6_detour() -> Option<Ipv6Addr> {
    // Check two distinct global IPv6 destinations (international + domestic) so a
    // split-tunnel proxy that only routes Google's prefix through a TUN interface
    // does not falsely disable native public IPv6 direct connections.
    const PROBES: [&str; 2] = ["[2001:4860:4860::8888]:53", "[2400:3200::1]:53"];
    let mut detour = None;
    for target in PROBES {
        let Ok(s) = std::net::UdpSocket::bind("[::]:0") else { return None };
        if s.connect(target).is_err() {
            continue;
        }
        match s.local_addr().ok() {
            Some(SocketAddr::V6(a)) if is_public_v6(a.ip()) => return None,
            Some(SocketAddr::V6(a)) => {
                detour.get_or_insert(*a.ip());
            }
            _ => continue,
        }
    }
    detour
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_relays_rarely_for_a_self_hosted_home() {
        let own: Vec<RelayUrl> = vec!["https://relay.example.com:7843/".parse().unwrap()];
        let public = vec![public_relays()[0].clone()];
        let rounds = |home: &[RelayUrl]| (0..8).filter(|&r| public_round(home, r)).collect::<Vec<u32>>();
        assert_eq!(rounds(&[]), (0..8).collect::<Vec<u32>>(), "home unknown: always");
        assert_eq!(rounds(&public), [1, 3, 5, 7], "public home: every other try");
        assert_eq!(rounds(&own), [3, 7], "self-hosted home: every 4th try");
    }

    #[test]
    fn doctor_dns_targets_budget_counts_names_not_ip_literals() {
        let urls: Vec<RelayUrl> = [
            "https://[2001:db8::1]/", "https://[2001:db8::2]/", "https://[2001:db8::3]/",
            "https://[2001:db8::4]/", "https://[2001:db8::5]/", "https://[2001:db8::6]/",
            "https://192.0.2.10/", "foo://192.0.2.10/", "https://LOCALHOST./",
            "https://One.example.:8443/",
            "https://one.example:9999/", "https://two.example/", "https://three.example/",
            "https://four.example/", "https://five.example/", "https://six.example/",
            "https://seven.example/",
        ].into_iter().map(|url| url.parse().unwrap()).collect();
        assert_eq!(doctor_dns_targets(&urls).collect::<Vec<_>>(), [
            ("one.example", 8443), ("two.example", 443), ("three.example", 443),
            ("four.example", 443), ("five.example", 443), ("six.example", 443),
        ]);
    }

    #[test]
    fn public_index_ignores_the_trailing_dot() {
        let u = |s: &str| s.parse::<RelayUrl>().unwrap();
        assert_eq!(public_index(&u("https://euc1-1.relay.n0.iroh.link./")), Some(2));
        assert_eq!(public_index(&u("https://euc1-1.relay.n0.iroh.link/")), Some(2));
        assert_eq!(public_index(&u("https://relay.example.com/")), None);
        assert_eq!(public_relay(3).as_ref().and_then(public_index), Some(3));
    }

    #[test]
    fn same_relay_ignores_spelling() {
        let u = |s: &str| s.parse::<RelayUrl>().unwrap();
        assert!(same_relay(&u("https://relay.example.com/"), &u("https://relay.example.com./")));
        assert!(same_relay(&u("https://Relay.Example.com/"), &u("https://relay.example.com/")));
        assert!(same_relay(&u("https://relay.example.com:443/"), &u("https://relay.example.com/")));
        assert!(!same_relay(&u("https://relay.example.com:8443/"), &u("https://relay.example.com/")));
        assert!(!same_relay(&u("https://a.example.com/"), &u("https://b.example.com/")));
    }

    #[test]
    fn public_v6_is_global_unicast_only() {
        let v6 = |s: &str| s.parse::<Ipv6Addr>().unwrap();
        assert!(is_public_v6(&v6("2001:4860:4860::8888")));
        assert!(is_public_v6(&v6("240e:3b4:1234::1")));
        assert!(is_public_v6(&v6("3fff::1")));
        assert!(!is_public_v6(&v6("fd00::1")), "ULA from a VPN/TUN or side router");
        assert!(!is_public_v6(&v6("fc00::1")));
        assert!(!is_public_v6(&v6("fe80::1")));
        assert!(!is_public_v6(&v6("::1")));
        assert!(!is_public_v6(&v6("::")));
        assert!(!is_public_v6(&v6("64:ff9b::1")));
    }

    #[test]
    fn fast_rtt_drops_quickly_and_rejects_single_spike() {
        let mut r = FastRtt::default();
        // Handshake spike at 2000 ms, then real 160 ms samples:
        assert!((r.push(2000.0) - 2000.0).abs() < 1e-6);
        let after_one = r.push(160.0);
        assert!(after_one < 550.0, "expected fast drop after 1st sample, got {after_one}");
        let after_two = r.push(160.0);
        assert!(after_two < 250.0, "expected <250ms after 2nd sample, got {after_two}");

        // Settle near 160 ms
        let steady = r.push(160.0);
        assert!(steady < 190.0);

        // Single cellular glitch to 1800 ms must NOT jump the displayed RTT.
        let on_glitch = r.push(1800.0);
        assert!((on_glitch - steady).abs() < 1e-6, "single spike altered rtt: {on_glitch}");

        // Next sample back at 160 ms keeps it smooth.
        let recovered = r.push(160.0);
        assert!(recovered <= steady);
        assert_eq!(r.get_i32(), Some(recovered.round() as i32));
    }

    #[test]
    fn transport_configs_build_with_explicit_and_default_floors() {
        let _ = transport_config();
        let _ = meet_transport_config();
        let floor = crate::cc::Floor::new();
        floor.set(12e6, 20);
        let _ = meet_transport_config_with_floor(floor.clone());
        floor.clear();
    }

    #[test]
    fn remember_direct_addr_keeps_one_per_bucket_and_replaces_stale_ports() {
        let lan1: SocketAddr = "192.168.1.10:50001".parse().unwrap();
        let lan2: SocketAddr = "192.168.1.10:50002".parse().unwrap();
        let proxy1: SocketAddr = "203.0.113.5:36968".parse().unwrap();
        let proxy2: SocketAddr = "203.0.113.5:52004".parse().unwrap();
        let home_v4: SocketAddr = "198.51.100.7:41000".parse().unwrap();
        let v6_1: SocketAddr = "[2001:db8::1]:63529".parse().unwrap();
        let v6_2: SocketAddr = "[2001:db8::2]:63530".parse().unwrap();

        // Legacy list containing two stale WAN proxy ports alongside IPv6.
        let mut addrs = vec![v6_1, proxy1, proxy2];
        // A new real WAN IPv4 immediately evicts BOTH stale proxy ports.
        assert!(remember_direct_addr(&mut addrs, home_v4));
        assert_eq!(addrs, vec![home_v4, v6_1]);
        // Repeating the same newest entry is a no-op (no unnecessary disk writes).
        assert!(!remember_direct_addr(&mut addrs, home_v4));

        // LAN IPv4 gets its own slot without evicting WAN IPv4 or IPv6.
        assert!(remember_direct_addr(&mut addrs, lan1));
        assert_eq!(addrs, vec![lan1, home_v4, v6_1]);

        // New LAN port replaces old LAN port; new IPv6 replaces old IPv6;
        // CGNAT/overlay IPv4 (100.64.0.0/10) gets its own bucket without evicting WAN.
        assert!(remember_direct_addr(&mut addrs, lan2));
        assert_eq!(addrs, vec![lan2, home_v4, v6_1]);
        assert!(remember_direct_addr(&mut addrs, v6_2));
        assert_eq!(addrs, vec![v6_2, lan2, home_v4]);
        let ts: SocketAddr = "100.64.0.7:51000".parse().unwrap();
        assert!(remember_direct_addr(&mut addrs, ts));
        assert_eq!(addrs, vec![ts, v6_2, lan2, home_v4]);
        // Subsequent WAN IPv4 update must not evict the Tailscale/overlay entry.
        assert!(remember_direct_addr(&mut addrs, proxy1));
        assert_eq!(addrs, vec![proxy1, ts, v6_2, lan2]);
    }

    #[test]
    fn handshake_abort_classifies_peer_rejections_not_timeouts() {
        assert!(is_connection_handshake_abort(&ConnectionError::VersionMismatch));
        assert!(is_connection_handshake_abort(&ConnectionError::Reset));
        assert!(is_connection_handshake_abort(&ConnectionError::TransportError(
            noq_proto::TransportError::new(noq_proto::TransportErrorCode::crypto(120), "no_application_protocol".into())
        )));
        assert!(!is_connection_handshake_abort(&ConnectionError::TimedOut));
        assert!(!is_connection_handshake_abort(&ConnectionError::LocallyClosed));
    }

    #[test]
    fn merge_live_addrs_preserves_distinct_buckets_and_prioritizes_live() {
        let wan_old: SocketAddr = "203.0.113.5:36968".parse().unwrap();
        let wan_live: SocketAddr = "203.0.113.5:51234".parse().unwrap();
        let lan_old: SocketAddr = "192.168.1.10:40000".parse().unwrap();
        let lan_fresh: SocketAddr = "192.168.1.10:51234".parse().unwrap();
        let overlay: SocketAddr = "100.64.0.7:51234".parse().unwrap();
        let v6: SocketAddr = "[240e:3b4::1]:51234".parse().unwrap();

        let existing = vec![wan_old, lan_old, overlay, v6];

        // Live WAN replaces only the WAN bucket, keeping LAN, Overlay, and IPv6 intact.
        let merged = merge_live_addrs(Some(wan_live), None, &existing);
        assert_eq!(merged, vec![wan_live, lan_old, overlay, v6]);

        // Live WAN + fresh LAN replace both WAN and LAN buckets while keeping Overlay and IPv6.
        let merged_with_lan = merge_live_addrs(Some(wan_live), Some(lan_fresh), &existing);
        assert_eq!(merged_with_lan, vec![wan_live, lan_fresh, overlay, v6]);

        // Fast local classification distinguishes LAN/Overlay/ULA from WAN NAT addresses.
        assert!(has_fast_local_addr(&[lan_fresh]));
        assert!(has_fast_local_addr(&[overlay]));
        assert!(has_fast_local_addr(&["[fd7a:115c::1]:51234".parse().unwrap()]));
        assert!(!has_fast_local_addr(&[wan_live, v6]));
    }
}
