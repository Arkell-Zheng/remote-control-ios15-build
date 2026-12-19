use super::*;

#[cfg(windows)]
enum Show {
    Shown,
    Skipped,
    Closed,
}

#[cfg(windows)]
struct DecodedFrame {
    pic: Picture,
    size: (u32, u32),
    complete_at: Instant,
    host_us: u32,
    frame: u32,
}

#[cfg(windows)]
/// Presents; `Show::Closed` when the window is already gone (closing), which is not an error.
fn show(pres: &mut Presenter, gpu: &Gpu, p: &Picture, size: (u32, u32), hwnd: HWND) -> Result<Show> {
    match pres.present(gpu, p, size) {
        Ok(Some(())) => Ok(Show::Shown),
        Ok(None) => Ok(Show::Skipped),
        Err(_) if !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd)) }.as_bool() => Ok(Show::Closed),
        Err(e) => Err(e),
    }
}

#[cfg(windows)]
const MAX_DECODER_INIT_FAILS: u32 = 10;
#[cfg(windows)]
const MAX_HW_DECODE_FAILS: u32 = 5;

#[cfg(windows)]
#[derive(Default)]
struct DecodeState {
    prefer_software: bool,
    reject_444: bool,
    use_warp: bool,
    hw_device_losses: u32,
    hw_decode_fails: u32,
    init_fails: u32,
    needs_rebuild: bool,
}

#[cfg(windows)]
impl DecodeState {
    fn present_failed(&mut self, gpu: &Gpu, err: anyhow::Error) -> Result<()> {
        use windows::Win32::{Foundation::{E_NOINTERFACE, E_NOTIMPL},
            Graphics::Dxgi::{DXGI_ERROR_DEVICE_HUNG, DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET, DXGI_ERROR_UNSUPPORTED}};
        let hr = err.downcast_ref::<windows::core::Error>().map(|e| e.code());
        if !matches!(hr, Some(DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET | DXGI_ERROR_DEVICE_HUNG))
            && gpu.device_removed_reason().is_none()
        {
            if gpu.is_warp || !matches!(hr, Some(DXGI_ERROR_UNSUPPORTED | E_NOINTERFACE | E_NOTIMPL)) {
                return Err(err);
            }
            self.use_warp = true;
        }
        log!("presentation failed ({err:#}); rebuilding renderer (WARP: {})", self.use_warp);
        self.needs_rebuild = true;
        Ok(())
    }

    fn note_decode_ok(&mut self) {
        self.init_fails = 0;
        self.hw_decode_fails = 0;
    }

    /// Retain hardware HEVC 4:2:0 when only the 4:4:4 profile failed.
    fn downgrade(&mut self, caps: &watch::Sender<u8>, failed_hevc444: bool) {
        self.hw_decode_fails = 0;
        if failed_hevc444 && caps.send_if_modified(|bits| {
            let before = *bits;
            *bits &= !CAN_HEVC444;
            before != *bits
        }) {
            self.reject_444 = true;
            log!("decoder fallback: requesting HEVC 4:2:0");
        } else {
            self.prefer_software = true;
            require_h264(caps);
            log!("decoder fallback: switching to software H.264");
        }
    }

    fn note_decode_err(&mut self, caps: &watch::Sender<u8>, hevc444: bool) -> bool {
        if self.prefer_software {
            return false;
        }
        self.hw_decode_fails += 1;
        if self.hw_decode_fails >= MAX_HW_DECODE_FAILS {
            self.downgrade(caps, hevc444);
            true
        } else {
            false
        }
    }
}

#[cfg(windows)]
#[allow(clippy::too_many_arguments)]
fn decode_batch(
    batch: &mut Vec<Delivered>,
    sh: &Shared,
    gpu: &Gpu,
    pres: &mut Option<Presenter>,
    dec: &mut Option<(Decoder, (u32, u32), Codec, bool)>,
    last_size: Option<(u32, u32)>,
    last_key_req: &mut Option<Instant>,
    state: &mut DecodeState,
) -> Option<DecodedFrame> {
    // FrameQueue::take_wait_into drains a whole batch; a keyframe, if present, is first.
    let mut newest = None;
    for f in batch.drain(..) {
        let size = (f.header.width as u32, f.header.height as u32);
        // Datagrams from the previous codec may arrive after SetCodec.
        if f.header.hevc && (state.prefer_software || (state.reject_444 && f.header.yuv444)) { continue; }
        let codec = if f.header.hevc { Codec::Hevc } else { Codec::H264 };
        if dec.as_ref().is_none_or(|d| d.1 != size || d.2 != codec || d.3 != f.header.yuv444) {
            if !f.header.key {
                maybe_request_key(sh, last_key_req, Instant::now());
                continue;
            }
            if let Some(reason) = gpu.device_removed_reason() {
                log!("GPU device lost before decoder init ({reason}); rebuilding renderer");
                state.needs_rebuild = true;
                break;
            }
            *dec = None;
            if let Some(p) = pres.as_mut() {
                p.clear_cache();
            }
            let created = if state.prefer_software {
                Decoder::new_software(gpu, size.0, size.1, codec)
            } else {
                match Decoder::new(&gpu.device, size.0, size.1, codec) {
                    Ok(d) => Ok(d),
                    Err(hw_err) => {
                        if let Some(reason) = gpu.device_removed_reason() {
                            log!("decoder init ({}x{} {codec:?}) failed on lost device ({reason}): {hw_err:#}; rebuilding renderer", size.0, size.1);
                            state.needs_rebuild = true;
                            break;
                        }
                        log!(
                            "hardware decoder init ({}x{} {codec:?}) failed: {hw_err:#}",
                            size.0,
                            size.1
                        );
                        state.downgrade(&sh.caps, f.header.hevc && f.header.yuv444);
                        if f.header.hevc { break; }
                        Decoder::new_software(gpu, size.0, size.1, Codec::H264)
                            .map_err(|e| e.context(format!("hardware: {hw_err:#}; software")))
                    }
                }
            };
            match created {
                Ok(d) => {
                    state.init_fails = 0;
                    *dec = Some((d, size, codec, f.header.yuv444));
                    if last_size.is_some_and(|l| l != size) {
                        log!("stream now {}x{}", size.0, size.1);
                    }
                    window::set_stream(size);
                }
                Err(e) => {
                    state.init_fails += 1;
                    log!("decoder init ({}x{} {codec:?}, attempt {}/{}): {e:#}", size.0, size.1, state.init_fails, MAX_DECODER_INIT_FAILS);
                    sh.render.lock().unwrap().errors += 1;
                    if gpu.device_removed_reason().is_some() {
                        state.needs_rebuild = true;
                        break;
                    }
                    if state.init_fails >= MAX_DECODER_INIT_FAILS {
                        break;
                    }
                    maybe_request_key(sh, last_key_req, Instant::now());
                    std::thread::sleep(Duration::from_millis(50));
                    continue;
                }
            }
        }
        let t0 = Instant::now();
        let r = dec.as_mut().expect("created above").0.decode(&f.data);
        match r {
            Ok(Some(pic)) => {
                state.note_decode_ok();
                crate::trace::mark(f.frame, "decoded", None);
                let mut rs = sh.render.lock().unwrap();
                rs.decoded += 1;
                rs.decode_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                newest = Some(DecodedFrame { pic, size, complete_at: f.complete_at, host_us: f.header.host_us, frame: f.frame });
            }
            Ok(None) => {}
            Err(e) => {
                log!("decode: {e:#}");
                sh.render.lock().unwrap().errors += 1;
                *dec = None;
                if let Some(p) = pres.as_mut() {
                    p.clear_cache();
                }
                if gpu.device_removed_reason().is_some() {
                    state.needs_rebuild = true;
                    break;
                }
                state.note_decode_err(&sh.caps, f.header.hevc && f.header.yuv444);
                maybe_request_key(sh, last_key_req, Instant::now());
            }
        }
    }
    newest
}

#[cfg(windows)]
fn build_renderer(hwnd: HWND, warp_only: bool, initial_gpu: Option<Gpu>) -> Result<(Gpu, Presenter)> {
    let with_presenter = |gpu: Gpu| Presenter::new(&gpu, hwnd).map(|p| (gpu, p));
    if !warp_only {
        if let Some(gpu) = initial_gpu.filter(|g| g.device_removed_reason().is_none()) {
            match with_presenter(gpu) {
                Ok(pair) => return Ok(pair),
                Err(e) => log!("prewarmed hardware renderer unavailable ({e:#}); retrying fresh adapter"),
            }
        }
        match Gpu::default_adapter().and_then(with_presenter) {
            Ok(pair) => return Ok(pair),
            Err(e) => log!("hardware renderer unavailable ({e:#}); trying WARP"),
        }
    }
    Gpu::warp().and_then(with_presenter)
}

/// The renderer stays on its own OS thread: its D3D context and swap chain never cross apartments.
pub(super) struct EarlyRender {
    hint: Option<u8>,
    probed: std::sync::mpsc::Receiver<Result<u8>>,
    start: std::sync::mpsc::Sender<(Arc<Shared>, Arc<FrameQueue>)>,
    worker: std::thread::JoinHandle<()>,
}

impl EarlyRender {
    pub fn start(window: window::ViewerWindowHandle, hint: Option<u8>) -> Result<Self> {
        let (caps, probed) = std::sync::mpsc::channel();
        let (start, wait) = std::sync::mpsc::channel::<(Arc<Shared>, Arc<FrameQueue>)>();
        let worker = std::thread::Builder::new().name("viewer-render".into()).spawn(crate::session_log::worker(move || {
            let gpu = mf::init_thread().map_err(anyhow::Error::from).and_then(|()| Gpu::default_adapter());
            if hint.is_none() {
                let result = match &gpu { Ok(gpu) => Decoder::probe_hevc_caps(&gpu.device), Err(e) => Err(anyhow!("{e:#}")) };
                let _ = caps.send(result);
            }
            crate::torgb::precompile();
            let renderer = window.ready().and_then(|()| build_renderer(window.picture(), false, gpu.ok()));
            let Ok((sh, frames)) = wait.recv() else { return };
            let result = renderer.and_then(|(gpu, presenter)| render_ready(&sh, frames, window.picture(), gpu, presenter));
            if let Err(e) = result { super::session::render_error(&sh, e); }
        }))?;
        Ok(Self { hint, probed, start, worker })
    }

    pub fn caps(&mut self) -> (Result<u8>, Duration) {
        if let Some(caps) = self.hint { return (Ok(normalize_hevc_caps(caps)), Duration::ZERO); }
        match self.probed.try_recv() {
            Ok(caps) => (caps, Duration::ZERO),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                let t = Instant::now();
                let caps = self.probed.recv().unwrap_or_else(|_| Err(anyhow!("HEVC probe stopped")));
                (caps, t.elapsed())
            }
            Err(_) => (Err(anyhow!("HEVC probe stopped")), Duration::ZERO),
        }
    }

    pub fn attach(self, sh: Arc<Shared>, frames: Arc<FrameQueue>) -> Result<std::thread::JoinHandle<()>> {
        self.start.send((sh, frames)).map_err(|_| anyhow!("render worker stopped"))?;
        Ok(self.worker)
    }
}

#[cfg(windows)]
/// Decodes every frame (delta frames depend on each other) and presents the newest.
pub(super) fn render_loop(
    sh: &Shared,
    frames: Arc<FrameQueue>,
    hwnd: HWND,
    initial_gpu: super::connection::InitialGpu,
    precompile: std::thread::JoinHandle<()>,
) -> Result<()> {
    mf::init_thread()?;
    let _ = precompile.join();
    let (gpu, presenter) = build_renderer(hwnd, false, initial_gpu.take())?;
    render_ready(sh, frames, hwnd, gpu, presenter)
}

fn render_ready(sh: &Shared, frames: Arc<FrameQueue>, hwnd: HWND, mut gpu: Gpu, presenter: Presenter) -> Result<()> {
    let mut pres = Some(presenter);
    log!("decoding on {}", gpu.name);
    let mut dstate = DecodeState::default();
    if gpu.is_warp {
        require_h264(&sh.caps);
        dstate.prefer_software = true;
        dstate.use_warp = true;
    }
    let mut dec: Option<(Decoder, (u32, u32), Codec, bool)> = None;
    let mut last: Option<(Picture, (u32, u32))> = None;
    let mut last_shown: Option<Instant> = None;
    let mut last_key_req: Option<Instant> = None;
    let mut pending_present = false;
    const MINIMIZE_THROTTLE_AFTER: Duration = Duration::from_secs(2);
    const MINIMIZE_THROTTLE_FPS: u8 = 5;
    let mut was_minimized = false;
    let mut minimized_since: Option<Instant> = None;
    let mut throttled = false;
    let mut was_reconnecting = false;
    let detached = window::detached();
    let current_epoch = || if detached { local().picture_epoch.load(Ordering::Acquire) } else { 0 };
    let mut epoch = 0;
    let mut blank_pending = false;
    let mut batch = Vec::new();
    let mut more = Vec::new();
    while !sh.quit.load(Ordering::Relaxed) {
        let now = current_epoch();
        if epoch != now {
            epoch = now;
            dec = None;
            last = None;
            pending_present = false;
            last_shown = None;
            *sh.last_picture.lock().unwrap() = None;
            if let Some(p) = pres.as_mut() {
                p.clear_cache();
            }
            blank_pending = true;
            if epoch & 1 == 0 {
                last_key_req = None;
                maybe_request_key(sh, &mut last_key_req, Instant::now());
            }
        }
        if dstate.needs_rebuild {
            let was_hw_dec = dec.as_ref().is_some_and(|d| !d.0.is_software()) || !dstate.prefer_software;
            let device_lost = gpu.device_removed_reason().is_some();
            dec = None;
            last = None;
            pending_present = false;
            dstate.needs_rebuild = false;
            if device_lost {
                if was_hw_dec {
                    dstate.hw_device_losses += 1;
                    if dstate.hw_device_losses >= 2 {
                        dstate.prefer_software = true;
                        log!("repeated GPU device loss; switching to software decoding");
                    }
                } else if !dstate.use_warp {
                    dstate.use_warp = true;
                    log!("GPU device lost in software decode mode; switching renderer to WARP");
                }
            }
            // DXGI allows only one flip-model swap chain per HWND.
            drop(pres.take());
            let (next, presenter) = build_renderer(hwnd, dstate.use_warp, None)?;
            gpu = next;
            pres = Some(presenter);
            dstate.use_warp = gpu.is_warp;
            dstate.prefer_software |= gpu.is_warp;
            if dstate.prefer_software { require_h264(&sh.caps); }
            maybe_request_key(sh, &mut last_key_req, Instant::now());
            continue;
        }
        if dstate.init_fails >= MAX_DECODER_INIT_FAILS {
            if !dstate.use_warp {
                log!("decoder failed {MAX_DECODER_INIT_FAILS} times; retrying with WARP + software decoding");
                dstate.prefer_software = true;
                dstate.use_warp = true;
                dstate.init_fails = 0;
                dstate.needs_rebuild = true;
                continue;
            }
            let why = tr(
                "本机视频解码失败，请更新显卡驱动后重试",
                "Video decoding failed on this PC; please update your graphics driver",
            );
            log!("fatal: decoder failed {MAX_DECODER_INIT_FAILS} times even on WARP; closing session");
            closed_status(why.to_owned());
            crate::toolbar::closed(why);
            sh.quit.store(true, Ordering::Relaxed);
            std::thread::sleep(CLOSED_NOTICE);
            window::close();
            break;
        }
        if blank_pending {
            match pres.as_mut().expect("present above").blank(&gpu) {
                Ok(shown) => blank_pending = !shown,
                Err(e) => {
                    dstate.present_failed(&gpu, e)?;
                    continue;
                }
            }
        }
        if let Some((p, s)) = &last
            && let Some(path) = sh.shot.lock().unwrap().take()
        {
            let _ = with_current_picture(detached, epoch, || {
                let r = crate::snapshot::save_bmp(&gpu, p, *s, &path);
                log!("shot {}: {r:?}", path.display());
            });
        }
        if !frames.take_wait_into(Duration::from_millis(50), &mut batch) {
            break;
        }
        if epoch & 1 != 0 || current_epoch() != epoch {
            continue;
        }
        let reconnecting = sh.reconnecting.load(Ordering::Relaxed);
        let minimized = is_minimized(hwnd);
        if was_minimized && !minimized && last.is_some() {
            pending_present = true;
        }
        was_minimized = minimized;
        if minimized {
            // Time spent minimized is no gap in the picture.
            last_shown = None;
            let since = *minimized_since.get_or_insert_with(Instant::now);
            if !throttled && since.elapsed() >= MINIMIZE_THROTTLE_AFTER {
                throttled = true;
                let _ = sh.ctrl.send(Msg::Throttle { fps: MINIMIZE_THROTTLE_FPS });
            } else if throttled && was_reconnecting && !reconnecting {
                let _ = sh.ctrl.send(Msg::Throttle { fps: MINIMIZE_THROTTLE_FPS });
            }
        } else {
            minimized_since = None;
            if throttled {
                throttled = false;
                let _ = sh.ctrl.send(Msg::Throttle { fps: 0 });
            }
        }
        was_reconnecting = reconnecting;

        let mut newest = None;
        if !batch.is_empty() {
            newest = decode_batch(
                &mut batch,
                sh,
                &gpu,
                &mut pres,
                &mut dec,
                last.as_ref().map(|l| l.1),
                &mut last_key_req,
                &mut dstate,
            );
            if dstate.needs_rebuild || dstate.init_fails >= MAX_DECODER_INIT_FAILS {
                continue;
            }
        }

        let mut shown = false;
        if let Some(mut f) = newest {
            if minimized {
                last = Some((f.pic, f.size));
                pending_present = true;
                continue;
            }
            if !pres.as_mut().expect("present above").wait_ready(100) {
                last = Some((f.pic, f.size));
                pending_present = true;
                continue;
            }
            // Swapchain is ready now; drain any newer frames that arrived during the wait.
            if frames.take_wait_into(Duration::ZERO, &mut more)
                && !more.is_empty()
                && let Some(n) = decode_batch(
                    &mut more,
                    sh,
                    &gpu,
                    &mut pres,
                    &mut dec,
                    last.as_ref().map(|l| l.1),
                    &mut last_key_req,
                    &mut dstate,
                )
            {
                f = n;
            }
            if dstate.needs_rebuild || dstate.init_fails >= MAX_DECODER_INIT_FAILS {
                continue;
            }
            let Some(result) = with_current_picture(detached, epoch, || {
                show(pres.as_mut().expect("present above"), &gpu, &f.pic, f.size, hwnd)
            }) else { continue };
            match result {
                Ok(Show::Shown) => {
                    blank_pending = false;
                    shown = true;
                    pending_present = false;
                    crate::trace::mark(f.frame, "shown", None);
                    let mut rs = sh.render.lock().unwrap();
                    rs.presented += 1;
                    rs.local_ms.push(f.complete_at.elapsed().as_secs_f64() * 1000.0);
                    rs.host_ms.push(f.host_us as f64 / 1000.0);
                    if let Some(t) = last_shown {
                        rs.max_gap_ms = rs.max_gap_ms.max(t.elapsed().as_secs_f64() * 1000.0);
                    }
                    last_shown = Some(Instant::now());
                    *sh.last_picture.lock().unwrap() = last_shown;
                }
                Ok(Show::Skipped) => {
                    pending_present = true;
                }
                Ok(Show::Closed) => break,
                Err(e) => {
                    sh.render.lock().unwrap().errors += 1;
                    dstate.present_failed(&gpu, e)?;
                    continue;
                }
            }
            last = Some((f.pic, f.size));
        } else if !minimized
            && let Some((p, s)) = &last
            && (pending_present || pres.as_ref().is_some_and(Presenter::resized) || window::take_host_cursor_dirty())
        {
            let Some(result) = with_current_picture(detached, epoch, || {
                show(pres.as_mut().expect("present above"), &gpu, p, *s, hwnd)
            }) else { continue };
            match result {
                Ok(Show::Shown) => {
                    blank_pending = false;
                    shown = true;
                    if pending_present {
                        sh.render.lock().unwrap().presented += 1;
                    }
                    pending_present = false;
                }
                Ok(Show::Skipped) => {
                    pending_present = true;
                }
                Ok(Show::Closed) => break,
                Err(e) => {
                    dstate.present_failed(&gpu, e)?;
                }
            }
        }
        note_first_present(shown, &sh.first_present, || {
            window::mark_frame_shown();
            sh.on_first_frame(frames.first_idr_at());
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_fallback_loses_only_the_failed_profile() {
        let keep = crate::proto::CAN_LOCK_KEYS;
        let (caps, mut rx) = watch::channel(keep | CAN_HEVC | CAN_HEVC444);
        let mut state = DecodeState::default();
        state.downgrade(&caps, true);
        assert!(state.reject_444 && !state.prefer_software);
        assert_eq!(*rx.borrow_and_update(), keep | CAN_HEVC);
        for _ in 1..MAX_HW_DECODE_FAILS { assert!(!state.note_decode_err(&caps, false)); }
        assert!(state.note_decode_err(&caps, false));
        assert!(state.prefer_software);
        assert_eq!(*rx.borrow_and_update(), keep);
        assert!(!state.note_decode_err(&caps, false));
        assert!(!rx.has_changed().unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn consecutive_hw_decode_errors_fall_back_to_software() {
        let mut st = DecodeState::default();
        let (caps, _rx) = watch::channel(CAN_HEVC);
        for _ in 0..(MAX_HW_DECODE_FAILS - 1) {
            assert!(!st.note_decode_err(&caps, false));
            assert!(!st.prefer_software);
        }
        // A successful frame resets the consecutive failure counter.
        st.note_decode_ok();
        assert_eq!(st.hw_decode_fails, 0);

        for _ in 0..(MAX_HW_DECODE_FAILS - 1) {
            assert!(!st.note_decode_err(&caps, false));
        }
        assert!(st.note_decode_err(&caps, false));
        assert!(st.prefer_software);
        // Already on software: subsequent errors do not re-trigger the transition.
        assert!(!st.note_decode_err(&caps, false));
    }
}
