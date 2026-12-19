//! The QUIC congestion controller: BBR, with a floor under its window and
//! pacing rate taken from the video bitrate the sender has chosen.
//!
//! On a still screen almost nothing is sent. BBR then forgets its bandwidth
//! estimate (it keeps the best rate of its last two probing cycles, a few
//! seconds) and its window falls to 4 packets; every 5 s it also cuts the
//! window to 4 packets on purpose to measure the round trip again
//! (ProbeRTT). Measured on a test laptop 2026-11-06: after 18 s of still screen
//! the window was 5 KB and the estimate 0.1 Mbps, the first frames took
//! seconds to leave, the input round trip reached 1.3-2.7 s and the video
//! rate needed about 8 s to recover.
//!
//! The video rate controller (`rc_stream::rate`) already judges from the
//! viewer's acks what the link carries, so the transport only has to stop
//! that rate from being held back: it may always keep the chosen rate's worth
//! of data in flight for the minimum round trip plus `SLACK`. A link slower
//! than the chosen rate still fills this window; the sender then sees its
//! queue grow and the rate controller cuts. Where BBR allows more, BBR's
//! window applies, up to `ceiling`.
//!
//! The ceiling: on WiFi, noq's BBRv3 let its window grow by every byte acked,
//! about 1 MB/s at 8 Mbps of video, to 20-50 MB within a minute (every
//! test laptop session since P1-1; on loopback it stayed at the floor). A
//! window that size lets a WiFi stall fill the radio's queues instead of
//! our own short send queue, which is what skips stale frames.
//!
//! The floor itself is held to what the path has shown it carries. On a
//! phone hotspot (2026-11-23) the chosen rate climbed to 42.4 Mbps on a still
//! screen while the link carried 2-7 Mbps; its floor of 600-700 KB filled the
//! carrier's queue instead of ours (round trips of 0.3-0.9 s, and 16 s on a
//! path whose first round trip, 920 ms, was measured inside such a queue),
//! and a relay path opened mid-session got 1.8 MB at an estimate of 0.2 Mbps.
//! So the floor's rate stays under `OVER_ESTIMATE` times the best bandwidth
//! estimate the path has shown, lowered by an eighth at every loss (a still
//! screen makes BBR forget its estimate but loses nothing), and its round
//! trip under `MAX_FLOOR_RTT`.

use std::{
    any::Any,
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use noq_proto::{
    RttEstimator,
    congestion::{Bbr3Config, Controller, ControllerFactory, ControllerMetrics},
};

/// Extra time's worth of data allowed in flight above the minimum round trip.
/// Home WiFi stalls for 40-90 ms every few seconds (phase 0); the window
/// should carry the stream through such a stall.
const SLACK: Duration = Duration::from_millis(80);
/// Round trip assumed before the first ack.
const FIRST_RTT: Duration = Duration::from_millis(100);
const MAX_SEND_QUANTUM: u64 = 64 * 1024;
/// Floor for every connection, in bytes per second (2 Mbps). The viewer only
/// sends acks, reports and input, but those collapse the same way: after a
/// still screen its acks queued behind a crawling BBR, frames timed out on
/// the host and the video rate was cut to a fifth (test laptop 2026-11-06).
const MIN_RATE: u64 = 250_000;
/// The floor's rate over the path's bandwidth estimate: BBR's own probing gain.
const OVER_ESTIMATE: f64 = 1.25;
/// Longest minimum round trip the floor is sized for. 400 ms covers genuine
/// cross-border direct/relay links (200-380 ms) with >= 1 full BDP while still
/// capping 920 ms+ queue-inflated initial RTTs on cellular hotspots.
const MAX_FLOOR_RTT: Duration = Duration::from_millis(400);
/// Sliding window for `min_rtt` so a path shift (e.g. direct -> relay or a
/// cross-border reroute >25% higher) ages out the old baseline instead of
/// permanently locking `is_congested()` true and shrinking `ceiling()`. Not
/// shorter: a hotspot can queue for over 10 s, and a queued RTT must not
/// become the new minimum or queueing stops counting as congestion.
const MIN_RTT_WINDOW: Duration = Duration::from_secs(30);
/// Bucket granularity for `MinRttWindow` (at most 31 buckets in flight).
const MIN_RTT_BUCKET: Duration = Duration::from_secs(1);
/// Queueing delay below `max(min_rtt / 4, 25 ms)` indicates loss is random link
/// drop (e.g. cross-border UDP) rather than a full bottleneck queue (hotspot).
const QUEUE_DELAY_FLOOR: Duration = Duration::from_millis(25);
/// Highest random loss rate compensated in the floor/pacing multiplier (~1.43x).
const MAX_COMPENSATED_LOSS: f64 = 0.30;
/// Above this loss rate, treat even flat-RTT loss as a policed bottleneck and back off.
const MAX_RANDOM_LOSS: f64 = 0.35;
/// Sliding byte window size before halving acked/lost counters.
const LOSS_WINDOW_MAX_BYTES: u64 = 256 * 1024;
/// Minimum observed bytes before applying loss compensation.
const LOSS_WINDOW_MIN_BYTES: u64 = 16 * 1024;

/// Pacing floor over the chosen rate, in percent; 0 turns the floor off.
static PACING_PCT: AtomicU64 = AtomicU64::new(400);

fn pacing_pct(gain: f64) -> u64 {
    (gain.max(0.0) * 100.0) as u64
}

/// Pacing floor as a multiple of the chosen rate (0 = no floor at all, plain BBR).
pub fn set_pacing_gain(gain: f64) {
    PACING_PCT.store(pacing_pct(gain), Ordering::Relaxed);
}

/// Per-connection video bitrate floor (bytes/s) shared between the video sender
/// and its QUIC congestion controller.
#[derive(Clone, Debug, Default)]
pub struct Floor(Arc<AtomicU64>);

impl Floor {
    pub fn new() -> Self {
        Self(Arc::new(AtomicU64::new(0)))
    }

    /// Sets the floor from the chosen video bitrate and the FEC share in percent.
    pub fn set(&self, bitrate_bps: f64, fec_pct: u32) {
        let bytes = bitrate_bps / 8.0 * (1.0 + fec_pct as f64 / 100.0);
        self.0.store(bytes.max(0.0) as u64, Ordering::Relaxed);
    }

    pub fn clear(&self) {
        self.0.store(0, Ordering::Relaxed);
    }
}

pub fn factory() -> Arc<Factory> {
    factory_with_floor(Floor::new())
}

pub fn factory_with_floor(floor: Floor) -> Arc<Factory> {
    Arc::new(Factory { inner: Arc::new(Bbr3Config::default()), floor, pacing_pct: None })
}

pub(crate) fn factory_with_pacing_gain(gain: f64) -> Arc<Factory> {
    Arc::new(Factory { inner: Arc::new(Bbr3Config::default()), floor: Floor::new(), pacing_pct: Some(pacing_pct(gain)) })
}

pub struct Factory {
    inner: Arc<Bbr3Config>,
    floor: Floor,
    pacing_pct: Option<u64>,
}

impl ControllerFactory for Factory {
    fn build(self: Arc<Self>, now: Instant, current_mtu: u16) -> Box<dyn Controller> {
        Box::new(Floored {
            inner: self.inner.clone().build(now, current_mtu),
            floor: self.floor.clone(),
            pacing_pct: self.pacing_pct,
            min_rtt: None,
            min_rtt_window: MinRttWindow::default(),
            latest_rtt: None,
            best_bits: 0,
            acked_bytes: 0,
            lost_bytes: 0,
        })
    }
}

/// 1-second bucketed sliding minimum RTT over [`MIN_RTT_WINDOW`].
#[derive(Debug, Clone, Default)]
struct MinRttWindow {
    buckets: VecDeque<(Instant, Duration)>,
    current: Option<Duration>,
}

impl MinRttWindow {
    fn observe(&mut self, now: Instant, sample: Duration) -> Duration {
        let mut expired_min = false;
        while let Some(&(t, d)) = self.buckets.front() {
            if now.saturating_duration_since(t) > MIN_RTT_WINDOW {
                self.buckets.pop_front();
                if self.current.is_some_and(|cur| d <= cur) {
                    expired_min = true;
                }
            } else {
                break;
            }
        }
        if let Some(last) = self.buckets.back_mut()
            && now.saturating_duration_since(last.0) < MIN_RTT_BUCKET
        {
            if sample < last.1 {
                last.1 = sample;
            }
        } else {
            self.buckets.push_back((now, sample));
        }
        let min = if expired_min {
            self.buckets.iter().map(|&(_, d)| d).min().unwrap_or(sample)
        } else {
            self.current.map_or(sample, |cur| cur.min(sample))
        };
        self.current = Some(min);
        min
    }
}

#[derive(Debug)]
struct Floored {
    inner: Box<dyn Controller>,
    floor: Floor,
    pacing_pct: Option<u64>,
    min_rtt: Option<Duration>,
    min_rtt_window: MinRttWindow,
    latest_rtt: Option<Duration>,
    /// Highest bandwidth estimate (bits/s) seen, lowered on real congestion.
    best_bits: u64,
    /// Decayed window of acknowledged bytes for random-loss estimation.
    acked_bytes: u64,
    /// Decayed window of lost bytes for random-loss estimation.
    lost_bytes: u64,
}

impl Floored {
    fn estimate(&self) -> u64 {
        self.inner.metrics().bandwidth_estimate.unwrap_or(0)
    }

    fn observe_rtt(&mut self, now: Instant, sample: Duration) {
        self.min_rtt = Some(self.min_rtt_window.observe(now, sample));
        self.latest_rtt = Some(sample);
    }

    fn decay_loss_window(&mut self) {
        while self.acked_bytes.saturating_add(self.lost_bytes) > LOSS_WINDOW_MAX_BYTES {
            self.acked_bytes >>= 1;
            self.lost_bytes >>= 1;
        }
    }

    fn loss_rate(&self) -> f64 {
        let total = self.acked_bytes.saturating_add(self.lost_bytes);
        if total < LOSS_WINDOW_MIN_BYTES {
            return 0.0;
        }
        self.lost_bytes as f64 / total as f64
    }

    /// True when RTT shows a standing queue (or before the first ACK).
    fn is_congested(&self) -> bool {
        let (Some(min), Some(latest)) = (self.min_rtt, self.latest_rtt) else {
            return true;
        };
        let queue_delay = latest.saturating_sub(min);
        let threshold = (min / 4).max(QUEUE_DELAY_FLOOR);
        queue_delay > threshold
    }

    /// Wire-rate multiplier (`1 / (1 - loss)`) applied only during uncongested random loss.
    fn random_loss_gain(&self) -> f64 {
        if self.is_congested() {
            return 1.0;
        }
        let loss = self.loss_rate();
        if loss <= 0.0 || loss > MAX_RANDOM_LOSS {
            return 1.0;
        }
        1.0 / (1.0 - loss.min(MAX_COMPENSATED_LOSS))
    }

    /// (window bytes, pacing bytes/s) the chosen video rate needs.
    fn floor(&self) -> (u64, u64) {
        let pct = self.pacing_pct.unwrap_or_else(|| PACING_PCT.load(Ordering::Relaxed));
        if pct == 0 {
            return (0, 0);
        }
        let comp = self.random_loss_gain();
        let chosen = self.floor.0.load(Ordering::Relaxed).max(MIN_RATE);
        let target = if comp > 1.0 { (chosen as f64 * comp) as u64 } else { chosen };
        let shown = (self.best_bits.max(self.estimate()) as f64 / 8.0 * OVER_ESTIMATE * comp) as u64;
        let rate = target.min(shown.max(MIN_RATE));
        let pacing = (rate as u128 * pct as u128 / 100) as u64;
        let t = self.min_rtt.unwrap_or(FIRST_RTT).min(MAX_FLOOR_RTT) + SLACK;
        ((rate as f64 * t.as_secs_f64()) as u64, pacing)
    }

    /// Most of BBR's own window that is kept: its bandwidth estimate for
    /// twice the minimum round trip (BBR's normal window), or for the minimum
    /// round trip plus `SLACK` (as the floor), whichever is longer. Not tied
    /// to the chosen rate: on a phone hotspot (2026-11-24) the round trip
    /// under load was 50-400 ms against a minimum of 24 ms, and a window of
    /// the chosen rate for the minimum plus `SLACK` (26 KB) let through 0.7
    /// Mbps, which looked like a slow link and cut the rate to the minimum.
    fn ceiling(&self) -> u64 {
        let Some(bits) = self.inner.metrics().bandwidth_estimate else { return u64::MAX };
        let rtt = self.min_rtt.unwrap_or(FIRST_RTT);
        let t = (rtt * 2).max(rtt + SLACK);
        (bits as f64 / 8.0 * t.as_secs_f64()) as u64
    }

    fn capped_window(&self) -> u64 {
        self.inner.window().min(self.ceiling()).max(self.floor().0)
    }
}

impl Controller for Floored {
    fn on_sent(&mut self, now: Instant, bytes: u64, largest_pn: u64) {
        self.inner.on_sent(now, bytes, largest_pn)
    }

    fn on_packet_sent(&mut self, now: Instant, bytes: u16, pn: u64) {
        self.inner.on_packet_sent(now, bytes, pn)
    }

    fn on_cwnd_limited(&mut self) {
        self.inner.on_cwnd_limited()
    }

    fn on_ack(&mut self, now: Instant, sent: Instant, bytes: u64, pn: u64, app_limited: bool, rtt: &RttEstimator) {
        self.observe_rtt(now, rtt.get());
        self.acked_bytes = self.acked_bytes.saturating_add(bytes);
        self.decay_loss_window();
        self.inner.on_ack(now, sent, bytes, pn, app_limited, rtt);
        self.best_bits = self.best_bits.max(self.estimate());
    }

    fn on_end_acks(&mut self, now: Instant, in_flight: u64, app_limited: bool, largest: Option<u64>) {
        self.inner.on_end_acks(now, in_flight, app_limited, largest)
    }

    fn on_congestion_event(
        &mut self,
        now: Instant,
        sent: Instant,
        persistent: bool,
        is_ecn: bool,
        lost_bytes: u64,
        largest_lost_pn: u64,
    ) {
        self.inner.on_congestion_event(now, sent, persistent, is_ecn, lost_bytes, largest_lost_pn);
        self.lost_bytes = self.lost_bytes.saturating_add(lost_bytes);
        self.decay_loss_window();
        // Only lower best_bits on genuine congestion (queue buildup, ECN, persistent loss,
        // or extreme loss rate suggesting a zero-buffer policer). Flat-RTT random loss keeps
        // best_bits intact so cross-border UDP doesn't spiral down to MIN_RATE.
        if persistent || is_ecn || self.is_congested() || self.loss_rate() > MAX_RANDOM_LOSS {
            self.best_bits = self.estimate().max(self.best_bits / 8 * 7);
        }
    }

    fn on_packet_lost(&mut self, lost_bytes: u16, pn: u64, now: Instant) {
        self.inner.on_packet_lost(lost_bytes, pn, now)
    }

    fn on_spurious_congestion_event(&mut self) {
        self.inner.on_spurious_congestion_event()
    }

    fn on_mtu_update(&mut self, new_mtu: u16) {
        self.inner.on_mtu_update(new_mtu)
    }

    fn on_ack_frequency_update(&mut self, threshold: u64, max_ack_delay: Duration) {
        self.inner.on_ack_frequency_update(threshold, max_ack_delay)
    }

    fn window(&self) -> u64 {
        self.capped_window()
    }

    fn metrics(&self) -> ControllerMetrics {
        let mut m = self.inner.metrics();
        let (_, pacing) = self.floor();
        m.congestion_window = self.capped_window();
        if let Some(r) = m.pacing_rate.as_mut() {
            *r = (*r).max(pacing);
        }
        // BBR sizes its bursts from its own (possibly collapsed) rate: 1 ms of it.
        if let Some(q) = m.send_quantum.as_mut() {
            *q = (*q).max((pacing / 1000).min(MAX_SEND_QUANTUM));
        }
        m
    }

    fn clone_box(&self) -> Box<dyn Controller> {
        Box::new(Floored {
            inner: self.inner.clone_box(),
            floor: self.floor.clone(),
            pacing_pct: self.pacing_pct,
            min_rtt: self.min_rtt,
            min_rtt_window: self.min_rtt_window.clone(),
            latest_rtt: self.latest_rtt,
            best_bits: self.best_bits,
            acked_bytes: self.acked_bytes,
            lost_bytes: self.lost_bytes,
        })
    }

    fn initial_window(&self) -> u64 {
        self.inner.initial_window()
    }

    fn into_any(self: Box<Self>) -> Box<dyn Any> {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serializes tests that read or toggle the process-wide `PACING_PCT`.
    static PACING_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn floor_lifts_a_collapsed_window_and_follows_the_chosen_rate() {
        let _guard = PACING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let floor = Floor::new();
        let f = factory_with_floor(floor.clone());
        let c = f.build(Instant::now(), 1200);
        set_pacing_gain(0.0);
        let own = c.window();
        set_pacing_gain(4.0);
        floor.set(20e6, 25);
        // No estimate yet: the window floor is the minimum, 250 KB/s for
        // (100 ms first guess + 80 ms), and pacing stays capped to `rate`
        // rather than blasting an unmeasured shallow-buffer hotspot at 80 Mbps.
        assert_eq!(c.window(), own.max(45_000));
        let m = c.metrics();
        assert_eq!(m.congestion_window, own.max(45_000));
        assert!(m.pacing_rate.is_none_or(|r| r >= 4 * MIN_RATE));
        floor.set(1e6, 0);
        assert_eq!(c.window(), own.max(45_000));
        floor.clear();
        assert_eq!(c.window(), own.max(45_000));
        set_pacing_gain(0.0);
        assert_eq!(c.window(), own);
        set_pacing_gain(4.0);
        cap_follows_the_bandwidth_estimate();
    }

    /// A stand-in for a BBR whose window ran away.
    #[derive(Debug, Clone)]
    struct Runaway {
        window: u64,
        bits: u64,
    }

    impl Controller for Runaway {
        fn on_congestion_event(&mut self, _: Instant, _: Instant, _: bool, _: bool, _: u64, _: u64) {}
        fn on_mtu_update(&mut self, _: u16) {}
        fn window(&self) -> u64 {
            self.window
        }
        fn metrics(&self) -> ControllerMetrics {
            let mut m = Arc::new(Bbr3Config::default()).build(Instant::now(), 1200).metrics();
            m.congestion_window = self.window;
            m.bandwidth_estimate = Some(self.bits);
            m
        }
        fn clone_box(&self) -> Box<dyn Controller> {
            Box::new(self.clone())
        }
        fn initial_window(&self) -> u64 {
            self.window
        }
        fn into_any(self: Box<Self>) -> Box<dyn Any> {
            self
        }
    }

    /// Runs inside the floor test under `PACING_LOCK`.
    fn cap_follows_the_bandwidth_estimate() {
        let floor = Floor::new();
        let wild = |window, bits, rtt_ms| Floored {
            inner: Box::new(Runaway { window, bits }),
            floor: floor.clone(),
            pacing_pct: None,
            min_rtt: Some(Duration::from_millis(rtt_ms)),
            min_rtt_window: MinRttWindow::default(),
            latest_rtt: None,
            best_bits: 0,
            acked_bytes: 0,
            lost_bytes: 0,
        };
        floor.clear();
        // 44 MB at a 42 Mbps estimate and 10 ms: 5.25 MB/s for 90 ms.
        let c = wild(44_000_000, 42_000_000, 10);
        assert_eq!(c.window(), 472_500);
        assert_eq!(c.metrics().congestion_window, 472_500);
        // Long paths keep BBR's own two round trips.
        assert_eq!(wild(44_000_000, 8_000_000, 200).window(), 400_000);
        // A window below the cap is BBR's own.
        assert_eq!(wild(300_000, 42_000_000, 10).window(), 300_000);
        // 20 Mbps + 25% FEC = 3.125 MB/s: a collapsed window is lifted to it
        // for 10 ms + 80 ms, and pacing follows `rate` (full link vs hotspot).
        floor.set(20e6, 25);
        assert_eq!(wild(5_000, 40_000_000, 10).window(), 281_250);
        assert_eq!(wild(5_000, 40_000_000, 10).floor().1, 4 * 3_125_000);
        assert_eq!(wild(5_000, 4_000_000, 24).floor().1, 4 * 625_000);
        // ...but only up to 1.25 times what the path has shown it carries: 1 MB/s.
        assert_eq!(wild(44_000_000, 8_000_000, 10).window(), 112_500);
        // An estimate forgotten on a still screen still counts; every loss
        // lowers it by an eighth, down to what BBR sees now.
        let mut c = Floored { best_bits: 40_000_000, ..wild(5_000, 1_000_000, 10) };
        assert_eq!(c.window(), 281_250);
        let now = Instant::now();
        c.on_congestion_event(now, now, false, false, 1200, 1);
        assert_eq!(c.window(), 281_250, "one loss on a still screen");
        for _ in 0..40 {
            c.on_congestion_event(now, now, false, false, 1200, 1);
        }
        assert_eq!(c.window(), 22_500, "the minimum, 250 KB/s for 90 ms");
        // Genuine 320 ms cross-border link gets a full BDP + 80 ms slack (400 ms total).
        assert_eq!(wild(5_000, 40_000_000, 320).window(), 1_250_000);
        // A minimum round trip measured inside a standing queue is capped at 400 ms (+80 ms slack).
        assert_eq!(wild(5_000, 40_000_000, 920).window(), 1_500_000);

        // Random loss with flat RTT (211 ms min, 220 ms latest, 17% loss):
        // best_bits stays intact and floor gets 1/(1-0.17) ~= 1.205x boost.
        floor.set(10e6, 20); // chosen = 1.5 MB/s
        let mut cross_border = Floored {
            inner: Box::new(Runaway { window: 5_000, bits: 12_000_000 }),
            floor: floor.clone(),
            pacing_pct: None,
            min_rtt: Some(Duration::from_millis(211)),
            min_rtt_window: MinRttWindow::default(),
            latest_rtt: Some(Duration::from_millis(220)),
            best_bits: 20_000_000,
            acked_bytes: 83_000,
            lost_bytes: 17_000,
        };
        assert!(!cross_border.is_congested());
        let boosted_win = cross_border.window();
        let baseline_win = (1_500_000.0 * 0.291) as u64;
        assert!(boosted_win > baseline_win + 60_000, "expected ~1.2x floor boost, got {boosted_win} vs {baseline_win}");
        for _ in 0..10 {
            cross_border.on_congestion_event(now, now, false, false, 1200, 1);
        }
        assert_eq!(cross_border.best_bits, 20_000_000, "flat-RTT random loss must not collapse best_bits");

        // Hotspot bufferbloat (24 ms min, 100 ms latest): immediately congested,
        // no loss boost, and losses lower best_bits.
        let mut hotspot = Floored {
            inner: Box::new(Runaway { window: 5_000, bits: 4_000_000 }),
            floor: floor.clone(),
            pacing_pct: None,
            min_rtt: Some(Duration::from_millis(24)),
            min_rtt_window: MinRttWindow::default(),
            latest_rtt: Some(Duration::from_millis(100)),
            best_bits: 20_000_000,
            acked_bytes: 83_000,
            lost_bytes: 17_000,
        };
        assert!(hotspot.is_congested());
        assert_eq!(hotspot.random_loss_gain(), 1.0);
        hotspot.on_congestion_event(now, now, false, false, 1200, 1);
        assert!(hotspot.best_bits < 20_000_000, "congested loss must reduce best_bits");

        // Extreme loss (>35%) even with flat RTT (zero-buffer policer) must back off.
        let mut policed = Floored {
            inner: Box::new(Runaway { window: 5_000, bits: 4_000_000 }),
            floor: floor.clone(),
            pacing_pct: None,
            min_rtt: Some(Duration::from_millis(211)),
            min_rtt_window: MinRttWindow::default(),
            latest_rtt: Some(Duration::from_millis(215)),
            best_bits: 20_000_000,
            acked_bytes: 50_000,
            lost_bytes: 50_000,
        };
        assert_eq!(policed.random_loss_gain(), 1.0);
        policed.on_congestion_event(now, now, false, false, 1200, 1);
        assert!(policed.best_bits < 20_000_000, "policed >35% loss must reduce best_bits");

        floor.clear();
    }

    #[test]
    fn explicit_pacing_is_local_to_each_controller_and_its_clones() {
        let controller = |gain| factory_with_pacing_gain(gain).build(Instant::now(), 1200);
        let off = controller(0.0);
        let on = controller(4.0);
        let floor = |c: Box<dyn Controller>| c.into_any().downcast::<Floored>().unwrap().floor();
        assert_eq!(floor(off.clone_box()), (0, 0));
        assert_eq!(floor(on.clone_box()).1, 4 * MIN_RATE);
        assert_eq!(floor(off), (0, 0));
        assert_eq!(floor(on).1, 4 * MIN_RATE);
    }

    #[test]
    fn independent_floors_do_not_interfere() {
        let _guard = PACING_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_pacing_gain(4.0);
        let floor_a = Floor::new();
        let floor_b = Floor::new();
        let make = |floor: &Floor| Floored {
            inner: Box::new(Runaway { window: 5_000, bits: 40_000_000 }),
            floor: floor.clone(),
            pacing_pct: None,
            min_rtt: Some(Duration::from_millis(10)),
            min_rtt_window: MinRttWindow::default(),
            latest_rtt: None,
            best_bits: 0,
            acked_bytes: 0,
            lost_bytes: 0,
        };
        let c_a = make(&floor_a);
        let c_a_clone = c_a.clone_box();
        let c_b = make(&floor_b);
        let default_ctrl = factory().build(Instant::now(), 1200);
        let default_win = default_ctrl.window();

        // Setting floor_a lifts c_a (and its clone) without affecting c_b or a default factory.
        floor_a.set(20e6, 25);
        assert_eq!(c_a.window(), 281_250);
        assert_eq!(c_a_clone.window(), 281_250);
        assert_eq!(c_b.window(), 22_500);
        assert_eq!(default_ctrl.window(), default_win);

        // Setting floor_b lifts c_b independently of floor_a.
        floor_b.set(10e6, 0);
        assert_eq!(c_a.window(), 281_250);
        assert_eq!(c_b.window(), 112_500);

        // Clearing floor_a drops only c_a back to MIN_RATE; c_b keeps its floor.
        floor_a.clear();
        assert_eq!(c_a.window(), 22_500);
        assert_eq!(c_a_clone.window(), 22_500);
        assert_eq!(c_b.window(), 112_500);

        floor_b.clear();
        assert_eq!(c_b.window(), 22_500);
    }

    #[test]
    fn min_rtt_window_ages_out_old_baseline_after_route_shift() {
        let t0 = Instant::now();
        let mut c = Floored {
            inner: Box::new(Runaway { window: 5_000, bits: 16_000_000 }),
            floor: Floor::new(),
            pacing_pct: None,
            min_rtt: None,
            min_rtt_window: MinRttWindow::default(),
            latest_rtt: None,
            best_bits: 20_000_000,
            acked_bytes: 85_000,
            lost_bytes: 15_000,
        };
        // Initial direct path at 120 ms.
        c.observe_rtt(t0, Duration::from_millis(120));
        assert!(!c.is_congested());
        assert!(c.random_loss_gain() > 1.1);

        // Route shifts to a 210 ms relay/reroute (>25% higher): initially flagged congested
        // while the 120 ms baseline is still inside the 30 s window.
        for sec in 1..=25 {
            c.observe_rtt(t0 + Duration::from_secs(sec), Duration::from_millis(210));
        }
        assert!(c.is_congested(), "within 30 s window old 120 ms baseline still holds");
        assert_eq!(c.min_rtt, Some(Duration::from_millis(120)));

        // Once the old 120 ms bucket expires (>30 s), min_rtt adapts to 210 ms,
        // is_congested clears, and random-loss compensation resumes.
        c.observe_rtt(t0 + Duration::from_secs(31), Duration::from_millis(210));
        assert_eq!(c.min_rtt, Some(Duration::from_millis(210)));
        assert!(!c.is_congested(), "after 30 s old baseline must age out");
        assert!(c.random_loss_gain() > 1.1);

        // A lower RTT (e.g. direct path returns at 40 ms) still takes effect immediately.
        c.observe_rtt(t0 + Duration::from_secs(32), Duration::from_millis(40));
        assert_eq!(c.min_rtt, Some(Duration::from_millis(40)));
        assert!(!c.is_congested());
    }
}
