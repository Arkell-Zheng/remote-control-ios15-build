use std::time::{Duration, Instant};

use rc_stream::{
    fec::{Assembler, FrameEncoder, ShardLayout},
    ledger::{ByteLedger, DeliverySample, PathSignal, RtxOnce},
    wire::{Report, resent_shard},
};

const TICK: Duration = Duration::from_millis(100);

#[test]
fn conserves_priority_shards_padding_and_rtx_bytes_across_encoder_overshoot() {
    let t = Instant::now();
    // 10 kB/s, i.e. only 80 kb/s (no historical 1.5 Mbps bitrate floor).
    let mut l = ByteLedger::new(80_000, t, TICK);
    let g = l.frame_grant(t, TICK, 100, 150, 1).unwrap();
    assert_eq!(g.payload_bytes, 750);
    let (header, body) = ([0; 9], [2; 900]);
    let mut planned = l.commit_frame(t, g, ShardLayout::new(909, 300), body.len());
    let layout = planned.layout();
    let frame = FrameEncoder::new().encode_frame_parts_with_layout(10, &header, &body, layout);
    let first = frame.slab.len();
    assert_eq!(first, 4 * (15 + 228));
    assert_eq!(layout.wire_bytes(), first);
    assert_eq!(layout.parity_shards(), 0);
    l.shards_sent(t, &mut planned, frame.iter().len());
    for sent in [100, 150, 30] { l.charge_sent(t, sent); } // control, audio, one RTX
    assert!(l.frame_grant(t, TICK, 0, 0, 1).is_none());
    let available = 2 * 1000 - first - 100 - 150 - 30 - 100 - 150;
    let next = l.frame_grant(t + TICK, TICK, 100, 150, 1).unwrap();
    assert_eq!(next.payload_bytes, available * body.len() / first);
    assert!(l.frame_grant(t + TICK, TICK, 100, 150, next.payload_bytes + 1).is_none());
    // No elapsed-time token pile after a still screen.
    let g = l.frame_grant(t + 1000 * TICK, TICK, 100, 150, 1).unwrap();
    assert_eq!(g.payload_bytes, 750 * body.len() / first);
}

#[test]
fn tiny_sub_byte_ticks_repay_debt_exactly_and_rate_changes_do_not_reprice_history() {
    let t = Instant::now();
    let mut l = ByteLedger::new(8_000, t, TICK);
    l.charge_sent(t, 100);
    for i in 1..=1000 {
        let at = t + Duration::from_micros(i);
        l.charge_sent(at, 0);
    }
    let t1 = t + Duration::from_millis(1);
    assert_eq!(l.frame_grant(t1, TICK, 0, 0, 1).unwrap().payload_bytes, 1);
    let t2 = t + Duration::from_millis(50);
    l.set_path(16_000, t2);
    assert_eq!(l.frame_grant(t2, TICK, 0, 0, 1).unwrap().payload_bytes, 200 - 50);
}

#[test]
fn shared_queue_admission_prices_the_whole_selected_round_and_rtt_once() {
    let t = Instant::now();
    let mut l = ByteLedger::new(80_000, t, TICK);
    let a = l.admitter(t, 400); // 1,000 B in one playout window
    let d = t + TICK;
    assert!(a.admits(600, 400, t, d)); // original or parity
    assert!(!a.admits(601, 400, t, d));
    assert!(!a.admits(0, 100, d, d));
    let mut once = RtxOnce::default();
    assert!(!a.admit_rtx(&mut once, 601, 400, t, d, Duration::ZERO)); // same watermark
    assert!(!a.admit_rtx(&mut once, 200, 400, d, d, Duration::ZERO));
    assert!(!a.admit_rtx(&mut once, 200, 400, t, d, Duration::from_millis(41))); // 60 + 41 > 100
    assert!(a.admit_rtx(&mut once, 200, 400, t, d, Duration::from_millis(40)));
    assert!(!a.admit_rtx(&mut once, 0, 10, t, d, Duration::ZERO)); // no second round for this frame
    l.set_path(8, t);
    let a = l.admitter(t, 1200);
    assert!(a.admits(0, 1200, t, d));
    assert!(!a.admits(1, 1200, t, d));
    assert!(!a.admit_rtx(&mut RtxOnce::default(), 0, 1200, t, d, Duration::ZERO));
}

fn sample(t: Instant, tx: u64, rx: u64, offered: u64, valid: u64, saved: u64) -> DeliverySample {
    DeliverySample {
        at: t, sent_shard_bytes: tx, offered_frames: offered, repaired_on_time: saved,
        report: Report { rx_bytes: rx, valid_frames: valid, shards_expected: 10,
            shards_received: 8, ..Default::default() },
    }
}

fn start(t: Instant) -> ByteLedger {
    let mut l = ByteLedger::new(800_000, t, TICK);
    l.observe(sample(t, 0, 0, 0, 0, 0));
    l.observe(sample(t + TICK, 1000, 800, 10, 7, 0));
    assert_eq!(l.signal(t + TICK), PathSignal::NoEvidence);
    l
}

#[test]
fn natural_delivery_growth_buys_integer_repairs_only_if_they_saved_on_time_frames() {
    let t = Instant::now();
    let at = t + 2 * TICK;
    let mut l = start(t);
    l.observe(sample(at, 2500, 2000, 20, 16, 2));
    assert_eq!(l.signal(at), PathSignal::Repair { missing: 2, expected: 10 });
    let grant = l.frame_grant(at, TICK, 0, 0, 1).unwrap();
    assert_eq!(grant.payload_bytes, 10000 - 10000 * 2 / 12);
    let mut planned = l.commit_frame(at, grant, ShardLayout::new(5500, 1000), 5500);
    assert_eq!(planned.layout().parity_shards(), 1); // 6 data shards, not a percent rounded up
    let layout = planned.layout();
    let frame = FrameEncoder::new().encode_frame_parts_with_layout(3, &[], &[1; 5500], layout);
    assert_eq!(frame.slab.len(), layout.wire_bytes());
    l.shards_sent(at, &mut planned, frame.iter().len());
    let remaining = l.frame_grant(at, TICK, 0, 0, 1).unwrap();
    let residual = 10000 - frame.slab.len();
    assert_eq!(remaining.payload_bytes, (residual - residual * 2 / 12) * 5500 / (6 * layout.datagram_size()));
    // A tiny frame uses only its own natural demand, not the idle portion of its grant.
    // Start a fresh controller so an earlier, larger frame has no outstanding change.
    let mut fresh = start(t);
    fresh.observe(sample(at, 2500, 2000, 20, 16, 2));
    let g = fresh.frame_grant(at, TICK, 0, 0, 1).unwrap();
    let tiny = fresh.commit_frame(at, g, ShardLayout::new(20, 1000), 20);
    assert_eq!(tiny.layout().parity_shards(), 0);
    // Once evidence expires even a large grant cannot buy repair.
    let at = at + 4 * TICK;
    assert_eq!(l.signal(at), PathSignal::NoEvidence);
    let g = l.frame_grant(at, TICK, 0, 0, 1).unwrap();
    assert_eq!(l.commit_frame(at, g, ShardLayout::new(20, 1000), 20).layout().parity_shards(), 0);

    for (rx, valid, saved) in [(2000, 16, 0), (2000, 14, 2), (2000, 17, 1)] {
        let mut l = start(t);
        l.observe(sample(t + 2 * TICK, 2500, rx, 20, valid, saved));
        assert_eq!(l.signal(t + 2 * TICK), PathSignal::NoEvidence);
    }
}

#[test]
fn delivery_ceiling_reduces_media_only() {
    let t = Instant::now();
    let mut l = start(t);
    let at = t + 2 * TICK;
    // Same loss counters as the repair case, but 50% more S bought no more D.
    l.observe(sample(at, 2500, 1600, 20, 14, 0));
    assert_eq!(l.signal(at), PathSignal::Undersupplied { media_bps: 64_000 });
    let g = l.frame_grant(at, TICK, 100, 200, 1).unwrap();
    assert_eq!(g.payload_bytes, 800);
    let lay = l.commit_frame(at, g, ShardLayout::new(800, 200), 800);
    assert_eq!(lay.layout().parity_shards(), 0);
    assert!(l.frame_grant(at, TICK, 0, 0, 1).is_none());
    l.charge_sent(at, 1_000_000);
    assert!(l.frame_grant(at, TICK, 0, 0, 1).is_none());
    l.discard_unsent(lay);
}

#[test]
fn compares_rates_not_byte_counts_across_unequal_windows() {
    let t = Instant::now();
    let mut l = start(t);
    // Over 200 ms both byte deltas doubled, but S/D are unchanged.
    l.observe(sample(t + 3 * TICK, 3000, 2400, 30, 25, 4));
    assert_eq!(l.signal(t + 3 * TICK), PathSignal::NoEvidence);
}

#[test]
fn reports_unique_full_datagrams_and_only_confirmed_frames_even_across_delayed_callbacks() {
    let t = Instant::now();
    let mut a = Assembler::new(TICK);
    let data = [4; 300];
    let layout = ShardLayout::new(300, 200);
    let pkts = FrameEncoder::new().encode_frame_parts_with_layout(8, &[], &data, layout);
    assert!(a.push(&pkts[0], t).is_none());
    assert!(a.push(&resent_shard(&pkts[0]), t).is_none());
    let first = a.take_report();
    assert_eq!((first.rx_bytes, first.valid_frames, first.repaired_on_time), (pkts.pkt_len as u64, 0, 0));
    let completed = a.push(&resent_shard(&pkts[1]), t).expect("completes with resent shard");
    assert!(completed.resent);
    assert!(a.push(&pkts[1], t).is_none());
    let assembled = a.take_report();
    assert_eq!((assembled.rx_bytes, assembled.valid_frames, assembled.repaired_on_time), (pkts.slab.len() as u64, 0, 0));
    a.note_valid_frame(completed.recovered || completed.resent);
    a.expire(t + 2 * TICK);
    let reported = a.take_report();
    assert_eq!((reported.shards_received, reported.valid_frames, reported.repaired_on_time), (2, 1, 1));
    let next = a.take_report();
    assert_eq!((next.shards_received, next.rx_bytes, next.valid_frames, next.repaired_on_time), (0, reported.rx_bytes, 1, 1));
}

#[test]
fn blocked_and_cancelled_shards_are_not_fictitious_wire_service() {
    let t = Instant::now();
    let mut l = ByteLedger::new(80_000, t, TICK);
    let g = l.frame_grant(t, TICK, 0, 0, 1).unwrap();
    let data = ShardLayout::new(900, 400);
    let mut frame = l.commit_frame(t, g, data, 900);
    let later = t + 10 * TICK;
    let codec_budget = |wire: usize| wire * 900 / data.wire_bytes();
    assert_eq!(l.frame_grant(later, TICK, 0, 0, 1).unwrap().payload_bytes, codec_budget(1000 - data.wire_bytes()));
    l.shards_sent(later, &mut frame, 1);
    l.discard_unsent(frame); // don't refund the one shard QUIC accepted
    assert_eq!(l.frame_grant(later, TICK, 0, 0, 1).unwrap().payload_bytes, codec_budget(1000 - data.datagram_size()));
    assert_eq!(l.frame_grant(later + TICK, TICK, 0, 0, 1).unwrap().payload_bytes, codec_budget(1000));
}

#[test]
fn retired_shard_cannot_be_counted_again_after_dedup_history_rolls_over() {
    let t = Instant::now();
    let mut asm = Assembler::new(Duration::ZERO);
    let mut enc = FrameEncoder::new();
    let base = ShardLayout::new(1, 1200);
    let oldest = u32::MAX - 2048;
    for i in 0..4097 {
        let frame = enc.encode_frame_parts_with_layout(oldest.wrapping_add(i), &[], &[7], base);
        assert!(asm.push(&frame[0], t).is_some());
    }
    asm.expire(t + TICK);
    let before = asm.take_report();
    let duplicate = enc.encode_frame_parts_with_layout(oldest, &[], &[7], base);
    assert!(asm.push(&duplicate[0], t + 2 * TICK).is_none());
    assert_eq!(asm.take_report().rx_bytes, before.rx_bytes);
    assert_eq!(asm.wanted(oldest), None);
}

#[test]
fn steady_random_loss_enters_and_sustains_repair_across_rate_jitter_and_clean_tick() {
    let t = Instant::now();
    let mut l = ByteLedger::new(20_000_000, t, TICK);
    l.observe(sample(t, 0, 0, 0, 0, 0));
    // Tick 1: RTX kept completion at 1.0 under 20% shard loss.
    l.observe(sample(t + TICK, 20_000, 19_000, 2, 2, 1));
    assert_eq!(l.signal(t + TICK), PathSignal::NoEvidence);
    // Tick 2: smaller frame (lower s/d than tick 1), still 100% completion via repair -> Repair.
    l.observe(sample(t + 2 * TICK, 35_000, 33_000, 4, 4, 2));
    assert_eq!(l.signal(t + 2 * TICK), PathSignal::Repair { missing: 2, expected: 10 });
    // Tick 3: single clean 100 ms tick (missing == 0) preserves unexpired Repair without extending it.
    l.observe(DeliverySample {
        at: t + 3 * TICK,
        sent_shard_bytes: 50_000,
        offered_frames: 6,
        repaired_on_time: 2,
        report: Report { rx_bytes: 48_000, valid_frames: 6, shards_expected: 10, shards_received: 10, ..Default::default() },
    });
    assert_eq!(l.signal(t + 3 * TICK), PathSignal::Repair { missing: 2, expected: 10 });
    // After expiry with no further loss, Repair clears cleanly.
    assert_eq!(l.signal(t + 5 * TICK), PathSignal::NoEvidence);
}

#[test]
fn mild_random_loss_does_not_false_trigger_undersupplied() {
    let t = Instant::now();
    let mut l = ByteLedger::new(20_000_000, t, TICK);
    l.observe(sample(t, 0, 0, 0, 0, 0));
    // 3% random loss on a high-capacity link: rx/tx = 0.97 (>= 0.90).
    l.observe(DeliverySample {
        at: t + TICK,
        sent_shard_bytes: 100_000,
        offered_frames: 3,
        repaired_on_time: 0,
        report: Report { rx_bytes: 97_000, valid_frames: 2, shards_expected: 100, shards_received: 97, ..Default::default() },
    });
    // Slight send increase with 1-RTT rx jitter must not classify as Undersupplied;
    // with threshold=1 it immediately enters Repair for the dropped frame.
    l.observe(DeliverySample {
        at: t + 2 * TICK,
        sent_shard_bytes: 205_000,
        offered_frames: 6,
        repaired_on_time: 0,
        report: Report { rx_bytes: 193_500, valid_frames: 4, shards_expected: 100, shards_received: 97, ..Default::default() },
    });
    assert_eq!(l.signal(t + 2 * TICK), PathSignal::Repair { missing: 3, expected: 100 });
}

#[test]
fn mild_random_loss_with_rtx_saves_enters_repair_and_accumulates_parity_across_frames() {
    let t = Instant::now();
    let playout = Duration::from_millis(80);
    let mut l = ByteLedger::new(4_000_000, t, playout);
    l.observe(DeliverySample {
        at: t, sent_shard_bytes: 0, offered_frames: 0, repaired_on_time: 0,
        report: Report::default(),
    });
    // Tick 1: 3% random loss, 1 frame missed deadline while 1 was saved by RTX.
    l.observe(DeliverySample {
        at: t + TICK, sent_shard_bytes: 50_000, offered_frames: 3, repaired_on_time: 1,
        report: Report { rx_bytes: 48_500, valid_frames: 2, shards_expected: 100, shards_received: 97, ..Default::default() },
    });
    // Tick 2: rate dipped slightly (w.s < prev.s) and 1 frame still missed, yet rx/tx = 0.97 and RTX saved a frame.
    let at = t + 2 * TICK;
    l.observe(DeliverySample {
        at, sent_shard_bytes: 95_000, offered_frames: 6, repaired_on_time: 2,
        report: Report { rx_bytes: 92_150, valid_frames: 4, shards_expected: 100, shards_received: 97, ..Default::default() },
    });
    assert_eq!(l.signal(at), PathSignal::Repair { missing: 3, expected: 100 });
    // Even with an 80 ms playout window and 3% loss, sub-datagram credit must carry across frames (>80 ms) to emit parity.
    let mut parity_total = 0;
    for i in 0..8 {
        let now = at + Duration::from_millis(i * 40);
        let g = l.frame_grant(now, Duration::from_millis(40), 0, 0, 1).unwrap();
        let mut f = l.commit_frame(now, g, ShardLayout::new(12_000, 1200), 12_000);
        parity_total += f.layout().parity_shards();
        let count = f.layout().data_shards() + f.layout().parity_shards();
        l.shards_sent(now, &mut f, count);
    }
    assert!(parity_total >= 1, "expected at least one parity shard across 8 frames at 3% loss");
}

#[test]
fn repair_triggers_when_linger_delays_shard_loss_report_behind_rtx_save() {
    let t = Instant::now();
    let mut l = ByteLedger::new(10_000_000, t, Duration::from_millis(80));
    l.observe(DeliverySample {
        at: t, sent_shard_bytes: 0, offered_frames: 0, repaired_on_time: 0,
        report: Report::default(),
    });
    // Tick 1: RTX saves a frame immediately, while the frame is still lingering so missing == 0.
    l.observe(DeliverySample {
        at: t + TICK, sent_shard_bytes: 50_000, offered_frames: 3, repaired_on_time: 1,
        report: Report { rx_bytes: 49_000, valid_frames: 3, shards_expected: 40, shards_received: 40, ..Default::default() },
    });
    assert_eq!(l.signal(t + TICK), PathSignal::NoEvidence);
    // Tick 2: 100 ms later the lingered frame expires with missing == 2, while no new save happened this tick.
    let at = t + 2 * TICK;
    l.observe(DeliverySample {
        at, sent_shard_bytes: 100_000, offered_frames: 6, repaired_on_time: 1,
        report: Report { rx_bytes: 97_500, valid_frames: 6, shards_expected: 50, shards_received: 48, ..Default::default() },
    });
    assert_eq!(l.signal(at), PathSignal::Repair { missing: 2, expected: 50 });
}

#[test]
fn zero_loss_cohort_skew_does_not_trigger_undersupplied() {
    let t = Instant::now();
    let mut l = ByteLedger::new(20_000_000, t, TICK);
    l.observe(DeliverySample {
        at: t, sent_shard_bytes: 0, offered_frames: 0, repaired_on_time: 0,
        report: Report::default(),
    });
    l.observe(DeliverySample {
        at: t + TICK, sent_shard_bytes: 30_000, offered_frames: 3, repaired_on_time: 0,
        report: Report { rx_bytes: 28_000, valid_frames: 3, shards_expected: 10, shards_received: 10, ..Default::default() },
    });
    // One in-flight frame straddles the 100 ms report cut (rx/tx = 0.65, valid < offered) with 0% shard loss.
    let at = t + 2 * TICK;
    l.observe(DeliverySample {
        at, sent_shard_bytes: 70_000, offered_frames: 6, repaired_on_time: 0,
        report: Report { rx_bytes: 54_000, valid_frames: 5, shards_expected: 10, shards_received: 10, ..Default::default() },
    });
    assert_eq!(l.signal(at), PathSignal::NoEvidence);
}

#[test]
fn mild_random_loss_with_cohort_skew_does_not_trigger_undersupplied() {
    let t = Instant::now();
    let mut l = ByteLedger::new(20_000_000, t, TICK);
    l.observe(DeliverySample {
        at: t, sent_shard_bytes: 0, offered_frames: 0, repaired_on_time: 0,
        report: Report::default(),
    });
    l.observe(DeliverySample {
        at: t + TICK, sent_shard_bytes: 30_000, offered_frames: 3, repaired_on_time: 0,
        report: Report { rx_bytes: 28_000, valid_frames: 3, shards_expected: 100, shards_received: 97, ..Default::default() },
    });
    // 3% random loss combined with 1-frame cohort skew (rx/tx = 0.65, valid < offered) must not classify as Undersupplied.
    let at = t + 2 * TICK;
    l.observe(DeliverySample {
        at, sent_shard_bytes: 70_000, offered_frames: 6, repaired_on_time: 0,
        report: Report { rx_bytes: 54_000, valid_frames: 5, shards_expected: 100, shards_received: 97, ..Default::default() },
    });
    assert_eq!(l.signal(at), PathSignal::NoEvidence);
}

#[test]
fn sustained_high_rtt_mild_loss_without_rtx_saves_enters_repair() {
    let t = Instant::now();
    let mut l = ByteLedger::new(20_000_000, t, TICK);
    l.observe(DeliverySample {
        at: t, sent_shard_bytes: 0, offered_frames: 0, repaired_on_time: 0,
        report: Report::default(),
    });
    // High-RTT link where RTX misses FRAME_DEADLINE (repaired_on_time stays 0),
    // yet 3% random loss drops a frame: enters Repair immediately on the first dropped-frame window.
    for i in 1..=2u32 {
        let at = t + TICK * i;
        l.observe(DeliverySample {
            at,
            sent_shard_bytes: 30_000 * u64::from(i),
            offered_frames: 6 * u64::from(i),
            repaired_on_time: 0,
            report: Report {
                rx_bytes: 29_000 * u64::from(i),
                valid_frames: 5 * u64::from(i),
                shards_expected: 100,
                shards_received: 97,
                ..Default::default()
            },
        });
    }
    assert_eq!(l.signal(t + TICK * 2), PathSignal::Repair { missing: 3, expected: 100 });
}

#[test]
fn cellular_fading_severe_loss_with_low_queuing_delay_preserves_fec_instead_of_undersupplied() {
    let t = Instant::now();
    let mut l = ByteLedger::new(10_000_000, t, TICK);
    l.set_queuing_delay(Duration::from_millis(8));
    l.observe(sample(t, 0, 0, 0, 0, 0));
    l.observe(DeliverySample {
        at: t + TICK,
        sent_shard_bytes: 50_000,
        offered_frames: 6,
        repaired_on_time: 0,
        report: Report { rx_bytes: 40_000, valid_frames: 5, shards_expected: 20, shards_received: 16, ..Default::default() },
    });
    // 25% burst loss with w.s > prev.s and w.d <= prev.d, but low queuing delay (no queue bloat).
    let at = t + 2 * TICK;
    l.observe(DeliverySample {
        at,
        sent_shard_bytes: 110_000,
        offered_frames: 12,
        repaired_on_time: 0,
        report: Report { rx_bytes: 80_000, valid_frames: 9, shards_expected: 20, shards_received: 15, ..Default::default() },
    });
    assert_eq!(l.signal(at), PathSignal::Repair { missing: 5, expected: 20 });
    let g = l.frame_grant(at, TICK, 0, 0, 1).unwrap();
    let committed = l.commit_frame(at, g, ShardLayout::new(12_000, 1200), 12_000);
    assert!(committed.layout().parity_shards() >= 2, "expected FEC parity shards during cellular fading");
    l.discard_unsent(committed);
}

fn queue_report(l: &mut ByteLedger, at: Instant, tx: u64, rx: u64, frames: u64,
                skipped: u64, queue: Duration, ceiling: u64) {
    let mut next = sample(at, tx, rx, frames, frames, 0);
    next.report.shards_expected = 100;
    next.report.shards_received = 98;
    l.set_queuing_delay(queue);
    l.observe_queue(next, skipped, ceiling);
    l.observe(next);
}

fn prime_good_demand(l: &mut ByteLedger, start: Instant, bytes: u64) -> (Instant, u64, u64) {
    for i in 0..=2u64 {
        queue_report(l, start + TICK*i as u32, bytes*i, bytes*i, 6*i, 0, Duration::ZERO, 25_000_000);
    }
    (start + 2*TICK, 2*bytes, 12)
}

#[test]
fn deep_queue_caps_low_loss_supply_and_holds_while_draining() {
    let start = Instant::now();
    let mut l = ByteLedger::new(25_000_000, start, Duration::from_millis(80));
    let (t, bytes, frames) = prime_good_demand(&mut l, start, 250_000);
    let q = Duration::from_millis(800);
    let ceiling = 25_000_000;
    for i in 1..=5u64 {
        let at = t + TICK * i as u32;
        queue_report(&mut l, at, bytes+50_000*i, bytes+49_000*i, frames+2*i, 4*i, q, ceiling);
        if i < 5 {
            assert!(!matches!(l.signal(at), PathSignal::Undersupplied { .. }));
        }
    }
    let at = t + 5*TICK;
    let cap = PathSignal::Undersupplied { media_bps: 1_960_000 };
    assert_eq!(l.signal(at), cap);
    assert!(l.admitter(at, 1200).admits(10_000, 9_000, at, at + TICK));
    assert!(!l.admitter(at, 1200).admits(10_000, 10_000, at, at + TICK));
    // While still draining, our own lower offered load must not spiral the cap downward.
    for i in 1..=15u64 {
        let now = at + TICK*i as u32;
        queue_report(&mut l, now, bytes+250_000+20_000*i, bytes+245_000+20_000*i,
                     frames+10+2*i, 20+2*i, q, ceiling);
        assert_eq!(l.signal(now), cap);
    }
}

#[test]
fn deep_queue_cap_releases_with_clean_delivery_and_natural_motion() {
    let start = Instant::now();
    let mut l = ByteLedger::new(8_000_000, start, Duration::from_millis(80));
    let (t, bytes, frames) = prime_good_demand(&mut l, start, 100_000);
    let q = Duration::from_millis(150);
    for i in 1..=5u64 {
        queue_report(&mut l, t + TICK*i as u32, bytes+50_000*i, bytes+49_000*i,
                     frames+2*i, 4*i, q, 8_000_000);
    }
    let mut cap = 1_960_000;
    assert_eq!(l.signal(t+5*TICK), PathSignal::Undersupplied { media_bps: cap });
    let (mut tx, mut rx, mut frames) = (bytes+250_000, bytes+245_000, frames+10);
    // During idle, a clean queue does not release the cap.
    for i in 6..=11u32 {
        queue_report(&mut l, t + TICK*i, tx, rx, frames, 20, Duration::ZERO, 8_000_000);
    }
    assert_eq!(l.signal(t+11*TICK), PathSignal::Undersupplied { media_bps: cap });
    for i in 12..=60u32 {
        let step = cap / 80;
        tx += step; rx += step; frames += 4;
        let now = t + TICK*i;
        queue_report(&mut l, now, tx, rx, frames, 20, Duration::ZERO, 8_000_000);
        match l.signal(now) {
            PathSignal::Undersupplied { media_bps } => {
                assert!(media_bps >= cap && media_bps <= cap * 5 / 4);
                cap = media_bps;
            }
            PathSignal::NoEvidence => {
                assert!(cap >= 8_000_000);
                return;
            }
            other => panic!("unexpected signal on healthy motion: {other:?}"),
        }
    }
    panic!("clean path never regained the native ceiling");
}

#[test]
fn recovery_probe_rolls_back_before_refilling_the_queue() {
    let start = Instant::now();
    let mut l = ByteLedger::new(8_000_000, start, Duration::from_millis(80));
    let (t, bytes, frames) = prime_good_demand(&mut l, start, 100_000);
    for i in 1..=5u64 {
        queue_report(&mut l, t + TICK*i as u32, bytes+50_000*i, bytes+49_000*i,
                     frames+2*i, 4*i, Duration::from_millis(150), 8_000_000);
    }
    let drained = PathSignal::Undersupplied { media_bps: 1_960_000 };
    assert_eq!(l.signal(t+5*TICK), drained);
    for i in 1..=5u64 {
        queue_report(&mut l, t + TICK*(5+i) as u32, bytes+250_000+25_000*i,
                     bytes+245_000+25_000*i, frames+10+4*i, 20, Duration::ZERO, 8_000_000);
    }
    assert_eq!(l.signal(t+10*TICK), PathSignal::Undersupplied { media_bps: 2_450_000 });
    queue_report(&mut l, t + 11*TICK, bytes+400_000, bytes+395_000,
                 frames+34, 20, Duration::from_millis(60), 8_000_000);
    assert_eq!(l.signal(t+11*TICK), drained);
}

#[test]
fn high_reverse_rtt_without_forward_media_pressure_is_not_undersupply() {
    let t = Instant::now();
    let mut l = ByteLedger::new(25_000_000, t, Duration::from_millis(80));
    let q = Duration::from_millis(150);
    for i in 0..=20u64 {
        let rx = if i == 1 { 0 } else { 50_000*i };
        let at = t + TICK*i as u32;
        queue_report(&mut l, at, 50_000*i, rx, 6*i, 0, q, 25_000_000);
        assert!(!matches!(l.signal(at), PathSignal::Undersupplied { .. }));
    }
    for i in 1..=10u64 {
        let at = t + TICK*(20+i) as u32;
        queue_report(&mut l, at, 1_000_000+512*i, 1_000_000+512*i, 120+i, 0, q, 25_000_000);
        assert!(!matches!(l.signal(at), PathSignal::Undersupplied { .. }));
    }
}

#[test]
fn reverse_report_gap_and_local_pressure_without_forward_rate_loss_do_not_cap() {
    let start = Instant::now();
    let mut l = ByteLedger::new(25_000_000, start, Duration::from_millis(80));
    let (t, bytes, frames) = prime_good_demand(&mut l, start, 50_000);
    for i in 1..=12u64 {
        let at = t + TICK*i as u32;
        queue_report(&mut l, at, bytes+50_000*i, bytes+50_000*(i-1),
                     frames+6*i, 2*i, Duration::from_millis(150), 25_000_000);
        assert!(!matches!(l.signal(at), PathSignal::Undersupplied { .. }));
    }
}

#[test]
fn transient_queue_spike_cannot_establish_a_sustained_shortfall() {
    let t = Instant::now();
    let mut l = ByteLedger::new(25_000_000, t, Duration::from_millis(80));
    for i in 0..=9u64 {
        let at = t + i as u32*TICK;
        let q = Duration::from_millis(if i % 3 == 0 { 150 } else { 10 });
        queue_report(&mut l, at, 50_000*i, 49_000*i, 2*i, 4*i, q, 25_000_000);
        assert!(!matches!(l.signal(at), PathSignal::Undersupplied { .. }));
    }
}