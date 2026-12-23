//! One direction on the selected path. Native QUIC owns congestion control and pacing.
//! Times are supplied by the caller; all byte amounts are application-wire bytes.

use std::time::{Duration, Instant};

use crate::{fec::{ParityBudget, ShardLayout}, wire::Report};

// Keep fractional service across separate charges, even below one byte per tick.
const BYTE: u128 = 8_000_000_000;
fn service(bps: u64, span: Duration) -> u128 { u128::from(bps) * span.as_nanos() }
fn bytes(units: u128) -> usize { (units / BYTE).min(usize::MAX as u128) as usize }

/// A matched measurement cut under *natural media demand*. `at` identifies the
/// measurement end (not the feedback packet's arrival time). Sender counters
/// cover the same cohort as the receiver report, on the same path. Use only
/// successful shard sends for S, including headers/padding/FEC/RTX, not audio
/// or QUIC-level bytes. A repaired frame counts only if repair saved it on time
/// (ordinary selective RTX also supplies evidence before the first FEC grant).
#[derive(Clone, Copy, Debug)]
pub struct DeliverySample {
    pub at: Instant,
    pub report: Report,
    pub sent_shard_bytes: u64,
    pub offered_frames: u64,
    pub repaired_on_time: u64,
}

#[derive(Clone, Copy)]
struct Window { s: f64, d: f64, completion: f64 }

struct QueueCap {
    media_bps: u64,
    draining: bool,
    probe_base: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathSignal {
    NoEvidence,
    /// Repair per data byte, priced from measured first-transmission loss.
    Repair { missing: u32, expected: u32 },
    /// For layer 2. Cap video wire demand at measured delivery, not a QUIC floor.
    Undersupplied { media_bps: u64 },
}

/// One encoder opportunity. Dropping an unused grant spends nothing.
pub struct VideoGrant {
    pub payload_bytes: usize,
    repair_bytes: usize,
}

/// A committed layout. Account each accepted batch, or release its unsent tail on cancellation.
#[must_use]
pub struct CommittedFrame {
    layout: ShardLayout,
    remaining: usize,
}

impl CommittedFrame {
    pub fn layout(&self) -> ShardLayout { self.layout }
}

pub struct ByteLedger {
    bps: u64,
    at: Instant,
    outstanding: u128,
    reserved_shards: usize,
    // Last measured (first-send data datagram bytes, codec payload bytes).
    overhead: (usize, usize),
    playout: Duration,
    parity: ParityBudget,
    last: Option<DeliverySample>,
    previous: Option<Window>,
    evidence: Option<(Instant, PathSignal)>,
    recent_saved_until: Option<Instant>,
    recent_loss: Option<(Instant, u32, u32)>,
    queuing_delay: Option<Duration>,
    queue_window: Option<(DeliverySample, u64)>,
    queue_cap: Option<QueueCap>,
    clean_bps: Option<u64>,
}

impl ByteLedger {
    pub fn new(bps: u64, now: Instant, playout: Duration) -> Self {
        Self { bps, at: now, outstanding: 0, reserved_shards: 0, overhead: (1, 1), playout,
            parity: ParityBudget::new(playout.max(Duration::from_secs(1))), last: None, previous: None,
            evidence: None, recent_saved_until: None, recent_loss: None, queuing_delay: None,
            queue_window: None, queue_cap: None, clean_bps: None }
    }

    /// Supply measured queuing delay (e.g. `srtt - min_rtt`) so cellular burst fading
    /// with low queuing delay keeps FEC active instead of tripping `Undersupplied`.
    pub fn set_queuing_delay(&mut self, delay: Duration) {
        if self.queuing_delay.is_some_and(|old| (old > self.playout) != (delay > self.playout)) {
            self.queue_window = None;
        }
        self.queuing_delay = Some(delay);
    }

    /// True while measured network queuing delay exceeds the playout budget.
    pub fn standing_queue(&self) -> bool {
        self.queuing_delay.is_some_and(|d| d > self.playout)
    }

    /// Detect sustained deep-queue bufferbloat under low loss (where BBRv3's
    /// `max_bw` ages slowly), drain at half delivered rate, and probe back up
    /// once queuing delay clears under natural media demand.
    pub fn observe_queue(&mut self, next: DeliverySample, skipped: u64, ceiling: u64) {
        let Some(old) = self.last else { return; };
        if next.at <= old.at || next.sent_shard_bytes < old.sent_shard_bytes
            || next.offered_frames < old.offered_frames || next.repaired_on_time < old.repaired_on_time
            || next.report.rx_bytes < old.report.rx_bytes || next.report.valid_frames < old.report.valid_frames
        {
            return;
        }
        let high = self.queuing_delay.is_some_and(|d| d > self.playout);
        let low = self.queuing_delay.is_some_and(|d| d < self.playout / 2);

        if !high && self.queue_cap.is_none() {
            let span = next.at.duration_since(old.at);
            let tx = next.sent_shard_bytes - old.sent_shard_bytes;
            let rx = next.report.rx_bytes - old.report.rx_bytes;
            if low && span >= self.playout / 2 && next.offered_frames - old.offered_frames >= 2
                && rx.saturating_mul(10) >= tx.saturating_mul(9)
            {
                let rate = (rx as f64 * 8.0 / span.as_secs_f64()) as u64;
                let rate = self.previous.map_or(rate, |p| rate.min((p.d * 8.0) as u64));
                if rate > 0 { self.clean_bps = Some(rate); }
            }
            self.queue_window = None;
            return;
        }

        if !low && let Some(base) = self.queue_cap.as_ref().and_then(|c| c.probe_base) {
            self.advance(next.at);
            if let Some(cap) = &mut self.queue_cap {
                cap.media_bps = base;
                cap.probe_base = None;
            }
            self.queue_window = None;
        }

        let (first, first_skipped) = *self.queue_window.get_or_insert((next, skipped));
        let span = next.at.duration_since(first.at);
        if span < self.playout.saturating_mul(4) {
            return;
        }
        let tx = next.sent_shard_bytes - first.sent_shard_bytes;
        let rx = next.report.rx_bytes - first.report.rx_bytes;
        let frames = next.offered_frames - first.offered_frames;
        let blocked = skipped.saturating_sub(first_skipped);
        let delivered_bps = (rx as f64 * 8.0 / span.as_secs_f64()) as u64;
        self.queue_window = Some((next, skipped));
        self.advance(next.at);

        if high && rx > 0 && self.queue_cap.as_ref().is_none_or(|c| !c.draining) {
            let drop_from_clean = self.clean_bps
                .is_some_and(|good| delivered_bps.saturating_mul(10) < good.saturating_mul(7));
            let byte_deficit = rx.saturating_mul(10) < tx.saturating_mul(9);
            if (blocked >= 4 || byte_deficit)
                && (drop_from_clean || (self.clean_bps.is_none() && byte_deficit))
            {
                self.queue_cap = Some(QueueCap {
                    media_bps: (delivered_bps / 2).max(1),
                    draining: true,
                    probe_base: None,
                });
            }
        } else if low && let Some(cap) = &mut self.queue_cap {
            let offered_bps = (tx as f64 * 8.0 / span.as_secs_f64()) as u64;
            if frames > 0 && tx > 0 && rx > 0 && rx.saturating_mul(10) >= tx.saturating_mul(9)
                && (blocked > 0 || offered_bps.saturating_mul(5) >= cap.media_bps.saturating_mul(4))
            {
                if cap.media_bps >= ceiling {
                    self.queue_cap = None;
                } else {
                    cap.draining = false;
                    cap.probe_base = Some(cap.media_bps.min(delivered_bps.max(1)));
                    cap.media_bps = (cap.media_bps.saturating_mul(5) / 4).min(ceiling);
                }
            }
        }
    }

    fn advance(&mut self, now: Instant) {
        if now <= self.at { return; }
        let drained = if let Some(cap) = &self.queue_cap {
            service(self.bps.min(cap.media_bps), now.duration_since(self.at))
        } else { match self.evidence {
            Some((until, PathSignal::Undersupplied { media_bps })) if self.at < until => {
                let cap = self.bps.min(media_bps);
                if now <= until {
                    service(cap, now.duration_since(self.at))
                } else {
                    service(cap, until.duration_since(self.at))
                        + service(self.bps, now.duration_since(until))
                }
            }
            _ => service(self.bps, now.duration_since(self.at)),
        } };
        self.outstanding = self.outstanding.saturating_sub(drained);
        self.at = now;
    }

    /// Supply the native estimate for the current path.
    pub fn set_path(&mut self, bps: u64, now: Instant) {
        self.advance(now);
        self.bps = bps;
    }

    /// Charge actual control, audio/RED, or accepted selective RTX bytes once.
    /// For first-send data and parity use `shards_sent` against the committed layout.
    pub fn charge_sent(&mut self, now: Instant, wire_bytes: usize) {
        self.advance(now);
        self.outstanding += wire_bytes as u128 * BYTE;
    }

    /// Clear outstanding debt once a reliable recovery keyframe is accepted onto the stream.
    pub fn settle_outstanding(&mut self, now: Instant) {
        self.advance(now);
        self.outstanding = 0;
    }

    /// Reserve *yet to be sent* control and audio first. Never bank unused idle
    /// time. None means reduce cadence/resolution or suspend; no bitrate floor.
    pub fn frame_grant(&mut self, now: Instant, interval: Duration, control: usize, audio: usize,
                       min_payload: usize) -> Option<VideoGrant> {
        self.advance(now);
        let mut media = bytes(service(self.bps, interval).saturating_sub(self.outstanding))
            .saturating_sub(self.reserved_shards).saturating_sub(control).saturating_sub(audio);
        let repair_bytes = match self.signal(now) {
            PathSignal::Undersupplied { media_bps } => {
                let cap = bytes(service(media_bps, interval).saturating_sub(self.outstanding))
                    .saturating_sub(self.reserved_shards);
                media = media.min(cap);
                0
            }
            PathSignal::Repair { missing, expected } =>
                (media as u128 * u128::from(missing) / (u128::from(expected) + u128::from(missing))) as usize,
            PathSignal::NoEvidence => 0,
        };
        let (wire, payload) = self.overhead;
        let payload_bytes = ((media - repair_bytes) as u128 * payload as u128 / wire as u128) as usize;
        (payload_bytes >= min_payload.max(1)).then_some(VideoGrant { payload_bytes, repair_bytes })
    }

    /// Commit a complete encoded frame for transmission. The returned layout
    /// (`frame.layout()`) is the one to pass to `encode_frame_parts_with_layout`. Reserve its exact
    /// geometry once, even when the encoder overshot; the next grant repays it.
    pub fn commit_frame(&mut self, now: Instant, grant: VideoGrant, data: ShardLayout,
                        codec_payload: usize) -> CommittedFrame {
        self.commit_frame_with_min_parity(now, grant, data, codec_payload, 0)
    }

    /// Like `commit_frame`, but guarantees at least `min_parity` Reed-Solomon parity shards
    /// (e.g. to protect large datagram keyframes against single-shard loss).
    pub fn commit_frame_with_min_parity(
        &mut self,
        now: Instant,
        grant: VideoGrant,
        data: ShardLayout,
        codec_payload: usize,
        min_parity: usize,
    ) -> CommittedFrame {
        let first = data.wire_bytes();
        assert!(data.parity_shards() == 0 && codec_payload > 0 && codec_payload <= first);
        let repair = match self.signal(now) {
            PathSignal::Repair { missing, expected } =>
                ((first as u128 * u128::from(missing) / u128::from(expected)) as usize).min(grant.repair_bytes),
            _ => 0,
        };
        let mut layout = self.parity.allocate(data, repair, now);
        if layout.parity_shards() < min_parity {
            layout = layout.with_parity(min_parity);
        }
        self.overhead = (first, codec_payload);
        self.reserved_shards += layout.wire_bytes();
        CommittedFrame { layout, remaining: layout.data_shards() + layout.parity_shards() }
    }

    /// Move accepted datagrams from the reservation into actual wire spending.
    /// A stalled local queue cannot silently pay off bytes that have not left it.
    pub fn shards_sent(&mut self, now: Instant, frame: &mut CommittedFrame, count: usize) {
        assert!(count <= frame.remaining);
        let sent = count * frame.layout.datagram_size();
        self.reserved_shards -= sent;
        frame.remaining -= count;
        self.charge_sent(now, sent);
    }

    /// Cancelling a partly submitted frame never rebates already sent datagrams.
    pub fn discard_unsent(&mut self, frame: CommittedFrame) {
        self.reserved_shards -= frame.remaining * frame.layout.datagram_size();
    }

    pub fn signal(&self, now: Instant) -> PathSignal {
        if let Some(cap) = &self.queue_cap {
            return PathSignal::Undersupplied { media_bps: cap.media_bps };
        }
        self.evidence.filter(|(until, _)| now < *until).map_or(PathSignal::NoEvidence, |(_, s)| s)
    }

    /// Two adjacent measured intervals are needed to compare rates. Do not
    /// substitute ACK arrival spacing or use a flat RTT as evidence of spare
    /// capacity. Stale and regressive reports do not change state.
    pub fn observe(&mut self, next: DeliverySample) {
        let Some(old) = self.last else { self.last = Some(next); return };
        if next.at <= old.at || next.sent_shard_bytes < old.sent_shard_bytes ||
           next.offered_frames < old.offered_frames || next.repaired_on_time < old.repaired_on_time ||
           next.report.rx_bytes < old.report.rx_bytes || next.report.valid_frames < old.report.valid_frames { return; }
        let span = next.at.duration_since(old.at);
        let offered = next.offered_frames - old.offered_frames;
        let tx = next.sent_shard_bytes - old.sent_shard_bytes;
        let rx = next.report.rx_bytes - old.report.rx_bytes;
        let valid = next.report.valid_frames - old.report.valid_frames;
        let saved = next.repaired_on_time - old.repaired_on_time;
        self.last = Some(next);
        if offered == 0 || tx == 0 {
            return;
        }
        let expected = next.report.shards_expected;
        let missing = expected.saturating_sub(next.report.shards_received);
        let pair_window = span.saturating_mul(4);
        if saved != 0 {
            self.recent_saved_until = Some(next.at + pair_window);
        }
        if missing != 0 {
            self.recent_loss = Some((next.at + pair_window, missing, expected));
        }
        let prior_signal = self.evidence.take();
        let w = Window { s: tx as f64 / span.as_secs_f64(), d: rx as f64 / span.as_secs_f64(),
            completion: (valid as f64 / offered as f64).min(1.0) };
        let Some(prev) = self.previous.replace(w) else { return };
        let has_recent_save = self.recent_saved_until.is_some_and(|u| next.at <= u);
        let effective_loss = self.recent_loss.filter(|(u, _, _)| next.at <= *u).map(|(_, m, e)| (m, e));
        let fresh_repair = (saved != 0 && effective_loss.is_some()) || (missing != 0 && has_recent_save);
        let unassisted = (valid.saturating_sub(saved) as f64 / offered as f64).min(1.0);
        let improvement = w.s > prev.s && w.d > prev.d && w.completion > prev.completion &&
            unassisted <= prev.completion;
        let steady_repair = valid == offered && prev.completion >= 1.0 && unassisted < 1.0 && w.d > 0.0;
        let active_repair = prior_signal.filter(|(until, s)| next.at <= *until && matches!(s, PathSignal::Repair { .. }));
        let sustained_repair = active_repair.is_some() && w.d > 0.0 && w.completion >= prev.completion;
        let severe_gap = rx > 0 && rx.saturating_mul(10) < tx.saturating_mul(9);
        let severe_loss = effective_loss
            .is_some_and(|(m, e)| e > 0 && u64::from(m).saturating_mul(10) >= u64::from(e));
        let low_queue = self.queuing_delay.is_some_and(|d| d < self.playout / 2);
        let mild_repair = !severe_gap && rx > 0 && w.d > 0.0;
        let fading_loss = low_queue && severe_loss && w.d > 0.0;
        let sustained_unrepaired = missing > 0 && valid < offered && saved == 0
            && ((!severe_loss && !severe_gap) || fading_loss)
            && effective_loss.is_some();
        let sustained_undersupplied = !low_queue
            && prior_signal.is_some_and(|(until, s)| next.at <= until && matches!(s, PathSignal::Undersupplied { .. }))
            && severe_loss && severe_gap && valid < offered && w.d <= prev.d;
        if (!low_queue && severe_loss && w.s > prev.s && w.d <= prev.d && severe_gap && valid < offered && w.completion <= prev.completion)
            || sustained_undersupplied
        {
            self.recent_saved_until = None;
            self.evidence = Some((next.at + span.saturating_mul(2), PathSignal::Undersupplied { media_bps: (w.d * 8.0) as u64 }));
        } else if (fresh_repair || sustained_unrepaired || fading_loss)
            && let Some((m, e)) = effective_loss
            && (improvement || steady_repair || sustained_repair || mild_repair || fading_loss)
        {
            self.evidence = Some((next.at + span.saturating_mul(3), PathSignal::Repair { missing: m, expected: e }));
        } else if let Some((until, sig)) = active_repair {
            self.evidence = Some((until, sig));
        } else {
            self.evidence = Some((next.at + span.saturating_mul(2), PathSignal::NoEvidence));
        }
    }

    /// A snapshot for the current send attempt; pass the real unsent queue size.
    pub fn admitter(&self, now: Instant, max_datagram: usize) -> DeadlineAdmitter {
        let bps = match self.signal(now) {
            PathSignal::Undersupplied { media_bps } => self.bps.min(media_bps),
            _ => self.bps,
        };
        DeadlineAdmitter { bps, watermark: max_datagram.max(bytes(service(bps, self.playout))) }
    }
}

/// No timer, packet scheduler, or simulated queue: QUIC owns pacing.
pub struct DeadlineAdmitter { bps: u64, watermark: usize }

/// Keep with a cached frame, not with each incoming resend request.
#[derive(Default)]
pub struct RtxOnce { used: bool }

impl DeadlineAdmitter {
    /// Same queue for first transmissions, parity and selective retransmission.
    pub fn admits(&self, queued: usize, incoming: usize, now: Instant, deadline: Instant) -> bool {
        now < deadline && incoming != 0 && incoming <= self.watermark.saturating_sub(queued)
    }

    /// Reserve at most one nonempty selected round. Estimate finish of its
    /// *last* shard, behind the actual queue plus one RTT, before admitting any.
    pub fn admit_rtx(&self, round: &mut RtxOnce, queued: usize, selected: usize,
                     now: Instant, deadline: Instant, rtt: Duration) -> bool {
        if round.used || !self.admits(queued, selected, now, deadline) { return false; }
        let available = deadline.duration_since(now).saturating_sub(rtt);
        if (queued as u128 + selected as u128) * BYTE > service(self.bps, available) { return false; }
        round.used = true;
        true
    }
}
