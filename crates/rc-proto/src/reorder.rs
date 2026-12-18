//! Viewer side, shared by the Windows and Android viewers: puts rebuilt
//! frames in order, notices lost ones, asks for missing shards again, and
//! asks for a key frame when they do not come back in time. H.264 delta
//! frames depend on the frame before, so a frame missing shards is asked for
//! again at once.

use std::{
    collections::{BTreeMap, HashSet},
    time::{Duration, Instant},
};

use crate::proto::FrameHeader;

/// How long the FEC assembler keeps a frame open after its latest shard.
pub const FRAME_LINGER: Duration = Duration::from_millis(150);
/// A later frame is complete but this one is not: give it this long. The host
/// sends frames one after another, so only the network can reorder them, by
/// a few milliseconds at most; every millisecond more is frozen picture.
const GAP_WAIT: Duration = Duration::from_millis(12);
/// A shard of a later frame came this long ago and this one is still
/// missing shards: ask for them again.
const RESEND_AFTER: Duration = Duration::from_millis(3);
/// The newest frame is missing shards and none came for this long: ask for
/// them again.
const TAIL_WAIT: Duration = Duration::from_millis(50);
/// What shards sent again may take beyond one and a half round trips.
pub const RESEND_SLACK: Duration = Duration::from_millis(25);
/// No shard of an incomplete frame for this long, and nothing came after it.
/// Counted from the latest shard, so a large frame on a slow link may take
/// as long as it needs.
const STUCK_WAIT: Duration = Duration::from_millis(120);
/// Repeats of a key frame request wait this long, or twice the round trip if
/// that is longer: no key frame can come back sooner. On a relay at 1-2 s
/// round trip, a repeat every 300 ms had the host send three key frames a
/// second, which filled the 2-3 Mbps link on their own (2026-11-20).
const KEY_REQUEST_GAP: Duration = Duration::from_millis(300);
/// How often missing frames are looked for. Every millisecond here is a
/// millisecond of frozen picture after a loss (the report interval, 100 ms,
/// made the freeze about 50 ms longer on average).
pub const CHECK_EVERY: Duration = Duration::from_millis(4);
/// How often the viewer reports what arrived.
pub const REPORT_EVERY: Duration = Duration::from_millis(100);
/// A probe is over once none of its datagrams arrived for this long.
pub const PROBE_DONE: Duration = Duration::from_millis(50);
/// More frames than this missing at once (an outage, not a loss): a key
/// frame costs less than sending them all again.
const BEHIND_MAX: u32 = 8;
/// Minimum data shard count to treat a frame with a missing shard 0 as a
/// potential keyframe while `need_key` is active.
const KEY_CANDIDATE_MIN_SHARDS: u16 = 4;
/// Upper bound on suppressing `no_start` while an initial keyframe candidate is
/// still receiving shards, so a large first keyframe on a slow link can finish
/// cleanly without spurious duplicate requests while a trickling candidate stays
/// bounded.
const START_KEY_CAP: Duration = Duration::from_millis(2500);

pub struct Delivered {
    pub header: FrameHeader,
    /// Annex B bytes (H.264, or HEVC if `header.hevc`).
    pub data: bytes::Bytes,
    pub complete_at: Instant,
    /// Frame number on the wire (for `trace`).
    pub frame: u32,
}

#[derive(Default)]
pub struct Reorder {
    next: Option<u32>,
    pending: BTreeMap<u32, Delivered>,
    gap_since: Option<Instant>,
    incomplete: BTreeMap<u32, Instant>,
    need_key: bool,
    first_seen: Option<Instant>,
    last_request: Option<Instant>,
    /// When the latest loss was noticed, and when the last frame before it
    /// went to the decoder; kept until the key frame arrives.
    lost_at: Option<(Instant, Option<Instant>)>,
    last_out: Option<Instant>,
    /// Set when a key frame ends a loss: how long after the loss was noticed,
    /// and how long the picture stood still because of it.
    pub recovered: Option<(Duration, Option<Duration>)>,
    pub key_requests: u64,
    pub lost: u64,
    /// The path's round trip (see `KEY_REQUEST_GAP`).
    pub rtt: Duration,
    /// Frames still missing shards when a later frame's shard came, and when.
    behind: BTreeMap<u32, Instant>,
    /// Frames asked for again.
    asked: HashSet<u32>,
    /// Incomplete frames that may be a keyframe (shard 0 parsed `key == true`,
    /// or shard 0 is missing on a multi-shard frame while waiting for a keyframe).
    key_candidates: HashSet<u32>,
    /// Frames confirmed via shard 0 not to be keyframes.
    non_key_frames: HashSet<u32>,
    newest: Option<u32>,
    /// Frames asked for again so far, and of those completed in time.
    pub resend_asked: u64,
    pub resend_saved: u64,
}

impl Reorder {
    /// The next frame the decoder needs, once a key frame started the stream.
    pub fn next(&self) -> Option<u32> {
        self.next
    }

    /// Lowest frame number currently in `incomplete` that may be a keyframe.
    fn min_active_key_candidate(&self) -> Option<u32> {
        self.key_candidates
            .iter()
            .filter(|&&f| self.incomplete.contains_key(&f))
            .copied()
            .min()
    }

    /// Keeps only `pending` frames that strictly follow an active keyframe
    /// candidate within `BEHIND_MAX`; clears `pending` if no candidate remains.
    fn prune_pending_for_key(&mut self) {
        if let Some(k) = self.min_active_key_candidate() {
            self.pending
                .retain(|&f, _| f > k && f.saturating_sub(k) < BEHIND_MAX);
        } else {
            self.pending.clear();
        }
    }

    /// A shard of `frame` arrived.
    pub fn on_shard(&mut self, frame: u32, now: Instant) {
        self.on_shard_meta(frame, 0, 1, None, now);
    }

    /// A shard of `frame` arrived, with optional keyframe hint parsed from shard 0.
    pub fn on_shard_meta(
        &mut self,
        frame: u32,
        shard_index: u16,
        data_shards: u16,
        key_hint: Option<bool>,
        now: Instant,
    ) {
        self.first_seen.get_or_insert(now);
        if self.next.is_some_and(|n| frame < n) || self.pending.contains_key(&frame) {
            return;
        }
        let waiting_key = self.need_key || self.next.is_none();
        match key_hint {
            Some(true) => {
                self.non_key_frames.remove(&frame);
                self.key_candidates.insert(frame);
            }
            Some(false) => {
                self.key_candidates.remove(&frame);
                self.non_key_frames.insert(frame);
                if waiting_key {
                    self.incomplete.remove(&frame);
                    self.asked.remove(&frame);
                    self.prune_pending_for_key();
                }
            }
            None if shard_index > 0 && data_shards >= KEY_CANDIDATE_MIN_SHARDS && !self.non_key_frames.contains(&frame) => {
                self.key_candidates.insert(frame);
            }
            None => {}
        }
        // While awaiting a keyframe (recovery or startup), only track potential
        // keyframe candidates in `incomplete` so confirmed P-frames and small
        // (<4-shard) P-frames missing shard 0 neither trigger useless resends
        // nor time out in `incomplete`.
        if !waiting_key || self.key_candidates.contains(&frame) {
            self.incomplete.insert(frame, now);
        }
        if let Some(n) = self.next
            && !self.need_key
            && self.newest.is_none_or(|m| frame > m)
            && frame - n <= BEHIND_MAX
        {
            for f in n..frame {
                if !self.pending.contains_key(&f) {
                    self.behind.entry(f).or_insert(now);
                }
            }
        }
        if self.newest.is_none_or(|m| frame > m) {
            self.newest = Some(frame);
        }
    }

    /// Frames to ask the host for again now.
    pub fn resends(&mut self, now: Instant) -> Vec<u32> {
        if self.need_key || self.next.is_none() {
            self.behind.clear();
            let mut out = Vec::new();
            for (&f, &t) in &self.incomplete {
                if !self.key_candidates.contains(&f) || self.asked.contains(&f) {
                    continue;
                }
                let newer_arrived = self.newest.is_some_and(|m| m > f);
                let wait = if newer_arrived { RESEND_AFTER } else { TAIL_WAIT };
                if now.duration_since(t) >= wait {
                    out.push(f);
                }
            }
            self.asked.extend(&out);
            self.resend_asked += out.len() as u64;
            return out;
        }
        if let Some(n) = self.next {
            self.behind.retain(|f, _| *f >= n);
            self.asked.retain(|f| *f >= n);
        }
        let mut out: Vec<u32> = self
            .behind
            .iter()
            .filter(|&(f, t)| now.duration_since(*t) >= RESEND_AFTER && !self.asked.contains(f))
            .map(|(f, _)| *f)
            .collect();
        if let Some((&f, &t)) = self.incomplete.last_key_value()
            && self.newest == Some(f)
            && now.duration_since(t) >= TAIL_WAIT
            && !self.asked.contains(&f)
        {
            out.push(f);
        }
        self.asked.extend(&out);
        self.resend_asked += out.len() as u64;
        out
    }

    /// How long the missing frame `f` may keep the picture still before a key
    /// frame is asked for: after a gap, and with nothing coming after it.
    fn waits(&self, f: u32) -> (Duration, Duration) {
        if self.asked.contains(&f) {
            let back = self.rtt.mul_f64(1.5) + RESEND_SLACK;
            (
                GAP_WAIT.max(RESEND_AFTER + back),
                STUCK_WAIT.max(TAIL_WAIT + back),
            )
        } else {
            (GAP_WAIT, STUCK_WAIT)
        }
    }

    /// A frame could be rebuilt. Returns the frames that can be decoded now, in order.
    pub fn push(&mut self, frame: u32, d: Delivered, now: Instant) -> Vec<Delivered> {
        let mut out = Vec::new();
        self.push_into(frame, d, now, &mut out);
        out
    }

    /// Appends newly decodable frames to the caller's buffer.
    pub fn push_into(&mut self, frame: u32, d: Delivered, now: Instant, out: &mut Vec<Delivered>) {
        self.incomplete.remove(&frame);
        self.behind.remove(&frame);
        let was_key_candidate = self.key_candidates.remove(&frame);
        self.non_key_frames.remove(&frame);
        if self.asked.remove(&frame) {
            self.resend_saved += 1;
        }
        let start = out.len();
        let behind = self.next.is_some_and(|n| frame < n);
        let was_key = d.header.key;
        if was_key && !behind {
            self.pending.retain(|f, _| *f > frame);
            if self.need_key {
                self.recovered = self
                    .lost_at
                    .take()
                    .map(|(t, before)| (now.duration_since(t), before.map(|b| now.duration_since(b))));
            }
            self.need_key = false;
            // The request gap spaces out repeats while a key frame is on its
            // way; a loss after it arrived is asked for at once.
            self.last_request = None;
            out.push(d);
            self.next = Some(frame.wrapping_add(1));
        } else if self.need_key || self.next.is_none() {
            if was_key_candidate {
                self.prune_pending_for_key();
            }
            // Buffer complete P-frames that strictly follow an in-flight keyframe
            // candidate (capped so K + buffered P <= BEHIND_MAX) without setting
            // `gap_since`, so they flush right behind the keyframe once it lands.
            if !behind
                && let Some(k) = self.min_active_key_candidate()
                && frame > k
                && frame.saturating_sub(k) < BEHIND_MAX
            {
                self.pending.insert(frame, d);
            }
            return;
        } else if behind {
            return;
        } else {
            let n = self.next.expect("checked next.is_some() above");
            if frame == n {
                out.push(d);
                self.next = Some(n.wrapping_add(1));
            } else {
                self.pending.insert(frame, d);
            }
        }
        while let Some(n) = self.next {
            let Some(d) = self.pending.remove(&n) else {
                break;
            };
            out.push(d);
            self.next = Some(n.wrapping_add(1));
        }
        if let Some(n) = self.next {
            if was_key {
                self.incomplete.retain(|&f, _| f >= n);
                self.asked.retain(|&f| f >= n);
                self.behind.retain(|&f, _| f >= n);
            }
            if out.len() != start {
                self.key_candidates.retain(|&f| f >= n);
                self.non_key_frames.retain(|&f| f >= n);
            }
            // If a keyframe completed while a later P-frame was already buffered
            // across a gap (e.g. K10 completed, P12 buffered, P11 missing),
            // seed `behind` so missing frames get resent even if the screen goes still.
            if was_key
                && let Some((&last_pending, _)) = self.pending.last_key_value()
            {
                let end = if last_pending.saturating_sub(n) <= BEHIND_MAX {
                    Some(last_pending)
                } else {
                    self.pending
                        .first_key_value()
                        .map(|(&f, _)| f)
                        .filter(|&f| f.saturating_sub(n) <= BEHIND_MAX)
                };
                if let Some(end) = end {
                    for f in n..end {
                        if !self.pending.contains_key(&f) {
                            self.behind.entry(f).or_insert(now);
                        }
                    }
                }
            }
        }
        // The wait for the missing frame restarts whenever something was delivered.
        self.gap_since = match (self.pending.is_empty(), out.len() == start) {
            (true, _) => None,
            (false, false) => Some(now),
            (false, true) => Some(self.gap_since.unwrap_or(now)),
        };
        if out.len() != start {
            self.last_out = Some(now);
        }
    }

    /// Earliest time resends or a key-frame decision can become due without new input.
    pub fn next_deadline(&self, now: Instant) -> Option<Instant> {
        let waiting_key = self.need_key || self.next.is_none();
        let mut earliest = None;
        let mut schedule = |t: Instant| {
            earliest = Some(earliest.map_or(t, |prev: Instant| prev.min(t)));
        };
        // tick uses strict '>' for expiry, unlike the inclusive resend thresholds.
        let after = Duration::from_nanos(1);
        for (&f, &t) in &self.incomplete {
            schedule(t + self.waits(f).1 + after);
            if !self.asked.contains(&f) {
                if waiting_key && self.key_candidates.contains(&f) {
                    schedule(t + if self.newest.is_some_and(|n| n > f) { RESEND_AFTER } else { TAIL_WAIT });
                } else if !waiting_key && self.newest == Some(f) {
                    schedule(t + TAIL_WAIT);
                }
            }
        }
        if !waiting_key {
            for (&f, &t) in &self.behind {
                if !self.asked.contains(&f) {
                    schedule(t + RESEND_AFTER);
                }
            }
            if let (Some(t), Some(n)) = (self.gap_since, self.next) {
                schedule(t + self.waits(n).0 + after);
            }
        } else {
            let repeat = self.last_request.map(|t| t + KEY_REQUEST_GAP.max(self.rtt * 2));
            if self.need_key {
                schedule(repeat.unwrap_or(now));
            } else if let Some(t) = self.first_seen {
                let start = t + if self.min_active_key_candidate().is_some() { START_KEY_CAP } else { STUCK_WAIT } + after;
                schedule(repeat.map_or(start, |r| r.max(start)));
            }
        }
        earliest
    }

    /// Whether `resends` or `tick` may have work before another shard comes:
    /// a frame is incomplete or missing, or a key frame is awaited. Only
    /// then do they need calling every `CHECK_EVERY`; a still screen sends
    /// nothing, and a 250 Hz timer then only kept the CPU awake.
    pub fn busy(&self) -> bool {
        self.need_key
            || !self.incomplete.is_empty()
            || !self.pending.is_empty()
            || !self.behind.is_empty()
            || (self.next.is_none() && self.first_seen.is_some())
    }

    /// Call every `CHECK_EVERY` while `busy`. True when a key frame should be requested now.
    pub fn tick(&mut self, now: Instant) -> bool {
        if let Some(n) = self.next {
            self.incomplete.retain(|f, _| *f >= n);
        }
        if self.need_key || self.next.is_none() {
            // While waiting for a keyframe (recovery or startup), expire timed-out
            // candidates individually instead of calling `wait_for_key`, so a stale
            // abandoned candidate never wipes a healthy newer in-flight keyframe
            // or its buffered post-keyframe P-frames.
            let expired: Vec<u32> = self
                .incomplete
                .iter()
                .filter(|&(f, t)| now.duration_since(*t) > self.waits(*f).1)
                .map(|(&f, _)| f)
                .collect();
            if !expired.is_empty() {
                for f in expired {
                    self.incomplete.remove(&f);
                    self.key_candidates.remove(&f);
                    self.asked.remove(&f);
                }
                self.prune_pending_for_key();
            }
        } else {
            let gap = self.gap_since.is_some_and(|t| {
                let missing = self.next.map_or(GAP_WAIT, |n| self.waits(n).0);
                now.duration_since(t) > missing
            });
            let stuck = self
                .incomplete
                .iter()
                .any(|(f, t)| now.duration_since(*t) > self.waits(*f).1);
            if gap || stuck {
                self.wait_for_key(now);
            }
        }
        let no_start = self.next.is_none()
            && self.first_seen.is_some_and(|t| {
                let elapsed = now.duration_since(t);
                if self.min_active_key_candidate().is_some() {
                    elapsed > START_KEY_CAP
                } else {
                    elapsed > STUCK_WAIT
                }
            });
        let want = self.need_key || no_start;
        let gap_wait = KEY_REQUEST_GAP.max(self.rtt * 2);
        if want && self.last_request.is_none_or(|t| now.duration_since(t) >= gap_wait) {
            self.last_request = Some(now);
            self.key_requests += 1;
            return true;
        }
        false
    }

    /// A frame already handed out was dropped (the decoder's queue was
    /// full): the frames after it cannot be decoded either. True when a key
    /// frame should be requested now (as `tick`).
    pub fn mark_need_key(&mut self, now: Instant) -> bool {
        self.wait_for_key(now);
        self.tick(now)
    }

    /// Drops everything until a key frame comes.
    fn wait_for_key(&mut self, now: Instant) {
        if !self.need_key {
            self.need_key = true;
            self.lost += 1;
            self.lost_at = Some((now, self.last_out));
        }
        self.pending.clear();
        self.incomplete.clear();
        self.behind.clear();
        self.asked.clear();
        self.key_candidates.clear();
        self.non_key_frames.clear();
        self.gap_since = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(key: bool) -> Delivered {
        Delivered {
            header: FrameHeader { key, hevc: false, yuv444: false, width: 64, height: 64, host_us: 0 },
            data: bytes::Bytes::new(),
            complete_at: Instant::now(),
            frame: 0,
        }
    }

    fn ids(v: &[Delivered], first: u32) -> Vec<u32> {
        (first..first + v.len() as u32).collect()
    }

    #[test]
    fn deadlines_follow_resend_loss_and_key_repeat_then_go_idle() {
        let mut ro = Reorder::default();
        let now = Instant::now();
        assert_eq!(ro.next_deadline(now), None);
        let mut delivered = Vec::new();
        ro.push_into(10, frame(true), now, &mut delivered);
        ro.on_shard_meta(12, 0, 1, Some(false), now);
        ro.push_into(12, frame(false), now, &mut delivered);
        let resend = ro.next_deadline(now).unwrap();
        assert_eq!(resend, now + RESEND_AFTER);
        assert_eq!(ro.resends(resend), [11]);
        assert!(!ro.tick(resend));
        let lost = ro.next_deadline(resend).unwrap();
        assert!(lost > resend);
        assert!(ro.tick(lost));
        let repeat = ro.next_deadline(lost).unwrap();
        assert_eq!(repeat, lost + KEY_REQUEST_GAP);
        assert!(ro.tick(repeat));
        ro.push_into(13, frame(true), repeat, &mut delivered);
        assert_eq!(delivered.len(), 2);
        assert_eq!(ro.next_deadline(repeat), None);
    }

    #[test]
    fn waits_for_first_key_frame() {
        let mut r = Reorder::default();
        let t = Instant::now();
        r.on_shard(0, t);
        assert!(r.push(0, frame(false), t).is_empty());
        assert!(r.tick(t + Duration::from_millis(200)), "asks for a key frame");
        assert_eq!(r.push(1, frame(true), t).len(), 1);
        assert_eq!(r.push(2, frame(false), t).len(), 1);
    }

    #[test]
    fn reorders_and_flushes() {
        let mut r = Reorder::default();
        let t = Instant::now();
        assert_eq!(r.push(0, frame(true), t).len(), 1);
        assert!(r.push(2, frame(false), t).is_empty());
        let out = r.push(1, frame(false), t);
        assert_eq!(ids(&out, 1), vec![1, 2]);
        assert!(!r.tick(t + Duration::from_millis(100)));
    }

    #[test]
    fn gap_asks_for_key_and_drops_deltas() {
        let mut r = Reorder::default();
        let t = Instant::now();
        r.push(0, frame(true), t);
        r.on_shard(1, t);
        assert!(r.push(2, frame(false), t).is_empty());
        assert!(!r.tick(t + Duration::from_millis(5)), "the network may reorder a little");
        assert!(r.tick(t + Duration::from_millis(20)));
        assert_eq!(r.lost, 1);
        assert!(r.push(3, frame(false), t).is_empty(), "delta frames are useless until a key frame");
        assert!(!r.tick(t + Duration::from_millis(100)), "requests are spaced out");
        assert!(r.tick(t + Duration::from_millis(400)), "asks again");
        assert_eq!(r.push(5, frame(true), t).len(), 1);
        assert_eq!(r.push(6, frame(false), t).len(), 1);
        assert_eq!(r.lost, 1);
    }

    #[test]
    fn repeats_wait_for_the_round_trip() {
        let mut r = Reorder { rtt: Duration::from_secs(1), ..Default::default() };
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame(true), t);
        r.on_shard(1, t);
        r.push(2, frame(false), t);
        assert!(r.tick(ms(20)));
        assert!(!r.tick(ms(1000)), "the key frame cannot be back yet");
        assert!(r.tick(ms(2020)));
    }

    #[test]
    fn a_new_loss_after_recovery_is_asked_for_at_once() {
        let mut r = Reorder::default();
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame(true), t);
        r.on_shard(1, t);
        r.push(2, frame(false), t);
        assert!(r.tick(ms(40)));
        assert_eq!(r.push(3, frame(true), ms(100)).len(), 1);
        assert!(r.recovered.is_some());
        r.on_shard(4, ms(100));
        r.push(5, frame(false), ms(110));
        assert!(r.tick(ms(150)), "not held back by the request 110 ms ago");
        assert_eq!(r.lost, 2);
    }

    #[test]
    fn stuck_last_frame_is_noticed() {
        let mut r = Reorder::default();
        let t = Instant::now();
        r.push(0, frame(true), t);
        r.on_shard(1, t);
        assert!(!r.tick(t + Duration::from_millis(100)));
        assert!(r.tick(t + Duration::from_millis(200)));
    }

    #[test]
    fn slow_frame_still_arriving_is_not_lost() {
        let mut r = Reorder::default();
        let t = Instant::now();
        r.push(0, frame(true), t);
        for i in 0..10 {
            let now = t + Duration::from_millis(50 * i);
            r.on_shard(1, now);
            assert!(!r.tick(now + Duration::from_millis(40)), "shards keep coming at {i}");
        }
        assert_eq!(r.push(1, frame(false), t + Duration::from_millis(500)).len(), 1);
        assert_eq!(r.lost, 0);
    }

    fn resending(rtt_ms: u64) -> Reorder {
        Reorder { rtt: Duration::from_millis(rtt_ms), ..Default::default() }
    }

    #[test]
    fn missing_shards_are_asked_for_again_before_a_key_frame() {
        let mut r = resending(20);
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame(true), t);
        r.on_shard(1, t);
        r.on_shard(2, ms(1));
        assert!(r.push(2, frame(false), ms(1)).is_empty());
        assert!(r.resends(ms(2)).is_empty(), "the network may reorder a little");
        assert_eq!(r.resends(ms(5)), vec![1]);
        assert!(r.resends(ms(6)).is_empty(), "asked once");
        assert!(!r.tick(ms(40)), "the shards may still come back");
        assert_eq!(ids(&r.push(1, frame(false), ms(45)), 1), vec![1, 2]);
        assert_eq!((r.lost, r.key_requests, r.resend_saved), (0, 0, 1));
    }

    #[test]
    fn shards_that_do_not_come_back_end_in_a_key_frame_request() {
        let mut r = resending(20);
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame(true), t);
        r.on_shard(2, ms(1));
        r.push(2, frame(false), ms(1));
        assert_eq!(r.resends(ms(5)), vec![1], "a frame with no shard at all too");
        assert!(r.tick(ms(70)), "1.5 round trips and the slack are over");
        assert_eq!(r.lost, 1);
        assert!(r.resends(ms(75)).is_empty(), "nothing more to ask until the key frame");
    }

    #[test]
    fn the_newest_frame_is_asked_for_again_once_its_shards_stop() {
        let mut r = resending(20);
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame(true), t);
        r.on_shard(1, t);
        assert!(r.resends(ms(40)).is_empty(), "shards of a large frame may be spread out");
        assert_eq!(r.resends(ms(51)), vec![1]);
        assert!(!r.tick(ms(120)));
        assert!(r.tick(ms(130)));
    }

    #[test]
    fn after_an_outage_a_key_frame_is_asked_for_at_once() {
        let mut r = resending(20);
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame(true), t);
        let later = 1 + BEHIND_MAX + 1;
        r.on_shard(later, ms(1));
        r.push(later, frame(false), ms(1));
        assert!(r.resends(ms(5)).is_empty(), "too many to send again");
        assert!(r.tick(ms(20)));
    }

    #[test]
    fn frames_before_a_key_frame_do_not_count_as_lost() {
        let mut r = Reorder::default();
        let t = Instant::now();
        r.push(0, frame(true), t);
        r.on_shard(1, t);
        r.push(2, frame(true), t);
        assert!(!r.tick(t + Duration::from_millis(500)));
        assert_eq!(r.lost, 0);
    }

    #[test]
    fn keyframe_shards_are_resent_while_waiting_for_keyframe() {
        let mut r = resending(20);
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame(true), t);
        // Trigger need_key via lost frame 1.
        r.on_shard(2, ms(1));
        r.push(2, frame(false), ms(1));
        assert_eq!(r.resends(ms(5)), vec![1]);
        assert!(r.tick(ms(70)));
        assert_eq!(r.lost, 1);

        // Confirmed P-frame 10 arriving during need_key must NOT be resent.
        r.on_shard_meta(10, 0, 2, Some(false), ms(80));
        r.on_shard_meta(11, 0, 2, Some(false), ms(90));
        assert!(r.resends(ms(100)).is_empty());

        // In-flight keyframe 12 missing a shard MUST trigger resend once frame 13 arrives.
        r.on_shard_meta(12, 0, 20, Some(true), ms(110));
        r.on_shard_meta(13, 0, 2, Some(false), ms(115));
        assert_eq!(r.resends(ms(116)), vec![12]);
        assert!(r.resends(ms(120)).is_empty(), "asked once");

        // Resent shard completes keyframe 12 and recovers stream cleanly.
        let out = r.push(12, frame(true), ms(140));
        assert_eq!(out.len(), 1);
        assert_eq!(r.resend_saved, 1);
        assert!(!r.busy(), "nothing left to wait for");
    }

    #[test]
    fn busy_only_while_something_is_awaited() {
        let mut r = Reorder::default();
        let t = Instant::now();
        assert!(!r.busy());
        r.on_shard(0, t);
        assert!(r.busy(), "no key frame yet");
        assert_eq!(r.push(0, frame(true), t).len(), 1);
        assert!(!r.busy());
        // The decoder's queue dropped a frame: wait for a key frame, asked for at once.
        assert!(r.mark_need_key(t));
        assert!(r.busy());
        assert!(r.push(1, frame(false), t).is_empty());
        assert_eq!(r.push(2, frame(true), t).len(), 1);
        assert!(!r.busy());
    }

    fn frame_id(id: u32, key: bool) -> Delivered {
        Delivered { frame: id, ..frame(key) }
    }

    fn delivered_ids(v: &[Delivered]) -> Vec<u32> {
        v.iter().map(|d| d.frame).collect()
    }

    #[test]
    fn buffers_post_keyframe_p_frames_during_need_key() {
        let mut r = resending(20);
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        assert_eq!(delivered_ids(&r.push(0, frame_id(0, true), t)), vec![0]);
        assert!(r.mark_need_key(ms(10)));
        assert_eq!((r.lost, r.key_requests), (1, 1));

        // K10 arrives missing a shard; P11 completes first.
        r.on_shard_meta(10, 0, 20, Some(true), ms(20));
        r.on_shard_meta(11, 0, 2, Some(false), ms(22));
        assert!(r.push(11, frame_id(11, false), ms(22)).is_empty());
        assert_eq!(r.resends(ms(24)), vec![10]);
        // Must not trigger gap timeout after 12 ms while K10 is still in flight.
        assert!(!r.tick(ms(40)));

        // K10 completes via resent shard and flushes [K10, P11] together.
        let out = r.push(10, frame_id(10, true), ms(45));
        assert_eq!(delivered_ids(&out), vec![10, 11]);
        assert_eq!(r.resend_saved, 1);

        // P12 delivers immediately with zero extra drops or re-keys.
        r.on_shard_meta(12, 0, 2, Some(false), ms(50));
        let out = r.push(12, frame_id(12, false), ms(50));
        assert_eq!(delivered_ids(&out), vec![12]);
        assert_eq!((r.lost, r.key_requests), (1, 1));
        assert!(!r.busy());
    }

    #[test]
    fn buffers_post_keyframe_p_frames_and_resends_keyframe_on_startup() {
        let mut r = resending(20);
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);

        // Initial K0 missing a shard; P1 completes first during startup (next == None).
        r.on_shard_meta(0, 0, 20, Some(true), t);
        r.on_shard_meta(1, 0, 2, Some(false), ms(2));
        assert!(r.push(1, frame_id(1, false), ms(2)).is_empty());
        assert_eq!(r.resends(ms(4)), vec![0], "startup K0 should be resent once P1 arrives");
        assert!(!r.tick(ms(25)));

        let out = r.push(0, frame_id(0, true), ms(30));
        assert_eq!(delivered_ids(&out), vec![0, 1]);
        assert_eq!((r.lost, r.key_requests, r.resend_saved), (0, 0, 1));
        assert!(!r.busy());
    }

    #[test]
    fn older_p_frame_before_inflight_keyframe_is_not_buffered() {
        let mut r = Reorder::default();
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame_id(0, true), t);
        assert!(r.mark_need_key(ms(10)));

        r.on_shard_meta(10, 0, 20, Some(true), ms(20));
        // P9 is older than in-flight K10 and must NOT be buffered or delivered.
        r.on_shard_meta(9, 0, 2, Some(false), ms(21));
        assert!(r.push(9, frame_id(9, false), ms(21)).is_empty());
        r.on_shard_meta(11, 0, 2, Some(false), ms(22));
        assert!(r.push(11, frame_id(11, false), ms(22)).is_empty());

        let out = r.push(10, frame_id(10, true), ms(30));
        assert_eq!(delivered_ids(&out), vec![10, 11]);
        assert!(!r.busy());
    }

    #[test]
    fn buffered_p_frames_during_need_key_capped_at_behind_max() {
        let mut r = Reorder::default();
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame_id(0, true), t);
        assert!(r.mark_need_key(ms(10)));

        r.on_shard_meta(10, 0, 20, Some(true), ms(20));
        for f in 11..=22 {
            let now = ms(20 + f as u64);
            r.on_shard_meta(f, 0, 2, Some(false), now);
            assert!(r.push(f, frame_id(f, false), now).is_empty());
        }

        let out = r.push(10, frame_id(10, true), ms(60));
        assert_eq!(out.len(), BEHIND_MAX as usize);
        assert_eq!(delivered_ids(&out), (10..10 + BEHIND_MAX).collect::<Vec<_>>());
        assert!(!r.busy());
    }

    #[test]
    fn abandoned_keyframe_replaced_by_newer_keyframe_discards_old_p_frames() {
        let mut r = Reorder::default();
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame_id(0, true), t);
        assert!(r.mark_need_key(ms(10)));

        r.on_shard_meta(10, 0, 20, Some(true), ms(20));
        for f in 11..=14 {
            r.on_shard_meta(f, 0, 2, Some(false), ms(25));
            assert!(r.push(f, frame_id(f, false), ms(25)).is_empty());
        }

        // K10 is abandoned and K15 arrives: P11..P14 must be discarded cleanly.
        r.on_shard_meta(15, 0, 20, Some(true), ms(40));
        let out = r.push(15, frame_id(15, true), ms(40));
        assert_eq!(delivered_ids(&out), vec![15]);
        assert!(!r.busy());
        assert!(!r.tick(ms(500)));
    }

    #[test]
    fn keyframe_completing_with_gap_before_buffered_p_frame_seeds_resend() {
        let mut r = resending(20);
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame_id(0, true), t);
        assert!(r.mark_need_key(ms(10)));

        r.on_shard_meta(10, 0, 20, Some(true), ms(20));
        // P11 is missing while P12 completes and gets buffered.
        r.on_shard_meta(12, 0, 2, Some(false), ms(22));
        assert!(r.push(12, frame_id(12, false), ms(22)).is_empty());

        // K10 finishes and the screen goes still; P11 must still be resent.
        assert_eq!(delivered_ids(&r.push(10, frame_id(10, true), ms(30))), vec![10]);
        assert_eq!(r.resends(ms(33)), vec![11]);

        let out = r.push(11, frame_id(11, false), ms(55));
        assert_eq!(delivered_ids(&out), vec![11, 12]);
        assert!(!r.busy());
    }

    #[test]
    fn startup_no_start_respects_active_key_candidate_stall_and_cap() {
        // Active K0 receiving shards every 10 ms for 150 ms must not trigger duplicate requests.
        let mut r = Reorder::default();
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        for i in 0u16..16 {
            let now = ms(i as u64 * 10);
            r.on_shard_meta(0, i, 20, if i == 0 { Some(true) } else { None }, now);
            assert!(!r.tick(now + Duration::from_millis(5)), "active K0 at shard {i} must not trigger no_start");
        }
        assert_eq!(r.key_requests, 0);

        // Stalling for > 120 ms expires K0 and triggers a keyframe request.
        assert!(!r.tick(ms(260)));
        assert!(r.tick(ms(280)), "stalled K0 must trigger no_start");
        assert_eq!(r.key_requests, 1);

        // Trickling shards past START_KEY_CAP (2.5 s) still triggers a keyframe request.
        let mut r = Reorder::default();
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        for i in 0u64..=25 {
            let now = ms(i * 100);
            r.on_shard_meta(0, i as u16, 30, if i == 0 { Some(true) } else { None }, now);
            assert!(!r.tick(now), "within START_KEY_CAP at {} ms", i * 100);
        }
        assert!(r.tick(ms(2550)), "trickling past START_KEY_CAP must request keyframe");
        assert_eq!(r.key_requests, 1);
    }

    #[test]
    fn ooo_p_frame_confirmed_non_key_evicted_without_wiping_inflight_keyframe() {
        let mut r = Reorder::default();
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame_id(0, true), t);
        assert!(r.mark_need_key(ms(10)));

        // OOO P-frame 11 (>=4 shards): shard 1 arrives first, then shard 0 confirms non-key.
        r.on_shard_meta(11, 1, 6, None, ms(20));
        assert!(r.incomplete.contains_key(&11));
        // Even if a subsequent P-frame completed while 11 looked like a candidate,
        // confirming 11 as non-key must evict 11 and clear orphaned pending frames.
        r.on_shard_meta(12, 0, 2, Some(false), ms(21));
        assert!(r.push(12, frame_id(12, false), ms(21)).is_empty());
        assert!(r.pending.contains_key(&12));
        r.on_shard_meta(11, 0, 6, Some(false), ms(22));
        assert!(!r.incomplete.contains_key(&11));
        assert!(r.pending.is_empty());

        // Healthy K13 + buffered P14 arrive; advancing past STUCK_WAIT from ms(20) must not wipe them.
        r.on_shard_meta(13, 0, 20, Some(true), ms(100));
        r.on_shard_meta(14, 0, 2, Some(false), ms(105));
        assert!(r.push(14, frame_id(14, false), ms(105)).is_empty());
        assert!(!r.tick(ms(160)));

        let out = r.push(13, frame_id(13, true), ms(165));
        assert_eq!(delivered_ids(&out), vec![13, 14]);
        assert!(!r.busy());
    }

    #[test]
    fn small_p_frame_missing_shard0_during_need_key_does_not_leak_into_incomplete() {
        let mut r = Reorder::default();
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame_id(0, true), t);
        assert!(r.mark_need_key(ms(10)));

        // Small (<4-shard) P-frame missing shard 0 must not enter `incomplete`.
        r.on_shard_meta(5, 1, 2, None, ms(20));
        assert!(!r.incomplete.contains_key(&5));

        r.on_shard_meta(10, 0, 20, Some(true), ms(100));
        r.on_shard_meta(11, 0, 2, Some(false), ms(105));
        assert!(r.push(11, frame_id(11, false), ms(105)).is_empty());
        assert!(!r.tick(ms(160)));

        let out = r.push(10, frame_id(10, true), ms(165));
        assert_eq!(delivered_ids(&out), vec![10, 11]);
        assert!(!r.busy());
    }

    #[test]
    fn abandoned_old_key_candidate_expires_without_wiping_newer_keyframe() {
        let mut r = Reorder::default();
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        r.push(0, frame_id(0, true), t);
        assert!(r.mark_need_key(ms(10)));

        // Old K10 arrives and stalls, with P11 buffered.
        r.on_shard_meta(10, 0, 20, Some(true), ms(20));
        r.on_shard_meta(11, 0, 2, Some(false), ms(25));
        assert!(r.push(11, frame_id(11, false), ms(25)).is_empty());

        // Newer K15 starts arriving with P16 buffered.
        r.on_shard_meta(15, 0, 20, Some(true), ms(120));
        r.on_shard_meta(16, 0, 2, Some(false), ms(125));
        assert!(r.push(16, frame_id(16, false), ms(125)).is_empty());

        // K10 times out at ms(150) (>120 ms since ms(20)); only K10 and P11 expire, K15 and P16 survive.
        assert!(!r.tick(ms(150)));
        assert!(!r.incomplete.contains_key(&10));
        assert!(r.incomplete.contains_key(&15));
        assert!(!r.pending.contains_key(&11));
        assert!(r.pending.contains_key(&16));

        let out = r.push(15, frame_id(15, true), ms(160));
        assert_eq!(delivered_ids(&out), vec![15, 16]);
        assert!(!r.busy());
    }
}
