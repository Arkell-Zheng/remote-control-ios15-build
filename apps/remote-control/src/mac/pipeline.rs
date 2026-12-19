//! macOS host capture loop, on its own thread: ScreenCaptureKit scales the
//! display to the picture size and hands over NV12 (`sck`), VideoToolbox
//! encodes it (`encode`), the sender paces it (`VideoTx`). Same behaviour as
//! the Windows loop (`pipeline.rs`): at most `fps` frames a second, a newer
//! update replaces one waiting for its slot, the still picture is refined
//! for a while after a change, and the picture follows the viewer's choice
//! and the link's rate (`AutoSize`). The rate and size logic below is the
//! Windows loop's, unchanged.

#![allow(dead_code)]

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    encode::{EncOptions, Encoder},
    log,
    macsck::{Capture, Cause, Config, Target},
    macsys::{self, Rect},
    mf::Codec,
    proto::{FrameHeader, Msg, Quality, Streaming},
    video_tx::{Plan, SubmitOutcome, VideoTx},
};

#[derive(Clone, Copy)]
pub struct PipeConfig {
    /// Highest frame rate this host sends; the viewer chooses below it.
    pub max_fps: u32,
    /// Highest bitrate this host sends; `None`: what the viewer chose.
    pub max_bps: Option<u32>,
    /// 0 = encode at the display's size.
    pub max_width: u32,
    pub enc: EncOptions,
    /// Encode HEVC if this adapter has a hardware HEVC encoder (the viewer
    /// can decode it); H.264 otherwise or if it fails to start.
    pub hevc: bool,
    /// The viewer decodes and draws HEVC 4:4:4 (its 文字清晰 choice can be met).
    pub viewer444: bool,
}

pub struct PipeShared {
    pub output: Arc<crate::video_tx::OutputFence>,
    pub want_key: Arc<AtomicBool>,
    pub stop: AtomicBool,
    /// The captured display in desktop pixels, for mapping input.
    pub display: Mutex<Rect>,
    /// Which display to capture.
    pub monitors: crate::monitors::Selection,
    /// The desktop has no display (a laptop with its lid closed): nothing to capture.
    pub no_display: AtomicBool,
    /// What the viewer wants the picture to be, and whether that changed
    /// since the capture loop last started.
    pub quality: Mutex<Quality>,
    pub quality_changed: AtomicBool,
    /// Optional lightweight capture FPS cap from `Msg::Throttle` (`0` = full
    /// chosen fps, `>0` = throttle pacing without rebuilding the encoder).
    pub throttle_fps: AtomicU8,
    /// The viewer is in the background (`Msg::Throttle` with `THROTTLE_AWAY`):
    /// the picture pauses as for a public relay (`host::watch_path`).
    pub viewer_away: AtomicBool,
    /// Optional single-window exclusive capture HWND (`0` = stream full monitor).
    pub target_window: AtomicU64,
    pub target_window_changed: AtomicBool,
    /// Session start timestamp + last controller pointer-injection timestamp (ms since epoch),
    /// so `cursor::watch` can distinguish host-local mouse motion from controller-driven moves.
    pub session_epoch: Instant,
    pub last_inject_ms: AtomicU64,
    /// On-demand window-watcher mode (`proto::WIN_WATCH_*`), woken immediately on change/stop.
    pub win_watch_mode: AtomicU8,
    pub win_watch_wake: (Mutex<u64>, std::sync::Condvar),
    pub(crate) pause_wake: (Mutex<Recovery>, std::sync::Condvar),
}

impl Default for PipeShared {
    fn default() -> Self {
        Self {
            output: Default::default(),
            want_key: Arc::new(AtomicBool::new(false)),
            stop: AtomicBool::new(false),
            display: Mutex::new(Rect::default()),
            monitors: crate::monitors::Selection::default(),
            no_display: AtomicBool::new(false),
            quality: Mutex::new(Quality::default()),
            quality_changed: AtomicBool::new(false),
            throttle_fps: AtomicU8::new(0),
            viewer_away: AtomicBool::new(false),
            target_window: AtomicU64::new(0),
            target_window_changed: AtomicBool::new(false),
            session_epoch: Instant::now(),
            last_inject_ms: AtomicU64::new(0),
            win_watch_mode: AtomicU8::new(crate::proto::WIN_WATCH_FULL),
            win_watch_wake: (Mutex::new(0), std::sync::Condvar::new()),
            pause_wake: Default::default(),
        }
    }
}

impl PipeShared {
    /// Only a known, unchanged desktop can resume after a failed cover start.
    /// Reopening a missing window or monitor would otherwise pick a different source.
    pub(crate) fn uncovered_output(&self) -> Option<crate::proto::MonitorDesc> {
        if self.target_window.load(Ordering::Acquire) != 0 || self.no_display.load(Ordering::Relaxed)
            || self.monitors.requires_exact_output() || crate::monitors::switch_pending(&self.monitors)
            || crate::privacy::cover_pid() != 0
        {
            return None;
        }
        let Msg::Monitors { list, current } = crate::monitors::message(&self.monitors) else { return None };
        let screen = list.get(current as usize)?;
        (list == crate::monitors::observe_now(&self.monitors)).then(|| screen.clone())
    }

    pub fn mark_pointer_inject(&self) {
        let ms = self.session_epoch.elapsed().as_millis() as u64;
        self.last_inject_ms.store(ms.max(1), Ordering::Relaxed);
    }

    pub fn set_win_watch_mode(&self, mode: u8) {
        self.win_watch_mode.store(mode, Ordering::Relaxed);
        self.wake_win_watch();
    }

    pub fn wake_win_watch(&self) {
        let (lock, cv) = &self.win_watch_wake;
        let mut seq = lock.lock().unwrap();
        *seq = seq.wrapping_add(1);
        cv.notify_all();
    }

    fn recovery(&self) -> std::sync::MutexGuard<'_, Recovery> {
        self.pause_wake.0.lock().unwrap()
    }

    /// The CG probe can block. Recheck the preference and session after it,
    /// then account and submit under the same pause lock as outer retries.
    fn wake_if_asleep(&self, tx: &VideoTx, generation: u64) -> Result<()> {
        if !crate::power::wake_on_connect() { return Ok(()); }
        let asleep = !crate::monitors::has_active_display()?;
        let mut recovery = self.recovery();
        if !self.stop.load(Ordering::Acquire) && !self.viewer_away.load(Ordering::Acquire)
            && !tx.is_paused() && self.output.permits(generation)
            && recovery.first_frame_wake(Instant::now(), crate::power::wake_on_connect(), asleep)
        {
            crate::power::wake_display_for(Duration::from_secs(10));
        }
        Ok(())
    }

    // Freeze at the actual pause edge, even during SCK calls or retry sleeps.
    pub(crate) fn set_paused(&self, tx: &VideoTx, paused: bool) {
        let mut recovery = self.recovery();
        let now = Instant::now();
        if paused { recovery.pause(now); } else { recovery.resume(now); }
        tx.paused.store(paused, Ordering::Release);
    }

    pub(crate) fn limit(&self, wait: Duration) -> Duration {
        self.recovery().limit(wait)
    }

    pub fn notify_wake(&self) {
        let _guard = self.recovery();
        self.pause_wake.1.notify_all();
    }

    fn wait_paused(&self, tx: &VideoTx, generation: u64, cap: Option<&Capture>,
        awake: &mut Option<crate::power::DisplayAwakeGuard>) -> Result<bool> {
        let paused = tx.is_paused();
        sync_display_awake(awake, !paused, crate::power::DisplayAwakeGuard::enter);
        if !paused { return Ok(false); }
        if let Some(cap) = cap { cap.check_running()?; }
        crate::macsck::ensure_permission()?;
        let _ = self.pause_wake.1.wait_timeout_while(self.recovery(), Duration::from_millis(180), |_| {
            tx.is_paused() && !self.stop.load(Ordering::Relaxed) && self.output.permits(generation)
                && !cap.is_some_and(Capture::stopped)
        });
        Ok(true)
    }

    pub fn ms_since_pointer_inject(&self) -> u64 {
        let last = self.last_inject_ms.load(Ordering::Relaxed);
        if last == 0 {
            u64::MAX
        } else {
            (self.session_epoch.elapsed().as_millis() as u64).saturating_sub(last)
        }
    }
}


/// After a screen change, the same picture is encoded again for at most this
/// long (see the module notes)...
const REFINE: Duration = Duration::from_secs(4);
/// ...waiting this long after the last real screen update before starting to
/// re-encode the still picture, so refining never races a live 60 Hz drag or
/// scroll and steals its encode slot.
const REFINE_IDLE: Duration = Duration::from_millis(80);
/// ...or until ~330 ms of consecutive frames came out nearly empty
/// (`refine_done`), at most 15 frames at high frame rates. The NVIDIA encoder
/// above paused for up to 10 nearly empty frames before it went on refining.
fn refine_tiny_run(fps: u32) -> u32 {
    (fps / 3).clamp(10, 15)
}

/// How long to wait in `cap.grab` given whether a frame is already pending and
/// when the still-frame refiner should next run.
fn capture_wait(has_pending: bool, refine_armed: bool, since_new: Duration, next_slot: Duration) -> Duration {
    if has_pending {
        return next_slot;
    }
    if refine_armed {
        if since_new >= REFINE_IDLE {
            return next_slot.max(Duration::from_millis(1));
        }
        return REFINE_IDLE
            .saturating_sub(since_new)
            .clamp(Duration::from_millis(1), Duration::from_millis(50));
    }
    Duration::from_millis(50)
}

/// A frame this small adds nothing: a tenth of its budget, at least 250 bytes.
fn refine_done(bytes: usize, budget: usize) -> bool {
    bytes < (budget / 10).max(250)
}

/// A refine frame of at least a quarter of its budget and within 10% of the
/// one before. Intel QSV HEVC does this on a still picture even under VBR
/// (~29 KB, half its budget, every frame, PSNR flat, ROG 2026-12-01): it pads
/// to the rate instead of adding detail. Checked on QSV only, as the Media
/// Foundation encoders (CBR) also give even frames while they still sharpen.
fn refine_flat(bytes: usize, prev: usize, budget: usize) -> bool {
    prev > 0 && bytes >= budget / 4 && bytes.abs_diff(prev) * 10 <= prev
}

/// That many such frames in a row end the refining.
const REFINE_FLAT_RUN: u32 = 8;

/// How long one frame may take in the encoder.
const ENCODE_TIMEOUT: Duration = Duration::from_millis(250);

/// Even dimensions (NV12 needs them), scaled down to `max_width` if set.
pub fn encode_size(w: u32, h: u32, max_width: u32) -> (u32, u32) {
    picture_size(w, h, &Quality::default(), max_width)
}

/// The size to encode a `w` x `h` display at: the largest within every limit
/// `q` sets and `max_width`, never larger than the display, even dimensions.
pub fn picture_size(w: u32, h: u32, q: &Quality, max_width: u32) -> (u32, u32) {
    let (wf, hf) = (w.max(1) as f64, h.max(1) as f64);
    let mut scale: f64 = 1.0;
    if q.fit_w > 0 && q.fit_h > 0 {
        scale = scale.min(q.fit_w as f64 / wf).min(q.fit_h as f64 / hf);
    }
    if q.short > 0 {
        scale = scale.min(q.short as f64 / wf.min(hf));
    }
    if max_width > 0 {
        scale = scale.min(max_width as f64 / wf);
    }
    let size = |v: f64| ((v * scale).round() as u32).max(2) & !1;
    (size(wf), size(hf))
}

/// The highest bitrate for 自动, as Moonlight's default: 20 Mbps for 1080p at
/// 60 frames, in proportion to the pixels, with the frame rate's share
/// growing more slowly above 60.
pub fn auto_bps(w: u32, h: u32, fps: u32) -> u32 {
    let pixels = w as f64 * h as f64 / (1920.0 * 1080.0);
    let fps = fps.max(1) as f64;
    let per_fps = if fps <= 60.0 { fps / 30.0 } else { (fps / 60.0).sqrt() * 2.0 };
    (10e6 * pixels * per_fps).clamp(2e6, 150e6) as u32
}

/// The frame rate to stream: what the viewer asked for, at most what this
/// host allows and what the display shows.
fn stream_fps(q: &Quality, cfg: &PipeConfig, refresh_hz: u32) -> u32 {
    let wanted = if q.fps == 0 { 60 } else { q.fps as u32 };
    wanted.min(cfg.max_fps).min(refresh_hz).max(1)
}

/// The highest bitrate to stream at for a `w` x `h` picture at `fps`.
fn stream_bps(q: &Quality, cfg: &PipeConfig, w: u32, h: u32, fps: u32) -> u32 {
    let chosen = if q.kbps == 0 { auto_bps(w, h, fps) } else { q.kbps.saturating_mul(1000) };
    chosen.min(cfg.max_bps.unwrap_or(u32::MAX)).max(1_000_000)
}

/// A picture needs this share of `auto_bps` to look sharp enough: about 10
/// Mbps for 1440p at 60 frames, 5.6 for 1080p, 2.5 for 720p.
const NEED_SHARE: f64 = 0.28;
/// The rate below a picture's need this long makes the picture smaller...
const SHRINK_AFTER: Duration = Duration::from_secs(3);
/// ...and this much over the larger picture's need, this long, makes it
/// larger again, but not sooner than `GROW_GAP` after the last change: each
/// change starts a new encoder and a key frame.
const GROW_MARGIN: f64 = 1.3;
const GROW_AFTER: Duration = Duration::from_secs(5);
const GROW_GAP: Duration = Duration::from_secs(8);
/// Total brief dip duration tolerated before an upscale countdown resets.
const GROW_GRACE: Duration = Duration::from_millis(500);

/// Lowest frame rate a slow link drops to when frame rate is 自动.
const AUTO_FPS_FLOOR: u32 = 30;

#[derive(Clone, Copy)]
struct PendingStep {
    level: usize,
    since: Instant,
    grace_used: Duration,
    dip_since: Option<Instant>,
}

/// A slow link streams a smaller or slower picture than the one chosen, only
/// changing the items the viewer left on 自动. At 3-5 Mbps (a phone hotspot's
/// upload, 2026-11-24) a 1440p picture turns to blocks as soon as it moves and
/// its frames overshoot their budget; 1080p or 720p at the same rate is
/// sharper, and if even 720p is starved, 30 fps gives each frame twice the bits.
#[derive(Default)]
struct AutoSize {
    /// The picture the steps start from; a new choice starts at it.
    chosen: Option<(Quality, (u32, u32), u32)>,
    /// 0 = the chosen picture, then smaller resolutions (if 自动), then 30 fps (if 自动).
    level: usize,
    /// The step the rate points to, and since when.
    pending: Option<PendingStep>,
    changed: Option<Instant>,
}

impl AutoSize {
    /// The pictures to stream at, best first, for `q`, `full` size and `full_fps`.
    fn steps(q: Quality, full: (u32, u32), full_fps: u32) -> Vec<((u32, u32), u32)> {
        let mut sizes = vec![full];
        if q.fit_w > 0 && q.fit_h > 0 {
            for short in [1080, 720] {
                let p = picture_size(full.0, full.1, &Quality { short, ..Quality::default() }, 0);
                let last = sizes[sizes.len() - 1];
                if (p.0 as u64 * p.1 as u64) * 10 < (last.0 as u64 * last.1 as u64) * 8 {
                    sizes.push(p);
                }
            }
        }
        let smallest = sizes[sizes.len() - 1];
        let mut steps: Vec<((u32, u32), u32)> = sizes.into_iter().map(|s| (s, full_fps)).collect();
        if q.auto_fps && full_fps > AUTO_FPS_FLOOR {
            steps.push((smallest, AUTO_FPS_FLOOR));
        }
        steps
    }

    /// The size and frame rate to stream now, for the viewer's `q` and full choice.
    fn pick(&mut self, q: Quality, full: (u32, u32), full_fps: u32) -> ((u32, u32), u32) {
        if self.chosen != Some((q, full, full_fps)) {
            *self = AutoSize { chosen: Some((q, full, full_fps)), ..AutoSize::default() };
        }
        let steps = Self::steps(q, full, full_fps);
        self.level = self.level.min(steps.len() - 1);
        steps[self.level]
    }

    /// Whether the rate now asks for another picture (then `pick` gives it).
    /// Only a link that holds the rate under `max_bps` counts: a highest
    /// bitrate the viewer chose keeps its picture.
    fn step(&mut self, rate: f64, max_bps: f64, now: Instant) -> bool {
        let Some((q, full, full_fps)) = self.chosen else { return false };
        let steps = Self::steps(q, full, full_fps);
        let need = |i: usize| auto_bps(steps[i].0.0, steps[i].0.1, steps[i].1) as f64 * NEED_SHARE;
        let free = rate >= 0.9 * max_bps;
        let want = if self.level + 1 < steps.len() && rate < need(self.level) && !free {
            Some((self.level + 1, SHRINK_AFTER))
        } else if self.level > 0 {
            (0..self.level)
                .find(|&i| free || rate >= GROW_MARGIN * need(i))
                .map(|target| (target, GROW_AFTER))
        } else {
            None
        };
        let Some((level, after)) = want else {
            if let Some(p) = self.pending.as_mut()
                && p.level < self.level
            {
                let d = *p.dip_since.get_or_insert(now);
                if p.grace_used + now.saturating_duration_since(d) > GROW_GRACE {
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
                    if p.grace_used > GROW_GRACE {
                        p.since = now;
                        p.grace_used = Duration::ZERO;
                    } else {
                        p.since += dip;
                    }
                }
                p.since
            }
            // Brief dip from a higher upscale target (e.g. 1080p60) to a lower
            // upscale target (e.g. 720p60): absorb within the same GROW_GRACE
            // budget instead of immediately wiping out the higher countdown.
            Some(p) if p.level < self.level && level < self.level && level > p.level => {
                let d = *p.dip_since.get_or_insert(now);
                if p.grace_used + now.saturating_duration_since(d) <= GROW_GRACE {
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
        let soon = level < self.level && self.changed.is_some_and(|t| now.saturating_duration_since(t) < GROW_GAP);
        if now.saturating_duration_since(since) < after || soon {
            return false;
        }
        log!(
            "rate {:.1} Mbps: streaming {}x{}@{} instead of {}x{}@{}",
            rate / 1e6,
            steps[level].0.0,
            steps[level].0.1,
            steps[level].1,
            steps[self.level].0.0,
            steps[self.level].0.1,
            steps[self.level].1,
        );
        self.level = level;
        self.pending = None;
        self.changed = Some(now);
        true
    }
}


/// Computes the active capture pacing FPS given the encoder's configured `fps`
/// and optional lightweight `throttle_fps` (`0` = unthrottled).
pub(crate) fn effective_pace_fps(fps: u32, throttle_fps: u8) -> u32 {
    if throttle_fps > 0 {
        fps.min(throttle_fps as u32).max(1)
    } else {
        fps.max(1)
    }
}

/// Minimum spacing between encoded frames. When streaming at the display's
/// full refresh rate, capture already paces to VSync, so a looser guard avoids
/// slipping a frame whenever the previous encode finishes slightly late. When
/// down-sampling (e.g. 60 fps on a 120 Hz display), keep a tight guard so
/// intermediate VSync frames are cleanly skipped.
fn frame_min_gap(fps: u32, refresh_hz: u32) -> Duration {
    let frac = if fps >= refresh_hz { 0.5 } else { 0.85 };
    Duration::from_secs_f64(frac / fps.max(1) as f64)
}

/// When the next frame may start encoding. Below the display's refresh rate
/// the slots are a frame interval apart: the guard alone let 128 frames a
/// second through when 120 were asked of a 180 Hz display (measured
/// 2026-11-20), more than the viewer's 120 Hz screen shows. A late frame
/// moves the slots on, by no more than the guard.
struct Pace {
    interval: Duration,
    guard: Duration,
    slots: bool,
}

impl Pace {
    fn new(fps: u32, refresh_hz: u32) -> Pace {
        Pace {
            interval: Duration::from_secs_f64(1.0 / fps.max(1) as f64),
            guard: frame_min_gap(fps, refresh_hz),
            slots: fps < refresh_hz,
        }
    }

    /// A frame starts now; `due` was its slot.
    fn next(&self, due: Option<Instant>, now: Instant) -> Instant {
        match due {
            Some(d) if self.slots => (d + self.interval).max(now + self.guard),
            _ => now + self.guard,
        }
    }

    /// Next slot for still-frame refining: there is no display VSync pacing
    /// idle refines, so always space by a full frame interval (never the loose
    /// `0.5 / fps` VSync guard, which ran 60 Hz still refines at ~102–120 fps).
    fn next_refine(&self, now: Instant) -> Instant {
        now + self.interval
    }
}

/// Whether to use this HEVC encoder when both ends can. Intel's Media
/// Foundation HEVC MFT (Arc, driver 31.0.101.5382) dies within half a second

fn log_refined(r: &(u32, usize, Instant), why: &str) {
    if r.0 > 0 {
        log!("refined the still picture with {} frames, {} KB in {:.1} s ({why})", r.0, r.1 / 1000, r.2.elapsed().as_secs_f64());
    }
}

/// Whether to hand the encoder a new bitrate now. Most encoders follow every
/// change, even for a single frame. One that starts a key frame on each change
/// (`Encoder::rekeys_on_rate_change`) only gets large, lasting changes: down
/// by a fifth at most once a second, up by a quarter at most every 3 s.
fn should_change(current: u32, wanted: u32, since_last: Duration, expensive: bool) -> bool {
    let ratio = wanted as f64 / current.max(1) as f64;
    if !expensive {
        return (ratio - 1.0).abs() > 0.03;
    }
    (ratio < 0.8 && since_last >= Duration::from_secs(1)) || (ratio > 1.25 && since_last >= Duration::from_secs(3))
}


/// Keeps the Mac and its display awake and the process out of App Nap while
/// someone is connected.
pub(crate) struct StreamingBoost {
    _activity: Option<objc2::rc::Retained<objc2::runtime::NSObject>>,
}

impl StreamingBoost {
    pub(crate) fn enter() -> Self {
        use objc2_foundation::{NSActivityOptions, NSProcessInfo, NSString};
        let opts = NSActivityOptions::UserInitiated | NSActivityOptions::LatencyCritical | NSActivityOptions::IdleDisplaySleepDisabled;
        let reason = NSString::from_str("remote control session");
        let token = NSProcessInfo::processInfo().beginActivityWithOptions_reason(opts, &reason);
        let token: objc2::rc::Retained<objc2::runtime::NSObject> = unsafe { objc2::rc::Retained::cast_unchecked(token) };
        StreamingBoost { _activity: Some(token) }
    }
}

impl Drop for StreamingBoost {
    fn drop(&mut self) {
        if let Some(t) = self._activity.take() {
            unsafe {
                let t: objc2::rc::Retained<objc2::runtime::ProtocolObject<dyn objc2_foundation::NSObjectProtocol>> =
                    objc2::rc::Retained::cast_unchecked(t);
                objc2_foundation::NSProcessInfo::processInfo().endActivity(&t);
            }
        }
    }
}

/// A Windows private display that could not be captured; never on the Mac.
#[derive(Debug)]
pub(crate) struct ExactCaptureUnavailable {
    pub interrupted: bool,
}
impl std::fmt::Display for ExactCaptureUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("private output capture could not start")
    }
}

#[derive(Debug)]
pub(crate) struct CaptureFailed(pub &'static str);
impl std::fmt::Display for CaptureFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(self.0) }
}
impl std::error::Error for CaptureFailed {}

const CAPTURE_BUDGET: Duration = Duration::from_secs(8);
const WAKE_BUDGET: Duration = Duration::from_secs(15);
const WAKE_RETRY: Duration = Duration::from_secs(3);
const WAKE_HINT_GRACE: Duration = Duration::from_millis(3500);
const MANUAL_WAKE_GRACE: Duration = Duration::from_secs(2);

/// One budget for all attempts to obtain the next usable output. A static
/// picture has no deadline once its first encoded frame entered the queue.
#[derive(Default)]
pub(crate) struct Recovery {
    generation: u64,
    deadline: Option<Instant>,
    next_wake: Option<Instant>,
    paused_at: Option<Instant>,
    streamed: bool,
    first_wake: Option<Instant>,
    retried_wake: bool,
    pending_since: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RetryReason { Empty, Pending, Sleeping, Unconfirmed }

impl RetryReason {
    fn from_error(e: &anyhow::Error, asleep: impl FnOnce() -> bool) -> Option<Self> {
        use crate::monitors::{DisplayPending, DisplayQueryFailed, NoDisplay};
        if e.is::<NoDisplay>() { Some(Self::Empty) }
        else if e.is::<DisplayPending>() { Some(Self::Pending) }
        else if e.is::<DisplayQueryFailed>() { Some(Self::Unconfirmed) }
        else if crate::macsck::cause(e) == Cause::Topology {
            Some(if asleep() { Self::Sleeping } else { Self::Unconfirmed })
        } else { None }
    }
}

impl Recovery {
    fn pause(&mut self, now: Instant) {
        self.paused_at.get_or_insert(now);
    }

    fn resume(&mut self, now: Instant) {
        if let Some(start) = self.paused_at.take() && let Some(d) = &mut self.deadline {
            let paused = now.saturating_duration_since(start);
            *d += paused;
            if let Some(first) = &mut self.first_wake { *first += paused; }
            if let Some(first) = &mut self.pending_since { *first += paused; }
        }
    }

    fn begin(&mut self, generation: u64, now: Instant) -> Instant {
        if self.generation != generation {
            *self = Self { generation, paused_at: self.paused_at, next_wake: self.next_wake, ..Default::default() };
        }
        *self.deadline.get_or_insert(self.paused_at.unwrap_or(now) + CAPTURE_BUDGET)
    }

    fn request_wake(&mut self, now: Instant, needed: bool) -> bool {
        if !needed || self.paused_at.is_some() || self.deadline.is_none_or(|at| now >= at) {
            return false;
        }
        if let Some(first) = self.first_wake {
            if self.retried_wake || now.saturating_duration_since(first) < WAKE_RETRY { return false; }
            self.retried_wake = true;
        } else {
            // A late wake adds only the difference, not another full budget.
            self.first_wake = Some(now);
            if let Some(at) = &mut self.deadline { *at += WAKE_BUDGET - CAPTURE_BUDGET; }
        }
        true
    }

    fn first_frame_wake(&mut self, now: Instant, automatic: bool, asleep: bool) -> bool {
        if self.next_wake.is_some_and(|at| now < at) || !self.request_wake(now, automatic && asleep) {
            return false;
        }
        self.next_wake = Some(now + Duration::from_millis(2500));
        true
    }

    fn show_no_display(&self, now: Instant, empty: bool) -> bool {
        empty && self.first_wake.is_none_or(|at| now.saturating_duration_since(at) >= WAKE_HINT_GRACE)
    }

    // A pending display is not a confirmed empty desktop. Offer manual wake
    // only after sustained evidence, without extending the capture deadline.
    fn manual_wake_due(&mut self, now: Instant, pending: bool, automatic: bool) -> bool {
        if !pending {
            self.pending_since = None;
            return false;
        }
        let first = *self.pending_since.get_or_insert(now);
        !automatic && now.saturating_duration_since(first) >= MANUAL_WAKE_GRACE
    }

    fn retry_delay(&self, now: Instant) -> Duration {
        match self.first_wake {
            None => Duration::from_millis(180),
            Some(t) if now.saturating_duration_since(t) < Duration::from_secs(1) => Duration::from_millis(200),
            Some(_) => Duration::from_millis(400),
        }
    }

    fn retry(&mut self, generation: u64, no_display: bool, now: Instant) -> Result<()> {
        if no_display {
            // No capture can make progress until a display returns. The next
            // open gets a fresh budget; pending queries alone never renew it.
            self.deadline = None;
            self.first_wake = None;
            self.retried_wake = false;
            self.next_wake = None;
            self.pending_since = None;
            return Ok(());
        }
        self.begin(generation, now);
        self.check(now)
    }

    // Returns (submit automatic wake, show viewer hint).
    fn on_retry_with_wait(
        &mut self,
        generation: u64,
        now: Instant,
        reason: RetryReason,
        automatic: bool,
        wait_empty: bool,
    ) -> Result<(bool, bool)> {
        let empty = reason == RetryReason::Empty;
        self.retry(generation, wait_empty, now)?;
        let wake = self.request_wake(now, automatic && matches!(reason, RetryReason::Pending | RetryReason::Sleeping));
        let manual = self.manual_wake_due(now, reason == RetryReason::Pending, automatic);
        Ok((wake, manual || self.show_no_display(now, empty)))
    }

    fn on_retry(&mut self, generation: u64, now: Instant, reason: RetryReason, automatic: bool) -> Result<(bool, bool)> {
        self.on_retry_with_wait(generation, now, reason, automatic, reason == RetryReason::Empty)
    }

    fn reconfigured(&mut self, invalidated: bool, now: Instant) {
        if invalidated { self.begin(self.generation, now); }
    }

    fn check(&self, now: Instant) -> Result<()> {
        if self.deadline.is_some_and(|d| self.paused_at.unwrap_or(now) >= d) {
            return Err(anyhow!("no accepted frame before capture deadline"));
        }
        Ok(())
    }

    fn limit(&self, wait: Duration) -> Duration {
        if self.paused_at.is_some() { return wait; }
        self.deadline.map_or(wait, |d| d.saturating_duration_since(Instant::now()).min(wait))
    }

    fn submitted(&mut self, outcome: SubmitOutcome) -> Option<u32> {
        let SubmitOutcome::Accepted(frame) = outcome else { return None; };
        self.streamed = true;
        self.deadline = None;
        self.first_wake = None;
        self.retried_wake = false;
        self.pending_since = None;
        Some(frame)
    }

    fn failure(&self, e: anyhow::Error) -> anyhow::Error {
        if e.is::<crate::monitors::DisplayUnavailable>() || e.is::<CaptureFailed>() { return e; }
        let reason = match (self.streamed, crate::macsck::cause(&e)) {
            (false, Cause::Permission) => "Screen recording permission denied",
            (true, Cause::Permission) => "Screen recording permission revoked",
            (false, Cause::Stopped) => "Screen capture stopped before the first frame",
            (true, Cause::Stopped) => "Screen capture stopped by user or system",
            (false, _) => "Video capture could not start",
            (true, _) => "Video capture interrupted",
        };
        e.context(CaptureFailed(reason))
    }
}

#[test]
fn rejected_frames_and_retries_share_a_deadline_until_accepted() {
    let mut r = Recovery::default();
    let start = Instant::now();
    let deadline = r.begin(0, start);
    assert_eq!(r.submitted(SubmitOutcome::Rejected), None);
    assert_eq!(r.begin(0, start + Duration::from_secs(3)), deadline);
    assert!(r.check(deadline).is_err());
    assert_eq!(r.failure(anyhow!("error")).to_string(), "Video capture could not start");
    assert_eq!(r.submitted(SubmitOutcome::Accepted(7)), Some(7));
    assert!(r.check(deadline + Duration::from_secs(90)).is_ok());
    r.begin(0, deadline);
    assert_eq!(r.failure(anyhow!("error")).to_string(), "Video capture interrupted");
    r.begin(2, deadline);
    assert!(!r.streamed);
}

#[test]
fn no_display_waits_indefinitely_but_pending_queries_share_the_next_deadline() {
    let mut r = Recovery::default();
    let start = Instant::now();
    let at = |s| start + Duration::from_secs(s);
    r.begin(0, start);
    r.retry(0, true, at(8)).unwrap();
    assert!(r.check(at(90)).is_ok());
    r.begin(0, at(90));
    r.retry(0, true, at(91)).unwrap();
    r.retry(0, false, at(180)).unwrap();
    assert!(r.retry(0, false, at(187)).is_ok());
    assert!(r.retry(0, false, at(188)).is_err());
}

#[test]
fn capture_error_dispatch_resets_headless_only_and_preserves_query_budget() {
    use crate::monitors::{DisplayPending, DisplayQueryFailed, NoDisplay};
    let t = Instant::now();
    let at = |s| t + Duration::from_secs(s);
    let classify = |err: anyhow::Error| RetryReason::from_error(&err, || panic!("unexpected wake probe")).unwrap();
    let empty = classify(NoDisplay.into());
    let pending = classify(DisplayPending.into());
    let query = classify(anyhow!("CGGetActiveDisplayList failed").context(DisplayQueryFailed));
    assert!(RetryReason::from_error(&anyhow!("system error"), || unreachable!()).is_none());

    let mut r = Recovery::default();
    r.begin(4, t);
    assert_eq!(r.on_retry(4, at(1), pending, true).unwrap(), (true, false));
    assert_eq!(r.on_retry(4, at(4), pending, true).unwrap(), (true, false));
    for s in [5, 16, 90] {
        r.begin(4, at(s)); // run() starts a new open after each headless wait.
        assert_eq!(r.on_retry(4, at(s), empty, true).unwrap(), (false, true));
        assert!(r.deadline.is_none());
    }
    assert_eq!(r.begin(4, at(91)), at(99));
    assert_eq!(r.on_retry(4, at(92), query, true).unwrap(), (false, false));
    assert_eq!(r.deadline, Some(at(99)));
    assert!(r.check(at(93)).is_ok());
    assert_eq!(r.submitted(SubmitOutcome::Accepted(1)), Some(1));
    // A query failure after streaming starts a bounded attempt, not a new
    // budget on each failed recheck. Nor does it carry over the empty hint.
    assert_eq!(r.on_retry(4, at(100), query, true).unwrap(), (false, false));
    assert_eq!(r.on_retry(4, at(107), query, true).unwrap(), (false, false));
    assert!(r.on_retry(4, at(108), query, true).is_err());

    assert_eq!(r.on_retry(4, at(109), empty, true).unwrap(), (false, true));
    assert_eq!(r.on_retry(4, at(110), pending, true).unwrap(), (true, false));
    assert_eq!(r.deadline, Some(at(125)));
    assert!(r.on_retry(4, at(125), pending, true).is_err());
}

#[test]
fn first_frame_wake_and_outer_retries_share_one_deadline() {
    let t = Instant::now();
    let ms = |n| t + Duration::from_millis(n);
    let mut r = Recovery::default();
    r.begin(0, t);
    assert!(!r.first_frame_wake(ms(500), true, false));
    assert!(!r.first_frame_wake(ms(500), false, true));
    assert_eq!(r.deadline, Some(ms(8000)));
    assert!(r.check(ms(8000)).is_err());
    assert!(!r.first_frame_wake(ms(8000), true, true));

    for outer_first in [false, true] {
        let mut r = Recovery::default();
        r.begin(0, t);
        if outer_first {
            assert_eq!(r.on_retry(0, ms(500), RetryReason::Pending, true).unwrap(), (true, false));
            assert!(r.first_frame_wake(ms(3500), true, true));
        } else {
            assert!(r.first_frame_wake(ms(500), true, true));
            assert_eq!(r.on_retry(0, ms(3500), RetryReason::Pending, true).unwrap(), (true, false));
        }
        assert_eq!(r.deadline, Some(ms(15000)));
        assert!(r.check(ms(9000)).is_ok());
        assert!(!r.first_frame_wake(ms(9000), true, true));
        assert!(r.check(ms(15000)).is_err());
    }

    let mut r = Recovery::default();
    r.begin(0, t);
    assert!(r.first_frame_wake(ms(500), true, true));
    assert!(r.check(ms(9000)).is_ok());
    assert_eq!(r.submitted(SubmitOutcome::Accepted(7)), Some(7));
    assert!(r.check(ms(15000)).is_ok());
}

#[test]
fn pause_preserves_the_remaining_time_across_retries_and_resizes() {
    let mut r = Recovery::default();
    let t = Instant::now();
    let at = |s| t + Duration::from_secs(s);
    r.begin(2, t);
    r.pause(at(3));
    r.pause(at(5));
    assert!(r.check(at(20)).is_ok());
    r.resume(at(20));
    r.resume(at(21));
    assert_eq!(r.begin(2, at(22)), at(25));
    assert!(r.check(at(25)).is_err());
    r.submitted(SubmitOutcome::Accepted(1));
    r.reconfigured(false, at(26));
    assert!(r.deadline.is_none());
    r.reconfigured(true, at(27));
    r.reconfigured(true, at(30));
    r.submitted(SubmitOutcome::Rejected);
    assert_eq!(r.deadline, Some(at(35)));
    r.submitted(SubmitOutcome::Accepted(2));
    assert!(r.deadline.is_none());
}

#[test]
fn wake_retries_share_a_bounded_budget_and_delay_only_the_empty_hint() {
    let mut r = Recovery::default();
    let t = Instant::now();
    let ms = |n| t + Duration::from_millis(n);
    assert_eq!(r.begin(2, t), ms(8000));
    assert!(!r.request_wake(ms(500), false));
    assert!(r.show_no_display(ms(500), true));
    assert!(r.request_wake(ms(1000), true));
    assert_eq!(r.begin(2, ms(1100)), ms(15000));
    assert_eq!(r.retry_delay(ms(1100)), Duration::from_millis(200));
    assert_eq!(r.retry_delay(ms(2100)), Duration::from_millis(400));
    assert!(!r.request_wake(ms(3999), true));
    assert!(r.request_wake(ms(4000), true));
    assert!(!r.show_no_display(ms(4499), true));
    assert!(r.show_no_display(ms(4500), true));
    assert!(!r.show_no_display(ms(4500), false));
    r.submitted(SubmitOutcome::Rejected);
    assert!(!r.request_wake(ms(10000), true));
    assert!(r.check(ms(15000)).is_err());
    r.submitted(SubmitOutcome::Accepted(4));
    assert_eq!(r.begin(2, ms(16000)), ms(24000));
    assert!(r.request_wake(ms(16000), true));
    assert_eq!(r.begin(3, ms(17000)), ms(25000));
    assert!(r.show_no_display(ms(17000), true));
    assert!(!r.request_wake(ms(25000), true));
}

#[test]
fn pause_freezes_wake_spacing_grace_and_deadline_together() {
    let mut r = Recovery::default();
    let t = Instant::now();
    let at = |s| t + Duration::from_secs(s);
    r.begin(1, t);
    assert!(r.request_wake(t, true));
    r.pause(at(1));
    assert!(!r.request_wake(at(4), true));
    r.resume(at(21));
    assert_eq!(r.begin(1, at(21)), at(35));
    assert!(!r.request_wake(at(22), true));
    assert!(r.request_wake(at(23), true));
    assert!(!r.show_no_display(at(23), true));
    assert!(r.show_no_display(at(24), true));
}

#[test]
fn manual_wake_hint_needs_two_active_seconds_and_resets_on_recovery() {
    let mut r = Recovery::default();
    let t = Instant::now();
    let ms = |n| t + Duration::from_millis(n);
    r.begin(1, t);
    assert!(!r.manual_wake_due(t, true, false));
    r.pause(ms(1000));
    r.resume(ms(11000));
    assert!(!r.manual_wake_due(ms(11999), true, false));
    assert!(r.manual_wake_due(ms(12000), true, false));
    assert_eq!(r.deadline, Some(ms(18000)));
    assert!(!r.manual_wake_due(ms(12001), true, true));
    assert!(!r.manual_wake_due(ms(12002), false, false));
    assert!(!r.manual_wake_due(ms(12003), true, false));
    assert!(r.manual_wake_due(ms(14003), true, false));
    r.submitted(SubmitOutcome::Accepted(1));
    assert!(!r.manual_wake_due(ms(15000), true, false));
    r.begin(2, ms(17000));
    assert!(!r.manual_wake_due(ms(17000), true, false));
}

// The capture thread owns one lease across reconfigurations. Release it
// before any paused wait, including the inner frame loop.
fn sync_display_awake<T>(lease: &mut Option<T>, active: bool, enter: impl FnOnce() -> T) {
    if active {
        lease.get_or_insert_with(enter);
    } else {
        *lease = None;
    }
}

#[test]
fn display_awake_lease_is_dropped_on_pause_and_reentered_once_on_resume() {
    let token = std::rc::Rc::new(());
    let mut lease = None;
    let mut enters = 0;
    for active in [false, true, true, false, false, true, true] {
        sync_display_awake(&mut lease, active, || { enters += 1; token.clone() });
        assert_eq!(std::rc::Rc::strong_count(&token), if active { 2 } else { 1 });
    }
    assert_eq!(enters, 2);
    drop(lease);
    assert_eq!(std::rc::Rc::strong_count(&token), 1);
}

fn should_wait_empty(empty: bool, monitors: &crate::monitors::Selection) -> bool {
    empty && !monitors.is_pinned() && !monitors.is_detached()
}

#[test]
fn pinned_and_detached_sessions_enforce_recovery_deadline_on_no_display() {
    let normal = crate::monitors::Selection::default();
    assert!(should_wait_empty(true, &normal));
    assert!(!should_wait_empty(false, &normal));

    let detached = crate::monitors::Selection::detached("vd-1".into());
    assert!(!should_wait_empty(true, &detached));

    let pinned = crate::monitors::Selection::default();
    pinned.protect("vd-1".into(), false);
    assert!(!should_wait_empty(true, &pinned));

    let mut r = Recovery::default();
    let start = Instant::now();
    let at = |s| start + Duration::from_secs(s);
    r.begin(0, start);
    assert!(r.retry(0, should_wait_empty(true, &pinned), at(7)).is_ok());
    assert!(r.retry(0, should_wait_empty(true, &pinned), at(8)).is_err());

    pinned.restore_privacy(|| Ok(())).unwrap();
    assert!(should_wait_empty(true, &pinned));
}

type Notifications = UnboundedSender<(u64, Option<u64>, Msg)>;

/// Runs until stopped or this authorized source cannot be confirmed.
pub fn run(cfg: PipeConfig, tx: Arc<VideoTx>, sh: Arc<PipeShared>, info: Notifications) -> Result<()> {
    let _boost = StreamingBoost::enter();
    let _wlan = crate::wlan::LowLatency::enter();
    let mut awake = None;
    let mut quirks = Quirks::default();
    let mut auto = AutoSize::default();
    while !sh.stop.load(Ordering::Relaxed) {
        let generation = sh.output.generation();
        if !sh.output.permits(generation) {
            awake = None;
            let (lock, cv) = &sh.pause_wake;
            let _ = cv.wait_timeout_while(lock.lock().unwrap(), Duration::from_millis(180), |_| {
                sh.output.generation() == generation && !sh.output.permits(generation)
                    && !sh.stop.load(Ordering::Relaxed)
            });
            continue;
        }
        if sh.wait_paused(&tx, generation, None, &mut awake).map_err(|e| sh.recovery().failure(e))? { continue; }
        sh.recovery().begin(generation, Instant::now());
        let result = run_once(cfg, &tx, &sh, &info, &mut quirks, &mut auto, generation, &mut awake);
        crate::monitors::invalidate(&sh.monitors);
        if sh.stop.load(Ordering::Relaxed) { break; }
        let Err(e) = result else { continue };
        let cause = crate::macsck::cause(&e);
        if matches!(cause, Cause::Permission | Cause::Stopped) {
            return Err(sh.recovery().failure(e));
        }
        if !sh.output.permits(generation) { continue; }
        crate::macsck::ensure_permission().map_err(|e| sh.recovery().failure(e))?;
        if sh.target_window.load(Ordering::Acquire) != 0 { return Err(sh.recovery().failure(e)); }
        // Query errors from open and both source rechecks retry without
        // treating missing evidence as permission to wake or publish a hint.
        let Some(reason) = RetryReason::from_error(&e, ||
            crate::power::wake_on_connect() && crate::monitors::all_displays_asleep())
        else { return Err(sh.recovery().failure(e)); };
        let mut recovery = sh.recovery();
        if tx.is_paused() || !sh.output.permits(generation) || sh.stop.load(Ordering::Acquire) { continue; }
        let now = Instant::now();
        // Confirmed empty desktop (not sleeping/pending and not a pinned/detached session)
        // waits indefinitely for a virtual display or monitor to attach.
        let wait_empty = should_wait_empty(reason == RetryReason::Empty, &sh.monitors);
        let Ok((wake, hint)) = recovery.on_retry_with_wait(
            generation,
            now,
            reason,
            crate::power::wake_on_connect(),
            wait_empty,
        )
        else { return Err(recovery.failure(e)); };
        sh.no_display.store(hint, Ordering::Release);
        if wake {
            crate::power::wake_display_for(Duration::from_secs(10));
        }
        let wait = recovery.limit(recovery.retry_delay(now));
        let _ = sh.pause_wake.1.wait_timeout_while(recovery, wait, |_| {
            !tx.is_paused() && sh.output.permits(generation) && !sh.stop.load(Ordering::Relaxed)
        });
    }
    Ok(())
}

#[derive(Default)]
struct Quirks {
    /// The HEVC encoder failed: H.264 for the rest of the session.
    no_hevc: bool,
    /// HEVC 4:4:4 failed or came out 4:2:0: not offered again this session.
    no_444: bool,
}

/// This Mac's encoder makes HEVC 4:4:4 (Apple silicon does, in hardware).
fn can_encode_444() -> bool {
    static CAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CAN.get_or_init(|| {
        let opts = EncOptions { codec: Codec::Hevc, yuv444: true, ..Default::default() };
        let r = Encoder::new(640, 360, 30, 2_000_000, opts);
        if let Err(e) = &r {
            log!("no HEVC 4:4:4 here: {e:#}");
        }
        r.is_ok()
    })
}

enum Next {
    /// Another picture (size, frame rate, encoder) from the same capture.
    Picture,
    /// The capture is started again: another display or window, the
    /// displays changed, the capture stopped.
    Capture,
}

/// Pixels per point of a display.
fn display_scale(d: u32) -> f64 {
    let b = macsys::display_bounds(d);
    let (pw, _) = macsys::display_pixels(d);
    if b.width() > 0 { pw as f64 / b.width() as f64 } else { 1.0 }
}

#[allow(clippy::too_many_arguments)]
fn run_once(
    cfg: PipeConfig,
    tx: &VideoTx,
    sh: &PipeShared,
    info: &Notifications,
    quirks: &mut Quirks,
    auto: &mut AutoSize,
    generation: u64,
    awake: &mut Option<crate::power::DisplayAwakeGuard>,
) -> Result<()> {
    crate::macsck::ensure_permission()?;
    sh.recovery().check(Instant::now())?;
    let mut source = crate::monitors::open(&sh.monitors, |_screen| {
        if sh.stop.load(Ordering::Acquire) || !sh.output.permits(generation) {
            return Err(anyhow!("stopped"));
        }
        crate::macsck::ensure_permission()?;
        sh.recovery().check(Instant::now())
    })?;
    let display = source.display;
    let mut rect = source.rect;
    sh.target_window_changed.store(false, Ordering::Release);
    let scale = display_scale(display);
    let mut target = Target::Display(display);
    let (mut cw, mut ch) = macsys::display_pixels(display);
    let window = sh.target_window.load(Ordering::Acquire);
    if window != 0 {
        match crate::winlist::window_rect_matching_size(window, 0, 0) {
            Some(r) if crate::winlist::is_window_capturable(window) => {
                rect = r;
                target = Target::Window(window as u32);
                cw = ((r.width() as f64 * scale).round() as u32).max(2);
                ch = ((r.height() as f64 * scale).round() as u32).max(2);
                log!("streaming single window {window} ({cw}x{ch})");
            }
            _ => return Err(crate::monitors::DisplayUnavailable.into()),
        }
    }
    let mut cap: Option<Capture> = None;
    while !sh.stop.load(Ordering::Relaxed) && sh.output.permits(generation) {
        if sh.wait_paused(tx, generation, cap.as_ref(), awake)? { continue; }
        sh.recovery().check(Instant::now())?;
        if let Next::Capture = stream(cfg, tx, sh, info, quirks, auto, &mut cap, &target,
            (cw, ch), generation, &mut source, &mut rect, awake)? {
            break;
        }
    }
    Ok(())
}

fn new_encoder(w: u32, h: u32, fps: u32, cfg: &PipeConfig, quirks: &mut Quirks, bitrate: u32, yuv444: bool) -> Result<Encoder> {
    if yuv444 && cfg.hevc && !quirks.no_hevc && !quirks.no_444 {
        match Encoder::new(w, h, fps, bitrate, EncOptions { codec: Codec::Hevc, yuv444: true, ..cfg.enc }) {
            Ok(e) => return Ok(e),
            Err(e) => {
                log!("{e:#}; using 4:2:0");
                quirks.no_444 = true;
            }
        }
    }
    if cfg.hevc && !quirks.no_hevc {
        match Encoder::new(w, h, fps, bitrate, EncOptions { codec: Codec::Hevc, ..cfg.enc }) {
            Ok(e) => return Ok(e),
            Err(e) => {
                log!("{e:#}; using H.264");
                quirks.no_hevc = true;
            }
        }
    }
    Encoder::new(w, h, fps, bitrate, EncOptions { codec: Codec::H264, ..cfg.enc })
}

/// Streams one picture until something asks for another one.
#[allow(clippy::too_many_arguments)]
fn stream(
    cfg: PipeConfig,
    tx: &VideoTx,
    sh: &PipeShared,
    info: &Notifications,
    quirks: &mut Quirks,
    auto: &mut AutoSize,
    cap_slot: &mut Option<Capture>,
    target: &Target,
    (cw, ch): (u32, u32),
    generation: u64,
    source: &mut crate::monitors::Source,
    rect: &mut Rect,
    awake: &mut Option<crate::power::DisplayAwakeGuard>,
) -> Result<Next> {
    let mut quality = {
        let g = sh.quality.lock().unwrap();
        sh.quality_changed.store(false, Ordering::Release);
        *g
    };
    if quality.fit_w > 0 && quality.fit_h > 0 && (cw < ch) != (quality.fit_w < quality.fit_h) {
        std::mem::swap(&mut quality.fit_w, &mut quality.fit_h);
    }
    let full = picture_size(cw, ch, &quality, cfg.max_width);
    let refresh = source.refresh_hz();
    let full_fps = stream_fps(&quality, &cfg, refresh);
    let max_bps = stream_bps(&quality, &cfg, full.0, full.1, full_fps);
    let ((w, h), requested_fps) = auto.pick(quality, full, full_fps);
    tx.configure(requested_fps, max_bps as f64);
    let start_bps = (tx.bitrate() as u32).clamp(1_000_000, max_bps);
    let can444 = cfg.viewer444 && cfg.hevc && !quirks.no_hevc && !quirks.no_444 && can_encode_444();
    let mut enc = new_encoder(w, h, requested_fps, &cfg, quirks, start_bps, can444 && quality.yuv444)?;
    let fps = enc.fps;
    if fps != requested_fps {
        tx.configure(fps, max_bps as f64);
    }
    let can444 = can444 && !quirks.no_444;
    let want = Config { width: w, height: h, fps, bgra: enc.yuv444 };
    let mut checked_444 = !enc.yuv444;
    let setup_t0 = Instant::now();
    match cap_slot {
        Some(c) => {
            let invalidated = c.reconfigure(want, sh)?;
            sh.recovery().reconfigured(invalidated, Instant::now());
        }
        None => {
            let t = match target {
                Target::Display(d) => Target::Display(*d),
                Target::Window(id) => Target::Window(*id),
            };
            *cap_slot = Some(Capture::start_until(t, want, sh)?);
        }
    }
    let cap = cap_slot.as_mut().expect("capture started above");
    log!(
        "capturing {cw}x{ch} at {refresh} Hz with ScreenCaptureKit, encoding {w}x{h} at up to {fps} fps and {:.1} Mbps with {} ({quality:?}; setup {} ms)",
        max_bps as f64 / 1e6,
        enc.name,
        setup_t0.elapsed().as_millis()
    );
    let info_msg = |enc: &Encoder| Msg::Info {
        width: w as u16,
        height: h as u16,
        encoder: enc.name.clone(),
        streaming: Streaming {
            fps: fps.min(255) as u8,
            max_kbps: max_bps / 1000,
            can444,
            yuv444: enc.yuv444,
            // No pop-out windows, private display switching or native touch on a Mac host.
            detached_display_supported: false,
            private_primary_switch: false,
            multi_touch_supported: false,
            host_mac: true,
        },
    };
    let mut sent_info = false;
    sh.want_key.store(true, Ordering::Relaxed);

    let mut cur_pace_fps = effective_pace_fps(fps, sh.throttle_fps.load(Ordering::Relaxed));
    let mut pace = Pace::new(cur_pace_fps, refresh);
    let mut pending: Option<u64> = None;
    let mut have_image = cap.last.is_some();
    let stream_start = Instant::now();
    let mut wake_checked = false;
    let mut refine_until: Option<Instant> = None;
    let mut tiny_run = 0u32;
    let mut refining = false;
    let mut refine_next: Option<Instant> = None;
    let mut refined = (0u32, 0usize, Instant::now());
    let mut due: Option<Instant> = None;
    let mut last_new_frame = Instant::now();
    let mut last_change = Instant::now();
    let mut frames = 0u64;
    let mut checked = Instant::now();
    let cover_gen = crate::privacy::cover_gen();
    while !sh.stop.load(Ordering::Relaxed) {
        cap.check_running()?;
        if !sh.output.permits(generation) {
            return Ok(Next::Capture);
        }
        if sh.wait_paused(tx, generation, Some(cap), awake)? {
            pending = None;
            refine_until = None;
            due = None;
            continue;
        }
        sh.recovery().check(Instant::now())?;
        if crate::monitors::switch_pending(&sh.monitors) {
            return Ok(Next::Capture);
        }
        if sh.target_window_changed.swap(false, Ordering::AcqRel) {
            log!("switching capture target (single-window / full-display)");
            return Ok(Next::Capture);
        }
        if sh.quality_changed.load(Ordering::Acquire) {
            log!("the viewer chose another picture");
            return Ok(Next::Picture);
        }
        let throttle = sh.throttle_fps.load(Ordering::Relaxed);
        let eff_fps = effective_pace_fps(fps, throttle);
        if eff_fps != cur_pace_fps {
            let restoring = eff_fps > cur_pace_fps;
            cur_pace_fps = eff_fps;
            pace = Pace::new(eff_fps, refresh);
            if restoring {
                due = None;
            }
        }
        if throttle == 0 && frames > 0 && auto.step(tx.bitrate(), max_bps as f64, Instant::now()) {
            return Ok(Next::Picture);
        }
        if checked.elapsed() >= Duration::from_millis(200) {
            checked = Instant::now();
            crate::macsck::ensure_permission()?;
            if source.should_reopen(false)? {
                return Ok(Next::Capture);
            }
            if crate::privacy::cover_gen() != cover_gen {
                log!("privacy screen cover changed: capturing again without it");
                return Ok(Next::Capture);
            }
            if let Target::Window(id) = target {
                let id = *id as u64;
                if !crate::winlist::is_window_capturable(id) {
                    return Err(crate::monitors::DisplayUnavailable.into());
                }
                match crate::winlist::window_rect_matching_size(id, w, h) {
                    // A resized window needs a picture of the new shape.
                    Some(r) if (r.width(), r.height()) != (rect.width(), rect.height()) => {
                        return Ok(Next::Capture);
                    }
                    Some(r) => *rect = r,
                    None => return Err(crate::monitors::DisplayUnavailable.into()),
                }
            }
        }
        if throttle > 0 {
            refine_until = None;
        }
        if refine_until.is_some_and(|t| Instant::now() >= t) {
            log_refined(&refined, "time up");
            refine_until = None;
        }
        let since_new = last_new_frame.elapsed();
        let next_slot = || due.map_or(Duration::ZERO, |d| d.saturating_duration_since(Instant::now()));
        let refine_slot = || refine_next.map_or(Duration::ZERO, |d| d.saturating_duration_since(Instant::now()));
        let slot = if pending.is_some() { next_slot() } else { next_slot().max(refine_slot()) };
        let wait = capture_wait(pending.is_some(), refine_until.is_some(), since_new, slot);
        let wait = if throttle > 0 { wait.min(Duration::from_millis(50)) } else { wait };
        if cap.grab(sh.limit(wait))? {
            pending = Some(cap.last.as_ref().map_or_else(macsys::host_time_ns, |f| f.at_ns));
            have_image = true;
            last_new_frame = Instant::now();
            refining = false;
        } else if !have_image && !wake_checked && stream_start.elapsed() >= Duration::from_millis(500) {
            wake_checked = true;
            sh.wake_if_asleep(tx, generation)?;
        }
        if should_suppress_duplicate_keyframe(sent_info, sh.want_key.load(Ordering::Relaxed), tx.key_frame_queued()) {
            sh.want_key.store(false, Ordering::Relaxed);
            log!("a key frame was asked for while the last one is still on its way: not sending another");
        }
        if pending.is_none() && have_image && sh.want_key.load(Ordering::Relaxed) {
            pending = Some(macsys::host_time_ns());
            refining = false;
        }
        if pending.is_none()
            && have_image
            && refine_until.is_some()
            && last_new_frame.elapsed() >= REFINE_IDLE
            && refine_next.is_none_or(|t| Instant::now() >= t)
        {
            pending = Some(macsys::host_time_ns());
            refining = true;
        }
        let Some(shown_at) = pending else { continue };
        if due.is_some_and(|d| Instant::now() < d) {
            continue;
        }
        let Plan::Encode { chosen, normal } = tx.plan(enc.bitrate) else {
            if refining {
                pending = None;
                refining = false;
                refine_next = Some(pace.next_refine(Instant::now()));
            }
            due = Some(pace.next(due, Instant::now()));
            continue;
        };
        if should_change(enc.bitrate, chosen, last_change.elapsed(), false) {
            enc.set_bitrate(chosen);
            last_change = Instant::now();
        }
        let Some(frame) = cap.last.as_ref() else {
            pending = None;
            have_image = false;
            continue;
        };
        due = Some(pace.next(due, Instant::now()));
        if refining {
            refine_next = Some(pace.next_refine(Instant::now()));
        }
        if sh.want_key.swap(false, Ordering::Relaxed) {
            enc.request_key();
        }
        if !sh.output.permits(generation) {
            return Ok(Next::Capture);
        }
        pending = None;
        let t_enc = Instant::now();
        let enc_start_ns = macsys::host_time_ns();
        let e = match enc.encode(frame.pixel_buffer(), sh.limit(ENCODE_TIMEOUT)) {
            Ok(Some(e)) => e,
            Ok(None) => {
                if !sent_info {
                    sh.want_key.store(true, Ordering::Relaxed);
                }
                continue;
            }
            Err(err) if enc.format == Codec::Hevc => {
                log!("HEVC encoder failed ({err:#}); using H.264 from now on");
                quirks.no_hevc = true;
                // Restart the picture so H.264 picks up 4:2:0 capture and any
                // Level 5.2 frame-rate clamp across tx, capture, info and pace.
                return Ok(Next::Picture);
            }
            Err(err) => return Err(anyhow!(err)),
        };
        let encoded_ns = macsys::host_time_ns();
        frames += 1;
        let encode_us = t_enc.elapsed().as_micros() as u32;
        let host_us = (encoded_ns.saturating_sub(shown_at) / 1000).min(u32::MAX as u64) as u32;
        let budget = (enc.bitrate as usize / 8 / fps as usize).max(1);
        if refining {
            tiny_run = if refine_done(e.data.len(), budget) { tiny_run + 1 } else { 0 };
            refined.0 += 1;
            refined.1 += e.data.len();
            if tiny_run >= refine_tiny_run(fps) {
                log_refined(&refined, "nothing left to add");
                refine_until = None;
            }
        } else if !refine_done(e.data.len(), budget) {
            if refine_until.is_none() {
                refined = (0, 0, Instant::now());
            }
            refine_until = Some(Instant::now() + REFINE);
            tiny_run = 0;
        }
        let hevc = enc.format == Codec::Hevc;
        if !checked_444 && e.key {
            // The encoder says 4:4:4 whatever it makes: look at what it made.
            checked_444 = true;
            match crate::encode::hevc_chroma_format(&e.data) {
                Some(3) => log!("HEVC 4:4:4 confirmed in the stream"),
                other => {
                    log!("asked for HEVC 4:4:4, got chroma format {other:?}: 4:2:0 from now on");
                    quirks.no_444 = true;
                    return Ok(Next::Picture);
                }
            }
        }
        let hdr = FrameHeader { key: e.key, hevc, yuv444: enc.yuv444, width: w as u16, height: h as u16, host_us };
        cap.check_running()?;
        if !sent_info && source.should_reopen(true)? { return Ok(Next::Capture); }
        if sh.stop.load(Ordering::Relaxed) || sh.target_window_changed.load(Ordering::Acquire)
            || crate::privacy::cover_gen() != cover_gen { return Ok(Next::Capture); }
        sh.recovery().check(Instant::now())?;
        let Some(outcome) = source.submit(sh, generation, *rect, ||
            tx.submit(generation, hdr, &e.data, normal, budget, host_us, encode_us))
        else { return Ok(Next::Capture); };
        let Some(f) = sh.recovery().submitted(outcome) else {
            if !sent_info { sh.want_key.store(true, Ordering::Relaxed); }
            continue;
        };
        if !sent_info && let Some((rev, msg)) = crate::monitors::ready_message(&sh.monitors, generation) {
            // The viewer needs host_mac before it can accept a physical privacy roster.
            let _ = info.send((generation, Some(rev), info_msg(&enc)));
            let _ = info.send((generation, Some(rev), msg));
            sent_info = true;
        }
        if crate::trace::on() {
            crate::trace::mark(f, "update", Some(shown_at as i64));
            crate::trace::mark(f, "enc_start", Some(enc_start_ns as i64));
            crate::trace::mark(f, "encoded", Some(encoded_ns as i64));
            crate::trace::mark(f, "queued", None);
            crate::trace::value(f, "bytes", (e.data.len() + crate::proto::FRAME_HDR) as i64);
        }
    }
    Ok(Next::Capture)
}

fn should_suppress_duplicate_keyframe(sent_info: bool, want_key: bool, key_frame_queued: bool) -> bool {
    sent_info && want_key && key_frame_queued
}

#[cfg(test)]
mod tests {
    use super::should_suppress_duplicate_keyframe;
    use std::time::{Duration, Instant};

    #[test]
    fn a_slow_link_streams_a_smaller_picture() {
        use crate::proto::Quality;
        let q = Quality { fit_w: 2560, fit_h: 1440, short: 0, fps: 60, kbps: 0, yuv444: false, auto_fps: true };
        let full = super::picture_size(2880, 1920, &q, 0);
        assert_eq!(full, (2160, 1440));
        assert_eq!(
            super::AutoSize::steps(q, full, 60),
            vec![((2160, 1440), 60), ((1620, 1080), 60), ((1080, 720), 60), ((1080, 720), 30)]
        );
        let max = super::auto_bps(2160, 1440, 60) as f64;
        let mut a = super::AutoSize::default();
        assert_eq!(a.pick(q, full, 60), (full, 60));
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mbps = 1e6;
        // 1440p@60 needs about 8.4 Mbps: 3 s under it gives 1080p@60.
        assert!(!a.step(6.0 * mbps, max, at(0)));
        assert!(!a.step(6.0 * mbps, max, at(2_900)));
        assert!(a.step(6.0 * mbps, max, at(3_000)));
        assert_eq!(a.pick(q, full, 60), ((1620, 1080), 60));
        // 1080p@60 needs about 4.7: a dip that recovers within 3 s changes nothing.
        assert!(!a.step(3.0 * mbps, max, at(4_000)));
        assert!(!a.step(6.0 * mbps, max, at(6_000)));
        assert!(!a.step(3.0 * mbps, max, at(7_000)));
        assert!(a.step(3.0 * mbps, max, at(10_000)));
        assert_eq!(a.pick(q, full, 60), ((1080, 720), 60));
        // 720p@60 needs 2.1 Mbps: still lower drops the frame rate to 30 fps.
        assert!(!a.step(1.5 * mbps, max, at(11_000)));
        assert!(!a.step(1.5 * mbps, max, at(13_900)));
        assert!(a.step(1.5 * mbps, max, at(14_000)));
        assert_eq!(a.pick(q, full, 60), ((1080, 720), 30));
        // Recovery reverses the order: 30->60 fps first (needs 1.3 * 2.1 = 2.73 Mbps),
        // respecting GROW_AFTER (5 s) and GROW_GAP (8 s since last change at 14 s).
        assert!(!a.step(3.0 * mbps, max, at(15_000)));
        assert!(!a.step(3.0 * mbps, max, at(20_000)), "6 s after last change < 8 s GROW_GAP");
        assert!(!a.step(3.0 * mbps, max, at(21_900)), "7.9 s after last change");
        assert!(a.step(3.0 * mbps, max, at(22_000)));
        assert_eq!(a.pick(q, full, 60), ((1080, 720), 60));
        // Then 720p->1080p (needs 1.3 * 4.725 = 6.14 Mbps).
        assert!(!a.step(6.5 * mbps, max, at(23_000)));
        assert!(!a.step(6.5 * mbps, max, at(28_000)), "5 s at rate, but 6 s since change < 8 s");
        assert!(a.step(6.5 * mbps, max, at(30_000)));
        assert_eq!(a.pick(q, full, 60), ((1620, 1080), 60));
        // Then 1080p->full (at max = free link, respecting GROW_AFTER and GROW_GAP).
        assert!(!a.step(max, max, at(35_000)));
        assert!(!a.step(max, max, at(39_000)), "4 s at rate");
        assert!(a.step(max, max, at(40_000)));
        assert_eq!(a.pick(q, full, 60), (full, 60));
        // A highest bitrate the viewer chose below the need (rate == max) keeps the picture...
        let low = 5.0 * mbps;
        assert!(!a.step(low, low, at(70_000)));
        assert!(!a.step(low, low, at(80_000)));
        assert_eq!(a.pick(q, full, 60), (full, 60));
        // ...and another choice starts at the chosen picture again.
        assert!(a.step(1.0 * mbps, max, at(81_000)) || a.step(1.0 * mbps, max, at(84_000)));
        let q720 = Quality { short: 720, fit_w: 0, fit_h: 0, ..q };
        let small = super::picture_size(2880, 1920, &q720, 0);
        assert_eq!(a.pick(q720, small, 60), (small, 60));
        assert_eq!(super::AutoSize::steps(q720, small, 60), vec![(small, 60), (small, 30)], "fixed 720p only steps fps");
        assert_eq!(super::AutoSize::steps(q720, small, 30), vec![(small, 30)], "never below 30 fps");
    }

    #[test]
    fn auto_size_multitier_jump_does_not_inherit_timer_and_grace_is_bounded() {
        use crate::proto::Quality;
        let q = Quality { fit_w: 1920, fit_h: 1080, short: 0, fps: 60, kbps: 0, yuv444: false, auto_fps: true };
        let full = (1920, 1080);
        let max = super::auto_bps(1920, 1080, 60) as f64; // 20 Mbps
        let mut a = super::AutoSize::default();
        assert_eq!(a.pick(q, full, 60), (full, 60));
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mbps = 1e6;

        // Drop 1080p60 -> 720p60 -> 720p30.
        assert!(!a.step(1.5 * mbps, max, at(0)));
        assert!(a.step(1.5 * mbps, max, at(3_000)));
        assert_eq!(a.pick(q, full, 60), ((1280, 720), 60));
        assert!(!a.step(1.5 * mbps, max, at(3_100)));
        assert!(a.step(1.5 * mbps, max, at(6_100)));
        assert_eq!(a.pick(q, full, 60), ((1280, 720), 30));

        // Qualify for 720p60 (4.0M >= 3.24M) for 4s, then jump to 10.0M (>= 7.28M for 1080p60).
        // 1080p60 MUST NOT inherit 720p60's 4s timer: it must earn its own full 5s.
        assert!(!a.step(4.0 * mbps, max, at(15_000)));
        assert!(!a.step(4.0 * mbps, max, at(19_000)));
        assert!(!a.step(10.0 * mbps, max, at(19_100)), "target upgraded to 1080p60, timer restarts");
        assert!(!a.step(10.0 * mbps, max, at(23_900)), "4.8s at 1080p60 target < 5s");
        // Single 200ms dip at 24.0s (below 7.28M, still above 3.24M) is absorbed by 500ms grace.
        assert!(!a.step(5.0 * mbps, max, at(24_000)));
        assert!(!a.step(10.0 * mbps, max, at(24_200)), "200ms dip paused timer, needs 5.2s wall clock");
        assert!(a.step(10.0 * mbps, max, at(24_300)), "direct jump 720p30 -> 1080p60 after 5s qualified");
        assert_eq!(a.pick(q, full, 60), ((1920, 1080), 60));

        // Drop back to 720p60 and verify total grace > 500ms resets countdown (no infinite refill).
        assert!(!a.step(1.5 * mbps, max, at(25_000)));
        assert!(a.step(1.5 * mbps, max, at(28_000)));
        assert_eq!(a.pick(q, full, 60), ((1280, 720), 60));
        assert!(!a.step(10.0 * mbps, max, at(37_000)));
        assert!(!a.step(6.0 * mbps, max, at(40_000))); // dip 1: 300ms
        assert!(!a.step(10.0 * mbps, max, at(40_300)));
        assert!(!a.step(6.0 * mbps, max, at(41_000))); // dip 2: 300ms -> total 600ms > 500ms -> reset!
        assert!(!a.step(10.0 * mbps, max, at(41_300)));
        assert!(!a.step(10.0 * mbps, max, at(43_000)), "countdown was reset after exceeding 500ms total grace");
        assert!(a.step(10.0 * mbps, max, at(46_300)), "completes 5s after reset");
    }

    #[test]
    fn auto_size_free_requires_proven_rate_and_grace_never_counts_toward_5s() {
        use crate::proto::Quality;
        let q = Quality { fit_w: 1920, fit_h: 1080, short: 0, fps: 60, kbps: 0, yuv444: false, auto_fps: true };
        let full = (1920, 1080);
        let max = super::auto_bps(1920, 1080, 60) as f64; // 20 Mbps
        let mut a = super::AutoSize::default();
        assert_eq!(a.pick(q, full, 60), (full, 60));
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mbps = 1e6;

        // Drop 1080p60 -> 720p60 -> 720p30.
        assert!(!a.step(1.5 * mbps, max, at(0)));
        assert!(a.step(1.5 * mbps, max, at(3_000)));
        assert_eq!(a.pick(q, full, 60), ((1280, 720), 60));
        assert!(!a.step(1.5 * mbps, max, at(3_100)));
        assert!(a.step(1.5 * mbps, max, at(6_100)));
        assert_eq!(a.pick(q, full, 60), ((1280, 720), 30));

        // Multiple dips totaling 450 ms (200 ms + 250 ms) must shift the 5 s
        // deadline by exactly 450 ms (grace time never counts toward 5 s).
        assert!(!a.step(10.0 * mbps, max, at(15_000)));
        assert!(!a.step(5.0 * mbps, max, at(17_000))); // dip 1 start
        assert!(!a.step(10.0 * mbps, max, at(17_200))); // +200 ms
        assert!(!a.step(2.0 * mbps, max, at(18_500))); // dip 2 start (want == None)
        assert!(!a.step(10.0 * mbps, max, at(18_750))); // +250 ms -> total 450 ms
        assert!(!a.step(10.0 * mbps, max, at(20_449)), "450 ms grace must not count toward 5 s");
        assert!(a.step(10.0 * mbps, max, at(20_450)), "exactly 5000 ms qualified time");
        assert_eq!(a.pick(q, full, 60), ((1920, 1080), 60));

        // Low manual max_bps (5 Mbps): `free` (>= 4.5 Mbps) still requires
        // holding the proven rate for the full 5 s + 8 s gap, never instant.
        let low_max = 5.0 * mbps;
        assert!(!a.step(1.5 * mbps, low_max, at(21_000)));
        assert!(a.step(1.5 * mbps, low_max, at(24_000)));
        assert_eq!(a.pick(q, full, 60), ((1280, 720), 60));
        assert!(!a.step(1.5 * mbps, low_max, at(24_100)));
        assert!(a.step(1.5 * mbps, low_max, at(27_100)));
        assert_eq!(a.pick(q, full, 60), ((1280, 720), 30));
        // Below 0.9 * low_max (4.5M) and below 7.28M: cannot jump to 1080p60.
        assert!(!a.step(4.0 * mbps, low_max, at(36_000)));
        assert!(a.step(4.0 * mbps, low_max, at(41_000)), "4.0M only qualifies for 720p60, not free");
        assert_eq!(a.pick(q, full, 60), ((1280, 720), 60));
        // At 4.6M (>= 0.9 * low_max): `free` qualifies for 1080p60, but must wait full 5 s + 8 s gap.
        assert!(!a.step(4.6 * mbps, low_max, at(42_000)));
        assert!(!a.step(4.6 * mbps, low_max, at(46_999)), "4.999 s < 5 s");
        assert!(!a.step(4.6 * mbps, low_max, at(48_999)), "7.999 s since last change < 8 s GROW_GAP");
        assert!(a.step(4.6 * mbps, low_max, at(49_000)));
        assert_eq!(a.pick(q, full, 60), ((1920, 1080), 60));
    }

    #[test]
    fn auto_degrade_respects_fixed_choices() {
        use crate::proto::Quality;
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        let mbps = 1e6;

        // Fixed resolution (short: 1440, fit 0) + auto fps: only fps drops to 30, never size.
        let q_fixed_res = Quality { fit_w: 0, fit_h: 0, short: 1440, fps: 60, kbps: 0, yuv444: false, auto_fps: true };
        let full = super::picture_size(2880, 1920, &q_fixed_res, 0);
        assert_eq!(full, (2160, 1440));
        let max = super::auto_bps(full.0, full.1, 60) as f64;
        let mut a = super::AutoSize::default();
        assert_eq!(a.pick(q_fixed_res, full, 60), (full, 60));
        assert!(!a.step(2.0 * mbps, max, at(0)));
        assert!(a.step(2.0 * mbps, max, at(3_000)));
        assert_eq!(a.pick(q_fixed_res, full, 60), (full, 30));
        // Stays at full@30 even at 1 Mbps.
        assert!(!a.step(1.0 * mbps, max, at(4_000)));
        assert!(!a.step(1.0 * mbps, max, at(10_000)));
        assert_eq!(a.pick(q_fixed_res, full, 60), (full, 30));

        // Fixed resolution + fixed fps: nothing ever changes.
        let q_fixed_both = Quality { auto_fps: false, ..q_fixed_res };
        let mut a = super::AutoSize::default();
        assert_eq!(a.pick(q_fixed_both, full, 60), (full, 60));
        assert!(!a.step(1.0 * mbps, max, at(0)));
        assert!(!a.step(1.0 * mbps, max, at(10_000)));
        assert_eq!(a.pick(q_fixed_both, full, 60), (full, 60));

        // Auto resolution + fixed fps: only the size changes, fps never drops.
        let q_auto_res = Quality { fit_w: 2560, fit_h: 1440, short: 0, fps: 60, kbps: 0, yuv444: false, auto_fps: false };
        let mut a = super::AutoSize::default();
        assert_eq!(a.pick(q_auto_res, full, 60), (full, 60));
        assert!(!a.step(1.0 * mbps, max, at(0)));
        assert!(a.step(1.0 * mbps, max, at(3_000)));
        assert_eq!(a.pick(q_auto_res, full, 60), ((1620, 1080), 60));
        assert!(!a.step(1.0 * mbps, max, at(3_100)));
        assert!(a.step(1.0 * mbps, max, at(6_100)));
        assert_eq!(a.pick(q_auto_res, full, 60), ((1080, 720), 60));
        assert!(!a.step(1.0 * mbps, max, at(6_200)));
        assert!(!a.step(1.0 * mbps, max, at(20_000)));
        assert_eq!(a.pick(q_auto_res, full, 60), ((1080, 720), 60));
    }

    #[test]
    fn duplicate_keyframe_suppression_requires_sent_info() {
        // Before the first frame/info for the current display is sent, a draining
        // keyframe from the previous display must not clear `want_key`.
        assert!(!should_suppress_duplicate_keyframe(false, true, true));
        assert!(!should_suppress_duplicate_keyframe(false, true, false));
        assert!(!should_suppress_duplicate_keyframe(false, false, true));

        // Once info has been sent for the current display, suppress duplicate
        // keyframe requests only when one is already queued.
        assert!(should_suppress_duplicate_keyframe(true, true, true));
        assert!(!should_suppress_duplicate_keyframe(true, true, false));
        assert!(!should_suppress_duplicate_keyframe(true, false, true));
        assert!(!should_suppress_duplicate_keyframe(true, false, false));
    }
}
