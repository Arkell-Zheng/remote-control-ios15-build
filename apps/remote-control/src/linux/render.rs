//! Linux viewer decode loop and wgpu video shader contracts.
//!
//! Decodes incoming H.264/HEVC frames via FFmpeg (`crate::codec::Decoder`:
//! VA-API -> CUDA/NVDEC -> SW) on `view/session.rs`'s existing render worker
//! thread, hands the newest frame through a single-slot mailbox to `window.rs`,
//! tracks actual present acknowledgements, falls back to software H.264 after
//! `MAX_HW_DECODE_FAILS` consecutive hardware decode failures, and throttles
//! host capture when minimized for > 2s.

use std::{
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::Result;
use tokio::sync::watch;

use super::{Shared, maybe_request_key, note_first_present, require_h264, send_rx_event};
use crate::{
    codec::{Decoder, Picture, PixelFormat},
    cursor::CursorImage,
    log,
    proto::{CAN_HEVC, Msg},
    video_rx::{Delivered, FrameQueue},
    window::Handle,
};

/// WGSL source for the NV12/I420 + 3-tier scaler + cursor overlay pass.
pub(crate) const VIDEO_WGSL: &str = include_str!("video.wgsl");

pub(crate) const VIDEO_FLAG_NV12: u32 = 1 << 0;
pub(crate) const VIDEO_FLAG_FULL_RANGE: u32 = 1 << 1;
pub(crate) const VIDEO_FLAG_CURSOR: u32 = 1 << 2;
pub(crate) const VIDEO_FLAG_SRGB_TARGET: u32 = 1 << 3;

const MAX_HW_DECODE_FAILS: u32 = 5;
const MINIMIZE_THROTTLE_AFTER: Duration = Duration::from_secs(2);
const MINIMIZE_THROTTLE_FPS: u8 = 5;

/// 3-tier scaling selector matching Windows `torgb::mode`:
/// 0 = 1:1 exact, 1 = 5-tap Catmull-Rom (> 0.70), 2 = 2x2 box (>= 0.50), 3 = 4x4 box.
pub(crate) fn sampling_mode(ratio: f64) -> u32 {
    if (ratio - 1.0).abs() < 0.002 {
        0
    } else if ratio > 0.70 {
        1
    } else if ratio >= 0.5 {
        2
    } else {
        3
    }
}

/// Uniform block matching `VideoUniforms` in `video.wgsl` (`@group(0) @binding(0)`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VideoUniforms {
    pub src_px: [f32; 2],
    pub inv_tex: [f32; 2],
    pub inv_chroma_tex: [f32; 2],
    pub dst_off: [f32; 2],
    pub scale: [f32; 2],
    pub dst_size: [f32; 2],
    pub cursor_rect: [f32; 4],
    pub mode: u32,
    pub flags: u32,
    pub _pad: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<VideoUniforms>() == 80);

impl VideoUniforms {
    pub(crate) fn new(
        src_size: (u32, u32),
        y_tex_size: (u32, u32),
        uv_tex_size: (u32, u32),
        dst_rect: [f32; 4],
        format: PixelFormat,
        full_range: bool,
        cursor_rect: Option<[f32; 4]>,
    ) -> Self {
        let sw = src_size.0.max(1) as f32;
        let sh = src_size.1.max(1) as f32;
        let dw = dst_rect[2].max(1.0);
        let dh = dst_rect[3].max(1.0);
        let mut flags = 0u32;
        if format == PixelFormat::Nv12 {
            flags |= VIDEO_FLAG_NV12;
        }
        if full_range {
            flags |= VIDEO_FLAG_FULL_RANGE;
        }
        let cursor_rect = match cursor_rect {
            Some(r) if r[2] > 0.0 && r[3] > 0.0 => {
                flags |= VIDEO_FLAG_CURSOR;
                r
            }
            _ => [0.0; 4],
        };
        Self {
            src_px: [sw, sh],
            inv_tex: [1.0 / y_tex_size.0.max(1) as f32, 1.0 / y_tex_size.1.max(1) as f32],
            inv_chroma_tex: [0.5 / uv_tex_size.0.max(1) as f32, 0.5 / uv_tex_size.1.max(1) as f32],
            dst_off: [dst_rect[0], dst_rect[1]],
            scale: [sw / dw, sh / dh],
            dst_size: [dw, dh],
            cursor_rect,
            mode: sampling_mode((dw / sw).min(dh / sh) as f64),
            flags,
            _pad: [0; 2],
        }
    }

    pub(crate) fn as_bytes(&self) -> &[u8] {
        // SAFETY: `VideoUniforms` is `#[repr(C)]` with explicit padding and no uninit bytes.
        unsafe { std::slice::from_raw_parts((self as *const Self).cast::<u8>(), std::mem::size_of::<Self>()) }
    }
}

/// Premultiplied top-down RGBA8 cursor texture data for `video.wgsl` (`@binding(5)`).
pub(crate) struct CursorOverlay {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// True for monochrome or 1-bit-mask cursors with no smooth alpha channel.
    pub nearest: bool,
}

/// Converts a color or monochrome `CursorImage` into premultiplied top-down RGBA8.
pub(crate) fn cursor_to_rgba(img: &CursorImage) -> CursorOverlay {
    let (w, h) = (img.width as usize, img.height as usize);
    let stride = CursorImage::stride(img.width);
    let bit = |row: usize, x: usize| -> bool {
        img.mask.get(row * stride + x / 8).is_some_and(|b| (b & (0x80 >> (x % 8))) != 0)
    };
    let mut out = vec![0u8; w * h * 4];
    let nearest = if img.is_color() {
        let has_alpha = img.color.chunks_exact(4).any(|px| px[3] != 0);
        let straight = has_alpha && img.color.chunks_exact(4).any(|p| p[0] > p[3] || p[1] > p[3] || p[2] > p[3]);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                let [b, g, r, a] = [img.color[i], img.color[i + 1], img.color[i + 2], img.color[i + 3]];
                if !has_alpha {
                    if !bit(y, x) {
                        out[i..i + 4].copy_from_slice(&[r, g, b, 255]);
                    }
                } else if straight {
                    let a16 = a as u16;
                    out[i..i + 4].copy_from_slice(&[
                        ((r as u16 * a16 + 127) / 255) as u8,
                        ((g as u16 * a16 + 127) / 255) as u8,
                        ((b as u16 * a16 + 127) / 255) as u8,
                        a,
                    ]);
                } else {
                    out[i..i + 4].copy_from_slice(&[r, g, b, a]);
                }
            }
        }
        !has_alpha
    } else {
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                let px = match (bit(y, x), bit(h + y, x)) {
                    (false, false) => [0, 0, 0, 255],
                    (false, true) => [255, 255, 255, 255],
                    (true, false) => [0, 0, 0, 0],
                    (true, true) => [220, 220, 220, 220],
                };
                out[i..i + 4].copy_from_slice(&px);
            }
        }
        true
    };
    CursorOverlay { width: img.width as u32, height: img.height as u32, rgba: out, nearest }
}

/// Decoded frame handed from `render_loop` to `window.rs`.
pub(crate) struct VideoFrame {
    pub pic: Picture,
    pub epoch: u64,
    pub frame: u32,
    pub complete_at: Instant,
    pub host_us: u32,
}

/// Present completion acknowledgement emitted by `window.rs` after `present()`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PresentAck {
    pub frame: u32,
    pub complete_at: Instant,
    pub host_us: u32,
    pub presented_at: Instant,
    pub gap_reset: bool,
}

/// Single-slot newest-frame mailbox between `render_loop` and the wgpu window.
#[derive(Default)]
pub(crate) struct FrameSlot {
    latest: Mutex<Option<VideoFrame>>,
    acks: Mutex<Vec<PresentAck>>,
    wake: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    minimized: AtomicBool,
    gap_reset: AtomicBool,
    closed: AtomicBool,
    dropped: AtomicU64,
}

impl FrameSlot {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Registers the wgpu presenter's redraw wake callback.
    pub(crate) fn attach_presenter(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        *self.wake.lock().unwrap() = Some(wake);
        self.closed.store(false, Ordering::Release);
    }

    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Release);
        *self.latest.lock().unwrap() = None;
        self.acks.lock().unwrap().clear();
    }

    /// Stores the newest frame, dropping any unconsumed older frame, and wakes the window.
    pub(crate) fn publish(&self, frame: VideoFrame) -> bool {
        let mut latest = self.latest.lock().unwrap();
        if self.closed.load(Ordering::Acquire) {
            return false;
        }
        let replaced = latest.replace(frame);
        drop(latest);
        if replaced.is_some() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        self.wake_window();
        true
    }

    fn wake_window(&self) {
        if let Some(wake) = self.wake.lock().unwrap().clone() {
            wake();
        }
    }

    /// Takes the newest pending decoded frame for GPU upload and draw.
    pub(crate) fn take_latest(&self) -> Option<VideoFrame> {
        self.latest.lock().unwrap().take()
    }

    /// Records a real swapchain `present()` completion from `window.rs`.
    pub(crate) fn ack_presented(&self, ack: PresentAck) {
        let mut acks = self.acks.lock().unwrap();
        if !self.closed.load(Ordering::Acquire) {
            acks.push(ack);
        }
    }

    pub(crate) fn take_acks(&self, out: &mut Vec<PresentAck>) {
        out.clear();
        let mut g = self.acks.lock().unwrap();
        if !g.is_empty() {
            std::mem::swap(&mut *g, out);
        }
    }

    pub(crate) fn set_minimized(&self, minimized: bool) {
        let was = self.minimized.swap(minimized, Ordering::AcqRel);
        if was && !minimized {
            self.gap_reset.store(true, Ordering::Release);
        }
    }

    pub(crate) fn is_minimized(&self) -> bool {
        self.minimized.load(Ordering::Acquire)
    }

    pub(crate) fn mark_gap_reset(&self) {
        self.gap_reset.store(true, Ordering::Release);
    }

    pub(crate) fn take_gap_reset(&self) -> bool {
        self.gap_reset.swap(false, Ordering::AcqRel)
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

static FRAME_SLOT: LazyLock<Arc<FrameSlot>> = LazyLock::new(|| Arc::new(FrameSlot::new()));

pub(crate) fn frame_slot() -> &'static Arc<FrameSlot> {
    &FRAME_SLOT
}

/// Serialize detached presentation (including cached redraws) with popout_picture_wait.
pub(crate) fn with_present_epoch(f: impl FnOnce(u64)) {
    if crate::window::detached() {
        let state = super::local();
        let _guard = state.present.lock().unwrap();
        f(state.picture_epoch.load(Ordering::Acquire));
    } else {
        f(0);
    }
}

/// HEVC capability advertised in the viewer hello (probes VA-API / CUDA HW HEVC).
pub fn hevc_caps() -> Result<u8> {
    Ok(if crate::codec::can_hw_hevc() { CAN_HEVC } else { 0 })
}

#[derive(Default)]
struct DecodeState {
    prefer_software: bool,
    hw_decode_fails: u32,
}

impl DecodeState {
    fn note_decode_ok(&mut self) {
        self.hw_decode_fails = 0;
    }

    fn note_hw_err(&mut self, caps: &watch::Sender<u8>) -> bool {
        if self.prefer_software {
            return false;
        }
        self.hw_decode_fails += 1;
        if self.hw_decode_fails >= MAX_HW_DECODE_FAILS {
            self.prefer_software = true;
            self.hw_decode_fails = 0;
            require_h264(caps);
            log!("decoder fallback: switching to software H.264 after {MAX_HW_DECODE_FAILS} hardware decode failures");
            true
        } else {
            false
        }
    }
}

#[derive(Default)]
struct MinimizeThrottle {
    minimized_since: Option<Instant>,
    throttled: bool,
    was_reconnecting: bool,
}

impl MinimizeThrottle {
    fn update(&mut self, minimized: bool, reconnecting: bool, now: Instant) -> Option<u8> {
        let out = if minimized {
            let since = *self.minimized_since.get_or_insert(now);
            if !self.throttled && now.duration_since(since) >= MINIMIZE_THROTTLE_AFTER {
                self.throttled = true;
                Some(MINIMIZE_THROTTLE_FPS)
            } else if self.throttled && self.was_reconnecting && !reconnecting {
                Some(MINIMIZE_THROTTLE_FPS)
            } else {
                None
            }
        } else {
            self.minimized_since = None;
            if self.throttled {
                self.throttled = false;
                Some(0)
            } else {
                None
            }
        };
        self.was_reconnecting = reconnecting;
        out
    }
}

fn record_present(
    sh: &Shared,
    frames: &FrameQueue,
    ack: PresentAck,
    last_shown: &mut Option<Instant>,
) {
    crate::trace::mark(ack.frame, "shown", None);
    let mut rs = sh.render.lock().unwrap();
    rs.presented += 1;
    rs.local_ms.push(ack.presented_at.saturating_duration_since(ack.complete_at).as_secs_f64() * 1000.0);
    rs.host_ms.push(ack.host_us as f64 / 1000.0);
    if ack.gap_reset {
        *last_shown = None;
    }
    if let Some(prev) = *last_shown {
        rs.max_gap_ms = rs.max_gap_ms.max(ack.presented_at.saturating_duration_since(prev).as_secs_f64() * 1000.0);
    }
    *last_shown = Some(ack.presented_at);
    *sh.last_picture.lock().unwrap() = *last_shown;
    drop(rs);
    note_first_present(true, &sh.first_present, || {
        crate::window::notify_first_present();
        sh.on_first_frame(frames.first_idr_at());
    });
}

/// Decodes frames from `frames` and hands the newest picture to `window.rs` until quit.
pub(super) fn render_loop(sh: &Shared, frames: Arc<FrameQueue>, _win: Handle) -> Result<()> {
    let slot = frame_slot();
    let mut dec: Option<(bool, Decoder)> = None;
    let mut dstate = DecodeState::default();
    let mut throttle = MinimizeThrottle::default();
    let mut last_key_req: Option<Instant> = None;
    let mut last_shown: Option<Instant> = None;
    let mut batch = Vec::new();
    let mut acks = Vec::new();
    let local = crate::window::detached().then(super::local);
    let mut epoch = 0;

    while !sh.quit.load(Ordering::Relaxed) {
        if !frames.take_wait_into(Duration::from_millis(50), &mut batch) {
            break;
        }

        // Drain real present completions reported by the wgpu window.
        slot.take_acks(&mut acks);
        for ack in acks.drain(..) {
            record_present(sh, &frames, ack, &mut last_shown);
        }

        let minimized = slot.is_minimized();
        if minimized {
            last_shown = None;
        }
        let reconnecting = sh.reconnecting.load(Ordering::Relaxed);
        if let Some(fps) = throttle.update(minimized, reconnecting, Instant::now()) {
            let _ = sh.ctrl.send(Msg::Throttle { fps });
        }

        let current = local.as_ref().map_or(0, |s| s.picture_epoch.load(Ordering::Acquire));
        if current != epoch {
            epoch = current;
            dec = None;
            last_shown = None;
            *sh.last_picture.lock().unwrap() = None;
            slot.wake_window();
            if epoch & 1 == 0 {
                last_key_req = None;
                maybe_request_key(sh, &mut last_key_req, Instant::now());
            }
            // The drained batch can predate the transition.
            continue;
        }
        if epoch & 1 != 0 {
            continue;
        }
        let mut newest: Option<(Picture, Delivered)> = None;
        for f in batch.drain(..) {
            if f.header.hevc && (*sh.caps.borrow() & CAN_HEVC == 0) {
                if f.header.key && f.epoch > 0 {
                    last_key_req = Some(Instant::now());
                    send_rx_event(sh, rc_viewer::video_rx::RxEvent::RestartEpoch(Some(f.epoch)));
                }
                continue;
            }
            let t0 = Instant::now();
            let was_hw = dec.as_ref().is_some_and(|(_, d)| d.is_hardware());
            let decoded = if dec.as_ref().is_none_or(|(hevc, _)| *hevc != f.header.hevc) {
                if !f.header.key {
                    maybe_request_key(sh, &mut last_key_req, Instant::now());
                    continue;
                }
                match Decoder::from_key(f.header.hevc, !dstate.prefer_software, &f.data) {
                    Ok((d, pic)) => {
                        if !dstate.prefer_software && !d.is_hardware() {
                            dstate.prefer_software = true;
                            require_h264(&sh.caps);
                            log!("decoder fallback: hardware decode unavailable, switching to software H.264");
                        }
                        dec = Some((f.header.hevc, d));
                        Ok(Some(pic))
                    }
                    Err(e) => Err(e),
                }
            } else {
                dec.as_mut().unwrap().1.decode(&f.data)
            };
            match decoded {
                Ok(Some(pic)) => {
                    dstate.note_decode_ok();
                    if f.header.key {
                        send_rx_event(sh, rc_viewer::video_rx::RxEvent::KeyDecoded { epoch: f.epoch, frame: f.frame });
                    }
                    crate::trace::mark(f.frame, "decoded", None);
                    let mut rs = sh.render.lock().unwrap();
                    rs.decoded += 1;
                    rs.decode_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                    newest = Some((pic, f));
                }
                Ok(None) => {}
                Err(e) => {
                    log!("decode: {e:#}");
                    sh.render.lock().unwrap().errors += 1;
                    dec = None;
                    if was_hw || !dstate.prefer_software {
                        dstate.note_hw_err(&sh.caps);
                    }
                    if f.header.key && f.epoch > 0 {
                        last_key_req = Some(Instant::now());
                        send_rx_event(sh, rc_viewer::video_rx::RxEvent::RestartEpoch(Some(f.epoch)));
                    } else {
                        maybe_request_key(sh, &mut last_key_req, Instant::now());
                    }
                }
            }
        }

        if let Some((pic, f)) = newest {
            let size = (f.header.width as u32, f.header.height as u32);
            crate::window::set_stream(size);
            if !slot.publish(VideoFrame {
                pic,
                epoch,
                frame: f.frame,
                complete_at: f.complete_at,
                host_us: f.header.host_us,
            }) {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_discards_pending_and_late_acks() {
        let slot = FrameSlot::new();
        let now = Instant::now();
        let ack = PresentAck { frame: 1, complete_at: now, host_us: 0, presented_at: now, gap_reset: false };
        slot.ack_presented(ack);
        slot.close();
        slot.ack_presented(ack);
        let mut acks = Vec::new();
        slot.take_acks(&mut acks);
        assert!(acks.is_empty());
    }

    #[test]
    fn sampling_mode_matches_torgb_thresholds() {
        assert_eq!(sampling_mode(1.0), 0);
        assert_eq!(sampling_mode(1.5), 1);
        assert_eq!(sampling_mode(0.85), 1);
        assert_eq!(sampling_mode(0.70), 2);
        assert_eq!(sampling_mode(0.50), 2);
        assert_eq!(sampling_mode(0.49), 3);
    }

    #[test]
    fn consecutive_hw_decode_errors_trigger_software_fallback() {
        let mut st = DecodeState::default();
        let (caps, mut rx) = watch::channel(CAN_HEVC | crate::proto::CAN_NO_WINDOWS);
        for _ in 1..MAX_HW_DECODE_FAILS {
            assert!(!st.note_hw_err(&caps));
            assert!(!st.prefer_software);
        }
        st.note_decode_ok();
        for _ in 1..MAX_HW_DECODE_FAILS {
            assert!(!st.note_hw_err(&caps));
        }
        assert!(st.note_hw_err(&caps));
        assert!(st.prefer_software);
        assert_eq!(*rx.borrow_and_update(), crate::proto::CAN_NO_WINDOWS);
        assert!(!st.note_hw_err(&caps));
    }

    #[test]
    fn minimize_throttle_waits_two_seconds_and_restores() {
        let mut th = MinimizeThrottle::default();
        let t0 = Instant::now();
        assert_eq!(th.update(true, false, t0), None);
        assert_eq!(th.update(true, false, t0 + Duration::from_millis(1999)), None);
        assert_eq!(th.update(true, false, t0 + Duration::from_secs(2)), Some(5));
        assert_eq!(th.update(true, false, t0 + Duration::from_secs(5)), None);
        // Reconnect while minimized re-sends throttle once reconnected.
        assert_eq!(th.update(true, true, t0 + Duration::from_secs(6)), None);
        assert_eq!(th.update(true, false, t0 + Duration::from_secs(7)), Some(5));
        // Restore sends fps=0 once.
        assert_eq!(th.update(false, false, t0 + Duration::from_secs(8)), Some(0));
        assert_eq!(th.update(false, false, t0 + Duration::from_secs(9)), None);
    }

    #[test]
    fn video_uniforms_layout_and_flags() {
        let u = VideoUniforms::new(
            (1920, 1080),
            (1920, 1080),
            (960, 540),
            [10.0, 20.0, 1920.0, 1080.0],
            PixelFormat::Nv12,
            true,
            Some([100.0, 200.0, 32.0, 32.0]),
        );
        assert_eq!(u.mode, 0);
        assert_eq!(u.flags, VIDEO_FLAG_NV12 | VIDEO_FLAG_FULL_RANGE | VIDEO_FLAG_CURSOR);
        assert_eq!(u.as_bytes().len(), 80);
    }
}
