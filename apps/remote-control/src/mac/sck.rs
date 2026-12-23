//! macOS: screen (and system sound) capture with ScreenCaptureKit (macOS
//! 12.3+; sound 13+). The system scales the display to the picture size and
//! converts it to NV12 on the GPU; frames arrive on a dispatch queue and the
//! newest one waits in `Shared` for the capture loop. The pointer is left out
//! (the viewer draws its own, as with WGC on Windows).

#![allow(dead_code)]

use std::{
    ffi::c_void,
    sync::{
        Arc, Condvar, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow, bail};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::{
    AllocAnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_core_media::{CMSampleBuffer, CMTime as ObjcCMTime};
use objc2_foundation::{NSArray, NSError};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCShareableContent, SCStream, SCStreamConfiguration, SCStreamDelegate, SCStreamOutput,
    SCStreamOutputType, SCWindow,
};

use crate::{macmedia::*, pipeline::PipeShared};

/// A captured picture: a retained NV12 or BGRA `CVPixelBuffer` and when it was shown
/// (host clock, nanoseconds).
pub struct Frame {
    pub pixels: Cf,
    pub at_ns: u64,
}

impl Frame {
    pub fn pixel_buffer(&self) -> CVPixelBufferRef {
        self.pixels.ptr() as CVPixelBufferRef
    }

    fn spec(&self) -> FrameSpec {
        use objc2_core_video as cv;
        // The retained, non-null sample buffer image is live for this borrow.
        let pb = unsafe { &*self.pixel_buffer().cast::<cv::CVPixelBuffer>() };
        (cv::CVPixelBufferGetWidth(pb), cv::CVPixelBufferGetHeight(pb), cv::CVPixelBufferGetPixelFormatType(pb))
    }
}

/// Sound from the system: interleaved f32 samples.
pub struct Sound {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cause { Permission, Stopped, Topology, Other }

#[derive(Clone, Debug)]
enum Failure {
    Sck { stage: &'static str, domain: String, code: isize },
    PreflightDenied,
    StreamStopped,
}

impl Failure {
    fn from_error(stage: &'static str, error: &NSError) -> Self {
        Self::Sck { stage, domain: error.domain().to_string(), code: error.code() }
    }

    fn cause(&self) -> Cause {
        use objc2_screen_capture_kit::SCStreamErrorCode as Code;
        let (domain, code) = match self {
            Self::PreflightDenied => return Cause::Permission,
            Self::StreamStopped => return Cause::Stopped,
            Self::Sck { domain, code, .. } => (domain, *code),
        };
        if domain != &unsafe { objc2_screen_capture_kit::SCStreamErrorDomain }.to_string() {
            return Cause::Other;
        }
        match Code(code) {
            Code::UserDeclined | Code::MissingEntitlements => Cause::Permission,
            Code::UserStopped | Code::SystemStoppedStream => Cause::Stopped,
            Code::NoDisplayList | Code::NoCaptureSource => Cause::Topology,
            _ => Cause::Other,
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sck { stage, domain, code } => write!(f, "ScreenCaptureKit {stage}: {domain} ({code})"),
            Self::PreflightDenied => f.write_str("CGPreflightScreenCaptureAccess denied"),
            Self::StreamStopped => f.write_str("ScreenCaptureKit stream stopped"),
        }
    }
}
impl std::error::Error for Failure {}

pub(crate) fn cause(e: &anyhow::Error) -> Cause {
    e.downcast_ref::<Failure>().map_or(Cause::Other, Failure::cause)
}

pub(crate) fn ensure_permission() -> Result<()> {
    if !crate::macsys::can_capture_screen() {
        return Err(Failure::PreflightDenied.into());
    }
    Ok(())
}

// SCK has its own bounded callback timeout. The frame budget can pause or
// resume during a callback; never retain a snapshot of its old deadline.
fn time_left(pipe: Option<&PipeShared>, until: Instant) -> Duration {
    let wait = until.saturating_duration_since(Instant::now());
    pipe.map_or(wait, |sh| sh.limit(wait))
}

fn receive<T>(rx: std::sync::mpsc::Receiver<T>, pipe: Option<&PipeShared>, until: Instant, what: &str) -> Result<T> {
    loop {
        if pipe.is_some_and(|sh| sh.stop.load(Ordering::Relaxed)) { return Err(Failure::StreamStopped.into()); }
        let left = time_left(pipe, until);
        if left.is_zero() { bail!("ScreenCaptureKit {what}: capture deadline elapsed"); }
        match rx.recv_timeout(left.min(Duration::from_millis(180))) {
            Ok(value) => return Ok(value),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if pipe.is_some() { ensure_permission()?; }
            }
            Err(e) => bail!("ScreenCaptureKit {what}: {e}"),
        }
    }
}

#[test]
fn domain_and_code_not_localized_descriptions_classify_capture_errors() {
    let domain = unsafe { objc2_screen_capture_kit::SCStreamErrorDomain }.to_string();
    let err = |code| Failure::Sck { stage: "test", domain: domain.clone(), code };
    for code in [-3801, -3803] { assert_eq!(err(code).cause(), Cause::Permission); }
    for code in [-3817, -3821] { assert_eq!(err(code).cause(), Cause::Stopped); }
    for code in [-3814, -3815] {
        assert_eq!(err(code).cause(), Cause::Topology);
        assert_eq!(Failure::Sck { stage: "test", domain: "Other".into(), code }.cause(), Cause::Other);
    }
    assert_eq!(err(-3811).cause(), Cause::Other);
    assert_eq!(Failure::StreamStopped.cause(), Cause::Stopped);
    assert_eq!(Failure::PreflightDenied.cause(), Cause::Permission);
    assert_eq!(time_left(None, Instant::now()), Duration::ZERO);
}

type FrameSpec = (usize, usize, u32); // width, height, pixel format

#[derive(Default)]
struct Frames {
    expected: FrameSpec,
    latest: Option<Frame>,
}

impl Frames {
    fn publish(&mut self, frame: Frame) -> bool {
        if frame.spec() != self.expected { return false; }
        self.latest = Some(frame);
        true
    }

    fn take(&mut self, config: Config) -> Option<Frame> {
        if config.spec() != self.expected { return None; }
        self.latest.take().filter(|f| f.spec() == self.expected)
    }
}

#[derive(Default)]
struct Shared {
    frames: Mutex<Frames>,
    cv: Condvar,
    frame_waker: OnceLock<Weak<PipeShared>>,
    stopped: AtomicBool,
    error: Mutex<Option<Failure>>,
    sound: Mutex<Option<Box<dyn FnMut(Sound) + Send>>>,
}

impl Shared {
    fn wake_frame_reader(&self) {
        self.cv.notify_all();
        if let Some(pipe) = self.frame_waker.get().and_then(Weak::upgrade) {
            pipe.notify_wake();
        }
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        let sink = self.sound.lock().unwrap().take();
        self.wake_frame_reader();
        drop(sink);
    }

    fn deliver_sound(&self, sound: Sound) {
        // SCK uses a serial output queue. A stop may overlap one admitted callback;
        // it must not wait for a reentrant sink or let the sink be reinstalled.
        let Some(mut sink) = self.sound.lock().unwrap().take() else { return };
        if !self.stopped.load(Ordering::Acquire) {
            sink(sound);
        }
        let mut slot = self.sound.lock().unwrap();
        if !self.stopped.load(Ordering::Acquire) {
            *slot = Some(sink);
        }
    }

    // Publish the new filter and discard the old cache in one critical section.
    // The first matching sample can arrive before SCK's completion handler.
    fn expect_frames(&self, config: Config) {
        *self.frames.lock().unwrap() = Frames { expected: config.spec(), latest: None };
    }
}

struct Ivars {
    shared: Arc<Shared>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; no Drop.
    #[unsafe(super(NSObject))]
    #[name = "RcScreenCaptureOutput"]
    #[ivars = Ivars]
    struct Output;

    unsafe impl NSObjectProtocol for Output {}

    unsafe impl SCStreamOutput for Output {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        fn stream_did_output(&self, _stream: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            let sb = sample as *const CMSampleBuffer as CMSampleBufferRef;
            if kind == SCStreamOutputType::Screen {
                on_screen(&self.ivars().shared, sb);
            } else if kind == SCStreamOutputType::Audio {
                on_sound(&self.ivars().shared, sb);
            }
        }
    }

    unsafe impl SCStreamDelegate for Output {
        #[unsafe(method(stream:didStopWithError:))]
        fn stream_did_stop(&self, _stream: &SCStream, error: &NSError) {
            let shared = &self.ivars().shared;
            *shared.error.lock().unwrap() = Some(Failure::from_error("stream stopped", error));
            shared.stop();
        }
    }
);

impl Output {
    fn new(shared: Arc<Shared>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(Ivars { shared });
        unsafe { msg_send![super(this), init] }
    }
}

/// `SCFrameStatusComplete`: a new picture (the others are idle, blank, ...).
const FRAME_COMPLETE: i64 = 0;
const FRAME_STOPPED: i64 = 5;

fn frame_status(sb: CMSampleBufferRef) -> Option<i64> {
    unsafe {
        let arr = CMSampleBufferGetSampleAttachmentsArray(sb, false);
        if arr.is_null() || CFArrayGetCount(arr) == 0 {
            return None;
        }
        let d = CFArrayGetValueAtIndex(arr, 0);
        if d.is_null() { return None; }
        let key = objc2_screen_capture_kit::SCStreamFrameInfoStatus;
        let v = CFDictionaryGetValue(d, key as *const _ as *const c_void);
        if v.is_null() {
            return None;
        }
        let mut n = 0i64;
        CFNumberGetValue(v, kCFNumberSInt64Type, &mut n as *mut i64 as *mut c_void).then_some(n)
    }
}

fn on_screen(shared: &Shared, sb: CMSampleBufferRef) {
    unsafe {
        if !CMSampleBufferIsValid(sb) { return; }
        match frame_status(sb) {
            Some(FRAME_COMPLETE) => {}
            Some(FRAME_STOPPED) => {
                shared.stop();
                return;
            }
            _ => return, // Idle, blank or suspended is not a terminal failure.
        }
        let pb = CMSampleBufferGetImageBuffer(sb);
        if pb.is_null() {
            return;
        }
        let pts = CMSampleBufferGetPresentationTimeStamp(sb);
        let at_ns = if pts.is_valid() { (pts.seconds() * 1e9) as u64 } else { crate::macsys::host_time_ns() };
        let frame = Frame { pixels: Cf::retain(pb as CFTypeRef), at_ns };
        if !shared.frames.lock().unwrap().publish(frame) { return; }
    }
    shared.wake_frame_reader();
}

#[repr(C)]
struct AudioBuffer {
    channels: u32,
    size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    count: u32,
    buffers: [AudioBuffer; 8],
}

#[repr(C)]
#[derive(Default)]
struct AudioStreamBasicDescription {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
        sb: CMSampleBufferRef,
        size_needed: *mut usize,
        list: *mut AudioBufferList,
        list_size: usize,
        block_alloc: CFAllocatorRef,
        mem_alloc: CFAllocatorRef,
        flags: u32,
        block_out: *mut CMBlockBufferRef,
    ) -> OSStatus;
    fn CMAudioFormatDescriptionGetStreamBasicDescription(desc: CMFormatDescriptionRef) -> *const AudioStreamBasicDescription;
}

const K_AUDIO_FORMAT_FLAG_IS_FLOAT: u32 = 1;
const K_AUDIO_FORMAT_FLAG_IS_NON_INTERLEAVED: u32 = 1 << 5;

enum FloatPlane<'a> {
    Aligned(&'a [f32]),
    Unaligned(&'a [u8]),
}

impl FloatPlane<'_> {
    fn len(&self) -> usize {
        match self { Self::Aligned(s) => s.len(), Self::Unaligned(b) => b.len() / 4 }
    }

    fn sample(&self, i: usize) -> f32 {
        match self {
            Self::Aligned(s) => s[i],
            Self::Unaligned(b) => f32::from_ne_bytes(b[i * 4..][..4].try_into().unwrap()),
        }
    }
}

impl AudioBuffer {
    /// Caller keeps the initialized CoreMedia backing bytes alive for the returned borrow.
    unsafe fn plane(&self) -> Option<FloatPlane<'_>> {
        let bytes = self.size as usize;
        if bytes == 0 { return Some(FloatPlane::Aligned(&[])); }
        let data = self.data.cast::<f32>();
        if data.is_null() || bytes % 4 != 0 { return None; }
        if data.is_aligned() {
            Some(FloatPlane::Aligned(unsafe { std::slice::from_raw_parts(data, bytes / 4) }))
        } else {
            Some(FloatPlane::Unaligned(unsafe { std::slice::from_raw_parts(data.cast::<u8>(), bytes) }))
        }
    }
}

/// Caller holds the backing block referenced by each active buffer throughout the copy.
unsafe fn samples_from(list: &AudioBufferList, channels: usize, planar: bool) -> Option<Vec<f32>> {
    if !(1..=8).contains(&channels) { return None; }
    let buffers = list.buffers.get(..list.count as usize)?;
    if !planar {
        let [buf] = buffers else { return None };
        if buf.channels as usize != channels { return None; }
        let plane = unsafe { buf.plane() }?;
        if plane.len() == 0 || plane.len() % channels != 0 { return None; }
        return Some(match plane {
            FloatPlane::Aligned(s) => s.to_vec(),
            FloatPlane::Unaligned(b) => b.chunks_exact(4).map(|s| f32::from_ne_bytes(s.try_into().unwrap())).collect(),
        });
    }
    if buffers.len() != channels { return None; }
    let mut planes = [const { FloatPlane::Aligned(&[]) }; 8];
    let mut frames = 0;
    for (dst, buf) in planes.iter_mut().zip(buffers) {
        if buf.channels != 1 { return None; }
        *dst = unsafe { buf.plane() }?;
        frames = frames.max(dst.len());
    }
    if frames == 0 { return None; }
    // Sound transfers ownership to its consumer: allocate only the final interleaved buffer.
    let mut samples = vec![0.0; frames.checked_mul(channels)?];
    for (c, plane) in planes[..channels].iter().enumerate() {
        for i in 0..plane.len() { samples[i * channels + c] = plane.sample(i); }
    }
    Some(samples)
}

fn on_sound(shared: &Shared, sb: CMSampleBufferRef) {
    if shared.stopped.load(Ordering::Acquire) { return; }
    let sound = unsafe {
        let desc = CMSampleBufferGetFormatDescription(sb);
        if desc.is_null() {
            return;
        }
        let asbd = CMAudioFormatDescriptionGetStreamBasicDescription(desc);
        if asbd.is_null() {
            return;
        }
        let asbd = &*asbd;
        if asbd.format_flags & K_AUDIO_FORMAT_FLAG_IS_FLOAT == 0 || asbd.bits_per_channel != 32 {
            return;
        }
        let mut list: AudioBufferList = std::mem::zeroed();
        let mut block: CMBlockBufferRef = std::ptr::null_mut();
        let st = CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer(
            sb,
            std::ptr::null_mut(),
            &mut list,
            std::mem::size_of::<AudioBufferList>(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            &mut block,
        );
        if st != 0 {
            return;
        }
        let _block = Cf(block as CFTypeRef);
        let channels = asbd.channels_per_frame as usize;
        let planar = asbd.format_flags & K_AUDIO_FORMAT_FLAG_IS_NON_INTERLEAVED != 0;
        let Some(samples) = samples_from(&list, channels, planar) else { return };
        Sound { rate: asbd.sample_rate as u32, channels: channels as u16, samples }
    };
    shared.deliver_sound(sound);
}

#[test]
fn f32_empty_null_and_malformed_buffers_never_form_slices() {
    let mut list: AudioBufferList = unsafe { std::mem::zeroed() };
    list.count = 1;
    list.buffers[0].channels = 1;
    assert!(unsafe { samples_from(&list, 1, false) }.is_none());
    list.buffers[0].size = 4; // Nonempty but null.
    assert!(unsafe { samples_from(&list, 1, false) }.is_none());
    let mut src = [1.0_f32, -2.0];
    list.buffers[0].data = src.as_mut_ptr().cast();
    list.buffers[0].size = 7;
    assert!(unsafe { samples_from(&list, 1, false) }.is_none());
    list.buffers[0].size = 8;
    assert_eq!(unsafe { samples_from(&list, 1, false) }.unwrap(), src);
    list.count = 9;
    assert!(unsafe { samples_from(&list, 1, true) }.is_none());
}

#[test]
fn f32_unaligned_interleaved_and_silent_first_plane_preserve_sample_positions() {
    #[repr(align(4))]
    struct Aligned([u8; 9]);
    let mut bytes = Aligned([0; 9]);
    bytes.0[1..5].copy_from_slice(&1.25_f32.to_ne_bytes());
    bytes.0[5..9].copy_from_slice(&(-2.5_f32).to_ne_bytes());
    let data = bytes.0[1..].as_mut_ptr().cast::<c_void>();
    assert!(!data.cast::<f32>().is_aligned());
    let mut list: AudioBufferList = unsafe { std::mem::zeroed() };
    list.count = 1;
    list.buffers[0] = AudioBuffer { channels: 2, size: 8, data };
    assert_eq!(unsafe { samples_from(&list, 2, false) }.unwrap(), [1.25, -2.5]);
    list.count = 2;
    list.buffers[0] = AudioBuffer { channels: 1, size: 0, data: std::ptr::null_mut() };
    list.buffers[1] = AudioBuffer { channels: 1, size: 8, data };
    assert_eq!(unsafe { samples_from(&list, 2, true) }.unwrap(), [0.0, 1.25, 0.0, -2.5]);
}

#[test]
fn stopping_wakes_the_registered_control_waiter_without_owning_its_session() {
    let shared = Arc::new(Shared::default());
    let pipe = Arc::new(PipeShared::default());
    assert!(shared.frame_waker.set(Arc::downgrade(&pipe)).is_ok());
    let guard = pipe.pause_wake.0.lock().unwrap();
    let closing = shared.clone();
    let stop = std::thread::spawn(move || closing.stop());
    let (guard, result) = pipe.pause_wake.1.wait_timeout(guard, Duration::from_secs(3)).unwrap();
    drop(guard);
    stop.join().unwrap();
    assert!(!result.timed_out());
    drop(pipe);
    assert!(shared.frame_waker.get().unwrap().upgrade().is_none());
    shared.wake_frame_reader();
}

#[test]
fn sound_sink_can_stop_without_locking_itself_or_accepting_late_sound() {
    let shared = Arc::new(Shared::default());
    let weak = Arc::downgrade(&shared);
    let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let calls = count.clone();
    *shared.sound.lock().unwrap() = Some(Box::new(move |_| {
        let shared = weak.upgrade().unwrap();
        assert!(shared.sound.try_lock().unwrap().is_none());
        if calls.fetch_add(1, Ordering::Relaxed) == 1 { shared.stop(); }
    }));
    for _ in 0..3 { shared.deliver_sound(Sound { rate: 48_000, channels: 1, samples: vec![0.0] }); }
    assert_eq!(count.load(Ordering::Relaxed), 2);
    assert!(shared.sound.lock().unwrap().is_none());
}

/// The displays and windows ScreenCaptureKit may capture now.
fn shareable_content(pipe: Option<&PipeShared>) -> Result<Retained<SCShareableContent>> {
    let until = Instant::now() + Duration::from_secs(5);
    if time_left(pipe, until).is_zero() { bail!("capture deadline elapsed"); }
    let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Retained<SCShareableContent>>>(1);
    let block = RcBlock::new(move |content: *mut SCShareableContent, error: *mut NSError| {
        let result = if let Some(e) = unsafe { error.as_ref() } {
            Err(Failure::from_error("shareable content", e).into())
        } else {
            unsafe { Retained::retain(content) }.ok_or_else(|| anyhow!("no shareable content"))
        };
        let _ = tx.try_send(result);
    });
    unsafe { SCShareableContent::getShareableContentWithCompletionHandler(&block) };
    receive(rx, pipe, until, "content")?
}

/// Every async step shares the same outer deadline; late callbacks never
/// deliver results into a later attempt's channel.
fn wait_done(what: &'static str, pipe: Option<&PipeShared>, f: impl FnOnce(&block2::DynBlock<dyn Fn(*mut NSError)>)) -> Result<()> {
    let until = Instant::now() + Duration::from_secs(5);
    if time_left(pipe, until).is_zero() { bail!("capture deadline elapsed"); }
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let block = RcBlock::new(move |error: *mut NSError| {
        let _ = tx.try_send(unsafe { error.as_ref() }.map(|e| Failure::from_error(what, e)));
    });
    f(&block);
    match receive(rx, pipe, until, what)? {
        None => Ok(()),
        Some(e) => Err(e.into()),
    }
}

pub enum Target {
    Display(u32),
    Window(u32),
}

/// What to capture and how big.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// BGRA pictures (for HEVC 4:4:4) instead of NV12.
    pub bgra: bool,
}

impl Config {
    fn spec(self) -> FrameSpec {
        let format = if self.bgra { crate::encode::PIXEL_BGRA } else { kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange };
        (self.width as usize, self.height as usize, format)
    }
}

fn stream_config(c: Config, sound: bool) -> Retained<SCStreamConfiguration> {
    unsafe {
        let cfg = SCStreamConfiguration::new();
        let (width, height, format) = c.spec();
        cfg.setWidth(width);
        cfg.setHeight(height);
        cfg.setPixelFormat(format);
        cfg.setShowsCursor(false);
        cfg.setScalesToFit(true);
        cfg.setQueueDepth(3);
        let t = ObjcCMTime::new(1, c.fps.max(1) as i32);
        cfg.setMinimumFrameInterval(t);
        cfg.setColorMatrix(&*(kCVImageBufferYCbCrMatrix_ITU_R_709_2 as *const objc2_core_foundation::CFString));
        if sound {
            cfg.setCapturesAudio(true);
            cfg.setExcludesCurrentProcessAudio(true);
            cfg.setSampleRate(48_000);
            cfg.setChannelCount(2);
        }
        cfg
    }
}

/// A running capture. Dropping it stops the stream.
pub struct Capture {
    stream: Retained<SCStream>,
    output: Retained<Output>,
    _queue: DispatchRetained<DispatchQueue>,
    shared: Arc<Shared>,
    pub config: Config,
    /// The last picture taken (encoded again for a key frame or refining).
    pub last: Option<Frame>,
    sound: bool,
    video: bool,
    /// The display whose filter leaves out the privacy cover (None: one window).
    display: Option<u32>,
    /// The privacy cover generation (`privacy::cover_gen`) that filter leaves out.
    cover_gen: u64,
}

unsafe impl Send for Capture {}

/// Display `id` without the privacy screen's cover (the windows of
/// `cover_pid()`): the cover is for the people at the Mac, not the controller.
fn display_filter(content: &SCShareableContent, id: u32) -> Result<Retained<SCContentFilter>> {
    unsafe {
        let displays = content.displays();
        let d: Retained<SCDisplay> = displays
            .iter()
            .find(|d| d.displayID() == id)
            .ok_or(crate::monitors::DisplayPending)?;
        let cover = crate::privacy::cover_pid();
        let hide: Vec<Retained<SCWindow>> = if cover == 0 {
            Vec::new()
        } else {
            content
                .windows()
                .iter()
                .filter(|w| w.owningApplication().is_some_and(|a| a.processID() == cover as i32))
                .collect()
        };
        let hide: Retained<NSArray<SCWindow>> = NSArray::from_retained_slice(&hide);
        Ok(SCContentFilter::initWithDisplay_excludingWindows(SCContentFilter::alloc(), &d, &hide))
    }
}

impl Capture {
    /// Starts capturing a display (by CoreGraphics id) or a window.
    pub fn start(target: Target, c: Config) -> Result<Capture> {
        Self::start_with(target, c, true, None, None)
    }

    pub(crate) fn start_until(target: Target, c: Config, pipe: &PipeShared) -> Result<Capture> {
        Self::start_with(target, c, true, None, Some(pipe))
    }

    /// System sound only (the main display's stream with a tiny picture).
    pub fn sound(sink: Box<dyn FnMut(Sound) + Send>) -> Result<Capture> {
        let main = crate::macsys::try_active_displays()?.first().copied().ok_or_else(|| anyhow!("no display"))?;
        Self::start_with(Target::Display(main), Config { width: 2, height: 2, fps: 1, bgra: false }, false, Some(sink), None)
    }

    fn start_with(target: Target, c: Config, video: bool, sound: Option<Box<dyn FnMut(Sound) + Send>>,
        pipe: Option<&PipeShared>) -> Result<Capture> {
        objc2::rc::autoreleasepool(|_| {
            // Read before the window list: a cover change after it is caught below.
            let cover_gen = crate::privacy::cover_gen();
            let content = shareable_content(pipe)?;
            let (filter, display) = match target {
                Target::Display(id) => (display_filter(&content, id)?, Some(id)),
                Target::Window(id) => {
                    let filter = unsafe {
                        let windows = content.windows();
                        let w: Retained<SCWindow> = windows
                            .iter()
                            .find(|w| w.windowID() == id)
                            .ok_or_else(|| anyhow!("window {id} cannot be captured"))?;
                        SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &w)
                    };
                    (filter, None)
                }
            };
            let shared = Arc::new(Shared::default());
            shared.expect_frames(c);
            let has_sound = sound.is_some();
            *shared.sound.lock().unwrap() = sound;
            let output = Output::new(shared.clone());
            let cfg = stream_config(c, has_sound);
            let delegate = ProtocolObject::<dyn SCStreamDelegate>::from_ref(&*output);
            let stream = unsafe { SCStream::initWithFilter_configuration_delegate(SCStream::alloc(), &filter, &cfg, Some(delegate)) };
            let queue = DispatchQueue::new("remote-control.capture", None);
            let out = ProtocolObject::<dyn SCStreamOutput>::from_ref(&*output);
            unsafe {
                // A stream with only sound still needs its screen output added,
                // or ScreenCaptureKit logs an error for every dropped frame.
                stream
                    .addStreamOutput_type_sampleHandlerQueue_error(out, SCStreamOutputType::Screen, Some(&queue))
                    .map_err(|e| Failure::from_error("add screen output", &e))?;
                if has_sound {
                    stream
                        .addStreamOutput_type_sampleHandlerQueue_error(out, SCStreamOutputType::Audio, Some(&queue))
                        .map_err(|e| Failure::from_error("add sound output", &e))?;
                }
            }
            if let Err(e) = wait_done("start", pipe, |b| unsafe { stream.startCaptureWithCompletionHandler(Some(b)) }) {
                shared.stop();
                // Even a late successful start must not leave an orphan capture.
                unsafe { stream.stopCaptureWithCompletionHandler(None) };
                return Err(e);
            }
            let mut capture = Capture {
                stream, output, _queue: queue, shared, config: c, last: None, sound: has_sound, video, display, cover_gen,
            };
            // The capture loop compares cover generations only from its own
            // start on: one that changed while this stream started is caught here.
            capture.refresh_cover(pipe)?;
            Ok(capture)
        })
    }

    /// Leaves out the privacy cover's windows as they are now when they
    /// changed since the filter was made. True when the filter was replaced.
    fn refresh_cover(&mut self, pipe: Option<&PipeShared>) -> Result<bool> {
        let Some(id) = self.display else { return Ok(false) };
        let mut replaced = false;
        // Bounded: the generation changes about once a second at most.
        for _ in 0..3 {
            let generation = crate::privacy::cover_gen();
            if generation == self.cover_gen {
                break;
            }
            objc2::rc::autoreleasepool(|_| {
                let content = shareable_content(pipe)?;
                let filter = display_filter(&content, id)?;
                wait_done("filter", pipe, |b| unsafe { self.stream.updateContentFilter_completionHandler(&filter, Some(b)) })
            })?;
            self.cover_gen = generation;
            replaced = true;
        }
        if replaced {
            // A picture taken through the old filter may still show the cover.
            self.last = None;
            self.shared.expect_frames(self.config);
        }
        Ok(replaced)
    }

    /// Also wake the control waiter on a new picture or terminal notification.
    pub(crate) fn set_frame_waker(&self, pipe: &Arc<PipeShared>) {
        let _ = self.shared.frame_waker.set(Arc::downgrade(pipe));
        self.shared.wake_frame_reader();
    }

    /// The system stopped the stream (display gone, permission withdrawn, …).
    pub fn stopped(&self) -> bool {
        self.shared.stopped.load(Ordering::SeqCst)
    }

    pub(crate) fn check_running(&self) -> Result<()> {
        if self.stopped() {
            if let Some(e) = self.shared.error.lock().unwrap().clone() { return Err(e.into()); }
            return Err(Failure::StreamStopped.into());
        }
        Ok(())
    }

    /// True only when a successful update invalidated the old picture cache.
    pub(crate) fn reconfigure(&mut self, c: Config, pipe: &PipeShared) -> Result<bool> {
        self.check_running()?;
        // The capture loop compares cover generations only from here on.
        let refiltered = self.refresh_cover(Some(pipe))?;
        if c == self.config {
            return Ok(refiltered);
        }
        objc2::rc::autoreleasepool(|_| {
            let cfg = stream_config(c, self.sound);
            let spec_changed = c.spec() != self.config.spec();
            if spec_changed {
                self.last = None;
                self.shared.expect_frames(c);
            }
            wait_done("update", Some(pipe), |b| unsafe { self.stream.updateConfiguration_completionHandler(&cfg, Some(b)) })?;
            self.config = c;
            Ok(refiltered || spec_changed)
        })
    }

    /// Waits up to `wait` for a new picture; `Ok(true)` when there is one
    /// (then in `last`).
    pub fn grab(&mut self, wait: Duration) -> Result<bool> {
        let deadline = Instant::now() + wait;
        let mut g = self.shared.frames.lock().unwrap();
        loop {
            self.check_running()?;
            if let Some(f) = g.take(self.config) {
                drop(g);
                self.last = Some(f);
                return Ok(true);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(false);
            }
            g = self.shared.cv.wait_timeout(g, deadline - now).unwrap().0;
        }
    }
}

#[test]
fn update_keeps_the_first_new_picture_and_rejects_late_old_buffers() {
    // Real in-memory pixel buffers; no screen access or live SCK stream.
    fn frame(config: Config, at_ns: u64) -> Frame {
        let (w, h, format) = config.spec();
        let mut pb = std::ptr::null_mut();
        let status = unsafe { CVPixelBufferCreate(std::ptr::null(), w, h, format, std::ptr::null(), &mut pb) };
        assert_eq!(status, 0);
        assert!(!pb.is_null());
        Frame { pixels: Cf(pb), at_ns }
    }

    let shared = Shared::default();
    let old = Config { width: 64, height: 48, fps: 30, bgra: false };
    let new = Config { bgra: true, ..old };
    shared.expect_frames(old);
    assert!(shared.frames.lock().unwrap().publish(frame(old, 1)));
    shared.expect_frames(new);
    let mut frames = shared.frames.lock().unwrap();
    assert!(frames.latest.is_none());
    assert!(frames.publish(frame(new, 2))); // ahead of update completion
    let stale_frames = [old, Config { width: 32, ..new }, Config { height: 32, ..new }];
    for stale in stale_frames {
        assert!(!frames.publish(frame(stale, 3)));
    }
    assert!(frames.take(old).is_none()); // an outdated reader cannot consume the new frame
    assert_eq!(frames.take(new).unwrap().at_ns, 2);
    // The reader also checks the buffer itself, even if the writer was bypassed.
    for stale in stale_frames {
        frames.latest = Some(frame(stale, 4));
        assert!(frames.take(new).is_none());
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shared.stop();
        let _ = &self.output;
        // Stop immediately. Never append another five seconds to a terminal
        // failure or a recovery deadline while tearing down the old stream.
        objc2::rc::autoreleasepool(|_| unsafe { self.stream.stopCaptureWithCompletionHandler(None) });
        let _ = self.video;
    }
}

thread_local! {
    /// Cache the outcome of window enumeration for one second per snapshot worker.
    static SNAP_CONTENT: std::cell::RefCell<Option<(Instant, Option<Retained<SCShareableContent>>)>> = const { std::cell::RefCell::new(None) };
}

// A failed refresh must not return stale content or repeat a costly enumeration for each window.
fn cached_snapshot_list<T: Clone>(slot: &mut Option<(Instant, Option<T>)>, refresh: impl FnOnce() -> Option<T>) -> Option<T> {
    if let Some((at, value)) = slot.as_ref() && at.elapsed() < Duration::from_secs(1) {
        return value.clone();
    }
    let value = refresh();
    *slot = Some((Instant::now(), value.clone()));
    value
}

fn finish_snapshot<T>(tx: &std::sync::mpsc::SyncSender<Option<T>>, failed: bool, retain: impl FnOnce() -> Option<T>) {
    let _ = tx.try_send(if failed { None } else { retain() });
}

#[test]
fn failed_snapshot_replies_and_list_failure_does_not_reuse_stale_windows() {
    let (tx, rx) = std::sync::mpsc::sync_channel::<Option<u8>>(1);
    finish_snapshot(&tx, true, || panic!("an error cannot retain a picture"));
    assert_eq!(rx.try_recv(), Ok(None));
    finish_snapshot(&tx, false, || Some(4));
    assert_eq!(rx.try_recv(), Ok(Some(4)));

    let mut slot = Some((Instant::now() - Duration::from_secs(2), Some(7)));
    assert_eq!(cached_snapshot_list(&mut slot, || None), None);
    assert_eq!(cached_snapshot_list(&mut slot, || panic!("failure must be cached")), None);
}

/// A picture of window `id` alone (even where others cover it), fitted into
/// `max_w` × `max_h` pixels, as a PNG. Needs macOS 14 (`SCScreenshotManager`).
pub fn window_png(id: u32, max_w: u32, max_h: u32) -> Option<Vec<u8>> {
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
    use objc2_core_graphics::CGImage;
    use objc2_screen_capture_kit::SCScreenshotManager;

    objc2::rc::autoreleasepool(|_| {
        objc2::runtime::AnyClass::get(c"SCScreenshotManager")?;
        let content = SNAP_CONTENT.with_borrow_mut(|slot| cached_snapshot_list(slot, || shareable_content(None).ok()))?;
        let window = unsafe { content.windows() }.iter().find(|w| unsafe { w.windowID() } == id)?;
        let frame = unsafe { window.frame() };
        if frame.size.width < 1.0 || frame.size.height < 1.0 {
            return None;
        }
        // Twice the points at most: thumbnails stay sharp on Retina without being big.
        let scale = (max_w as f64 / frame.size.width).min(max_h as f64 / frame.size.height).min(2.0);
        let (w, h) = ((frame.size.width * scale).round().max(1.0), (frame.size.height * scale).round().max(1.0));
        let filter = unsafe { SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window) };
        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setWidth(w as usize);
            config.setHeight(h as usize);
            config.setShowsCursor(false);
            config.setScalesToFit(true);
            config.setIgnoreShadowsSingleWindow(true);
        }
        let (tx, rx) = std::sync::mpsc::sync_channel::<Option<Retained<CGImage>>>(1);
        let block = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
            finish_snapshot(&tx, !error.is_null() || image.is_null(), || unsafe { Retained::retain(image) });
        });
        unsafe { SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(&filter, &config, Some(&block)) };
        let image = rx.recv_timeout(Duration::from_secs(2)).ok()??;
        let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
        let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &objc2_foundation::NSDictionary::new()) }?;
        Some(png.to_vec())
    })
}

pub(crate) enum ShotTarget {
    Window(u32),
    Display { id: u32, source_rect: Option<crate::macsys::CGRect> },
}

pub(crate) struct ShotImage {
    pub bytes: Vec<u8>,
    pub format: &'static str,
    pub width: u32,
    pub height: u32,
    pub src_width: u32,
    pub src_height: u32,
}

/// Captures a window or display (or display-local sub-rect in points) via
/// `SCScreenshotManager` (macOS 14+) and encodes it as JPEG or PNG.
pub(crate) fn capture_shot(target: ShotTarget, max_width: u32, want_jpg: bool, quality: u8) -> Result<ShotImage> {
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImageCompressionFactor};
    use objc2_core_graphics::CGImage;
    use objc2_foundation::{NSDictionary, NSNumber};
    use objc2_screen_capture_kit::SCScreenshotManager;

    ensure_permission()?;
    objc2::rc::autoreleasepool(|_| {
        if objc2::runtime::AnyClass::get(c"SCScreenshotManager").is_none() {
            bail!("screenshots via `shot` require macOS 14+ (SCScreenshotManager unavailable)");
        }
        let content = shareable_content(None)?;
        let (filter, src_w, src_h, is_window, source_rect) = match target {
            ShotTarget::Window(id) => {
                let window = unsafe { content.windows() }
                    .iter()
                    .find(|w| unsafe { w.windowID() } == id)
                    .ok_or_else(|| anyhow!("window {id} not found in ScreenCaptureKit shareable content"))?;
                let frame = unsafe { window.frame() };
                if frame.size.width < 1.0 || frame.size.height < 1.0 {
                    bail!("window {id} has empty frame");
                }
                let filter = unsafe { SCContentFilter::initWithDesktopIndependentWindow(SCContentFilter::alloc(), &window) };
                (filter, frame.size.width, frame.size.height, true, None)
            }
            ShotTarget::Display { id, source_rect } => {
                let filter = display_filter(&content, id)?;
                let (w, h) = if let Some(sr) = source_rect {
                    if sr.size.width < 1.0 || sr.size.height < 1.0 {
                        bail!("capture region has empty size");
                    }
                    (sr.size.width, sr.size.height)
                } else {
                    let b = crate::macsys::display_bounds(id);
                    if b.width() < 1 || b.height() < 1 {
                        bail!("display {id} has empty bounds");
                    }
                    (b.width() as f64, b.height() as f64)
                };
                (filter, w, h, false, source_rect)
            }
        };

        let src_width = src_w.round().max(1.0) as u32;
        let src_height = src_h.round().max(1.0) as u32;
        let pixel_scale = f64::from(unsafe { filter.pointPixelScale() }).max(1.0);
        let (width, height) = shot_output_dims(src_w, src_h, pixel_scale, max_width);

        let config = unsafe { SCStreamConfiguration::new() };
        unsafe {
            config.setWidth(width as usize);
            config.setHeight(height as usize);
            config.setShowsCursor(false);
            config.setScalesToFit(true);
            if is_window {
                config.setIgnoreShadowsSingleWindow(true);
            }
            if let Some(sr) = source_rect {
                config.setSourceRect(objc2_core_foundation::CGRect {
                    origin: objc2_core_foundation::CGPoint { x: sr.origin.x, y: sr.origin.y },
                    size: objc2_core_foundation::CGSize { width: sr.size.width, height: sr.size.height },
                });
            }
        }

        let (tx, rx) = std::sync::mpsc::sync_channel::<Result<Retained<CGImage>>>(1);
        let block = RcBlock::new(move |image: *mut CGImage, error: *mut NSError| {
            let res = if let Some(e) = unsafe { error.as_ref() } {
                Err(Failure::from_error("screenshot", e).into())
            } else {
                unsafe { Retained::retain(image) }.ok_or_else(|| anyhow!("ScreenCaptureKit returned no image"))
            };
            let _ = tx.try_send(res);
        });
        unsafe { SCScreenshotManager::captureImageWithFilter_configuration_completionHandler(&filter, &config, Some(&block)) };
        let image = rx
            .recv_timeout(Duration::from_secs(5))
            .map_err(|_| anyhow!("ScreenCaptureKit screenshot timed out"))??;

        let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &image);
        let actual_w = rep.pixelsWide().max(1) as u32;
        let actual_h = rep.pixelsHigh().max(1) as u32;
        let (bytes, format) = if want_jpg {
            let q = NSNumber::new_f64(f64::from(quality.clamp(10, 100)) / 100.0);
            let val: &AnyObject = &q;
            let props = NSDictionary::from_slices(&[unsafe { NSImageCompressionFactor }], &[val]);
            let jpg = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::JPEG, &props) }
                .ok_or_else(|| anyhow!("failed to encode JPEG screenshot"))?;
            (jpg.to_vec(), "jpg")
        } else {
            let props = NSDictionary::new();
            let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props) }
                .ok_or_else(|| anyhow!("failed to encode PNG screenshot"))?;
            (png.to_vec(), "png")
        };

        Ok(ShotImage { bytes, format, width: actual_w, height: actual_h, src_width, src_height })
    })
}

fn shot_output_dims(src_w: f64, src_h: f64, pixel_scale: f64, max_width: u32) -> (u32, u32) {
    let scale = pixel_scale.max(1.0);
    let native_w = (src_w * scale).round().max(1.0);
    let native_h = (src_h * scale).round().max(1.0);
    if max_width > 0 && native_w > f64::from(max_width) {
        let ratio = f64::from(max_width) / native_w;
        (max_width, (native_h * ratio).round().max(1.0) as u32)
    } else {
        (native_w as u32, native_h as u32)
    }
}

#[test]
fn shot_output_dims_preserves_retina_native_pixels_and_caps_width() {
    assert_eq!(shot_output_dims(1512.0, 982.0, 2.0, 0), (3024, 1964));
    assert_eq!(shot_output_dims(1512.0, 982.0, 2.0, 1280), (1280, 831));
    assert_eq!(shot_output_dims(1512.0, 982.0, 2.0, 2000), (2000, 1299));
    assert_eq!(shot_output_dims(400.0, 300.0, 2.0, 1280), (800, 600));
    assert_eq!(shot_output_dims(1920.0, 1080.0, 1.0, 0), (1920, 1080));
}
