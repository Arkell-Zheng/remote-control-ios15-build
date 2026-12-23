//! Real-QUIC loopback hell-tier stress & regression matrix covering:
//! - NET-1: Bidirectional 5G Gilbert-Elliott fading + RLC-AM HoL bursts + reverse ACK compression & reordering
//! - NET-2: Cascaded 48 KiB relay policer + 800 ms deep bufferbloat FIFO + periodic virtual cross-traffic
//! - NET-3: High-BDP intercontinental / satellite path (>250 ms RTT, 320 -> 420 -> 280 ms)
//! - NET-4: Long blackouts (1.8 s + 3.2 s Persistent Congestion) + permanent baseline RTT shift (+75 ms)
//! - Legacy Scenarios A/B/C/D preserved for direct baseline comparison.
//!
//! Run hell-tier net suite (single golden seed 2026):
//!   `cargo test -p rc-net --test stress_matrix net -- --ignored --nocapture`
//! Run 3-seed worst-case gate:
//!   `RC_STRESS_SEEDS=3 cargo test -p rc-net --test stress_matrix net -- --ignored --nocapture`

use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{Connection, IdleTimeout, PathId, QuicTransportConfig, RelayMode, presets},
};
use noq_proto::congestion::{Bbr3Config, ControllerFactory};
use rc_proto::proto::ALPN;
use rc_stream::fec::{Assembler, FrameEncoder, ShardLayout};
use tokio::{
    net::UdpSocket,
    time::{sleep, sleep_until, timeout},
};

const MAX_DATAGRAM: usize = 1100;

#[cfg(windows)]
struct HighResTimer;

#[cfg(windows)]
impl HighResTimer {
    fn acquire() -> Self {
        unsafe {
            windows_sys::Win32::Media::timeBeginPeriod(1);
        }
        Self
    }
}

#[cfg(windows)]
impl Drop for HighResTimer {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::Media::timeEndPeriod(1);
        }
    }
}

fn active_seeds() -> Vec<u64> {
    match std::env::var("RC_STRESS_SEEDS").ok().and_then(|v| v.parse::<usize>().ok()) {
        Some(n) if n >= 3 => vec![101, 2026, 9973],
        _ => vec![2026],
    }
}

#[derive(Default)]
struct LinkTelemetry {
    pkts_in: AtomicU64,
    policer_drops: AtomicU64,
    fifo_drops: AtomicU64,
    ge_drops: AtomicU64,
    reordered_pkts: AtomicU64,
    hol_bursts: AtomicU64,
    max_queue_ms: AtomicU64,
}

impl LinkTelemetry {
    fn record_max_queue_ms(&self, q_ms: u64) {
        let mut cur = self.max_queue_ms.load(Ordering::Relaxed);
        while q_ms > cur {
            match self.max_queue_ms.compare_exchange_weak(cur, q_ms, Ordering::Relaxed, Ordering::Relaxed) {
                Ok(_) => break,
                Err(v) => cur = v,
            }
        }
    }

    fn summary(&self) -> String {
        format!(
            "in={} policer_drop={} fifo_drop={} ge_drop={} reord={} hol={} max_q={}ms",
            self.pkts_in.load(Ordering::Relaxed),
            self.policer_drops.load(Ordering::Relaxed),
            self.fifo_drops.load(Ordering::Relaxed),
            self.ge_drops.load(Ordering::Relaxed),
            self.reordered_pkts.load(Ordering::Relaxed),
            self.hol_bursts.load(Ordering::Relaxed),
            self.max_queue_ms.load(Ordering::Relaxed),
        )
    }
}

struct DirControl {
    blackout: AtomicBool,
    // Stage 1: optional token-bucket policer (0 = disabled).
    policer_rate_bps: AtomicU64,
    policer_bucket_bytes: AtomicUsize,
    // Stage 2: configurable bottleneck FIFO (0 = disabled).
    fifo_rate_bps: AtomicU64,
    fifo_depth_ms: AtomicU64,
    // Virtual cross-traffic sharing Stage-2 FIFO.
    cross_period_ms: AtomicU64,
    cross_active_ms: AtomicU64,
    cross_rate_bps: AtomicU64,
    // Stage 3: Gilbert-Elliott 2-state Markov fading (10 ms ticks, applies to ALL packets incl. ACKs).
    ge_enabled: AtomicBool,
    ge_good_loss_pm: AtomicU64,
    ge_bad_loss_pm: AtomicU64,
    ge_p_gb_pm: AtomicU64,
    ge_p_bg_pm: AtomicU64,
    // Fallback simple random/burst loss when !ge_enabled.
    loss_permille: AtomicU64,
    burst_len: AtomicUsize,
    // Stage 4/5: propagation delay, jitter, idle-gap DRX spikes, HoL/ACK-compression, explicit reordering.
    one_way_delay_ms: AtomicU64,
    jitter_ms: AtomicU64,
    drx_idle_threshold_ms: AtomicU64,
    drx_spike_ms: AtomicU64,
    drx_spike_permille: AtomicU64,
    hol_period_ms: AtomicU64,
    hol_stall_ms: AtomicU64,
    reorder_permille: AtomicU64,
    reorder_min_ms: AtomicU64,
    reorder_max_ms: AtomicU64,
    telemetry: LinkTelemetry,
}

impl DirControl {
    fn new(one_way_delay_ms: u64) -> Arc<Self> {
        Arc::new(Self {
            blackout: AtomicBool::new(false),
            policer_rate_bps: AtomicU64::new(0),
            policer_bucket_bytes: AtomicUsize::new(0),
            fifo_rate_bps: AtomicU64::new(0),
            fifo_depth_ms: AtomicU64::new(100),
            cross_period_ms: AtomicU64::new(0),
            cross_active_ms: AtomicU64::new(0),
            cross_rate_bps: AtomicU64::new(0),
            ge_enabled: AtomicBool::new(false),
            ge_good_loss_pm: AtomicU64::new(0),
            ge_bad_loss_pm: AtomicU64::new(0),
            ge_p_gb_pm: AtomicU64::new(0),
            ge_p_bg_pm: AtomicU64::new(0),
            loss_permille: AtomicU64::new(0),
            burst_len: AtomicUsize::new(1),
            one_way_delay_ms: AtomicU64::new(one_way_delay_ms),
            jitter_ms: AtomicU64::new(0),
            drx_idle_threshold_ms: AtomicU64::new(0),
            drx_spike_ms: AtomicU64::new(0),
            drx_spike_permille: AtomicU64::new(0),
            hol_period_ms: AtomicU64::new(0),
            hol_stall_ms: AtomicU64::new(0),
            reorder_permille: AtomicU64::new(0),
            reorder_min_ms: AtomicU64::new(0),
            reorder_max_ms: AtomicU64::new(0),
            telemetry: LinkTelemetry::default(),
        })
    }

    fn set_fifo(&self, rate_bps: u64, depth_ms: u64) {
        self.fifo_rate_bps.store(rate_bps, Ordering::Relaxed);
        self.fifo_depth_ms.store(depth_ms, Ordering::Relaxed);
    }

    fn set_policer(&self, rate_bps: u64, bucket_bytes: usize) {
        self.policer_rate_bps.store(rate_bps, Ordering::Relaxed);
        self.policer_bucket_bytes.store(bucket_bytes, Ordering::Relaxed);
    }

    fn set_ge(&self, good_pm: u64, bad_pm: u64, p_gb_pm: u64, p_bg_pm: u64) {
        self.ge_good_loss_pm.store(good_pm, Ordering::Relaxed);
        self.ge_bad_loss_pm.store(bad_pm, Ordering::Relaxed);
        self.ge_p_gb_pm.store(p_gb_pm, Ordering::Relaxed);
        self.ge_p_bg_pm.store(p_bg_pm, Ordering::Relaxed);
        self.ge_enabled.store(true, Ordering::Relaxed);
    }

    fn set_hol(&self, period_ms: u64, stall_ms: u64) {
        self.hol_period_ms.store(period_ms, Ordering::Relaxed);
        self.hol_stall_ms.store(stall_ms, Ordering::Relaxed);
    }

    fn set_reorder(&self, permille: u64, min_ms: u64, max_ms: u64) {
        self.reorder_permille.store(permille, Ordering::Relaxed);
        self.reorder_min_ms.store(min_ms, Ordering::Relaxed);
        self.reorder_max_ms.store(max_ms, Ordering::Relaxed);
    }

    fn set_cross_traffic(&self, period_ms: u64, active_ms: u64, rate_bps: u64) {
        self.cross_period_ms.store(period_ms, Ordering::Relaxed);
        self.cross_active_ms.store(active_ms, Ordering::Relaxed);
        self.cross_rate_bps.store(rate_bps, Ordering::Relaxed);
    }

    fn set_drx(&self, idle_threshold_ms: u64, spike_ms: u64, permille: u64) {
        self.drx_idle_threshold_ms.store(idle_threshold_ms, Ordering::Relaxed);
        self.drx_spike_ms.store(spike_ms, Ordering::Relaxed);
        self.drx_spike_permille.store(permille, Ordering::Relaxed);
    }
}

struct ChannelProfile {
    fwd: Arc<DirControl>, // host -> viewer
    rev: Arc<DirControl>, // viewer -> host
    blackout_both: AtomicBool,
}

impl ChannelProfile {
    fn new(one_way_delay_ms: u64) -> Arc<Self> {
        Arc::new(Self {
            fwd: DirControl::new(one_way_delay_ms),
            rev: DirControl::new(one_way_delay_ms),
            blackout_both: AtomicBool::new(false),
        })
    }

    fn set_both_delay_ms(&self, ms: u64) {
        self.fwd.one_way_delay_ms.store(ms, Ordering::Relaxed);
        self.rev.one_way_delay_ms.store(ms, Ordering::Relaxed);
    }
}

struct DirState {
    rng: fastrand::Rng,
    tokens: Option<f64>,
    last_token_refill: tokio::time::Instant,
    last_tick: tokio::time::Instant,
    fifo_next_free: tokio::time::Instant,
    ge_bad: bool,
    burst_drop_rem: usize,
    last_pkt_at: tokio::time::Instant,
    last_normal_deliver_at: tokio::time::Instant,
    hol_next_start: Option<tokio::time::Instant>,
    hol_release_at: Option<tokio::time::Instant>,
    hol_burst_seq: u32,
    start_at: tokio::time::Instant,
}

impl DirState {
    fn new(seed: u64, now: tokio::time::Instant) -> Self {
        Self {
            rng: fastrand::Rng::with_seed(seed),
            tokens: None,
            last_token_refill: now,
            last_tick: now,
            fifo_next_free: now,
            ge_bad: false,
            burst_drop_rem: 0,
            last_pkt_at: now,
            last_normal_deliver_at: now,
            hol_next_start: None,
            hol_release_at: None,
            hol_burst_seq: 0,
            start_at: now,
        }
    }

    fn on_tick_10ms(&mut self, cfg: &DirControl, now: tokio::time::Instant) {
        let dt = now.saturating_duration_since(self.last_tick).as_secs_f64().min(0.1);
        self.last_tick = now;

        // Advance Gilbert-Elliott Markov chain.
        if cfg.ge_enabled.load(Ordering::Relaxed) {
            if self.ge_bad {
                if self.rng.u64(0..1000) < cfg.ge_p_bg_pm.load(Ordering::Relaxed) {
                    self.ge_bad = false;
                }
            } else if self.rng.u64(0..1000) < cfg.ge_p_gb_pm.load(Ordering::Relaxed) {
                self.ge_bad = true;
            }
        } else {
            self.ge_bad = false;
        }

        // Inject virtual cross-traffic into Stage-2 FIFO service clock.
        let period = cfg.cross_period_ms.load(Ordering::Relaxed);
        let active = cfg.cross_active_ms.load(Ordering::Relaxed);
        let cross_bps = cfg.cross_rate_bps.load(Ordering::Relaxed);
        let fifo_bps = cfg.fifo_rate_bps.load(Ordering::Relaxed);
        if period > 0 && active > 0 && cross_bps > 0 && fifo_bps > 0 {
            let phase = (now.saturating_duration_since(self.start_at).as_millis() as u64) % period;
            if phase < active {
                // Elapsed tick of cross-traffic consumes (cross_bps / fifo_bps) * dt of bottleneck service time.
                let cross_bytes = (cross_bps as f64) * dt / 8.0;
                let ser = Duration::from_secs_f64((cross_bytes * 8.0) / fifo_bps as f64);
                let depth = Duration::from_millis(cfg.fifo_depth_ms.load(Ordering::Relaxed).max(1));
                let start = self.fifo_next_free.max(now);
                if start.saturating_duration_since(now) < depth {
                    self.fifo_next_free = start + ser;
                }
            }
        }
    }

    fn process_packet(
        &mut self,
        cfg: &DirControl,
        n: usize,
        now: tokio::time::Instant,
    ) -> Option<tokio::time::Instant> {
        cfg.telemetry.pkts_in.fetch_add(1, Ordering::Relaxed);

        // Stage 1: Blackout gate.
        if cfg.blackout.load(Ordering::Relaxed) {
            return None;
        }

        // Stage 2: Optional token-bucket policer (decoupled from FIFO so they can cascade).
        let pol_bps = cfg.policer_rate_bps.load(Ordering::Relaxed);
        let pol_bucket = cfg.policer_bucket_bytes.load(Ordering::Relaxed);
        if pol_bps > 0 && pol_bucket > 0 {
            let dt = now.saturating_duration_since(self.last_token_refill).as_secs_f64();
            self.last_token_refill = now;
            let cur = self.tokens.unwrap_or(pol_bucket as f64);
            let refilled = (cur + dt * (pol_bps as f64 / 8.0)).min(pol_bucket as f64);
            if (n as f64) > refilled {
                self.tokens = Some(refilled);
                cfg.telemetry.policer_drops.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            self.tokens = Some(refilled - n as f64);
        }

        // Stage 3: Configurable bottleneck FIFO.
        let fifo_bps = cfg.fifo_rate_bps.load(Ordering::Relaxed);
        let after_fifo = if fifo_bps > 0 {
            let depth = Duration::from_millis(cfg.fifo_depth_ms.load(Ordering::Relaxed).max(1));
            let ser = Duration::from_secs_f64((n as f64 * 8.0) / fifo_bps as f64);
            let start = self.fifo_next_free.max(now);
            let q_delay = start.saturating_duration_since(now);
            cfg.telemetry.record_max_queue_ms(q_delay.as_millis() as u64);
            if q_delay > depth {
                cfg.telemetry.fifo_drops.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            self.fifo_next_free = start + ser;
            self.fifo_next_free
        } else {
            now
        };

        // Stage 4: Gilbert-Elliott Markov fading (all packets incl. small ACKs) or simple burst loss.
        if cfg.ge_enabled.load(Ordering::Relaxed) {
            let loss_pm = if self.ge_bad {
                cfg.ge_bad_loss_pm.load(Ordering::Relaxed)
            } else {
                cfg.ge_good_loss_pm.load(Ordering::Relaxed)
            };
            if loss_pm > 0 && self.rng.u64(0..1000) < loss_pm {
                cfg.telemetry.ge_drops.fetch_add(1, Ordering::Relaxed);
                return None;
            }
        } else {
            let loss_pm = cfg.loss_permille.load(Ordering::Relaxed);
            if loss_pm > 0 {
                if self.burst_drop_rem > 0 {
                    self.burst_drop_rem -= 1;
                    cfg.telemetry.ge_drops.fetch_add(1, Ordering::Relaxed);
                    return None;
                }
                let blen = cfg.burst_len.load(Ordering::Relaxed).max(1) as u64;
                let eff_pm = (loss_pm + blen - 1) / blen;
                if self.rng.u64(0..1000) < eff_pm {
                    self.burst_drop_rem = (blen as usize).saturating_sub(1);
                    cfg.telemetry.ge_drops.fetch_add(1, Ordering::Relaxed);
                    return None;
                }
            }
        }

        // Stage 5: Base propagation delay + jitter + idle-gap DRX + RLC-AM/ACK-compression + explicit reordering.
        let base_delay = Duration::from_millis(cfg.one_way_delay_ms.load(Ordering::Relaxed));
        let jitter_max = cfg.jitter_ms.load(Ordering::Relaxed);
        let jitter = if jitter_max > 0 {
            Duration::from_millis(self.rng.u64(0..=jitter_max))
        } else {
            Duration::ZERO
        };

        // Idle-gap based 5G CDRX wake-up spike (independent of packet size).
        let idle_gap_ms = now.saturating_duration_since(self.last_pkt_at).as_millis() as u64;
        self.last_pkt_at = now;
        let drx_thresh = cfg.drx_idle_threshold_ms.load(Ordering::Relaxed);
        let drx_ms = cfg.drx_spike_ms.load(Ordering::Relaxed);
        let drx_pm = cfg.drx_spike_permille.load(Ordering::Relaxed);
        let drx_extra = if drx_thresh > 0
            && idle_gap_ms >= drx_thresh
            && drx_ms > 0
            && drx_pm > 0
            && self.rng.u64(0..1000) < drx_pm
        {
            Duration::from_millis(self.rng.u64((drx_ms / 2)..=drx_ms))
        } else {
            Duration::ZERO
        };

        let mut deliver_at = after_fifo + base_delay + jitter + drx_extra;

        // RLC-AM HoL stall / ACK compression batching.
        let hol_period = cfg.hol_period_ms.load(Ordering::Relaxed);
        let hol_stall = cfg.hol_stall_ms.load(Ordering::Relaxed);
        if hol_period > 0 && hol_stall > 0 {
            let next_start = *self.hol_next_start.get_or_insert_with(|| {
                let jittered = hol_period / 2 + self.rng.u64(0..=hol_period);
                now + Duration::from_millis(jittered)
            });
            if now >= next_start {
                let stall_dur = Duration::from_millis(
                    (hol_stall * 7 / 10) + self.rng.u64(0..=(hol_stall * 6 / 10).max(1)),
                );
                let rel = now + stall_dur;
                self.hol_release_at = Some(rel);
                self.hol_burst_seq = 0;
                let next_p = (hol_period * 8 / 10) + self.rng.u64(0..=(hol_period * 4 / 10).max(1));
                self.hol_next_start = Some(rel + Duration::from_millis(next_p));
                cfg.telemetry.hol_bursts.fetch_add(1, Ordering::Relaxed);
            }
            if let Some(rel) = self.hol_release_at {
                if now < rel {
                    let clump_target = rel + base_delay + Duration::from_micros(u64::from(self.hol_burst_seq) * 200);
                    self.hol_burst_seq = self.hol_burst_seq.saturating_add(1);
                    if clump_target > deliver_at {
                        deliver_at = clump_target;
                    }
                } else {
                    self.hol_release_at = None;
                }
            }
        } else {
            self.hol_next_start = None;
            self.hol_release_at = None;
        }

        // Explicit reordering bypasses strict per-direction ordering clamp.
        let reord_pm = cfg.reorder_permille.load(Ordering::Relaxed);
        if reord_pm > 0 && self.rng.u64(0..1000) < reord_pm {
            let min_ms = cfg.reorder_min_ms.load(Ordering::Relaxed);
            let max_ms = cfg.reorder_max_ms.load(Ordering::Relaxed).max(min_ms);
            let extra = Duration::from_millis(self.rng.u64(min_ms..=max_ms));
            cfg.telemetry.reordered_pkts.fetch_add(1, Ordering::Relaxed);
            Some(deliver_at + extra)
        } else {
            if deliver_at < self.last_normal_deliver_at {
                deliver_at = self.last_normal_deliver_at;
            }
            self.last_normal_deliver_at = deliver_at;
            Some(deliver_at)
        }
    }
}

fn transport_with_factory(factory: Arc<dyn ControllerFactory + Send + Sync>) -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .initial_rtt(Duration::from_millis(150))
        .congestion_controller_factory(factory)
        .mtu_discovery_config(None)
        .datagram_send_buffer_size(4 * 1024 * 1024)
        .max_idle_timeout(Some(IdleTimeout::try_from(Duration::from_secs(10)).expect("10s fits")))
        .keep_alive_interval(Duration::from_secs(1))
        .build()
}

async fn setup_pair(
    factory: Arc<dyn ControllerFactory + Send + Sync>,
    profile: Arc<ChannelProfile>,
    seed: u64,
) -> (Endpoint, Endpoint, Connection, Connection) {
    iroh::endpoint::set_fast_failover_alpns([ALPN.to_vec()]);
    // Bind viewer on IPv4 loopback and host on IPv6 loopback so iroh NAT traversal cannot open
    // a direct bypass path around the proxy during long blackouts.
    let viewer = Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .clear_ip_transports()
        .bind_addr("127.0.0.1:0")
        .unwrap()
        .transport_config(transport_with_factory(factory.clone()))
        .bind()
        .await
        .unwrap();
    let host = Endpoint::builder(presets::Minimal)
        .relay_mode(RelayMode::Disabled)
        .clear_ip_transports()
        .bind_addr("[::1]:0")
        .unwrap()
        .transport_config(transport_with_factory(factory))
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
        .unwrap();

    let proxy_v4 = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let proxy_v6 = UdpSocket::bind("[::1]:0").await.unwrap();
    for s in [&proxy_v4, &proxy_v6] {
        let _ = socket2::SockRef::from(s).set_recv_buffer_size(4 << 20);
        let _ = socket2::SockRef::from(s).set_send_buffer_size(4 << 20);
    }
    let addr = EndpointAddr::new(host.id()).with_ip_addr(proxy_v4.local_addr().unwrap());
    let a = viewer.bound_sockets()[0];
    let b = host.bound_sockets()[0];

    tokio::spawn(async move {
        let now0 = tokio::time::Instant::now();
        let mut fwd_state = DirState::new(seed ^ 0xF00D, now0);
        let mut rev_state = DirState::new(seed ^ 0xBEEF, now0);
        let mut pending: VecDeque<(tokio::time::Instant, bool, Vec<u8>)> = VecDeque::new();
        let mut buf_v4 = [0u8; 65536];
        let mut buf_v6 = [0u8; 65536];
        let mut tick = tokio::time::interval(Duration::from_millis(10));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

        loop {
            let due = pending.front().map(|(at, _, _)| *at);
            tokio::select! {
                _ = tick.tick() => {
                    let now = tokio::time::Instant::now();
                    fwd_state.on_tick_10ms(&profile.fwd, now);
                    rev_state.on_tick_10ms(&profile.rev, now);
                }
                packet = proxy_v6.recv_from(&mut buf_v6) => {
                    let Ok((n, from)) = packet else { break };
                    if from != b || profile.blackout_both.load(Ordering::Relaxed) {
                        continue;
                    }
                    let now = tokio::time::Instant::now();
                    let Some(deliver_at) = fwd_state.process_packet(&profile.fwd, n, now) else { continue };
                    let pos = pending.iter().rposition(|(at, _, _)| *at <= deliver_at).map_or(0, |i| i + 1);
                    pending.insert(pos, (deliver_at, true, buf_v6[..n].to_vec()));
                }
                packet = proxy_v4.recv_from(&mut buf_v4) => {
                    let Ok((n, from)) = packet else { break };
                    if from != a || profile.blackout_both.load(Ordering::Relaxed) {
                        continue;
                    }
                    let now = tokio::time::Instant::now();
                    let Some(deliver_at) = rev_state.process_packet(&profile.rev, n, now) else { continue };
                    let pos = pending.iter().rposition(|(at, _, _)| *at <= deliver_at).map_or(0, |i| i + 1);
                    pending.insert(pos, (deliver_at, false, buf_v4[..n].to_vec()));
                }
                _ = sleep_until(due.unwrap_or_else(tokio::time::Instant::now)), if due.is_some() => {
                    let (_, to_viewer, bytes) = pending.pop_front().unwrap();
                    if to_viewer {
                        let _ = proxy_v4.send_to(&bytes, a).await;
                    } else {
                        let _ = proxy_v6.send_to(&bytes, b).await;
                    }
                }
            }
        }
    });

    let (rx, tx) = tokio::join!(viewer.connect(addr, ALPN), async {
        host.accept().await.unwrap().await.unwrap()
    });
    let rx = rx.unwrap();
    (viewer, host, tx, rx)
}

async fn send_reliable_idr(tx: &Connection, rx: &Connection, len: usize) -> Duration {
    let start = Instant::now();
    let ((), bytes) = tokio::join!(
        async {
            let mut s = tx.open_uni().await.unwrap();
            s.write_all(&vec![0x55u8; len]).await.unwrap();
            s.finish().unwrap();
        },
        async { rx.accept_uni().await.unwrap().read_to_end(len).await.unwrap() }
    );
    assert_eq!(bytes.len(), len);
    start.elapsed()
}

fn log_cc(label: &str, tx: &Connection) {
    let paths = tx.paths();
    let Some(path) = paths.iter().find(|p| p.is_selected()).or_else(|| paths.iter().next()) else {
        eprintln!("  [{label}] no active path");
        return;
    };
    let pid = path.id();
    let Some(cs) = tx.congestion_state(pid) else {
        eprintln!("  [{label}] path={pid} no congestion_state");
        return;
    };
    let m = cs.metrics();
    let rtt = tx.rtt(pid).unwrap_or_default();
    let lost = path.stats().lost_packets;
    eprintln!(
        "  [{label}] path={pid} rtt={:.1}ms cwnd={}KB pacing={:.1}Mbps bw={:.1}Mbps quantum={:?} lost={}",
        rtt.as_secs_f64() * 1000.0,
        m.congestion_window / 1024,
        m.pacing_rate.unwrap_or(0) as f64 * 8e-6,
        m.bandwidth_estimate.unwrap_or(0) as f64 * 1e-6,
        m.send_quantum,
        lost,
    );
}

fn pct(sorted: &[f64], p: usize) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() - 1) * p) / 100]
}

// ---------------------------------------------------------------------------
// NET-1: Bidirectional 5G GE Fading + RLC-AM HoL Bursts + Reverse ACK Compression & Reordering
// ---------------------------------------------------------------------------

struct Net1Result {
    completed: u32,
    total_frames: u32,
    goodput_mbps: f64,
    zero_fps_secs: usize,
    max_freeze_ms: f64,
    p95_gap_ms: f64,
    p99_gap_ms: f64,
    ge_drops: u64,
    reordered: u64,
    hol_bursts: u64,
}

async fn run_net1(
    name: &str,
    factory: Arc<dyn ControllerFactory + Send + Sync>,
    seed: u64,
) -> Net1Result {
    let profile = ChannelProfile::new(40);
    // Forward: 20 Mbps FIFO(300ms), 40ms one-way, GE fading (Good 0.5% mean 1.8s / Bad 30% mean 200ms),
    // RLC-AM HoL stall (period 650ms, stall 100ms), 3% explicit reordering (+18..32ms).
    profile.fwd.set_fifo(20_000_000, 300);
    profile.fwd.set_ge(5, 300, 6, 50);
    profile.fwd.set_hol(650, 100);
    profile.fwd.set_reorder(30, 18, 32);
    // Reverse: 800 kbps FIFO(150ms), 4% ACK loss, 55ms ACK compression every 100ms.
    profile.rev.set_fifo(800_000, 150);
    profile.rev.set_ge(40, 40, 0, 1000);
    profile.rev.set_hol(100, 55);

    let (viewer, host, tx, rx) = setup_pair(factory, profile.clone(), seed).await;

    let dur_secs = 14usize;
    let total_frames = (dur_secs * 60) as u32;
    let tx_c = tx.clone();
    let rx_rev = rx.clone();
    let tx_rev_drain = tx.clone();

    // Reverse 125 Hz 96B control packets + 6 KB burst every 2 s to pressure reverse FIFO.
    let rev_sender = tokio::spawn(async move {
        let t0 = Instant::now();
        let mut tick = 0u64;
        while t0.elapsed() < Duration::from_secs(dur_secs as u64) {
            let _ = rx_rev.send_datagram(vec![0xAAu8; 96].into());
            if tick > 0 && tick % 250 == 0 {
                for _ in 0..6 {
                    let _ = rx_rev.send_datagram(vec![0xBBu8; 1000].into());
                }
            }
            tick += 1;
            sleep(Duration::from_millis(8)).await;
        }
    });
    let rev_drainer = tokio::spawn(async move {
        let until = Instant::now() + Duration::from_secs(dur_secs as u64 + 1);
        while Instant::now() < until {
            let _ = timeout(Duration::from_millis(100), tx_rev_drain.read_datagram()).await;
        }
    });

    // Forward: 60 fps ~12 Mbps VBR (every 5th frame 80 KB burst, others 12 KB, ~12% FEC).
    let sender = tokio::spawn(async move {
        let mut enc = FrameEncoder::new();
        let interval = Duration::from_micros(16_667);
        let t0 = Instant::now();
        for i in 1u32..=total_frames {
            let target = t0 + interval * i;
            let now = Instant::now();
            if target > now {
                sleep(target - now).await;
            }
            let size = if i % 5 == 0 { 80_000 } else { 12_000 };
            let body = vec![(i & 0xff) as u8; size];
            let data = ShardLayout::new(size, MAX_DATAGRAM);
            let parity = (data.data_shards() / 8).max(2);
            let layout = data.with_parity(parity);
            let encoded = enc.encode_frame_parts_with_layout(i, &[], &body, layout);
            for shard in encoded.iter() {
                if tx_c.send_datagram(shard.to_vec().into()).is_err() {
                    break;
                }
            }
        }
    });

    let mut asm = Assembler::new(Duration::from_millis(300));
    let mut completed = 0u32;
    let mut goodput_bytes = 0u64;
    let mut per_sec = vec![0u32; dur_secs];
    let mut gaps_ms = Vec::new();
    let mut last_complete: Option<Instant> = None;
    let t0 = Instant::now();
    let deadline = t0 + Duration::from_secs(dur_secs as u64 + 1);

    while Instant::now() < deadline {
        match timeout(Duration::from_millis(100), rx.read_datagram()).await {
            Ok(Ok(d)) => {
                let now = Instant::now();
                if let Some(c) = asm.push(&d, now) {
                    completed += 1;
                    goodput_bytes += c.data.len() as u64;
                    let sec = now.duration_since(t0).as_secs() as usize;
                    if sec < dur_secs {
                        per_sec[sec] += 1;
                    }
                    if let Some(prev) = last_complete {
                        gaps_ms.push(now.duration_since(prev).as_secs_f64() * 1000.0);
                    } else {
                        gaps_ms.push(now.duration_since(t0).as_secs_f64() * 1000.0);
                    }
                    last_complete = Some(now);
                    if completed >= total_frames {
                        break;
                    }
                }
            }
            _ => {
                if sender.is_finished() && last_complete.is_some_and(|t| t.elapsed() > Duration::from_millis(400)) {
                    break;
                }
            }
        }
    }
    let _ = tokio::join!(sender, rev_sender, rev_drainer);
    let window_end = t0 + Duration::from_secs(dur_secs as u64);
    if let Some(prev) = last_complete {
        if window_end > prev {
            gaps_ms.push(window_end.duration_since(prev).as_secs_f64() * 1000.0);
        }
    }
    gaps_ms.sort_by(|a, b| a.total_cmp(b));

    let res = Net1Result {
        completed,
        total_frames,
        goodput_mbps: goodput_bytes as f64 * 8e-6 / dur_secs as f64,
        zero_fps_secs: per_sec.iter().filter(|&&f| f == 0).count(),
        max_freeze_ms: gaps_ms.last().copied().unwrap_or(0.0),
        p95_gap_ms: pct(&gaps_ms, 95),
        p99_gap_ms: pct(&gaps_ms, 99),
        ge_drops: profile.fwd.telemetry.ge_drops.load(Ordering::Relaxed),
        reordered: profile.fwd.telemetry.reordered_pkts.load(Ordering::Relaxed),
        hol_bursts: profile.fwd.telemetry.hol_bursts.load(Ordering::Relaxed),
    };
    eprintln!(
        "[NET-1 {name} seed={seed}] frames={}/{} ({:.1}%) goodput={:.2}Mbps 0fps={} max_freeze={:.0}ms p95_gap={:.1}ms p99_gap={:.1}ms",
        res.completed,
        res.total_frames,
        res.completed as f64 * 100.0 / res.total_frames as f64,
        res.goodput_mbps,
        res.zero_fps_secs,
        res.max_freeze_ms,
        res.p95_gap_ms,
        res.p99_gap_ms,
    );
    eprintln!("  fwd telemetry: {}", profile.fwd.telemetry.summary());
    eprintln!("  rev telemetry: {}", profile.rev.telemetry.summary());
    log_cc("NET-1 end", &tx);
    viewer.close().await;
    host.close().await;
    res
}

// ---------------------------------------------------------------------------
// NET-2: Cascaded 48 KiB Policer + 800 ms Deep Bufferbloat FIFO + Periodic Cross-Traffic
// ---------------------------------------------------------------------------

struct Net2Result {
    p95_rtt_delta_ms: f64,
    max_queue_ms: u64,
    policer_drop_pct: f64,
    stream_mbps: f64,
}

async fn run_net2(
    name: &str,
    factory: Arc<dyn ControllerFactory + Send + Sync>,
    seed: u64,
) -> Net2Result {
    let profile = ChannelProfile::new(30); // 60 ms base RTT
    // Stage-1: 18 Mbps / 48 KiB relay policer; Stage-2: 20 Mbps / 800 ms deep carrier FIFO;
    // Virtual cross-traffic: 12 Mbps every 5 s for 2.5 s (available BW oscillates 20 <-> 8 Mbps).
    profile.fwd.set_policer(18_000_000, 48 * 1024);
    profile.fwd.set_fifo(20_000_000, 800);
    profile.fwd.set_cross_traffic(5000, 2500, 12_000_000);

    let (viewer, host, tx, rx) = setup_pair(factory, profile.clone(), seed).await;

    let mut rtt_samples_ms = Vec::new();
    let tx_probe = tx.clone();
    let rtt_task = tokio::spawn(async move {
        let t0 = Instant::now();
        let mut samples = Vec::new();
        while t0.elapsed() < Duration::from_secs(14) {
            if let Some(rtt) = tx_probe.rtt(PathId::ZERO) {
                samples.push(rtt.as_secs_f64() * 1000.0);
            }
            sleep(Duration::from_millis(50)).await;
        }
        samples
    });

    // 0..7s: 14 Mbps 60fps VBR datagram stream.
    let tx_vbr = tx.clone();
    let rx_vbr = rx.clone();
    tokio::join!(
        async {
            let mut enc = FrameEncoder::new();
            let interval = Duration::from_micros(16_667);
            let t0 = Instant::now();
            for i in 1u32..=420 {
                let target = t0 + interval * i;
                let now = Instant::now();
                if target > now {
                    sleep(target - now).await;
                }
                let size = if i % 6 == 0 { 84_000 } else { 18_000 };
                let body = vec![(i & 0xff) as u8; size];
                let layout = ShardLayout::new(size, MAX_DATAGRAM).with_parity(2);
                let encoded = enc.encode_frame_parts_with_layout(i, &[], &body, layout);
                for shard in encoded.iter() {
                    if tx_vbr.send_datagram(shard.to_vec().into()).is_err() {
                        break;
                    }
                }
            }
        },
        async {
            let until = Instant::now() + Duration::from_millis(7100);
            while Instant::now() < until {
                let _ = timeout(Duration::from_millis(100), rx_vbr.read_datagram()).await;
            }
        }
    );

    // 7..14s: Backpressured reliable uni stream to saturate cwnd and test bufferbloat ceiling.
    let tx_s = tx.clone();
    let sender = tokio::spawn(async move {
        let mut s = tx_s.open_uni().await.unwrap();
        let chunk = vec![0x66u8; 32 * 1024];
        let until = Instant::now() + Duration::from_secs(7);
        while Instant::now() < until {
            if s.write_all(&chunk).await.is_err() {
                break;
            }
        }
        let _ = s.finish();
    });
    let mut recv = rx.accept_uni().await.unwrap();
    let mut buf = vec![0u8; 64 * 1024];
    let mut stream_bytes = 0u64;
    let s_deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < s_deadline {
        match timeout(Duration::from_millis(200), recv.read(&mut buf)).await {
            Ok(Ok(Some(n))) => stream_bytes += n as u64,
            _ => {
                if sender.is_finished() {
                    break;
                }
            }
        }
    }
    let _ = sender.await;
    rtt_samples_ms.extend(rtt_task.await.unwrap());
    rtt_samples_ms.sort_by(|a, b| a.total_cmp(b));

    let p95_rtt = pct(&rtt_samples_ms, 95);
    let p95_delta = (p95_rtt - 60.0).max(0.0);
    let pkts_in = profile.fwd.telemetry.pkts_in.load(Ordering::Relaxed).max(1);
    let pol_drops = profile.fwd.telemetry.policer_drops.load(Ordering::Relaxed);
    let res = Net2Result {
        p95_rtt_delta_ms: p95_delta,
        max_queue_ms: profile.fwd.telemetry.max_queue_ms.load(Ordering::Relaxed),
        policer_drop_pct: pol_drops as f64 * 100.0 / pkts_in as f64,
        stream_mbps: stream_bytes as f64 * 8e-6 / 7.0,
    };
    eprintln!(
        "[NET-2 {name} seed={seed}] p95_rtt={p95_rtt:.1}ms (delta=+{:.1}ms) max_q={}ms policer_drop={:.2}% stream={:.2}Mbps",
        res.p95_rtt_delta_ms, res.max_queue_ms, res.policer_drop_pct, res.stream_mbps
    );
    eprintln!("  fwd telemetry: {}", profile.fwd.telemetry.summary());
    log_cc("NET-2 end", &tx);
    viewer.close().await;
    host.close().await;
    res
}

// ---------------------------------------------------------------------------
// NET-3: High-BDP Intercontinental / Satellite Path (>250 ms RTT)
// ---------------------------------------------------------------------------

struct Net3Result {
    post_idle_idr_ms: u64,
    vbr_goodput_mbps: f64,
    completed_frames: u32,
}

async fn run_net3(
    name: &str,
    factory: Arc<dyn ControllerFactory + Send + Sync>,
    seed: u64,
) -> Net3Result {
    let profile = ChannelProfile::new(160); // 320 ms base RTT
    profile.fwd.set_fifo(25_000_000, 400);
    profile.fwd.jitter_ms.store(20, Ordering::Relaxed);
    profile.fwd.set_ge(15, 15, 0, 1000); // 1.5% random loss
    profile.fwd.set_drx(35, 90, 400); // 5G CDRX idle wake-up spikes during quiet phase

    let (viewer, host, tx, rx) = setup_pair(factory, profile.clone(), seed).await;

    // 1.5 s warmup (1 MB reliable transfer) so CC learns 25 Mbps / 320 ms path.
    let _ = send_reliable_idr(&tx, &rx, 1024 * 1024).await;
    log_cc("NET-3 post-warmup", &tx);

    // 3.5 s quiet desktop.
    let tx_i = tx.clone();
    let rx_i = rx.clone();
    tokio::join!(
        async {
            for _ in 0..70 {
                let _ = tx_i.send_datagram(vec![0u8; 200].into());
                sleep(Duration::from_millis(50)).await;
            }
        },
        async {
            let until = Instant::now() + Duration::from_millis(3600);
            while Instant::now() < until {
                let _ = timeout(Duration::from_millis(100), rx_i.read_datagram()).await;
            }
        }
    );
    log_cc("NET-3 post-idle", &tx);

    // Post-idle 300 KB reliable IDR.
    let idr = timeout(Duration::from_secs(10), send_reliable_idr(&tx, &rx, 300 * 1024))
        .await
        .expect("NET-3 IDR timed out");
    let post_idle_idr_ms = idr.as_secs_f64().mul_add(1000.0, 0.0).round() as u64;
    log_cc("NET-3 post-idr", &tx);

    // Timeline during 7 s VBR: at t=2s jump RTT 320 -> 420 ms for 3s, then 280 ms.
    let p_tl = profile.clone();
    let tl = tokio::spawn(async move {
        sleep(Duration::from_secs(2)).await;
        p_tl.set_both_delay_ms(210);
        sleep(Duration::from_secs(3)).await;
        p_tl.set_both_delay_ms(140);
    });

    // 7 s of 16 Mbps 60 fps VBR.
    let tx_v = tx.clone();
    let sender = tokio::spawn(async move {
        let mut enc = FrameEncoder::new();
        let interval = Duration::from_micros(16_667);
        let t0 = Instant::now();
        for i in 1u32..=420 {
            let target = t0 + interval * i;
            let now = Instant::now();
            if target > now {
                sleep(target - now).await;
            }
            let size = if i % 6 == 0 { 96_000 } else { 20_000 };
            let body = vec![(i & 0xff) as u8; size];
            let data = ShardLayout::new(size, MAX_DATAGRAM);
            let layout = data.with_parity((data.data_shards() / 16).max(2));
            let encoded = enc.encode_frame_parts_with_layout(i, &[], &body, layout);
            for shard in encoded.iter() {
                if tx_v.send_datagram(shard.to_vec().into()).is_err() {
                    break;
                }
            }
        }
    });

    let mut asm = Assembler::new(Duration::from_millis(600));
    let mut completed_frames = 0u32;
    let mut bytes = 0u64;
    let deadline = Instant::now() + Duration::from_millis(7800);
    while Instant::now() < deadline {
        if let Ok(Ok(d)) = timeout(Duration::from_millis(100), rx.read_datagram()).await {
            if d.len() <= 200 {
                continue;
            }
            if let Some(c) = asm.push(&d, Instant::now()) {
                completed_frames += 1;
                bytes += c.data.len() as u64;
            }
        }
    }
    let _ = tokio::join!(sender, tl);
    let vbr_goodput_mbps = bytes as f64 * 8e-6 / 7.0;
    eprintln!(
        "[NET-3 {name} seed={seed}] post_idle_300KB_idr={post_idle_idr_ms}ms | vbr={completed_frames}/420 frames goodput={vbr_goodput_mbps:.2}Mbps"
    );
    log_cc("NET-3 end", &tx);
    viewer.close().await;
    host.close().await;
    Net3Result { post_idle_idr_ms, vbr_goodput_mbps, completed_frames }
}

// ---------------------------------------------------------------------------
// NET-4: Long Blackouts (1.8 s + 3.2 s Persistent Congestion) + Permanent Baseline RTT Shift (+75 ms)
// ---------------------------------------------------------------------------

struct Net4Result {
    idr1_ms: Option<u64>,
    idr2_ms: Option<u64>,
    shifted_rtt_fps: [u32; 6],
    shifted_rtt_zero_fps_secs: usize,
    shifted_rtt_goodput_mbps: f64,
}

async fn run_net4(
    name: &str,
    factory: Arc<dyn ControllerFactory + Send + Sync>,
    seed: u64,
) -> Net4Result {
    let profile = ChannelProfile::new(10); // 20 ms base RTT
    profile.fwd.set_fifo(25_000_000, 200);

    let (viewer, host, tx, rx) = setup_pair(factory, profile.clone(), seed).await;

    // 0..3s: Warm 25 Mbps / 20 ms baseline (locks SlidingMinRtt to ~20 ms).
    let tx_w = tx.clone();
    let rx_w = rx.clone();
    tokio::join!(
        async {
            let mut enc = FrameEncoder::new();
            let interval = Duration::from_micros(16_667);
            let t0 = Instant::now();
            for i in 1u32..=180 {
                let target = t0 + interval * i;
                let now = Instant::now();
                if target > now {
                    sleep(target - now).await;
                }
                let body = vec![(i & 0xff) as u8; 20_000];
                let layout = ShardLayout::new(20_000, MAX_DATAGRAM).with_parity(2);
                let encoded = enc.encode_frame_parts_with_layout(i, &[], &body, layout);
                for shard in encoded.iter() {
                    if tx_w.send_datagram(shard.to_vec().into()).is_err() {
                        break;
                    }
                }
            }
        },
        async {
            let until = Instant::now() + Duration::from_millis(3100);
            while Instant::now() < until {
                let _ = timeout(Duration::from_millis(100), rx_w.read_datagram()).await;
            }
        }
    );
    log_cc("NET-4 pre-blackout1", &tx);

    // 3.0..4.8s: 1.8 s bidirectional blackout -> switch to 14 Mbps / 95 ms RTT (+75 ms permanent shift) + 2% GE loss.
    profile.blackout_both.store(true, Ordering::Relaxed);
    sleep(Duration::from_millis(1800)).await;
    profile.set_both_delay_ms(48); // ~96 ms RTT
    profile.fwd.set_fifo(14_000_000, 250);
    profile.fwd.set_ge(10, 150, 5, 60);
    profile.blackout_both.store(false, Ordering::Relaxed);
    sleep(Duration::from_millis(100)).await;

    let idr1_ms = match timeout(Duration::from_secs(6), send_reliable_idr(&tx, &rx, 256 * 1024)).await {
        Ok(d) => Some(d.as_secs_f64().mul_add(1000.0, 0.0).round() as u64),
        Err(_) => None,
    };
    log_cc("NET-4 post-idr1 (95ms RTT)", &tx);

    // 6 s of 60 fps 10 Mbps VBR under permanently shifted 95 ms RTT (tests SlidingMinRtt lag trap!).
    let mut shifted_rtt_fps = [0u32; 6];
    let mut shifted_bytes = 0u64;
    let s_start = Instant::now();
    let tx_s = tx.clone();
    let sender = tokio::spawn(async move {
        let mut enc = FrameEncoder::new();
        let interval = Duration::from_micros(16_667);
        let t0 = Instant::now();
        for i in 1001u32..=1360 {
            let target = t0 + interval * (i - 1000);
            let now = Instant::now();
            if target > now {
                sleep(target - now).await;
            }
            let size = if i % 6 == 0 { 56_000 } else { 14_000 };
            let body = vec![(i & 0xff) as u8; size];
            let data = ShardLayout::new(size, MAX_DATAGRAM);
            let layout = data.with_parity((data.data_shards() / 10).max(2));
            let encoded = enc.encode_frame_parts_with_layout(i, &[], &body, layout);
            for shard in encoded.iter() {
                if tx_s.send_datagram(shard.to_vec().into()).is_err() {
                    break;
                }
            }
        }
    });
    let mut asm = Assembler::new(Duration::from_millis(300));
    let s_deadline = s_start + Duration::from_secs(6);
    while Instant::now() < s_deadline {
        if let Ok(Ok(d)) = timeout(Duration::from_millis(100), rx.read_datagram()).await {
            let now = Instant::now();
            if let Some(c) = asm.push(&d, now) {
                let sec = (now.duration_since(s_start).as_secs() as usize).min(5);
                shifted_rtt_fps[sec] += 1;
                shifted_bytes += c.data.len() as u64;
            }
        }
    }
    let _ = sender.await;
    log_cc("NET-4 end-shifted-rtt", &tx);

    // 3.2 s bidirectional blackout (guaranteed Persistent Congestion >= 3*PTO) -> recover 20 Mbps / 45 ms RTT.
    profile.blackout_both.store(true, Ordering::Relaxed);
    sleep(Duration::from_millis(3200)).await;
    profile.set_both_delay_ms(22);
    profile.fwd.set_fifo(20_000_000, 200);
    profile.fwd.set_ge(10, 10, 0, 1000);
    profile.blackout_both.store(false, Ordering::Relaxed);
    sleep(Duration::from_millis(100)).await;

    let idr2_ms = match timeout(Duration::from_secs(6), send_reliable_idr(&tx, &rx, 256 * 1024)).await {
        Ok(d) => Some(d.as_secs_f64().mul_add(1000.0, 0.0).round() as u64),
        Err(_) => None,
    };
    log_cc("NET-4 post-idr2 (post-PC)", &tx);

    let res = Net4Result {
        idr1_ms,
        idr2_ms,
        shifted_rtt_fps,
        shifted_rtt_zero_fps_secs: shifted_rtt_fps.iter().filter(|&&f| f == 0).count(),
        shifted_rtt_goodput_mbps: shifted_bytes as f64 * 8e-6 / 6.0,
    };
    eprintln!(
        "[NET-4 {name} seed={seed}] idr1={:?}ms idr2={:?}ms | shifted_95ms_fps={:?} (0fps={}) goodput={:.2}Mbps",
        res.idr1_ms, res.idr2_ms, res.shifted_rtt_fps, res.shifted_rtt_zero_fps_secs, res.shifted_rtt_goodput_mbps
    );
    eprintln!("  fwd telemetry: {}", profile.fwd.telemetry.summary());
    viewer.close().await;
    host.close().await;
    res
}

// ---------------------------------------------------------------------------
// Test Entrypoints (NET-1..NET-4 individually + full suite)
// ---------------------------------------------------------------------------

#[test]
#[ignore = "hell-tier NET-1: bidirectional GE fading + RLC-AM HoL + reverse ACK compression & reordering"]
fn net1_bidir_ge_rlc_ack_compression() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        for seed in active_seeds() {
            let res = run_net1("Bbr3", Arc::new(Bbr3Config::default()), seed).await;
            eprintln!(
                "=== NET-1 (seed={seed}) Bbr3={} ({:.2}Mbps, max_freeze={:.0}ms) ===",
                res.completed, res.goodput_mbps, res.max_freeze_ms,
            );
            assert!(res.ge_drops > 0, "channel telemetry: GE drops must fire");
            assert!(res.reordered > 0, "channel telemetry: reordering must fire");
            assert!(res.hol_bursts >= 10, "channel telemetry: HoL bursts must fire (got {})", res.hol_bursts);
            assert!(
                res.completed * 100 >= res.total_frames * 75,
                "Bbr3 frame completion too low: {}/{}",
                res.completed,
                res.total_frames
            );
            assert!(res.zero_fps_secs <= 1, "Bbr3 had {} zero-fps secs", res.zero_fps_secs);
            assert!(res.max_freeze_ms <= 650.0, "Bbr3 max freeze too long: {:.0}ms", res.max_freeze_ms);
        }
    });
}

#[test]
#[ignore = "hell-tier NET-2: cascaded 48 KiB policer + 800 ms deep bufferbloat FIFO + virtual cross-traffic"]
fn net2_policer_plus_bufferbloat_cross_traffic() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        for seed in active_seeds() {
            let res = run_net2("Bbr3", Arc::new(Bbr3Config::default()), seed).await;
            eprintln!(
                "=== NET-2 (seed={seed}) Bbr3 p95_delta=+{:.1}ms max_q={}ms pol_drop={:.2}% stream={:.2}Mbps ===",
                res.p95_rtt_delta_ms, res.max_queue_ms, res.policer_drop_pct, res.stream_mbps,
            );
            assert!(
                res.p95_rtt_delta_ms <= 180.0,
                "Bbr3 bufferbloat RTT delta too high: +{:.1}ms",
                res.p95_rtt_delta_ms
            );
            assert!(
                res.max_queue_ms < 350,
                "Bbr3 max FIFO queue too deep: {}ms",
                res.max_queue_ms
            );
            assert!(
                res.policer_drop_pct <= 6.0,
                "Bbr3 policer drop rate too high: {:.2}%",
                res.policer_drop_pct
            );
            assert!(
                res.stream_mbps >= 4.0,
                "Bbr3 NET-2 delivered throughput collapsed: {:.2}Mbps",
                res.stream_mbps
            );
        }
    });
}

#[test]
#[ignore = "hell-tier NET-3: high-BDP intercontinental / satellite path (>250 ms RTT)"]
fn net3_high_bdp_intercontinental() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        for seed in active_seeds() {
            let res = run_net3("Bbr3", Arc::new(Bbr3Config::default()), seed).await;
            eprintln!(
                "=== NET-3 (seed={seed}) Bbr3 idr={}ms vbr={:.2}Mbps ({}/420) ===",
                res.post_idle_idr_ms, res.vbr_goodput_mbps, res.completed_frames,
            );
            assert!(
                res.post_idle_idr_ms <= 1400,
                "Bbr3 high-BDP post-idle 300KB IDR too slow: {}ms",
                res.post_idle_idr_ms
            );
            assert!(
                res.vbr_goodput_mbps >= 12.0,
                "Bbr3 high-BDP VBR goodput capped too low: {:.2}Mbps",
                res.vbr_goodput_mbps
            );
        }
    });
}

#[test]
#[ignore = "hell-tier NET-4: long blackouts (Persistent Congestion) + permanent baseline RTT shift"]
fn net4_long_blackout_and_rtt_shift() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        for seed in active_seeds() {
            let res = run_net4("Bbr3", Arc::new(Bbr3Config::default()), seed).await;
            eprintln!(
                "=== NET-4 (seed={seed}) Bbr3 idr1={:?}ms idr2={:?}ms shift_fps={:?} ({:.2}Mbps) ===",
                res.idr1_ms, res.idr2_ms, res.shifted_rtt_fps, res.shifted_rtt_goodput_mbps,
            );
            let idr1 = res.idr1_ms.expect("Bbr3 IDR1 timed out after 1.8s blackout");
            let idr2 = res.idr2_ms.expect("Bbr3 IDR2 timed out after 3.2s blackout");
            assert!(idr1 <= 1600, "Bbr3 IDR1 too slow: {idr1}ms");
            assert!(idr2 <= 3500, "Bbr3 IDR2 too slow after 3.2s Persistent Congestion: {idr2}ms");
            assert!(
                res.shifted_rtt_zero_fps_secs <= 1,
                "Bbr3 stalled on permanent +75ms RTT shift: {:?}",
                res.shifted_rtt_fps
            );
            assert!(
                res.shifted_rtt_goodput_mbps >= 6.0,
                "Bbr3 goodput collapsed under +75ms RTT shift: {:.2}Mbps",
                res.shifted_rtt_goodput_mbps
            );
        }
    });
}