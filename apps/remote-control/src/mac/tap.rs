//! macOS 14.2+ Core Audio Process Tap: captures system audio pre-volume and
//! pre-mute, excluding our own process to prevent feedback loops. All 14.2+
//! symbols are resolved dynamically at runtime so binaries with
//! `LSMinimumSystemVersion = 13.0` still load cleanly on macOS 13.x and fall
//! back to ScreenCaptureKit.

use std::{
    cell::UnsafeCell,
    ffi::c_void,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use anyhow::{Result, anyhow, bail};
use objc2::{
    msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyClass, AnyObject},
    sel,
};
use objc2_foundation::{NSArray, NSNumber, NSString};

use crate::{
    macmedia::{CFArrayCreate, CFRelease, kCFBooleanFalse, kCFBooleanTrue, kCFTypeArrayCallBacks},
    macsck::Sound,
    macsys::{CFDictionaryCreate, kCFTypeDictionaryKeyCallBacks, kCFTypeDictionaryValueCallBacks},
};

const fn fcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

const SYSTEM_OBJECT: u32 = 1;
const SCOPE_GLOBAL: u32 = fcc(b"glob");
const SCOPE_INPUT: u32 = fcc(b"inpt");
const ELEMENT_MAIN: u32 = 0;

const PROP_TRANSLATE_PID_TO_PROCESS: u32 = fcc(b"id2p");
const PROP_DEFAULT_OUTPUT: u32 = fcc(b"dOut");
const PROP_TAP_FORMAT: u32 = fcc(b"tfmt");
const PROP_STREAM_FORMAT: u32 = fcc(b"sfmt");
const PROP_DEVICE_STREAMS: u32 = fcc(b"stm#");
const PROP_NOMINAL_SAMPLE_RATE: u32 = fcc(b"nsrt");
const PROP_DEVICE_IS_ALIVE: u32 = fcc(b"livn");

const FORMAT_LPCM: u32 = fcc(b"lpcm");
const FLAG_IS_FLOAT: u32 = 1;
const FLAG_IS_NON_INTERLEAVED: u32 = 1 << 5;

static AGG_COUNTER: AtomicU64 = AtomicU64::new(1);

type CreateProcessTapFn = unsafe extern "C" fn(*mut AnyObject, *mut u32) -> i32;
type DestroyProcessTapFn = unsafe extern "C" fn(u32) -> i32;

type AudioDeviceIOProc = unsafe extern "C" fn(
    in_device: u32,
    in_now: *const c_void,
    in_input_data: *const AudioBufferListHeader,
    in_input_time: *const c_void,
    out_output_data: *mut c_void,
    in_output_time: *const c_void,
    in_client_data: *mut c_void,
) -> i32;

#[repr(C)]
struct PropAddr {
    selector: u32,
    scope: u32,
    element: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq)]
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

#[repr(C)]
struct AudioBuffer {
    channels: u32,
    size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferListHeader {
    count: u32,
    buffers: [AudioBuffer; 1],
}

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectHasProperty(obj: u32, addr: *const PropAddr) -> u8;
    fn AudioObjectGetPropertyDataSize(
        obj: u32,
        addr: *const PropAddr,
        qual_size: u32,
        qual: *const c_void,
        out_size: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        obj: u32,
        addr: *const PropAddr,
        qual_size: u32,
        qual: *const c_void,
        size: *mut u32,
        out: *mut c_void,
    ) -> i32;
    fn AudioHardwareCreateAggregateDevice(desc: *const c_void, out_device_id: *mut u32) -> i32;
    fn AudioHardwareDestroyAggregateDevice(device_id: u32) -> i32;
    fn AudioDeviceCreateIOProcID(
        device_id: u32,
        proc_: AudioDeviceIOProc,
        client_data: *mut c_void,
        out_proc_id: *mut *mut c_void,
    ) -> i32;
    fn AudioDeviceDestroyIOProcID(device_id: u32, proc_id: *mut c_void) -> i32;
    fn AudioDeviceStart(device_id: u32, proc_id: *mut c_void) -> i32;
    fn AudioDeviceStop(device_id: u32, proc_id: *mut c_void) -> i32;
}


struct CfOwned(*const c_void);

impl CfOwned {
    fn new(ptr: *const c_void) -> Result<Self> {
        if ptr.is_null() {
            bail!("CoreFoundation allocation returned null");
        }
        Ok(Self(ptr))
    }

    fn ptr(&self) -> *const c_void {
        self.0
    }
}

impl Drop for CfOwned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

struct TapSymbols {
    create_tap: CreateProcessTapFn,
    destroy_tap: DestroyProcessTapFn,
    desc_class: &'static AnyClass,
}

fn resolve_tap_symbols() -> Result<TapSymbols> {
    let Some(desc_class) = AnyClass::get(c"CATapDescription") else {
        bail!("CATapDescription class not available (requires macOS 14.2+)");
    };
    let create_ptr = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"AudioHardwareCreateProcessTap".as_ptr()) };
    if create_ptr.is_null() {
        bail!("AudioHardwareCreateProcessTap symbol not available (requires macOS 14.2+)");
    }
    let destroy_ptr = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"AudioHardwareDestroyProcessTap".as_ptr()) };
    if destroy_ptr.is_null() {
        bail!("AudioHardwareDestroyProcessTap symbol not available (requires macOS 14.2+)");
    }
    Ok(TapSymbols {
        create_tap: unsafe { std::mem::transmute::<*mut c_void, CreateProcessTapFn>(create_ptr) },
        destroy_tap: unsafe { std::mem::transmute::<*mut c_void, DestroyProcessTapFn>(destroy_ptr) },
        desc_class,
    })
}

fn get_prop<T: Copy>(obj: u32, selector: u32, scope: u32, element: u32, init: T) -> Option<T> {
    let addr = PropAddr { selector, scope, element };
    let mut v = init;
    let mut size = std::mem::size_of::<T>() as u32;
    unsafe {
        if AudioObjectHasProperty(obj, &addr) == 0 {
            return None;
        }
        (AudioObjectGetPropertyData(obj, &addr, 0, std::ptr::null(), &mut size, &mut v as *mut T as *mut c_void) == 0)
            .then_some(v)
    }
}

fn own_process_audio_object() -> Option<u32> {
    let addr = PropAddr { selector: PROP_TRANSLATE_PID_TO_PROCESS, scope: SCOPE_GLOBAL, element: ELEMENT_MAIN };
    let pid = std::process::id() as i32;
    let mut proc_obj = 0u32;
    let mut out_size = std::mem::size_of::<u32>() as u32;
    let st = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &addr,
            std::mem::size_of::<i32>() as u32,
            &pid as *const i32 as *const c_void,
            &mut out_size,
            &mut proc_obj as *mut u32 as *mut c_void,
        )
    };
    (st == 0 && proc_obj != 0).then_some(proc_obj)
}

fn create_tap(syms: &TapSymbols) -> Result<(u32, String)> {
    autoreleasepool(|_| {
        let excluded: Retained<NSArray<NSNumber>> = match own_process_audio_object() {
            Some(obj_id) => NSArray::from_retained_slice(&[NSNumber::new_u32(obj_id)]),
            None => NSArray::new(),
        };
        let tap_desc = unsafe {
            let alloc: *mut AnyObject = msg_send![syms.desc_class, alloc];
            if alloc.is_null() {
                bail!("CATapDescription alloc returned nil");
            }
            let ptr: *mut AnyObject = msg_send![alloc, initStereoGlobalTapButExcludeProcesses: &*excluded];
            Retained::from_raw(ptr).ok_or_else(|| anyhow!("CATapDescription initStereoGlobalTapButExcludeProcesses returned nil"))?
        };
        unsafe {
            // CATapUnmuted = 0: capture audio without muting tapped processes.
            let _: () = msg_send![&*tap_desc, setMuteBehavior: 0isize];
            let has_private: bool = msg_send![&*tap_desc, respondsToSelector: sel!(setPrivate:)];
            if has_private {
                let _: () = msg_send![&*tap_desc, setPrivate: true];
            }
        }
        let tap_uid = unsafe {
            let uuid: Option<Retained<AnyObject>> = msg_send![&*tap_desc, UUID];
            let uuid = uuid.ok_or_else(|| anyhow!("CATapDescription UUID returned nil"))?;
            let uuid_str: Option<Retained<NSString>> = msg_send![&*uuid, UUIDString];
            uuid_str.ok_or_else(|| anyhow!("CATapDescription UUIDString returned nil"))?.to_string()
        };
        let mut tap_id = 0u32;
        let st = unsafe { (syms.create_tap)(Retained::as_ptr(&tap_desc) as *mut AnyObject, &mut tap_id) };
        if st != 0 || tap_id == 0 {
            bail!("AudioHardwareCreateProcessTap failed (OSStatus {st})");
        }
        Ok((tap_id, tap_uid))
    })
}

fn create_aggregate_device(tap_uid: &str) -> Result<u32> {
    let agg_uid = format!(
        "com.rc.remote-control.tap.{}.{}",
        std::process::id(),
        AGG_COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    let k_sub_uid = CfOwned::new(crate::macsys::cf_string("uid"))?;
    let v_sub_uid = CfOwned::new(crate::macsys::cf_string(tap_uid))?;
    let k_sub_drift = CfOwned::new(crate::macsys::cf_string("drift"))?;

    let sub_keys = [k_sub_uid.ptr(), k_sub_drift.ptr()];
    let sub_vals = [v_sub_uid.ptr(), unsafe { kCFBooleanTrue }];
    let sub_tap_dict = CfOwned::new(unsafe {
        CFDictionaryCreate(
            std::ptr::null(),
            sub_keys.as_ptr(),
            sub_vals.as_ptr(),
            sub_keys.len() as isize,
            &kCFTypeDictionaryKeyCallBacks as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const c_void,
        )
    })?;

    let tap_list_items = [sub_tap_dict.ptr()];
    let tap_list = CfOwned::new(unsafe {
        CFArrayCreate(
            std::ptr::null(),
            tap_list_items.as_ptr(),
            tap_list_items.len() as isize,
            &kCFTypeArrayCallBacks,
        )
    })?;

    let k_uid = CfOwned::new(crate::macsys::cf_string("uid"))?;
    let v_uid = CfOwned::new(crate::macsys::cf_string(&agg_uid))?;
    let k_name = CfOwned::new(crate::macsys::cf_string("name"))?;
    let v_name = CfOwned::new(crate::macsys::cf_string("rc-audio-tap"))?;
    let k_private = CfOwned::new(crate::macsys::cf_string("private"))?;
    let k_stacked = CfOwned::new(crate::macsys::cf_string("stacked"))?;
    let k_autostart = CfOwned::new(crate::macsys::cf_string("tapautostart"))?;
    let k_taps = CfOwned::new(crate::macsys::cf_string("taps"))?;

    let keys = [k_uid.ptr(), k_name.ptr(), k_private.ptr(), k_stacked.ptr(), k_autostart.ptr(), k_taps.ptr()];
    let vals = [
        v_uid.ptr(),
        v_name.ptr(),
        unsafe { kCFBooleanTrue },
        unsafe { kCFBooleanFalse },
        unsafe { kCFBooleanFalse },
        tap_list.ptr(),
    ];
    let agg_dict = CfOwned::new(unsafe {
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            vals.as_ptr(),
            keys.len() as isize,
            &kCFTypeDictionaryKeyCallBacks as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const c_void,
        )
    })?;

    let mut agg_id = 0u32;
    let st = unsafe { AudioHardwareCreateAggregateDevice(agg_dict.ptr(), &mut agg_id) };
    if st != 0 || agg_id == 0 {
        bail!("AudioHardwareCreateAggregateDevice failed (OSStatus {st})");
    }
    Ok(agg_id)
}

fn first_input_stream(agg_id: u32) -> Option<u32> {
    let addr = PropAddr { selector: PROP_DEVICE_STREAMS, scope: SCOPE_INPUT, element: ELEMENT_MAIN };
    let mut size = 0u32;
    unsafe {
        if AudioObjectHasProperty(agg_id, &addr) == 0
            || AudioObjectGetPropertyDataSize(agg_id, &addr, 0, std::ptr::null(), &mut size) != 0
            || size < std::mem::size_of::<u32>() as u32
        {
            return None;
        }
        let count = size as usize / std::mem::size_of::<u32>();
        let mut streams = vec![0u32; count];
        if AudioObjectGetPropertyData(agg_id, &addr, 0, std::ptr::null(), &mut size, streams.as_mut_ptr() as *mut c_void) != 0 {
            return None;
        }
        streams.into_iter().find(|&id| id != 0)
    }
}

fn is_valid_asbd(d: &AudioStreamBasicDescription) -> bool {
    d.sample_rate.is_finite() && d.sample_rate > 0.0 && d.channels_per_frame > 0
}

fn query_input_format(agg_id: u32, tap_asbd: Option<AudioStreamBasicDescription>) -> Result<AudioStreamBasicDescription> {
    let mut asbd = get_prop(agg_id, PROP_STREAM_FORMAT, SCOPE_INPUT, ELEMENT_MAIN, AudioStreamBasicDescription::default())
        .filter(is_valid_asbd)
        .or_else(|| {
            first_input_stream(agg_id)
                .and_then(|s| get_prop(s, PROP_STREAM_FORMAT, SCOPE_GLOBAL, ELEMENT_MAIN, AudioStreamBasicDescription::default()))
                .filter(is_valid_asbd)
        })
        .or_else(|| tap_asbd.filter(is_valid_asbd))
        .ok_or_else(|| anyhow!("could not determine process tap input stream format"))?;

    if !asbd.sample_rate.is_finite() || asbd.sample_rate <= 0.0 {
        if let Some(rate) = get_prop(agg_id, PROP_NOMINAL_SAMPLE_RATE, SCOPE_GLOBAL, ELEMENT_MAIN, 0f64)
            && rate.is_finite()
            && rate > 0.0
        {
            asbd.sample_rate = rate;
        }
    }
    if asbd.format_id != FORMAT_LPCM || (asbd.format_flags & FLAG_IS_FLOAT) == 0 || asbd.bits_per_channel != 32 {
        bail!(
            "unsupported process tap format (id={:#x}, flags={:#x}, bits={})",
            asbd.format_id,
            asbd.format_flags,
            asbd.bits_per_channel
        );
    }
    if !is_valid_asbd(&asbd) {
        bail!("invalid process tap sample rate or channel count");
    }
    Ok(asbd)
}

// The aggregate may continue reporting its previous format while a device
// changes. Track both descriptors and the route, not just the rounded rate.
#[derive(Default, PartialEq)]
struct InputFormat {
    output: Option<u32>,
    tap: Option<AudioStreamBasicDescription>,
    input: AudioStreamBasicDescription,
}

impl InputFormat {
    fn read(agg_id: u32, tap_id: u32) -> Result<Self> {
        let output = get_prop(SYSTEM_OBJECT, PROP_DEFAULT_OUTPUT, SCOPE_GLOBAL, ELEMENT_MAIN, 0u32).filter(|&id| id != 0);
        let tap = get_prop(tap_id, PROP_TAP_FORMAT, SCOPE_GLOBAL, ELEMENT_MAIN, AudioStreamBasicDescription::default())
            .filter(is_valid_asbd);
        let input = query_input_format(agg_id, tap)?;
        Ok(Self { output, tap, input })
    }

    fn changed(&mut self, current: Self) -> bool {
        if self.input != current.input {
            return true;
        }
        // Optional properties can appear late or briefly disappear. Keep the
        // first known values so we still catch subsequent route/layout changes.
        if let Some(output) = current.output && *self.output.get_or_insert(output) != output {
            return true;
        }
        if let Some(tap) = current.tap {
            if let Some(previous) = self.tap {
                return previous != tap;
            }
            self.tap = Some(tap);
            return tap.sample_rate != self.input.sample_rate
                || tap.channels_per_frame != self.input.channels_per_frame
                || (tap.format_flags ^ self.input.format_flags) & FLAG_IS_NON_INTERLEAVED != 0;
        }
        false
    }
}

// Limit both callback work and queued latency. A packet is kept whole or dropped.
const TAP_SLOTS: usize = 8;
const MAX_FRAMES: usize = 8192;
const EMPTY: u8 = 0;
const BUSY: u8 = 1;
const READY: u8 = 2;

fn extract_interleaved_into(
    buffers: &[(&[f32], u32)], expected_channels: u16, non_interleaved: bool, dst: &mut [f32],
) -> Option<(u16, usize)> {
    let &(first, first_ch) = buffers.first()?;
    if non_interleaved || (buffers.len() > 1 && first_ch <= 1) {
        let ch = usize::from(expected_channels).min(buffers.len()).clamp(1, 8);
        let planes = buffers.get(..ch)?;
        let frames = planes.iter().map(|(src, _)| src.len()).max()?;
        let n = frames.checked_mul(ch)?;
        if n == 0 { return None; }
        let out = dst.get_mut(..n)?;
        for (lane, &(src, _)) in planes.iter().enumerate() {
            let mut samples = src.iter().copied();
            for sample in out.iter_mut().skip(lane).step_by(ch) {
                *sample = samples.next().unwrap_or(0.0);
            }
        }
        Some((ch as u16, n))
    } else {
        let ch = (if first_ch == 0 { u32::from(expected_channels) } else { first_ch }).clamp(1, 8) as usize;
        let n = first.len() / ch * ch;
        if n == 0 { return None; }
        dst.get_mut(..n)?.copy_from_slice(first.get(..n)?);
        Some((ch as u16, n))
    }
}

struct Block {
    samples: Box<[f32]>,
    len: usize,
}

struct Slot {
    state: AtomicU8,
    block: UnsafeCell<Block>,
}

// SAFETY: The sole accessor of a block is the thread that transitioned its
// slot to BUSY. Release relinquishes it; the next successful acquire sees
// the completed samples (READY) or the completed read (EMPTY).
unsafe impl Sync for Slot {}

struct Ring {
    slots: [Slot; TAP_SLOTS],
    write: AtomicUsize,
}

impl Ring {
    fn new(samples_per_slot: usize) -> Self {
        Self {
            slots: std::array::from_fn(|_| Slot {
                state: AtomicU8::new(EMPTY),
                block: UnsafeCell::new(Block { samples: vec![0.0; samples_per_slot].into_boxed_slice(), len: 0 }),
            }),
            write: AtomicUsize::new(0),
        }
    }

    fn push(&self, buffers: &[(&[f32], u32)], channels: u16, planar: bool) -> bool {
        let index = self.write.load(Ordering::Acquire);
        let slot = &self.slots[index % TAP_SLOTS];
        // One device IOProc produces. Even an overlapping invocation never
        // spins or aliases a slot: a failed reservation drops this packet.
        if slot.state.compare_exchange(EMPTY, BUSY, Ordering::Acquire, Ordering::Relaxed).is_err() {
            return false;
        }
        if self.write.load(Ordering::Acquire) != index {
            slot.state.store(EMPTY, Ordering::Release);
            return false;
        }
        // SAFETY: EMPTY -> BUSY exclusively reserved this block for writing.
        let block = unsafe { &mut *slot.block.get() };
        let Some((ch, n)) = extract_interleaved_into(buffers, channels, planar, &mut block.samples) else {
            slot.state.store(EMPTY, Ordering::Release);
            return false;
        };
        if channels != ch {
            slot.state.store(EMPTY, Ordering::Release);
            return false;
        }
        block.len = n;
        self.write.store(index.wrapping_add(1), Ordering::Release);
        slot.state.store(READY, Ordering::Release);
        true
    }

    // Only the worker consumes packets. Release the slot before calling the sink.
    fn pop(&self, read: &mut usize) -> Option<Vec<f32>> {
        let slot = &self.slots[*read % TAP_SLOTS];
        slot.state.compare_exchange(READY, BUSY, Ordering::Acquire, Ordering::Relaxed).ok()?;
        // SAFETY: READY -> BUSY acquired the initialized block from the producer;
        // no writer can reuse it until the EMPTY release after this copy.
        let block = unsafe { &*slot.block.get() };
        let samples = block.samples[..block.len].to_vec();
        *read = read.wrapping_add(1);
        slot.state.store(EMPTY, Ordering::Release);
        Some(samples)
    }
}

struct IoContext {
    rate: u32,
    channels: u16,
    non_interleaved: bool,
    stopped: AtomicBool,
    callbacks: AtomicU64,
    ring: Ring,
}

impl IoContext {
    fn new(rate: u32, channels: u16, non_interleaved: bool) -> Self {
        Self {
            rate, channels, non_interleaved, stopped: AtomicBool::new(false),
            callbacks: AtomicU64::new(0), ring: Ring::new(MAX_FRAMES * usize::from(channels)),
        }
    }

    fn deliver(&self, mut sink: Box<dyn FnMut(Sound) + Send>) {
        let mut read = 0;
        let mut delay_ms = 1;
        while !self.stopped.load(Ordering::Acquire) {
            if let Some(samples) = self.ring.pop(&mut read) {
                if self.stopped.load(Ordering::Acquire) { break; }
                sink(Sound { rate: self.rate, channels: self.channels, samples });
                delay_ms = 1;
            } else {
                // The IOProc never enters a scheduler or signals a condition
                // variable. Shutdown unparks us immediately, even if just parked.
                std::thread::park_timeout(Duration::from_millis(delay_ms));
                delay_ms = (delay_ms * 2).min(8);
            }
        }
    }
}

// HAL can retain client_data after a failed unregister. Keep only this small
// tombstone in that case, never the sink, PCM storage or worker.
struct Registration {
    state: AtomicU8,
    ctx: *const IoContext,
    #[cfg(test)]
    _drop_probe: Option<Arc<()>>,
}

const IN_CALLBACK: u8 = 1;
const RETIRED: u8 = 2;

struct CallbackLease<'a>(&'a AtomicU8);

impl Drop for CallbackLease<'_> {
    fn drop(&mut self) {
        self.0.fetch_and(!IN_CALLBACK, Ordering::Release);
    }
}

impl Registration {
    fn new(ctx: &IoContext) -> Self {
        Self {
            state: AtomicU8::new(0), ctx,
            #[cfg(test)]
            _drop_probe: None,
        }
    }

    fn enter(&self) -> Option<CallbackLease<'_>> {
        // A late or overlapping IO cycle returns immediately. This admission
        // bit lets teardown wait for an earlier cycle without blocking audio.
        self.state.compare_exchange(0, IN_CALLBACK, Ordering::Acquire, Ordering::Relaxed).ok()?;
        Some(CallbackLease(&self.state))
    }
}

unsafe extern "C" fn io_proc(
    _in_device: u32,
    _in_now: *const c_void,
    in_input_data: *const AudioBufferListHeader,
    _in_input_time: *const c_void,
    _out_output_data: *mut c_void,
    _in_output_time: *const c_void,
    in_client_data: *mut c_void,
) -> i32 {
    if in_input_data.is_null() || in_client_data.is_null() { return 0; }
    // SAFETY: The registration is held until HAL unregisters; if that fails
    // its retired tombstone is retained for any future callback.
    let registration = unsafe { &*in_client_data.cast::<Registration>() };
    let Some(_lease) = registration.enter() else { return 0; };
    // SAFETY: Capture keeps the context alive until retirement has excluded
    // new leases and all previous leases have ended (including early returns).
    let ctx = unsafe { &*registration.ctx };
    if ctx.stopped.load(Ordering::Acquire) { return 0; }
    // SAFETY: CoreAudio supplies an aligned C AudioBufferList for this IO cycle.
    let n = unsafe { (*in_input_data).count as usize };
    if !(1..=8).contains(&n) { return 0; }
    // SAFETY: The C list's trailing array contains count initialized descriptors
    // and remains valid throughout the callback; do not form a Rust header ref.
    let buffers = unsafe {
        let ptr = std::ptr::addr_of!((*in_input_data).buffers).cast::<AudioBuffer>();
        std::slice::from_raw_parts(ptr, n)
    };
    let mut slices: [(&[f32], u32); 8] = [(&[], 0); 8];
    for (slot, b) in slices.iter_mut().zip(buffers) {
        let data = b.data.cast::<f32>();
        let bytes = b.size as usize;
        if data.is_null() || bytes == 0 {
            *slot = (&[], b.channels); // Preserve missing plane positions.
        } else {
            if !data.is_aligned() || bytes % size_of::<f32>() != 0 { return 0; }
            // SAFETY: CoreAudio owns these readable bytes for this IO cycle.
            // The negotiated PCM format is f32; alignment and size were checked.
            *slot = (unsafe { std::slice::from_raw_parts(data, bytes / size_of::<f32>()) }, b.channels);
        }
    }
    if ctx.ring.push(&slices[..n], ctx.channels, ctx.non_interleaved) {
        ctx.callbacks.fetch_add(1, Ordering::Relaxed);
    }
    0
}

/// Active Core Audio Process Tap capture. Dropping stops IO, destroys the
/// IOProc, aggregate device, and tap, then frees the callback context.
pub struct Capture {
    tap_id: u32,
    agg_id: u32,
    proc_id: Option<*mut c_void>,
    ctx: Option<Arc<IoContext>>,
    worker: Option<JoinHandle<()>>,
    // From Box::into_raw; keep ownership raw while HAL may access client_data.
    registration: *mut Registration,
    destroy_tap: DestroyProcessTapFn,
    format: InputFormat,
}

// SAFETY: CoreAudio IDs and IOProcID can be stopped and destroyed on another
// thread. The stable registration shares only atomic state and a pointer to
// its retained Sync context; the worker owns the Send sink and is joined.
unsafe impl Send for Capture {}

impl Capture {
    pub fn start(sink: Box<dyn FnMut(Sound) + Send>) -> Result<Self> {
        let syms = resolve_tap_symbols()?;
        let (tap_id, tap_uid) = create_tap(&syms)?;
        // Wrap tap_id in Self immediately so every subsequent failure cleans up via Drop.
        let mut cap = Self {
            tap_id,
            agg_id: 0,
            proc_id: None,
            ctx: None,
            worker: None,
            registration: std::ptr::null_mut(),
            destroy_tap: syms.destroy_tap,
            format: InputFormat::default(),
        };

        cap.agg_id = create_aggregate_device(&tap_uid)?;
        cap.format = InputFormat::read(cap.agg_id, tap_id)?;
        let asbd = cap.format.input;
        let sample_rate = cap.sample_rate();
        let channels = asbd.channels_per_frame.clamp(1, 8) as u16;
        let non_interleaved = (asbd.format_flags & FLAG_IS_NON_INTERLEAVED) != 0;

        let ctx = Arc::new(IoContext::new(sample_rate, channels, non_interleaved));
        cap.registration = Box::into_raw(Box::new(Registration::new(&ctx)));
        cap.ctx = Some(Arc::clone(&ctx));
        cap.worker = Some(std::thread::Builder::new().name("tap-delivery".into())
            .spawn(move || ctx.deliver(sink))?);

        let mut proc_id = std::ptr::null_mut();
        // SAFETY: cap owns the aggregate and keeps the raw allocation and its
        // context valid through unregistration and callback drain.
        let st = unsafe { AudioDeviceCreateIOProcID(cap.agg_id, io_proc, cap.registration.cast(), &mut proc_id) };
        if st != 0 || proc_id.is_null() {
            bail!("AudioDeviceCreateIOProcID failed (OSStatus {st})");
        }
        cap.proc_id = Some(proc_id);

        // SAFETY: The IOProc ID was successfully registered on this aggregate.
        let st = unsafe { AudioDeviceStart(cap.agg_id, proc_id) };
        if st != 0 {
            bail!("AudioDeviceStart failed (OSStatus {st})");
        }

        Ok(cap)
    }

    pub fn sample_rate(&self) -> u32 {
        self.format.input.sample_rate.round() as u32
    }

    // On the capture loop, never the realtime IOProc. A failed re-read also
    // invalidates queued data: reopening starts with a fresh channel and DSP.
    pub fn format_changed(&mut self) -> bool {
        match InputFormat::read(self.agg_id, self.tap_id) {
            Ok(current) => self.format.changed(current),
            Err(e) => {
                crate::log!("audio capture: tap format recheck failed: {e:#}");
                true
            }
        }
    }

    pub fn callbacks_seen(&self) -> u64 {
        self.ctx.as_ref().map_or(0, |ctx| ctx.callbacks.load(Ordering::Relaxed))
    }

    pub fn stopped(&self) -> bool {
        if self.agg_id == 0 {
            return true;
        }
        get_prop(self.agg_id, PROP_DEVICE_IS_ALIVE, SCOPE_GLOBAL, ELEMENT_MAIN, 1u32).is_some_and(|alive| alive == 0)
    }

    fn close(&mut self) {
        let unregister = |agg, proc_id| {
            // SAFETY: close_with consumes this capture's registered IOProc ID
            // exactly once, with the registration and context still alive.
            unsafe {
                log_status("AudioDeviceStop", agg, AudioDeviceStop(agg, proc_id));
                log_status("AudioDeviceDestroyIOProcID", agg, AudioDeviceDestroyIOProcID(agg, proc_id))
            }
        };
        // SAFETY: unregister reports the result of HAL's destroy call.
        unsafe { self.close_with(unregister) };
    }

    // SAFETY: unregister may return true only when HAL can no longer call the
    // IOProc with its client_data; a false result keeps the registration alive.
    unsafe fn close_with(&mut self, unregister: impl FnOnce(u32, *mut c_void) -> bool) {
        let reg = std::mem::replace(&mut self.registration, std::ptr::null_mut());
        if !reg.is_null() {
            // SAFETY: from into_raw and not reclaimed yet. Touch only atomic
            // state through a shared access; HAL may still be using this pointer.
            unsafe { (*reg).state.fetch_or(RETIRED, Ordering::AcqRel) };
        }
        let ctx = self.ctx.take();
        let agg = std::mem::take(&mut self.agg_id);
        let tap = std::mem::take(&mut self.tap_id);
        if let Some(ctx) = &ctx {
            ctx.stopped.store(true, Ordering::Release);
        }
        // No IOProc ID means startup never registered one: the allocation
        // still belongs to us even if spawning the worker or registration failed.
        let unregistered = self.proc_id.take().is_none_or(|id| unregister(agg, id));
        // SAFETY: These IDs belong to this capture, and take() makes teardown
        // one-shot. The IOProc context remains retained throughout these calls.
        unsafe {
            if agg != 0 {
                log_status("AudioHardwareDestroyAggregateDevice", agg, AudioHardwareDestroyAggregateDevice(agg));
            }
            if tap != 0 {
                log_status("AudioHardwareDestroyProcessTap", tap, (self.destroy_tap)(tap));
            }
        }
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            if worker.join().is_err() {
                crate::log!("audio capture: tap delivery worker panicked");
            }
        }
        if !reg.is_null() {
            // SAFETY: the allocation is still live. Retirement bars new leases;
            // only the non-RT owner waits for a previously admitted callback.
            while unsafe { (*reg).state.load(Ordering::Acquire) } & IN_CALLBACK != 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
            if unregistered {
                // SAFETY: HAL never registered this pointer or has unregistered
                // it, no lease remains, and replace() gave us its sole ownership.
                unsafe { drop(Box::from_raw(reg)) };
            } else {
                // HAL might call again; keep only the retired registration.
                crate::log!("audio capture: retaining retired IOProc registration to avoid use-after-free");
            }
        }
        drop(ctx);
    }
}

fn log_status(operation: &str, id: u32, status: i32) -> bool {
    if status != 0 {
        crate::log!("audio capture: {operation}({id}) failed (OSStatus {status})");
    }
    status == 0
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_frames_count_as_callbacks() {
        let ctx = IoContext::new(48_000, 2, false);
        let reg = Registration::new(&ctx);
        let null = std::ptr::null_mut();
        // SAFETY: The synthetic C list and its sample backing outlive each call.
        let run = |list: *const AudioBufferListHeader| unsafe {
            io_proc(0, null, list, null, null, null, std::ptr::addr_of!(reg).cast_mut().cast());
            ctx.callbacks.load(Ordering::Relaxed)
        };
        let mut list = AudioBufferListHeader {
            count: 0,
            buffers: [AudioBuffer { channels: 2, size: 8, data: null }],
        };
        assert_eq!(run(std::ptr::null()), 0);
        assert_eq!(run(&list), 0);
        list.count = 1;
        assert_eq!(run(&list), 0);
        let mut stereo = [0.0f32; 2];
        list.buffers[0].data = stereo.as_mut_ptr().cast();
        list.buffers[0].size = 4; // Half a stereo frame.
        assert_eq!(run(&list), 0);
        list.buffers[0].size = 8;
        list.buffers[0].channels = 1; // A different format cannot advance the counter.
        assert_eq!(run(&list), 0);
        list.buffers[0].channels = 2;
        assert_eq!(run(&list), 1); // Silence is still a valid frame.
        ctx.stopped.store(true, Ordering::Release);
        assert_eq!(run(&list), 1);
    }

    #[test]
    fn callback_zero_fills_a_missing_plane_but_skips_an_empty_packet() {
        #[repr(C)]
        struct Stereo { count: u32, buffers: [AudioBuffer; 2] }
        let ctx = IoContext::new(48_000, 2, true);
        let reg = Registration::new(&ctx);
        let mut read = 0;
        let null = std::ptr::null_mut();
        // SAFETY: Stereo has the C header layout and two initialized descriptors.
        let run = |list: &Stereo| unsafe {
            io_proc(0, null, std::ptr::from_ref(list).cast(), null, null, null, std::ptr::addr_of!(reg).cast_mut().cast());
            ctx.callbacks.load(Ordering::Relaxed)
        };
        let mut right = [0.5f32, -0.25];
        let mut list = Stereo { count: 2, buffers: [
            AudioBuffer { channels: 1, size: 8, data: null },
            AudioBuffer { channels: 1, size: 0, data: right.as_mut_ptr().cast() },
        ] };
        assert_eq!(run(&list), 0);
        assert!(ctx.ring.pop(&mut read).is_none());
        list.buffers[1].size = 8;
        assert_eq!(run(&list), 1);
        assert_eq!(ctx.ring.pop(&mut read).unwrap(), [0.0, 0.5, 0.0, -0.25]);
        list.buffers[0] = AudioBuffer { channels: 1, size: 0, data: right.as_mut_ptr().cast() };
        list.buffers.swap(0, 1);
        assert_eq!(run(&list), 2);
        assert_eq!(ctx.ring.pop(&mut read).unwrap(), [0.5, 0.0, -0.25, 0.0]);
    }

    #[test]
    fn format_snapshot_detects_route_and_layout_changes() {
        let pcm = AudioStreamBasicDescription {
            sample_rate: 48_000.0, channels_per_frame: 2, ..Default::default()
        };
        let snapshot = || InputFormat { output: Some(1), tap: Some(pcm), input: pcm };
        let mut current = snapshot();
        assert!(current == snapshot());
        current.output = Some(2);
        assert!(current != snapshot());
        current = snapshot();
        current.input.sample_rate = 44_100.0;
        assert!(current != snapshot());
        current = snapshot();
        current.tap.as_mut().unwrap().format_flags ^= FLAG_IS_NON_INTERLEAVED;
        assert!(current != snapshot());
    }

    #[test]
    fn optional_metadata_is_learned_without_losing_real_format_changes() {
        let pcm = AudioStreamBasicDescription {
            sample_rate: 48_000.0, channels_per_frame: 2, ..Default::default()
        };
        let missing = || InputFormat { input: pcm, ..Default::default() };
        let known = || InputFormat { output: Some(7), tap: Some(pcm), input: pcm };
        let mut baseline = missing();
        assert!(!baseline.changed(known()));
        assert!(!baseline.changed(missing()));
        assert!(!baseline.changed(known()));
        assert!(baseline.changed(InputFormat { output: Some(8), ..known() }));
        assert!(baseline.changed(InputFormat {
            tap: Some(AudioStreamBasicDescription { sample_rate: 44_100.0, ..pcm }), ..known()
        }));
        assert!(baseline.changed(InputFormat {
            input: AudioStreamBasicDescription { channels_per_frame: 1, ..pcm }, ..missing()
        }));
        for tap in [
            AudioStreamBasicDescription { sample_rate: 44_100.0, ..pcm },
            AudioStreamBasicDescription { channels_per_frame: 1, ..pcm },
            AudioStreamBasicDescription { format_flags: FLAG_IS_NON_INTERLEAVED, ..pcm },
        ] {
            assert!(missing().changed(InputFormat { tap: Some(tap), ..known() }));
        }
    }

    #[test]
    fn partial_start_can_close_twice_after_a_teardown_error() {
        static DESTROYS: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C" fn fail_destroy(_: u32) -> i32 {
            DESTROYS.fetch_add(1, Ordering::Relaxed);
            -1
        }
        let mut cap = Capture {
            tap_id: 11, agg_id: 0, proc_id: None, ctx: None, worker: None, registration: std::ptr::null_mut(),
            destroy_tap: fail_destroy, format: InputFormat::default(),
        };
        cap.close();
        assert!(cap.stopped());
        drop(cap);
        assert_eq!(DESTROYS.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn registration_reclamation_tracks_the_hal_unregister_result() {
        unsafe extern "C" fn unused(_: u32) -> i32 { 0 }
        // No system IDs: only the supplied synthetic unregister can run.
        for (registered, unregister_ok) in [(false, false), (true, true), (true, false)] {
            let ctx = Arc::new(IoContext::new(48_000, 2, false));
            let pcm = Arc::downgrade(&ctx);
            let probe = Arc::new(());
            let allocation = Arc::downgrade(&probe);
            let reg = Box::into_raw(Box::new(Registration {
                _drop_probe: Some(probe), ..Registration::new(&ctx)
            }));
            let mut cap = Capture {
                tap_id: 0, agg_id: 0, proc_id: registered.then(std::ptr::dangling_mut),
                ctx: Some(ctx), worker: None, registration: reg,
                destroy_tap: unused, format: InputFormat::default(),
            };
            let mut called = false;
            if registered {
                let unregister = |_, _| {
                    called = true;
                    assert!(allocation.upgrade().is_some());
                    // SAFETY: the synthetic HAL still holds this live registration.
                    assert_eq!(unsafe { (*reg).state.load(Ordering::Acquire) }, RETIRED);
                    unregister_ok
                };
                // SAFETY: no real IOProc exists, and no synthetic callback is
                // issued after a successful unregister.
                unsafe { cap.close_with(unregister) };
                assert!(cap.registration.is_null());
            }
            drop(cap); // Also exercises early startup failure and repeated close.
            assert_eq!(called, registered);
            assert!(pcm.upgrade().is_none());
            if registered && !unregister_ok {
                assert!(allocation.upgrade().is_some());
                // SAFETY: our synthetic HAL still owns a live tombstone. It must
                // reject late IO without borrowing the already-released context.
                let null = std::ptr::null_mut();
                let list = AudioBufferListHeader { count: 1, buffers: [AudioBuffer { channels: 2, size: 0, data: null }] };
                unsafe { io_proc(0, null, &list, null, null, null, reg.cast()) };
                // SAFETY: only the test can issue callbacks; the last just returned.
                unsafe { drop(Box::from_raw(reg)) };
            }
            assert!(allocation.upgrade().is_none());
        }
    }

    // Existing format regressions now exercise the fixed-buffer implementation;
    // the conversion to Vec is only for comparing expected values in tests.
    fn extract_interleaved_f32(buf: &[(&[f32], u32)], ch: u16, planar: bool) -> Option<(u16, Vec<f32>)> {
        let mut dst = [f32::NAN; 16];
        let (channels, n) = extract_interleaved_into(buf, ch, planar, &mut dst)?;
        Some((channels, dst[..n].to_vec()))
    }

    #[test]
    fn retired_registration_rejects_late_io_without_retaining_pcm() {
        let ctx = Arc::new(IoContext::new(48_000, 2, false));
        let weak = Arc::downgrade(&ctx);
        let reg = Registration::new(&ctx);
        let lease = reg.enter().unwrap();
        assert!(reg.enter().is_none());
        reg.state.fetch_or(RETIRED, Ordering::AcqRel);
        assert_eq!(reg.state.load(Ordering::Acquire), RETIRED | IN_CALLBACK);
        drop(lease);
        assert_eq!(reg.state.load(Ordering::Acquire), RETIRED);
        drop(ctx);
        assert!(weak.upgrade().is_none());
        let null = std::ptr::null_mut();
        let list = AudioBufferListHeader { count: 1, buffers: [AudioBuffer { channels: 2, size: 0, data: null }] };
        // SAFETY: The C list and retired registration are live; retirement
        // prevents the callback from following its now-stale context pointer.
        unsafe { io_proc(0, null, &list, null, null, null, std::ptr::from_ref(&reg).cast_mut().cast()); }
    }

    #[test]
    fn oversized_packets_do_not_partially_update_output_or_publish() {
        let mut out = [7.0; 3];
        let left = [1., 2.];
        let right = [3., 4.];
        assert!(extract_interleaved_into(&[(&left, 1), (&right, 1)], 2, true, &mut out).is_none());
        assert!(extract_interleaved_into(&[(&[1., 2., 3., 4.], 2)], 2, false, &mut out).is_none());
        assert_eq!(out, [7.; 3]);
        let ring = Ring::new(3);
        assert!(!ring.push(&[(&left, 1), (&right, 1)], 2, true));
        let mut pos = 0;
        assert!(ring.pop(&mut pos).is_none());
        assert!(ring.push(&[(&left, 2)], 2, false));
        assert_eq!(ring.pop(&mut pos).unwrap(), left);
    }

    #[test]
    fn spsc_preserves_packets_across_slot_and_counter_wrap() {
        let ring = Ring::new(4);
        let start = usize::MAX - 3;
        ring.write.store(start, Ordering::Release);
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        std::thread::scope(|s| {
            s.spawn(|| {
                for i in 0..8192 {
                    let packet = [i as f32, -(i as f32), i as f32 + 0.5, 0.];
                    while !ring.push(&[(&packet, 2)], 2, false) {
                        assert!(std::time::Instant::now() < deadline, "producer stalled");
                        std::thread::yield_now();
                    }
                }
            });
            let mut read = start;
            for i in 0..8192 {
                let packet = loop {
                    if let Some(packet) = ring.pop(&mut read) { break packet; }
                    assert!(std::time::Instant::now() < deadline, "consumer stalled");
                    std::thread::yield_now();
                };
                assert_eq!(packet, [i as f32, -(i as f32), i as f32 + 0.5, 0.]);
            }
            assert!(ring.pop(&mut read).is_none());
            assert_eq!(read, start.wrapping_add(8192));
        });
    }

    #[test]
    fn stalled_sink_does_not_block_io_and_close_joins_worker() {
        use std::sync::mpsc;
        // Synthetic capture: no tap, aggregate, IO registration or hardware.
        unsafe extern "C" fn unused(_: u32) -> i32 { 0 }
        let ctx = Arc::new(IoContext::new(48_000, 2, false));
        let weak = Arc::downgrade(&ctx);
        let (entered, received) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let delivery = Arc::clone(&ctx);
        let worker = std::thread::spawn(move || {
            let mut first = true;
            delivery.deliver(Box::new(move |sound| {
                if first {
                    first = false;
                    entered.send(sound).unwrap();
                    gate.recv_timeout(Duration::from_secs(5)).unwrap();
                }
            }));
        });
        let cap = Capture {
            tap_id: 0, agg_id: 0, proc_id: None, ctx: Some(Arc::clone(&ctx)), worker: Some(worker),
            registration: Box::into_raw(Box::new(Registration::new(&ctx))),
            destroy_tap: unused, format: InputFormat::default(),
        };
        assert!(ctx.ring.push(&[(&[1., 2.], 2)], 2, false));
        let first = received.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!((first.rate, first.channels), (48_000, 2));
        assert_eq!(first.samples, [1., 2.]);
        for i in 0..TAP_SLOTS {
            assert!(ctx.ring.push(&[(&[i as f32, 0.], 2)], 2, false));
        }
        assert!(!ctx.ring.push(&[(&[-1., 0.], 2)], 2, false));
        let close = std::thread::spawn(move || drop(cap));
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while !ctx.stopped.load(Ordering::Acquire) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(!close.is_finished(), "close must wait for an in-flight sink");
        release.send(()).unwrap();
        close.join().unwrap();
        drop(ctx);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn extract_interleaved_stereo_and_mono() {
        let buf = [0.1f32, -0.1, 0.2, -0.2, 0.3];
        let (ch, out) = extract_interleaved_f32(&[(&buf, 2)], 2, false).unwrap();
        assert_eq!(ch, 2);
        assert_eq!(out, vec![0.1, -0.1, 0.2, -0.2]);

        let mono = [0.25f32, 0.5, -0.75];
        let (ch, out) = extract_interleaved_f32(&[(&mono, 1)], 1, false).unwrap();
        assert_eq!(ch, 1);
        assert_eq!(out, vec![0.25, 0.5, -0.75]);
    }

    #[test]
    fn extract_non_interleaved_stereo_and_mono() {
        let left = [0.1f32, 0.2, 0.3];
        let right = [-0.1f32, -0.2, -0.3];
        let (ch, out) = extract_interleaved_f32(&[(&left, 1), (&right, 1)], 2, true).unwrap();
        assert_eq!(ch, 2);
        assert_eq!(out, vec![0.1, -0.1, 0.2, -0.2, 0.3, -0.3]);

        // Also auto-detects multi-buffer planar layout even if flag wasn't set.
        let (ch, out) = extract_interleaved_f32(&[(&left, 1), (&right, 1)], 2, false).unwrap();
        assert_eq!(ch, 2);
        assert_eq!(out, vec![0.1, -0.1, 0.2, -0.2, 0.3, -0.3]);

        let (ch, out) = extract_interleaved_f32(&[(&left, 1)], 1, true).unwrap();
        assert_eq!(ch, 1);
        assert_eq!(out, vec![0.1, 0.2, 0.3]);

        // Missing/empty first plane preserves second plane with zeros in plane 0.
        let (ch, out) = extract_interleaved_f32(&[(&[], 1), (&right, 1)], 2, true).unwrap();
        assert_eq!(ch, 2);
        assert_eq!(out, vec![0.0, -0.1, 0.0, -0.2, 0.0, -0.3]);
    }

    #[test]
    fn extract_empty_returns_none() {
        assert!(extract_interleaved_f32(&[], 2, false).is_none());
        assert!(extract_interleaved_f32(&[(&[], 2)], 2, false).is_none());
        assert!(extract_interleaved_f32(&[(&[], 1), (&[], 1)], 2, true).is_none());
    }
}
