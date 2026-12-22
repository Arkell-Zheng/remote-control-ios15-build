//! Viewer-side datagram ordering and reliable keyframe recovery. All time is supplied by the caller.
use std::{
    collections::{BTreeMap, HashSet},
    time::{Duration, Instant},
};

use crate::proto::{FRAME_HDR, FrameHeader, KeyframeStreamHeader, Msg};

/// Minimum time the FEC assembler keeps a frame open after its latest shard.
pub const FRAME_LINGER: Duration = Duration::from_millis(150);
/// Floor for waiting on an out-of-order gap before declaring loss (scales with SRTT).
const GAP_WAIT_MIN: Duration = Duration::from_millis(12);
/// Floor/cap for delaying a selective resend request after a later frame arrives (scales with SRTT).
const RESEND_AFTER_MIN: Duration = Duration::from_millis(3);
const RESEND_AFTER_MAX: Duration = Duration::from_millis(30);
/// Floor for requesting a tail resend on the newest incomplete frame (scales with SRTT).
const TAIL_WAIT_MIN: Duration = Duration::from_millis(50);
/// What shards sent again may take beyond one and a half round trips.
pub const RESEND_SLACK: Duration = Duration::from_millis(60);
/// Floor for declaring an incomplete frame stuck when nothing follows it (scales with SRTT).
const STUCK_WAIT_MIN: Duration = Duration::from_millis(150);
/// How often the viewer reports what arrived.
pub const REPORT_EVERY: Duration = Duration::from_millis(100);
/// More frames than this missing at once (an outage, not a loss): a key
/// frame costs less than sending them all again.
const BEHIND_MAX: u32 = 8;

pub struct Delivered {
    /// Generation stamped by the sender; keep it with the frame through decoder output.
    pub epoch: u32,
    pub frame: u32,
    pub header: FrameHeader,
    /// Annex B access unit (H.264, or HEVC if header.hevc).
    pub data: bytes::Bytes,
    pub complete_at: Instant,
}

#[derive(Default)]
enum Phase {
    #[default]
    Start,
    Waiting,
    Decoding { frame: u32, received: Instant },
    Playing { next: u32 },
}

#[derive(Default)]
pub struct Reorder {
    epoch: u32,
    phase: Phase,
    pending: BTreeMap<u32, Delivered>,
    gap_since: Option<Instant>,
    incomplete: BTreeMap<u32, Instant>,
    behind: BTreeMap<u32, Instant>,
    asked: HashSet<u32>,
    newest: Option<u32>,
    lost_at: Option<Instant>,
    last_out: Option<Instant>,
    /// Time to receive a usable recovery frame, published only after decoder confirmation.
    pub recovered: Option<(Duration, Option<Duration>)>,
    pub key_requests: u64,
    pub lost: u64,
    pub rtt: Duration,
    pub resend_asked: u64,
    pub resend_saved: u64,
}

impl Reorder {
    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    pub fn next(&self) -> Option<u32> {
        match self.phase {
            Phase::Playing { next } => Some(next),
            _ => None,
        }
    }

    /// A display/codec change or cancelled recovery explicitly supersedes this generation.
    /// A late cancellation may not restart a newer generation.
    pub fn restart_epoch(&mut self, epoch: u32) -> Option<Msg> {
        if epoch != self.epoch {
            return None;
        }
        Some(self.request_key())
    }

    /// The decoder dropped a frame and its dependents. Repeated loss reports do nothing.
    pub fn mark_need_key(&mut self, epoch: u32, now: Instant) -> Option<Msg> {
        if epoch == self.epoch && matches!(self.phase, Phase::Decoding { .. } | Phase::Playing { .. }) {
            Some(self.lose_chain(now))
        } else {
            None
        }
    }

    fn lose_chain(&mut self, now: Instant) -> Msg {
        self.lost += 1;
        self.lost_at = Some(now);
        self.request_key()
    }

    fn request_key(&mut self) -> Msg {
        self.epoch = self.epoch.wrapping_add(1);
        self.phase = Phase::Waiting;
        self.recovered = None;
        self.pending.clear();
        self.incomplete.clear();
        self.behind.clear();
        self.asked.clear();
        self.newest = None;
        self.gap_since = None;
        self.key_requests += 1;
        Msg::NeedKey { epoch: self.epoch }
    }

    /// The complete keyframe from STREAM_KEYFRAME. Return it for decoding exactly once.
    /// Neither reception nor decoder enqueue opens the P-frame gate.
    pub fn keyframe_received(&mut self, h: KeyframeStreamHeader, payload: bytes::Bytes, now: Instant) -> Option<Delivered> {
        if h.epoch != self.epoch || !matches!(self.phase, Phase::Waiting) || payload.len() != h.len as usize {
            return None;
        }
        let (header, _) = FrameHeader::parse(&payload)?;
        if !header.key || !matches!((h.codec, header.hevc, header.yuv444), (0, false, false) | (1, true, false) | (2, true, true)) {
            return None;
        }
        self.phase = Phase::Decoding { frame: h.frame, received: now };
        Some(Delivered { epoch: h.epoch, frame: h.frame, header, data: payload.slice(FRAME_HDR..), complete_at: now })
    }

    /// Call only when the decoder actually outputs the keyframe image.
    pub fn key_decoded(&mut self, epoch: u32, frame: u32) -> Option<Msg> {
        let Phase::Decoding { frame: expected, received } = self.phase else { return None };
        if epoch != self.epoch || frame != expected {
            return None;
        }
        self.phase = Phase::Playing { next: frame.wrapping_add(1) };
        self.recovered = self.lost_at.take().map(|t| {
            (received.duration_since(t), self.last_out.map(|before| received.duration_since(before)))
        });
        self.last_out = Some(received);
        Some(Msg::KeyReady { epoch, frame })
    }

    /// Only datagrams in the live reference chain participate in selective repair.
    pub fn on_shard(&mut self, epoch: u32, frame: u32, now: Instant) {
        let Some(n) = self.next() else { return };
        if epoch != self.epoch || frame < n || self.pending.contains_key(&frame) {
            return;
        }
        self.incomplete.insert(frame, now);
        if self.newest.is_none_or(|m| frame > m) {
            if frame - n <= BEHIND_MAX {
                for f in n..frame {
                    if !self.pending.contains_key(&f) {
                        self.behind.entry(f).or_insert(now);
                    }
                }
            }
            self.newest = Some(frame);
        }
    }

    fn resend_after(&self) -> Duration {
        RESEND_AFTER_MIN.max(self.rtt / 4).min(RESEND_AFTER_MAX)
    }

    fn gap_wait(&self) -> Duration {
        GAP_WAIT_MIN.max(self.rtt / 2)
    }

    fn tail_wait(&self) -> Duration {
        TAIL_WAIT_MIN.max(self.rtt.mul_f64(1.25))
    }

    fn stuck_wait(&self) -> Duration {
        STUCK_WAIT_MIN.max(self.rtt.saturating_mul(2))
    }

    /// Assembler linger duration matched to the current SRTT so resent shards still find their frame.
    pub fn frame_linger(&self) -> Duration {
        FRAME_LINGER.max(self.tail_wait() + self.rtt.mul_f64(1.5) + RESEND_SLACK)
    }

    /// One selective repair per missing frame; QUIC, not this map, repairs keyframe streams.
    pub fn resends(&mut self, now: Instant) -> Vec<u32> {
        let resend_after = self.resend_after();
        let tail_wait = self.tail_wait();
        let mut out: Vec<_> = self.behind.iter()
            .filter(|&(f, t)| now.duration_since(*t) >= resend_after && !self.asked.contains(f))
            .map(|(&f, _)| f)
            .collect();
        if let Some((&f, &t)) = self.incomplete.last_key_value()
            && self.newest == Some(f)
            && now.duration_since(t) >= tail_wait
            && !self.asked.contains(&f)
        {
            out.push(f);
        }
        self.asked.extend(&out);
        self.resend_asked += out.len() as u64;
        out
    }

    fn waits(&self, f: u32) -> (Duration, Duration) {
        let gap = self.gap_wait();
        let stuck = self.stuck_wait();
        if self.asked.contains(&f) {
            let back = self.rtt.mul_f64(1.5) + RESEND_SLACK;
            (gap.max(self.resend_after() + back), stuck.max(self.tail_wait() + back))
        } else {
            (gap, stuck)
        }
    }

    /// A complete datagram frame. It cannot start or recover a chain.
    pub fn push_into(&mut self, d: Delivered, now: Instant, out: &mut Vec<Delivered>) {
        let Some(mut n) = self.next() else { return };
        let frame = d.frame;
        if d.epoch != self.epoch || frame < n {
            return;
        }
        self.incomplete.remove(&frame);
        self.behind.remove(&frame);
        if self.asked.remove(&frame) {
            self.resend_saved += 1;
        }
        if frame != n && !d.header.key {
            self.pending.entry(frame).or_insert(d);
            self.gap_since.get_or_insert(now);
            return;
        }
        // A normal intra frame in an already-live epoch can skip an earlier gap.
        if frame != n {
            self.pending.retain(|&f, _| f > frame);
            self.incomplete.retain(|&f, _| f > frame);
            self.behind.retain(|&f, _| f > frame);
            self.asked.retain(|&f| f > frame);
        }
        out.push(d);
        n = frame.wrapping_add(1);
        while let Some(d) = self.pending.remove(&n) {
            out.push(d);
            n = n.wrapping_add(1);
        }
        self.phase = Phase::Playing { next: n };
        self.gap_since = (!self.pending.is_empty()).then_some(now);
        self.last_out = Some(now);
    }

    /// Earliest time without new input at which a resend or loss decision is due.
    pub fn next_deadline(&self, now: Instant) -> Option<Instant> {
        if matches!(self.phase, Phase::Start) {
            return Some(now);
        }
        let n = self.next()?;
        // Loss expiry is strict; resend thresholds are inclusive.
        let after = Duration::from_nanos(1);
        let mut earliest = self.gap_since.map(|t| t + self.waits(n).0 + after);
        let mut schedule = |t: Instant| {
            earliest = Some(earliest.map_or(t, |prev| prev.min(t)));
        };
        let tail_wait = self.tail_wait();
        let resend_after = self.resend_after();
        for (&f, &t) in &self.incomplete {
            schedule(t + self.waits(f).1 + after);
            if self.newest == Some(f) && !self.asked.contains(&f) {
                schedule(t + tail_wait);
            }
        }
        for (&f, &t) in &self.behind {
            if !self.asked.contains(&f) {
                schedule(t + resend_after);
            }
        }
        earliest
    }

    /// The initial tick requests the first epoch. No retries while waiting for the stream or decoder.
    pub fn tick(&mut self, now: Instant) -> Option<Msg> {
        if matches!(self.phase, Phase::Start) {
            return Some(self.request_key());
        }
        let n = self.next()?;
        let gap = self.gap_since.is_some_and(|t| now.duration_since(t) > self.waits(n).0);
        let stuck = self.incomplete.iter().any(|(&f, &t)| now.duration_since(t) > self.waits(f).1);
        (gap || stuck).then(|| self.lose_chain(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(epoch: u32, id: u32, key: bool, t: Instant) -> Delivered {
        Delivered {
            epoch,
            frame: id,
            header: FrameHeader { key, hevc: false, yuv444: false, width: 64, height: 64, host_us: 0 },
            data: bytes::Bytes::from_static(&[0, 0, 1, 0x65]),
            complete_at: t,
        }
    }

    fn receive(r: &mut Reorder, key: Delivered) -> Option<Delivered> {
        let mut bytes = key.header.to_bytes().to_vec();
        bytes.extend_from_slice(&key.data);
        let header = KeyframeStreamHeader { epoch: key.epoch, codec: 0, frame: key.frame, len: bytes.len() as u32 };
        let parsed = KeyframeStreamHeader::parse(&header.to_bytes(), 4096).unwrap();
        r.keyframe_received(parsed, bytes.into(), key.complete_at)
    }

    fn need(epoch: u32) -> Option<Msg> { Some(Msg::NeedKey { epoch }) }
    fn ready(epoch: u32, frame: u32) -> Option<Msg> { Some(Msg::KeyReady { epoch, frame }) }

    fn decode(r: &mut Reorder, epoch: u32, id: u32, t: Instant) {
        let key = receive(r, frame(epoch, id, true, t)).unwrap();
        assert_eq!(&key.data[..], &[0, 0, 1, 0x65]);
        assert_eq!((key.epoch, key.frame), (epoch, id));
        assert_eq!(r.key_decoded(epoch, id), ready(epoch, id));
    }

    fn playing(t: Instant) -> Reorder {
        let mut r = Reorder { rtt: Duration::from_millis(20), ..Default::default() };
        assert_eq!(r.tick(t), need(1));
        decode(&mut r, 1, 0, t);
        r
    }

    fn push(r: &mut Reorder, epoch: u32, id: u32, key: bool, t: Instant) -> Vec<u32> {
        let mut out = Vec::new();
        r.push_into(frame(epoch, id, key, t), t, &mut out);
        out.iter().map(|d| d.frame).collect()
    }

    #[test]
    fn stream_payload_is_exact_and_codec_matches_before_decoder_handoff() {
        let t = Instant::now();
        let mut r = Reorder::default();
        assert_eq!(r.tick(t), need(1));
        for (codec, hevc, yuv444) in [(0, false, false), (1, true, false), (2, true, true)] {
            let epoch = r.epoch();
            let mut key = frame(epoch, 7, true, t);
            key.header.hevc = hevc;
            key.header.yuv444 = yuv444;
            let payload = [key.header.to_bytes().as_slice(), &key.data].concat();
            let h = KeyframeStreamHeader { epoch, codec, frame: 7, len: payload.len() as u32 };
            let header = KeyframeStreamHeader::parse(&h.to_bytes(), 4096).unwrap();
            let bytes = bytes::Bytes::from(payload);
            assert!(r.keyframe_received(header, bytes.slice(..bytes.len() - 1), t).is_none());
            assert!(r.keyframe_received(KeyframeStreamHeader { codec: (codec + 1) % 3, ..header }, bytes.clone(), t).is_none());
            assert_eq!(r.key_decoded(epoch, 7), None);
            let delivered = r.keyframe_received(header, bytes, t).unwrap();
            assert_eq!((delivered.epoch, delivered.frame, delivered.header, delivered.data), (epoch, 7, key.header, key.data));
            assert_eq!(r.key_decoded(epoch, 7), ready(epoch, 7));
            assert_eq!(r.restart_epoch(epoch), need(epoch + 1));
        }
    }

    #[test]
    fn first_key_requires_stream_and_actual_matching_decode() {
        let t = Instant::now();
        let later = t + Duration::from_secs(20);
        let mut r = Reorder::default();
        assert_eq!(r.next_deadline(t), Some(t));
        assert_eq!(r.tick(t), need(1));
        assert_eq!(r.tick(later), None);
        assert_eq!(r.key_decoded(1, 10), None);
        for id in 10..50 {
            r.on_shard(1, id, t);
            assert!(push(&mut r, 1, id, true, t).is_empty());
        }
        assert!(receive(&mut r, frame(1, 10, false, t)).is_none());
        assert!(receive(&mut r, frame(2, 10, true, t)).is_none());
        assert!(receive(&mut r, frame(1, 10, true, t)).is_some());
        assert!(receive(&mut r, frame(1, 12, true, t)).is_none());
        assert_eq!(r.key_decoded(1, 11), None);
        assert_eq!(r.key_decoded(2, 10), None);
        assert!(push(&mut r, 1, 11, false, t).is_empty());
        assert_eq!(r.next(), None);
        assert_eq!(r.next_deadline(later), None);
        assert!(r.resends(later).is_empty());
        assert_eq!(r.key_decoded(1, 10), ready(1, 10));
        assert_eq!(r.key_decoded(1, 10), None);
        assert!(receive(&mut r, frame(1, 10, true, t)).is_none());
        assert_eq!(push(&mut r, 1, 11, false, later), [11]);
        assert_eq!((r.key_requests, r.lost, r.resend_asked), (1, 0, 0));
    }

    #[test]
    fn one_request_per_break_cancel_inflight_and_drop_stale_events_even_on_frame_id_reuse() {
        let t = Instant::now();
        let later = t + Duration::from_secs(2);
        let mut r = playing(t);
        r.on_shard(1, 2, t);
        assert!(push(&mut r, 1, 2, false, t).is_empty());
        assert_eq!(r.mark_need_key(1, t), need(2));
        assert_eq!(r.mark_need_key(1, later), None);
        assert_eq!(r.mark_need_key(2, later), None);
        assert!(r.resends(later).is_empty());
        assert!(receive(&mut r, frame(2, 0, true, later)).is_some());
        assert_eq!(r.restart_epoch(2), need(3));
        assert_eq!(r.restart_epoch(2), None);
        assert!(receive(&mut r, frame(2, 0, true, later)).is_none());
        assert!(receive(&mut r, frame(3, 0, true, later)).is_some());
        assert_eq!(r.key_decoded(2, 0), None);
        assert_eq!(r.next(), None);
        assert_eq!(r.recovered, None);
        assert_eq!(r.key_decoded(3, 0), ready(3, 0));
        assert_eq!(r.recovered, Some((later - t, Some(later - t))));
        for old in [1, 2] {
            r.on_shard(old, 2, later);
            assert!(push(&mut r, old, 1, false, later).is_empty());
            assert!(push(&mut r, old, 6, true, later).is_empty());
            assert_eq!(r.mark_need_key(old, later), None);
            assert_eq!(r.key_decoded(old, 0), None);
        }
        assert_eq!(r.next_deadline(later), None);
        assert_eq!(push(&mut r, 3, 1, false, later), [1]); // No buffered P2 from epoch 1.
        assert_eq!(r.mark_need_key(3, later), need(4));
        assert_eq!(r.recovered, None);
        assert_eq!((r.epoch(), r.key_requests, r.lost), (4, 4, 2));
    }

    #[test]
    fn restart_before_key_arrival_discards_old_stream_and_does_not_repeat_by_timer() {
        let t = Instant::now();
        let mut r = Reorder::default();
        assert_eq!(r.tick(t), need(1));
        assert_eq!(r.restart_epoch(1), need(2));
        assert!(receive(&mut r, frame(1, 90, true, t)).is_none());
        for ms in [4, 300, 2000, 30_000] {
            let now = t + Duration::from_millis(ms);
            assert_eq!(r.tick(now), None);
            assert_eq!(r.next_deadline(now), None);
        }
        decode(&mut r, 2, 1, t);
        assert_eq!(push(&mut r, 2, 2, false, t), [2]);
    }

    #[test]
    fn complete_frames_reorder_without_duplicate_output() {
        let t = Instant::now();
        let mut r = playing(t);
        assert!(push(&mut r, 1, 2, false, t).is_empty());
        assert!(push(&mut r, 1, 2, false, t).is_empty());
        assert_eq!(push(&mut r, 1, 1, false, t), [1, 2]);
        assert!(push(&mut r, 1, 1, false, t).is_empty());
        assert_eq!(r.tick(t + Duration::from_secs(1)), None);
        assert_eq!(r.next(), Some(3));
    }

    #[test]
    fn gap_loss_drops_deltas_and_recovery_requires_decode() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut r = playing(t);
        r.on_shard(1, 1, t);
        assert!(push(&mut r, 1, 2, false, t).is_empty());
        assert_eq!(r.tick(ms(5)), None);
        assert_eq!(r.tick(ms(20)), need(2));
        assert!(push(&mut r, 1, 3, false, ms(30)).is_empty());
        assert_eq!(r.tick(ms(400)), None);
        assert!(receive(&mut r, frame(2, 5, true, ms(500))).is_some());
        assert!(push(&mut r, 2, 6, false, ms(500)).is_empty());
        assert_eq!(r.recovered, None);
        assert_eq!(r.key_decoded(2, 5), ready(2, 5));
        assert_eq!(push(&mut r, 2, 6, false, ms(520)), [6]);
        assert_eq!(r.lost, 1);
    }

    #[test]
    fn missing_shards_repair_once_before_loss_and_flush_in_actual_order() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut r = playing(t);
        r.on_shard(1, 1, t);
        r.on_shard(1, 2, ms(1));
        assert!(push(&mut r, 1, 2, false, ms(1)).is_empty());
        // At 20 ms SRTT, resend_after = max(3 ms, 20/4 ms) = 5 ms -> deadline at 1 + 5 = 6 ms.
        assert_eq!(r.next_deadline(ms(1)), Some(ms(6)));
        assert!(r.resends(ms(4)).is_empty());
        assert_eq!(r.resends(ms(6)), [1]);
        assert!(r.resends(ms(8)).is_empty());
        assert_eq!(r.tick(ms(40)), None);
        assert_eq!(push(&mut r, 1, 1, false, ms(45)), [1, 2]);
        assert_eq!((r.lost, r.key_requests, r.resend_asked, r.resend_saved), (0, 1, 1, 1));
        assert_eq!(r.next_deadline(ms(45)), None);
    }

    #[test]
    fn missing_whole_frame_repair_times_out_without_a_keyframe_retry_deadline() {
        let t = Instant::now();
        let mut r = playing(t);
        let ra = r.resend_after();
        r.on_shard(1, 2, t);
        assert!(push(&mut r, 1, 2, false, t).is_empty());
        assert_eq!(r.resends(t + ra), [1]);
        let expire = r.next_deadline(t + ra).unwrap();
        assert_eq!(r.tick(expire - Duration::from_nanos(1)), None);
        assert_eq!(r.tick(expire), need(2));
        assert_eq!(r.next_deadline(expire), None);
        assert!(r.resends(expire).is_empty());
        assert_eq!(r.lost, 1);
    }

    #[test]
    fn newest_stuck_frame_retries_once_but_progress_postpones_the_timeout() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut r = playing(t);
        for i in 0..10 {
            r.on_shard(1, 1, ms(50 * i));
            assert_eq!(r.tick(ms(50 * i + 40)), None);
        }
        assert_eq!(push(&mut r, 1, 1, false, ms(500)), [1]);
        r.on_shard(1, 2, ms(500));
        assert!(r.resends(ms(540)).is_empty());
        assert_eq!(r.resends(ms(551)), [2]);
        let expire = r.next_deadline(ms(551)).unwrap();
        assert_eq!(r.tick(expire - Duration::from_nanos(1)), None);
        assert_eq!(r.tick(expire), need(2));
        assert_eq!(r.lost, 1);
    }

    #[test]
    fn srtt_scaled_timers_absorb_5g_hol_stall_without_nack_or_need_key_storm() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut r = playing(t);
        r.rtt = Duration::from_millis(100);
        // 100 ms RLC-AM HoL stall on an incomplete newest frame must not trigger tail NACK or NeedKey.
        r.on_shard(1, 1, t);
        assert!(r.resends(ms(105)).is_empty());
        assert_eq!(r.tick(ms(190)), None);
        assert_eq!(r.resends(ms(125)), [1]);
        assert_eq!(r.tick(ms(250)), None);
        assert_eq!(push(&mut r, 1, 1, false, ms(260)), [1]);
        assert_eq!((r.lost, r.key_requests), (0, 1));
    }

    #[test]
    fn large_gap_is_not_repaired_frame_by_frame() {
        let t = Instant::now();
        let mut r = playing(t);
        let ra = r.resend_after();
        let far = BEHIND_MAX + 2;
        r.on_shard(1, far, t);
        assert!(push(&mut r, 1, far, false, t).is_empty());
        assert!(r.resends(t + ra).is_empty());
        assert_eq!(r.tick(t + Duration::from_millis(20)), need(2));
    }

    #[test]
    fn normal_intra_frame_in_live_epoch_skips_loss_without_recovery_handshake() {
        let t = Instant::now();
        let mut r = playing(t);
        r.on_shard(1, 1, t);
        r.on_shard(1, 3, t);
        assert!(push(&mut r, 1, 3, false, t).is_empty());
        assert_eq!(push(&mut r, 1, 2, true, t), [2, 3]);
        assert_eq!(r.tick(t + Duration::from_millis(500)), None);
        assert_eq!(r.next_deadline(t), None);
        assert_eq!(r.lost, 0);
    }
}
