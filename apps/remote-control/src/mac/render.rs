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
        CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight, CVPixelBufferGetWidth,
        CVPixelBufferLockBaseAddress, CVPixelBufferUnlockBaseAddress, VTIsHardwareDecodeSupported,
        kCMVideoCodecType_HEVC,
    },
    macviewer::{Handle, ShowResult},
    proto::CAN_HEVC,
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

/// Returns the index of the latest keyframe in `batch` (or `0` when none), so
/// decoding skips older superseded frames and avoids spurious keyframe requests
/// when a keyframe is already queued behind earlier delta frames.
fn decode_batch_start(batch: &[Delivered]) -> usize {
    batch.iter().rposition(|f| f.header.key).unwrap_or(0)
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

/// Decodes every frame and shows the newest, until the session ends.
pub fn render_loop(sh: &Shared, frames: Arc<FrameQueue>, win: Handle) -> Result<()> {
    let mut dec = crate::macdecode::Decoder::default();
    let mut last_key_req: Option<Instant> = None;
    let mut last_shown: Option<Instant> = None;
    let wait = idle_wait(std::env::args_os().skip(1));
    // Shared viewer setup installs a Windows-style cursor callback. AppKit
    // consumes cursor changes on its own; do not wake or retain our frame queue.
    crate::window::set_cursor_wake(Arc::new(|| {}));
    while !sh.quit.load(Ordering::Acquire) {
        // Frame arrival and queue close both notify, including a close before join.
        let Some(batch) = frames.take_wait(wait) else { break };
        if sh.quit.load(Ordering::Acquire) { break; }
        autoreleasepool(|_| {
            let start = decode_batch_start(&batch);
            let mut newest = None;
            for f in batch.into_iter().skip(start) {
                let t0 = Instant::now();
                match dec.decode(&f.data, f.header.hevc, f.header.key) {
                    Ok(Some(pic)) => {
                        crate::trace::mark(f.frame, "decoded", None);
                        let mut rs = sh.render.lock().unwrap();
                        rs.decoded += 1;
                        rs.decode_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                        newest = Some((pic, f));
                    }
                    Ok(None) => maybe_request_key(sh, &mut last_key_req, Instant::now()),
                    Err(e) => {
                        log!("decode: {e:#}");
                        sh.render.lock().unwrap().errors += 1;
                        dec = crate::macdecode::Decoder::default();
                        maybe_request_key(sh, &mut last_key_req, Instant::now());
                    }
                }
            }
            if let Some((pic, f)) = newest {
                let size = (f.header.width as u32, f.header.height as u32);
                let result = win.show(pic);
                if result != ShowResult::Skipped {
                    crate::window::set_stream(size);
                }
                if result == ShowResult::Presented {
                    crate::trace::mark(f.frame, "shown", None);
                    let mut rs = sh.render.lock().unwrap();
                    rs.presented += 1;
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
            if let Some((path, pic)) = take_ready_shot(&sh.shot, || win.shown_picture()) {
                let r = save_bmp(&pic, &path);
                log!("shot {}: {r:?}", path.display());
            }
        });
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
            data: bytes::Bytes::new(), complete_at: Instant::now(), frame: 7,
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
}

/// Saves a decoded (BGRA) picture as a 24-bit BMP, every other pixel.
fn save_bmp(pic: &Picture, path: &Path) -> Result<()> {
    let pb = pic.pixel_buffer();
    let mut rows: Vec<Vec<u8>> = Vec::new();
    let (w, h);
    unsafe {
        if CVPixelBufferLockBaseAddress(pb, 1) != 0 {
            bail!("the picture could not be read");
        }
        let base = CVPixelBufferGetBaseAddress(pb);
        let pitch = CVPixelBufferGetBytesPerRow(pb);
        let (fw, fh) = (CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb));
        (w, h) = (fw / 2, fh / 2);
        if !base.is_null() {
            for y in 0..h {
                let src = std::slice::from_raw_parts(base.add(y * 2 * pitch), fw * 4);
                rows.push((0..w).flat_map(|x| [src[x * 8], src[x * 8 + 1], src[x * 8 + 2]]).collect());
            }
        }
        CVPixelBufferUnlockBaseAddress(pb, 1);
    }
    if rows.len() != h || w == 0 {
        bail!("the picture could not be read");
    }
    let stride = (w * 3).div_ceil(4) * 4;
    let size = 54 + stride * h;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(w as i32).to_le_bytes());
    out.extend_from_slice(&(h as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0u8; 24]);
    for row in rows.iter().rev() {
        out.extend_from_slice(row);
        out.resize(out.len() + stride - row.len(), 0);
    }
    std::fs::write(path, out)?;
    Ok(())
}
