//! Session-owned PulseAudio / PipeWire-Pulse streams. Capture opens only a verified
//! output monitor, never a microphone; no audio server is autospawned.
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    io::{Read, Write},
    os::{fd::AsRawFd, unix::net::UnixStream},
    rc::Rc,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use super::{
    PlayerSignal,
    codec::{
        CODEC_OPUS, CODEC_PCM24, Encoder, FRAME_SAMPLES, MAX_PACKET_BYTES, SAMPLE_RATE, SilenceGate, decode_pcm24,
        encode_pcm24, normalize_lossless_rate,
    },
    config::AudioSession,
};
use crate::{log, proto::HOST_VOL_UNCHANGED};
use anyhow::{Context as _, Result, ensure};
use bytes::Bytes;
use iroh::endpoint::RecvStream;
use libpulse_binding as pa;
use pa::{
    callbacks::ListResult,
    context::{self, Context},
    def::BufferAttr,
    mainloop::{
        api::Mainloop as _,
        events::{io, timer::TimeEvent},
        standard::{Mainloop, MainloopInternal},
    },
    operation::{Operation, State},
    sample::{Format, Spec},
    stream::{self, FlagSet, PeekResult, SeekMode, Stream},
    time::MonotonicTs,
    volume::{ChannelVolumes, Volume},
};
use rc_audio::{AudioPlayout, DecodedFrame, PushEvent, apply_gain_ramp, parse_wire_packets, volume_gain};
use rc_stream::wire::T_AUDIO_PCM24;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, error::TryRecvError};

type Inner = pa::mainloop::api::MainloopInner<MainloopInternal>;

struct Pulse {
    ctx: Context,
    _timer: TimeEvent<Inner>,
    ml: Mainloop,
}

impl Pulse {
    fn connect(tick: Duration) -> Result<Self> {
        let mut ml = Mainloop::new().context("PulseAudio mainloop")?;
        // A watchdog for pending server operations and sticky control flags on a
        // suspended device. Audio itself is scheduled by the read/write callbacks.
        let timer = ml
            .new_timer_event_rt(
                MonotonicTs::now() + tick,
                Box::new(move |mut t| t.restart_rt(MonotonicTs::now() + tick)),
            )
            .context("PulseAudio timer")?;
        let mut ctx = Context::new(&ml, "Remote Control").context("PulseAudio context")?;
        ctx.connect(None, context::FlagSet::NOAUTOSPAWN, None)?;
        let mut p = Self { ctx, _timer: timer, ml };
        p.wait(|p| Ok(p.ctx.get_state() == context::State::Ready))?;
        Ok(p)
    }

    fn step(&mut self) -> Result<()> {
        ensure!(self.ml.iterate(true).is_success(), "PulseAudio mainloop stopped");
        ensure!(
            !matches!(
                self.ctx.get_state(),
                context::State::Failed | context::State::Terminated
            ),
            "PulseAudio connection lost: {}",
            self.ctx.errno()
        );
        Ok(())
    }

    fn wait(&mut self, ready: impl Fn(&Self) -> Result<bool>) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !ready(self)? {
            ensure!(Instant::now() < deadline, "PulseAudio server timed out");
            self.step()?;
        }
        Ok(())
    }

    fn finish<F: ?Sized>(&mut self, mut op: Operation<F>) -> Result<()> {
        if let Err(e) = self.wait(|_| Ok(op.get_state() != State::Running)) {
            if op.get_state() == State::Running {
                op.cancel();
            }
            return Err(e);
        }
        ensure!(op.get_state() == State::Done, "PulseAudio operation cancelled");
        Ok(())
    }

    fn sink(&mut self, index: Option<u32>) -> Result<Sink> {
        let result = Rc::new(RefCell::new(None));
        let slot = result.clone();
        let collect = move |item: ListResult<&pa::context::introspect::SinkInfo>| {
            if let ListResult::Item(s) = item {
                *slot.borrow_mut() = Some(Sink {
                    index: s.index,
                    monitor: s.monitor_source_name.as_deref().map(str::to_owned),
                    rate: s.sample_spec.rate,
                    volumes: s.volume,
                    mute: s.mute,
                });
            }
        };
        let info = self.ctx.introspect();
        let op = match index {
            None => info.get_sink_info_by_name("@DEFAULT_SINK@", collect),
            Some(i) => info.get_sink_info_by_index(i, collect),
        };
        self.finish(op)?;
        result.take().context("PulseAudio output unavailable")
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        self.ctx.disconnect();
    }
}

struct Sink {
    index: u32,
    monitor: Option<String>,
    rate: u32,
    volumes: ChannelVolumes,
    mute: bool,
}

impl Sink {
    fn state(&self) -> (u8, bool) {
        (
            ((self.volumes.max().0.min(Volume::NORMAL.0) * 100 + Volume::NORMAL.0 / 2) / Volume::NORMAL.0) as u8,
            self.mute,
        )
    }
}

pub struct HostVolumeGuard {
    pulse: Option<Pulse>,
    sink: Option<Sink>,
    target: u8,
    attempted: Option<(u32, u8)>,
    reported: Option<(u8, bool)>,
}

impl Default for HostVolumeGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl HostVolumeGuard {
    pub fn new() -> Self {
        Self {
            pulse: None,
            sink: None,
            target: HOST_VOL_UNCHANGED,
            attempted: None,
            reported: None,
        }
    }

    pub fn invalidate_applied(&mut self) {
        self.attempted = None;
    }

    pub fn set_target(&mut self, target: u8) -> Option<(u8, bool)> {
        let target = if target <= 100 { target } else { HOST_VOL_UNCHANGED };
        if target == self.target && (target == HOST_VOL_UNCHANGED || self.attempted.is_some()) {
            return None;
        }
        self.target = target;
        self.attempted = None;
        self.observe(false)
    }

    pub fn poll(&mut self) -> Option<(u8, bool)> {
        self.observe(true)
    }

    fn observe(&mut self, polling: bool) -> Option<(u8, bool)> {
        match self.sample(polling) {
            Ok(state) => state,
            Err(e) => {
                log!("host volume: {e:#}");
                self.pulse = None;
                self.attempted = None;
                None
            }
        }
    }

    fn sample(&mut self, polling: bool) -> Result<Option<(u8, bool)>> {
        if self.pulse.is_none() {
            self.pulse = Some(Pulse::connect(Duration::from_secs(1))?);
        }
        let p = self.pulse.as_mut().unwrap();
        let mut sink = p.sink(None)?;
        let key = (sink.index, self.target);
        if self.target <= 100 && self.attempted != Some(key) {
            self.attempted = Some(key);
            let mut ctl = p.ctx.introspect();
            let accepted = Rc::new(Cell::new(true));
            let ack = || {
                let result = accepted.clone();
                Some(Box::new(move |ok: bool| {
                    result.set(ok);
                    if !ok {
                        log!("PulseAudio rejected host volume change");
                    }
                }) as Box<dyn FnMut(bool)>)
            };
            if self.target > 0 {
                let mut volumes = sink.volumes;
                volumes
                    .scale(Volume(Volume::NORMAL.0 * self.target as u32 / 100))
                    .context("PulseAudio channel volumes")?;
                p.finish(ctl.set_sink_volume_by_index(sink.index, &volumes, ack()))?;
            }
            // Do not unmute at the old loudness if the volume write failed.
            if accepted.get() && sink.mute != (self.target == 0) {
                p.finish(ctl.set_sink_mute_by_index(sink.index, self.target == 0, ack()))?;
            }
            sink = p.sink(None)?;
        }
        let state = sink.state();
        self.sink = Some(sink);
        let changed = self.reported.replace(state) != Some(state);
        Ok((changed || (polling && self.target <= 100)).then_some(state))
    }
}

pub struct CaptureState {
    pub stop: AtomicBool,
    pub enabled: AtomicBool,
    pub channels: AtomicU8,
    pub lossless: AtomicBool,
    pub max_rate_hz: AtomicU32,
    pub host_volume: AtomicU8,
    pub host_volume_gen: AtomicU32,
    pub red_level: Arc<AtomicU8>,
    wake: OnceLock<(UnixStream, UnixStream)>,
}

impl CaptureState {
    pub fn new(enabled: bool, channels: u8, lossless: bool) -> Self {
        Self::new_with_red_level(enabled, channels, lossless, Arc::new(AtomicU8::new(0)))
    }
    pub fn new_with_red_level(enabled: bool, channels: u8, lossless: bool, red_level: Arc<AtomicU8>) -> Self {
        Self {
            stop: false.into(),
            enabled: enabled.into(),
            channels: channels.clamp(1, 2).into(),
            lossless: lossless.into(),
            max_rate_hz: 0.into(),
            host_volume: HOST_VOL_UNCHANGED.into(),
            host_volume_gen: 0.into(),
            red_level,
            wake: OnceLock::new(),
        }
    }
    pub fn notify(&self) {
        if let Some((_, tx)) = self.wake.get() {
            let mut tx = tx;
            if let Err(e) = tx.write(&[1])
                && e.kind() != std::io::ErrorKind::WouldBlock
            {
                log!("audio capture wake: {e}");
            }
        }
    }
    fn listen(&self, p: &mut Pulse) -> Result<io::IoEvent<Inner>> {
        if self.wake.get().is_none() {
            let pair = UnixStream::pair()?;
            pair.0.set_nonblocking(true)?;
            pair.1.set_nonblocking(true)?;
            self.wake.set(pair).expect("single capture worker");
        }
        let mut reader = self.wake.get().unwrap().0.try_clone()?;
        p.ml.new_io_event(
            reader.as_raw_fd(),
            io::FlagSet::INPUT,
            Box::new(move |_, _, _| {
                let mut bytes = [0; 128];
                loop {
                    match reader.read(&mut bytes) {
                        Ok(0) => break,
                        Ok(_) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                        Err(e) => {
                            log!("audio capture wake read: {e}");
                            break;
                        }
                    }
                }
            }),
        )
        .context("PulseAudio capture wake event")
    }
}

pub enum CaptureEvent<'a> {
    Packet {
        codec: u8,
        seq: u16,
        ch: u8,
        rate: u32,
        payload: &'a [u8],
    },
    HostState {
        volume: u8,
        muted: bool,
    },
}

fn usable(s: &Stream) -> Result<bool> {
    let state = s.get_state();
    ensure!(
        !matches!(state, stream::State::Failed | stream::State::Terminated),
        "PulseAudio stream {state:?}"
    );
    Ok(state == stream::State::Ready)
}

struct DeviceStream {
    stream: Stream,
    ready: Rc<Cell<bool>>,
}

impl Drop for DeviceStream {
    fn drop(&mut self) {
        self.stream.set_read_callback(None);
        self.stream.set_write_callback(None);
        let _ = self.stream.disconnect();
    }
}

impl DeviceStream {
    fn open(p: &mut Pulse, spec: Spec, input: Option<&Sink>) -> Result<Self> {
        let fragment = (spec.rate / 100) * u32::from(spec.channels) * 4;
        let attr = BufferAttr {
            maxlength: fragment * 4,
            tlength: fragment * 2,
            prebuf: fragment,
            minreq: fragment,
            fragsize: fragment,
        };
        let name = if input.is_some() {
            "Share system audio"
        } else {
            "Remote audio"
        };
        let s = Stream::new(&mut p.ctx, name, &spec, None).context("PulseAudio stream")?;
        let mut dev = Self {
            stream: s,
            ready: Rc::new(Cell::new(false)),
        };
        let ready = dev.ready.clone();
        let callback = Some(Box::new(move |_| ready.set(true)) as Box<dyn FnMut(usize)>);
        if let Some(sink) = input {
            let monitor = sink.monitor.as_deref().context("Default output has no monitor")?;
            dev.stream.set_read_callback(callback);
            dev.stream.connect_record(
                Some(monitor),
                Some(&attr),
                FlagSet::DONT_MOVE | FlagSet::START_CORKED | FlagSet::DONT_INHIBIT_AUTO_SUSPEND,
            )?;
            p.wait(|_| usable(&dev.stream))?;
            let idx = dev.stream.get_device_index().context("No monitor source")?;
            let verified = Rc::new(Cell::new(None));
            let checked = verified.clone();
            let op = p.ctx.introspect().get_source_info_by_index(idx, move |item| {
                if let ListResult::Item(source) = item {
                    checked.set(source.monitor_of_sink);
                }
            });
            p.finish(op)?;
            ensure!(
                verified.get() == Some(sink.index),
                "PulseAudio substituted an unverified monitor"
            );
        } else {
            dev.stream.set_write_callback(callback);
            dev.stream
                .connect_playback(None, Some(&attr), FlagSet::ADJUST_LATENCY, None, None)?;
            p.wait(|_| usable(&dev.stream))?;
        }
        Ok(dev)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct CaptureFormat {
    sink: u32,
    rate: u32,
    ch: u8,
    lossless: bool,
}

impl CaptureFormat {
    fn for_sink(sink: &Sink, shared: &CaptureState) -> Self {
        let lossless = shared.lossless.load(Ordering::Relaxed);
        let max = shared.max_rate_hz.load(Ordering::Relaxed);
        let native = normalize_lossless_rate(sink.rate);
        let rate = if !lossless {
            SAMPLE_RATE
        } else if max == 0 {
            native
        } else {
            native.min(normalize_lossless_rate(max))
        };
        Self {
            sink: sink.index,
            rate,
            ch: shared.channels.load(Ordering::Relaxed),
            lossless,
        }
    }

    fn samples(self) -> usize {
        (if self.lossless {
            self.rate as usize / 100
        } else {
            FRAME_SAMPLES
        }) * self.ch as usize
    }
}

pub struct CaptureLoop;

impl CaptureLoop {
    pub fn run(shared: &CaptureState, mut emit: impl FnMut(CaptureEvent<'_>) -> bool) -> Result<()> {
        if shared.stop.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut volume = HostVolumeGuard::new();
        volume.pulse = Some(Pulse::connect(Duration::from_secs(1))?);
        let p = volume.pulse.as_mut().unwrap();
        let _wake = shared.listen(p)?;
        let server_changed = Rc::new(Cell::new(false));
        let dirty = server_changed.clone();
        p.ctx.set_subscribe_callback(Some(Box::new(move |facility, _, _| {
            if facility == Some(context::subscribe::Facility::Server) { dirty.set(true); }
        })));
        let subscribed = Rc::new(Cell::new(false));
        let ack = subscribed.clone();
        let op = p.ctx.subscribe(context::subscribe::InterestMaskSet::SERVER, move |ok| ack.set(ok));
        p.finish(op)?;
        ensure!(subscribed.get(), "PulseAudio refused default-output notifications");
        let mut record: Option<(CaptureFormat, DeviceStream)> = None;
        let mut seq: u16 = 0;
        let mut encoder = Encoder::new(2)?;
        let mut gate = SilenceGate::new();
        let mut pending = Vec::new();
        let mut opus = [0; MAX_PACKET_BYTES];
        let mut packed = Vec::new();
        let mut last_poll = None;
        let mut last_gen = shared.host_volume_gen.load(Ordering::Relaxed);
        loop {
            if shared.stop.load(Ordering::Acquire) {
                return Ok(());
            }
            let generation = shared.host_volume_gen.load(Ordering::Relaxed);
            let target = shared.host_volume.load(Ordering::Relaxed);
            let now = Instant::now();
            let poll = last_poll.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(1));
            if server_changed.replace(false) || poll || generation != last_gen || target != volume.target {
                if generation != last_gen {
                    volume.invalidate_applied();
                }
                last_gen = generation;
                volume.target = target;
                if let Some((volume, muted)) = volume.sample(poll)?
                    && !emit(CaptureEvent::HostState { volume, muted })
                {
                    return Ok(());
                }
                last_poll = Some(now);
            }
            let sink = volume.sink.as_ref().unwrap();
            let p = volume.pulse.as_mut().unwrap();
            let fmt = CaptureFormat::for_sink(sink, shared);
            if !shared.enabled.load(Ordering::Acquire) {
                record = None;
            } else {
                if record.as_ref().is_none_or(|(f, _)| *f != fmt) {
                    record.take();
                    let mut dev = DeviceStream::open(
                        p,
                        Spec {
                            format: Format::F32le,
                            channels: fmt.ch,
                            rate: fmt.rate,
                        },
                        Some(sink),
                    )?;
                    if server_changed.get() || shared.stop.load(Ordering::Acquire) || !shared.enabled.load(Ordering::Acquire) {
                        continue;
                    }
                    p.finish(dev.stream.uncork(None))?;
                    ensure!(!dev.stream.is_corked()?, "PulseAudio monitor stayed corked");
                    record = Some((fmt, dev));
                    pending.clear();
                    gate.reset();
                }
                if server_changed.get() { continue; }
                let (_, dev) = record.as_mut().unwrap();
                usable(&dev.stream)?;
                if dev.ready.replace(false) {
                    while shared.enabled.load(Ordering::Acquire) && !shared.stop.load(Ordering::Acquire) {
                        match dev.stream.peek()? {
                            PeekResult::Empty => break,
                            PeekResult::Hole(_) => {
                                pending.clear();
                                gate.reset();
                            }
                            PeekResult::Data(bytes) => {
                                pending.extend(bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())));
                            }
                        }
                        dev.stream.discard()?;
                        let count = fmt.samples();
                        let mut frames = pending.chunks_exact(count);
                        for frame in frames.by_ref() {
                            if !shared.enabled.load(Ordering::Acquire) || shared.stop.load(Ordering::Acquire) {
                                break;
                            }
                            if !gate.check_hangover(frame, if fmt.lossless { 50 } else { 25 }) {
                                continue;
                            }
                            let (codec, payload) = if fmt.lossless {
                                encode_pcm24(frame, &mut packed);
                                (CODEC_PCM24, packed.as_slice())
                            } else {
                                encoder.set_red_level(shared.red_level.load(Ordering::Relaxed));
                                let n = encoder.encode(fmt.ch, frame, &mut opus)?;
                                (CODEC_OPUS, &opus[..n])
                            };
                            if !emit(CaptureEvent::Packet {
                                codec,
                                seq,
                                ch: fmt.ch,
                                rate: fmt.rate,
                                payload,
                            }) {
                                return Ok(());
                            }
                            seq = seq.wrapping_add(1);
                        }
                        let consumed = pending.len() - frames.remainder().len();
                        pending.drain(..consumed);
                    }
                }
            }
            p.step()?;
        }
    }
}

pub async fn recv_lossless_stream(mut r: RecvStream, tx: UnboundedSender<Bytes>) {
    let mut len = [0; 4];
    while r.read_exact(&mut len).await.is_ok() {
        let n = u32::from_be_bytes(len) as usize;
        if !(8..=65_536).contains(&n) {
            let _ = r.stop(0u32.into());
            break;
        }
        let mut body = vec![0; n];
        if r.read_exact(&mut body).await.is_err() {
            break;
        }
        if body[0] == CODEC_PCM24 {
            body[0] = T_AUDIO_PCM24;
            if tx.send(Bytes::from(body)).is_err() {
                let _ = r.stop(0u32.into());
                break;
            }
        }
    }
}

struct Render {
    playout: AudioPlayout,
    tail: VecDeque<f32>,
    last_sound: Option<Instant>,
    gain: f32,
    samples: Vec<f32>,
    bytes: Vec<u8>,
}

impl Render {
    fn new() -> Result<Self> {
        Ok(Self {
            playout: AudioPlayout::new(false)?,
            tail: VecDeque::new(),
            last_sound: None,
            gain: 0.0,
            samples: Vec::new(),
            bytes: Vec::new(),
        })
    }

    fn reset(&mut self) {
        self.playout.reset();
        self.tail.clear();
        self.last_sound = None;
        self.gain = 0.0;
    }

    fn push(&mut self, d: &Bytes, now: Instant) {
        if let Some(pkts) = parse_wire_packets(d) {
            for pkt in pkts {
                match self.playout.push_packet(pkt, now, self.tail.is_empty()) {
                    PushEvent::None => {}
                    _ => {
                        self.tail.clear();
                        self.gain = 0.0;
                    }
                }
            }
        }
    }

    fn decode_frame(&mut self, now: Instant, buffered_ms: u32) -> bool {
        let Some(frame) = self.playout.next_frame(now, buffered_ms) else { return false };
        let (ch, samples) = match frame {
            DecodedFrame::Opus { ch, samples } => (ch, &*samples),
            DecodedFrame::Pcm24 { ch, payload, .. } => {
                decode_pcm24(&payload, &mut self.samples);
                (ch, self.samples.as_slice())
            }
        };
        if samples.iter().any(|&s| s != 0.0) { self.last_sound = Some(now); }
        if ch == 1 {
            self.tail.extend(samples.iter().flat_map(|&s| [s, s]));
        } else {
            self.tail.extend(samples.iter().copied());
        }
        true
    }

    fn wants_output(&mut self, now: Instant) -> bool {
        if self.last_sound.is_some_and(|t| now.duration_since(t) < Duration::from_millis(500)) {
            return true;
        }
        self.playout.tick_and_prime(now);
        loop {
            if self.tail.iter().any(|&s| s != 0.0) { return true; }
            self.tail.clear();
            if !self.decode_frame(now, 0) {
                self.playout.check_idle(now, true, true);
                return false;
            }
        }
    }

    // Keep any first audible frame decoded while the output device was idle.
    fn render(&mut self, frames: usize, device_ms: u32, target: f32, now: Instant) -> &[u8] {
        let rate = self.playout.active_rate();
        self.playout.tick_and_prime(now);
        while self.playout.is_primed() && self.tail.len() < frames * 2 {
            let queued_ms = (self.tail.len() as u64 * 500 / u64::from(rate)) as u32;
            if !self.decode_frame(now, device_ms + queued_ms) { break; }
        }
        let n = (frames * 2).min(self.tail.len());
        if n < frames * 2 && self.playout.is_primed() {
            self.playout.arm_underrun();
        }
        self.samples.clear();
        self.samples.extend(self.tail.drain(..n));
        self.samples.resize(frames * 2, 0.0);
        apply_gain_ramp(&mut self.samples, 2, rate, &mut self.gain, target);
        self.bytes.clear();
        self.bytes.extend(self.samples.iter().flat_map(|s| s.to_le_bytes()));
        self.playout.check_idle(now, self.tail.is_empty(), n == 0);
        &self.bytes
    }
}

pub struct Player;

impl Player {
    pub fn run_with_reset(rx: UnboundedReceiver<Bytes>, signal: Arc<PlayerSignal>) {
        Self::run_for(super::config::current(), rx, signal);
    }

    pub fn run_for(session: Arc<AudioSession>, mut rx: UnboundedReceiver<Bytes>, signal: Arc<PlayerSignal>) {
        let mut render = match Render::new() {
            Ok(r) => r,
            Err(e) => {
                log!("audio decoder: {e:#}");
                return;
            }
        };
        while !signal.stop.load(Ordering::Acquire) && !rx.is_closed() {
            match Self::play(&session, &mut rx, &signal, &mut render) {
                Ok(()) => return,
                Err(e) => {
                    log!("audio output: {e:#}");
                    render.reset();
                    while rx.try_recv().is_ok() {}
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
        }
    }

    fn play(
        session: &AudioSession,
        rx: &mut UnboundedReceiver<Bytes>,
        signal: &PlayerSignal,
        render: &mut Render,
    ) -> Result<()> {
        // PlayerSignal only supplies a platform wake handle on Windows. The
        // slow watchdog observes stop/reset even when the sink is suspended.
        let mut p = Pulse::connect(Duration::from_millis(50))?;
        let mut output: Option<(u32, DeviceStream)> = None;
        let mut last_sink = None;
        loop {
            if signal.stop.load(Ordering::Acquire) {
                return Ok(());
            }
            let enabled = session.viewer_enabled() && session.viewer_volume() != 0;
            if signal.reset.swap(false, Ordering::AcqRel) || (!enabled && render.playout.last_rx_at().is_some()) {
                output = None; // Drop old device samples; the channel may already hold the new sequence.
                render.reset();
            }
            loop {
                match rx.try_recv() {
                    Ok(d) if enabled => render.push(&d, Instant::now()),
                    Ok(_) => {}
                    Err(TryRecvError::Disconnected) => return Ok(()),
                    Err(TryRecvError::Empty) => break,
                }
            }
            if enabled && render.wants_output(Instant::now()) {
                let rate = render.playout.active_rate();
                if output.as_ref().is_none_or(|(r, _)| *r != rate) {
                    output.take();
                    output = Some((
                        rate,
                        DeviceStream::open(
                            &mut p,
                            Spec {
                                format: Format::F32le,
                                channels: 2,
                                rate,
                            },
                            None,
                        )?,
                    ));
                    session.set_active_rate_hz(rate);
                    last_sink = None;
                }
                let (_, dev) = output.as_mut().unwrap();
                usable(&dev.stream)?;
                let current_sink = dev.stream.get_device_index();
                if last_sink != current_sink {
                    session.set_viewer_rate_hz(p.sink(current_sink)?.rate);
                    last_sink = current_sink;
                }
                if dev.ready.replace(false) {
                    let n = dev.stream.writable_size().context("PulseAudio writable size")?;
                    if n >= 8 {
                        let attr = dev.stream.get_buffer_attr().context("PulseAudio playback buffer")?;
                        let device_ms =
                            (u64::from(attr.tlength.saturating_sub(n as u32)) * 1000 / (u64::from(rate) * 8)) as u32;
                        let data = render.render(n / 8, device_ms, volume_gain(session.viewer_volume()), Instant::now());
                        dev.stream.write_copy(data, 0, SeekMode::Relative)?;
                    }
                }
            } else {
                output.take();
            }
            p.step()?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm_packet(seq: u16, rate: u32) -> Bytes {
        let mut d = vec![T_AUDIO_PCM24];
        d.extend_from_slice(&seq.to_be_bytes());
        d.push(1);
        d.extend_from_slice(&rate.to_be_bytes());
        for _ in 0..rate / 100 {
            d.extend_from_slice(&[0, 0, 64]);
        } // +0.5
        d.into()
    }

    #[test]
    fn pcm24_native_rate_stereo_and_split_gain_ramp() {
        let now = Instant::now();
        let rate = 96_000;
        let mut out = Render::new().unwrap();
        for seq in 0..4 {
            out.push(&pcm_packet(seq, rate), now);
        }
        assert_eq!(out.playout.active_rate(), rate);
        let mut samples = Vec::new();
        for n in [120, 1321, 40] {
            samples.extend(
                out.render(n, 0, 1.0, now + Duration::from_millis(100))
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes(b.try_into().unwrap())),
            );
        }
        assert!(samples.chunks_exact(2).all(|f| f[0] == f[1]));
        assert!(samples[0] > 0.0 && samples[0] < 0.001);
        assert!((samples[719 * 2] - 0.25).abs() < 0.001);
        assert_eq!(*samples.last().unwrap(), 0.5);
        out.reset();
        assert!(out.render(32, 0, 1.0, now).iter().all(|&b| b == 0));
    }

    #[test]
    fn output_sleeps_through_silence_and_preserves_first_audible_frame() {
        let mut r = Render::new().unwrap();
        let start = Instant::now();
        assert!(!r.wants_output(start));
        r.push(&Bytes::from_static(&[0xff]), start);
        assert!(!r.wants_output(start));
        for seq in 0..160 {
            let t = start + Duration::from_millis(u64::from(seq) * 10);
            let mut data = pcm_packet(seq, 48_000).to_vec();
            if seq != 4 && seq != 159 { data[8..].fill(0); }
            r.push(&Bytes::from(data), t);
            let open = r.wants_output(t);
            if seq < 4 || (70..159).contains(&seq) { assert!(!open, "silent frame {seq}"); }
            if seq == 4 || seq == 159 { assert!(open, "audible frame {seq}"); }
            if open {
                let data = r.render(480, 0, 1.0, t);
                if seq == 4 || seq == 159 { assert!(data.iter().any(|&b| b != 0)); }
            }
        }
        assert!(!r.wants_output(start + Duration::from_secs(3)));
    }

    #[test]
    fn red_recovers_missing_first_opus_packet_at_output() {
        use super::super::red::RedEncoder;
        let mut enc = Encoder::new(1).unwrap();
        enc.set_red_level(1);
        let tone: Vec<_> = (0..FRAME_SAMPLES).map(|i| (i as f32 * 0.02).sin() * 0.4).collect();
        let mut buf = [0; MAX_PACKET_BYTES];
        let mut red = RedEncoder::new();
        let mut all = Render::new().unwrap();
        let mut repaired = Render::new().unwrap();
        let now = Instant::now();
        for seq in 0..2 {
            let n = enc.encode(1, &tone, &mut buf).unwrap();
            let d: Bytes = red.encode(seq, 1, &buf[..n], 1, u64::from(seq) * 20).into();
            all.push(&d, now);
            if seq == 1 {
                assert_eq!(d[0], rc_stream::wire::T_AUDIO_RED);
                repaired.push(&d, now);
            }
        }
        let t = now + Duration::from_millis(100);
        let data = all.render(2 * FRAME_SAMPLES, 0, 1.0, t);
        assert!(data.iter().any(|&b| b != 0));
        assert_eq!(data, repaired.render(2 * FRAME_SAMPLES, 0, 1.0, t));
    }

    #[test]
    fn stopped_capture_does_not_contact_the_audio_server() {
        let state = CaptureState::new(true, 2, false);
        state.stop.store(true, Ordering::Release);
        CaptureLoop::run(&state, |_| panic!("stopped capture emitted an event")).unwrap();
    }
    #[test]
    #[ignore = "needs an existing PulseAudio-compatible user-session server"]
    fn server_requests_more_silence_and_keeps_verified_monitor_corked() {
        let mut p = Pulse::connect(Duration::from_millis(50)).unwrap();
        let spec = Spec {
            format: Format::F32le,
            channels: 2,
            rate: SAMPLE_RATE,
        };
        let sink = p.sink(None).unwrap();
        let monitor = DeviceStream::open(&mut p, spec, Some(&sink)).unwrap();
        assert!(monitor.stream.is_corked().unwrap());
        drop(monitor); // Never uncork or read real system audio here.
        let mut output = DeviceStream::open(&mut p, spec, None).unwrap();
        for _ in 0..3 {
            p.wait(|_| Ok(output.ready.get())).unwrap();
            output.ready.set(false);
            let n = output.stream.writable_size().unwrap();
            assert!(n > 0);
            output.stream.write_copy(&vec![0; n], 0, SeekMode::Relative).unwrap();
        }
    }
}
