//! macOS: H.264 / HEVC with VideoToolbox (the Mac's hardware encoder). It
//! takes the NV12 pictures ScreenCaptureKit hands over as they are (IOSurface,
//! no copy) and gives Annex B with the parameter sets in front of key frames,
//! as the Windows encoders do, so every viewer decodes it unchanged.
//!
//! Low-latency rate control (macOS 11.3+): one frame in, one frame out, no
//! frame reordering, the bitrate follows `set_bitrate` from the next frame.

#![allow(dead_code)]

use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{Arc, Condvar, LazyLock, Mutex},
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, bail};

use crate::{
    log,
    macmedia::*,
    mf::Codec,
};

pub struct Encoded {
    /// Annex B, with the parameter sets in front of key frames.
    pub data: Vec<u8>,
    pub key: bool,
    /// The quantiser the encoder reports for this frame, if it does.
    pub qp: Option<u32>,
    /// Zero bytes the encoder padded the frame with, already removed.
    pub padding: usize,
}

/// Settings that can be tried per machine (same fields as on Windows; most
/// only mean something to the Windows encoders).
#[derive(Clone, Copy, Debug)]
pub struct EncOptions {
    pub codec: Codec,
    pub speed: Option<u32>,
    pub vbv_frames: Option<f64>,
    pub layers_hint: bool,
    pub scenario_hint: bool,
    pub yuv444: bool,
    pub allow_untrusted_hevc: bool,
}

impl Default for EncOptions {
    fn default() -> Self {
        EncOptions {
            codec: Codec::H264,
            speed: None,
            vbv_frames: None,
            layers_hint: true,
            scenario_hint: true,
            yuv444: false,
            allow_untrusted_hevc: false,
        }
    }
}

/// The name of the encoder that would be used for `codec`, if this Mac has one.
pub fn encoder_name(codec: Codec) -> Option<String> {
    static SEEN: Mutex<Vec<(Codec, Option<String>)>> = Mutex::new(Vec::new());
    if let Some((_, n)) = SEEN.lock().unwrap().iter().find(|(c, _)| *c == codec) {
        return n.clone();
    }
    let n = Encoder::new(640, 360, 30, 2_000_000, EncOptions { codec, ..Default::default() }).ok().map(|e| e.name.clone());
    SEEN.lock().unwrap().push((codec, n.clone()));
    n
}

enum Out {
    Frame(Encoded),
    Dropped,
    Failed(OSStatus),
}

struct FrameSlot {
    id: usize,
    out: Option<(Instant, Out)>,
}

struct Sink {
    codec: Codec,
    // Only encode(&mut self) registers a waiter. IDs are never reused within a session.
    slot: Mutex<Option<FrameSlot>>,
    changed: Condvar,
}

impl Sink {
    fn new(codec: Codec) -> Self {
        Self { codec, slot: Mutex::new(None), changed: Condvar::new() }
    }

    fn begin(&self, id: usize) {
        *self.slot.lock().unwrap() = Some(FrameSlot { id, out: None });
    }

    fn cancel(&self) {
        *self.slot.lock().unwrap() = None;
    }

    fn finish(&self, id: usize, out: Out) {
        let mut slot = self.slot.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(frame) = slot.as_mut()
            && frame.id == id && frame.out.is_none()
        {
            frame.out = Some((Instant::now(), out));
            self.changed.notify_one();
        }
    }

    fn wait(&self, id: usize, started: Instant, timeout: Duration) -> Option<Out> {
        let slot = self.slot.lock().unwrap();
        let remaining = timeout.saturating_sub(started.elapsed());
        let (mut slot, _) = self.changed.wait_timeout_while(slot, remaining, |s| {
            s.as_ref().is_some_and(|frame| frame.id == id && frame.out.is_none())
        }).unwrap();
        // A late callback may win the mutex after the timer fires. Check when it
        // actually published, and disarm even on timeout.
        if slot.as_ref().is_some_and(|frame| frame.id == id) {
            let (at, out) = slot.take()?.out?;
            (at.saturating_duration_since(started) <= timeout).then_some(out)
        } else {
            None
        }
    }
}

// VT echoes an opaque session ID, not borrowed Rust storage. Even a callback racing
// teardown either owns its own Arc or finds no entry. IDs are never recycled.
#[derive(Default)]
struct CallbackRegistry {
    last_id: usize,
    sinks: HashMap<usize, Arc<Sink>>,
}

static CALLBACKS: LazyLock<Mutex<CallbackRegistry>> = LazyLock::new(Default::default);

struct CallbackSink {
    id: usize,
    inner: Arc<Sink>,
}

impl CallbackSink {
    fn register(codec: Codec) -> Result<Self> {
        let inner = Arc::new(Sink::new(codec));
        let mut registry = CALLBACKS.lock().unwrap_or_else(|p| p.into_inner());
        let id = registry.last_id.checked_add(1).ok_or_else(|| anyhow!("VideoToolbox session ID exhausted"))?;
        registry.last_id = id;
        registry.sinks.insert(id, inner.clone());
        Ok(Self { id, inner })
    }

    fn lookup(id: usize) -> Option<Arc<Sink>> {
        CALLBACKS.lock().unwrap_or_else(|p| p.into_inner()).sinks.get(&id).cloned()
    }
}

impl Drop for CallbackSink {
    fn drop(&mut self) {
        CALLBACKS.lock().unwrap_or_else(|p| p.into_inner()).sinks.remove(&self.id);
    }
}

pub struct Encoder {
    session: VTCompressionSessionRef,
    sink: CallbackSink,
    frame_id: usize,
    skip_drain: bool,
    flush_each_frame: bool,
    pub name: String,
    pub format: Codec,
    pub hardware: bool,
    pub bitrate: u32,
    pub yuv444: bool,
    /// VideoToolbox follows rate changes without a key frame.
    pub rekeys_on_rate_change: bool,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    start: Instant,
    last_pts: i64,
    force_key: bool,
}

unsafe impl Send for Encoder {}

unsafe extern "C" fn on_frame(refcon: *mut c_void, frame: *mut c_void, status: OSStatus, flags: u32, sb: CMSampleBufferRef) {
    let Some(sink) = CallbackSink::lookup(refcon.addr()) else { return; };
    let out = if status != 0 {
        Out::Failed(status)
    } else if sb.is_null() || flags & kVTEncodeInfo_FrameDropped != 0 {
        Out::Dropped
    } else {
        match unsafe { annex_b(sb, sink.codec) } {
            Some(e) => Out::Frame(e),
            None => Out::Failed(-1),
        }
    };
    sink.finish(frame.addr(), out);
}

/// Whether the sample is a key frame (no `NotSync` attachment).
unsafe fn is_key(sb: CMSampleBufferRef) -> bool {
    unsafe {
        let arr = CMSampleBufferGetSampleAttachmentsArray(sb, false);
        if arr.is_null() || CFArrayGetCount(arr) == 0 {
            return true;
        }
        let d = CFArrayGetValueAtIndex(arr, 0);
        if d.is_null() {
            return true;
        }
        let v = CFDictionaryGetValue(d, kCMSampleAttachmentKey_NotSync);
        v.is_null() || !CFBooleanGetValue(v)
    }
}

/// The parameter sets (VPS, SPS, PPS) of the stream, each with a start code.
unsafe fn parameter_sets(desc: CMFormatDescriptionRef, codec: Codec, out: &mut Vec<u8>) -> bool {
    let get = |i: usize, p: &mut *const u8, size: &mut usize, count: &mut usize| unsafe {
        let mut hdr = 0i32;
        match codec {
            Codec::H264 => CMVideoFormatDescriptionGetH264ParameterSetAtIndex(desc, i, p, size, count, &mut hdr),
            Codec::Hevc => CMVideoFormatDescriptionGetHEVCParameterSetAtIndex(desc, i, p, size, count, &mut hdr),
        }
    };
    let (mut p, mut size, mut count) = (std::ptr::null(), 0usize, 0usize);
    if get(0, &mut p, &mut size, &mut count) != 0 {
        return false;
    }
    for i in 0..count {
        if get(i, &mut p, &mut size, &mut 0) != 0 || p.is_null() {
            return false;
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(p, size) });
    }
    true
}

/// The encoded sample (4-byte lengths in front of each NAL unit) as Annex B.
unsafe fn annex_b(sb: CMSampleBufferRef, codec: Codec) -> Option<Encoded> {
    unsafe {
        let key = is_key(sb);
        let bb = CMSampleBufferGetDataBuffer(sb);
        if bb.is_null() {
            return None;
        }
        let len = CMBlockBufferGetDataLength(bb);
        let mut data = Vec::with_capacity(len + if key { 128 } else { 0 });
        if key {
            let desc = CMSampleBufferGetFormatDescription(sb);
            if desc.is_null() || !parameter_sets(desc, codec, &mut data) {
                return None;
            }
        }
        let body_start = data.len();
        data.reserve(len);
        if len > 0 {
            let dst = data.spare_capacity_mut().as_mut_ptr() as *mut c_void;
            if CMBlockBufferCopyDataBytes(bb, 0, len, dst) != 0 {
                return None;
            }
            data.set_len(body_start + len);
        }
        let end = data.len();
        let mut read = body_start;
        let mut write = body_start;
        while read + 4 <= end {
            let n = u32::from_be_bytes([data[read], data[read + 1], data[read + 2], data[read + 3]]) as usize;
            let nal_start = read + 4;
            if n == 0 || n > end - nal_start {
                break;
            }
            let nal_end = nal_start + n;
            // SEI from VideoToolbox are not needed by any viewer.
            let t = codec.nal_type(data[nal_start]);
            let is_sei = match codec {
                Codec::H264 => t == 6,
                Codec::Hevc => t == 39 || t == 40,
            };
            read = nal_end;
            if is_sei {
                continue;
            }
            data[write..write + 4].copy_from_slice(&[0, 0, 0, 1]);
            if write == nal_start - 4 {
                write = nal_end;
            } else {
                data.copy_within(nal_start..nal_end, write + 4);
                write += 4 + n;
            }
        }
        data.truncate(write);
        Some(Encoded { data, key, qp: None, padding: 0 })
    }
}

/// `kCVPixelFormatType_32BGRA`: what ScreenCaptureKit hands over for 4:4:4.
pub const PIXEL_BGRA: u32 = u32::from_be_bytes(*b"BGRA");

/// `chroma_format_idc` of the HEVC SPS in an Annex B key frame (1: 4:2:0,
/// 3: 4:4:4). The encoder's read-back of its profile is not to be trusted;
/// what it wrote is.
pub fn hevc_chroma_format(annexb: &[u8]) -> Option<u32> {
    let sps = crate::mf::nal_units(annexb).find(|n| n.len() > 2 && (n[0] >> 1) & 0x3F == 33)?;
    // Without emulation prevention bytes (00 00 03 -> 00 00).
    let mut rbsp = Vec::with_capacity(sps.len());
    let mut zeros = 0;
    for &b in &sps[2..] {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        rbsp.push(b);
    }
    let mut bits = Bits { data: &rbsp, pos: 0 };
    bits.skip(4); // sps_video_parameter_set_id
    let sub_layers = bits.read(3)? as usize; // sps_max_sub_layers_minus1
    bits.skip(1); // sps_temporal_id_nesting_flag
    // profile_tier_level: 88 bits of general profile, 8 of level, then the sub-layers.
    bits.skip(96);
    let mut sub_profile = [false; 8];
    let mut sub_level = [false; 8];
    for i in 0..sub_layers {
        sub_profile[i] = bits.read(1)? == 1;
        sub_level[i] = bits.read(1)? == 1;
    }
    if sub_layers > 0 {
        bits.skip(2 * (8 - sub_layers));
    }
    for i in 0..sub_layers {
        bits.skip(if sub_profile[i] { 88 } else { 0 } + if sub_level[i] { 8 } else { 0 });
    }
    bits.ue()?; // sps_seq_parameter_set_id
    bits.ue()
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn skip(&mut self, n: usize) {
        self.pos += n;
    }

    fn read(&mut self, n: usize) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            let byte = *self.data.get(self.pos / 8)?;
            v = (v << 1) | ((byte >> (7 - self.pos % 8)) & 1) as u32;
            self.pos += 1;
        }
        Some(v)
    }

    /// Exp-Golomb.
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.read(1)? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.read(zeros)?)
    }
}

fn check(st: OSStatus, what: &str) -> Result<()> {
    if st != 0 { Err(anyhow!("{what}: OSStatus {st}")) } else { Ok(()) }
}

/// VideoToolbox H.264 AutoLevel tops out at Level 5.2 (2,073,600 macroblocks/s).
/// Setting `ExpectedFrameRate` above that passes `PrepareToEncodeFrames` but
/// fails the first frame with `kVTParameterErr` (-12902).
pub fn h264_max_fps(width: u32, height: u32) -> u32 {
    const H264_L52_MAX_MBPS: u64 = 2_073_600;
    let mbs = u64::from(width.max(1).div_ceil(16)) * u64::from(height.max(1).div_ceil(16));
    (H264_L52_MAX_MBPS / mbs.max(1)).max(1) as u32
}

// Optional properties vary by encoder. Preserve fallback behavior, but name every refusal.
macro_rules! set_property {
    ($session:expr, $key:ident, $value:expr) => {{
        let status = VTSessionSetProperty($session, $key, $value);
        if status != 0 {
            log!("VideoToolbox: {} refused (OSStatus {})", stringify!($key), status);
        }
        status
    }};
}

impl Encoder {
    /// An encoder for `width` x `height` NV12 pictures at up to `fps`; with
    /// `opts.yuv444`, BGRA pictures in, HEVC 4:4:4 out.
    pub fn new(width: u32, height: u32, fps: u32, bitrate: u32, opts: EncOptions) -> Result<Encoder> {
        if opts.yuv444 {
            // Only the hardware encoder without low-latency rate control makes
            // 4:4:4 from BGRA (the low-latency one quietly makes 4:2:0 of it),
            // and there is no software 4:4:4 encoder.
            if opts.codec != Codec::Hevc {
                bail!("4:4:4 is HEVC only");
            }
            return Self::try_new(width, height, fps, bitrate, Codec::Hevc, false, true, true);
        }
        let mut last = anyhow!("no encoder");
        // Hardware with low-latency rate control, then hardware; allow software
        // fallback only for H.264 (software HEVC is far too slow for interactive desktop).
        let modes: &[(bool, bool)] = match opts.codec {
            Codec::Hevc => &[(true, true), (false, true)],
            Codec::H264 => &[(true, true), (false, true), (false, false)],
        };
        for &(low_latency, hw_only) in modes {
            match Self::try_new(width, height, fps, bitrate, opts.codec, low_latency, hw_only, false) {
                Ok(e) => return Ok(e),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    #[allow(clippy::too_many_arguments)]
    fn try_new(
        width: u32,
        height: u32,
        fps: u32,
        bitrate: u32,
        codec: Codec,
        low_latency: bool,
        hw_only: bool,
        yuv444: bool,
    ) -> Result<Encoder> {
        let spec = Dict::new();
        unsafe {
            if low_latency {
                spec.set(kVTVideoEncoderSpecification_EnableLowLatencyRateControl, cf_bool(true));
            }
            if hw_only {
                spec.set(kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder, cf_bool(true));
            } else {
                spec.set(kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder, cf_bool(true));
            }
        }
        let attrs = Dict::new();
        let fmt = cf_i32(if yuv444 { PIXEL_BGRA } else { kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange } as i32);
        let (w, h) = (cf_i32(width as i32), cf_i32(height as i32));
        unsafe {
            attrs.set(kCVPixelBufferPixelFormatTypeKey, fmt.ptr());
            attrs.set(kCVPixelBufferWidthKey, w.ptr());
            attrs.set(kCVPixelBufferHeightKey, h.ptr());
        }
        let sink = CallbackSink::register(codec)?;
        let mut session: VTCompressionSessionRef = std::ptr::null_mut();
        let codec_type = match codec {
            Codec::H264 => kCMVideoCodecType_H264,
            Codec::Hevc => kCMVideoCodecType_HEVC,
        };
        let st = unsafe {
            VTCompressionSessionCreate(
                std::ptr::null(),
                width as i32,
                height as i32,
                codec_type,
                spec.ptr(),
                attrs.ptr(),
                std::ptr::null(),
                Some(on_frame),
                std::ptr::without_provenance_mut(sink.id),
                &mut session,
            )
        };
        if st != 0 || session.is_null() {
            bail!(
                "VideoToolbox {} {}x{}{}: OSStatus {st}",
                codec.name(),
                width,
                height,
                if low_latency { " (low latency)" } else { "" }
            );
        }
        let fps = if codec == Codec::H264 {
            let cap = if hw_only {
                h264_max_fps(width, height)
            } else {
                h264_max_fps(width, height).min(60)
            };
            fps.min(cap)
        } else {
            fps
        }
        .max(1);
        let mut e = Encoder {
            session,
            sink,
            frame_id: 0,
            skip_drain: false,
            flush_each_frame: false,
            name: String::new(),
            format: codec,
            hardware: false,
            bitrate,
            yuv444,
            rekeys_on_rate_change: false,
            width,
            height,
            fps,
            start: Instant::now(),
            last_pts: -1,
            force_key: true,
        };
        unsafe {
            set_property!(session, kVTCompressionPropertyKey_RealTime, cf_bool(true));
            set_property!(session, kVTCompressionPropertyKey_AllowFrameReordering, cf_bool(false));
            let profile = match (codec, hw_only) {
                (Codec::H264, false) => kVTProfileLevel_H264_Baseline_AutoLevel,
                (Codec::H264, true) => kVTProfileLevel_H264_High_AutoLevel,
                (Codec::Hevc, _) => kVTProfileLevel_HEVC_Main_AutoLevel,
            };
            if yuv444 {
                // Exported by VideoToolbox but not in its headers: named by its value.
                let main444 = Cf(crate::macsys::cf_string("HEVC_Main444_AutoLevel") as CFTypeRef);
                let st = set_property!(session, kVTCompressionPropertyKey_ProfileLevel, main444.ptr());
                if st != 0 {
                    // `e` lets go of the session.
                    bail!("VideoToolbox HEVC 4:4:4 profile refused: OSStatus {st}");
                }
            } else if set_property!(session, kVTCompressionPropertyKey_ProfileLevel, profile) != 0 && codec == Codec::H264 {
                set_property!(session, kVTCompressionPropertyKey_ProfileLevel, kVTProfileLevel_H264_Main_AutoLevel);
            }
            // Key frames only when asked for (a new viewer, a lost frame).
            let big = cf_i32(i32::MAX);
            set_property!(session, kVTCompressionPropertyKey_MaxKeyFrameInterval, big.ptr());
            let secs = cf_f64(1e7);
            set_property!(session, kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration, secs.ptr());
            let ef = cf_i32(e.fps as i32);
            set_property!(session, kVTCompressionPropertyKey_ExpectedFrameRate, ef.ptr());
            if !low_latency {
                let zero = cf_i32(0);
                if set_property!(session, kVTCompressionPropertyKey_MaxFrameDelayCount, zero.ptr()) != 0 {
                    e.flush_each_frame = true;
                }
            }
            set_property!(session, kVTCompressionPropertyKey_ColorPrimaries, kCVImageBufferColorPrimaries_ITU_R_709_2);
            set_property!(session, kVTCompressionPropertyKey_TransferFunction, kCVImageBufferTransferFunction_ITU_R_709_2);
            set_property!(session, kVTCompressionPropertyKey_YCbCrMatrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2);
            if (hw_only && e.fps > 60) || yuv444 {
                set_property!(session, kVTCompressionPropertyKey_PrioritizeEncodingSpeedOverQuality, cf_bool(true));
            }
        }
        e.apply_bitrate(bitrate);
        check(unsafe { VTCompressionSessionPrepareToEncodeFrames(session) }, "VTCompressionSessionPrepareToEncodeFrames")?;
        let hw = unsafe {
            let mut v: CFTypeRef = std::ptr::null();
            let st = VTSessionCopyProperty(session, kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder, std::ptr::null(), &mut v);
            let hw = st == 0 && !v.is_null() && CFBooleanGetValue(v);
            if !v.is_null() {
                CFRelease(v);
            }
            // The low-latency encoder does not answer the question; it is hardware only.
            hw || hw_only
        };
        e.hardware = hw;
        e.name = format!(
            "VideoToolbox {}{}{}{}",
            codec.name(),
            if yuv444 { " 4:4:4" } else { "" },
            if hw { "" } else { " (software)" },
            if low_latency || yuv444 { "" } else { " (no low-latency mode)" }
        );
        Ok(e)
    }

    fn apply_bitrate(&mut self, bps: u32) {
        let bps = bps.max(100_000);
        unsafe {
            let avg = cf_i64(bps as i64);
            let st = VTSessionSetProperty(self.session, kVTCompressionPropertyKey_AverageBitRate, avg.ptr());
            if st != 0 {
                log!("VideoToolbox: bitrate {:.1} Mbps refused ({st})", bps as f64 / 1e6);
                return;
            }
            // At most 1.5x the rate over any half second, so a busy picture
            // cannot fill the link for long.
            let bytes = cf_i64((bps as f64 / 8.0 * 0.75) as i64);
            let secs = cf_f64(0.5);
            let limits = cf_array(&[bytes.ptr(), secs.ptr()]);
            set_property!(self.session, kVTCompressionPropertyKey_DataRateLimits, limits.ptr());
        }
        self.bitrate = bps;
    }

    pub fn set_bitrate(&mut self, bps: u32) {
        if bps != self.bitrate {
            self.apply_bitrate(bps);
        }
    }

    pub fn set_fps(&mut self, fps: u32) -> u32 {
        let clamped = if self.format == Codec::H264 {
            let cap = if self.hardware {
                h264_max_fps(self.width, self.height)
            } else {
                h264_max_fps(self.width, self.height).min(60)
            };
            fps.min(cap)
        } else {
            fps
        }
        .max(1);
        if clamped != self.fps {
            self.fps = clamped;
            unsafe {
                let ef = cf_i32(clamped as i32);
                set_property!(self.session, kVTCompressionPropertyKey_ExpectedFrameRate, ef.ptr());
            }
        }
        self.fps
    }

    pub fn request_key(&mut self) {
        self.force_key = true;
    }

    pub fn max_bitrate(&self) -> Option<u32> {
        None
    }

    pub fn preferred_input_size(&self) -> Option<(u32, u32)> {
        None
    }

    pub fn is_qsv(&self) -> bool {
        false
    }

    pub fn has_pending_output(&self) -> bool {
        false
    }

    /// Encodes one NV12 picture (`CVPixelBufferRef`) and waits for it.
    pub fn encode(&mut self, pixels: CVPixelBufferRef, timeout: Duration) -> Result<Option<Encoded>> {
        let mut pts = self.start.elapsed().as_micros() as i64;
        if pts <= self.last_pts {
            pts = self.last_pts + 1;
        }
        self.last_pts = pts;
        let pts = CMTime::new(pts, 1_000_000);
        let props = self.force_key.then(|| {
            let d = Dict::new();
            unsafe { d.set(kVTEncodeFrameOptionKey_ForceKeyFrame, cf_bool(true)) };
            d
        });
        let mut info = 0u32;
        self.frame_id = self.frame_id.checked_add(1).ok_or_else(|| anyhow!("VideoToolbox frame ID exhausted"))?;
        let id = self.frame_id;
        self.sink.inner.begin(id); // VideoToolbox may call back before EncodeFrame returns.
        let t0 = Instant::now();
        let st = unsafe {
            VTCompressionSessionEncodeFrame(
                self.session,
                pixels,
                pts,
                CMTime::invalid(),
                props.as_ref().map_or(std::ptr::null(), |d| d.ptr()),
                // An opaque integer echoed by VT, not a pointer to per-frame storage.
                std::ptr::without_provenance_mut(id),
                &mut info,
            )
        };
        if st != 0 {
            self.sink.inner.cancel();
            self.force_key = true;
            return Err(anyhow!("VTCompressionSessionEncodeFrame: OSStatus {st}"));
        }
        if info & kVTEncodeInfo_FrameDropped != 0 {
            self.sink.inner.finish(id, Out::Dropped);
        } else if self.flush_each_frame {
            // Software VideoToolbox refuses MaxFrameDelayCount=0 and otherwise buffers frame 1 indefinitely.
            let flush_st = unsafe { VTCompressionSessionCompleteFrames(self.session, pts) };
            if flush_st != 0 {
                log!("VideoToolbox: CompleteFrames frame {id} failed (OSStatus {flush_st})");
            }
        }
        match self.sink.inner.wait(id, t0, timeout) {
            Some(Out::Frame(e)) => {
                if e.key { self.force_key = false; }
                Ok(Some(e))
            }
            Some(Out::Dropped) => Ok(None),
            Some(Out::Failed(st)) => {
                self.force_key = true;
                bail!("VideoToolbox could not encode frame {id} (OSStatus {st})")
            }
            None => {
                self.force_key = true;
                self.skip_drain = true;
                bail!("VideoToolbox frame {id} timed out after {} ms", t0.elapsed().as_millis())
            }
        }
    }

    pub fn poll_output(&mut self, _timeout: Duration) -> Result<Option<Encoded>> {
        Ok(None)
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            // A timed-out frame may never complete. Discard rather than waiting again in Drop.
            if !self.skip_drain {
                VTCompressionSessionCompleteFrames(self.session, CMTime::invalid());
            }
            // Dropping the registration after teardown also retires its opaque ID.
            VTCompressionSessionInvalidate(self.session);
            CFRelease(self.session as CFTypeRef);
        }
    }
}

/// A CVPixelBuffer (NV12, IOSurface-backed) owned by Rust: for tests and the
/// still picture after a resize.
pub struct PixelBuffer(pub CVPixelBufferRef);

unsafe impl Send for PixelBuffer {}

impl PixelBuffer {
    pub fn nv12(width: u32, height: u32) -> Result<PixelBuffer> {
        let attrs = Dict::new();
        let io = Dict::new();
        unsafe { attrs.set(kCVPixelBufferIOSurfacePropertiesKey, io.ptr()) };
        let mut pb: CVPixelBufferRef = std::ptr::null_mut();
        let st = unsafe {
            CVPixelBufferCreate(
                std::ptr::null(),
                width as usize,
                height as usize,
                kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                attrs.ptr(),
                &mut pb,
            )
        };
        if st != 0 || pb.is_null() {
            bail!("CVPixelBufferCreate {width}x{height}: {st}");
        }
        Ok(PixelBuffer(pb))
    }

    /// Fills the picture: `f(x, y) -> (Y, U, V)` (video range).
    pub fn fill(&self, f: impl Fn(u32, u32) -> (u8, u8, u8)) {
        unsafe {
            CVPixelBufferLockBaseAddress(self.0, 0);
            let (w, h) = (CVPixelBufferGetWidth(self.0), CVPixelBufferGetHeight(self.0));
            let y = CVPixelBufferGetBaseAddressOfPlane(self.0, 0);
            let ys = CVPixelBufferGetBytesPerRowOfPlane(self.0, 0);
            let uv = CVPixelBufferGetBaseAddressOfPlane(self.0, 1);
            let uvs = CVPixelBufferGetBytesPerRowOfPlane(self.0, 1);
            for row in 0..h {
                for col in 0..w {
                    let (yy, u, v) = f(col as u32, row as u32);
                    *y.add(row * ys + col) = yy;
                    if row % 2 == 0 && col % 2 == 0 {
                        *uv.add(row / 2 * uvs + col) = u;
                        *uv.add(row / 2 * uvs + col + 1) = v;
                    }
                }
            }
            CVPixelBufferUnlockBaseAddress(self.0, 0);
        }
    }
}

impl Drop for PixelBuffer {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0 as CFTypeRef) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_before_wait_keeps_the_first_matching_result() {
        let sink = Sink::new(Codec::H264);
        sink.begin(7);
        sink.finish(8, Out::Failed(-9));
        sink.finish(7, Out::Frame(Encoded { data: vec![42], key: true, qp: None, padding: 0 }));
        sink.finish(7, Out::Dropped);
        assert!(matches!(sink.wait(7, Instant::now(), Duration::ZERO), Some(Out::Frame(e)) if e.data == [42] && e.key));
        sink.begin(8);
        sink.finish(8, Out::Dropped);
        assert!(matches!(sink.wait(8, Instant::now(), Duration::ZERO), Some(Out::Dropped)));
    }

    #[test]
    fn timeout_cancel_and_reordered_callbacks_do_not_cross_frames() {
        let sink = Sink::new(Codec::H264);
        sink.begin(1);
        let t0 = Instant::now();
        assert!(sink.wait(1, t0, Duration::from_millis(5)).is_none());
        assert!(t0.elapsed() >= Duration::from_millis(5));
        sink.begin(2);
        sink.cancel(); // EncodeFrame rejected its input synchronously.
        sink.begin(3);
        sink.finish(2, Out::Dropped);
        sink.finish(1, Out::Failed(-1));
        assert!(sink.wait(3, Instant::now(), Duration::ZERO).is_none());
        sink.finish(3, Out::Dropped);
        assert!(sink.slot.lock().unwrap().is_none());
        sink.begin(4);
        sink.finish(4, Out::Dropped);
        assert!(sink.wait(4, t0, Duration::from_millis(1)).is_none());
    }

    #[test]
    fn teardown_retires_the_session_without_invalidating_an_active_callback() {
        let session = CallbackSink::register(Codec::H264).unwrap();
        let id = session.id;
        let active = CallbackSink::lookup(id).unwrap();
        active.begin(1);
        drop(session);
        let replacement = CallbackSink::register(Codec::H264).unwrap();
        assert_ne!(id, replacement.id);
        assert!(CallbackSink::lookup(id).is_none());
        active.finish(1, Out::Dropped);
        assert!(matches!(active.wait(1, Instant::now(), Duration::ZERO), Some(Out::Dropped)));
        assert!(replacement.inner.slot.lock().unwrap().is_none());
    }

    #[test]
    fn synthetic_nv12_frames_encode_without_draining_the_session() {
        let pixels = PixelBuffer::nv12(320, 180).unwrap();
        let mut encoder = Encoder::new(320, 180, 30, 1_000_000, EncOptions::default()).unwrap();
        for frame in 0..4 {
            pixels.fill(|x, y| (((x + y + frame * 12) % 200 + 16) as u8, 128, 128));
            let encoded = encoder.encode(pixels.0, Duration::from_secs(2)).unwrap().unwrap();
            assert!(!encoded.data.is_empty());
            assert!(frame != 0 || encoded.key);
        }
    }

    #[test]
    fn asynchronous_error_wakes_the_waiter() {
        let sink = Sink::new(Codec::H264);
        sink.begin(1);
        std::thread::scope(|s| {
            s.spawn(|| sink.finish(1, Out::Failed(-42)));
            assert!(matches!(sink.wait(1, Instant::now(), Duration::from_secs(2)), Some(Out::Failed(-42))));
        });
    }

    #[test]
    fn h264_level_52_fps_cap_matches_macroblock_budget() {
        assert_eq!(h264_max_fps(2922, 1898), 95);
        assert_eq!(h264_max_fps(3024, 1964), 89);
        assert_eq!(h264_max_fps(3840, 2160), 64);
        assert!(h264_max_fps(1920, 1080) >= 120);
        assert!(h264_max_fps(2560, 1440) >= 120);
        assert_eq!(h264_max_fps(0, 0), 2_073_600);
        assert_eq!(h264_max_fps(u32::MAX, u32::MAX), 1);
    }
}
