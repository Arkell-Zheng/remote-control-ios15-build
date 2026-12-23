//! Desktop video queue and diagnostics. Transport, repair and ordering live in rc-viewer.

use std::{
    sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}},
    time::{Duration, Instant},
};

use iroh::endpoint::Connection;
pub use rc_proto::reorder::Delivered;
pub use rc_viewer::video_rx::FramePush;
use rc_viewer::video_rx::{self, Sample};
use tokio::sync::mpsc;

use crate::proto::Msg;

#[derive(Default)]
pub struct RxCounters {
    pub frames: u64,
    pub bytes: u64,
    /// Video shard bytes entering assembly (excludes audio/probe/keepalives).
    pub rx_shard_bytes: u64,
    /// Non-empty reordered pictures handed to the decode queue.
    pub ready_frames: u64,
    pub recovered: u64,
    pub key_requests: u64,
    pub lost: u64,
    /// Frames that never had enough shards (from the FEC assembler).
    pub failed: u64,
    /// Datagrams dropped by `--sim-loss`.
    pub sim_dropped: u64,
    /// Frames asked for again, and of those completed in time.
    pub resend_asked: u64,
    pub resend_saved: u64,
    /// Parity shards per 100 data shards of the largest frame.
    pub fec_pct: u32,
    largest: u16,
}

const FRAME_QUEUE_CAP: usize = 8;
const FRAME_QUEUE_BYTE_CAP: usize = 8 * 1024 * 1024;

/// Wakeable queue between `video_rx::run` and `view::render_loop`: lets window
/// resize / quit events wake the renderer immediately instead of waiting on a
/// 30 ms `mpsc::recv_timeout`.
#[derive(Default)]
pub struct FrameQueue {
    inner: Mutex<FrameQueueState>,
    cv: std::sync::Condvar,
}

#[derive(Default)]
struct FrameQueueState {
    generation: u64,
    first_idr: Option<Instant>,
    frames: Vec<Delivered>,
    dropped_pframes: u64,
    queued_bytes: usize,
    woken: bool,
    closed: bool,
}

impl FrameQueue {
    /// Start a reader generation before spawning it. An aborted older reader may still be in push.
    pub fn reset_generation(&self) -> u64 {
        let mut s = self.inner.lock().unwrap();
        s.generation = s.generation.checked_add(1).expect("reader generation exhausted");
        s.first_idr = None;
        s.frames.clear();
        s.dropped_pframes = 0;
        s.queued_bytes = 0;
        s.generation
    }

    /// Returns and clears the count of P-frames dropped due to queue overflow.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn take_dropped_pframes(&self) -> u64 {
        std::mem::take(&mut self.inner.lock().unwrap().dropped_pframes)
    }

    /// Original completion time, even if another keyframe superseded the first before rendering.
    pub fn first_idr_at(&self) -> Option<Instant> {
        self.inner.lock().unwrap().first_idr
    }

    pub fn push(&self, f: Delivered) -> bool {
        matches!(self.push_inner(None, f), FramePush::Queued)
    }

    fn push_inner(&self, generation: Option<u64>, f: Delivered) -> FramePush {
        let mut s = self.inner.lock().unwrap();
        if s.closed || generation.is_some_and(|g| g != s.generation) {
            return FramePush::Closed;
        }
        if f.header.key {
            if !f.data.is_empty() { s.first_idr.get_or_insert(f.complete_at); }
            // Always accept the recovery key, even if it alone exceeds the byte budget.
            s.frames.clear();
            s.queued_bytes = 0;
        } else if s.frames.len() >= FRAME_QUEUE_CAP || s.queued_bytes + f.data.len() > FRAME_QUEUE_BYTE_CAP {
            s.dropped_pframes += 1;
            return FramePush::DroppedPFrame;
        }
        s.queued_bytes += f.data.len();
        s.frames.push(f);
        self.cv.notify_one();
        FramePush::Queued
    }

    pub fn wake(&self) {
        let mut s = self.inner.lock().unwrap();
        s.woken = true;
        self.cv.notify_one();
    }

    pub fn close(&self) {
        let mut s = self.inner.lock().unwrap();
        s.closed = true;
        self.cv.notify_all();
    }

    /// Blocks until at least one frame arrives, `wake()` is called, the queue
    /// closes, or `timeout` elapses. Clears `out` and swaps in queued frames so
    /// `Vec` capacity is reused across drains. Returns `false` once closed and empty.
    /// A drain contains at most one keyframe, at the front: `push` drops its predecessors.
    pub fn take_wait_into(&self, timeout: Duration, out: &mut Vec<Delivered>) -> bool {
        out.clear();
        let mut s = self.inner.lock().unwrap();
        if s.frames.is_empty() && !s.woken && !s.closed && !timeout.is_zero() {
            let (guard, _) = self.cv.wait_timeout(s, timeout).unwrap();
            s = guard;
        }
        s.woken = false;
        if s.frames.is_empty() && s.closed {
            return false;
        }
        std::mem::swap(&mut s.frames, out);
        s.queued_bytes = 0;
        true
    }

    /// Blocks until at least one frame arrives, `wake()` is called, the queue
    /// closes, or `timeout` elapses. Returns `None` once closed and empty.
    /// A drain contains at most one keyframe, at the front: `push` drops its predecessors.
    pub fn take_wait(&self, timeout: Duration) -> Option<Vec<Delivered>> {
        let mut out = Vec::new();
        self.take_wait_into(timeout, &mut out).then_some(out)
    }
}

/// Runs until the connection closes. Decodable frames go to `frames`; key
/// frame requests go to the control stream writer through `ctrl`.
/// `sim` drops some received video datagrams (for tests).
pub fn run(
    conn: Connection,
    frames: Arc<FrameQueue>,
    first_video: Arc<AtomicBool>,
    ctrl: mpsc::UnboundedSender<Msg>,
    rx_events: Option<mpsc::UnboundedReceiver<video_rx::RxEvent>>,
    counters: Arc<Mutex<RxCounters>>,
    sim: Option<crate::lossim::LossSim>,
    audio: Option<mpsc::Sender<bytes::Bytes>>,
) -> impl Future<Output = ()> {
    let generation = frames.reset_generation();
    run_reader(conn, frames, generation, first_video, ctrl, rx_events, counters, sim, audio)
}

#[allow(clippy::too_many_arguments)]
async fn run_reader(
    conn: Connection,
    frames: Arc<FrameQueue>,
    generation: u64,
    first_video: Arc<AtomicBool>,
    ctrl: mpsc::UnboundedSender<Msg>,
    rx_events: Option<mpsc::UnboundedReceiver<video_rx::RxEvent>>,
    counters: Arc<Mutex<RxCounters>>,
    mut sim: Option<crate::lossim::LossSim>,
    audio: Option<mpsc::Sender<bytes::Bytes>>,
) {
    let mut last_first: Option<u32> = None;
    let mut first = Some(first_video);
    video_rx::run(
        conn,
        ctrl,
        rx_events,
        |f| {
            let non_empty = !f.data.is_empty();
            let result = frames.push_inner(Some(generation), f);
            if matches!(result, FramePush::Queued) {
                if non_empty {
                    counters.lock().unwrap().ready_frames += 1;
                }
                if let Some(flag) = first.take() {
                    flag.store(true, Ordering::Relaxed);
                }
            }
            result
        },
        |d| {
            if let Some(a) = &audio {
                crate::uni_demux::offer_audio(a, d);
            }
        },
        || {
            let drop = sim.as_mut().is_some_and(|s| s.drop_next());
            if drop {
                counters.lock().unwrap().sim_dropped += 1;
            }
            drop
        },
        |sample| match sample {
            Sample::Shard(h, len) => {
                {
                    let mut k = counters.lock().unwrap();
                    k.rx_shard_bytes += len as u64;
                    if (h.index == 0 || h.index == h.data) && h.data >= k.largest {
                        k.largest = h.data;
                        k.fec_pct = h.parity as u32 * 100 / h.data.max(1) as u32;
                    }
                }
                if crate::trace::on() && last_first.is_none_or(|f| h.frame > f) {
                    last_first = Some(h.frame);
                    crate::trace::mark(h.frame, "first_shard", None);
                }
            }
            Sample::Complete(frame) => crate::trace::mark(frame, "complete", None),
            Sample::Picture { frame, host_us, bytes, recovered } => {
                if crate::trace::on() {
                    crate::trace::value(frame, "host_us", host_us as i64);
                    crate::trace::value(frame, "bytes", bytes as i64);
                }
                let mut k = counters.lock().unwrap();
                k.frames += 1;
                k.bytes += bytes as u64;
                k.recovered += recovered as u64;
            }
            Sample::Recovered(after, still) => crate::log!(
                "video: key frame {} ms after the loss was noticed, picture still for {} ms",
                after.as_millis(),
                still.map_or(0, |s| s.as_millis())
            ),
            Sample::Loss { missing: Some(f), asked: true } => crate::log!("video: frame {f} lost, asking for a key frame"),
            Sample::Loss { missing: Some(f), asked: false } => crate::log!("video: frame {f} lost, key frame asked for shortly before"),
            Sample::Loss { missing: None, .. } => crate::log!("video: asking for a key frame again"),
            Sample::Report {
                key_requests,
                lost,
                resend_asked,
                resend_saved,
                failed,
            } => {
                let mut k = counters.lock().unwrap();
                k.key_requests += key_requests;
                k.lost += lost;
                k.resend_asked += resend_asked;
                k.resend_saved += resend_saved;
                k.failed += failed as u64;
            }
        },
    ).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::FrameHeader;

    fn mk_frame(frame: u32, key: bool) -> Delivered {
        Delivered {
            epoch: 0,
            header: FrameHeader {
                key,
                hevc: false,
                yuv444: false,
                width: 1920,
                height: 1080,
                host_us: 0,
            },
            data: bytes::Bytes::new(),
            complete_at: Instant::now(),
            frame,
        }
    }

    fn idr(frame: u32, complete_at: Instant) -> Delivered {
        Delivered { data: bytes::Bytes::from_static(b"IDR"), complete_at, ..mk_frame(frame, true) }
    }

    #[test]
    fn first_idr_is_recorded_at_ingress_before_superseding_keys_render() {
        let q = FrameQueue::default();
        let a = Instant::now();
        let b = a + Duration::from_millis(1);
        assert!(q.push(mk_frame(0, true)));
        assert_eq!(q.first_idr_at(), None);
        assert!(q.push(idr(1, a)));
        assert!(q.push(idr(2, b)));
        assert_eq!(q.first_idr_at(), Some(a));
        let frames = q.take_wait(Duration::ZERO).unwrap();
        assert_eq!(frames.len(), 1);
        assert_eq!((frames[0].frame, frames[0].complete_at), (2, b));
    }

    #[test]
    fn reconnect_discards_queued_frames_and_rejects_late_old_reader() {
        let q = FrameQueue::default();
        let t = Instant::now();
        let old = q.reset_generation();
        assert!(matches!(q.push_inner(Some(old), idr(1, t)), FramePush::Queued));
        let new = q.reset_generation();
        assert!(matches!(q.push_inner(Some(old), idr(2, t)), FramePush::Closed));
        assert_eq!(q.first_idr_at(), None);
        assert!(q.take_wait(Duration::ZERO).unwrap().is_empty());
        let later = t + Duration::from_secs(1);
        assert!(matches!(q.push_inner(Some(new), idr(3, later)), FramePush::Queued));
        assert!(matches!(q.push_inner(Some(old), idr(4, t)), FramePush::Closed));
        assert_eq!(q.first_idr_at(), Some(later));
        assert_eq!(q.take_wait(Duration::ZERO).unwrap()[0].frame, 3);
    }

    #[test]
    fn frame_limit_drops_only_the_incoming_delta() {
        let q = FrameQueue::default();
        for i in 0..FRAME_QUEUE_CAP as u32 {
            assert!(q.push(mk_frame(i, i == 0)));
        }
        let overflow = FRAME_QUEUE_CAP as u32;
        assert!(matches!(q.push_inner(None, mk_frame(overflow, false)), FramePush::DroppedPFrame));
        let frames = q.take_wait(Duration::ZERO).unwrap();
        assert!(frames.iter().map(|f| f.frame).eq(0..overflow));
    }

    #[test]
    fn byte_limit_accounts_for_the_batch_and_resets_after_drain_and_reconnect() {
        let q = FrameQueue::default();
        let data = bytes::Bytes::from(vec![0; FRAME_QUEUE_BYTE_CAP / 2]);
        let half = |i| Delivered { data: data.clone(), ..mk_frame(i, false) };
        assert!(q.push(half(1)));
        assert!(q.push(half(2)));
        let extra = Delivered { data: bytes::Bytes::from_static(b"x"), ..mk_frame(3, false) };
        assert!(matches!(q.push_inner(None, extra), FramePush::DroppedPFrame));
        assert!(q.take_wait(Duration::ZERO).unwrap().iter().map(|f| f.frame).eq([1, 2]));
        assert!(q.push(half(4)));
        q.reset_generation();
        assert!(q.push(half(5)));
        assert!(q.push(half(6)));
    }

    #[test]
    fn oversized_key_replaces_backlog_and_next_key_resets_byte_budget() {
        let q = FrameQueue::default();
        let data = bytes::Bytes::from(vec![0; FRAME_QUEUE_BYTE_CAP + 1]);
        let t = Instant::now();
        assert!(q.push(idr(1, t)));
        assert!(q.push(Delivered { data: data.clone(), ..idr(2, t + Duration::from_millis(1)) }));
        let delta = |i| Delivered { data: data.slice(..1), ..mk_frame(i, false) };
        assert!(matches!(q.push_inner(None, delta(3)), FramePush::DroppedPFrame));
        assert_eq!(q.first_idr_at(), Some(t));
        assert!(q.push(idr(4, t)));
        assert!(q.push(delta(5)));
        assert!(q.take_wait(Duration::ZERO).unwrap().iter().map(|f| f.frame).eq([4, 5]));
    }

    #[test]
    fn frame_queue_clears_superseded_frames_on_keyframe() {
        let q = FrameQueue::default();
        assert!(q.push(mk_frame(1, true)));
        assert!(q.push(mk_frame(2, false)));
        assert!(q.push(mk_frame(3, false)));
        // Keyframe supersedes all older queued frames.
        assert!(q.push(mk_frame(4, true)));
        // Subsequent delta frames stay behind the new keyframe.
        assert!(q.push(mk_frame(5, false)));

        let batch = q.take_wait(Duration::ZERO).expect("queue open");
        let ids: Vec<u32> = batch.iter().map(|f| f.frame).collect();
        assert_eq!(ids, vec![4, 5]);

        // Pushing P-frames without a keyframe preserves all of them in order.
        assert!(q.push(mk_frame(6, false)));
        assert!(q.push(mk_frame(7, false)));
        let batch = q.take_wait(Duration::ZERO).expect("queue open");
        let ids: Vec<u32> = batch.iter().map(|f| f.frame).collect();
        assert_eq!(ids, vec![6, 7]);
        assert!(q.take_wait(Duration::ZERO).expect("queue open").is_empty());

        // Back-to-back keys after a fresh drain retain only the latest.
        assert!(q.push(mk_frame(8, true)));
        assert!(q.push(mk_frame(9, true)));
        let batch = q.take_wait(Duration::ZERO).expect("queue open");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].frame, 9);
        assert!(batch[0].header.key);

        q.close();
        assert!(matches!(q.push_inner(None, mk_frame(10, true)), FramePush::Closed));
        assert!(q.take_wait(Duration::ZERO).is_none());
    }

    #[test]
    fn frame_queue_drops_pframes_at_cap_and_recovers_on_keyframe() {
        let q = FrameQueue::default();
        assert!(q.push(mk_frame(1, true)));
        for i in 2..=(FRAME_QUEUE_CAP as u32) {
            assert!(q.push(mk_frame(i, false)));
        }
        assert!(matches!(q.push_inner(None, mk_frame(99, false)), FramePush::DroppedPFrame));
        assert!(matches!(q.push_inner(None, mk_frame(100, false)), FramePush::DroppedPFrame));

        // A recovery keyframe clears the queued frames, but dropped_pframes stays
        // observable until the render loop consumes it.
        assert!(q.push(mk_frame(101, true)));
        assert_eq!(q.take_dropped_pframes(), 2);
        assert_eq!(q.take_dropped_pframes(), 0);

        let batch = q.take_wait(Duration::ZERO).expect("queue open");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].frame, 101);
        assert!(batch[0].header.key);

        // Generation reset clears any unconsumed dropped_pframes count.
        for i in 0..FRAME_QUEUE_CAP as u32 {
            assert!(q.push(mk_frame(200 + i, false)));
        }
        assert!(matches!(q.push_inner(None, mk_frame(300, false)), FramePush::DroppedPFrame));
        q.reset_generation();
        assert_eq!(q.take_dropped_pframes(), 0);
    }
}
