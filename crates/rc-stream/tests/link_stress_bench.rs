//! Comprehensive Weak-Net + Good-Net Stress-Test & Benchmark Harness for
//! `rc-stream::RateController` coupled with `AutoSize`-equivalent tier logic.
//!
//! Run with:
//!   cargo test -p rc-stream --test link_stress_bench -- --nocapture

use std::time::{Duration, Instant};

use rc_stream::rate::{RateConfig, RateController};
use rc_stream::wire::Report;

const MBPS: f64 = 1e6;

/// Mirror of `apps/remote-control/src/pipeline.rs` AutoSize for 1080p60 Auto.
#[derive(Clone, Copy)]
struct PendingStep {
    level: usize,
    since: Instant,
    grace_used: Duration,
    dip_since: Option<Instant>,
}

struct AutoSizeMirror {
    level: usize, // 0 = 1080p60, 1 = 720p60, 2 = 720p30
    pending: Option<PendingStep>,
    changed: Option<Instant>,
    flaps: u32,
}

impl AutoSizeMirror {
    const NEEDS: [f64; 3] = [
        20.0 * MBPS * 0.28,      // 5.60 Mbps (1080p60)
        8.888_888 * MBPS * 0.28, // 2.49 Mbps (720p60)
        4.444_444 * MBPS * 0.28, // 1.24 Mbps (720p30)
    ];
    const SHRINK_AFTER: Duration = Duration::from_secs(3);
    const GROW_MARGIN: f64 = 1.3;
    const GROW_AFTER: Duration = Duration::from_secs(5);
    const GROW_GAP: Duration = Duration::from_secs(8);
    const GROW_GRACE: Duration = Duration::from_millis(500);

    fn new() -> Self {
        Self { level: 0, pending: None, changed: None, flaps: 0 }
    }

    fn fps(&self) -> u32 {
        if self.level == 2 { 30 } else { 60 }
    }

    fn label(&self) -> &'static str {
        match self.level {
            0 => "1080p60",
            1 => "720p60",
            _ => "720p30",
        }
    }

    fn step(&mut self, rate: f64, max_bps: f64, now: Instant) -> bool {
        let free = rate >= 0.9 * max_bps;
        let want = if self.level + 1 < 3 && rate < Self::NEEDS[self.level] && !free {
            Some((self.level + 1, Self::SHRINK_AFTER))
        } else if self.level > 0 {
            (0..self.level)
                .find(|&i| free || rate >= Self::GROW_MARGIN * Self::NEEDS[i])
                .map(|target| (target, Self::GROW_AFTER))
        } else {
            None
        };
        let Some((level, after)) = want else {
            if let Some(p) = self.pending.as_mut()
                && p.level < self.level
            {
                let d = *p.dip_since.get_or_insert(now);
                if p.grace_used + now.saturating_duration_since(d) > Self::GROW_GRACE {
                    self.pending = None;
                }
            } else {
                self.pending = None;
            }
            return false;
        };
        let since = match self.pending.as_mut() {
            Some(p) if p.level == level => {
                if let Some(d) = p.dip_since.take() {
                    let dip = now.saturating_duration_since(d);
                    p.grace_used += dip;
                    if p.grace_used > Self::GROW_GRACE {
                        p.since = now;
                        p.grace_used = Duration::ZERO;
                    } else {
                        p.since += dip;
                    }
                }
                p.since
            }
            Some(p) if p.level < self.level && level < self.level && level > p.level => {
                let d = *p.dip_since.get_or_insert(now);
                if p.grace_used + now.saturating_duration_since(d) <= Self::GROW_GRACE {
                    return false;
                }
                self.pending = Some(PendingStep {
                    level,
                    since: now,
                    grace_used: Duration::ZERO,
                    dip_since: None,
                });
                now
            }
            _ => {
                self.pending = Some(PendingStep {
                    level,
                    since: now,
                    grace_used: Duration::ZERO,
                    dip_since: None,
                });
                now
            }
        };
        let soon = level < self.level && self.changed.is_some_and(|t| now.duration_since(t) < Self::GROW_GAP);
        if now.duration_since(since) < after || soon {
            return false;
        }
        self.level = level;
        self.pending = None;
        self.changed = Some(now);
        self.flaps += 1;
        true
    }
}

struct Metrics {
    name: &'static str,
    rec_720p60_s: Option<f64>,
    rec_1080p60_s: Option<f64>,
    t_90pct_s: Option<f64>,
    avg_rate_mbps: f64,
    min_rate_mbps: f64,
    final_rate_mbps: f64,
    final_tier: &'static str,
    max_queue_ms: f64,
    flaps: u32,
    probes: u32,
}

impl Metrics {
    fn print(&self) {
        println!(
            "[BENCH] {:<34} | 720p60={:>6} | 1080p60={:>6} | t90%={:>6} | avg={:>5.2}M | min={:>5.2}M | end={:>5.2}M | tier={:<7} | maxQ={:>5.1}ms | flaps={:>2} | probes={:>2}",
            self.name,
            self.rec_720p60_s.map_or("-".into(), |v| format!("+{v:.1}s")),
            self.rec_1080p60_s.map_or("-".into(), |v| format!("+{v:.1}s")),
            self.t_90pct_s.map_or("-".into(), |v| format!("{v:.1}s")),
            self.avg_rate_mbps,
            self.min_rate_mbps,
            self.final_rate_mbps,
            self.final_tier,
            self.max_queue_ms,
            self.flaps,
            self.probes,
        );
    }
}

struct Scenario {
    name: &'static str,
    max_bps: f64,
    start_bps: Option<f64>,
    total_s: u32,
    recovery_mark_s: Option<f64>,
    cap_fn: Box<dyn Fn(f64) -> (f64, f64, f64)>, // (cap_bps, base_rtt_ms, random_loss_0_1)
    backlog_every_low_rate: Option<u32>,
    own_limited_low_rate: bool,
    dip_at_s: Option<u32>,
    path_change_at_s: Option<u32>,
    still_until_s: Option<f64>,
}

fn run_scenario(sc: &Scenario) -> Metrics {
    let t0 = Instant::now();
    let mut t = t0;
    let mut cfg = RateConfig::new(1.5 * MBPS, sc.max_bps);
    if let Some(s) = sc.start_bps {
        cfg.start_bps = s;
    }
    let mut rc = RateController::new(cfg, t0);
    let mut auto = AutoSizeMirror::new();

    let mut pending_probe: Option<(Instant, u16, f64, f64, bool)> = None;
    let mut probes = 0u32;
    let mut rec_720p60_s = None;
    let mut rec_1080p60_s = None;
    let mut t_90pct_s = None;
    let mut rate_sum = 0.0;
    let mut min_rate = f64::INFINITY;
    let mut max_q = 0.0f64;

    let ticks = sc.total_s * 10;
    for tick_idx in 0..ticks {
        t += Duration::from_millis(100);
        let elapsed_s = (tick_idx + 1) as f64 / 10.0;
        let (cap, base_rtt, rand_loss) = (sc.cap_fn)(elapsed_s);

        if sc.path_change_at_s == Some((elapsed_s * 10.0) as u32 / 10) && tick_idx % 10 == 0 && tick_idx > 0 {
            if Some(tick_idx / 10) == sc.path_change_at_s {
                rc.new_path();
                pending_probe = None;
            }
        }

        if let Some((due, id, sent, got, own_lim)) = pending_probe {
            if t >= due {
                rc.on_probe(t, id, sent, got, own_lim);
                pending_probe = None;
            }
        }

        if rand_loss > 0.0 {
            let expected = 100u32;
            let received = ((1.0 - rand_loss) * 100.0).round() as u32;
            rc.on_report(&Report {
                shards_expected: expected,
                shards_received: received,
                max_run: if rand_loss > 0.1 { 2 } else { 1 },
                ..Default::default()
            });
        }

        let fps = auto.fps();
        let frames = (fps / 10).max(1);
        let rate_now = rc.bitrate();
        let is_still = sc.still_until_s.is_some_and(|s| elapsed_s < s);
        let offered_bps = if is_still { 0.15 * MBPS } else { rate_now };
        let over = offered_bps > cap;
        // FEC recovers frames when fec_pct comfortably exceeds random shard loss.
        let fec_covers = (rc.fec_pct() as f64 / 100.0) >= rand_loss * 1.5;
        let delivered_bps = if fec_covers { offered_bps.min(cap) } else { offered_bps.min(cap) * (1.0 - rand_loss) };
        let q_ms = if over { ((offered_bps - cap) / cap * 120.0).clamp(25.0, 250.0) } else { 0.0 };

        for _ in 0..frames {
            let offered = (offered_bps / 8.0 / fps as f64) as u64;
            let acked = (delivered_bps / 8.0 / fps as f64) as u64;
            rc.on_frame_offered(offered);
            rc.on_frame_acked(base_rtt + q_ms, acked);
        }

        if over {
            rc.on_backlog();
        } else if let Some(every) = sc.backlog_every_low_rate {
            if sc.recovery_mark_s.is_some_and(|m| elapsed_s >= m) && rate_now <= 2.5 * MBPS && tick_idx % every == 0 {
                rc.on_backlog();
            }
        }

        if sc.dip_at_s.is_some_and(|ds| tick_idx == ds * 10) {
            rc.on_backlog();
            rc.on_frame_failed();
            rc.on_frame_failed();
        }

        let new_rate = rc.update(t);
        rate_sum += new_rate;
        min_rate = min_rate.min(new_rate);
        max_q = max_q.max(rc.queue_ms());

        if t_90pct_s.is_none() && new_rate >= 0.9 * sc.max_bps {
            let base = sc.path_change_at_s.map_or(0.0, |s| s as f64);
            if elapsed_s >= base {
                t_90pct_s = Some(elapsed_s - base);
            }
        }

        if pending_probe.is_none() {
            if let Some(p) = rc.probe(t) {
                probes += 1;
                let probe_rtt_ms = (250.0 + base_rtt).round() as u64;
                let (sent_p, got_p, own_lim) = if sc.own_limited_low_rate && new_rate <= 2.5 * MBPS {
                    let capped = p.bps.min(rc.link().unwrap_or(1.5 * MBPS) * 1.04);
                    (capped, capped.min(cap) * (1.0 - rand_loss), true)
                } else {
                    (p.bps, p.bps.min(cap) * (1.0 - rand_loss), false)
                };
                pending_probe = Some((t + Duration::from_millis(probe_rtt_ms), p.id, sent_p, got_p, own_lim));
            }
        }

        let step_rate = if sc.dip_at_s.is_some_and(|ds| tick_idx == ds * 10) {
            6.5 * MBPS
        } else {
            rc.bitrate()
        };

        if auto.step(step_rate, sc.max_bps, t) {
            if let Some(mark) = sc.recovery_mark_s {
                if elapsed_s >= mark {
                    if auto.level == 1 && rec_720p60_s.is_none() {
                        rec_720p60_s = Some(elapsed_s - mark);
                    }
                    if auto.level == 0 && rec_1080p60_s.is_none() {
                        rec_1080p60_s = Some(elapsed_s - mark);
                    }
                }
            }
        }
    }

    Metrics {
        name: sc.name,
        rec_720p60_s,
        rec_1080p60_s,
        t_90pct_s,
        avg_rate_mbps: (rate_sum / ticks as f64) / MBPS,
        min_rate_mbps: min_rate / MBPS,
        final_rate_mbps: rc.bitrate() / MBPS,
        final_tier: auto.label(),
        max_queue_ms: max_q,
        flaps: auto.flaps,
        probes,
    }
}

#[test]
fn run_full_weak_and_good_net_stress_matrix() {
    let scenarios = vec![
        Scenario {
            name: "W1_transient_drop_clean_recovery",
            max_bps: 20.0 * MBPS,
            start_bps: None,
            total_s: 120,
            recovery_mark_s: Some(22.0),
            cap_fn: Box::new(|s| if (10.0..22.0).contains(&s) { (1.2 * MBPS, 25.0, 0.0) } else { (50.0 * MBPS, 25.0, 0.0) }),
            backlog_every_low_rate: None,
            own_limited_low_rate: false,
            dip_at_s: None,
            path_change_at_s: None,
            still_until_s: None,
        },
        Scenario {
            name: "W2_active_desktop_low_rate_backlog",
            max_bps: 20.0 * MBPS,
            start_bps: None,
            total_s: 120,
            recovery_mark_s: Some(22.0),
            cap_fn: Box::new(|s| if (10.0..22.0).contains(&s) { (1.2 * MBPS, 25.0, 0.0) } else { (50.0 * MBPS, 25.0, 0.0) }),
            backlog_every_low_rate: Some(8),
            own_limited_low_rate: false,
            dip_at_s: None,
            path_change_at_s: None,
            still_until_s: None,
        },
        Scenario {
            name: "W3_low_rate_own_limited_probe",
            max_bps: 20.0 * MBPS,
            start_bps: None,
            total_s: 120,
            recovery_mark_s: Some(22.0),
            cap_fn: Box::new(|s| if (10.0..22.0).contains(&s) { (1.2 * MBPS, 25.0, 0.0) } else { (50.0 * MBPS, 25.0, 0.0) }),
            backlog_every_low_rate: None,
            own_limited_low_rate: true,
            dip_at_s: None,
            path_change_at_s: None,
            still_until_s: None,
        },
        Scenario {
            name: "W4_upscale_countdown_single_dip",
            max_bps: 20.0 * MBPS,
            start_bps: None,
            total_s: 120,
            recovery_mark_s: Some(22.0),
            cap_fn: Box::new(|s| if (10.0..22.0).contains(&s) { (1.2 * MBPS, 25.0, 0.0) } else { (50.0 * MBPS, 25.0, 0.0) }),
            backlog_every_low_rate: None,
            own_limited_low_rate: false,
            dip_at_s: Some(28),
            path_change_at_s: None,
            still_until_s: None,
        },
        Scenario {
            name: "W5_hotspot_hiccups_6mbps",
            max_bps: 20.0 * MBPS,
            start_bps: None,
            total_s: 60,
            recovery_mark_s: None,
            cap_fn: Box::new(|s| {
                let in_hiccup = (s % 8.0) < 0.4 && s > 4.0;
                if in_hiccup { (0.3 * MBPS, 55.0, 0.08) } else { (6.0 * MBPS, 40.0, 0.02) }
            }),
            backlog_every_low_rate: None,
            own_limited_low_rate: false,
            dip_at_s: None,
            path_change_at_s: None,
            still_until_s: None,
        },
        Scenario {
            name: "W6_cross_border_220ms_20pct_loss",
            max_bps: 20.0 * MBPS,
            start_bps: Some(3.0 * MBPS),
            total_s: 45,
            recovery_mark_s: None,
            cap_fn: Box::new(|_| (30.0 * MBPS, 220.0, 0.20)),
            backlog_every_low_rate: None,
            own_limited_low_rate: false,
            dip_at_s: None,
            path_change_at_s: None,
            still_until_s: None,
        },
        Scenario {
            name: "W7_sustained_bottleneck_2mbps",
            max_bps: 20.0 * MBPS,
            start_bps: None,
            total_s: 60,
            recovery_mark_s: None,
            cap_fn: Box::new(|_| (2.0 * MBPS, 35.0, 0.0)),
            backlog_every_low_rate: None,
            own_limited_low_rate: false,
            dip_at_s: None,
            path_change_at_s: None,
            still_until_s: None,
        },
        Scenario {
            name: "W8_step_down_half_then_full_rec",
            max_bps: 20.0 * MBPS,
            start_bps: None,
            total_s: 120,
            recovery_mark_s: Some(22.0),
            cap_fn: Box::new(|s| {
                if (10.0..22.0).contains(&s) {
                    (1.2 * MBPS, 25.0, 0.0)
                } else if (22.0..52.0).contains(&s) {
                    (5.0 * MBPS, 25.0, 0.0)
                } else {
                    (50.0 * MBPS, 25.0, 0.0)
                }
            }),
            backlog_every_low_rate: None,
            own_limited_low_rate: false,
            dip_at_s: None,
            path_change_at_s: None,
            still_until_s: None,
        },
        Scenario {
            name: "G1_lan_cold_start_20mbps",
            max_bps: 20.0 * MBPS,
            start_bps: Some(2.0 * MBPS),
            total_s: 30,
            recovery_mark_s: None,
            cap_fn: Box::new(|_| (100.0 * MBPS, 5.0, 0.0)),
            backlog_every_low_rate: None,
            own_limited_low_rate: false,
            dip_at_s: None,
            path_change_at_s: None,
            still_until_s: None,
        },
        Scenario {
            name: "G2_lan_4k60_cold_start_60mbps",
            max_bps: 60.0 * MBPS,
            start_bps: Some(4.0 * MBPS),
            total_s: 30,
            recovery_mark_s: None,
            cap_fn: Box::new(|_| (150.0 * MBPS, 8.0, 0.0)),
            backlog_every_low_rate: None,
            own_limited_low_rate: false,
            dip_at_s: None,
            path_change_at_s: None,
            still_until_s: None,
        },
        Scenario {
            name: "G3_still_desktop_then_motion",
            max_bps: 20.0 * MBPS,
            start_bps: None,
            total_s: 40,
            recovery_mark_s: None,
            cap_fn: Box::new(|_| (100.0 * MBPS, 10.0, 0.0)),
            backlog_every_low_rate: None,
            own_limited_low_rate: false,
            dip_at_s: None,
            path_change_at_s: None,
            still_until_s: Some(15.0),
        },
        Scenario {
            name: "G4_relay_2mbps_to_direct_100mbps",
            max_bps: 20.0 * MBPS,
            start_bps: None,
            total_s: 80,
            recovery_mark_s: Some(20.0),
            cap_fn: Box::new(|s| if s < 20.0 { (2.0 * MBPS, 60.0, 0.0) } else { (100.0 * MBPS, 15.0, 0.0) }),
            backlog_every_low_rate: None,
            own_limited_low_rate: false,
            dip_at_s: None,
            path_change_at_s: Some(20),
            still_until_s: None,
        },
    ];

    println!("\n==================== LINK & RATE STRESS MATRIX ====================");
    for sc in &scenarios {
        let m = run_scenario(sc);
        m.print();
    }
    println!("===================================================================\n");
}