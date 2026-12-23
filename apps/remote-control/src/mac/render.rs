//! macOS viewer: decodes the host's frames with VideoToolbox and hands the
//! pictures to the session window (`macviewer`). A child of `view`, so it
//! shares the session state (`Shared`) with the Windows render loop.

use std::{
    path::Path,
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use objc2::rc::autoreleasepool;

use super::{Shared, maybe_request_key};
use crate::{
    log,
    macdecode::Picture,
    macmedia::{
        CVPixelBufferGetBaseAddress, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRow,
        CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
        CVPixelBufferLockBaseAddress, CVPixelBufferRef, CVPixelBufferUnlockBaseAddress,
        VTIsHardwareDecodeSupported, kCMVideoCodecType_HEVC,
        kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    },
    macviewer::Handle,
    proto::{CAN_HEVC, CAN_HEVC444, Msg},
    video_rx::{Delivered, FrameQueue},
};

/// What this Mac decodes in hardware (sent in the hello).
pub fn hevc_caps() -> Result<u8> {
    // Apple silicon decodes HEVC 4:4:4 (Range Extensions) in hardware too.
    Ok(if unsafe { VTIsHardwareDecodeSupported(kCMVideoCodecType_HEVC) } {
        CAN_HEVC | if cfg!(target_arch = "aarch64") { crate::proto::CAN_HEVC444 } else { 0 }
    } else {
        0
    })
}

/// Adaptive FPS cap when VideoToolbox decode falls behind the host's frame rate.
#[derive(Default)]
struct DecodeThrottle {
    ewma_decode_ms: Option<f64>,
    samples: u32,
    cap_fps: u8,
    last_change: Option<Instant>,
    calm_since: Option<Instant>,
    stream_key: Option<((u32, u32), bool, bool)>,
}

impl DecodeThrottle {
    fn note_decode(&mut self, stream_key: ((u32, u32), bool, bool), decode_ms: f64) {
        if self.stream_key != Some(stream_key) {
            self.stream_key = Some(stream_key);
            self.ewma_decode_ms = None;
            self.samples = 0;
            self.cap_fps = 0;
            self.last_change = None;
            self.calm_since = None;
        }
        self.ewma_decode_ms = Some(match self.ewma_decode_ms {
            Some(prev) => prev * 0.875 + decode_ms * 0.125,
            None => decode_ms,
        });
        self.samples = self.samples.saturating_add(1);
    }

    fn on_batch(&mut self, batch_len: usize, dropped: u64, now: Instant) {
        let Some(ewma) = self.ewma_decode_ms else { return };
        let behind = dropped > 0 || (batch_len >= 3 && self.samples >= 8);
        if behind {
            self.calm_since = None;
            if self.last_change.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1)) {
                let target = (((850.0 / ewma) as u8) / 5 * 5).clamp(15, 120);
                if self.cap_fps == 0 || target < self.cap_fps {
                    self.cap_fps = target;
                    self.last_change = Some(now);
                }
            }
        } else if self.cap_fps > 0 {
            if batch_len <= 1 && ewma < 700.0 / self.cap_fps as f64 {
                let since = *self.calm_since.get_or_insert(now);
                if now.duration_since(since) >= Duration::from_secs(5) {
                    self.cap_fps = 0;
                    self.last_change = Some(now);
                    self.calm_since = None;
                }
            } else {
                self.calm_since = None;
            }
        }
    }
}

// A Mac viewer is a CLI-launched process. Only --script can queue a shot without
// notifying FrameQueue; bound its latency by the script reader's own polling period.
fn idle_wait(args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>) -> Duration {
    let scripted = args.into_iter().any(|arg| {
        let arg = arg.as_ref().as_encoded_bytes();
        arg == b"--script" || arg.starts_with(b"--script=")
    });
    if scripted { Duration::from_millis(100) } else { Duration::from_secs(60) }
}

// Pin the already-committed picture only for the write. A request before the
// first picture stays pending, and no slot or layer lock is held during I/O.
fn take_ready_shot<T>(slot: &std::sync::Mutex<Option<std::path::PathBuf>>, picture: impl FnOnce() -> Option<T>)
    -> Option<(std::path::PathBuf, T)>
{
    let mut slot = slot.lock().unwrap();
    slot.as_ref()?;
    let pic = picture()?;
    slot.take().map(|path| (path, pic))
}

const MINIMIZE_THROTTLE_AFTER: Duration = Duration::from_secs(2);
const MINIMIZE_THROTTLE_FPS: u8 = 5;
const MAX_HW_DECODE_FAILS: u32 = 5;

/// Decodes every frame and shows each picture asynchronously, until the session ends.
pub fn render_loop(sh: &Shared, frames: Arc<FrameQueue>, win: Handle) -> Result<()> {
    let mut dec = crate::macdecode::Decoder::default();
    let mut last_key_req: Option<Instant> = None;
    let mut last_shown: Option<Instant> = None;
    let mut minimized_since: Option<Instant> = None;
    let mut minimize_throttled = false;
    let mut decode_throttle = DecodeThrottle::default();
    let mut sent_throttle: u8 = 0;
    let mut decode_fails: u32 = 0;
    let mut reject_444 = false;
    let mut h264_only = false;
    let mut batch: Vec<Delivered> = Vec::new();
    let base_wait = idle_wait(std::env::args_os().skip(1));
    let detached = crate::window::detached();
    let current_epoch = || if detached { super::local().picture_epoch.load(Ordering::Acquire) } else { 0 };
    let mut epoch = 0;
    while !sh.quit.load(Ordering::Acquire) {
        let now_epoch = current_epoch();
        if epoch != now_epoch {
            epoch = now_epoch;
            dec = crate::macdecode::Decoder::default();
            last_shown = None;
            *sh.last_picture.lock().unwrap() = None;
            win.clear();
            if epoch & 1 == 0 {
                last_key_req = None;
                maybe_request_key(sh, &mut last_key_req, Instant::now());
            }
        }
        let minimized = crate::macviewer::is_minimized();
        let reconnecting = sh.reconnecting.load(Ordering::Relaxed);
        if minimized {
            last_shown = None;
            let since = *minimized_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= MINIMIZE_THROTTLE_AFTER {
                minimize_throttled = true;
            }
        } else {
            minimized_since = None;
            minimize_throttled = false;
        }
        let desired = if minimize_throttled { MINIMIZE_THROTTLE_FPS } else { decode_throttle.cap_fps };
        if reconnecting {
            sent_throttle = 0;
        } else if desired != sent_throttle {
            sent_throttle = desired;
            let _ = sh.ctrl.send(Msg::Throttle { fps: desired });
        }
        let wait = if minimized || reconnecting {
            base_wait.min(Duration::from_millis(200))
        } else {
            base_wait
        };
        // Frame arrival and queue close both notify, including a close before join.
        if !frames.take_wait_into(wait, &mut batch) { break; }
        if sh.quit.load(Ordering::Acquire) { break; }
        if epoch & 1 != 0 || current_epoch() != epoch { continue; }
        let batch_len = batch.len();
        autoreleasepool(|_| {
            let mut newest: Option<(Picture, Delivered, (u32, u32))> = None;
            for f in batch.drain(..) {
                if f.header.hevc && (*sh.caps.borrow() & CAN_HEVC == 0 || (f.header.yuv444 && reject_444)) {
                    if f.header.key {
                        super::send_rx_event(sh, rc_viewer::video_rx::RxEvent::RestartEpoch(Some(f.epoch)));
                    }
                    continue;
                }
                let t0 = Instant::now();
                match dec.decode(&f.data, f.header.hevc, f.header.key, f.header.yuv444) {
                    Ok(Some(pic)) => {
                        decode_fails = 0;
                        let decode_ms = t0.elapsed().as_secs_f64() * 1000.0;
                        let size = (f.header.width as u32, f.header.height as u32);
                        decode_throttle.note_decode((size, f.header.hevc, f.header.yuv444), decode_ms);
                        crate::trace::mark(f.frame, "decoded", None);
                        {
                            let mut rs = sh.render.lock().unwrap();
                            rs.decoded += 1;
                            rs.decode_ms.push(decode_ms);
                        }
                        newest = Some((pic, f, size));
                    }
                    Ok(None) => {
                        if f.header.key && f.epoch > 0 {
                            last_key_req = Some(Instant::now());
                            super::send_rx_event(sh, rc_viewer::video_rx::RxEvent::RestartEpoch(Some(f.epoch)));
                        } else {
                            maybe_request_key(sh, &mut last_key_req, Instant::now());
                        }
                    }
                    Err(e) => {
                        log!("decode: {e:#}");
                        sh.render.lock().unwrap().errors += 1;
                        dec = crate::macdecode::Decoder::default();
                        decode_fails += 1;
                        if decode_fails >= MAX_HW_DECODE_FAILS {
                            decode_fails = 0;
                            if f.header.hevc && f.header.yuv444 && !reject_444 {
                                reject_444 = true;
                                sh.caps.send_if_modified(|bits| {
                                    let next = *bits & !CAN_HEVC444;
                                    if next == *bits { false } else { *bits = next; true }
                                });
                                log!("decoder fallback: requesting HEVC 4:2:0");
                            } else if !h264_only {
                                h264_only = true;
                                super::require_h264(&sh.caps);
                                log!("decoder fallback: switching to H.264");
                            }
                        }
                        if f.header.key && f.epoch > 0 {
                            last_key_req = Some(Instant::now());
                            super::send_rx_event(sh, rc_viewer::video_rx::RxEvent::RestartEpoch(Some(f.epoch)));
                        } else {
                            maybe_request_key(sh, &mut last_key_req, Instant::now());
                        }
                    }
                }
            }
            if current_epoch() == epoch
                && let Some((pic, f, size)) = newest
                && let Some(displaced) = win.show(pic, epoch)
            {
                crate::window::set_stream(size);
                if !crate::macviewer::is_minimized() {
                    crate::trace::mark(f.frame, "shown", None);
                    let mut rs = sh.render.lock().unwrap();
                    if !displaced {
                        rs.presented += 1;
                    }
                    rs.local_ms.push(f.complete_at.elapsed().as_secs_f64() * 1000.0);
                    rs.host_ms.push(f.header.host_us as f64 / 1000.0);
                    if win.take_gap_reset() {
                        last_shown = None;
                    }
                    if let Some(t) = last_shown {
                        rs.max_gap_ms = rs.max_gap_ms.max(t.elapsed().as_secs_f64() * 1000.0);
                    }
                    last_shown = Some(Instant::now());
                    *sh.last_picture.lock().unwrap() = last_shown;
                    drop(rs);
                    super::note_first_present(true, &sh.first_present, || {
                        sh.on_first_frame(frames.first_idr_at());
                    });
                }
            }
            let _ = super::with_current_picture(detached, epoch, || {
                if let Some((path, pic)) = take_ready_shot(&sh.shot, || win.shown_picture(epoch)) {
                    let r = save_bmp(&pic, &path);
                    log!("shot {}: {r:?}", path.display());
                }
            });
        });
        let dropped = frames.take_dropped_pframes();
        if batch_len > 0 || dropped > 0 {
            decode_throttle.on_batch(batch_len, dropped, Instant::now());
        }
    }
    autoreleasepool(|_| drop(dec));
    Ok(())
}

#[cfg(test)]
mod macrender {
    use super::*;

    #[test]
    fn only_scripted_viewers_need_short_idle_waits() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let normal = idle_wait(["view", "--name", "script", "--cursor-dump=--script"]);
        assert_eq!(normal, Duration::from_secs(60));
        assert_eq!(idle_wait(["--script", "commands"]), Duration::from_millis(100));
        assert_eq!(idle_wait([OsStr::from_bytes(b"--script=nonutf8-\xff")]), Duration::from_millis(100));
    }

    #[test]
    fn idle_queue_accepts_a_frame_and_closes_without_waiting_for_the_timeout() {
        use std::sync::mpsc;
        let q = Arc::new(FrameQueue::default());
        let reader = q.clone();
        let (tx, rx) = mpsc::channel();
        let wait = idle_wait(["view"]);
        let worker = std::thread::spawn(move || {
            while let Some(batch) = reader.take_wait(wait) {
                for f in batch { tx.send(Some(f.frame)).unwrap(); }
            }
            tx.send(None).unwrap();
        });
        assert!(q.push(Delivered {
            header: crate::proto::FrameHeader { key: true, hevc: false, yuv444: false, width: 2, height: 2, host_us: 0 },
            data: bytes::Bytes::new(), complete_at: Instant::now(), frame: 7, epoch: 0,
        }));
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(Some(7)));
        q.close();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)), Ok(None));
        worker.join().unwrap();
    }

    #[test]
    fn shot_waits_for_a_committed_picture_and_retains_it_only_on_request() {
        let slot = std::sync::Mutex::new(None);
        assert!(take_ready_shot(&slot, || -> Option<u32> { panic!("no request") }).is_none());
        let path = std::path::PathBuf::from("frame.bmp");
        *slot.lock().unwrap() = Some(path.clone());
        assert!(take_ready_shot::<u32>(&slot, || None).is_none());
        assert_eq!(take_ready_shot(&slot, || Some(7)), Some((path, 7)));
        assert!(take_ready_shot(&slot, || -> Option<u32> { panic!("already consumed") }).is_none());
    }

    #[test]
    fn decode_throttle_steps_down_recovers_and_resets_on_stream_change() {
        let mut dt = DecodeThrottle::default();
        let key_a = ((2560, 1440), true, false);
        let key_b = ((1920, 1080), true, false);
        let t0 = Instant::now();

        // Warm up at 11 ms decode time -> 850 / 11 = 77 -> quantized to 75 fps.
        for _ in 0..8 {
            dt.note_decode(key_a, 11.0);
        }
        dt.on_batch(3, 0, t0);
        assert_eq!(dt.cap_fps, 75);

        // Cooldown prevents another step-down within 1s.
        dt.note_decode(key_a, 35.0);
        dt.on_batch(1, 1, t0 + Duration::from_millis(500));
        assert_eq!(dt.cap_fps, 75);

        // After 1s cooldown with slower decode (14 ms -> 60 fps), steps down further.
        let mut dt2 = DecodeThrottle::default();
        dt2.note_decode(key_a, 14.0);
        dt2.on_batch(1, 1, t0);
        assert_eq!(dt2.cap_fps, 60);

        // Fast decode (5 ms < 700/60 = 11.67 ms) for 5s clears cap_fps.
        for _ in 0..32 {
            dt2.note_decode(key_a, 5.0);
        }
        dt2.on_batch(1, 0, t0 + Duration::from_secs(2));
        assert_eq!(dt2.cap_fps, 60);
        dt2.on_batch(1, 0, t0 + Duration::from_secs(6));
        assert_eq!(dt2.cap_fps, 60);
        dt2.on_batch(1, 0, t0 + Duration::from_secs(7));
        assert_eq!(dt2.cap_fps, 0);

        // Stream change resets cap_fps and EWMA immediately.
        dt.note_decode(key_b, 4.0);
        assert_eq!(dt.cap_fps, 0);
        assert_eq!(dt.samples, 1);
    }
}

unsafe extern "C" {
    fn CVPixelBufferGetPixelFormatType(pixel_buffer: CVPixelBufferRef) -> u32;
}

const NV12_FULL_RANGE: u32 = u32::from_be_bytes(*b"420f");

/// Saves a decoded (NV12 or BGRA) picture as a 24-bit BMP, every other pixel.
fn save_bmp(pic: &Picture, path: &Path) -> Result<()> {
    let pb = pic.pixel_buffer();
    let out: Vec<u8>;
    unsafe {
        if CVPixelBufferLockBaseAddress(pb, 1) != 0 {
            bail!("the picture could not be read");
        }
        let fmt = CVPixelBufferGetPixelFormatType(pb);
        let (fw, fh) = (CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb));
        let (w, h) = (fw / 2, fh / 2);
        if w == 0 || h == 0 {
            CVPixelBufferUnlockBaseAddress(pb, 1);
            bail!("the picture could not be read");
        }
        let stride = (w * 3).div_ceil(4) * 4;
        let size = 54 + stride * h;
        let mut buf = vec![0u8; size];
        buf[0..2].copy_from_slice(b"BM");
        buf[2..6].copy_from_slice(&(size as u32).to_le_bytes());
        buf[10..14].copy_from_slice(&54u32.to_le_bytes());
        buf[14..18].copy_from_slice(&40u32.to_le_bytes());
        buf[18..22].copy_from_slice(&(w as i32).to_le_bytes());
        buf[22..26].copy_from_slice(&(h as i32).to_le_bytes());
        buf[26..28].copy_from_slice(&1u16.to_le_bytes());
        buf[28..30].copy_from_slice(&24u16.to_le_bytes());

        let ok = if fmt == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange || fmt == NV12_FULL_RANGE {
            let y_base = CVPixelBufferGetBaseAddressOfPlane(pb, 0);
            let y_pitch = CVPixelBufferGetBytesPerRowOfPlane(pb, 0);
            let uv_base = CVPixelBufferGetBaseAddressOfPlane(pb, 1);
            let uv_pitch = CVPixelBufferGetBytesPerRowOfPlane(pb, 1);
            let full = fmt == NV12_FULL_RANGE;
            if !y_base.is_null() && !uv_base.is_null() {
                for y in 0..h {
                    let ys = std::slice::from_raw_parts(y_base.add(y * 2 * y_pitch), fw);
                    let uvs = std::slice::from_raw_parts(uv_base.add(y * uv_pitch), w * 2);
                    let dst_off = 54 + (h - 1 - y) * stride;
                    let dst = &mut buf[dst_off..dst_off + w * 3];
                    for x in 0..w {
                        let yv = ys[x * 2] as i32;
                        let d = uvs[x * 2] as i32 - 128;
                        let e = uvs[x * 2 + 1] as i32 - 128;
                        let (r, g, b) = if full {
                            (
                                yv + ((359 * e + 128) >> 8),
                                yv - ((88 * d + 183 * e + 128) >> 8),
                                yv + ((454 * d + 128) >> 8),
                            )
                        } else {
                            let c = yv - 16;
                            (
                                (298 * c + 409 * e + 128) >> 8,
                                (298 * c - 100 * d - 208 * e + 128) >> 8,
                                (298 * c + 516 * d + 128) >> 8,
                            )
                        };
                        dst[x * 3] = b.clamp(0, 255) as u8;
                        dst[x * 3 + 1] = g.clamp(0, 255) as u8;
                        dst[x * 3 + 2] = r.clamp(0, 255) as u8;
                    }
                }
                true
            } else {
                false
            }
        } else {
            let base = CVPixelBufferGetBaseAddress(pb);
            let pitch = CVPixelBufferGetBytesPerRow(pb);
            if !base.is_null() {
                for y in 0..h {
                    let src = std::slice::from_raw_parts(base.add(y * 2 * pitch), fw * 4);
                    let dst_off = 54 + (h - 1 - y) * stride;
                    let dst = &mut buf[dst_off..dst_off + w * 3];
                    for x in 0..w {
                        dst[x * 3] = src[x * 8];
                        dst[x * 3 + 1] = src[x * 8 + 1];
                        dst[x * 3 + 2] = src[x * 8 + 2];
                    }
                }
                true
            } else {
                false
            }
        };
        CVPixelBufferUnlockBaseAddress(pb, 1);
        if !ok {
            bail!("the picture could not be read");
        }
        out = buf;
    }
    std::fs::write(path, out)?;
    Ok(())
}
