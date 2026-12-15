//! CPU H.264 for Linux desktop. One complete Annex B access unit per wire frame.
//! All FFmpeg struct layout and buffer ownership stay inside ffmpeg.c.

use std::{
    ffi::{CStr, c_char, c_int, c_void},
    ptr::{self, NonNull},
    slice,
};

use anyhow::{Result, anyhow, bail, ensure};

use crate::host::Frame;

unsafe extern "C" {
    fn rc_codec_open(out: *mut *mut c_void, w: i32, h: i32, fps: i32, bps: i32) -> c_int;
    fn rc_codec_free(c: *mut c_void);
    fn rc_codec_bitrate(c: *mut c_void, bps: i32);
    fn rc_codec_encode(
        c: *mut c_void, pixels: *const u8, w: i32, h: i32, stride: i32,
        force_idr: i32, bytes: *mut *const u8, key: *mut i32,
    ) -> c_int;
    fn rc_codec_decode(
        c: *mut c_void, bytes: *const u8, len: i32, w: *mut i32, h: *mut i32, full: *mut i32,
    ) -> c_int;
    fn rc_codec_copy(c: *mut c_void, y: *mut u8, u: *mut u8, v: *mut u8);
    fn rc_codec_has_x264() -> c_int;
    fn rc_codec_strerror(error: c_int, message: *mut c_char, len: usize) -> c_int;
}

fn check(operation: &str, status: i32) -> Result<i32> {
    if status < 0 {
        let mut message = [0; 128];
        // rc_codec_strerror writes a terminated string, including for unknown errors.
        let text = unsafe {
            rc_codec_strerror(status, message.as_mut_ptr(), message.len());
            CStr::from_ptr(message.as_ptr()).to_string_lossy()
        };
        bail!("FFmpeg {operation}: {text} ({status})");
    }
    Ok(status)
}

struct Handle(NonNull<c_void>);

// CPU codecs have no UI thread affinity. The handle is uniquely owned, never
// shared; all access to frames and packets is through &mut Encoder/Decoder.
unsafe impl Send for Handle {}

impl Handle {
    fn open(w: u32, h: u32, fps: u32, bps: u32) -> Result<Self> {
        let mut raw = ptr::null_mut();
        let status = unsafe { rc_codec_open(&mut raw, w as i32, h as i32, fps as i32, bps as i32) };
        check(if w == 0 { "open h264" } else { "open libx264" }, status)?;
        Ok(Self(NonNull::new(raw).expect("rc_codec_open returned success without a codec")))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { rc_codec_free(self.0.as_ptr()) }
    }
}

fn dimensions(w: u32, h: u32) -> Result<()> {
    ensure!((1..=8192).contains(&w) && (1..=8192).contains(&h) && w * h <= 8192 * 4320,
            "unsupported video dimensions {w}x{h}");
    Ok(())
}

fn bitrate(bps: u32) -> Result<i32> {
    ensure!((1000..=i32::MAX as u32).contains(&bps), "invalid H.264 bitrate: {bps} bps");
    Ok(bps as i32)
}

pub struct Encoded {
    pub data: Vec<u8>,
    pub key: bool,
}

pub struct Encoder {
    codec: Handle,
    force_idr: bool,
    padded: Vec<u8>,
}

impl Encoder {
    pub fn new(width: u32, height: u32, fps: u32, bps: u32) -> Result<Self> {
        dimensions(width, height)?;
        ensure!(width >= 16 && height >= 16 && (width | height) & 1 == 0, "H.264 requires even dimensions >= 16");
        ensure!((1..=240).contains(&fps), "invalid frame rate: {fps}");
        bitrate(bps)?;
        Ok(Self { codec: Handle::open(width, height, fps, bps)?, force_idr: true, padded: Vec::new() })
    }

    /// Change the ABR target on the next frame. Actual encoded sizes depend on content.
    pub fn set_bitrate(&mut self, bps: u32) -> Result<()> {
        unsafe { rc_codec_bitrate(self.codec.0.as_ptr(), bitrate(bps)?) };
        Ok(())
    }

    pub fn request_key(&mut self) {
        self.force_idr = true;
    }

    pub fn encode(&mut self, frame: &Frame) -> Result<Encoded> {
        let Frame { width, height, stride, bgra } = frame;
        dimensions(*width, *height)?;
        let row = *width as usize * 4;
        ensure!(*stride >= row && *stride <= i32::MAX as usize, "invalid BGRA stride");
        let end = (*height as usize - 1)
            .checked_mul(*stride)
            .and_then(|v| v.checked_add(row))
            .ok_or_else(|| anyhow!("BGRA frame dimensions overflow"))?;
        let padded_len = end.checked_add(16).ok_or_else(|| anyhow!("BGRA frame size overflow"))?;
        ensure!(end <= bgra.len(), "truncated BGRA frame");
        // swscale may read 16 bytes past the final row. Normal capture supplies
        // this padding; a tightly allocated input must never be read out of bounds.
        let pixels = if bgra.len() >= padded_len {
            bgra.as_ptr()
        } else {
            self.padded.clear();
            self.padded.extend_from_slice(&bgra[..end]);
            self.padded.resize(padded_len, 0);
            self.padded.as_ptr()
        };
        let mut bytes = ptr::null();
        let mut key = 0;
        let len = check("encode H.264", unsafe {
            rc_codec_encode(self.codec.0.as_ptr(), pixels, *width as i32, *height as i32,
                            *stride as i32, self.force_idr.into(), &mut bytes, &mut key)
        })?;
        ensure!(len > 0 && !bytes.is_null(), "empty H.264 packet");
        ensure!(!self.force_idr || key != 0, "encoder did not honor the IDR request");
        self.force_idr = false;
        // Packet storage belongs to the handle until the next encode or Drop.
        let data = unsafe { slice::from_raw_parts(bytes, len as usize) }.to_vec();
        Ok(Encoded { data, key: key != 0 })
    }
}

/// Tightly packed I420. FFmpeg's three source strides need not be equal.
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    pub full_range: bool,
}

pub struct Decoder {
    codec: Handle,
}

impl Decoder {
    pub fn new() -> Result<Self> {
        Ok(Self { codec: Handle::open(0, 0, 0, 0)? })
    }

    pub fn decode(&mut self, data: &[u8]) -> Result<Option<Picture>> {
        ensure!(!data.is_empty(), "empty H.264 access unit");
        let (mut w, mut h, mut full) = (0, 0, 0);
        let codec = self.codec.0.as_ptr();
        let status = unsafe {
            rc_codec_decode(codec, data.as_ptr(), data.len().try_into()?, &mut w, &mut h, &mut full)
        };
        if check("decode H.264", status)? == 0 {
            return Ok(None);
        }
        dimensions(w as u32, h as u32)?;
        let (width, height) = (w as u32, h as u32);
        let chroma = (width.div_ceil(2) * height.div_ceil(2)) as usize;
        let mut y = vec![0; (width * height) as usize];
        let mut u = vec![0; chroma];
        let mut v = vec![0; chroma];
        // Dimensions came from the same live AVFrame; copy before decoding again.
        unsafe { rc_codec_copy(codec, y.as_mut_ptr(), u.as_mut_ptr(), v.as_mut_ptr()) };
        Ok(Some(Picture { width, height, y, u, v, full_range: full != 0 }))
    }
}

/// A decoder-only distribution is usable as a viewer. An installed libx264
/// that cannot open or round-trip a keyframe is an error, not a skip.
pub(crate) fn selftest() -> Result<()> {
    let mut decoder = Decoder::new()?;
    if unsafe { rc_codec_has_x264() } == 0 {
        return Ok(());
    }
    let mut encoder = Encoder::new(64, 64, 30, 300_000)?;
    let frame = Frame { width: 64, height: 64, stride: 256, bgra: [0, 0, 255, 255].repeat(64 * 64) };
    let packet = encoder.encode(&frame)?;
    let picture = decoder.decode(&packet.data)?
        .ok_or_else(|| anyhow!("H.264 selftest: missing first picture"))?;
    ensure!(
        (picture.width, picture.height) == (64, 64)
            && !picture.full_range
            && [(&picture.y, 63), (&picture.u, 102), (&picture.v, 240)]
                .iter().all(|(plane, expected)| plane.iter().all(|value| value.abs_diff(*expected) <= 5)),
        "H.264 selftest: expected 64x64 limited-range BT.709 red"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn red(width: u32, height: u32, stride: usize) -> Frame {
        let mut bgra = vec![0; height as usize * stride];
        for row in bgra.chunks_exact_mut(stride) {
            for pixel in row[..width as usize * 4].chunks_exact_mut(4) {
                pixel.copy_from_slice(&[0, 0, 255, 255]);
            }
        }
        Frame { width, height, stride, bgra }
    }

    fn check_idr(packet: &Encoded) {
        assert!(packet.key);
        let nals: Vec<_> = packet.data.windows(4).filter(|w| w[..3] == [0, 0, 1]).map(|w| w[3] & 31).collect();
        assert!(nals.contains(&7) && nals.contains(&8) && nals.contains(&5), "SPS/PPS/IDR missing: {nals:?}");
    }

    #[test]
    fn annex_b_low_delay_strides_recovery_and_resize() -> Result<()> {
        let mut enc = Encoder::new(130, 74, 30, 800_000)?;
        let mut dec = Decoder::new()?;
        let frame = red(130, 74, 130 * 4 + 12);
        let first = enc.encode(&frame)?;
        check_idr(&first);
        let p = dec.decode(&first.data)?.expect("the first frame must not be delayed");
        assert_eq!((p.width, p.height, p.full_range), (130, 74, false));
        assert_eq!((p.y.len(), p.u.len(), p.v.len()), (130 * 74, 65 * 37, 65 * 37));
        for (plane, value) in [(&p.y, 63), (&p.u, 102), (&p.v, 240)] {
            assert!(plane.iter().all(|x| x.abs_diff(value) <= 5), "expected limited BT.709 red");
        }
        let next = enc.encode(&frame)?;
        assert!(!next.key);
        assert!(dec.decode(&next.data)?.is_some());
        enc.set_bitrate(350_000)?;
        enc.request_key();
        let recovery = enc.encode(&red(260, 148, 260 * 4))?;
        check_idr(&recovery);
        assert!(Decoder::new()?.decode(&recovery.data)?.is_some());
        let resized = Encoder::new(160, 90, 30, 600_000)?.encode(&frame)?;
        check_idr(&resized);
        let p = dec.decode(&resized.data)?.expect("fresh SPS must reconfigure the decoder");
        assert_eq!((p.width, p.height), (160, 90));
        Ok(())
    }

    #[test]
    fn bitrate_changes_take_effect_on_the_same_encoder() -> Result<()> {
        // Busy video makes both ABR targets reachable; allow time for VBV to settle.
        let mut input = red(320, 180, 320 * 4);
        input.bgra.extend([0; 16]);
        let mut enc = Encoder::new(320, 180, 30, 3_500_000)?;
        let mut seed = 123u32;
        let mut sizes = [0; 3];
        for (size, bps) in sizes.iter_mut().zip([3_500_000, 650_000, 3_500_000]) {
            enc.set_bitrate(bps)?;
            for n in 0..90 {
                for pixel in input.bgra[..320 * 180 * 4].chunks_exact_mut(4) {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    pixel.copy_from_slice(&seed.to_le_bytes());
                }
                let packet = enc.encode(&input)?;
                if n >= 60 {
                    *size += packet.data.len();
                }
            }
        }
        assert!(sizes[1] * 2 < sizes[0].min(sizes[2]), "ABR targets not reflected in output: {sizes:?}");
        Ok(())
    }

    #[test]
    fn rejects_invalid_input_before_native_access() -> Result<()> {
        assert!(Encoder::new(63, 64, 30, 300_000).is_err());
        let mut enc = Encoder::new(64, 64, 30, 300_000)?;
        assert!(enc.set_bitrate(0).is_err());
        let mut input = red(64, 64, 256);
        input.bgra.pop();
        assert!(enc.encode(&input).is_err());
        input.stride = 250;
        assert!(enc.encode(&input).is_err());
        assert!(Decoder::new()?.decode(&[]).is_err());
        Ok(())
    }
}

