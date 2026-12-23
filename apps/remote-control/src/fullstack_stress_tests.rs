//! Full-stack closed-loop hell-tier stress tests (Layer 3: E2E-1..E2E-5).
//!
//! Runs the real production pipeline end-to-end over an IPv4<->IPv6 isolated full-duplex
//! 5-stage channel emulator:
//!   SyntheticEncoder -> VideoTx (ByteLedger + standing-queue gate + RTX + STREAM_KEYFRAME)
//!   -> iroh QUIC (Bbr3) -> 5-stage proxy -> video_rx::run (Assembler + Reorder)
//!   -> FrameQueue (8-frame cap) -> SyntheticDecoder -> control stream (NeedKey/Ping/Pong)
//!
//! Run full-stack hell-tier suite:
//!   `cargo test -p remote-control fullstack_stress_tests -- --ignored --nocapture --test-threads=1`

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use iroh::{
    Endpoint, EndpointAddr,
    endpoint::{Connection, RelayMode, presets},
};
use rc_proto::proto::{ALPN, FrameHeader, Msg, STREAM_KEYFRAME};
use rc_viewer::video_rx::{RxEvent, read_keyframe_stream};
use tokio::{
    net::UdpSocket,
    sync::mpsc,
    time::{sleep, sleep_until},
};

use crate::{
    net,
    video_rx::{self, FrameQueue, RxCounters},
    video_tx::{OutputFence, Plan, VideoTx},
};

#[cfg(windows)]
struct HighResTimer;

#[cfg(windows)]
impl HighResTimer {
    fn acquire() -> Self {
        unsafe {
            windows::Win32::Media::timeBeginPeriod(1);
        }
        Self
    }
}

#[cfg(windows)]
impl Drop for HighResTimer {
    fn drop(&mut self) {
        unsafe {
            windows::Win32::Media::timeEndPeriod(1);
        }
    }
}

fn set_udp_buf_4m(sock: &UdpSocket) {
    let val: i32 = 4 << 20;
    #[cfg(windows)]
    unsafe {
        use std::os::windows::io::AsRawSocket;
        use windows::Win32::Networking::WinSock::{SOCKET, SOL_SOCKET, SO_RCVBUF, SO_SNDBUF, setsockopt};
        let bytes = val.to_ne_bytes();
        let s = SOCKET(sock.as_raw_socket() as usize);
        let _ = setsockopt(s, SOL_SOCKET, SO_RCVBUF, Some(&bytes));
        let _ = setsockopt(s, SOL_SOCKET, SO_SNDBUF, Some(&bytes));
    }
    #[cfg(unix)]
    unsafe {
        use std::os::unix::io::AsRawFd;
        let fd = sock.as_raw_fd();
        let len = std::mem::size_of::<libc::c_int>() as libc::socklen_t;
        let ptr = (&val as *const libc::c_int).cast();
        let _ = libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_RCVBUF, ptr, len);
        let _ = libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_SNDBUF, ptr, len);
    }
}

async fn pace_frame(phase_start: &mut tokio::time::Instant, step: u32) {
    let offset = Duration::from_micros(16_667 * u64::from(step + 1));
    let target = *phase_start + offset;
    let now = tokio::time::Instant::now();
    if target > now {
        sleep_until(target).await;
    } else {
        *phase_start = now - offset;
    }
}

struct XorShift64(u64);

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, lo: u64, hi_inclusive: u64) -> u64 {
        if hi_inclusive <= lo {
            return lo;
        }
        lo + (self.next_u64() % (hi_inclusive - lo + 1))
    }

    fn permille(&mut self, pm: u64) -> bool {
        pm > 0 && (self.next_u64() % 1000) < pm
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
            "in={} pol={} fifo={} ge={} reord={} hol={} max_q={}ms",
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
    policer_rate_bps: AtomicU64,
    policer_bucket_bytes: AtomicUsize,
    fifo_rate_bps: AtomicU64,
    fifo_depth_ms: AtomicU64,
    cross_period_ms: AtomicU64,
    cross_active_ms: AtomicU64,
    cross_rate_bps: AtomicU64,
    ge_enabled: AtomicBool,
    ge_good_loss_pm: AtomicU64,
    ge_bad_loss_pm: AtomicU64,
    ge_p_gb_pm: AtomicU64,
    ge_p_bg_pm: AtomicU64,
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
            policer_rate_bps: AtomicU64::new(0),
            policer_bucket_bytes: AtomicUsize::new(0),
            fifo_rate_bps: AtomicU64::new(0),
            fifo_depth_ms: AtomicU64::new(200),
            cross_period_ms: AtomicU64::new(0),
            cross_active_ms: AtomicU64::new(0),
            cross_rate_bps: AtomicU64::new(0),
            ge_enabled: AtomicBool::new(false),
            ge_good_loss_pm: AtomicU64::new(0),
            ge_bad_loss_pm: AtomicU64::new(0),
            ge_p_gb_pm: AtomicU64::new(0),
            ge_p_bg_pm: AtomicU64::new(0),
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
    fwd: Arc<DirControl>,
    rev: Arc<DirControl>,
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
    rng: XorShift64,
    tokens: Option<f64>,
    last_token_refill: tokio::time::Instant,
    last_tick: tokio::time::Instant,
    fifo_next_free: tokio::time::Instant,
    ge_bad: bool,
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
            rng: XorShift64::new(seed),
            tokens: None,
            last_token_refill: now,
            last_tick: now,
            fifo_next_free: now,
            ge_bad: false,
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

        if cfg.ge_enabled.load(Ordering::Relaxed) {
            if self.ge_bad {
                if self.rng.permille(cfg.ge_p_bg_pm.load(Ordering::Relaxed)) {
                    self.ge_bad = false;
                }
            } else if self.rng.permille(cfg.ge_p_gb_pm.load(Ordering::Relaxed)) {
                self.ge_bad = true;
            }
        } else {
            self.ge_bad = false;
        }

        let period = cfg.cross_period_ms.load(Ordering::Relaxed);
        let active = cfg.cross_active_ms.load(Ordering::Relaxed);
        let cross_bps = cfg.cross_rate_bps.load(Ordering::Relaxed);
        let fifo_bps = cfg.fifo_rate_bps.load(Ordering::Relaxed);
        if period > 0 && active > 0 && cross_bps > 0 && fifo_bps > 0 {
            let phase = (now.saturating_duration_since(self.start_at).as_millis() as u64) % period;
            if phase < active {
                let ser = Duration::from_secs_f64((cross_bps as f64 * dt) / fifo_bps as f64);
                let depth = Duration::from_millis(cfg.fifo_depth_ms.load(Ordering::Relaxed).max(1));
                let start = self.fifo_next_free.max(now);
                if start.saturating_duration_since(now) < depth {
                    self.fifo_next_free = start + ser;
                }
            }
        }
    }

    fn process_packet(&mut self, cfg: &DirControl, n: usize, now: tokio::time::Instant) -> Option<tokio::time::Instant> {
        cfg.telemetry.pkts_in.fetch_add(1, Ordering::Relaxed);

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

        if cfg.ge_enabled.load(Ordering::Relaxed) {
            let loss_pm = if self.ge_bad {
                cfg.ge_bad_loss_pm.load(Ordering::Relaxed)
            } else {
                cfg.ge_good_loss_pm.load(Ordering::Relaxed)
            };
            if self.rng.permille(loss_pm) {
                cfg.telemetry.ge_drops.fetch_add(1, Ordering::Relaxed);
                return None;
            }
        }

        let base_delay = Duration::from_millis(cfg.one_way_delay_ms.load(Ordering::Relaxed));
        let jitter_max = cfg.jitter_ms.load(Ordering::Relaxed);
        let jitter = Duration::from_millis(self.rng.range(0, jitter_max));

        let idle_gap_ms = now.saturating_duration_since(self.last_pkt_at).as_millis() as u64;
        self.last_pkt_at = now;
        let drx_thresh = cfg.drx_idle_threshold_ms.load(Ordering::Relaxed);
        let drx_ms = cfg.drx_spike_ms.load(Ordering::Relaxed);
        let drx_pm = cfg.drx_spike_permille.load(Ordering::Relaxed);
        let drx_extra = if drx_thresh > 0 && idle_gap_ms >= drx_thresh && drx_ms > 0 && self.rng.permille(drx_pm) {
            Duration::from_millis(self.rng.range(drx_ms / 2, drx_ms))
        } else {
            Duration::ZERO
        };

        let mut deliver_at = after_fifo + base_delay + jitter + drx_extra;

        let hol_period = cfg.hol_period_ms.load(Ordering::Relaxed);
        let hol_stall = cfg.hol_stall_ms.load(Ordering::Relaxed);
        if hol_period > 0 && hol_stall > 0 {
            let next_start = *self.hol_next_start.get_or_insert_with(|| {
                let jittered = hol_period / 2 + self.rng.range(0, hol_period);
                now + Duration::from_millis(jittered)
            });
            if now >= next_start {
                let stall_dur = Duration::from_millis(self.rng.range(hol_stall * 7 / 10, hol_stall * 13 / 10));
                let rel = now + stall_dur;
                self.hol_release_at = Some(rel);
                self.hol_burst_seq = 0;
                let next_p = self.rng.range(hol_period * 8 / 10, hol_period * 12 / 10);
                self.hol_next_start = Some(rel + Duration::from_millis(next_p));
                cfg.telemetry.hol_bursts.fetch_add(1, Ordering::Relaxed);
            }
            if let Some(rel) = self.hol_release_at {
                if now < rel {
                    let clump = rel + base_delay + Duration::from_micros(u64::from(self.hol_burst_seq) * 200);
                    self.hol_burst_seq = self.hol_burst_seq.saturating_add(1);
                    if clump > deliver_at {
                        deliver_at = clump;
                    }
                } else {
                    self.hol_release_at = None;
                }
            }
        }

        let reord_pm = cfg.reorder_permille.load(Ordering::Relaxed);
        if self.rng.permille(reord_pm) {
            let min_ms = cfg.reorder_min_ms.load(Ordering::Relaxed);
            let max_ms = cfg.reorder_max_ms.load(Ordering::Relaxed).max(min_ms);
            cfg.telemetry.reordered_pkts.fetch_add(1, Ordering::Relaxed);
            Some(deliver_at + Duration::from_millis(self.rng.range(min_ms, max_ms)))
        } else {
            if deliver_at < self.last_normal_deliver_at {
                deliver_at = self.last_normal_deliver_at;
            }
            self.last_normal_deliver_at = deliver_at;
            Some(deliver_at)
        }
    }
}

async fn write_msg(send: &mut iroh::endpoint::SendStream, msg: &Msg) -> bool {
    send.write_all(&msg.encode()).await.is_ok()
}

async fn read_msg(recv: &mut iroh::endpoint::RecvStream) -> Option<Msg> {
    let mut len_buf = [0u8; 4];
    recv.read_exact(&mut len_buf).await.ok()?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > 1024 * 1024 {
        return None;
    }
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body).await.ok()?;
    Msg::decode(&body).ok()
}

fn pct(sorted: &[f64], p: usize) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() - 1) * p) / 100]
}

struct FullStackRig {
    viewer_ep: Endpoint,
    host_ep: Endpoint,
    tx_conn: Connection,
    rx_conn: Connection,
    video_tx: Arc<VideoTx>,
    want_key: Arc<AtomicBool>,
    output: Arc<OutputFence>,
    frame_queue: Arc<FrameQueue>,
    rx_event_tx: mpsc::UnboundedSender<RxEvent>,
    _viewer_ctrl_tx: mpsc::UnboundedSender<Msg>,
    pong_rtts_ms: Arc<Mutex<Vec<f64>>>,
    need_key_count: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl FullStackRig {
    async fn start(profile: Arc<ChannelProfile>, seed: u64, fps: u32, max_bps: f64) -> Self {
        let viewer_ep = Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .transport_config(net::transport_config())
            .bind()
            .await
            .unwrap();
        let host_ep = Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr("[::1]:0")
            .unwrap()
            .transport_config(net::transport_config())
            .alpns(vec![ALPN.to_vec()])
            .bind()
            .await
            .unwrap();

        let proxy_v4 = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let proxy_v6 = UdpSocket::bind("[::1]:0").await.unwrap();
        set_udp_buf_4m(&proxy_v4);
        set_udp_buf_4m(&proxy_v6);
        let addr = EndpointAddr::new(host_ep.id()).with_ip_addr(proxy_v4.local_addr().unwrap());
        let a = viewer_ep.bound_sockets()[0];
        let b = host_ep.bound_sockets()[0];

        let stop = Arc::new(AtomicBool::new(false));
        let stop_proxy = stop.clone();
        let proxy_task = tokio::spawn(async move {
            let now0 = tokio::time::Instant::now();
            let mut fwd_state = DirState::new(seed ^ 0xF00D, now0);
            let mut rev_state = DirState::new(seed ^ 0xBEEF, now0);
            let mut pending: VecDeque<(tokio::time::Instant, bool, Vec<u8>)> = VecDeque::new();
            let mut buf_v4 = [0u8; 65536];
            let mut buf_v6 = [0u8; 65536];
            let mut tick = tokio::time::interval(Duration::from_millis(10));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            while !stop_proxy.load(Ordering::Relaxed) {
                let due = pending.front().map(|(at, _, _)| *at);
                tokio::select! {
                    _ = tick.tick() => {
                        let now = tokio::time::Instant::now();
                        fwd_state.on_tick_10ms(&profile.fwd, now);
                        rev_state.on_tick_10ms(&profile.rev, now);
                    }
                    packet = proxy_v6.recv_from(&mut buf_v6) => {
                        let Ok((n, from)) = packet else { break };
                        if from != b || profile.blackout_both.load(Ordering::Relaxed) { continue; }
                        let now = tokio::time::Instant::now();
                        let Some(deliver_at) = fwd_state.process_packet(&profile.fwd, n, now) else { continue };
                        let pos = pending.iter().rposition(|(at, _, _)| *at <= deliver_at).map_or(0, |i| i + 1);
                        pending.insert(pos, (deliver_at, true, buf_v6[..n].to_vec()));
                    }
                    packet = proxy_v4.recv_from(&mut buf_v4) => {
                        let Ok((n, from)) = packet else { break };
                        if from != a || profile.blackout_both.load(Ordering::Relaxed) { continue; }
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

        let (rx_conn, tx_conn) = tokio::join!(viewer_ep.connect(addr, ALPN), async {
            host_ep.accept().await.unwrap().await.unwrap()
        });
        let rx_conn = rx_conn.unwrap();

        let want_key = Arc::new(AtomicBool::new(true));
        let output = Arc::new(OutputFence::default());
        let video_tx = VideoTx::start(tx_conn.clone(), fps, max_bps, want_key.clone(), output.clone());

        let (mut v_ctrl_send, mut v_ctrl_recv) = rx_conn.open_bi().await.unwrap();
        let _ = v_ctrl_send.set_priority(100);
        // QUIC bi-streams are lazy: send a priming Ping so the host's accept_bi() resolves.
        assert!(write_msg(&mut v_ctrl_send, &Msg::Ping { t_us: 0 }).await);
        let (mut h_ctrl_send, mut h_ctrl_recv) = tx_conn.accept_bi().await.unwrap();
        let _ = h_ctrl_send.set_priority(100);

        let (viewer_ctrl_tx, mut viewer_ctrl_rx) = mpsc::unbounded_channel::<Msg>();
        let (rx_event_tx, rx_event_rx) = mpsc::unbounded_channel::<RxEvent>();
        let frame_queue = Arc::new(FrameQueue::default());
        let rx_counters = Arc::new(Mutex::new(RxCounters::default()));
        let first_video = Arc::new(AtomicBool::new(false));
        let pong_rtts_ms = Arc::new(Mutex::new(Vec::new()));
        let pings_sent = Arc::new(Mutex::new(HashMap::<u64, Instant>::new()));
        let need_key_count = Arc::new(AtomicU64::new(0));

        // Viewer -> Host control writer.
        let pings_w = pings_sent.clone();
        let v_ctrl_writer = tokio::spawn(async move {
            while let Some(msg) = viewer_ctrl_rx.recv().await {
                if let Msg::Ping { t_us } = msg {
                    pings_w.lock().unwrap().insert(t_us, Instant::now());
                }
                if !write_msg(&mut v_ctrl_send, &msg).await {
                    break;
                }
            }
        });

        // Host control reader (handles NeedKey, Ping -> Pong).
        let vtx_c = video_tx.clone();
        let nk_cnt = need_key_count.clone();
        let h_ctrl_reader = tokio::spawn(async move {
            while let Some(msg) = read_msg(&mut h_ctrl_recv).await {
                match msg {
                    Msg::NeedKey { epoch } => {
                        nk_cnt.fetch_add(1, Ordering::Relaxed);
                        vtx_c.on_need_key(epoch);
                    }
                    Msg::Ping { t_us } => {
                        let _ = write_msg(&mut h_ctrl_send, &Msg::Pong { t_us }).await;
                    }
                    _ => {}
                }
            }
        });

        // Viewer control reader (handles Pong).
        let pings_r = pings_sent.clone();
        let rtts_r = pong_rtts_ms.clone();
        let v_ctrl_reader = tokio::spawn(async move {
            while let Some(msg) = read_msg(&mut v_ctrl_recv).await {
                if let Msg::Pong { t_us } = msg
                    && let Some(sent_at) = pings_r.lock().unwrap().remove(&t_us)
                {
                    rtts_r.lock().unwrap().push(sent_at.elapsed().as_secs_f64() * 1000.0);
                }
            }
        });

        // Viewer uni-stream reader for reliable STREAM_KEYFRAME delivery.
        let rx_uni = rx_conn.clone();
        let rx_ev_kf = rx_event_tx.clone();
        let v_uni_reader = tokio::spawn(async move {
            while let Ok(mut recv) = rx_uni.accept_uni().await {
                let mut tag = [0u8; 1];
                if recv.read_exact(&mut tag).await.is_err() {
                    continue;
                }
                if tag[0] == STREAM_KEYFRAME {
                    match read_keyframe_stream(&mut recv).await {
                        Ok((header, payload)) => {
                            let _ = rx_ev_kf.send(RxEvent::Keyframe { header, payload });
                        }
                        Err(epoch) => {
                            let _ = rx_ev_kf.send(RxEvent::RestartEpoch(epoch));
                        }
                    }
                }
            }
        });

        // Real production video_rx::run task.
        let vrx_task = tokio::spawn(video_rx::run(
            rx_conn.clone(),
            frame_queue.clone(),
            first_video,
            viewer_ctrl_tx.clone(),
            Some(rx_event_rx),
            rx_counters.clone(),
            None,
            None,
        ));

        // 10 Hz control-plane Ping heartbeat (detects control-plane starvation).
        let stop_ping = stop.clone();
        let ping_ctrl = viewer_ctrl_tx.clone();
        let ping_task = tokio::spawn(async move {
            let mut seq = 1u64;
            while !stop_ping.load(Ordering::Relaxed) {
                let _ = ping_ctrl.send(Msg::Ping { t_us: seq });
                seq += 1;
                sleep(Duration::from_millis(100)).await;
            }
        });

        Self {
            viewer_ep,
            host_ep,
            tx_conn,
            rx_conn,
            video_tx,
            want_key,
            output,
            frame_queue,
            rx_event_tx,
            _viewer_ctrl_tx: viewer_ctrl_tx,
            pong_rtts_ms,
            need_key_count,
            stop,
            tasks: vec![proxy_task, v_ctrl_writer, h_ctrl_reader, v_ctrl_reader, v_uni_reader, vrx_task, ping_task],
        }
    }

    fn encode_and_submit(&self, frame_idx: u32, is_burst: bool, host_us: u32) -> bool {
        self.encode_and_submit_with_size(frame_idx, is_burst, host_us, None)
    }

    fn encode_and_submit_with_size(
        &self,
        frame_idx: u32,
        is_burst: bool,
        host_us: u32,
        override_payload_bytes: Option<usize>,
    ) -> bool {
        let generation = self.output.generation();
        let Plan::Encode { chosen } = self.video_tx.plan() else {
            return false;
        };
        let key = self.want_key.swap(false, Ordering::AcqRel) || frame_idx == 0;
        let target_budget = ((u64::from(chosen) / (8 * 60)) as usize).max(512);
        let bytes = if let Some(sz) = override_payload_bytes {
            sz
        } else if key {
            (target_budget * 6).clamp(4_096, 220_000)
        } else if is_burst {
            (target_budget * 2).clamp(1_024, 90_000)
        } else {
            target_budget.clamp(512, 40_000)
        };
        let body = vec![(frame_idx & 0xff) as u8; bytes];
        let hdr = FrameHeader {
            key,
            hevc: false,
            yuv444: false,
            width: 1920,
            height: 1080,
            host_us,
        };
        matches!(self.video_tx.submit(generation, hdr, &body, target_budget, host_us, 1200), crate::video_tx::SubmitOutcome::Accepted(_))
    }

    async fn shutdown(self) {
        self.stop.store(true, Ordering::Relaxed);
        self.frame_queue.close();
        self.tx_conn.close(0u32.into(), b"done");
        self.rx_conn.close(0u32.into(), b"done");
        for t in self.tasks {
            t.abort();
        }
        self.viewer_ep.close().await;
        self.host_ep.close().await;
    }
}

fn spawn_decoder(
    fq: Arc<FrameQueue>,
    rx_ev: mpsc::UnboundedSender<RxEvent>,
    stall_ms: Arc<AtomicU64>,
) -> tokio::task::JoinHandle<Vec<(Instant, bool, usize)>> {
    tokio::task::spawn_blocking(move || {
        let mut decoded = Vec::new();
        let mut batch = Vec::new();
        while fq.take_wait_into(Duration::from_millis(50), &mut batch) {
            let s = stall_ms.swap(0, Ordering::AcqRel);
            if s > 0 {
                std::thread::sleep(Duration::from_millis(s));
            }
            for f in batch.drain(..) {
                let is_key = f.header.key;
                let len = f.data.len();
                decoded.push((Instant::now(), is_key, len));
            }
        }
        decoded
    })
}

// ---------------------------------------------------------------------------
// E2E-1: 5G Idle (8 s) -> Sudden 60 fps Burst Closed-Loop
// ---------------------------------------------------------------------------

#[test]
#[ignore = "hell-tier E2E-1: 5G 8s quiet desktop -> sudden 60fps burst full closed loop"]
fn e2e1_5g_idle_burst_closed_loop() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let profile = ChannelProfile::new(45); // 90 ms base RTT
        profile.fwd.set_fifo(25_000_000, 300);
        profile.fwd.set_ge(5, 250, 5, 60);
        profile.fwd.set_hol(700, 100);
        profile.fwd.set_drx(35, 90, 400);
        profile.rev.set_fifo(1_000_000, 150);
        profile.rev.set_ge(35, 35, 0, 1000);
        profile.rev.set_hol(120, 40);

        let rig = FullStackRig::start(profile.clone(), 2026, 60, 20_000_000.0).await;
        let stall = Arc::new(AtomicU64::new(0));
        let dec = spawn_decoder(rig.frame_queue.clone(), rig.rx_event_tx.clone(), stall);

        // Phase 1: 3 s active 60 fps warmup.
        let mut idx = 0u32;
        let mut p1_start = tokio::time::Instant::now();
        for step in 0..180u32 {
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            idx += 1;
            pace_frame(&mut p1_start, step).await;
        }
        let pre_idle_bps = rig.video_tx.bitrate();

        // Phase 2: 8 s quiet desktop (1 fps static keepalive).
        for _ in 0..8 {
            sleep(Duration::from_secs(1)).await;
            rig.encode_and_submit(idx, false, 4_000);
            idx += 1;
        }
        let post_idle_bps = rig.video_tx.bitrate();

        // Phase 3: 6 s sudden 60 fps burst (forces IDR on first frame of burst).
        rig.want_key.store(true, Ordering::Release);
        let pong_burst_start = rig.pong_rtts_ms.lock().unwrap().len();
        let burst_start = Instant::now();
        let mut p3_start = tokio::time::Instant::now();
        for b in 0..360u32 {
            rig.encode_and_submit(idx, b % 5 == 0, 4_000);
            idx += 1;
            pace_frame(&mut p3_start, b).await;
        }
        sleep(Duration::from_millis(300)).await;

        let all_rtts = rig.pong_rtts_ms.lock().unwrap().clone();
        let mut rtts = all_rtts[pong_burst_start.min(all_rtts.len())..].to_vec();
        rtts.sort_by(|a, b| a.total_cmp(b));
        let p95_ctrl = pct(&rtts, 95);
        let nk = rig.need_key_count.load(Ordering::Relaxed);
        let stats = rig.video_tx.take_stats();
        rig.shutdown().await;
        let decoded = dec.await.unwrap();

        let mut burst_fps = [0u32; 6];
        for (at, _, _) in &decoded {
            if *at >= burst_start {
                let s = at.duration_since(burst_start).as_secs() as usize;
                if s < 6 {
                    burst_fps[s] += 1;
                }
            }
        }
        let zero_secs = burst_fps.iter().filter(|&&f| f == 0).count();
        eprintln!(
            "[E2E-1] pre_idle={:.1}Mbps post_idle={:.1}Mbps burst_fps={:?} (0fps={}) ctrl_p95={:.1}ms (pongs={}) nk={nk} tx_frames={} skip_pm={} | fwd={}",
            pre_idle_bps / 1e6, post_idle_bps / 1e6, burst_fps, zero_secs, p95_ctrl, rtts.len(), stats.fps, stats.skipped_pm, profile.fwd.telemetry.summary()
        );
        assert!(rtts.len() >= 36, "E2E-1 too few Phase 3 control Pongs received: {} (need >= 36)", rtts.len());
        assert_eq!(zero_secs, 0, "E2E-1 post-idle burst stalled at 0 fps: {burst_fps:?}");
        assert!(burst_fps[0] + burst_fps[1] >= 25, "E2E-1 initial burst recovery too slow: {burst_fps:?}");
        assert!(burst_fps.iter().sum::<u32>() >= 120, "E2E-1 total burst decoded frames too low: {burst_fps:?}");
        assert!(p95_ctrl <= 600.0, "E2E-1 control-plane Pong p95 too high: {p95_ctrl:.1}ms");
    });
}

// ---------------------------------------------------------------------------
// E2E-2: Cascaded 48 KiB Policer + 800 ms Bufferbloat + Cross-Traffic
// ---------------------------------------------------------------------------

#[test]
#[ignore = "hell-tier E2E-2: cascaded policer + 800ms bufferbloat + cross-traffic closed loop"]
fn e2e2_bufferbloat_and_policer_standing_queue() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let profile = ChannelProfile::new(30); // 60 ms RTT
        profile.fwd.set_policer(16_000_000, 48 * 1024);
        profile.fwd.set_fifo(18_000_000, 800);
        profile.fwd.set_cross_traffic(5000, 2500, 10_000_000);

        let rig = FullStackRig::start(profile.clone(), 2026, 60, 25_000_000.0).await;
        let stall = Arc::new(AtomicU64::new(0));
        let dec = spawn_decoder(rig.frame_queue.clone(), rig.rx_event_tx.clone(), stall);

        let t0 = Instant::now();
        let mut phase_start = tokio::time::Instant::now();
        for idx in 0..600u32 {
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            pace_frame(&mut phase_start, idx).await;
        }
        sleep(Duration::from_millis(250)).await;

        let mut rtts = rig.pong_rtts_ms.lock().unwrap().clone();
        rtts.sort_by(|a, b| a.total_cmp(b));
        let p95_ctrl = pct(&rtts, 95);
        let max_q = profile.fwd.telemetry.max_queue_ms.load(Ordering::Relaxed);
        let nk = rig.need_key_count.load(Ordering::Relaxed);
        rig.shutdown().await;
        let decoded = dec.await.unwrap();
        let total_decoded = decoded.iter().filter(|(at, _, _)| *at >= t0).count();

        eprintln!(
            "[E2E-2] decoded={total_decoded}/600 ctrl_p95={p95_ctrl:.1}ms (pongs={}) max_q={max_q}ms need_keys={nk} | fwd={}",
            rtts.len(),
            profile.fwd.telemetry.summary()
        );
        assert!(total_decoded >= 220, "E2E-2 decoded too few frames: {total_decoded}/600");
        assert!(rtts.len() >= 60, "E2E-2 too few control Pongs received: {} (need >= 60)", rtts.len());
        assert!(p95_ctrl <= 450.0, "E2E-2 control-plane Pong starved: p95={p95_ctrl:.1}ms");
        assert!(max_q < 400, "E2E-2 bufferbloat queue too deep: {max_q}ms");
    });
}

// ---------------------------------------------------------------------------
// E2E-3: Mid-Stream RTT Shift Continuity Under Loss & Reordering
// ---------------------------------------------------------------------------

#[test]
#[ignore = "hell-tier E2E-3: mid-stream RTT shifts under GE loss and reordering"]
fn e2e3_rtt_shift_continuity_under_loss() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let profile = ChannelProfile::new(20); // 40 ms RTT
        profile.fwd.set_fifo(20_000_000, 250);
        profile.fwd.set_ge(20, 150, 4, 80); // ~3% GE loss
        profile.fwd.set_reorder(20, 10, 25);

        let rig = FullStackRig::start(profile.clone(), 2026, 60, 18_000_000.0).await;
        let stall = Arc::new(AtomicU64::new(0));
        let dec = spawn_decoder(rig.frame_queue.clone(), rig.rx_event_tx.clone(), stall);

        let t0 = Instant::now();
        let mut phase_start = tokio::time::Instant::now();
        for idx in 0..480u32 {
            // Trigger 2 mid-stream RTT shifts (at 2.5s and 5.0s).
            if idx == 150 {
                profile.set_both_delay_ms(48); // shift to 96 ms RTT
            } else if idx == 300 {
                profile.set_both_delay_ms(25); // shift back to 50 ms RTT
            }
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            pace_frame(&mut phase_start, idx).await;
        }
        sleep(Duration::from_millis(300)).await;

        let nk = rig.need_key_count.load(Ordering::Relaxed);
        rig.shutdown().await;
        let decoded = dec.await.unwrap();

        let mut per_sec = [0u32; 8];
        for (at, _, _) in &decoded {
            let s = at.duration_since(t0).as_secs() as usize;
            if s < 8 {
                per_sec[s] += 1;
            }
        }
        let zero_secs = per_sec.iter().filter(|&&f| f == 0).count();
        eprintln!(
            "[E2E-3] per_sec={per_sec:?} (0fps={zero_secs}) need_keys={nk} | fwd={}",
            profile.fwd.telemetry.summary()
        );
        assert_eq!(zero_secs, 0, "E2E-3 RTT shift caused 0-fps second: {per_sec:?}");
        assert!(decoded.len() >= 120, "E2E-3 too few frames decoded across RTT shifts: {}", decoded.len());
    });
}

// ---------------------------------------------------------------------------
// E2E-4: Slow Decoder Backpressure (FrameQueue Overflow) -> NeedKey Recovery
// ---------------------------------------------------------------------------

#[test]
#[ignore = "hell-tier E2E-4: decoder stall -> FrameQueue overflow -> STREAM_KEYFRAME recovery"]
fn e2e4_slow_decoder_backpressure_and_needkey_recovery() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let profile = ChannelProfile::new(40); // 80 ms RTT
        profile.fwd.set_fifo(20_000_000, 250);
        profile.fwd.set_ge(25, 25, 0, 1000); // 2.5% loss

        let rig = FullStackRig::start(profile.clone(), 2026, 60, 18_000_000.0).await;
        let stall = Arc::new(AtomicU64::new(0));
        let dec = spawn_decoder(rig.frame_queue.clone(), rig.rx_event_tx.clone(), stall.clone());

        let t0 = Instant::now();
        let mut phase_start = tokio::time::Instant::now();
        for idx in 0..420u32 {
            // Inject two 450 ms decoder freezes to overflow the 8-frame FrameQueue twice.
            if idx == 120 || idx == 260 {
                stall.store(450, Ordering::Release);
            }
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            pace_frame(&mut phase_start, idx).await;
        }
        sleep(Duration::from_millis(300)).await;

        let nk = rig.need_key_count.load(Ordering::Relaxed);
        rig.shutdown().await;
        let decoded = dec.await.unwrap();
        let last_2s = decoded
            .iter()
            .filter(|(at, _, _)| {
                let d = at.duration_since(t0);
                d >= Duration::from_secs(5) && d < Duration::from_secs(7)
            })
            .count();

        eprintln!(
            "[E2E-4] total_decoded={} last_2s={last_2s} need_keys={nk}",
            decoded.len()
        );
        assert!(nk >= 2, "E2E-4 decoder stalls should trigger >= 2 NeedKey recoveries (got {nk})");
        assert!(last_2s >= 40, "E2E-4 failed to resume smooth fps after recovery: last_2s={last_2s}");
    });
}

// ---------------------------------------------------------------------------
// E2E-5: Double Long Blackouts (2.0 s + 3.2 s) + Permanent RTT Shift Full-Stack
// ---------------------------------------------------------------------------

#[test]
#[ignore = "hell-tier E2E-5: 2.0s + 3.2s blackouts + permanent +75ms RTT shift full closed loop"]
fn e2e5_long_blackout_and_permanent_rtt_shift_e2e() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let profile = ChannelProfile::new(10); // 20 ms RTT
        profile.fwd.set_fifo(25_000_000, 250);

        let rig = FullStackRig::start(profile.clone(), 2026, 60, 20_000_000.0).await;
        let stall = Arc::new(AtomicU64::new(0));
        let dec = spawn_decoder(rig.frame_queue.clone(), rig.rx_event_tx.clone(), stall);

        let mut idx = 0u32;
        // 0..3s: Warm 20 ms / 25 Mbps.
        let mut p1_start = tokio::time::Instant::now();
        for step in 0..180u32 {
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            idx += 1;
            pace_frame(&mut p1_start, step).await;
        }

        // 2.0 s total blackout (keep submitting frames) -> permanent shift to 96 ms RTT / 14 Mbps + 2% GE loss.
        profile.blackout_both.store(true, Ordering::Relaxed);
        let mut bo1_start = tokio::time::Instant::now();
        for step in 0..120u32 {
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            idx += 1;
            pace_frame(&mut bo1_start, step).await;
        }
        profile.set_both_delay_ms(48);
        profile.fwd.set_fifo(14_000_000, 250);
        profile.fwd.set_ge(10, 150, 5, 60);
        profile.blackout_both.store(false, Ordering::Relaxed);

        // Run 11 s so the permanent RTT shift steady-state window spans past BBRv3's 10 s MIN_RTT_FILTER_LEN.
        let phase2_start = Instant::now();
        let mut p2_start = tokio::time::Instant::now();
        for step in 0..660u32 {
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            idx += 1;
            pace_frame(&mut p2_start, step).await;
        }

        // 3.2 s Persistent Congestion blackout (keep submitting frames) -> recover 45 ms / 20 Mbps.
        profile.blackout_both.store(true, Ordering::Relaxed);
        let mut bo2_start = tokio::time::Instant::now();
        for step in 0..192u32 {
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            idx += 1;
            pace_frame(&mut bo2_start, step).await;
        }
        profile.set_both_delay_ms(22);
        profile.fwd.set_fifo(20_000_000, 250);
        profile.fwd.set_ge(10, 10, 0, 1000);
        profile.blackout_both.store(false, Ordering::Relaxed);

        let phase3_start = Instant::now();
        let mut p3_start = tokio::time::Instant::now();
        for step in 0..240u32 {
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            idx += 1;
            pace_frame(&mut p3_start, step).await;
        }
        sleep(Duration::from_millis(300)).await;

        let nk = rig.need_key_count.load(Ordering::Relaxed);
        rig.shutdown().await;
        let decoded = dec.await.unwrap();

        let mut p2_fps = [0u32; 11];
        let mut p3_fps = [0u32; 4];
        for (at, _, _) in &decoded {
            if *at >= phase3_start {
                let s = at.duration_since(phase3_start).as_secs() as usize;
                if s < 4 { p3_fps[s] += 1; }
            } else if *at >= phase2_start {
                let s = at.duration_since(phase2_start).as_secs() as usize;
                if s < 11 { p2_fps[s] += 1; }
            }
        }
        eprintln!(
            "[E2E-5] post_2s_96ms_fps={p2_fps:?} post_3.2s_45ms_fps={p3_fps:?} need_keys={nk} | fwd={}",
            profile.fwd.telemetry.summary()
        );
        assert!(
            p2_fps[6..11].iter().filter(|&&f| f > 0).count() >= 4 && p2_fps[6..11].iter().sum::<u32>() >= 50,
            "E2E-5 failed to reach steady state after 2s blackout + permanent RTT shift: {p2_fps:?}"
        );
        assert!(p3_fps[2] + p3_fps[3] >= 40, "E2E-5 failed to recover after 3.2s PC blackout: {p3_fps:?}");
    });
}

// ---------------------------------------------------------------------------
// E2E-6: Quiet Idle (10 s) -> 10 Mbps High-Motion Ramp-Up & Bitrate Utilization
// ---------------------------------------------------------------------------

#[test]
#[ignore = "hell-tier E2E-6: quiet idle BBR app_limited retention + 10 Mbps utilization ramp-up"]
fn e2e6_quiet_idle_rampup_and_utilization() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let profile = ChannelProfile::new(20); // 40 ms RTT (cellular relay baseline)
        profile.fwd.set_fifo(10_000_000, 200);

        let rig = FullStackRig::start(profile.clone(), 2026, 60, 15_000_000.0).await;
        let stall = Arc::new(AtomicU64::new(0));
        let dec = spawn_decoder(rig.frame_queue.clone(), rig.rx_event_tx.clone(), stall);

        let mut idx = 0u32;
        // Phase 1: 3 s active 60 fps warmup to establish ~10 Mbps BBR estimate.
        let mut p1_start = tokio::time::Instant::now();
        for step in 0..180u32 {
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            idx += 1;
            pace_frame(&mut p1_start, step).await;
        }
        let pre_idle_bps = rig.video_tx.bitrate();

        // Phase 2: 10 s quiet desktop (1 fps static keepalive) — BBRv3 must stay app_limited and not decay to 0.2 Mbps.
        for _ in 0..10 {
            sleep(Duration::from_secs(1)).await;
            rig.encode_and_submit(idx, false, 4_000);
            idx += 1;
        }
        let post_idle_bps = rig.video_tx.bitrate();

        // Phase 3: 8 s high-motion 60 fps burst — must reach healthy delivered throughput (>= 6 Mbps on 10 Mbps link) with 0 zero-fps seconds.
        rig.want_key.store(true, Ordering::Release);
        let burst_start = Instant::now();
        let mut p3_start = tokio::time::Instant::now();
        for b in 0..480u32 {
            rig.encode_and_submit(idx, b % 4 == 0, 4_000);
            idx += 1;
            pace_frame(&mut p3_start, b).await;
        }
        let end_bps = rig.video_tx.bitrate();
        sleep(Duration::from_millis(300)).await;

        rig.shutdown().await;
        let decoded = dec.await.unwrap();
        let mut burst_fps = [0u32; 8];
        let mut burst_bytes = 0u64;
        for (at, _, len) in &decoded {
            if *at >= burst_start {
                let s = at.duration_since(burst_start).as_secs() as usize;
                if s < 8 {
                    burst_fps[s] += 1;
                    burst_bytes += *len as u64;
                }
            }
        }
        let delivered_mbps = (burst_bytes as f64 * 8.0) / (8.0 * 1_000_000.0);
        let zero_secs = burst_fps.iter().filter(|&&f| f == 0).count();
        eprintln!(
            "[E2E-6] pre_idle={:.2}Mbps post_idle={:.2}Mbps delivered={delivered_mbps:.2}Mbps end_rate={:.2}Mbps burst_fps={burst_fps:?} (0fps={zero_secs}) | fwd={}",
            pre_idle_bps / 1e6,
            post_idle_bps / 1e6,
            end_bps / 1e6,
            profile.fwd.telemetry.summary()
        );
        assert!(
            post_idle_bps >= 3_500_000.0,
            "E2E-6 BBR collapsed during 10s quiet idle: pre={:.2}Mbps post={:.2}Mbps",
            pre_idle_bps / 1e6,
            post_idle_bps / 1e6
        );
        assert!(
            delivered_mbps >= 6.0,
            "E2E-6 high-motion delivered throughput too low on 10 Mbps link: delivered={delivered_mbps:.2}Mbps"
        );
        assert_eq!(zero_secs, 0, "E2E-6 had 0-fps second during ramp-up: {burst_fps:?}");
    });
}

// ---------------------------------------------------------------------------
// E2E-7: 2 Mbps Unbuffered Policer Safety Gate (Control-Plane + 0-fps)
// ---------------------------------------------------------------------------

#[test]
#[ignore = "hell-tier E2E-7: 2 Mbps unbuffered policer safety gate"]
fn e2e7_2mbps_unbuffered_policer_safety() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let profile = ChannelProfile::new(20); // 40 ms RTT
        profile.fwd.set_policer(2_000_000, 12 * 1024);

        let rig = FullStackRig::start(profile.clone(), 2026, 60, 15_000_000.0).await;
        let stall = Arc::new(AtomicU64::new(0));
        let dec = spawn_decoder(rig.frame_queue.clone(), rig.rx_event_tx.clone(), stall);

        let t0 = Instant::now();
        let mut phase_start = tokio::time::Instant::now();
        let mut steady_start = 0usize;
        for idx in 0..480u32 {
            if idx == 120 {
                steady_start = rig.pong_rtts_ms.lock().unwrap().len();
            }
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            pace_frame(&mut phase_start, idx).await;
        }
        let end_bps = rig.video_tx.bitrate();
        sleep(Duration::from_millis(250)).await;

        let all_rtts = rig.pong_rtts_ms.lock().unwrap().clone();
        let mut cold_rtts = all_rtts[..steady_start.min(all_rtts.len())].to_vec();
        let mut steady_rtts = all_rtts[steady_start.min(all_rtts.len())..].to_vec();
        cold_rtts.sort_by(|a, b| a.total_cmp(b));
        steady_rtts.sort_by(|a, b| a.total_cmp(b));
        let p95_cold = pct(&cold_rtts, 95);
        let p50_ctrl = pct(&steady_rtts, 50);
        let p95_ctrl = pct(&steady_rtts, 95);
        rig.shutdown().await;
        let decoded = dec.await.unwrap();

        let mut per_sec = [0u32; 8];
        for (at, _, _) in &decoded {
            let s = at.duration_since(t0).as_secs() as usize;
            if s < 8 {
                per_sec[s] += 1;
            }
        }
        let steady_zero_secs = per_sec[2..8].iter().filter(|&&f| f == 0).count();
        eprintln!(
            "[E2E-7] end={:.2}Mbps per_sec={per_sec:?} steady_0fps={steady_zero_secs} steady_p50={p50_ctrl:.1}ms steady_p95={p95_ctrl:.1}ms (n={}) cold_p95={p95_cold:.1}ms (n={}) | fwd={}",
            end_bps / 1e6,
            steady_rtts.len(),
            cold_rtts.len(),
            profile.fwd.telemetry.summary()
        );
        assert!(steady_rtts.len() >= 36, "E2E-7 too few steady control Pongs: {} (need >= 36)", steady_rtts.len());
        assert!(p50_ctrl <= 120.0, "E2E-7 steady control-plane Pong p50 too high under 2 Mbps policer: {p50_ctrl:.1}ms");
        assert!(p95_ctrl <= 350.0, "E2E-7 steady control-plane Pong p95 too high under 2 Mbps policer: {p95_ctrl:.1}ms");
        assert_eq!(steady_zero_secs, 0, "E2E-7 had 0-fps second under 2 Mbps policer: {per_sec:?}");
        assert!(decoded.len() >= 120, "E2E-7 too few frames decoded: {}", decoded.len());
    });
}

// ---------------------------------------------------------------------------
// E2E-8: Mega-Frame Overshoot Regression (500-750 KB non-keyframe on 15 Mbps)
// ---------------------------------------------------------------------------

#[test]
#[ignore = "hell-tier E2E-8: sustained 500-750 KB non-keyframe overshoot on 15 Mbps / 45 ms RTT FIFO"]
fn e2e8_megaframe_overshoot_regression() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let profile = ChannelProfile::new(22); // ~44 ms RTT
        profile.fwd.set_fifo(15_000_000, 250);

        let rig = FullStackRig::start(profile.clone(), 2026, 60, 15_000_000.0).await;
        let stall = Arc::new(AtomicU64::new(0));
        let dec = spawn_decoder(rig.frame_queue.clone(), rig.rx_event_tx.clone(), stall);

        // Phase 1: 2 s normal warmup.
        let mut idx = 0u32;
        let mut p1_start = tokio::time::Instant::now();
        for step in 0..120u32 {
            rig.encode_and_submit(idx, idx % 6 == 0, 4_000);
            idx += 1;
            pace_frame(&mut p1_start, step).await;
        }
        // Reset per-second tx stats before Phase 2.
        let _ = rig.video_tx.take_stats();

        // Phase 2: 8 s sustained 500-750 KB non-keyframe overshoot.
        let pong_p2_start = rig.pong_rtts_ms.lock().unwrap().len();
        let p2_wall = Instant::now();
        let mut p2_start = tokio::time::Instant::now();
        for b in 0..480u32 {
            let sz = 500_000 + ((b as usize * 50_000) % 250_001);
            rig.encode_and_submit_with_size(idx, false, 4_000, Some(sz));
            idx += 1;
            pace_frame(&mut p2_start, b).await;
        }
        sleep(Duration::from_millis(300)).await;

        let all_rtts = rig.pong_rtts_ms.lock().unwrap().clone();
        let mut p2_rtts = all_rtts[pong_p2_start.min(all_rtts.len())..].to_vec();
        p2_rtts.sort_by(|a, b| a.total_cmp(b));
        let p95_ctrl = pct(&p2_rtts, 95);
        let max_q = profile.fwd.telemetry.max_queue_ms.load(Ordering::Relaxed);
        let stats = rig.video_tx.take_stats();
        rig.shutdown().await;
        let decoded = dec.await.unwrap();

        let mut p2_fps = [0u32; 8];
        for (at, _, _) in &decoded {
            if *at >= p2_wall {
                let s = at.duration_since(p2_wall).as_secs() as usize;
                if s < 8 {
                    p2_fps[s] += 1;
                }
            }
        }
        let zero_secs = p2_fps.iter().filter(|&&f| f == 0).count();
        eprintln!(
            "[E2E-8] p2_fps={p2_fps:?} (0fps={zero_secs}) max_q={max_q}ms skipped_pm={} p2_ctrl_p95={p95_ctrl:.1}ms (pongs={}) | fwd={}",
            stats.skipped_pm,
            p2_rtts.len(),
            profile.fwd.telemetry.summary()
        );
        assert!(p2_rtts.len() >= 48, "E2E-8 too few Phase 2 control Pongs: {} (need >= 48)", p2_rtts.len());
        assert!(p95_ctrl <= 1000.0, "E2E-8 control-plane Pong p95 starved: {p95_ctrl:.1}ms");
        assert!(p2_fps.iter().sum::<u32>() >= 16, "E2E-8 mega-frame overshoot wedged video delivery: {p2_fps:?}");
    });
}

// E2E-9: a single post-idle VBV overshoot, not E2E-8's sustained overproduction.
#[test]
#[ignore = "hell-tier E2E-9: warm and app-limited LAN static-to-motion continuity"]
fn e2e9_static_to_motion_burst() {
    #[cfg(windows)]
    let _timer = HighResTimer::acquire();
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(async {
        const BURST: usize = 500_000;
        let mut results = Vec::new();
        // Independent connections: a lightly used path must not inherit the warm path's estimate.
        for (name, warm_bytes) in [("warm", None), ("light", Some(3_000))] {
            let profile = ChannelProfile::new(1);
            profile.fwd.set_fifo(200_000_000, 80);
            let rig = FullStackRig::start(profile, 2026, 60, 20_000_000.0).await;
            let dec = spawn_decoder(rig.frame_queue.clone(), rig.rx_event_tx.clone(), Arc::new(AtomicU64::new(0)));
            let mut phase = tokio::time::Instant::now();
            for i in 0..180 {
                rig.encode_and_submit_with_size(i, false, 4_000, warm_bytes);
                pace_frame(&mut phase, i).await;
            }
            sleep(Duration::from_millis(80)).await;
            assert!(rig.encode_and_submit_with_size(180, false, 4_000, Some(512))); // final static refine
            sleep(Duration::from_secs(2)).await;
            let (bw, _, rtt) = net::pacing_path(&rig.tx_conn);
            let bw = bw.expect("expected a native LAN estimate after warmup");
            assert!(if warm_bytes.is_some() { bw < 20_000_000 } else { bw > 25_000_000 },
                "E2E-9 {name}: required pre-burst bandwidth regime was not established: {bw} bps");
            let _ = rig.video_tx.take_stats();
            let start = Instant::now();
            let mut phase = tokio::time::Instant::from_std(start);
            let mut skipped = 0u32;
            let mut path = Vec::new();
            for i in 0..60 {
                if !rig.encode_and_submit_with_size(181 + i, false, 4_000, (i == 0).then_some(BURST)) {
                    skipped += 1;
                }
                if i < 7 {
                    let (cwnd, bw, _, _) = net::path_congestion(&rig.tx_conn).unwrap();
                    path.push((start.elapsed().as_millis(), cwnd / 1000, bw.unwrap_or(0) / 1_000_000,
                        (net::SEND_BUFFER - rig.tx_conn.datagram_send_buffer_space()) / 1000));
                }
                pace_frame(&mut phase, i).await;
            }
            let stats = rig.video_tx.take_stats();
            rig.shutdown().await;
            let decoded = dec.await.unwrap();
            let half = start + Duration::from_millis(500);
            let mut last = start;
            let mut max_gap = Duration::ZERO;
            let first_second: Vec<_> = decoded.iter()
                .filter(|(at, _, _)| *at >= start && *at < start + Duration::from_secs(1)).collect();
            for &&(at, _, _) in &first_second {
                if at >= half { break; }
                max_gap = max_gap.max(at - last);
                last = at;
            }
            max_gap = max_gap.max(half - last); // include startup and the empty tail of the window
            let fps = first_second.len();
            let burst_ms = first_second.first().map(|f| (f.0 - start).as_secs_f64() * 1000.0);
            let burst_first = first_second.first().is_some_and(|&&(_, key, len)| !key && len == BURST);
            eprintln!("[E2E-9 {name}] native_pre={bw:?}bps rtt={rtt:.1}ms first_ms={burst_ms:.1?} max_gap_ms={:.1} skipped={skipped}/60 first_second={fps} burst_P_first={burst_first} (ms,cwnd_KB,bw_Mbps,q_KB)={path:?}", max_gap.as_secs_f64() * 1000.0);
            assert_eq!(stats.skipped_pm, (1000 * skipped / 60) as u16, "unaccounted submit rejection");
            results.push((name, max_gap, fps, burst_first));
        }
        for (name, gap, fps, burst_first) in results {
            assert!(burst_first, "E2E-9 {name}: first delivered frame was not the 500 KB P-frame");
            assert!(gap <= Duration::from_millis(50), "E2E-9 {name}: max gap {gap:?} > three 60 Hz frame periods");
            assert!(fps >= 57, "E2E-9 {name}: {fps}/60 decoded in first second, need 57");
        }
    });
}
