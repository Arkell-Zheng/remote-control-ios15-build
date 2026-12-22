//! Host side of the video stream: decides how big the next frame may be, then
//! cuts encoded frames into FEC shards and paces them out as datagrams.
//! Same logic as the phase-0 nettest sender, fed by a real encoder.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use bytes::Bytes;
use iroh::endpoint::Connection;
use rc_stream::{
    fec::{FrameEncoder, parity_count},
    pacer,
    rate::{RateConfig, RateController},
    rate::PROBE_ABORT_MS,
    wire::{self, Ack, ProbeResult, Report, Resend, SHARD_HDR, ShardHeader, T_ACK, T_PROBE_RESULT, T_REPORT, T_RESEND, probe_datagram},
};
use tokio::sync::mpsc;

use crate::{
    cc,
    net::{self, SEND_BUFFER},
    proto::HostStats,
    stats::percentile,
};

/// A frame not acked within this time, or within twice the path's round trip
/// if that is longer, counts as failed. With a fixed 500 ms, every frame on a
/// relay at 0.7-2 s round trip failed and its late ack was not counted as
/// delivered, so the rate could only fall.
const FRAME_TIMEOUT: Duration = Duration::from_millis(500);
/// But never more than this: a round trip that our own queue drove to 16 s
/// (phone hotspot, 2026-11-23) had frames wait 32 s before they failed.
const MAX_FRAME_TIMEOUT: Duration = Duration::from_secs(3);
pub const REPORT_EVERY: Duration = Duration::from_millis(100);
const PACE_GAP: Duration = Duration::from_millis(1);
const PACE_SHARE: f64 = 0.5;
const PACE_MAX: Duration = Duration::from_millis(5);

const MAX_DATAGRAM: usize = 1400;
/// How long a probe (see `rc_stream::rate`) sends padding, and how often it
/// tops it up. Frames skipped until `PROBE_QUIET` after it are its doing,
/// not the link's: the padding fills the link on purpose.
const PROBE_TIME: Duration = Duration::from_millis(200);
const PROBE_STEP: Duration = Duration::from_millis(5);
const PROBE_QUIET: Duration = Duration::from_millis(300);

/// Odd generations block output. Work begun before a privacy switch never becomes valid again.
#[derive(Default)]
pub struct OutputFence {
    generation: AtomicU64,
    pending: AtomicU64,
    closed: AtomicBool,
}

/// While queued, privacy enable owns an independent hold. Resuming an older
/// topology operation changes the generation, never the queued hold count.
pub(crate) struct PrivacyHold(Arc<OutputFence>);

impl Drop for PrivacyHold {
    fn drop(&mut self) { self.0.pending.fetch_sub(1, Ordering::Release); }
}

impl OutputFence {
    pub(crate) fn hold(self: &Arc<Self>) -> PrivacyHold {
        self.pending.fetch_add(1, Ordering::AcqRel);
        PrivacyHold(self.clone())
    }
    pub fn generation(&self) -> u64 { self.generation.load(Ordering::Acquire) }
    pub(crate) fn close(&self) { self.closed.store(true, Ordering::Release); }
    pub fn permits(&self, generation: u64) -> bool {
        generation & 1 == 0 && self.pending.load(Ordering::Acquire) == 0
            && !self.closed.load(Ordering::Acquire) && self.generation() == generation
    }
    pub fn block(&self) -> bool { self.generation.fetch_or(1, Ordering::AcqRel) & 1 == 0 }
    pub fn block_generation(&self, generation: u64) -> Option<u64> {
        let blocked = generation.wrapping_add(1);
        (generation & 1 == 0 && self.generation.compare_exchange(
            generation, blocked, Ordering::AcqRel, Ordering::Acquire,
        ).is_ok()).then_some(blocked)
    }
    pub fn resume(&self) { self.generation.fetch_add(1, Ordering::Release); }
    pub fn resume_verified(&self, blocked: u64, verified: bool) -> bool {
        verified && blocked & 1 != 0 && self.generation.compare_exchange(
            blocked, blocked.wrapping_add(1), Ordering::Release, Ordering::Relaxed,
        ).is_ok()
    }
}

/// Codec changes are ordered within one authenticated stream. Zero is the
/// initial Hello; never exceed capabilities negotiated there.
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CodecPreference {
    pub epoch: u32,
    hevc: bool,
    yuv444: bool,
}

impl CodecPreference {
    pub fn update(&mut self, hevc: bool, yuv444: bool, epoch: u32) -> bool {
        if epoch <= self.epoch { return false; }
        *self = Self { epoch, hevc, yuv444: hevc && yuv444 };
        true
    }

    pub fn allowed(self, hevc: bool, yuv444: bool) -> (bool, bool) {
        let h = hevc && (self.epoch == 0 || self.hevc);
        (h, h && yuv444 && (self.epoch == 0 || self.yuv444))
    }
}

#[cfg(test)]
mod output_hold_tests {
    use super::*;
    #[test]
    fn fifo_resume_does_not_release_later_enable_or_revive_old_frames() {
        let out = Arc::new(OutputFence::default());
        let initial = out.generation();
        assert!(out.block());
        let one = out.hold();
        let two = out.hold();
        assert!(out.resume_verified(out.generation(), true)); // previous off
        assert!(!out.permits(out.generation()));
        assert!(out.block()); // next on
        out.resume();
        drop(one);
        assert!(!out.permits(out.generation()));
        drop(two);
        assert!(!out.permits(initial));
        assert!(out.permits(out.generation()));
    }

    #[test]
    fn failed_enable_and_disconnect_stay_closed_after_queue_drops() {
        let out = Arc::new(OutputFence::default());
        let held = out.hold();
        assert!(out.block());
        assert!(!out.resume_verified(out.generation(), false));
        drop(held);
        assert!(!out.permits(out.generation()));
        let queued = out.hold();
        out.close();
        out.resume();
        drop(queued);
        assert!(!out.permits(out.generation()));
    }

    #[test]
    fn codec_refuses_stale_epochs_and_cannot_expand_hello() {
        let mut c = CodecPreference::default();
        assert_eq!(c.allowed(true, true), (true, true));
        assert!(c.update(false, true, 2));
        assert!(!c.update(true, true, 1));
        assert!(!c.update(true, true, 2));
        assert_eq!(c.allowed(true, true), (false, false));
        assert!(c.update(true, true, 3));
        assert_eq!(c.allowed(false, true), (false, false));
    }
}

pub enum Plan {
    Skip,
    /// Encode it. `chosen` is the rate controller's bitrate, `normal` the
    /// frame size the encoder's rate gives.
    Encode { chosen: u32, normal: usize },
}

#[derive(Default)]
struct Second {
    sent: u64,
    skipped: u64,
    bytes: u64,
    frame_rtt: Vec<f64>,
    host_us: Vec<f64>,
    encode_us: Vec<f64>,
    /// Encoded size over the size asked for, per frame.
    size_ratio: Vec<f64>,
    /// Largest datagram queue seen when planning a frame, bytes.
    queued_max: usize,
    /// Frames over three times the size asked for: (bytes, budget, key).
    big: Vec<(usize, usize, bool)>,
    /// Resend requests answered, and shards sent again for them.
    resend_requests: u64,
    resent_shards: u64,
}

/// Contiguous FEC shard slab shared between the pacer and resend cache so each
/// frame avoids allocating two `Vec<Bytes>` of per-shard handles.
#[derive(Clone)]
struct PacketSlab {
    slab: Bytes,
    pkt_len: usize,
    count: usize,
}

impl PacketSlab {
    fn new(slab: Bytes, pkt_len: usize) -> Self {
        let count = if pkt_len == 0 { 0 } else { slab.len() / pkt_len };
        Self { slab, pkt_len, count }
    }

    fn len(&self) -> usize {
        self.count
    }

    fn byte_len(&self) -> usize {
        self.slab.len()
    }

    fn slice_at(&self, i: usize) -> Option<&[u8]> {
        if i >= self.count {
            return None;
        }
        let start = i * self.pkt_len;
        Some(&self.slab[start..start + self.pkt_len])
    }

    fn packet(&self, i: usize) -> Option<Bytes> {
        if i >= self.count {
            return None;
        }
        let start = i * self.pkt_len;
        Some(self.slab.slice(start..start + self.pkt_len))
    }
}

/// Datagrams of the frames sent lately, for resend requests: no older than
/// `RESEND_KEEP` and no more than `RESEND_KEEP_BYTES` in all.
#[derive(Default)]
struct Sent {
    generation: u64,
    frames: VecDeque<(u32, Instant, PacketSlab)>,
    bytes: usize,
}

const RESEND_KEEP: Duration = Duration::from_secs(2);
const RESEND_KEEP_BYTES: usize = 16 << 20;

impl Sent {
    fn add(&mut self, generation: u64, frame: u32, now: Instant, packets: PacketSlab) {
        if self.generation != generation { *self = Self { generation, ..Self::default() }; }
        self.bytes += packets.byte_len();
        self.frames.push_back((frame, now, packets));
        while let Some((_, at, p)) = self.frames.front()
            && (now.duration_since(*at) > RESEND_KEEP || self.bytes > RESEND_KEEP_BYTES)
        {
            self.bytes -= p.byte_len();
            self.frames.pop_front();
        }
    }

    /// Removes only explicitly ACKed frames (`frame` and set bits in `prev_mask`).
    /// Never evicts unACKed older frames: out-of-order frames may still request resend.
    fn evict_acked(&mut self, frame: u32, prev_mask: u32) {
        if self.frames.is_empty() {
            return;
        }
        let mut bytes = self.bytes;
        self.frames.retain(|(f, _, p)| {
            let delta = frame.wrapping_sub(*f);
            let acked = delta == 0 || (delta <= 32 && (prev_mask & (1u32 << (delta - 1))) != 0);
            if acked {
                bytes -= p.byte_len();
                false
            } else {
                true
            }
        });
        self.bytes = bytes;
    }

    /// Drops cached frames older than `RESEND_KEEP` even while no new frames are sent.
    fn prune_expired(&mut self, now: Instant) {
        while let Some((_, at, p)) = self.frames.front()
            && now.duration_since(*at) > RESEND_KEEP
        {
            self.bytes -= p.byte_len();
            self.frames.pop_front();
        }
    }

    /// The datagrams `r` asks for, marked as sent again.
    fn wanted(&self, r: &Resend) -> Vec<Bytes> {
        let Some((_, _, packets)) = self.frames.iter().rev().find(|(f, _, _)| *f == r.frame) else {
            return Vec::new();
        };
        let pick = |p: &[u8]| Bytes::from(wire::resent_shard(p));
        if r.shards.is_empty() {
            let data = packets.slice_at(0).and_then(ShardHeader::parse).map_or(0, |(h, _)| h.data as usize);
            (0..data.min(packets.len())).filter_map(|i| packets.slice_at(i)).map(pick).collect()
        } else {
            r.shards.iter().filter_map(|&i| packets.slice_at(i as usize)).map(pick).collect()
        }
    }
}

struct State {
    rc: RateController,
    in_flight: HashMap<u32, (Instant, u64)>,
    frame: u32,
    sec: Second,
    /// Until then the queue is explained by a frame we sent well over its
    /// budget (a key frame, the first frame after a still screen): frames
    /// skipped meanwhile say nothing about the link.
    own_backlog_until: Option<Instant>,
    /// Recent frames' size over the size the rate gives them; a skipped frame
    /// is offered at that share. Frames are 35-60% of it on a desktop (phone
    /// hotspot 2026-11-24), and a skipped frame offered at the full size made
    /// the link look half as fast as it was.
    typical: f64,
    /// Most recent keyframe number sent, used to avoid endlessly re-requesting
    /// a keyframe on a still screen if reverse ACKs are lost.
    last_key_frame: Option<u32>,
    /// Last time a timed-out tail frame triggered an automatic keyframe.
    last_timeout_rekey: Option<Instant>,
    /// Last time frames timed out, before the current check.
    last_frame_timeout: Option<Instant>,
    /// Last `wire_sent` snapshot sampled by `control()`, and the smoothed
    /// wire rate (bits/s, over a few updates).
    wire_seen: u64,
    wire_bps: f64,
    /// The probe running: its rate, until when the transport's floor
    /// follows it.
    probe_floor: Option<(f64, Instant)>,
    /// The last probe sent: its number, the rate that went out while it
    /// ran (frames and padding, bits/s) and whether our own queue held some
    /// padding back.
    probe_sent: Option<(u16, f64, bool)>,
    /// The probe whose padding is still going out, and the viewer's answer
    /// if it came before the padding ended: the viewer answers once no
    /// padding came for `PROBE_DONE` (video_rx), which padding held back by
    /// our own queue can be. Such an answer waits for the probe to end.
    probe_running: Option<u16>,
    probe_early: Option<ProbeResult>,
    /// Adaptive Opus RED redundancy controller driven by loss reports, timeouts,
    /// and path switches.
    red_ctrl: crate::audio::red::RedLevelCtrl,
    started_at: Instant,
}

/// A frame queued for the pacer task.
struct PaceFrame {
    generation: u64,
    packets: PacketSlab,
    bytes: usize,
    link_bps: f64,
    /// True when the path is a low-RTT direct LAN link (<10 ms) where QUIC's
    /// internal microsecond BBR pacer handles normal frames with lower latency
    /// than coarse 1 ms application-level sleeps.
    fast_lan: bool,
}

pub struct VideoTx {
    output: Arc<OutputFence>,
    conn: Connection,
    /// Per-connection congestion-controller floor shared with this connection's BBR instance.
    floor: cc::Floor,
    st: Mutex<State>,
    /// Reusable Reed-Solomon encoder; kept outside `st` so feedback/control
    /// tasks never block behind FEC encoding.
    encoder: Mutex<FrameEncoder>,
    sent: Mutex<Sent>,
    /// Frame + resent datagram bytes handed to the pacer/connection so far.
    wire_sent: AtomicU64,
    /// Probe padding bytes handed to the connection so far.
    padding_sent: AtomicU64,
    /// Bytes handed over (`wire_sent` + `padding_sent`) once the latest key
    /// frame was (`0` before any key frame): until that many have left our
    /// queues, it has not either.
    key_end: AtomicU64,
    /// Latest video frame admission waterline (`wire_normal` from `plan`),
    /// shared with active probes (`0` before first `plan` or after `configure`).
    admission_limit: AtomicUsize,
    /// Frames per second the encoder runs at now (see `configure`).
    fps: Arc<AtomicU32>,
    pacer: mpsc::UnboundedSender<PaceFrame>,
    /// Total datagram bytes currently queued inside `pacer` awaiting send.
    pacer_bytes: Arc<AtomicUsize>,
    /// Shared flag telling the capture pipeline to emit a keyframe.
    want_key: Arc<AtomicBool>,
    /// Set by `host` whenever a control message is written so the datagram
    /// pacer briefly lets `datagrams.outgoing` drain (in `noq-proto`,
    /// DATAGRAM frames strictly preempt STREAM frames).
    ctrl_pending: Arc<AtomicBool>,
    /// Encoded frames are dropped instead of sent (see `host::watch_path`).
    pub paused: AtomicBool,
    /// Desired Opus RED redundancy level (`0`, `1`, or `2`), updated by the
    /// feedback/control tasks and read lock-free by `AudioSender`.
    audio_red_level: Arc<AtomicU8>,
    /// Value-preserving signal flipped to `true` as soon as the first frame is
    /// accepted by the pacer (`send_replace` retains the value even before any
    /// subscriber attaches).
    first_frame_tx: tokio::sync::watch::Sender<bool>,
}

/// Lowest bitrate the rate controller goes down to (when the highest allows).
const MIN_BPS: f64 = 1.5e6;
/// Least share of the rate's frame size a skipped frame is offered at: after
/// a still screen `typical` is tiny, and the frames skipped when motion
/// starts must still show that the link falls short.
const MIN_TYPICAL: f64 = 0.5;

pub(crate) enum SubmitOutcome {
    Accepted(u32),
    Rejected,
}

impl VideoTx {
    /// Starts the pacing, feedback and rate-control tasks on the current runtime.
    pub fn start(conn: Connection, floor: cc::Floor, fps: u32, max_bps: f64, want_key: Arc<AtomicBool>, output: Arc<OutputFence>) -> Arc<Self> {
        let (ptx, prx) = mpsc::unbounded_channel();
        let fps = Arc::new(AtomicU32::new(fps.max(1)));
        let pacer_bytes = Arc::new(AtomicUsize::new(0));
        let ctrl_pending = Arc::new(AtomicBool::new(false));
        let audio_red_level = Arc::new(AtomicU8::new(0));
        let (first_frame_tx, _) = tokio::sync::watch::channel(false);
        let now = Instant::now();
        let tx = Arc::new(VideoTx {
            output: output.clone(),
            conn: conn.clone(),
            floor,
            st: Mutex::new(State {
                rc: RateController::new(RateConfig::new(MIN_BPS.min(max_bps), max_bps), now),
                in_flight: HashMap::new(),
                frame: 0,
                sec: Second::default(),
                own_backlog_until: None,
                typical: 1.0,
                last_key_frame: None,
                last_timeout_rekey: None,
                last_frame_timeout: None,
                wire_seen: 0,
                wire_bps: 0.0,
                probe_floor: None,
                probe_sent: None,
                probe_running: None,
                probe_early: None,
                red_ctrl: crate::audio::red::RedLevelCtrl::new(),
                started_at: now,
            }),
            encoder: Mutex::new(FrameEncoder::new()),
            sent: Mutex::new(Sent::default()),
            wire_sent: AtomicU64::new(0),
            padding_sent: AtomicU64::new(0),
            key_end: AtomicU64::new(0),
            admission_limit: AtomicUsize::new(0),
            fps: fps.clone(),
            pacer: ptx,
            pacer_bytes: pacer_bytes.clone(),
            want_key,
            ctrl_pending: ctrl_pending.clone(),
            paused: AtomicBool::new(false),
            audio_red_level,
            first_frame_tx,
        });
        tokio::spawn(pace(conn, prx, fps, pacer_bytes, ctrl_pending, output));
        tokio::spawn(tx.clone().read_feedback());
        tokio::spawn(tx.clone().control());
        tx
    }

    /// True while video transmission is paused (e.g. only a public relay is up).
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    /// Signals that a control stream message is queued and should not be
    /// starved behind continuous video datagrams.
    pub fn notify_ctrl(&self) {
        self.ctrl_pending.store(true, Ordering::Release);
    }

    /// The picture the capture loop streams from now on: its frame rate and
    /// highest bitrate. Before the first frame the rate starts at the highest.
    pub fn configure(&self, fps: u32, max_bps: f64) {
        self.fps.store(fps.max(1), Ordering::Relaxed);
        self.admission_limit.store(0, Ordering::Relaxed);
        let mut s = self.st.lock().unwrap();
        if s.frame == 0 {
            s.rc = RateController::new(RateConfig::new(MIN_BPS.min(max_bps), max_bps), Instant::now());
        } else {
            s.rc.set_max(max_bps);
        }
    }

    fn queued_bytes(&self) -> usize {
        transport_queued(self.conn.datagram_send_buffer_space()) + self.pacer_bytes.load(Ordering::Relaxed)
    }

    /// True while some of the latest key frame still waits in our own
    /// queues: a key frame asked for now was asked for before that one could
    /// arrive. On a 1.5 Mbps link a 140 KB key frame takes 0.75 s, the
    /// viewer asked again every 300 ms meanwhile, and a second key frame
    /// made the picture stand still 1.8 s (2026-11-24).
    pub fn key_frame_queued(&self) -> bool {
        let end = self.key_end.load(Ordering::Relaxed);
        if end == 0 {
            return false;
        }
        let queued = self.queued_bytes();
        let total = self.wire_sent.load(Ordering::Relaxed) + self.padding_sent.load(Ordering::Relaxed);
        total.saturating_sub(queued as u64) < end
    }

    /// The rate controller's bitrate now, bits/s.
    pub fn bitrate(&self) -> f64 {
        self.st.lock().unwrap().rc.bitrate()
    }

    /// Call when a new screen image is ready, before encoding it.
    /// `encoder_bps`: the bitrate the encoder runs at now; frame sizes are
    /// measured against it, since an encoder that changes its rate only
    /// rarely (`Encoder::rekeys_on_rate_change`) may lag the chosen rate.
    /// The frame is skipped while more than one frame is queued.
    pub fn plan(&self, encoder_bps: u32) -> Plan {
        let max_datagram = self.conn.max_datagram_size().unwrap_or(1200).min(MAX_DATAGRAM);
        let (bw, path_kind, path_rtt) = net::pacing_path(&self.conn);
        let fast_lan_bw = (path_kind == net::PathKind::Direct && path_rtt < 10.0)
            .then(|| bw.filter(|&b| b > 0).map(|b| b as f64))
            .flatten();
        let mut s = self.st.lock().unwrap();
        let chosen = s.rc.bitrate();
        let bits = encoder_bps as f64;
        let fps = self.fps.load(Ordering::Relaxed).max(1);
        let normal = ((bits / 8.0 / fps as f64) as usize).max(1);
        let wire_normal = wire_frame_bytes(normal, s.rc.fec_pct(), max_datagram, s.rc.min_parity());
        let link_bps = match (s.rc.link(), fast_lan_bw) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        let admission = admission_bytes(wire_normal, link_bps, fps);
        self.admission_limit.store(wire_normal, Ordering::Relaxed);
        let queued = self.queued_bytes();
        s.sec.queued_max = s.sec.queued_max.max(queued);
        if queued <= admission {
            return Plan::Encode { chosen: chosen as u32, normal };
        }
        s.sec.skipped += 1;
        if s.own_backlog_until.is_none_or(|t| Instant::now() >= t) {
            s.rc.on_backlog();
            let typical = (normal as f64 * s.typical.clamp(MIN_TYPICAL, 1.5)) as u64;
            s.rc.on_frame_offered(typical);
        }
        Plan::Skip
    }

    /// Hands an encoded frame (`header` + `body`) to the network without
    /// concatenating them into a temporary buffer. `budget` is the size the
    /// encoder was asked for. Returns the frame number if queued for sending.
    pub fn submit(
        &self,
        generation: u64,
        header: crate::proto::FrameHeader,
        body: &[u8],
        normal: usize,
        budget: usize,
        host_us: u32,
        encode_us: u32,
    ) -> SubmitOutcome {
        if !self.output.permits(generation) || self.paused.load(Ordering::Relaxed) {
            return SubmitOutcome::Rejected;
        }
        let max = self.conn.max_datagram_size().unwrap_or(1200).min(MAX_DATAGRAM);
        let is_key = header.key;
        let hdr = header.to_bytes();
        let payload_len = hdr.len() + body.len();
        let (f, fec_pct, min_parity, rate_bps) = {
            let mut s = self.st.lock().unwrap();
            let f = s.frame;
            s.frame = s.frame.wrapping_add(1);
            s.rc.on_frame_offered(payload_len as u64);
            if let Some(excuse) = own_backlog_exemption(payload_len, budget, s.rc.bitrate()) {
                let until = Instant::now() + excuse;
                s.own_backlog_until = Some(s.own_backlog_until.map_or(until, |t| t.max(until)));
            }
            if payload_len <= 2 * budget && !is_key {
                s.typical = 0.9 * s.typical + 0.1 * payload_len as f64 / normal.max(1) as f64;
            }
            if is_key {
                s.last_key_frame = Some(f);
            }
            s.in_flight.insert(f, (Instant::now(), payload_len as u64));
            s.sec.sent += 1;
            s.sec.bytes += payload_len as u64;
            s.sec.host_us.push(host_us as f64);
            s.sec.encode_us.push(encode_us as f64);
            s.sec.size_ratio.push(payload_len as f64 / budget.max(1) as f64);
            if payload_len > 3 * budget {
                s.sec.big.push((payload_len, budget, is_key));
            }
            (f, s.rc.fec_pct(), s.rc.min_parity(), s.rc.bitrate())
        };
        let encoded = self.encoder.lock().unwrap().encode_frame_parts(f, &hdr, body, max, fec_pct, min_parity);
        let pkt_len = encoded.pkt_len;
        let bytes = encoded.slab.len();
        let packets = PacketSlab::new(Bytes::from(encoded.slab), pkt_len);
        self.sent.lock().unwrap().add(generation, f, Instant::now(), packets.clone());
        let wire_total = self.wire_sent.fetch_add(bytes as u64, Ordering::Relaxed) + bytes as u64;
        if is_key {
            self.key_end.store(wire_total + self.padding_sent.load(Ordering::Relaxed), Ordering::Relaxed);
        }
        let (bw, path_kind, path_rtt) = net::pacing_path(&self.conn);
        let link_bps = bw.filter(|&b| b > 0).map_or(rate_bps, |b| b as f64);
        let fast_lan = path_kind == net::PathKind::Direct && path_rtt < 10.0;
        self.pacer_bytes.fetch_add(bytes, Ordering::Relaxed);
        if self
            .pacer
            .send(PaceFrame {
                generation,
                packets,
                bytes,
                link_bps,
                fast_lan,
            })
            .is_err()
        {
            self.pacer_bytes.fetch_sub(bytes, Ordering::Relaxed);
            return SubmitOutcome::Rejected;
        }
        if !*self.first_frame_tx.borrow() {
            let _ = self.first_frame_tx.send_replace(true);
        }
        SubmitOutcome::Accepted(f)
    }

    /// Subscribes to the single value-preserving first-frame-accepted signal.
    pub fn subscribe_first_frame(&self) -> tokio::sync::watch::Receiver<bool> {
        self.first_frame_tx.subscribe()
    }

    /// Counters for the last second; resets them. Also writes one line to the
    /// host's log, for diagnosing the sending side.
    pub fn take_stats(&self) -> HostStats {
        let (sec, rate, link) = {
            let mut s = self.st.lock().unwrap();
            (std::mem::take(&mut s.sec), s.rc.bitrate(), s.rc.link())
        };
        let (cwnd, bw, lost, events) = net::path_congestion(&self.conn).unwrap_or_default();
        let big: Vec<String> = sec
            .big
            .iter()
            .map(|(b, budget, key)| format!("{}{}/{} KB", if *key { "key " } else { "" }, b / 1000, budget / 1000))
            .collect();
        crate::log!(
            "tx {} sent {} skipped, rate {:.1} Mbps, link {}, queue max {} KB, window {} KB, BBR estimate {:.1} Mbps, lost pkts {lost}, cc events {events}{}{}",
            sec.sent,
            sec.skipped,
            rate / 1e6,
            link.map_or("?".to_string(), |l| format!("{:.1}", l / 1e6)),
            sec.queued_max / 1000,
            cwnd / 1000,
            bw.unwrap_or(0) as f64 / 1e6,
            if sec.resend_requests == 0 {
                String::new()
            } else {
                format!(", {} shards sent again for {} requests", sec.resent_shards, sec.resend_requests)
            },
            if big.is_empty() { String::new() } else { format!(", big frames: {}", big.join(", ")) },
        );
        let (path, rtt) = net::selected_path_kind_rtt(&self.conn);
        let due = (sec.sent + sec.skipped).max(1);
        HostStats {
            fps: sec.sent as u16,
            kbps: (sec.bytes * 8 / 1000) as u32,
            skipped_pm: (sec.skipped * 1000 / due) as u16,
            frame_rtt_p50_us: (percentile(&sec.frame_rtt, 50.0) * 1000.0) as u32,
            frame_rtt_p95_us: (percentile(&sec.frame_rtt, 95.0) * 1000.0) as u32,
            host_p50_us: percentile(&sec.host_us, 50.0) as u32,
            host_p95_us: percentile(&sec.host_us, 95.0) as u32,
            encode_p50_us: percentile(&sec.encode_us, 50.0) as u32,
            encode_p95_us: percentile(&sec.encode_us, 95.0) as u32,
            path: path.code(),
            path_rtt_us: (rtt * 1000.0) as u32,
            rate_kbps: (rate / 1000.0) as u32,
            size_p50_pct: pct(percentile(&sec.size_ratio, 50.0)),
            size_max_pct: pct(sec.size_ratio.iter().copied().fold(0.0, f64::max)),
        }
    }

    /// Lock-free handle to the current adaptive Opus RED redundancy level (`0..=2`).
    pub fn audio_red_level(&self) -> Arc<AtomicU8> {
        self.audio_red_level.clone()
    }

    async fn read_feedback(self: Arc<Self>) {
        while let Ok(d) = self.conn.read_datagram().await {
            match d.first() {
                Some(&T_ACK) => {
                    let Some(ack) = Ack::parse(&d) else { continue };
                    let mut s = self.st.lock().unwrap();
                    if let Some((sent_at, bytes)) = s.in_flight.remove(&ack.frame) {
                        if ack.resent {
                            // Its delay is the resend's round trip, not the path's.
                            s.rc.on_frame_acked_late(bytes.min(u32::MAX as u64) as u32);
                        } else {
                            let ms = sent_at.elapsed().as_secs_f64() * 1000.0;
                            s.sec.frame_rtt.push(ms);
                            s.rc.on_frame_acked(ms, bytes);
                        }
                    }
                    // Redundant ACK bitmap for the preceding 32 frames: credit
                    // delivered bytes and prevent false timeouts without
                    // polluting RTT samples with later frames' arrival times.
                    let mut mask = ack.prev_mask;
                    while mask != 0 {
                        let bit = mask.trailing_zeros();
                        mask &= mask - 1;
                        let prev = ack.frame.wrapping_sub(bit + 1);
                        if let Some((_, bytes)) = s.in_flight.remove(&prev) {
                            s.rc.on_frame_acked_late(bytes.min(u32::MAX as u64) as u32);
                        }
                    }
                    drop(s);
                    self.sent.lock().unwrap().evict_acked(ack.frame, ack.prev_mask);
                }
                Some(&T_REPORT) => {
                    let Some(r) = Report::parse(&d) else { continue };
                    let mut s = self.st.lock().unwrap();
                    s.rc.on_report(&r);
                    let now_ms = s.started_at.elapsed().as_millis() as u64;
                    let lost = r.shards_expected.saturating_sub(r.shards_received);
                    s.red_ctrl.on_report(r.shards_expected, lost, r.max_run, now_ms);
                    self.audio_red_level.store(s.red_ctrl.level(), Ordering::Relaxed);
                }
                Some(&T_RESEND) => {
                    let Some(r) = Resend::parse(&d) else { continue };
                    let (generation, again) = {
                        let sent = self.sent.lock().unwrap();
                        let generation = sent.generation;
                        if !self.output.permits(generation) { continue; }
                        (generation, sent.wanted(&r))
                    };
                    let mut resent_shards = 0u64;
                    let mut resent_bytes = 0u64;
                    for p in again {
                        if !self.output.permits(generation) { break; }
                        let len = p.len() as u64;
                        if self.conn.send_datagram(p).is_err() {
                            break;
                        }
                        resent_shards += 1;
                        resent_bytes += len;
                    }
                    if resent_bytes > 0 {
                        self.wire_sent.fetch_add(resent_bytes, Ordering::Relaxed);
                    }
                    let mut s = self.st.lock().unwrap();
                    s.sec.resend_requests += 1;
                    s.sec.resent_shards += resent_shards;
                }
                Some(&T_PROBE_RESULT) => {
                    let Some(r) = ProbeResult::parse(&d) else { continue };
                    let mut s = self.st.lock().unwrap();
                    if s.probe_sent.is_some_and(|(id, _, _)| id == r.id) {
                        probe_answered(&mut s, r);
                    } else if s.probe_running == Some(r.id) {
                        s.probe_early.get_or_insert(r);
                    }
                }
                _ => {}
            }
        }
    }

    /// Every 100 ms: time out unacked frames, pick a new bitrate and give it
    /// to the congestion controller as its floor.
    async fn control(self: Arc<Self>) {
        let mut tick = tokio::time::interval(REPORT_EVERY);
        let mut last_path = (net::PathKind::None, String::new());
        while self.conn.close_reason().is_none() {
            tick.tick().await;
            let (k, addr, rtt) = net::selected_path(&self.conn);
            let timeout = Duration::from_secs_f64(rtt.max(0.0) * 2.0 / 1000.0).clamp(FRAME_TIMEOUT, MAX_FRAME_TIMEOUT);
            let now = Instant::now();
            self.sent.lock().unwrap().prune_expired(now);
            let mut s = self.st.lock().unwrap();
            let before = s.in_flight.len();
            let last_sent = (s.frame > 0).then(|| s.frame.wrapping_sub(1));
            let last_was_in_flight = last_sent.is_some_and(|f| s.in_flight.contains_key(&f));
            // Plus the frame's own time to leave at the current rate: a 140 KB
            // key frame takes ~700 ms at 1.5 Mbps and is not lost at 500 ms.
            let rate = s.rc.bitrate().max(1.0);
            s.in_flight
                .retain(|_, (at, b)| now.duration_since(*at) < timeout + Duration::from_secs_f64(*b as f64 * 8.0 / rate));
            let now_ms = now.saturating_duration_since(s.started_at).as_millis() as u64;
            let timed_out = before - s.in_flight.len();
            if timed_out > 0 {
                s.red_ctrl.on_timeout(now_ms);
            }
            for _ in 0..timed_out {
                s.rc.on_frame_failed();
            }
            // If the very last frame sent before the screen went still lost all
            // its shards, the viewer never saw a shard or a later frame number
            // and cannot ask for a keyframe. Recover automatically once, but
            // only when that frame is the one lost lately: when frames before
            // it failed too, the path itself is gone, and a key frame then
            // waits in our queue at the old path's rate. On a LAN cut
            // (netshape, 2026-11-29) that was 217 KB at 75 Mbps, which the
            // new relay path took 2.5 s to send while the viewer's own
            // requests were refused. The viewer asks for one as soon as
            // frames reach it again.
            let alone = timed_out == 1 && s.last_frame_timeout.is_none_or(|t| now.duration_since(t) >= timeout);
            if timed_out > 0 {
                s.last_frame_timeout = Some(now);
            }
            if last_was_in_flight
                && let Some(f) = last_sent
                && !s.in_flight.contains_key(&f)
                && !self.paused.load(Ordering::Relaxed)
                && alone
                && s.last_key_frame != Some(f)
                && s.last_timeout_rekey.is_none_or(|t| now.duration_since(t) >= timeout)
            {
                s.last_timeout_rekey = Some(now);
                self.want_key.store(true, Ordering::Relaxed);
            }
            // Another address is another network as often as not (a laptop
            // leaving a phone hotspot for WiFi stays "direct").
            if (k, &addr) != (last_path.0, &last_path.1) {
                s.rc.new_path();
                if last_path.0 != net::PathKind::None {
                    s.red_ctrl.on_path_change(now_ms);
                }
                last_path = (k, addr);
            }
            let red_lv = s.red_ctrl.tick(now_ms);
            self.audio_red_level.store(red_lv, Ordering::Relaxed);
            let rate = s.rc.update(now);
            let fec = s.rc.fec_pct();
            let wire_sent = self.wire_sent.load(Ordering::Relaxed);
            let wire = (wire_sent - s.wire_seen) as f64 * 8.0 / REPORT_EVERY.as_secs_f64();
            s.wire_seen = wire_sent;
            s.wire_bps = 0.5 * s.wire_bps + 0.5 * wire;
            if !self.paused.load(Ordering::Relaxed)
                && let Some(p) = s.rc.probe(now)
            {
                // Padding tops the frames up to the probe's rate (in wire
                // bytes), and is at least a quarter of it.
                let k = 1.0 + fec as f64 / 100.0;
                let pad = (p.bps * k - s.wire_bps).max(0.25 * p.bps * k);
                let max = self.conn.max_datagram_size().unwrap_or(1200).min(MAX_DATAGRAM);
                let normal = (rate / 8.0 / self.fps.load(Ordering::Relaxed).max(1) as f64) as usize;
                let max_queue = probe_max_queue(normal, fec, max, s.rc.min_parity(), pad, rate);
                s.probe_floor = Some((p.bps, now + PROBE_TIME + REPORT_EVERY));
                let quiet = now + PROBE_TIME + PROBE_QUIET;
                s.own_backlog_until = Some(s.own_backlog_until.map_or(quiet, |t| t.max(quiet)));
                s.probe_sent = None;
                s.probe_running = Some(p.id);
                s.probe_early = None;
                tokio::spawn(self.clone().send_probe(p.id, pad, max, max_queue));
            }
            let floor = match s.probe_floor {
                Some((bps, until)) if now < until => rate.max(bps),
                _ => rate,
            };
            self.floor.set(floor, fec);
        }
        self.floor.clear();
    }

    /// Sends probe `id`'s padding: `pad_bps` of `len`-byte datagrams for
    /// `PROBE_TIME`, while under `max_queue` bytes wait to be sent (so frames
    /// are not skipped behind it). Stops early once the round trip has grown
    /// by `PROBE_ABORT_MS`: the link is full, and more padding only queues.
    async fn send_probe(self: Arc<Self>, id: u16, pad_bps: f64, len: usize, max_queue: usize) {
        let rtt = || net::selected_path_kind_rtt(&self.conn).1;
        let rtt0 = rtt();
        let wire0 = self.wire_sent.load(Ordering::Relaxed);
        let start = Instant::now();
        let (mut sent, mut held) = (0usize, false);
        // Wire bytes so far (frames and padding), and when: just after the
        // first padding datagram and after the latest. The viewer counts what
        // arrives between its first and last padding datagram, so a frame
        // handed over after the last one (it arrives after it) must not count
        // as sent: a key frame there read a LAN carrying 40 Mbps at 3.8
        // (2026-11-24).
        let wire_now = |sent: usize| self.wire_sent.load(Ordering::Relaxed) + sent as u64;
        let mut first: Option<(Instant, u64)> = None;
        let mut last: Option<(Instant, u64)> = None;
        let cap = effective_probe_cap(max_queue, self.admission_limit.load(Ordering::Relaxed));
        let step = probe_step(pad_bps, cap);
        let mut tick = tokio::time::interval(step);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut accounted = 0usize;
        let datagram = Bytes::from(probe_datagram(id, len));
        loop {
            tick.tick().await;
            let elapsed = start.elapsed();
            if elapsed >= PROBE_TIME || rtt() - rtt0 > PROBE_ABORT_MS || self.conn.close_reason().is_some() {
                break;
            }
            let cap = effective_probe_cap(max_queue, self.admission_limit.load(Ordering::Relaxed));
            let (pkt_budget, target) = probe_wakeup_packets(pad_bps, len, elapsed, step, accounted, cap);
            let before = sent;
            for _ in 0..pkt_budget {
                if self.queued_bytes().saturating_add(len) > cap {
                    held = true;
                    accounted = accounted.max(target);
                    break;
                }
                if self.conn.send_datagram(datagram.clone()).is_err() {
                    return;
                }
                self.padding_sent.fetch_add(len as u64, Ordering::Relaxed);
                sent += len;
                accounted += len;
                if first.is_none() {
                    first = Some((Instant::now(), wire_now(sent)));
                }
            }
            if sent > before {
                last = Some((Instant::now(), wire_now(sent)));
            }
        }
        // Padding that all left within one step spans microseconds and reads
        // as Gbit/s; such probes use the whole run instead.
        let bps = match (first, last) {
            (Some((t0, b0)), Some((t1, b1))) if t1.duration_since(t0) >= PROBE_STEP => {
                (b1 - b0) as f64 * 8.0 / (t1 - t0).as_secs_f64()
            }
            _ => (wire_now(sent) - wire0) as f64 * 8.0 / start.elapsed().as_secs_f64().max(1e-3),
        };
        // Cut short (a Wi-Fi round trip that jumped for a moment), sent at
        // under half the padding rate, or genuinely starved by our own queue
        // (<90% of requested padding sent): what got through says little about
        // the link, so it must not lower it. A single-tick pause when a normal
        // video frame briefly enters the queue that catches up to >=90% of
        // requested padding is not self-throttling.
        held = probe_own_limited(held, sent, start.elapsed(), bps, pad_bps);
        let mut s = self.st.lock().unwrap();
        if s.probe_running != Some(id) {
            // A newer probe started meanwhile.
            return;
        }
        s.probe_running = None;
        s.probe_sent = Some((id, bps, held));
        if let Some(r) = s.probe_early.take() {
            probe_answered(&mut s, r);
        }
    }
}

/// Excuse window for local encoder overshoots (>1.17x budget) so routine
/// P-frame variance at low bitrates (e.g. 1.5 Mbps / 30 fps where
/// `wire_normal` is ~7 KB) does not misreport network backlog and starve
/// probes, while normal-sized frames or persistent bottleneck queues still
/// trigger `on_backlog` once the single-frame drain time elapses.
fn own_backlog_exemption(payload_len: usize, budget: usize, rate_bps: f64) -> Option<Duration> {
    if payload_len > budget + budget / 6 {
        let extra = (payload_len - budget) as f64 * 8.0 / rate_bps.max(1.0);
        Some(Duration::from_secs_f64(extra) + PACE_MAX)
    } else {
        None
    }
}

/// Hard send-queue cap (already-queued QUIC datagrams + pacer-reserved bytes)
/// for probe padding. Keeps normal frames from skipping behind padding, allows
/// at least 1.5 probe steps at high fps, and adds a soft low-rate floor capped
/// at 8 KiB / 45 ms of wire rate so 1.5 Mbps / 30 fps probes are not
/// self-throttled without inflating bottleneck queuing latency.
fn probe_max_queue(
    normal: usize,
    fec: u32,
    max_datagram: usize,
    min_parity: u16,
    pad_bps: f64,
    rate_bps: f64,
) -> usize {
    let min_probe_queue = (pad_bps / 8.0 * PROBE_STEP.as_secs_f64() * 1.5) as usize;
    let low_rate_floor = ((rate_bps / 8.0) * 0.045).min(8192.0) as usize;
    (wire_frame_bytes(normal, fec, max_datagram, min_parity) * 9 / 10)
        .max(min_probe_queue)
        .max(low_rate_floor)
        .max(2 * max_datagram)
        .min(SEND_BUFFER)
}

/// Bounds probe padding to the live video frame admission waterline when known.
fn effective_probe_cap(probe_cap: usize, admission: usize) -> usize {
    if admission > 0 { probe_cap.min(admission) } else { probe_cap }
}

/// Switches probe pacing from 5 ms to 1 ms when a single 5 ms burst would
/// exceed half the send-queue cap.
fn probe_step(pad_bps: f64, max_queue: usize) -> Duration {
    if pad_bps / 8.0 * PROBE_STEP.as_secs_f64() > max_queue as f64 * 0.5 {
        Duration::from_millis(1)
    } else {
        PROBE_STEP
    }
}

/// Packet budget for one probe wakeup: preserves cumulative rate across OS
/// timer jitter while capping any single wakeup burst to half the queue cap.
fn probe_wakeup_packets(
    pad_bps: f64,
    len: usize,
    elapsed: Duration,
    step: Duration,
    accounted: usize,
    cap: usize,
) -> (usize, usize) {
    let target = (pad_bps / 8.0 * (elapsed + step).min(PROBE_TIME).as_secs_f64()) as usize;
    let due = target.saturating_sub(accounted).min((cap / 2).max(len));
    (due / len.max(1), target)
}

/// Whether the probe was genuinely limited by our own queue or cut short, as
/// opposed to pausing for a single 5 ms tick when a video frame landed and
/// catching back up to >=90% of the requested padding.
fn probe_own_limited(held_any_tick: bool, sent_pad: usize, ran: Duration, sent_bps: f64, pad_bps: f64) -> bool {
    let pad_due = pad_bps / 8.0 * ran.as_secs_f64();
    let starved = held_any_tick && (sent_pad as f64) < 0.9 * pad_due;
    starved || probe_inconclusive(ran, sent_bps, pad_bps)
}

/// A probe that ran under half its time or sent under half its padding rate.
fn probe_inconclusive(ran: Duration, sent_bps: f64, pad_bps: f64) -> bool {
    ran < PROBE_TIME / 2 || sent_bps < 0.5 * pad_bps
}

/// The viewer answered the probe in `s.probe_sent` with `r`.
fn probe_answered(s: &mut State, r: ProbeResult) {
    let Some((id, sent, held)) = s.probe_sent.take() else { return };
    // Both in wire bytes; the rate controller counts frame bytes.
    let wire = 1.0 + s.rc.fec_pct() as f64 / 100.0;
    let got = r.bps();
    crate::log!(
        "probe {id}: {:.1} Mbps sent, {:.1} got through{}",
        sent / 1e6,
        got / 1e6,
        if held { " (padding held back by our own queue)" } else { "" }
    );
    s.rc.on_probe(Instant::now(), id, sent / wire, got / wire, held);
}

/// Estimates the wire datagram bytes (payload + FEC parity + shard headers)
/// emitted for a frame of `payload` bytes. Monotonically non-decreasing in
/// both `payload` and `fec_pct`. Parity counts as its share of the payload,
/// under what a small frame's whole-shard parity really is; the queue limits
/// that use it are set for this. With the exact size, frames queued longer
/// and the picture took longer to come back after the link dropped from 8 to
/// 1.5 Mbps (netshape, 2026-11-25).
fn wire_frame_bytes(payload: usize, fec_pct: u32, max_datagram: usize, min_parity: u16) -> usize {
    let max_payload = (max_datagram.saturating_sub(SHARD_HDR) & !1).max(2);
    let data_shards = payload.div_ceil(max_payload).max(1);
    let parity_shards = parity_count(data_shards, fec_pct, min_parity);
    let wire_payload = payload.saturating_mul(100 + fec_pct as usize).div_ceil(100);
    wire_payload.saturating_add((data_shards + parity_shards) * SHARD_HDR)
}

/// Send-queue admission waterline for one frame: allows at least one wire
/// frame at the encoder's bitrate, and on a faster proven link allows up to
/// one frame interval of proven link capacity (capped at 128 KB / quarter send
/// buffer) so VBR overshoots on low-bitrate tiers do not trip false backlog
/// skips and collapse the link estimate.
fn admission_bytes(wire_normal: usize, link_bps: Option<f64>, fps: u32) -> usize {
    let cap = (SEND_BUFFER / 4).min(128 * 1024);
    let link_frame = link_bps
        .map(|bps| ((bps / 8.0 / fps.max(1) as f64) as usize).min(cap))
        .unwrap_or(0);
    wire_normal.max(link_frame)
}

/// noq-proto reserves space for one Datagram even when no payload is queued.
fn transport_queued(space: usize) -> usize {
    const EMPTY_SPACE: usize = SEND_BUFFER - size_of::<noq_proto::Datagram>();
    EMPTY_SPACE.saturating_sub(space)
}

/// Tracks queued `pacer_bytes` for one frame in `pace()`, subtracting each
/// packet immediately after `send_datagram` and any remaining bytes on drop.
struct PacerBytesGuard<'a> {
    counter: &'a AtomicUsize,
    remaining: usize,
}

impl PacerBytesGuard<'_> {
    fn take(&mut self, bytes: usize) {
        let sub = bytes.min(self.remaining);
        self.remaining -= sub;
        if sub > 0 {
            self.counter.fetch_sub(sub, Ordering::Relaxed);
        }
    }
}

impl Drop for PacerBytesGuard<'_> {
    fn drop(&mut self) {
        if self.remaining > 0 {
            self.counter.fetch_sub(self.remaining, Ordering::Relaxed);
        }
    }
}

/// Ratio to percent for the stats message; 0 when there were no frames.
fn pct(ratio: f64) -> u16 {
    if ratio.is_nan() { 0 } else { (ratio * 100.0).min(65535.0) as u16 }
}

/// Adaptive pacing spread: burst small frames and normal frames on a fast
/// direct LAN immediately (QUIC's built-in microsecond BBR pacer handles them
/// without coarse 1 ms sleeps), and spread giant keyframes (>64 KB) or higher-
/// RTT Wi-Fi/WAN frames at ~1.25x the measured BBR link bandwidth (capped at
/// half a frame interval and `PACE_MAX`).
fn pace_spread(packets: usize, bytes: usize, fps: u32, link_bps: f64, fast_lan: bool) -> Duration {
    if packets <= 6 || (fast_lan && bytes <= 64_000) {
        return Duration::ZERO;
    }
    let max_spread = Duration::from_secs_f64(PACE_SHARE / fps.max(1) as f64).min(PACE_MAX);
    let adaptive = Duration::from_secs_f64((bytes as f64 * 8.0) / (link_bps.max(1.0) * 1.25)).min(max_spread);
    if adaptive < PACE_GAP { Duration::ZERO } else { adaptive }
}

/// Spreads each frame's datagrams smoothly when needed, without adding fixed
/// delay to small frames on fast links or starving control stream messages.
async fn pace(
    conn: Connection,
    mut rx: mpsc::UnboundedReceiver<PaceFrame>,
    fps: Arc<AtomicU32>,
    pacer_bytes: Arc<AtomicUsize>,
    ctrl_pending: Arc<AtomicBool>,
    output: Arc<OutputFence>,
) {
    let ctrl_backlog_threshold = MAX_DATAGRAM * 4;
    'frames: while let Some(frame) = rx.recv().await {
        let mut guard = PacerBytesGuard { counter: &pacer_bytes, remaining: frame.bytes };
        let count = frame.packets.len();
        let spread = pace_spread(count, frame.bytes, fps.load(Ordering::Relaxed), frame.link_bps, frame.fast_lan);
        let plan = pacer::plan(count, spread, PACE_GAP);
        let start = tokio::time::Instant::now();
        let mut idx = 0usize;
        let mut yielded_for_ctrl = false;
        for (off, n) in plan {
            if !off.is_zero() {
                tokio::time::sleep_until(start + off).await;
            }
            for _ in 0..n {
                let Some(p) = frame.packets.packet(idx) else { break };
                idx += 1;
                if !yielded_for_ctrl && ctrl_pending.swap(false, Ordering::AcqRel) {
                    // `noq-proto` packs DATAGRAM frames ahead of STREAM frames;
                    // only yield when outgoing datagrams have actually built up,
                    // avoiding repeated coarse 1-2 ms Windows timer sleeps on
                    // every packet.
                    if transport_queued(conn.datagram_send_buffer_space()) > ctrl_backlog_threshold {
                        yielded_for_ctrl = true;
                        tokio::task::yield_now().await;
                        if transport_queued(conn.datagram_send_buffer_space()) > ctrl_backlog_threshold {
                            tokio::time::sleep(Duration::from_millis(1)).await;
                        }
                    }
                }
                if !output.permits(frame.generation) { continue 'frames; }
                let len = p.len();
                let _ = conn.send_datagram(p);
                guard.take(len);
            }
        }
        drop(guard);
        if conn.close_reason().is_some() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rc_stream::rate::MIN_PARITY;

    #[test]
    fn issue11_privacy_switch_never_revalidates_queued_output() {
        let fence = OutputFence::default();
        let old = fence.generation();
        fence.block();
        let blocked = fence.generation();
        assert!(!fence.permits(old) && !fence.permits(blocked));
        assert!(!fence.resume_verified(blocked, false));
        assert_eq!(fence.generation(), blocked);
        assert!(fence.resume_verified(blocked, true));
        assert!(!fence.permits(old) && !fence.permits(blocked) && fence.permits(fence.generation()));
        fence.block();
        assert!(!fence.resume_verified(blocked, true));
        assert!(!fence.permits(fence.generation()));
    }

    #[test]
    fn short_or_starved_probes_do_not_lower_the_link() {
        let ms = Duration::from_millis;
        assert!(probe_inconclusive(ms(40), 50e6, 50e6), "cut short by a round-trip spike");
        assert!(probe_inconclusive(ms(200), 20e6, 50e6), "padding sent at under half its rate");
        assert!(!probe_inconclusive(ms(200), 48e6, 50e6));
        assert!(!probe_inconclusive(ms(120), 30e6, 50e6));
    }

    #[test]
    fn pace_spread_is_fast_on_lan_and_smooth_on_wifi_and_wan() {
        // Small frame: no pacing delay regardless of link speed.
        assert_eq!(pace_spread(5, 6_000, 60, 2e6, false), Duration::ZERO);
        // Fast direct LAN (<10 ms RTT), normal 30 KB drag frame: immediate (QUIC BBR paces it).
        assert_eq!(pace_spread(24, 30_000, 120, 60e6, true), Duration::ZERO);
        // Fast direct LAN, giant 180 KB keyframe: still smoothly spread (capped at 0.5/120).
        let lan_key = pace_spread(140, 180_000, 120, 80e6, true);
        assert!((lan_key.as_secs_f64() - (PACE_SHARE / 120.0)).abs() < 1e-6);
        // Higher-RTT Wi-Fi/WAN (60 Mbps BBR, 120 fps), 20 KB drag frame: ~2.13 ms.
        let wifi = pace_spread(16, 20_000, 120, 60e6, false);
        assert!(wifi >= Duration::from_micros(2000) && wifi <= Duration::from_micros(2300));
        // Higher-RTT Wi-Fi/WAN, 45 KB frame: capped at 0.5 / 120 (~4.17 ms).
        let wifi_big = pace_spread(36, 45_000, 120, 60e6, false);
        assert!((wifi_big.as_secs_f64() - (PACE_SHARE / 120.0)).abs() < 1e-6);
        // Slow WAN (4 Mbps, 60 fps), 20 KB frame: capped at PACE_MAX (5 ms).
        assert_eq!(pace_spread(16, 20_000, 60, 4e6, false), PACE_MAX);
    }

    #[test]
    fn wire_frame_bytes_is_monotonic_and_accounts_for_fec_and_headers() {
        for fec_pct in [0, 10, 20, 50] {
            let mut prev = 0;
            for payload in (1..=10_000).chain((10_000..=150_000).step_by(977)) {
                let wire = wire_frame_bytes(payload, fec_pct, MAX_DATAGRAM, MIN_PARITY);
                assert!(wire >= prev, "non-monotonic at payload={payload}, fec={fec_pct}: {wire} < {prev}");
                assert!(wire > payload, "missing header/FEC overhead at payload={payload}");
                prev = wire;
            }
        }

        // Monotonic in FEC percentage as well.
        let payload = 50_000;
        let w0 = wire_frame_bytes(payload, 0, MAX_DATAGRAM, MIN_PARITY);
        let w10 = wire_frame_bytes(payload, 10, MAX_DATAGRAM, MIN_PARITY);
        let w50 = wire_frame_bytes(payload, 50, MAX_DATAGRAM, MIN_PARITY);
        assert!(w0 < w10 && w10 < w50);
        // 50% FEC adds ~50% payload plus parity shard headers.
        assert!(w50 >= payload * 3 / 2);
    }

    #[test]
    fn transport_queue_counts_payload_only() {
        let empty = SEND_BUFFER - size_of::<noq_proto::Datagram>();
        let threshold = MAX_DATAGRAM * 4;
        for bytes in [0, 1, MAX_DATAGRAM, threshold - 1, threshold, threshold + 1, empty - 1, empty] {
            assert_eq!(transport_queued(empty - bytes), bytes);
        }
        assert_eq!(transport_queued(empty + 1), 0);
        assert_eq!(transport_queued(SEND_BUFFER), 0);
    }

    #[test]
    fn admission_bytes_absorbs_vbr_overshoot_on_fast_link_without_loosening_slow_link() {
        // Unknown or slow link: stays at wire_normal so bottlenecks still skip promptly.
        assert_eq!(admission_bytes(7_500, None, 30), 7_500);
        assert_eq!(admission_bytes(7_500, Some(1.5e6), 30), 7_500);
        // Fast LAN with encoder capped at 4.4 Mbps / 30 fps (wire_normal ~21 KB):
        // proven 50 Mbps link absorbs 36 KB VBR overshoots up to the 128 KB cap.
        let lan = admission_bytes(21_000, Some(50e6), 30);
        assert!(lan >= 36_000 && lan <= 128 * 1024, "lan admission {lan}");
        // Mid-speed 8 Mbps link at 30 fps: allows ~33 KB (1 frame of link capacity).
        assert_eq!(admission_bytes(21_000, Some(8e6), 30), (8e6 / 8.0 / 30.0) as usize);
    }

    #[tokio::test]
    async fn key_frame_clears_when_pacer_and_transport_drain() {
        use iroh::{Endpoint, RelayMode, endpoint::presets::Minimal};

        let alpn = crate::proto::ALPN;
        let bind = || Endpoint::builder(Minimal).clear_ip_transports()
            .bind_addr("127.0.0.1:0").unwrap().alpns(vec![alpn.to_vec()])
            .transport_config(net::transport_config()).relay_mode(RelayMode::Disabled).bind();
        let (sender, receiver) = tokio::try_join!(bind(), bind()).unwrap();
        let addr = net::dial_addr(receiver.id(), &receiver.bound_sockets(), &[]);
        let (conn, peer) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(sender.connect(addr, alpn), async { receiver.accept().await.unwrap().await.unwrap() })
        }).await.unwrap();
        let tx = VideoTx::start(conn.unwrap(), cc::Floor::new(), 60, 20e6, Arc::default(), Arc::default());
        let empty = SEND_BUFFER - size_of::<noq_proto::Datagram>();
        assert_eq!(tx.conn.datagram_send_buffer_space(), empty);
        tx.wire_sent.store(6000, Ordering::Relaxed);
        tx.padding_sent.store(100, Ordering::Relaxed);
        tx.key_end.store(6100, Ordering::Relaxed);
        assert!(!tx.key_frame_queued());

        // On a current-thread runtime, poll the actual pacer before QUIC can drain.
        let (send, rx) = mpsc::unbounded_channel();
        let packets = PacketSlab::new(Bytes::from_static(&[0; 6000]), 1000);
        send.send(PaceFrame { generation: 0, packets, bytes: 6000, link_bps: 20e6, fast_lan: true }).unwrap();
        drop(send);
        tx.pacer_bytes.store(6000, Ordering::Relaxed);
        tx.notify_ctrl();
        assert!(tx.key_frame_queued());
        tokio::select! {
            biased;
            () = pace(
                tx.conn.clone(), rx, tx.fps.clone(), tx.pacer_bytes.clone(), tx.ctrl_pending.clone(), tx.output.clone(),
            ) => {}
            () = std::future::ready(()) => panic!("pacer-only backlog must not yield for control"),
        }
        assert_eq!(tx.pacer_bytes.load(Ordering::Relaxed), 0);
        assert_eq!(tx.conn.datagram_send_buffer_space(), empty - 6000);
        assert!(tx.key_frame_queued());
        tokio::time::timeout(Duration::from_secs(5), async {
            for _ in 0..6 { peer.read_datagram().await.unwrap(); }
        }).await.unwrap();
        assert!(!tx.key_frame_queued());
        tokio::join!(sender.close(), receiver.close());
    }

    #[test]
    fn pacer_bytes_guard_subtracts_per_packet_and_on_early_drop() {
        let counter = AtomicUsize::new(5000);
        {
            let mut g = PacerBytesGuard { counter: &counter, remaining: 3000 };
            g.take(1200);
            assert_eq!(counter.load(Ordering::Relaxed), 3800);
            g.take(1200);
            assert_eq!(counter.load(Ordering::Relaxed), 2600);
            // Simulate early exit / task cancellation with 600 bytes still unsent.
        }
        assert_eq!(counter.load(Ordering::Relaxed), 2000);

        // Guard clamps to `remaining` so it cannot underflow `counter`.
        {
            let mut g = PacerBytesGuard { counter: &counter, remaining: 1000 };
            g.take(1500);
            assert_eq!(counter.load(Ordering::Relaxed), 1000);
        }
        assert_eq!(counter.load(Ordering::Relaxed), 1000);
    }

    #[test]
    fn frame_header_and_body_encode_identically_to_concatenated_payload() {
        let header = crate::proto::FrameHeader {
            key: true,
            hevc: true,
            yuv444: false,
            width: 1920,
            height: 1080,
            host_us: 4321,
        };
        let hdr = header.to_bytes();
        let mut enc_parts = FrameEncoder::new();
        let mut enc_full = FrameEncoder::new();
        for &(frame, body_len, fec_pct) in &[(1, 0usize, 20u32), (2, 120, 0), (3, 5_000, 20), (4, 32_768, 35)] {
            let body: Vec<u8> = (0..body_len).map(|i| (i * 13 + 5) as u8).collect();
            let mut concat = Vec::with_capacity(hdr.len() + body.len());
            header.write(&mut concat);
            concat.extend_from_slice(&body);
            assert_eq!(hdr.len() + body.len(), concat.len());

            let parts = enc_parts.encode_frame_parts(frame, &hdr, &body, MAX_DATAGRAM, fec_pct, MIN_PARITY);
            let full = enc_full.encode_frame(frame, &concat, MAX_DATAGRAM, fec_pct, MIN_PARITY);
            assert_eq!(parts.iter().collect::<Vec<_>>(), full, "mismatch for frame {frame} (body_len={body_len}, fec_pct={fec_pct})");
        }
    }

    #[test]
    fn w3_real_video_tx_low_rate_probe_not_self_throttled() {
        let t0 = Instant::now();
        let mut rc = RateController::new(RateConfig::new(1.5e6, 20.0e6), t0);
        let max_dgram = 1200usize;
        let step_ms = 5u64;
        let mut queued = 0usize;
        let mut own_backlog_until: Option<Instant> = None;
        let mut wire_bps = 1.5e6;
        let mut wire_in_tick = 0u64;

        struct ActiveProbe {
            id: u16,
            pad_bps: f64,
            max_queue: usize,
            start: Instant,
            sent_pad: usize,
            wire_at_start: u64,
            held: bool,
        }
        let mut active: Option<ActiveProbe> = None;
        let mut pending_reply: Option<(Instant, u16, f64, f64, bool)> = None;
        let mut wire_total = 0u64;
        let mut next_frame_ms = 0u64;
        let mut frame_idx = 0usize;
        let mut recovery_held_probes = 0usize;
        let mut recovered_at_ms: Option<u64> = None;

        // 0..2s: 30 Mbps wire warm-up -> 2..10s: 1.5 Mbps drop -> 10..15s: 30 Mbps wire recovery
        // (30 Mbps wire comfortably carries 20 Mbps max video + 10% FEC + headroom.)
        for ms in (0..=15_000u64).step_by(step_ms as usize) {
            let now = t0 + Duration::from_millis(ms);
            let (link_bps, fps) = if ms < 2_000 {
                (30.0e6, 60u32)
            } else if ms < 10_000 {
                (1.5e6, 30u32)
            } else {
                (30.0e6, 30u32)
            };
            // Drain send queue at real link capacity.
            let drain = (link_bps / 8.0 * (step_ms as f64 / 1000.0)) as usize;
            let drained = queued.min(drain);
            queued -= drained;
            if drained > 0 {
                let rtt_ms = 20.0 + (queued as f64 * 8.0 / link_bps) * 1000.0;
                rc.on_frame_acked(rtt_ms, drained as u64);
            }

            // Deliver pending probe answer after 20 ms RTT.
            if let Some((due_at, id, sent_b, got_b, held)) = pending_reply
                && now >= due_at
            {
                pending_reply = None;
                let wire_k = 1.0 + rc.fec_pct() as f64 / 100.0;
                if ms >= 10_000 && held {
                    recovery_held_probes += 1;
                }
                rc.on_probe(now, id, sent_b / wire_k, got_b / wire_k, held);
            }

            // Frame plan + submit using real video_tx queue and exemption math.
            if ms >= next_frame_ms {
                let rate = rc.bitrate();
                let normal = ((rate / 8.0 / fps as f64) as usize).max(1);
                let wire_normal = wire_frame_bytes(normal, rc.fec_pct(), max_dgram, rc.min_parity());
                if queued <= wire_normal {
                    // Realistic active-desktop P-frame variance (1.05x, 1.15x, 1.22x).
                    let factor = [1.05, 1.15, 1.22][frame_idx % 3];
                    let payload = ((normal as f64 * factor) as usize).max(1);
                    rc.on_frame_offered(payload as u64);
                    if let Some(excuse) = own_backlog_exemption(payload, normal, rate) {
                        let until = now + excuse;
                        own_backlog_until = Some(own_backlog_until.map_or(until, |t| t.max(until)));
                    }
                    let frame_wire = wire_frame_bytes(payload, rc.fec_pct(), max_dgram, rc.min_parity());
                    queued += frame_wire;
                    wire_total += frame_wire as u64;
                    wire_in_tick += frame_wire as u64;
                } else if own_backlog_until.is_none_or(|t| now >= t) {
                    rc.on_backlog();
                    rc.on_frame_offered(normal as u64);
                }
                frame_idx += 1;
                next_frame_ms += (1000 / fps) as u64;
            }

            // Active probe 5 ms padding step using real `queued + len > max_queue` hard cap.
            if let Some(p) = active.as_mut() {
                let elapsed = now.duration_since(p.start);
                if elapsed >= PROBE_TIME {
                    let ran = elapsed;
                    let sent_bps = (wire_total - p.wire_at_start) as f64 * 8.0 / ran.as_secs_f64();
                    let held = probe_own_limited(p.held, p.sent_pad, ran, sent_bps, p.pad_bps);
                    let got_bps = sent_bps.min(link_bps);
                    pending_reply = Some((now + Duration::from_millis(20), p.id, sent_bps, got_bps, held));
                    active = None;
                } else {
                    let due = (p.pad_bps / 8.0 * elapsed.as_secs_f64()) as usize;
                    while p.sent_pad < due {
                        if queued.saturating_add(max_dgram) > p.max_queue {
                            p.held = true;
                            break;
                        }
                        queued += max_dgram;
                        p.sent_pad += max_dgram;
                        wire_total += max_dgram as u64;
                        wire_in_tick += max_dgram as u64;
                    }
                }
            }

            // 100 ms RateController tick + probe launch.
            if ms % 100 == 0 && ms > 0 {
                let rate = rc.update(now);
                let w = wire_in_tick as f64 * 8.0 / 0.1;
                wire_in_tick = 0;
                wire_bps = 0.5 * wire_bps + 0.5 * w;
                if active.is_none()
                    && let Some(p) = rc.probe(now)
                {
                    let k = 1.0 + rc.fec_pct() as f64 / 100.0;
                    let pad = (p.bps * k - wire_bps).max(0.25 * p.bps * k);
                    let normal = (rate / 8.0 / fps as f64) as usize;
                    let max_queue = probe_max_queue(normal, rc.fec_pct(), max_dgram, rc.min_parity(), pad, rate);
                    let quiet = now + PROBE_TIME + PROBE_QUIET;
                    own_backlog_until = Some(own_backlog_until.map_or(quiet, |t| t.max(quiet)));
                    active = Some(ActiveProbe {
                        id: p.id,
                        pad_bps: pad,
                        max_queue,
                        start: now,
                        sent_pad: 0,
                        wire_at_start: wire_total,
                        held: false,
                    });
                }
                if ms >= 10_000 && recovered_at_ms.is_none() && rate >= 7.28e6 {
                    recovered_at_ms = Some(ms - 10_000);
                }
            }
        }

        let rec_ms = recovered_at_ms.expect("rate must recover above 1080p60 threshold");
        eprintln!(
            "[REAL_VIDEO_TX W3] recovery_held_probes={recovery_held_probes} rec_ms={rec_ms}ms end_rate={:.2}M",
            rc.bitrate() / 1e6
        );
        assert_eq!(recovery_held_probes, 0, "low-rate recovery probes must not self-throttle");
        assert!(rec_ms <= 2_000, "real video_tx W3 rate recovery took {rec_ms} ms, expected <= 2000 ms");
    }

    #[test]
    fn w7_real_video_tx_sustained_2mbps_bottleneck_queue_and_backlog_guard() {
        struct W7Stats {
            avg_rate_mbps: f64,
            end_rate_mbps: f64,
            q_p95_ms: f64,
            q_p99_ms: f64,
            q_max_ms: f64,
            backlog_reports: usize,
        }

        let run_w7 = |legacy: bool, frame_factor: f64| -> W7Stats {
            let t0 = Instant::now();
            let mut rc = RateController::new(RateConfig::new(1.5e6, 20.0e6), t0);
            let max_dgram = 1200usize;
            let step_ms = 5u64;
            let link_bps = 2.0e6;
            let fps = 30u32;
            let mut queued = 0usize;
            let mut own_backlog_until: Option<Instant> = None;
            let mut wire_bps = 2.0e6;
            let mut wire_in_tick = 0u64;
            let mut wire_total = 0u64;
            let mut next_frame_ms = 0u64;
            let mut backlog_reports = 0usize;
            let mut q_samples: Vec<f64> = Vec::new();
            let mut rate_sum = 0.0f64;
            let mut rate_n = 0usize;

            struct ActiveProbe {
                id: u16,
                pad_bps: f64,
                max_queue: usize,
                start: Instant,
                sent_pad: usize,
                wire_at_start: u64,
                held: bool,
            }
            let mut active: Option<ActiveProbe> = None;
            let mut pending_reply: Option<(Instant, u16, f64, f64, bool)> = None;

            for ms in (0..=25_000u64).step_by(step_ms as usize) {
                let now = t0 + Duration::from_millis(ms);
                let drain = (link_bps / 8.0 * (step_ms as f64 / 1000.0)) as usize;
                let drained = queued.min(drain);
                queued -= drained;
                if drained > 0 {
                    let q_ms = (queued as f64 * 8.0 / link_bps) * 1000.0;
                    if ms >= 2_000 {
                        q_samples.push(q_ms);
                    }
                    rc.on_frame_acked(20.0 + q_ms, drained as u64);
                }

                if let Some((due_at, id, sent_b, got_b, held)) = pending_reply
                    && now >= due_at
                {
                    pending_reply = None;
                    let wire_k = 1.0 + rc.fec_pct() as f64 / 100.0;
                    rc.on_probe(now, id, sent_b / wire_k, got_b / wire_k, held);
                }

                if ms >= next_frame_ms {
                    let rate = rc.bitrate();
                    let normal = ((rate / 8.0 / fps as f64) as usize).max(1);
                    let wire_normal = wire_frame_bytes(normal, rc.fec_pct(), max_dgram, rc.min_parity());
                    if queued <= wire_normal {
                        let payload = ((normal as f64 * frame_factor) as usize).max(1);
                        rc.on_frame_offered(payload as u64);
                        let excuse = if legacy {
                            (payload > normal + normal / 2).then(|| {
                                let extra = (payload - normal) as f64 * 8.0 / rate.max(1.0);
                                Duration::from_secs_f64(extra) + PACE_MAX
                            })
                        } else {
                            own_backlog_exemption(payload, normal, rate)
                        };
                        if let Some(ex) = excuse {
                            let until = now + ex;
                            own_backlog_until = Some(own_backlog_until.map_or(until, |t| t.max(until)));
                        }
                        let frame_wire = wire_frame_bytes(payload, rc.fec_pct(), max_dgram, rc.min_parity());
                        queued += frame_wire;
                        wire_total += frame_wire as u64;
                        wire_in_tick += frame_wire as u64;
                    } else if own_backlog_until.is_none_or(|t| now >= t) {
                        backlog_reports += 1;
                        rc.on_backlog();
                        rc.on_frame_offered(normal as u64);
                    }
                    next_frame_ms += (1000 / fps) as u64;
                }

                if let Some(p) = active.as_mut() {
                    let elapsed = now.duration_since(p.start);
                    if elapsed >= PROBE_TIME {
                        let sent_bps = (wire_total - p.wire_at_start) as f64 * 8.0 / elapsed.as_secs_f64();
                        let held = if legacy {
                            p.held || probe_inconclusive(elapsed, sent_bps, p.pad_bps)
                        } else {
                            probe_own_limited(p.held, p.sent_pad, elapsed, sent_bps, p.pad_bps)
                        };
                        pending_reply = Some((now + Duration::from_millis(20), p.id, sent_bps, sent_bps.min(link_bps), held));
                        active = None;
                    } else {
                        let due = (p.pad_bps / 8.0 * elapsed.as_secs_f64()) as usize;
                        while p.sent_pad < due {
                            let over = if legacy { queued > p.max_queue } else { queued.saturating_add(max_dgram) > p.max_queue };
                            if over {
                                p.held = true;
                                break;
                            }
                            queued += max_dgram;
                            if !legacy {
                                assert!(queued <= p.max_queue, "probe exceeded hard max_queue cap: {queued} > {}", p.max_queue);
                            }
                            p.sent_pad += max_dgram;
                            wire_total += max_dgram as u64;
                            wire_in_tick += max_dgram as u64;
                        }
                    }
                }

                if ms % 100 == 0 && ms > 0 {
                    let rate = rc.update(now);
                    if ms >= 2_000 {
                        rate_sum += rate;
                        rate_n += 1;
                    }
                    let w = wire_in_tick as f64 * 8.0 / 0.1;
                    wire_in_tick = 0;
                    wire_bps = 0.5 * wire_bps + 0.5 * w;
                    if active.is_none()
                        && let Some(p) = rc.probe(now)
                    {
                        let k = 1.0 + rc.fec_pct() as f64 / 100.0;
                        let pad = (p.bps * k - wire_bps).max(0.25 * p.bps * k);
                        let normal = (rate / 8.0 / fps as f64) as usize;
                        let max_queue = if legacy {
                            let min_probe_queue = (pad / 8.0 * PROBE_STEP.as_secs_f64() * 1.5) as usize;
                            (wire_frame_bytes(normal, rc.fec_pct(), max_dgram, rc.min_parity()) * 9 / 10)
                                .max(min_probe_queue)
                                .max(2 * max_dgram)
                        } else {
                            probe_max_queue(normal, rc.fec_pct(), max_dgram, rc.min_parity(), pad, rate)
                        };
                        let quiet = now + PROBE_TIME + PROBE_QUIET;
                        own_backlog_until = Some(own_backlog_until.map_or(quiet, |t| t.max(quiet)));
                        active = Some(ActiveProbe {
                            id: p.id,
                            pad_bps: pad,
                            max_queue,
                            start: now,
                            sent_pad: 0,
                            wire_at_start: wire_total,
                            held: false,
                        });
                    }
                }
            }

            q_samples.sort_by(f64::total_cmp);
            let q_max_ms = q_samples.last().copied().unwrap_or(0.0);
            W7Stats {
                avg_rate_mbps: (rate_sum / rate_n.max(1) as f64) / 1e6,
                end_rate_mbps: rc.bitrate() / 1e6,
                q_p95_ms: percentile(&mut q_samples, 95.0),
                q_p99_ms: percentile(&mut q_samples, 99.0),
                q_max_ms,
                backlog_reports,
            }
        };

        // Apples-to-apples W7 comparison (old vs new) on 1.0x normal frames and 1.20x persistent overshoot.
        let base_1x = run_w7(true, 1.0);
        let new_1x = run_w7(false, 1.0);
        let base_12x = run_w7(true, 1.2);
        let new_12x = run_w7(false, 1.2);
        eprintln!(
            "[REAL_VIDEO_TX W7 1.0x] OLD: avg={:.2}M end={:.2}M p95={:.1}ms p99={:.1}ms max={:.1}ms backlogs={} | NEW: avg={:.2}M end={:.2}M p95={:.1}ms p99={:.1}ms max={:.1}ms backlogs={}",
            base_1x.avg_rate_mbps, base_1x.end_rate_mbps, base_1x.q_p95_ms, base_1x.q_p99_ms, base_1x.q_max_ms, base_1x.backlog_reports,
            new_1x.avg_rate_mbps, new_1x.end_rate_mbps, new_1x.q_p95_ms, new_1x.q_p99_ms, new_1x.q_max_ms, new_1x.backlog_reports,
        );
        eprintln!(
            "[REAL_VIDEO_TX W7 1.2x] OLD: avg={:.2}M end={:.2}M p95={:.1}ms p99={:.1}ms max={:.1}ms backlogs={} | NEW: avg={:.2}M end={:.2}M p95={:.1}ms p99={:.1}ms max={:.1}ms backlogs={}",
            base_12x.avg_rate_mbps, base_12x.end_rate_mbps, base_12x.q_p95_ms, base_12x.q_p99_ms, base_12x.q_max_ms, base_12x.backlog_reports,
            new_12x.avg_rate_mbps, new_12x.end_rate_mbps, new_12x.q_p95_ms, new_12x.q_p99_ms, new_12x.q_max_ms, new_12x.backlog_reports,
        );
        assert!(new_12x.backlog_reports > 0, "1.20x frame exemption must never mask genuine sustained 2 Mbps backlog");
        assert!(new_1x.q_p95_ms <= base_1x.q_p95_ms + 5.0, "W7 1.0x P95 queue regressed");
        assert!(new_1x.q_p99_ms <= base_1x.q_p99_ms + 5.0, "W7 1.0x P99 queue regressed");
        assert!(new_12x.q_p95_ms <= base_12x.q_p95_ms + 5.0, "W7 1.2x P95 queue regressed");
        assert!(new_12x.q_p99_ms <= base_12x.q_p99_ms + 5.0, "W7 1.2x P99 queue regressed");
        assert!(new_1x.end_rate_mbps <= 2.1 && new_12x.end_rate_mbps <= 2.1);

        // Part B: 1.10x P-frames (inside 1.00-1.17x range) on an uncongested
        // 20 Mbps link at 1.5 Mbps / 30 fps must produce zero false backlog alarms.
        let max_dgram = 1200usize;
        let mut q_uncongested = 0usize;
        let mut false_backlogs = 0usize;
        let normal_1_5m = (1.5e6 / 8.0 / 30.0) as usize;
        let wire_normal_1_5m = wire_frame_bytes(normal_1_5m, 10, max_dgram, MIN_PARITY);
        let payload_1_10x = normal_1_5m * 11 / 10;
        let wire_1_10x = wire_frame_bytes(payload_1_10x, 10, max_dgram, MIN_PARITY);
        for _frame in 0..90 {
            // Drain 33.3 ms at 20 Mbps between frames.
            let drain = (20.0e6 / 8.0 * (1.0 / 30.0)) as usize;
            q_uncongested = q_uncongested.saturating_sub(drain);
            if q_uncongested > wire_normal_1_5m {
                false_backlogs += 1;
            } else {
                q_uncongested += wire_1_10x;
            }
        }
        assert_eq!(false_backlogs, 0, "1.10x P-frames on uncongested link must not false-alarm backlog");
    }

    #[test]
    fn sent_evicts_only_explicit_acks_and_prunes_expired() {
        let t0 = Instant::now();
        let mk = |fill: u8, len: usize| PacketSlab::new(Bytes::from(vec![fill; len]), len);
        let mut sent = Sent::default();
        sent.add(0, 10, t0, mk(10, 100));
        sent.add(0, 11, t0, mk(11, 200));
        sent.add(0, 12, t0, mk(12, 300));
        sent.add(0, 13, t0, mk(13, 400));
        assert_eq!(sent.bytes, 1000);

        // ACK frame 13 and frame 11 (bit 1 -> delta 2); frames 10 and 12 stay for resend.
        sent.evict_acked(13, 1u32 << 1);
        let kept: Vec<u32> = sent.frames.iter().map(|(f, _, _)| *f).collect();
        assert_eq!(kept, vec![10, 12]);
        assert_eq!(sent.bytes, 400);

        // Wrap-around ACK: frame 0 with bit 0 clears u32::MAX.
        sent.add(0, u32::MAX, t0 + Duration::from_secs(1), mk(255, 50));
        sent.add(0, 0, t0 + Duration::from_secs(1), mk(0, 60));
        sent.evict_acked(0, 1u32 << 0);
        let kept: Vec<u32> = sent.frames.iter().map(|(f, _, _)| *f).collect();
        assert_eq!(kept, vec![10, 12]);
        assert_eq!(sent.bytes, 400);

        // Pruning drops entries older than RESEND_KEEP.
        sent.add(0, 14, t0 + RESEND_KEEP, mk(14, 150));
        sent.prune_expired(t0 + RESEND_KEEP + Duration::from_millis(1));
        let kept: Vec<u32> = sent.frames.iter().map(|(f, _, _)| *f).collect();
        assert_eq!(kept, vec![14]);
        assert_eq!(sent.bytes, 150);
    }

    #[test]
    fn effective_probe_cap_respects_admission_waterline() {
        // Explicit 50 Mbps / 120 fps / 35% FEC counterexample where probe_max_queue > B.
        assert_eq!(effective_probe_cap(73_511, 71_093), 71_093);
        assert_eq!(effective_probe_cap(50_000, 71_093), 50_000);
        // Before first plan() or right after configure(), admission is 0 so probe_cap applies.
        assert_eq!(effective_probe_cap(73_511, 0), 73_511);

        let normal = (50.0e6 / 8.0 / 120.0) as usize;
        let admission_b = wire_frame_bytes(normal, 35, 1200, MIN_PARITY);
        let probe_cap = probe_max_queue(normal, 35, 1200, MIN_PARITY, 78.412e6, 50.0e6);
        assert!(probe_cap > admission_b, "expected probe_cap ({probe_cap}) > admission B ({admission_b})");
        assert_eq!(effective_probe_cap(probe_cap, admission_b), admission_b);
    }

    #[test]
    fn probe_wakeup_packets_preserves_rate_across_jitter_and_caps_burst() {
        let len = 1200usize;
        let step = PROBE_STEP;
        let slots = (PROBE_TIME.as_nanos() / step.as_nanos()) as u64;

        // 3 Mbps -> 62 packets over 200 ms (fractional packet rate preserved).
        let (mut total_3m, mut acc) = (0usize, 0usize);
        for s in 0..slots {
            let (pkts, _) = probe_wakeup_packets(3.0e6, len, step * s as u32, step, acc, 20_000);
            total_3m += pkts;
            acc += pkts * len;
        }
        assert_eq!(total_3m, 62);

        // 0.8 Mbps -> 16 packets over 200 ms (not truncated to 0).
        let (mut total_800k, mut acc) = (0usize, 0usize);
        for s in 0..slots {
            let (pkts, _) = probe_wakeup_packets(0.8e6, len, step * s as u32, step, acc, 8_192);
            assert!(pkts <= 1);
            total_800k += pkts;
            acc += pkts * len;
        }
        assert_eq!(total_800k, 16);

        // High-rate 80 Mbps on 1 ms step with 2 ms OS timer jitter still delivers full rate.
        let step_1ms = Duration::from_millis(1);
        let cap = 71_093usize;
        let (mut total_80m, mut acc) = (0usize, 0usize);
        for ms in (0..200u32).step_by(2) {
            let (pkts, _) = probe_wakeup_packets(80.0e6, len, Duration::from_millis(ms as u64), step_1ms, acc, cap);
            assert!(pkts * len <= cap / 2);
            total_80m += pkts;
            acc += pkts * len;
        }
        let expected_80m = (80.0e6 / 8.0 * 0.199) as usize / len;
        assert_eq!(total_80m, expected_80m);

        // Large wakeup stall caps a single wakeup burst to cap / 2.
        let (pkts, _) = probe_wakeup_packets(80.0e6, len, Duration::from_millis(20), step_1ms, 0, cap);
        assert_eq!(pkts, (cap / 2) / len);
    }

    #[test]
    fn probe_step_switches_to_1ms_only_when_5ms_burst_exceeds_half_cap() {
        // 10 Mbps * 5 ms = 6_250 B <= 10_000 B (C/2) -> stays 5 ms.
        assert_eq!(probe_step(10.0e6, 20_000), PROBE_STEP);
        // Exact boundary: 16 Mbps * 5 ms = 10_000 B == C/2 -> stays 5 ms.
        assert_eq!(probe_step(16.0e6, 20_000), PROBE_STEP);
        // Above C/2: 20 Mbps * 5 ms = 12_500 B > 10_000 B -> switches to 1 ms.
        assert_eq!(probe_step(20.0e6, 20_000), Duration::from_millis(1));
        // High-rate probe: 80 Mbps * 5 ms = 50_000 B > 35_546.5 B (71_093 / 2) -> 1 ms.
        assert_eq!(probe_step(80.0e6, 71_093), Duration::from_millis(1));
    }

    #[tokio::test]
    async fn key_frame_queued_ignores_immediately_accounted_probe_padding() {
        use iroh::{Endpoint, RelayMode, endpoint::presets::Minimal};

        let alpn = crate::proto::ALPN;
        let bind = || Endpoint::builder(Minimal).clear_ip_transports()
            .bind_addr("127.0.0.1:0").unwrap().alpns(vec![alpn.to_vec()])
            .transport_config(net::transport_config()).relay_mode(RelayMode::Disabled).bind();
        let (sender, receiver) = tokio::try_join!(bind(), bind()).unwrap();
        let addr = net::dial_addr(receiver.id(), &receiver.bound_sockets(), &[]);
        let (conn, peer) = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(sender.connect(addr, alpn), async { receiver.accept().await.unwrap().await.unwrap() })
        }).await.unwrap();
        let tx = VideoTx::start(conn.unwrap(), cc::Floor::new(), 60, 20e6, Arc::default(), Arc::default());

        // Queue a 6000 B keyframe directly in the transport send buffer.
        let pkt = Bytes::from_static(&[0; 1000]);
        for _ in 0..6 {
            tx.conn.send_datagram(pkt.clone()).unwrap();
        }
        tx.wire_sent.store(6000, Ordering::Relaxed);
        tx.key_end.store(6000, Ordering::Relaxed);
        assert!(tx.key_frame_queued(), "keyframe still queued must report true");

        // Drain the keyframe datagrams.
        tokio::time::timeout(Duration::from_secs(5), async {
            for _ in 0..6 { peer.read_datagram().await.unwrap(); }
        }).await.unwrap();
        assert!(!tx.key_frame_queued(), "drained keyframe must report false");

        // Active probe queues 4000 B of padding and immediately accounts padding_sent per datagram.
        for _ in 0..4 {
            tx.conn.send_datagram(pkt.clone()).unwrap();
            tx.padding_sent.fetch_add(1000, Ordering::Relaxed);
        }
        assert_eq!(tx.queued_bytes(), 4000);
        assert!(
            !tx.key_frame_queued(),
            "queued probe padding must not falsely report keyframe still queued"
        );

        // A new keyframe submitted while probe padding is queued reports true until it drains.
        for _ in 0..6 {
            tx.conn.send_datagram(pkt.clone()).unwrap();
        }
        let wire_total = tx.wire_sent.fetch_add(6000, Ordering::Relaxed) + 6000;
        tx.key_end.store(wire_total + tx.padding_sent.load(Ordering::Relaxed), Ordering::Relaxed);
        assert!(tx.key_frame_queued(), "new keyframe queued behind padding must report true");

        tokio::join!(sender.close(), receiver.close());
    }
}
