//! macOS: system sound capture (Core Audio Process Tap on 14.2+ with
//! ScreenCaptureKit fallback), the host speaker's volume (CoreAudio) and the
//! viewer's playback (the default output audio unit), with the same API as
//! `audio/wasapi.rs`. Packets, jitter handling, codecs and the wire format are
//! shared with Windows (`codec`, `red`, `rc_audio`).

use std::{
    collections::VecDeque,
    ffi::c_void,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Result, bail};
use bytes::Bytes;
use iroh::endpoint::RecvStream;
use rc_audio::{
    AudioPlayout, DecodedFrame, PushEvent, gain_step_15ms, next_gain, parse_wire_packets,
    volume_gain,
};
use rc_stream::wire::T_AUDIO_PCM24;
use tokio::sync::mpsc::{Receiver, Sender, error::TryRecvError};

use super::codec::{
    CODEC_OPUS, CODEC_PCM24, DownmixResampler, Encoder, FRAME_SAMPLES, MAX_PACKET_BYTES,
    SAMPLE_RATE, SilenceGate, decode_pcm24, encode_pcm24, normalize_lossless_rate,
};
use crate::{log, proto::HOST_VOL_UNCHANGED};

/// Maximum lossless audio frame payload size accepted over the uni-stream (64 KB).
const MAX_LOSSLESS_FRAME: usize = 65_536;
/// Playback buffer kept in the output ring beyond the jitter target.
const OUTPUT_HEADROOM_MS: u32 = 25;
/// ScreenCaptureKit delivers system sound at this rate (`stream_config`).
const CAPTURE_RATE: u32 = 48_000;

// ---- CoreAudio / AudioToolbox

const fn fcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

#[repr(C)]
struct PropAddr {
    selector: u32,
    scope: u32,
    element: u32,
}

#[repr(C)]
struct ComponentDesc {
    kind: u32,
    sub_kind: u32,
    manufacturer: u32,
    flags: u32,
    flags_mask: u32,
}

#[repr(C)]
#[derive(Default)]
struct StreamDesc {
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

#[repr(C)]
struct AudioBuffer {
    channels: u32,
    size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    count: u32,
    buffers: [AudioBuffer; 1],
}

type RenderCallback =
    unsafe extern "C" fn(refcon: *mut c_void, flags: *mut u32, ts: *const c_void, bus: u32, frames: u32, data: *mut AudioBufferList) -> i32;

#[repr(C)]
struct RenderCallbackStruct {
    proc_: RenderCallback,
    refcon: *mut c_void,
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        obj: u32,
        addr: *const PropAddr,
        qual_size: u32,
        qual: *const c_void,
        size: *mut u32,
        out: *mut c_void,
    ) -> i32;
    fn AudioObjectSetPropertyData(obj: u32, addr: *const PropAddr, qual_size: u32, qual: *const c_void, size: u32, data: *const c_void)
    -> i32;
    fn AudioObjectHasProperty(obj: u32, addr: *const PropAddr) -> u8;
    fn AudioObjectIsPropertySettable(obj: u32, addr: *const PropAddr, out_is_settable: *mut u8) -> i32;
    fn AudioObjectAddPropertyListenerBlock(
        obj: u32,
        addr: *const PropAddr,
        queue: *const c_void,
        listener: *const c_void,
    ) -> i32;
    fn AudioObjectRemovePropertyListenerBlock(
        obj: u32,
        addr: *const PropAddr,
        queue: *const c_void,
        listener: *const c_void,
    ) -> i32;
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioComponentFindNext(component: *mut c_void, desc: *const ComponentDesc) -> *mut c_void;
    fn AudioComponentInstanceNew(component: *mut c_void, out: *mut *mut c_void) -> i32;
    fn AudioComponentInstanceDispose(unit: *mut c_void) -> i32;
    fn AudioUnitSetProperty(unit: *mut c_void, id: u32, scope: u32, element: u32, data: *const c_void, size: u32) -> i32;
    fn AudioUnitInitialize(unit: *mut c_void) -> i32;
    fn AudioUnitUninitialize(unit: *mut c_void) -> i32;
    fn AudioOutputUnitStart(unit: *mut c_void) -> i32;
    fn AudioOutputUnitStop(unit: *mut c_void) -> i32;
}

const SYSTEM_OBJECT: u32 = 1;
const SCOPE_GLOBAL: u32 = fcc(b"glob");
const SCOPE_OUTPUT: u32 = fcc(b"outp");
const ELEMENT_MAIN: u32 = 0;
const DEFAULT_OUTPUT_DEVICE: u32 = fcc(b"dOut");
const NOMINAL_SAMPLE_RATE: u32 = fcc(b"nsrt");
const VIRTUAL_MAIN_VOLUME: u32 = fcc(b"vmvc");
const VOLUME_SCALAR: u32 = fcc(b"volm");
const MUTE: u32 = fcc(b"mute");

fn get<T: Copy>(obj: u32, selector: u32, scope: u32, element: u32, init: T) -> Option<T> {
    let addr = PropAddr { selector, scope, element };
    let mut v = init;
    let mut size = std::mem::size_of::<T>() as u32;
    unsafe {
        if AudioObjectHasProperty(obj, &addr) == 0 {
            return None;
        }
        (AudioObjectGetPropertyData(obj, &addr, 0, std::ptr::null(), &mut size, &mut v as *mut T as *mut c_void) == 0).then_some(v)
    }
}

fn set<T: Copy>(obj: u32, selector: u32, scope: u32, element: u32, v: T) -> bool {
    let addr = PropAddr { selector, scope, element };
    unsafe {
        AudioObjectHasProperty(obj, &addr) != 0
            && AudioObjectSetPropertyData(obj, &addr, 0, std::ptr::null(), std::mem::size_of::<T>() as u32, &v as *const T as *const c_void)
                == 0
    }
}

fn default_output_device() -> Option<u32> {
    get(SYSTEM_OBJECT, DEFAULT_OUTPUT_DEVICE, SCOPE_GLOBAL, ELEMENT_MAIN, 0u32).filter(|&d| d != 0)
}

fn device_rate(dev: u32) -> Option<u32> {
    get(dev, NOMINAL_SAMPLE_RATE, SCOPE_GLOBAL, ELEMENT_MAIN, 0f64).map(|r| r.round() as u32).filter(|&r| r > 0)
}

fn default_render_rate() -> Option<(u32, u32)> {
    let dev = default_output_device()?;
    Some((dev, normalize_lossless_rate(device_rate(dev)?)))
}

fn effective_lossless_rate(host_rate: u32, viewer_max_rate: u32) -> u32 {
    let h = normalize_lossless_rate(host_rate);
    if viewer_max_rate == 0 { h } else { h.min(normalize_lossless_rate(viewer_max_rate)) }
}

/// The output volume (0..=1): the device's main control, else its first channels'.
fn read_volume(dev: u32) -> Option<f32> {
    if let Some(v) = get(dev, VIRTUAL_MAIN_VOLUME, SCOPE_OUTPUT, ELEMENT_MAIN, 0f32) {
        return Some(v);
    }
    if let Some(v) = get(dev, VOLUME_SCALAR, SCOPE_OUTPUT, ELEMENT_MAIN, 0f32) {
        return Some(v);
    }
    let ch: Vec<f32> = (1..=2).filter_map(|e| get(dev, VOLUME_SCALAR, SCOPE_OUTPUT, e, 0f32)).collect();
    (!ch.is_empty()).then(|| ch.iter().sum::<f32>() / ch.len() as f32)
}

fn write_volume(dev: u32, v: f32) -> bool {
    if set(dev, VIRTUAL_MAIN_VOLUME, SCOPE_OUTPUT, ELEMENT_MAIN, v) || set(dev, VOLUME_SCALAR, SCOPE_OUTPUT, ELEMENT_MAIN, v) {
        return true;
    }
    let mut any = false;
    for e in 1..=2 {
        any |= set(dev, VOLUME_SCALAR, SCOPE_OUTPUT, e, v);
    }
    any
}

fn is_settable(obj: u32, selector: u32, scope: u32, element: u32) -> bool {
    let addr = PropAddr { selector, scope, element };
    let mut settable = 0u8;
    unsafe {
        AudioObjectHasProperty(obj, &addr) != 0
            && AudioObjectIsPropertySettable(obj, &addr, &mut settable) == 0
            && settable != 0
    }
}

fn supports_mute_set(dev: u32) -> bool {
    is_settable(dev, MUTE, SCOPE_OUTPUT, ELEMENT_MAIN)
        || (1..=2).any(|e| is_settable(dev, MUTE, SCOPE_OUTPUT, e))
}

fn read_mute(dev: u32) -> Option<bool> {
    if let Some(m) = get(dev, MUTE, SCOPE_OUTPUT, ELEMENT_MAIN, 0u32) {
        return Some(m != 0);
    }
    let ch: Vec<bool> = (1..=2).filter_map(|e| get(dev, MUTE, SCOPE_OUTPUT, e, 0u32).map(|m| m != 0)).collect();
    (!ch.is_empty()).then(|| ch.iter().all(|&m| m))
}

fn write_mute(dev: u32, on: bool) -> bool {
    let v = on as u32;
    if is_settable(dev, MUTE, SCOPE_OUTPUT, ELEMENT_MAIN) {
        return set(dev, MUTE, SCOPE_OUTPUT, ELEMENT_MAIN, v);
    }
    let settable: Vec<u32> = (1..=2).filter(|&e| is_settable(dev, MUTE, SCOPE_OUTPUT, e)).collect();
    if settable.len() != 2 {
        return false;
    }
    settable.into_iter().all(|e| set(dev, MUTE, SCOPE_OUTPUT, e, v))
}

fn normalize_host_target(target: u8) -> u8 {
    if target <= 100 { target } else { HOST_VOL_UNCHANGED }
}

fn scalar_to_pct(scalar: f32) -> u8 {
    if !scalar.is_finite() {
        return 0;
    }
    (scalar.clamp(0.0, 1.0) * 100.0).round() as u8
}

fn pct_to_scalar(pct: u8) -> f32 {
    (pct.min(100) as f32 / 100.0).clamp(0.0, 1.0)
}

/// Controls the host's default output volume (`0..=100%`), as on Windows: the
/// prior volume or mute state is not restored on disconnect.
pub struct HostVolumeGuard {
    target: u8,
    last_attempted: Option<(u32, u8)>,
    last_applied: Option<(u32, u8)>,
    last_reported: Option<(u8, bool)>,
}

impl HostVolumeGuard {
    pub fn new() -> Self {
        Self { target: HOST_VOL_UNCHANGED, last_attempted: None, last_applied: None, last_reported: None }
    }

    pub fn invalidate_applied(&mut self) {
        // Only a new command generation calls this. Polls must not retry a rejection.
        self.last_attempted = None;
        self.last_applied = None;
    }

    pub fn has_target(&self) -> bool {
        self.target <= 100
    }

    pub fn is_output_silenced(&self) -> bool {
        self.last_reported.is_some_and(|(vol, muted)| muted || vol == 0)
    }

    pub fn set_target(&mut self, target: u8) -> Option<(u8, bool)> {
        let target = normalize_host_target(target);
        if self.target == target && (target == HOST_VOL_UNCHANGED || self.last_attempted.is_some()) {
            return None;
        }
        self.target = target;
        self.last_attempted = None;
        self.last_applied = None;
        self.sample_state(false)
    }

    pub fn poll(&mut self) -> Option<(u8, bool)> {
        self.sample_state(true)
    }

    fn apply_once(&mut self, dev: u32, write: impl FnOnce(u32, u8) -> bool) {
        let key = (dev, self.target);
        if self.target <= 100 && self.last_attempted != Some(key) {
            self.last_attempted = Some(key);
            self.last_applied = write(dev, self.target).then_some(key);
        }
    }

    fn write_target(dev: u32, target: u8) -> bool {
        if target == 0 {
            write_mute(dev, true) || write_volume(dev, 0.0)
        } else {
            let v = write_volume(dev, pct_to_scalar(target));
            let can_mute = supports_mute_set(dev);
            let unmute_ok = if can_mute {
                write_mute(dev, false)
            } else {
                read_mute(dev) != Some(true)
            };
            (v || (can_mute && read_volume(dev).is_none())) && unmute_ok
        }
    }

    fn sample_state(&mut self, polling: bool) -> Option<(u8, bool)> {
        let dev = default_output_device()?;
        self.apply_once(dev, Self::write_target);
        // Sample the same device even when hardware rejected or quantized a write.
        let vol = read_volume(dev).map(scalar_to_pct);
        let mute = read_mute(dev);
        let state = match (vol, mute) {
            (Some(v), m) => (v, m.unwrap_or(false)),
            (None, Some(m)) => (self.last_reported.map(|(v, _)| v).unwrap_or(100), m),
            (None, None) => return None,
        };
        self.report(state, polling)
    }

    fn report(&mut self, state: (u8, bool), polling: bool) -> Option<(u8, bool)> {
        let changed = self.last_reported.replace(state) != Some(state);
        // There is no mouse-up on the wire. Even a delayed one-shot can land
        // during a long drag. Use the existing 1 Hz poll while a volume target
        // is active; command echoes and passive monitoring remain deduplicated.
        (changed || (polling && self.target <= 100)).then_some(state)
    }
}

impl Default for HostVolumeGuard {
    fn default() -> Self {
        Self::new()
    }
}

// ---- capture

pub struct CaptureState {
    pub stop: AtomicBool,
    pub enabled: AtomicBool,
    pub channels: AtomicU8,
    pub lossless: AtomicBool,
    pub max_rate_hz: AtomicU32,
    pub host_volume: AtomicU8,
    pub host_volume_gen: AtomicU32,
    pub red_level: Arc<AtomicU8>,
    wake: Arc<(Mutex<()>, Condvar)>,
}

impl CaptureState {
    pub fn new(enabled: bool, channels: u8, lossless: bool) -> Self {
        Self::new_with_red_level(enabled, channels, lossless, Arc::new(AtomicU8::new(0)))
    }

    pub fn new_with_red_level(enabled: bool, channels: u8, lossless: bool, red_level: Arc<AtomicU8>) -> Self {
        Self {
            stop: AtomicBool::new(false),
            enabled: AtomicBool::new(enabled),
            channels: AtomicU8::new(channels.clamp(1, 2)),
            lossless: AtomicBool::new(lossless),
            max_rate_hz: AtomicU32::new(0),
            host_volume: AtomicU8::new(HOST_VOL_UNCHANGED),
            host_volume_gen: AtomicU32::new(0),
            red_level,
            wake: Arc::new((Mutex::new(()), Condvar::new())),
        }
    }

    pub fn notify(&self) {
        let _g = self.wake.0.lock().unwrap_or_else(|e| e.into_inner());
        self.wake.1.notify_all();
    }
}

struct VolumeWatch {
    queue: dispatch2::DispatchRetained<dispatch2::DispatchQueue>,
    sys_block: block2::RcBlock<dyn Fn(u32, *const c_void)>,
    dev_block: block2::RcBlock<dyn Fn(u32, *const c_void)>,
    dev: Option<u32>,
    dev_addrs: Vec<PropAddr>,
    sys_registered: bool,
}

impl VolumeWatch {
    fn new(wake: Arc<(Mutex<()>, Condvar)>, hw_dirty: Arc<AtomicBool>, dev_dirty: Arc<AtomicBool>) -> Self {
        let queue = dispatch2::DispatchQueue::new("remote-control.audio.vol", None);
        let sys_wake = wake.clone();
        let sys_hw = hw_dirty.clone();
        let sys_block = block2::RcBlock::new(move |_count: u32, _addrs: *const c_void| {
            sys_hw.store(true, Ordering::Release);
            dev_dirty.store(true, Ordering::Release);
            let _g = sys_wake.0.lock().unwrap_or_else(|e| e.into_inner());
            sys_wake.1.notify_all();
        });
        let dev_block = block2::RcBlock::new(move |_count: u32, _addrs: *const c_void| {
            hw_dirty.store(true, Ordering::Release);
            let _g = wake.0.lock().unwrap_or_else(|e| e.into_inner());
            wake.1.notify_all();
        });
        let mut this = Self { queue, sys_block, dev_block, dev: None, dev_addrs: Vec::new(), sys_registered: false };
        let sys_addr = PropAddr { selector: DEFAULT_OUTPUT_DEVICE, scope: SCOPE_GLOBAL, element: ELEMENT_MAIN };
        let q_ptr = (&*this.queue as *const dispatch2::DispatchQueue).cast::<c_void>();
        let sys_b_ptr = (&*this.sys_block as *const block2::Block<dyn Fn(u32, *const c_void)>).cast::<c_void>();
        if unsafe { AudioObjectAddPropertyListenerBlock(SYSTEM_OBJECT, &sys_addr, q_ptr, sys_b_ptr) } == 0 {
            this.sys_registered = true;
        }
        this.rebind_device();
        this
    }

    fn rebind_device(&mut self) {
        let q_ptr = (&*self.queue as *const dispatch2::DispatchQueue).cast::<c_void>();
        let dev_b_ptr = (&*self.dev_block as *const block2::Block<dyn Fn(u32, *const c_void)>).cast::<c_void>();
        if let Some(old_dev) = self.dev.take() {
            for addr in self.dev_addrs.drain(..) {
                unsafe { AudioObjectRemovePropertyListenerBlock(old_dev, &addr, q_ptr, dev_b_ptr) };
            }
        }
        let Some(dev) = default_output_device() else { return };
        let candidates = [
            PropAddr { selector: VIRTUAL_MAIN_VOLUME, scope: SCOPE_OUTPUT, element: ELEMENT_MAIN },
            PropAddr { selector: VOLUME_SCALAR, scope: SCOPE_OUTPUT, element: ELEMENT_MAIN },
            PropAddr { selector: MUTE, scope: SCOPE_OUTPUT, element: ELEMENT_MAIN },
        ];
        for addr in candidates {
            if unsafe { AudioObjectHasProperty(dev, &addr) } != 0
                && unsafe { AudioObjectAddPropertyListenerBlock(dev, &addr, q_ptr, dev_b_ptr) } == 0
            {
                self.dev_addrs.push(addr);
            }
        }
        self.dev = Some(dev);
    }
}

impl Drop for VolumeWatch {
    fn drop(&mut self) {
        let q_ptr = (&*self.queue as *const dispatch2::DispatchQueue).cast::<c_void>();
        let dev_b_ptr = (&*self.dev_block as *const block2::Block<dyn Fn(u32, *const c_void)>).cast::<c_void>();
        if let Some(dev) = self.dev.take() {
            for addr in self.dev_addrs.drain(..) {
                unsafe { AudioObjectRemovePropertyListenerBlock(dev, &addr, q_ptr, dev_b_ptr) };
            }
        }
        if self.sys_registered {
            let sys_b_ptr = (&*self.sys_block as *const block2::Block<dyn Fn(u32, *const c_void)>).cast::<c_void>();
            let sys_addr = PropAddr { selector: DEFAULT_OUTPUT_DEVICE, scope: SCOPE_GLOBAL, element: ELEMENT_MAIN };
            unsafe { AudioObjectRemovePropertyListenerBlock(SYSTEM_OBJECT, &sys_addr, q_ptr, sys_b_ptr) };
        }
    }
}

pub enum CaptureEvent<'a> {
    Packet { codec: u8, seq: u16, ch: u8, rate: u32, payload: &'a [u8] },
    HostState { volume: u8, muted: bool },
}

enum CaptureGuard {
    Tap(crate::mactap::Capture),
    Sck(crate::macsck::Capture),
}

impl CaptureGuard {
    fn is_tap(&self) -> bool {
        matches!(self, Self::Tap(_))
    }

    fn stopped(&self) -> bool {
        match self {
            Self::Tap(c) => c.stopped(),
            Self::Sck(c) => c.stopped(),
        }
    }

    fn tap_callbacks(&self) -> Option<u64> {
        match self {
            Self::Tap(c) => Some(c.callbacks_seen()),
            Self::Sck(_) => None,
        }
    }
}

/// Keeps ScreenCaptureKit active while the host speaker is audible until
/// Core Audio Process Tap is actually needed (speaker muted or volume == 0)
/// or has already proven it can deliver non-silent audio in this session.
fn should_use_tap(tap_disabled: bool, tap_verified: bool, host_silenced: bool) -> bool {
    !tap_disabled && (tap_verified || host_silenced)
}

// One budget spans format reopens. Starting an IOProc is not proof it delivered audio.
#[derive(Default)]
struct TapRecovery {
    last_progress: Option<Instant>,
    retries: u8,
}

impl TapRecovery {
    const STALL: Duration = Duration::from_secs(3);

    fn stalled(&mut self, now: Instant, progressed: bool) -> bool {
        if progressed {
            self.last_progress = Some(now);
            self.retries = 0;
        }
        now.duration_since(*self.last_progress.get_or_insert(now)) >= Self::STALL
    }

    fn retry_delay(&mut self, now: Instant) -> Option<Duration> {
        // An unsupported first start (e.g. macOS 13) still falls back immediately.
        if now.duration_since(self.last_progress?) >= Self::STALL || self.retries >= 3 {
            return None;
        }
        let delay = Duration::from_millis(100 << self.retries);
        self.retries += 1;
        Some(delay)
    }
}

pub struct CaptureLoop;

impl CaptureLoop {
    /// Runs the capture loop and emits encoded audio packets and host speaker volume/mute updates.
    pub fn run(shared: &CaptureState, mut emit: impl FnMut(CaptureEvent<'_>) -> bool) -> Result<()> {
        let hw_dirty = Arc::new(AtomicBool::new(false));
        let dev_dirty = Arc::new(AtomicBool::new(false));
        let mut vol_watch = VolumeWatch::new(Arc::clone(&shared.wake), Arc::clone(&hw_dirty), Arc::clone(&dev_dirty));
        let mut vol_guard = HostVolumeGuard::new();
        let mut last_vol_gen = shared.host_volume_gen.load(Ordering::Relaxed);
        let init_state = match vol_guard.set_target(shared.host_volume.load(Ordering::Relaxed)) {
            Some(s) => Some(s),
            None => vol_guard.poll(),
        };
        if let Some((volume, muted)) = init_state
            && !emit(CaptureEvent::HostState { volume, muted })
        {
            return Ok(());
        }
        let mut encoder = Encoder::new(2)?;
        let mut resampler = DownmixResampler::new();
        let mut gate = SilenceGate::new();
        let mut pcm_acc: Vec<f32> = Vec::new();
        let mut opus_buf = [0u8; MAX_PACKET_BYTES];
        let mut pcm24_buf: Vec<u8> = Vec::new();
        let mut seq: u16 = 0;
        let mut last_idle_poll = Instant::now();
        let mut failures = 0u32;
        let mut tap_fallback_logged = false;
        let mut tap_disabled = false;
        let mut tap_verified = false;
        let mut tap_stops = 0u32;
        let mut tap_recovery = TapRecovery::default();

        while !shared.stop.load(Ordering::Relaxed) {
            let cur_gen = shared.host_volume_gen.load(Ordering::Relaxed);
            if cur_gen != last_vol_gen {
                last_vol_gen = cur_gen;
                vol_guard.invalidate_applied();
            }
            if let Some((volume, muted)) = vol_guard.set_target(shared.host_volume.load(Ordering::Relaxed))
                && !emit(CaptureEvent::HostState { volume, muted })
            {
                return Ok(());
            }
            if dev_dirty.swap(false, Ordering::AcqRel) {
                vol_watch.rebind_device();
            }
            if !shared.enabled.load(Ordering::Relaxed) {
                tap_recovery = TapRecovery::default();
                let wait = if vol_guard.has_target() {
                    Duration::from_secs(1).saturating_sub(last_idle_poll.elapsed())
                } else {
                    Duration::from_secs(60)
                };
                if !wait.is_zero() && !hw_dirty.load(Ordering::Acquire) {
                    let guard = shared.wake.0.lock().unwrap_or_else(|e| e.into_inner());
                    let _ = shared.wake.1.wait_timeout_while(guard, wait, |_| {
                        !shared.stop.load(Ordering::Relaxed)
                            && !shared.enabled.load(Ordering::Relaxed)
                            && shared.host_volume_gen.load(Ordering::Relaxed) == last_vol_gen
                            && !hw_dirty.load(Ordering::Acquire)
                            && !dev_dirty.load(Ordering::Acquire)
                    });
                }
                if dev_dirty.swap(false, Ordering::AcqRel) {
                    vol_watch.rebind_device();
                }
                let need_poll = hw_dirty.swap(false, Ordering::AcqRel)
                    || (vol_guard.has_target() && last_idle_poll.elapsed() >= Duration::from_secs(1));
                if need_poll {
                    last_idle_poll = Instant::now();
                    if let Some((volume, muted)) = vol_guard.poll()
                        && !emit(CaptureEvent::HostState { volume, muted })
                    {
                        return Ok(());
                    }
                }
                continue;
            }

            let cur_lossless = shared.lossless.load(Ordering::Relaxed);
            let cur_max_rate = shared.max_rate_hz.load(Ordering::Relaxed);

            let (tx, rx) = mpsc::sync_channel::<crate::macsck::Sound>(64);
            let want_tap = should_use_tap(tap_disabled, tap_verified, vol_guard.is_output_silenced());
            let tap_attempt = if !want_tap {
                tap_recovery = TapRecovery::default();
                None
            } else {
                let tx_tap = tx.clone();
                Some(crate::mactap::Capture::start(Box::new(move |s| {
                    let _ = tx_tap.try_send(s);
                })))
            };
            let (mut cap, cap_rate, backend) = match tap_attempt {
                Some(Ok(c)) => {
                    drop(tx);
                    tap_fallback_logged = false;
                    let rate = c.sample_rate();
                    (CaptureGuard::Tap(c), rate, "Core Audio Process Tap")
                }
                tap_other => {
                    if let Some(Err(tap_err)) = tap_other {
                        if let Some(delay) = tap_recovery.retry_delay(Instant::now()) {
                            log!("audio capture: Core Audio Process Tap reopen failed ({tap_err:#}); retrying in {delay:?}");
                            std::thread::sleep(delay);
                            continue;
                        }
                        tap_disabled = true;
                        if !tap_fallback_logged {
                            tap_fallback_logged = true;
                            log!("audio capture: Core Audio Process Tap unavailable ({tap_err:#}), falling back to ScreenCaptureKit");
                        }
                    }
                    match crate::macsck::Capture::sound(Box::new(move |s| {
                        let _ = tx.try_send(s);
                    })) {
                        Ok(c) => (CaptureGuard::Sck(c), CAPTURE_RATE, "ScreenCaptureKit"),
                        Err(e) => {
                            failures += 1;
                            if failures == 1 || failures % 30 == 0 {
                                log!("audio capture: {e:#}");
                            }
                            if failures >= 3 && !crate::macsys::can_capture_screen() {
                                bail!("system sound needs the Screen Recording permission");
                            }
                            std::thread::sleep(Duration::from_secs(2));
                            continue;
                        }
                    }
                }
            };
            let target_rate = if cur_lossless { effective_lossless_rate(cap_rate, cur_max_rate) } else { SAMPLE_RATE };
            let mode = if cur_lossless { "lossless PCM24" } else { "Opus" };
            failures = 0;
            log!("audio capture: {backend} {cap_rate} Hz -> {target_rate} Hz ({mode})");

            let mut last_ch = shared.channels.load(Ordering::Relaxed).clamp(1, 2);
            // Unlike Instant on macOS, wall time includes sleep. Recheck before
            // emitting the first buffered packet after a wake or clock jump.
            let mut last_dev_check = SystemTime::now();
            // Count valid callbacks already delivered during AudioDeviceStart.
            let mut last_tap_cb = 0;
            let frame_samples = if cur_lossless { (target_rate as usize / 100).max(1) } else { FRAME_SAMPLES };
            let hangover_frames = if cur_lossless { 50 } else { 25 };
            pcm_acc.clear();
            resampler.reset();
            gate.reset();

            'reopen: while !shared.stop.load(Ordering::Relaxed) && shared.enabled.load(Ordering::Relaxed) {
                let cur_gen = shared.host_volume_gen.load(Ordering::Relaxed);
                if cur_gen != last_vol_gen {
                    last_vol_gen = cur_gen;
                    vol_guard.invalidate_applied();
                }
                if let Some((volume, muted)) = vol_guard.set_target(shared.host_volume.load(Ordering::Relaxed))
                    && !emit(CaptureEvent::HostState { volume, muted })
                {
                    return Ok(());
                }
                let want_tap_now = should_use_tap(tap_disabled, tap_verified, vol_guard.is_output_silenced());
                if want_tap_now != cap.is_tap() {
                    if want_tap_now {
                        log!("audio capture: host speaker silenced; switching to Core Audio Process Tap");
                    } else {
                        log!("audio capture: host speaker unmuted before Process Tap audio verified; switching back to ScreenCaptureKit");
                    }
                    break 'reopen;
                }
                if shared.lossless.load(Ordering::Relaxed) != cur_lossless {
                    break 'reopen;
                }
                if cur_lossless && shared.max_rate_hz.load(Ordering::Relaxed) != cur_max_rate {
                    break 'reopen;
                }
                let ch = shared.channels.load(Ordering::Relaxed).clamp(1, 2);
                if ch != last_ch {
                    last_ch = ch;
                    pcm_acc.clear();
                    resampler.reset();
                    gate.reset();
                }

                match rx.recv_timeout(Duration::from_millis(20)) {
                    Ok(s) => {
                        resampler.process_f32(&s.samples, s.rate, s.channels as usize, target_rate, ch as usize, &mut pcm_acc);
                        while let Ok(s) = rx.try_recv() {
                            resampler.process_f32(&s.samples, s.rate, s.channels as usize, target_rate, ch as usize, &mut pcm_acc);
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break 'reopen,
                }
                if let Some(cb) = cap.tap_callbacks() {
                    if tap_recovery.stalled(Instant::now(), cb != last_tap_cb) {
                        log!("audio capture: Core Audio Process Tap stalled (no callbacks for 3s); falling back to ScreenCaptureKit");
                        tap_disabled = true;
                        break 'reopen;
                    }
                    last_tap_cb = cb;
                }
                if dev_dirty.swap(false, Ordering::AcqRel) {
                    vol_watch.rebind_device();
                }
                let hw_changed = hw_dirty.swap(false, Ordering::AcqRel);
                let tick_1s = last_dev_check.elapsed().unwrap_or(Duration::MAX) >= Duration::from_secs(1);
                if hw_changed || (tick_1s && vol_guard.has_target()) {
                    if let Some((volume, muted)) = vol_guard.poll()
                        && !emit(CaptureEvent::HostState { volume, muted })
                    {
                        return Ok(());
                    }
                }
                if tick_1s {
                    last_dev_check = SystemTime::now();
                    if let CaptureGuard::Tap(tap) = &mut cap && tap.format_changed() {
                        log!("audio capture: output device or tap format changed; reopening");
                        break 'reopen;
                    }
                }
                if cap.stopped() {
                    log!("audio capture: the stream stopped");
                    if cap.tap_callbacks().is_some() {
                        tap_stops += 1;
                        if tap_stops >= 2 {
                            log!("audio capture: Core Audio Process Tap stopped repeatedly; falling back to ScreenCaptureKit");
                            tap_disabled = true;
                        }
                    }
                    break 'reopen;
                }

                let frame_floats = frame_samples * ch as usize;
                if pcm_acc.len() > frame_floats * 12 {
                    let drop_n = ((pcm_acc.len() - frame_floats * 2) / ch as usize) * ch as usize;
                    pcm_acc.drain(..drop_n);
                }
                let mut consumed = 0;
                while pcm_acc.len() - consumed >= frame_floats {
                    let frame = &pcm_acc[consumed..consumed + frame_floats];
                    if gate.check_hangover(frame, hangover_frames) {
                        if cap.is_tap() && gate.last_audible() {
                            tap_verified = true;
                        }
                        if cur_lossless {
                            encode_pcm24(frame, &mut pcm24_buf);
                            if !emit(CaptureEvent::Packet { codec: CODEC_PCM24, seq, ch, rate: target_rate, payload: &pcm24_buf }) {
                                return Ok(());
                            }
                            seq = seq.wrapping_add(1);
                        } else {
                            encoder.set_red_level(shared.red_level.load(Ordering::Relaxed));
                            if let Ok(len) = encoder.encode(ch, frame, &mut opus_buf) {
                                if !emit(CaptureEvent::Packet { codec: CODEC_OPUS, seq, ch, rate: SAMPLE_RATE, payload: &opus_buf[..len] }) {
                                    return Ok(());
                                }
                                seq = seq.wrapping_add(1);
                            }
                        }
                    }
                    consumed += frame_floats;
                }
                if consumed > 0 {
                    pcm_acc.drain(..consumed);
                }
            }

            drop(cap);
            last_idle_poll = Instant::now();
            if !shared.stop.load(Ordering::Relaxed) && shared.enabled.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        Ok(())
    }
}

/// Reads framed lossless PCM24 packets from a `STREAM_AUDIO` unidirectional QUIC stream
/// and forwards them into the viewer's audio player channel.
pub async fn recv_lossless_stream(mut r: RecvStream, tx: Sender<Bytes>) {
    let mut len_buf = [0u8; 4];
    loop {
        if r.read_exact(&mut len_buf).await.is_err() {
            break;
        }
        let len = u32::from_be_bytes(len_buf) as usize;
        if !(8..=MAX_LOSSLESS_FRAME).contains(&len) {
            let _ = r.stop(0u32.into());
            break;
        }
        let mut body = vec![0u8; len];
        if r.read_exact(&mut body).await.is_err() {
            break;
        }
        if body[0] != CODEC_PCM24 {
            continue;
        }
        body[0] = T_AUDIO_PCM24;
        if !crate::uni_demux::offer_audio(&tx, Bytes::from(body)) {
            let _ = r.stop(0u32.into());
            break;
        }
    }
}

/// Config changes, reset and stop can wake a player even without any packets.
pub(crate) struct PlaybackSignal {
    control: super::PlayerSignal,
    wake: tokio::sync::Notify,
}

enum PlayerEvent { Packet(Bytes), Control, Timeout, Closed }

impl PlaybackSignal {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self { control: super::PlayerSignal::new()?, wake: tokio::sync::Notify::new() })
    }
    pub(crate) fn notify(&self) { self.wake.notify_one(); }
    pub(crate) fn request_stop(&self) { self.control.request_stop(); self.notify(); }
    pub(crate) fn request_reset(&self) { self.control.request_reset(); self.notify(); }

    async fn wait(&self, rx: &mut Receiver<Bytes>, until: Option<Instant>) -> PlayerEvent {
        let timer = async {
            match until {
                Some(t) => tokio::time::sleep_until(t.into()).await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            biased;
            _ = self.wake.notified() => PlayerEvent::Control,
            _ = timer => PlayerEvent::Timeout,
            p = rx.recv() => p.map_or(PlayerEvent::Closed, PlayerEvent::Packet),
        }
    }

    // Packets arriving during a device failure are stale by the next attempt.
    // Their arrival must not shorten the backoff; stop and channel closure can.
    async fn retry(&self, rx: &mut Receiver<Bytes>, delay: Duration) -> bool {
        let until = Instant::now() + delay;
        while !self.control.stop.load(Ordering::Acquire) && !rx.is_closed() {
            if Instant::now() >= until { return true; }
            if matches!(self.wait(rx, Some(until)).await, PlayerEvent::Closed) { break; }
        }
        false
    }
}

/// Keeps at most ~2 ms of buffered audio and fades it to 0.0 so codec
/// switches do not click or pop.
fn fade_out_tail(pcm_queue: &mut VecDeque<f32>, rate: u32, ch: usize) {
    if ch == 0 {
        pcm_queue.clear();
        return;
    }
    let fade_frames = (rate as usize / 500).max(1);
    let keep_floats = fade_frames * ch;
    if pcm_queue.len() > keep_floats {
        pcm_queue.truncate(keep_floats);
    }
    let actual_frames = pcm_queue.len() / ch;
    if actual_frames == 0 {
        pcm_queue.clear();
        return;
    }
    for f in 0..actual_frames {
        let gain = 1.0 - (f + 1) as f32 / actual_frames as f32;
        for c in 0..ch {
            if let Some(s) = pcm_queue.get_mut(f * ch + c) {
                *s *= gain;
            }
        }
    }
}

// ---- playback

/// One playback worker publishes interleaved samples; one output callback
/// consumes them. Only their respective owners advance the two cursors.
struct Ring {
    slots: Box<[AtomicU32]>,
    read: AtomicUsize,
    written: AtomicUsize,
}

impl Ring {
    fn new(min_samples: usize) -> Self {
        let cap = min_samples.max(2).next_power_of_two();
        Self {
            slots: (0..cap).map(|_| AtomicU32::new(0)).collect(),
            read: AtomicUsize::new(0),
            written: AtomicUsize::new(0),
        }
    }

    // Called by the producer. The consumer can only make more room.
    fn queued(&self) -> usize {
        self.written.load(Ordering::Relaxed).wrapping_sub(self.read.load(Ordering::Acquire))
    }

    fn push(&self, samples: impl Iterator<Item = f32>, limit: usize) -> usize {
        let w = self.written.load(Ordering::Relaxed);
        let occupied = w.wrapping_sub(self.read.load(Ordering::Acquire));
        let room = self.slots.len().saturating_sub(occupied);
        let mask = self.slots.len() - 1;
        let mut n = 0;
        for sample in samples.take(room.min(limit)) {
            self.slots[w.wrapping_add(n) & mask].store(sample.to_bits(), Ordering::Relaxed);
            n += 1;
        }
        self.written.store(w.wrapping_add(n), Ordering::Release);
        n
    }

    fn render(&self, dst: &mut [f32]) {
        let r = self.read.load(Ordering::Relaxed);
        let available = self.written.load(Ordering::Acquire).wrapping_sub(r);
        let n = dst.len().min(available);
        let mask = self.slots.len() - 1;
        for (i, sample) in dst.iter_mut().take(n).enumerate() {
            *sample = f32::from_bits(self.slots[r.wrapping_add(i) & mask].load(Ordering::Relaxed));
        }
        dst[n..].fill(0.0);
        self.read.store(r.wrapping_add(n), Ordering::Release);
    }

    // Only after a successful AudioOutputUnitStop (or before first start).
    fn clear_stopped(&self) {
        self.read.store(self.written.load(Ordering::Relaxed), Ordering::Release);
    }
}

unsafe extern "C" fn render(
    refcon: *mut c_void,
    _flags: *mut u32,
    _ts: *const c_void,
    _bus: u32,
    frames: u32,
    data: *mut AudioBufferList,
) -> i32 {
    if refcon.is_null() || data.is_null() { return 0; }
    // SAFETY: Output owns this stable Arc allocation until the unit is disposed.
    let ring = unsafe { &*refcon.cast::<Ring>() };
    // SAFETY: CoreAudio lends the output buffer list exclusively for this callback.
    let list = unsafe { &mut *data };
    if list.count == 0 { return 0; }
    let b = &mut list.buffers[0];
    let ptr = b.data.cast::<f32>();
    if ptr.is_null() || !ptr.is_aligned() { return 0; }
    let n = (frames as usize).min(b.size as usize / (4 * CHANNELS)) * CHANNELS;
    // SAFETY: the unit uses interleaved stereo f32; n is within mDataByteSize.
    ring.render(unsafe { std::slice::from_raw_parts_mut(ptr, n) });
    0
}

/// The default output audio unit (it follows the system's output device).
struct Output {
    unit: *mut c_void,
    ring: Arc<Ring>,
    running: bool,
}

const CHANNELS: usize = 2;

// The playback loop can also be exercised with an in-memory output device.
trait PlaybackOutput: Sized {
    fn open(rate: u32) -> Result<Self>;
    fn ring(&self) -> &Ring;
    fn start(&mut self) -> Result<()>;
    fn stop(&mut self) -> Result<()>;
    fn refresh_device_rate();
}

impl PlaybackOutput for Output {
    fn open(rate: u32) -> Result<Output> {
        let desc = ComponentDesc {
            kind: fcc(b"auou"),
            sub_kind: fcc(b"def "),
            manufacturer: fcc(b"appl"),
            flags: 0,
            flags_mask: 0,
        };
        // SAFETY: these C layouts match the audio-unit properties; the callback
        // refcon is retained by Output across initialization, running and disposal.
        unsafe {
            let comp = AudioComponentFindNext(std::ptr::null_mut(), &desc);
            if comp.is_null() {
                bail!("no default output audio unit");
            }
            let mut unit = std::ptr::null_mut();
            let st = AudioComponentInstanceNew(comp, &mut unit);
            if st != 0 || unit.is_null() {
                bail!("AudioComponentInstanceNew: {st}");
            }
            let ring = Arc::new(Ring::new((rate as usize / 5) * CHANNELS));
            let out = Output { unit, ring, running: false };
            let fmt = StreamDesc {
                sample_rate: rate as f64,
                format_id: fcc(b"lpcm"),
                format_flags: 1 | 8, // float, packed (interleaved)
                bytes_per_packet: 4 * CHANNELS as u32,
                frames_per_packet: 1,
                bytes_per_frame: 4 * CHANNELS as u32,
                channels_per_frame: CHANNELS as u32,
                bits_per_channel: 32,
                reserved: 0,
            };
            // kAudioUnitProperty_StreamFormat on the input scope, bus 0.
            let st = AudioUnitSetProperty(unit, 8, 1, 0, &fmt as *const _ as *const c_void, std::mem::size_of::<StreamDesc>() as u32);
            if st != 0 {
                bail!("output stream format {rate} Hz: {st}");
            }
            let cb = RenderCallbackStruct { proc_: render, refcon: Arc::as_ptr(&out.ring) as *mut c_void };
            // kAudioUnitProperty_SetRenderCallback, input scope, bus 0.
            let st = AudioUnitSetProperty(unit, 23, 1, 0, &cb as *const _ as *const c_void, std::mem::size_of::<RenderCallbackStruct>() as u32);
            if st != 0 {
                bail!("output render callback: {st}");
            }
            let st = AudioUnitInitialize(unit);
            if st != 0 {
                bail!("AudioUnitInitialize: {st}");
            }
            Ok(out)
        }
    }

    fn ring(&self) -> &Ring { &self.ring }

    fn refresh_device_rate() {
        if let Some((_, r)) = default_render_rate() { super::config::set_viewer_rate_hz(r); }
    }

    fn start(&mut self) -> Result<()> {
        if !self.running {
            // SAFETY: this unit is initialized and its callback context is alive.
            let st = unsafe { AudioOutputUnitStart(self.unit) };
            if st != 0 {
                bail!("AudioOutputUnitStart: {st}");
            }
            self.running = true;
        }
        Ok(())
    }

    fn stop(&mut self) -> Result<()> {
        if self.running {
            // SAFETY: stop this owned unit before reusing the consumer cursor.
            let st = unsafe { AudioOutputUnitStop(self.unit) };
            if st != 0 { bail!("AudioOutputUnitStop: {st}"); }
            self.running = false;
        }
        self.ring.clear_stopped();
        Ok(())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // SAFETY: the unit belongs to this Output; dispose it before dropping
        // the callback's ring, including after a partially successful start.
        unsafe {
            AudioOutputUnitStop(self.unit);
            AudioUnitUninitialize(self.unit);
            AudioComponentInstanceDispose(self.unit);
        }
    }
}

pub struct Player;

impl Player {
    /// Runs the audio player with an explicit `reset` signal (set on reconnect or
    /// host handoff so sequence numbers restarting from 0 are accepted immediately).
    pub(crate) fn run_with_reset(mut rx: Receiver<Bytes>, signal: Arc<PlaybackSignal>) {
        if let Err(e) = Self::run_inner::<Output>(&mut rx, &signal) {
            log!("audio playback ended: {e:#}");
        }
    }

    fn run_inner<D: PlaybackOutput>(rx: &mut Receiver<Bytes>, signal: &PlaybackSignal) -> Result<()> {
        let rt = tokio::runtime::Handle::current(); // Called on this runtime's blocking pool.
        let (stop, reset) = (&signal.control.stop, &signal.control.reset);
        let mut first = None;
        let mut playout = AudioPlayout::new(false)?;
        let mut resampler = DownmixResampler::new();
        let mut pcm_queue: VecDeque<f32> = VecDeque::new();
        let mut pcm24_f32: Vec<f32> = Vec::new();
        let mut resampled_buf: Vec<f32> = Vec::new();

        D::refresh_device_rate();
        while !stop.load(Ordering::Acquire) && !rx.is_closed() {
            if reset.swap(false, Ordering::AcqRel) {
                playout.reset();
                first = None;
            }
            if !super::config::playback_enabled() {
                playout.reset();
                first = None;
            }
            if first.is_none() && !playout.has_pending() {
                match rt.block_on(signal.wait(rx, None)) {
                    PlayerEvent::Packet(p) if super::config::playback_enabled() && parse_wire_packets(&p).is_some() => first = Some(p),
                    PlayerEvent::Closed => return Ok(()),
                    _ => {}
                }
                continue;
            }
            // The unit plays our rate; CoreAudio converts to the device's.
            let active_rate = playout.active_rate();
            let mut out = match D::open(active_rate) {
                Ok(o) => o,
                Err(e) => {
                    log!("audio playback: {e:#}");
                    first = None;
                    playout.reset();
                    if !rt.block_on(signal.retry(rx, Duration::from_millis(500))) { return Ok(()); }
                    continue;
                }
            };
            D::refresh_device_rate();
            log!("audio playback: {active_rate} Hz, 2 ch (F32, default output)");
            super::config::set_active_rate_hz(active_rate);
            let fmt_rate = active_rate;
            let dev_ch = CHANNELS;
            let buffer_frames = fmt_rate as usize / 5; // 200 ms
            resampler.reset();
            pcm_queue.clear();
            // A rate-changing packet was already queued with its priming deadline.
            if !playout.has_pending() { playout.on_device_reopened(); }
            let mut last_dev_check = Instant::now();
            let mut cur_gain = 0.0;
            let dev_10ms_floats = (fmt_rate as usize / 100).max(1) * dev_ch;
            let max_queue_floats = dev_10ms_floats * 12;

            let mut retry_device = false;
            'reopen: while !stop.load(Ordering::Acquire) && !rx.is_closed() {
                if reset.load(Ordering::Acquire) || !super::config::playback_enabled() {
                    first = None;
                    playout.reset();
                    break;
                }

                for _ in 0..crate::uni_demux::AUDIO_PACKETS {
                    match first.take().map_or_else(|| rx.try_recv(), Ok) {
                        Ok(d) => {
                            let Some(pkts) = parse_wire_packets(&d) else {
                                continue;
                            };
                            if !super::config::playback_enabled() {
                                continue;
                            }
                            let now = Instant::now();
                            for pkt in pkts {
                                match playout.push_packet(pkt, now, pcm_queue.is_empty()) {
                                    PushEvent::None | PushEvent::StaleReset | PushEvent::ChannelChanged(_) => {}
                                    PushEvent::RateChanged(_) => {
                                        pcm_queue.clear();
                                        resampler.reset();
                                        break 'reopen;
                                    }
                                    PushEvent::CodecChanged => {
                                        fade_out_tail(&mut pcm_queue, fmt_rate, dev_ch);
                                        resampler.reset();
                                    }
                                    PushEvent::SeqJump => {
                                        pcm_queue.clear();
                                        resampler.reset();
                                    }
                                }
                            }
                        }
                        Err(TryRecvError::Empty) => break,
                        Err(TryRecvError::Disconnected) => return Ok(()),
                    }
                }

                let padding = out.ring().queued() / CHANNELS;
                let now = Instant::now();
                playout.tick_and_prime(now);
                let target_frames =
                    ((fmt_rate as usize * (playout.target_ms() + OUTPUT_HEADROOM_MS) as usize) / 1000).min(buffer_frames);

                if playout.is_primed() {
                    while (padding + (pcm_queue.len() / dev_ch)) < target_frames && pcm_queue.len() < max_queue_floats {
                        let sw_frames = pcm_queue.len() / dev_ch;
                        let buffered_ms = (((padding + sw_frames) as u64 * 1000) / fmt_rate as u64) as u32;
                        let Some(frame) = playout.next_frame(now, buffered_ms) else {
                            break;
                        };
                        match frame {
                            DecodedFrame::Pcm24 { ch, rate, payload } => {
                                decode_pcm24(&payload, &mut pcm24_f32);
                                if ch as usize == dev_ch && rate == fmt_rate {
                                    pcm_queue.extend(pcm24_f32.iter().copied());
                                } else {
                                    resampled_buf.clear();
                                    resampler.process_f32(&pcm24_f32, rate, ch as usize, fmt_rate, dev_ch, &mut resampled_buf);
                                    pcm_queue.extend(resampled_buf.iter().copied());
                                }
                            }
                            DecodedFrame::Opus { ch, samples } => {
                                if ch as usize == dev_ch && SAMPLE_RATE == fmt_rate {
                                    pcm_queue.extend(samples.iter().copied());
                                } else {
                                    resampled_buf.clear();
                                    resampler.process_f32(samples, SAMPLE_RATE, ch as usize, fmt_rate, dev_ch, &mut resampled_buf);
                                    pcm_queue.extend(resampled_buf.iter().copied());
                                }
                            }
                        }
                    }
                    if pcm_queue.len() > max_queue_floats {
                        let drop_n = ((pcm_queue.len() - max_queue_floats) / dev_ch) * dev_ch;
                        pcm_queue.drain(..drop_n);
                    }
                    playout.check_idle(now, pcm_queue.is_empty(), padding == 0);
                }

                let avail = target_frames.saturating_sub(padding);
                let frames_to_write = avail.min(pcm_queue.len() / dev_ch);
                if frames_to_write > 0 {
                    let n_floats = frames_to_write * dev_ch;
                    let target_gain = volume_gain(super::config::viewer_volume());
                    let step = gain_step_15ms(fmt_rate);
                    let mut gain = cur_gain;
                    let samples = pcm_queue.iter().enumerate().map(|(i, sample)| {
                        if i % dev_ch == 0 { gain = next_gain(&mut cur_gain, target_gain, step); }
                        *sample * gain
                    });
                    let written = out.ring().push(samples, n_floats);
                    pcm_queue.drain(..written);
                    if let Err(e) = out.start() {
                        log!("audio playback start: {e:#}; reopening output");
                        retry_device = true;
                        break;
                    }
                } else if playout.is_primed() && padding == 0 && pcm_queue.is_empty() {
                    playout.arm_underrun();
                }

                if last_dev_check.elapsed() >= Duration::from_secs(1) {
                    last_dev_check = Instant::now();
                    D::refresh_device_rate();
                }

                if !playout.has_pending() && pcm_queue.is_empty() && padding == 0 && frames_to_write == 0
                    && playout.last_rx_at().is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(120))
                {
                    if let Err(e) = out.stop() {
                        log!("audio playback stop: {e:#}; reopening output");
                        retry_device = true;
                    }
                    playout.reset();
                    break;
                }
                // Keep servicing the device without the former 250 Hz lock/poll loop.
                let ms = if padding >= fmt_rate as usize / 100 { 10 } else { 8 };
                std::thread::sleep(Duration::from_millis(ms));
            }

            drop(out);
            if retry_device {
                first = None;
                playout.reset();
                if !rt.block_on(signal.retry(rx, Duration::from_millis(250))) { return Ok(()); }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_ring_full_empty_wrap_and_clear() {
        let ring = Ring::new(4);
        let mut dst = [1.0; 3];
        ring.render(&mut dst);
        assert_eq!(dst, [0.0; 3]);
        // Cross both the backing array boundary and usize counter rollover.
        ring.read.store(usize::MAX - 1, Ordering::Relaxed);
        ring.written.store(usize::MAX - 1, Ordering::Relaxed);
        assert_eq!(ring.push([1., 2., 3., 4., 5.].into_iter(), 5), 4);
        assert_eq!(ring.push([9.].into_iter(), 1), 0);
        ring.render(&mut dst);
        assert_eq!(dst, [1., 2., 3.]);
        assert_eq!(ring.push([5., 6., 7.].into_iter(), 2), 2);
        ring.render(&mut dst);
        assert_eq!(dst, [4., 5., 6.]);
        ring.push([7., 8.].into_iter(), 2);
        ring.clear_stopped();
        assert_eq!(ring.queued(), 0);
        ring.push([9.].into_iter(), 1);
        ring.render(&mut dst);
        assert_eq!(dst, [9., 0., 0.]);
    }

    #[test]
    fn audio_ring_concurrent_samples_remain_in_order() {
        let ring = Ring::new(32);
        std::thread::scope(|scope| {
            let deadline = Instant::now() + Duration::from_secs(8);
            let ring = &ring;
            scope.spawn(move || {
                let mut i = 1;
                while i <= 32_768 {
                    let n = ring.push((i..=32_768).map(|n| n as f32), 13);
                    i += n;
                    if n == 0 { assert!(Instant::now() < deadline); std::thread::yield_now(); }
                }
            });
            let mut expected = 1;
            let mut dst = [0.0; 7];
            while expected <= 32_768 {
                ring.render(&mut dst);
                for sample in dst.into_iter().take_while(|s| *s != 0.) {
                    assert_eq!(sample, expected as f32);
                    expected += 1;
                }
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
        });
    }

    #[tokio::test]
    async fn audio_idle_wakes_on_packet_control_and_close() {
        let signal = PlaybackSignal::new().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        tx.try_send(Bytes::from_static(b"x")).unwrap();
        assert!(matches!(signal.wait(&mut rx, None).await, PlayerEvent::Packet(p) if p == &b"x"[..]));
        signal.notify();
        assert!(matches!(signal.wait(&mut rx, None).await, PlayerEvent::Control));
        signal.request_reset();
        assert!(matches!(signal.wait(&mut rx, None).await, PlayerEvent::Control));
        assert!(signal.control.reset.swap(false, Ordering::Acquire));
        drop(tx);
        assert!(matches!(signal.wait(&mut rx, None).await, PlayerEvent::Closed));
    }

    #[tokio::test]
    async fn audio_player_recovers_after_first_start_and_idle_restart_failures() {
        static OPENS: AtomicUsize = AtomicUsize::new(0);
        static STARTS: AtomicUsize = AtomicUsize::new(0);
        static IDLES: AtomicUsize = AtomicUsize::new(0);
        static DROPS: AtomicUsize = AtomicUsize::new(0);
        struct Fake { ring: Ring, attempt: usize, running: bool }
        impl PlaybackOutput for Fake {
            fn open(_: u32) -> Result<Self> {
                let attempt = OPENS.fetch_add(1, Ordering::SeqCst) + 1;
                Ok(Self { ring: Ring::new(4096), attempt, running: false })
            }
            fn ring(&self) -> &Ring { &self.ring }
            fn start(&mut self) -> Result<()> {
                if self.attempt % 2 != 0 { bail!("simulated device switch"); }
                // Consume the rendered samples without starting an audio unit.
                self.ring.render(&mut [0.0; 4096]);
                if !self.running {
                    self.running = true;
                    STARTS.fetch_add(1, Ordering::SeqCst);
                }
                Ok(())
            }
            fn stop(&mut self) -> Result<()> {
                if self.running { IDLES.fetch_add(1, Ordering::SeqCst); }
                Ok(())
            }
            fn refresh_device_rate() {}
        }
        impl Drop for Fake {
            fn drop(&mut self) { DROPS.fetch_add(1, Ordering::SeqCst); }
        }
        let (tx, mut rx) = tokio::sync::mpsc::channel(64);
        let signal = Arc::new(PlaybackSignal::new().unwrap());
        let player = signal.clone();
        let worker = tokio::task::spawn_blocking(move || Player::run_inner::<Fake>(&mut rx, &player));
        let mut seq = 0u16;
        tokio::time::timeout(Duration::from_secs(8), async {
            for burst in 1..=2 {
                while STARTS.load(Ordering::SeqCst) < burst {
                    let mut p = vec![0; 8 + 480 * 2 * 3];
                    p[0] = T_AUDIO_PCM24;
                    p[1..3].copy_from_slice(&seq.to_be_bytes());
                    p[3] = 2;
                    p[4..8].copy_from_slice(&48_000u32.to_be_bytes());
                    tx.send(p.into()).await.unwrap();
                    seq = seq.wrapping_add(1);
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                while IDLES.load(Ordering::SeqCst) < burst {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            }
        }).await.unwrap();
        signal.request_stop(); // The sender is still alive and no more packets arrive.
        tokio::time::timeout(Duration::from_secs(1), worker).await.unwrap().unwrap().unwrap();
        assert_eq!(OPENS.load(Ordering::SeqCst), 4);
        assert_eq!(DROPS.load(Ordering::SeqCst), 4);
        assert_eq!(STARTS.load(Ordering::SeqCst), 2);
        assert_eq!(IDLES.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn audio_reopen_has_a_backoff_and_wakes_for_stop_or_close() {
        let signal = PlaybackSignal::new().unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(1);
        tx.try_send(Bytes::new()).unwrap();
        let start = Instant::now();
        assert!(signal.retry(&mut rx, Duration::from_millis(10)).await);
        assert!(start.elapsed() >= Duration::from_millis(10));
        assert!(rx.try_recv().is_err());
        let long = Duration::from_secs(60);
        let (retry, ()) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(signal.retry(&mut rx, long), async {
                tokio::task::yield_now().await;
                signal.request_stop();
            })
        }).await.unwrap();
        assert!(!retry);
        let signal = PlaybackSignal::new().unwrap();
        let (retry, ()) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(signal.retry(&mut rx, long), async {
                tokio::task::yield_now().await;
                drop(tx);
            })
        }).await.unwrap();
        assert!(!retry);
    }

    #[test]
    fn should_use_tap_is_on_demand_until_verified() {
        assert!(!should_use_tap(false, false, false));
        assert!(should_use_tap(false, false, true));
        assert!(should_use_tap(false, true, false));
        assert!(should_use_tap(false, true, true));
        assert!(!should_use_tap(true, false, true));
        assert!(!should_use_tap(true, true, false));
        assert!(!should_use_tap(true, true, true));
    }

    #[test]
    fn tap_reopen_budget_resets_only_on_callback_progress() {
        let mut recovery = TapRecovery::default();
        let start = Instant::now();
        assert_eq!(recovery.retry_delay(start), None); // Cold start.
        assert!(!recovery.stalled(start, true));
        for delay in [100, 200, 400] {
            assert_eq!(recovery.retry_delay(start), Some(Duration::from_millis(delay)));
            assert!(!recovery.stalled(start, false)); // Reopened, but no callback.
        }
        assert_eq!(recovery.retry_delay(start), None);
        let resumed = start + Duration::from_secs(2);
        assert!(!recovery.stalled(resumed, true));
        assert_eq!(recovery.retry_delay(resumed), Some(Duration::from_millis(100)));
        assert!(!recovery.stalled(start + TapRecovery::STALL, false));
    }

    #[test]
    fn format_reopens_without_callbacks_cannot_restart_the_stall_timer() {
        let mut recovery = TapRecovery::default();
        let start = Instant::now();
        for seconds in 0..3 {
            assert!(!recovery.stalled(start + Duration::from_secs(seconds), false));
        }
        assert!(recovery.stalled(start + TapRecovery::STALL, false));
        assert_eq!(recovery.retry_delay(start + TapRecovery::STALL), None);
    }

    #[test]
    fn explicit_generation_retries_a_rejected_target_once() {
        let mut g = HostVolumeGuard::new();
        g.target = 42;
        g.apply_once(7, |_, _| false);
        assert_eq!(g.last_applied, None);
        g.apply_once(7, |_, _| panic!("automatic retry"));
        g.invalidate_applied(); // New generation with the same target.
        g.apply_once(7, |_, _| true);
        assert_eq!(g.last_applied, Some((7, 42)));
        g.apply_once(7, |_, _| panic!("repeated write after retry"));
        g.invalidate_applied();
        g.apply_once(7, |_, _| false);
        assert_eq!(g.last_applied, None);
        g.apply_once(7, |_, _| panic!("repeated write after rejection"));
    }

    #[test]
    fn rejected_volume_writes_wait_for_a_new_device_or_target() {
        let mut g = HostVolumeGuard::new();
        g.target = 42;
        g.apply_once(7, |_, _| false);
        assert_eq!(g.last_attempted, Some((7, 42)));
        assert_eq!(g.last_applied, None);
        g.apply_once(7, |_, _| panic!("repeated write"));
        assert_eq!(g.report((68, false), true), Some((68, false)));
        g.apply_once(8, |_, _| true);
        assert_eq!(g.last_applied, Some((8, 42)));
        g.target = 30;
        g.apply_once(8, |_, _| false);
        assert_eq!(g.last_attempted, Some((8, 30)));
        g.apply_once(8, |_, _| panic!("repeated write after an earlier success"));
    }

    #[test]
    fn volume_poll_resyncs_even_if_the_viewer_dropped_multiple_reports() {
        let mut g = HostVolumeGuard::new();
        let actual = (68, true);
        assert_eq!(g.report(actual, true), Some(actual));
        assert_eq!(g.report(actual, true), None); // Passive, no volume target.
        g.target = 42;
        assert_eq!(g.report(actual, false), None); // Unchanged command echo.
        assert_eq!(g.report(actual, true), Some(actual)); // Still dragging.
        assert_eq!(g.report(actual, true), Some(actual)); // Released since last poll.
        assert_eq!(g.report((43, false), false), Some((43, false)));
        assert_eq!(g.report((43, false), false), None);
    }

    #[test]
    fn host_volume_guard_silenced_detection() {
        let mut g = HostVolumeGuard::new();
        assert!(!g.is_output_silenced());

        g.last_reported = Some((50, false));
        assert!(!g.is_output_silenced());

        g.last_reported = Some((50, true));
        assert!(g.is_output_silenced());

        g.last_reported = Some((0, false));
        assert!(g.is_output_silenced());
    }
}
