//! CPU-only capture from the single PipeWire node returned by the portal.
//! Nothing here opens the default remote or enumerates other nodes.
use std::{
    cell::Cell,
    hash::{DefaultHasher, Hash, Hasher},
    io::Cursor,
    os::fd::OwnedFd,
    rc::Rc,
    sync::{Arc, atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering}},
    time::Instant,
};

use anyhow::{Context, Result, anyhow, ensure};
use pipewire::{self as pw, spa};
use spa::{
    buffer::{ChunkFlags, DataType, meta::{MetaBitmap, MetaCursor, MetaVideoCrop}},
    param::{ParamType, format::{FormatProperties as Prop, MediaSubtype, MediaType}, video::{VideoFlags, VideoFormat, VideoInfoRaw}},
    pod::{self, ChoiceValue, Pod, Property, PropertyFlags, Value},
    utils::{Choice, ChoiceEnum, ChoiceFlags, Direction, Fraction, Id, Rectangle, SpaTypes},
};
use tokio::{io::unix::AsyncFd, sync::watch};

use crate::{
    host::{CaptureSink, CursorShape, CursorSync, Frame},
    proto::{CursorImage, MAX_CURSOR_SIDE},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Area {
    pub width: u32,
    pub height: u32,
    pub x: u32,
    pub y: u32,
    pub full: (u32, u32),
}

impl Area {
    fn new(full: (u32, u32), crop: Option<(i32, i32, u32, u32)>) -> Result<Self> {
        let (x, y, width, height) = crop.unwrap_or((0, 0, full.0, full.1));
        let (x, y) = (u32::try_from(x)?, u32::try_from(y)?);
        ensure!(width > 0 && height > 0 && full.0 <= 8192 && full.1 <= 8192
            && width <= full.0.saturating_sub(x) && height <= full.1.saturating_sub(y),
            "invalid PipeWire crop or dimensions");
        Ok(Self { width, height, x, y, full })
    }

    // The portal wants stream-local logical coordinates, not physical pixels
    // or global monitor positions. Account for any source crop first.
    pub fn logical(self, x: f64, y: f64, size: (u32, u32)) -> (f64, f64) {
        let axis = |point: f64, start: u32, full: u32, logical: u32| {
            (point + start as f64) * (logical - 1) as f64 / full.saturating_sub(1).max(1) as f64
        };
        (axis(x, self.x, self.full.0, size.0), axis(y, self.y, self.full.1, size.1))
    }
}

fn copy_pixels(buffer: Vec<u8>, src: &[u8], pitch: i32, format: VideoFormat, area: Area) -> Result<Frame> {
    let rgb = matches!(format, VideoFormat::RGBA | VideoFormat::RGBx);
    ensure!(rgb || matches!(format, VideoFormat::BGRA | VideoFormat::BGRx), "unsupported PipeWire format");
    let row = area.full.0 as usize * 4;
    let step = if pitch == 0 { row } else { pitch.unsigned_abs() as usize };
    let stride = area.width as usize * 4;
    let rows = area.height as usize;
    let y = if pitch < 0 { area.full.1 - area.y - area.height } else { area.y } as usize;
    let start = y * step + area.x as usize * 4;
    ensure!(step >= row && start + (rows - 1) * step + stride <= src.len(), "short PipeWire plane");
    // libswscale may read up to 16 bytes past the final visible pixel.
    let mut bgra = CaptureSink::pixels(buffer, stride * rows);
    for j in 0..rows {
        let off = start + (if pitch < 0 { rows - 1 - j } else { j }) * step;
        let out = &mut bgra[j * stride..(j + 1) * stride];
        out.copy_from_slice(&src[off..off + stride]);
        if rgb {
            for pixel in out.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }
    }
    Ok(Frame { width: area.width, height: area.height, stride, bgra })
}

fn pod_bytes(obj: pod::Object) -> Result<Vec<u8>> {
    Ok(pod::serialize::PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(obj))
        .map_err(|_| anyhow!("serialize PipeWire parameters"))?.0.into_inner())
}

const DRM_FORMAT_MOD_LINEAR: i64 = 0;
// `_IOW('b', 0, struct dma_buf_sync)` on Linux (x86_64 & aarch64).
const DMA_BUF_IOCTL_SYNC: libc::c_ulong = 0x4008_6200;
const DMA_BUF_SYNC_READ: u64 = 1 << 0;
const DMA_BUF_SYNC_START: u64 = 0 << 2;
const DMA_BUF_SYNC_END: u64 = 1 << 2;

#[repr(C)]
struct DmaBufSync {
    flags: u64,
}

fn dma_buf_sync(fd: libc::c_int, flags: u64) -> Result<()> {
    let sync = DmaBufSync { flags };
    loop {
        // SAFETY: `fd` is a valid PipeWire DMA-BUF fd and `sync` matches kernel `struct dma_buf_sync`.
        let rc = unsafe { libc::ioctl(fd, DMA_BUF_IOCTL_SYNC as _, &sync) };
        if rc == 0 {
            return Ok(());
        }
        let err = std::io::Error::last_os_error();
        if matches!(err.raw_os_error(), Some(libc::EINTR | libc::EAGAIN)) {
            continue;
        }
        return Err(err).context("DMA_BUF_IOCTL_SYNC");
    }
}

struct DmaBufMap {
    ptr: *mut libc::c_void,
    len: usize,
    fd: libc::c_int,
    synced: bool,
}

impl DmaBufMap {
    fn map_read(fd: libc::c_int, len: usize) -> Result<Self> {
        ensure!(fd >= 0 && len > 0, "invalid PipeWire DMA-BUF mapping");
        // SAFETY: `fd` is an open DMA-BUF fd owned by the dequeued PipeWire buffer; we unmap in Drop.
        let ptr = unsafe { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, fd, 0) };
        if ptr == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error()).context("mmap PipeWire DMA-BUF");
        }
        let mut map = Self { ptr, len, fd, synced: false };
        dma_buf_sync(fd, DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ)?;
        map.synced = true;
        Ok(map)
    }

    fn as_slice(&self) -> &[u8] {
        // SAFETY: `ptr` is valid for `len` readable bytes until Drop unmaps it.
        unsafe { std::slice::from_raw_parts(self.ptr as *const u8, self.len) }
    }
}

impl Drop for DmaBufMap {
    fn drop(&mut self) {
        if self.synced {
            let _ = dma_buf_sync(self.fd, DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ);
        }
        // SAFETY: `ptr` and `len` come from a successful `libc::mmap` in `map_read`.
        unsafe { libc::munmap(self.ptr, self.len) };
    }
}

fn format_pod(max_fps: u32, linear_dmabuf: bool) -> Result<Vec<u8>> {
    let mut obj = pod::object!(SpaTypes::ObjectParamFormat, ParamType::EnumFormat,
        pod::property!(Prop::MediaType, Id, MediaType::Video),
        pod::property!(Prop::MediaSubtype, Id, MediaSubtype::Raw),
        pod::property!(Prop::VideoFormat, Choice, Enum, Id,
            VideoFormat::BGRx, VideoFormat::BGRx, VideoFormat::BGRA, VideoFormat::RGBx, VideoFormat::RGBA),
        pod::property!(Prop::VideoSize, Choice, Range, Rectangle, Rectangle { width: 1920, height: 1080 },
            Rectangle { width: 1, height: 1 }, Rectangle { width: 8192, height: 8192 }),
        pod::property!(Prop::VideoFramerate, Choice, Range, Fraction, Fraction { num: 60, denom: 1 },
            Fraction { num: 0, denom: 1 }, Fraction { num: max_fps, denom: 1 }),
    );
    if linear_dmabuf {
        obj.properties.push(Property {
            key: Prop::VideoModifier.as_raw(),
            flags: PropertyFlags::MANDATORY,
            value: Value::Choice(ChoiceValue::Long(Choice(
                ChoiceFlags::empty(),
                ChoiceEnum::Enum { default: DRM_FORMAT_MOD_LINEAR, alternatives: vec![DRM_FORMAT_MOD_LINEAR] },
            ))),
        });
    }
    pod_bytes(obj)
}

fn formats(max_fps: u32) -> Result<[Vec<u8>; 2]> {
    Ok([format_pod(max_fps, true)?, format_pod(max_fps, false)?])
}

const MAX_CURSOR_META: i32 = (size_of::<spa::sys::spa_meta_cursor>()
    + size_of::<spa::sys::spa_meta_bitmap>()
    + (MAX_CURSOR_SIDE as usize) * (MAX_CURSOR_SIDE as usize) * 4) as i32;

fn configure(stream: &pw::stream::Stream, param: &Pod) -> Result<VideoInfoRaw> {
    let mut info = VideoInfoRaw::default();
    info.parse(param).map_err(|_| anyhow!("invalid PipeWire video format"))?;
    let dmabuf = info.flags().contains(VideoFlags::MODIFIER) && info.modifier() == DRM_FORMAT_MOD_LINEAR as u64;
    crate::log!(
        "wayland: capture {}x{} {:?} ({})",
        info.size().width,
        info.size().height,
        info.format(),
        if dmabuf { "dmabuf-linear" } else { "memfd" }
    );
    let types = if dmabuf {
        1 << DataType::DmaBuf.as_raw()
    } else {
        (1 << DataType::MemPtr.as_raw()) | (1 << DataType::MemFd.as_raw())
    };
    let memory = pod_bytes(pod::object!(SpaTypes::ObjectParamBuffers, ParamType::Buffers,
        Property::new(spa::sys::SPA_PARAM_BUFFERS_buffers, Value::Choice(ChoiceValue::Int(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Range { default: 6, min: 4, max: 8 },
        )))),
        Property::new(spa::sys::SPA_PARAM_BUFFERS_dataType, Value::Int(types)),
    ))?;
    let crop = pod_bytes(pod::object!(SpaTypes::ObjectParamMeta, ParamType::Meta,
        Property::new(spa::sys::SPA_PARAM_META_type, Value::Id(Id(spa::sys::SPA_META_VideoCrop))),
        Property::new(spa::sys::SPA_PARAM_META_size, Value::Int(size_of::<MetaVideoCrop>() as i32)),
    ))?;
    let cursor = pod_bytes(pod::object!(SpaTypes::ObjectParamMeta, ParamType::Meta,
        Property::new(spa::sys::SPA_PARAM_META_type, Value::Id(Id(spa::sys::SPA_META_Cursor))),
        Property::new(spa::sys::SPA_PARAM_META_size, Value::Choice(ChoiceValue::Int(Choice(
            ChoiceFlags::empty(),
            ChoiceEnum::Range { default: MAX_CURSOR_META, min: 1, max: i32::MAX },
        )))),
    ))?;
    stream.update_params(&mut [
        Pod::from_bytes(&memory).context("PipeWire memory")?,
        Pod::from_bytes(&crop).context("PipeWire crop")?,
        Pod::from_bytes(&cursor).context("PipeWire cursor")?,
    ])?;
    Ok(info)
}

pub(super) type Geometry = Rc<Cell<Option<Area>>>;

pub(super) struct CursorConfig {
    pub sync: watch::Sender<CursorSync>,
    pub last_inject_ms: Arc<AtomicU64>,
    pub origin: Instant,
    pub view_only: bool,
}

struct CursorTracker {
    sync: watch::Sender<CursorSync>,
    last_inject_ms: Arc<AtomicU64>,
    origin: Instant,
    view_only: bool,
    last_hash: Option<u64>,
    was_hidden: bool,
    pos_shown: bool,
    last_norm: Option<(u16, u16)>,
    last_monitors: Option<(u32, u32)>,
}

impl CursorTracker {
    fn new(cfg: CursorConfig) -> Self {
        Self {
            sync: cfg.sync,
            last_inject_ms: cfg.last_inject_ms,
            origin: cfg.origin,
            view_only: cfg.view_only,
            last_hash: None,
            was_hidden: false,
            pos_shown: false,
            last_norm: None,
            last_monitors: None,
        }
    }

    fn note_monitors(&mut self, area: Area) {
        let size = (area.width, area.height);
        if self.last_monitors == Some(size) {
            return;
        }
        self.last_monitors = Some(size);
        self.sync.send_modify(|s| s.monitors = Some(size));
    }

    fn set_hidden(&mut self) {
        if self.was_hidden {
            return;
        }
        self.was_hidden = true;
        self.last_hash = None;
        self.pos_shown = false;
        self.sync.send_modify(|s| {
            s.shape = Some(CursorShape::Hidden);
            s.shape_seq += 1;
        });
    }

    fn set_image(&mut self, image: CursorImage) {
        let mut hasher = DefaultHasher::new();
        image.hash(&mut hasher);
        let hash = hasher.finish();
        if !self.was_hidden && self.last_hash == Some(hash) {
            return;
        }
        self.was_hidden = false;
        self.last_hash = Some(hash);
        let image = Arc::new(image);
        self.sync.send_modify(|s| {
            s.shape = Some(CursorShape::Visible { hash, image });
            s.shape_seq += 1;
        });
    }

    fn update_position(&mut self, norm: Option<(u16, u16)>, now_ms: u64) {
        if self.was_hidden {
            return;
        }
        let last_inj = self.last_inject_ms.load(Ordering::Relaxed);
        let remote_driving = !self.view_only && last_inj > 0 && now_ms.saturating_sub(last_inj) < 150;
        if remote_driving {
            self.last_norm = norm;
            if self.pos_shown {
                self.pos_shown = false;
                self.sync.send_modify(|s| {
                    s.pos = Some(None);
                    s.pos_seq += 1;
                });
            }
            return;
        }
        if let Some((nx, ny)) = norm {
            let moved = self.last_norm != Some((nx, ny));
            let should_show = if self.view_only { !self.pos_shown || moved } else { moved };
            if should_show {
                self.pos_shown = true;
                self.last_norm = Some((nx, ny));
                self.sync.send_modify(|s| {
                    s.pos = Some(Some((nx, ny)));
                    s.pos_seq += 1;
                });
            }
        } else {
            self.last_norm = None;
            if self.pos_shown {
                self.pos_shown = false;
                self.sync.send_modify(|s| {
                    s.pos = Some(None);
                    s.pos_seq += 1;
                });
            }
        }
    }

    fn update(&mut self, meta: &MetaCursor, area: Option<Area>, paused: bool) {
        // Per spa/buffer/meta.h: format == 0 (!bmp.is_valid()) means "no new bitmap";
        // valid format with 0x0 size or offset == 0 (bitmap_data() == None) means hidden.
        if meta.is_valid()
            && let Some(bmp) = meta.bitmap()
            && bmp.is_valid()
        {
            let size = bmp.size();
            if size.width == 0 || size.height == 0 || bmp.bitmap_data().is_none() {
                self.set_hidden();
            } else if let Some(img) = cursor_image(bmp, meta.hotspot().x, meta.hotspot().y) {
                if img.color.chunks_exact(4).all(|p| p[3] == 0) {
                    self.set_hidden();
                } else {
                    self.set_image(img);
                }
            }
        }
        if paused || !meta.is_valid() || self.was_hidden {
            return;
        }
        let Some(area) = area else { return };
        let pos = meta.position();
        let inside = pos.x >= area.x as i32
            && pos.y >= area.y as i32
            && pos.x < (area.x + area.width) as i32
            && pos.y < (area.y + area.height) as i32;
        let norm = inside.then(|| {
            let nx = ((pos.x - area.x as i32) as u64 * 65535 / area.width.saturating_sub(1).max(1) as u64).min(65535) as u16;
            let ny = ((pos.y - area.y as i32) as u64 * 65535 / area.height.saturating_sub(1).max(1) as u64).min(65535) as u16;
            (nx, ny)
        });
        let now_ms = self.origin.elapsed().as_millis() as u64;
        self.update_position(norm, now_ms);
    }
}

fn cursor_image(bmp: &MetaBitmap, hot_x: i32, hot_y: i32) -> Option<CursorImage> {
    let (w, h) = (bmp.size().width, bmp.size().height);
    if w == 0 || h == 0 || w > MAX_CURSOR_SIDE as u32 || h > MAX_CURSOR_SIDE as u32 {
        return None;
    }
    let raw = bmp.bitmap_data()?;
    let fmt = bmp.format();
    let row_bytes = w as usize * 4;
    let stride = bmp.stride();
    let step = if stride == 0 { row_bytes } else { stride.unsigned_abs() as usize };
    if step < row_bytes || (h as usize - 1) * step + row_bytes > raw.len() {
        return None;
    }
    let mut color = vec![0u8; row_bytes * h as usize];
    let mask_stride = CursorImage::stride(w as u16);
    let mut mask = vec![0u8; mask_stride * h as usize];
    for j in 0..h as usize {
        let src_row = if stride < 0 { h as usize - 1 - j } else { j };
        let src = &raw[src_row * step..src_row * step + row_bytes];
        let dst = &mut color[j * row_bytes..(j + 1) * row_bytes];
        match fmt {
            VideoFormat::BGRA | VideoFormat::BGRx => dst.copy_from_slice(src),
            VideoFormat::RGBA | VideoFormat::RGBx => {
                for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                    d[0] = s[2]; d[1] = s[1]; d[2] = s[0]; d[3] = s[3];
                }
            }
            VideoFormat::ARGB | VideoFormat::xRGB => {
                for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                    d[0] = s[3]; d[1] = s[2]; d[2] = s[1]; d[3] = s[0];
                }
            }
            VideoFormat::ABGR | VideoFormat::xBGR => {
                for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                    d[0] = s[1]; d[1] = s[2]; d[2] = s[3]; d[3] = s[0];
                }
            }
            _ => return None,
        }
        let opaque = matches!(fmt, VideoFormat::BGRx | VideoFormat::RGBx | VideoFormat::xRGB | VideoFormat::xBGR);
        if opaque {
            for p in dst.chunks_exact_mut(4) { p[3] = 255; }
        } else {
            // Wayland/PipeWire cursor bitmaps are premultiplied; protocol expects straight alpha BGRA.
            // Also mark transparent pixels in the 1-bit AND mask and zero their RGB channels.
            for (x, p) in dst.chunks_exact_mut(4).enumerate() {
                let a = p[3] as u32;
                if a == 0 {
                    p[0] = 0; p[1] = 0; p[2] = 0;
                    mask[j * mask_stride + (x >> 3)] |= 0x80 >> (x & 7);
                } else if a < 255 {
                    for c in &mut p[..3] {
                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
        }
    }
    let img = CursorImage {
        width: w as u16,
        height: h as u16,
        hot_x: hot_x.clamp(0, w as i32 - 1) as u16,
        hot_y: hot_y.clamp(0, h as i32 - 1) as u16,
        disp_w: w as u16,
        disp_h: h as u16,
        color,
        mask,
    };
    img.valid().then_some(img)
}

struct Capture {
    format: Option<VideoInfoRaw>,
    geometry: Geometry,
    frames: Rc<CaptureSink>,
    cursor: CursorTracker,
    target_fps: Arc<AtomicU32>,
    key: Arc<AtomicBool>,
    last_frame: Instant,
    failure: Rc<Cell<Option<anyhow::Error>>>,
}

fn buffer_area(buf: &pw::buffer::Buffer<'_>, format: &VideoInfoRaw) -> Result<Area> {
    let crop = buf
        .find_meta::<MetaVideoCrop>()
        .map(|m| m.meta_region())
        .filter(|m| m.is_valid())
        .map(|m| (m.position().x, m.position().y, m.size().width, m.size().height));
    Area::new((format.size().width, format.size().height), crop)
}

fn has_valid_video_plane(buf: &mut pw::buffer::Buffer<'_>) -> Result<bool> {
    let [plane] = buf.datas_mut() else {
        return Err(anyhow!("expected a packed, single-plane PipeWire frame"));
    };
    let data_type = plane.type_();
    ensure!(
        matches!(data_type, DataType::MemPtr | DataType::MemFd | DataType::DmaBuf)
            && !plane.as_raw().chunk.is_null(),
        "invalid PipeWire video plane"
    );
    let chunk = plane.chunk();
    Ok(chunk.size() > 0 && !chunk.flags().contains(ChunkFlags::CORRUPTED))
}

fn extract_frame(buf: &mut pw::buffer::Buffer<'_>, format: &VideoInfoRaw, area: Area, dst: Vec<u8>) -> Result<Frame> {
    let [plane] = buf.datas_mut() else {
        return Err(anyhow!("expected a packed, single-plane PipeWire frame"));
    };
    let data_type = plane.type_();
    let chunk = plane.chunk();
    let (offset, size, stride) = (chunk.offset() as usize, chunk.size() as usize, chunk.stride());
    if data_type == DataType::DmaBuf {
        let raw = plane.as_raw();
        let map_len = (raw.maxsize as usize).max(offset.saturating_add(size));
        let map = DmaBufMap::map_read(raw.fd as libc::c_int, map_len)?;
        let src = map.as_slice().get(offset..offset + size).context("truncated PipeWire DMA-BUF chunk")?;
        copy_pixels(dst, src, stride, format.format(), area)
    } else {
        let data = plane.data().context("PipeWire did not map a CPU buffer")?;
        ensure!(!data.is_empty(), "empty PipeWire mapping");
        let src = data[offset % data.len()..].get(..size).context("truncated PipeWire chunk")?;
        copy_pixels(dst, src, stride, format.format(), area)
    }
}

impl Capture {
    fn process(&mut self, stream: &pw::stream::Stream) -> Result<()> {
        let paused = (self.frames.paused)();
        // Drain every queued buffer so one-shot cursor bitmaps on CURSOR_ONLY
        // buffers are never lost behind video frames, and copy only the latest
        // valid video frame.
        let mut latest_video: Option<pw::buffer::Buffer<'_>> = None;
        let mut latest_area: Option<Area> = None;
        while let Some(mut buf) = stream.dequeue_buffer() {
            let area = match &self.format {
                Some(format) => Some(buffer_area(&buf, format)?),
                None => None,
            };
            if let Some(meta) = buf.find_meta::<MetaCursor>() {
                self.cursor.update(meta, area, paused);
            }
            if paused || area.is_none() {
                continue;
            }
            if has_valid_video_plane(&mut buf)? {
                latest_video = Some(buf);
                latest_area = area;
            }
        }
        if paused { return Ok(()) }
        let Some(format) = &self.format else { return Ok(()) };
        let Some(mut buf) = latest_video else { return Ok(()) };
        let area = latest_area.expect("area computed when format is present");
        self.cursor.note_monitors(area);
        let fps = self.target_fps.load(Ordering::Relaxed).max(1);
        let now = Instant::now();
        if self.geometry.get() == Some(area) && !self.key.load(Ordering::Acquire)
            && now.duration_since(self.last_frame).as_micros() + 750 < 1_000_000 / u128::from(fps)
        {
            return Ok(());
        }
        // Drop only raw frames when the encoder is behind, never encoded references.
        let Ok(slot) = self.frames.frames.try_reserve() else { return Ok(()) };
        let frame = extract_frame(&mut buf, format, area, self.frames.pool.try_recv().unwrap_or_default())?;
        self.last_frame = now;
        self.geometry.set(Some(area));
        slot.send(frame);
        Ok(())
    }
}

pub(super) async fn run(
    fd: OwnedFd,
    node: u32,
    frames: Rc<CaptureSink>,
    geometry: Geometry,
    cursor: CursorConfig,
    target_fps: Arc<AtomicU32>,
    key: Arc<AtomicBool>,
) -> Result<()> {
    pw::init();
    let main = pw::main_loop::MainLoopRc::new(None)?;
    let context = pw::context::ContextRc::new(&main, None)?;
    let core = context.connect_fd_rc(fd, None)?;
    let stream = pw::stream::StreamBox::new(&core, "Remote Control",
        pw::properties::properties! { *pw::keys::MEDIA_TYPE => "Video", *pw::keys::MEDIA_CATEGORY => "Capture", *pw::keys::MEDIA_ROLE => "Screen" })?;
    let failure = Rc::new(Cell::new(None));
    let state = Capture {
        frames,
        geometry,
        format: None,
        cursor: CursorTracker::new(cursor),
        target_fps,
        key,
        last_frame: Instant::now() - std::time::Duration::from_secs(1),
        failure: failure.clone(),
    };
    let _listener = stream.add_local_listener_with_user_data(state)
        .state_changed(|_, state, _, new| match new {
            pw::stream::StreamState::Error(e) => state.failure.set(Some(anyhow!("PipeWire: {e}"))),
            pw::stream::StreamState::Unconnected => state.failure.set(Some(anyhow!("PipeWire disconnected"))),
            _ => {}
        })
        .param_changed(|stream, state, id, param| {
            if id == ParamType::Format.as_raw() {
                state.geometry.set(None);
                state.format = match param.map(|p| configure(stream, p)).transpose() {
                    Ok(info) => info,
                    Err(e) => { state.failure.set(Some(e)); None }
                };
            }
        })
        .process(|stream, state| {
            if let Err(e) = state.process(stream) { state.failure.set(Some(e)); }
        }).register()?;
    let [dmabuf_fmt, cpu_fmt] = formats(if crate::codec::hw_requested() { 144 } else { 60 })?;
    let flags = pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS;
    stream.connect(Direction::Input, Some(node), flags, &mut [
        Pod::from_bytes(&dmabuf_fmt).context("PipeWire DMA-BUF format")?,
        Pod::from_bytes(&cpu_fmt).context("PipeWire CPU format")?,
    ])?;
    // SAFETY: the loop owns this stable fd and outlives the registration.
    let io = unsafe { AsyncFd::register_with_interest(main.loop_().fd(), tokio::io::Interest::READABLE) }
        .map_err(std::io::Error::from)?;
    loop {
        let mut ready = io.readable().await?;
        let n = main.loop_().iterate(pw::loop_::Timeout::None);
        if let Some(err) = failure.take() { return Err(err); }
        ensure!(n >= 0 || n == -libc::EINTR, "PipeWire dispatch failed: {n}");
        if n == 0 { ready.clear_ready(); }
        tokio::task::yield_now().await;
    }
}

/// Dedicated OS thread holding a `!Send` PipeWire core for on-demand single-frame
/// screenshots in the pooled Wayland agent session (0% CPU while idle).
pub(super) struct FrameGrabber {
    tx: Option<std::sync::mpsc::Sender<tokio::sync::oneshot::Sender<Result<Frame>>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl FrameGrabber {
    pub(super) fn spawn(fd: OwnedFd, node: u32) -> Result<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<tokio::sync::oneshot::Sender<Result<Frame>>>();
        let (ready_tx, ready_rx) = std::sync::mpsc::sync_channel::<Result<()>>(1);
        let thread = std::thread::Builder::new()
            .name("pw-agent-grab".into())
            .spawn(move || {
                pw::init();
                let init = (|| -> Result<_> {
                    let main = pw::main_loop::MainLoopRc::new(None)?;
                    let context = pw::context::ContextRc::new(&main, None)?;
                    let core = context.connect_fd_rc(fd, None)?;
                    Ok((main, context, core))
                })();
                let (main, _context, core) = match init {
                    Ok(v) => {
                        let _ = ready_tx.send(Ok(()));
                        v
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e));
                        return;
                    }
                };
                while let Ok(reply) = rx.recv() {
                    let res = grab_one_frame(&main, &core, node, std::time::Duration::from_secs(3));
                    let _ = main.loop_().iterate(pw::loop_::Timeout::None);
                    let _ = reply.send(res);
                }
            })
            .context("spawn PipeWire frame grabber thread")?;
        ready_rx.recv().context("PipeWire frame grabber exited during init")??;
        Ok(Self { tx: Some(tx), thread: Some(thread) })
    }

    pub(super) async fn grab(&self) -> Result<Frame> {
        let tx = self.tx.as_ref().context("PipeWire frame grabber closed")?;
        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        tx.send(reply_tx).map_err(|_| anyhow!("PipeWire frame grabber stopped"))?;
        reply_rx.await.context("PipeWire frame grabber dropped reply")?
    }
}

impl Drop for FrameGrabber {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn grab_one_frame(
    main: &pw::main_loop::MainLoopRc,
    core: &pw::core::CoreRc,
    node: u32,
    budget: std::time::Duration,
) -> Result<Frame> {
    struct GrabState {
        format: Option<VideoInfoRaw>,
        frame: Rc<Cell<Option<Frame>>>,
        failure: Rc<Cell<Option<anyhow::Error>>>,
    }

    let stream = pw::stream::StreamBox::new(
        core,
        "Remote Control Agent Shot",
        pw::properties::properties! {
            *pw::keys::MEDIA_TYPE => "Video",
            *pw::keys::MEDIA_CATEGORY => "Capture",
            *pw::keys::MEDIA_ROLE => "Screen",
        },
    )?;
    let frame_cell = Rc::new(Cell::new(None));
    let failure = Rc::new(Cell::new(None));
    let state = GrabState {
        format: None,
        frame: frame_cell.clone(),
        failure: failure.clone(),
    };
    let _listener = stream
        .add_local_listener_with_user_data(state)
        .state_changed(|_, st, _, new| match new {
            pw::stream::StreamState::Error(e) => st.failure.set(Some(anyhow!("PipeWire: {e}"))),
            pw::stream::StreamState::Unconnected => st.failure.set(Some(anyhow!("PipeWire disconnected"))),
            _ => {}
        })
        .param_changed(|stream, st, id, param| {
            if id == ParamType::Format.as_raw() {
                st.format = match param.map(|p| configure(stream, p)).transpose() {
                    Ok(info) => info,
                    Err(e) => {
                        st.failure.set(Some(e));
                        None
                    }
                };
            }
        })
        .process(|stream, st| {
            let mut latest_video = None;
            let mut latest_area = None;
            while let Some(mut buf) = stream.dequeue_buffer() {
                let Some(format) = &st.format else { continue };
                let area = match buffer_area(&buf, format) {
                    Ok(a) => a,
                    Err(e) => {
                        st.failure.set(Some(e));
                        return;
                    }
                };
                if matches!(has_valid_video_plane(&mut buf), Ok(true)) {
                    latest_video = Some(buf);
                    latest_area = Some(area);
                }
            }
            let (Some(format), Some(mut buf), Some(area)) = (&st.format, latest_video, latest_area) else {
                return;
            };
            match extract_frame(&mut buf, format, area, Vec::new()) {
                Ok(f) => st.frame.set(Some(f)),
                Err(e) => st.failure.set(Some(e)),
            }
        })
        .register()?;

    let [dmabuf_fmt, cpu_fmt] = formats(30)?;
    let flags = pw::stream::StreamFlags::AUTOCONNECT | pw::stream::StreamFlags::MAP_BUFFERS;
    stream.connect(
        Direction::Input,
        Some(node),
        flags,
        &mut [
            Pod::from_bytes(&dmabuf_fmt).context("PipeWire DMA-BUF format")?,
            Pod::from_bytes(&cpu_fmt).context("PipeWire CPU format")?,
        ],
    )?;

    let deadline = Instant::now() + budget;
    let pw_fd = std::os::fd::AsRawFd::as_raw_fd(&main.loop_().fd());
    loop {
        let n = main.loop_().iterate(pw::loop_::Timeout::None);
        if let Some(frame) = frame_cell.take() {
            return Ok(frame);
        }
        if let Some(err) = failure.take() {
            return Err(err);
        }
        ensure!(n >= 0 || n == -libc::EINTR, "PipeWire dispatch failed: {n}");
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(anyhow!("timed out waiting for PipeWire screenshot frame"));
        }
        let wait_ms = remaining.as_millis().min(50) as libc::c_int;
        let mut pfd = libc::pollfd { fd: pw_fd, events: libc::POLLIN, revents: 0 };
        let _ = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stride_crop_geometry_and_format_changes() -> Result<()> {
        let area = Area::new((3, 2), Some((1, 0, 2, 2)))?;
        let src: Vec<_> = (0u8..28).collect();
        let frame = copy_pixels(vec![0xff; 512], &src, 16, VideoFormat::BGRA, area)?;
        assert_eq!(&frame.bgra[..8], &src[4..12]);
        assert_eq!(&frame.bgra[8..16], &src[20..28]);
        assert_eq!(frame.bgra.len(), 16 + 16);
        assert_eq!(&frame.bgra[16..], &[0; 16]);
        let flipped = copy_pixels(Vec::new(), &src, -16, VideoFormat::RGBx, area)?;
        assert_eq!(&flipped.bgra[..4], &[22, 21, 20, 23]);
        assert_eq!(area.logical(0., 1., (5, 3)), (2., 2.));
        assert!(copy_pixels(Vec::new(), &src[..27], 16, VideoFormat::BGRA, area).is_err());
        assert!(Area::new((3, 2), Some((1, 0, 3, 2))).is_err());
        assert!(Area::new((3, 2), Some((-1, 0, 1, 1))).is_err());
        let [dmabuf_fmt, cpu_fmt] = formats(60)?;
        assert!(Pod::from_bytes(&dmabuf_fmt).is_some());
        assert!(Pod::from_bytes(&cpu_fmt).is_some());
        Ok(())
    }

    fn dummy_cursor(pixel: u8) -> CursorImage {
        CursorImage {
            width: 2,
            height: 2,
            hot_x: 0,
            hot_y: 0,
            disp_w: 2,
            disp_h: 2,
            color: vec![pixel; 16],
            mask: vec![0; CursorImage::stride(2) * 2],
        }
    }

    #[test]
    fn cursor_tracker_watch_coalesces_and_suppresses_phantom_pos() {
        let (tx, rx) = watch::channel(CursorSync::default());
        let last_inject_ms = Arc::new(AtomicU64::new(0));
        let mut tracker = CursorTracker::new(CursorConfig {
            sync: tx,
            last_inject_ms: last_inject_ms.clone(),
            origin: Instant::now(),
            view_only: false,
        });

        tracker.set_image(dummy_cursor(1));
        assert_eq!(rx.borrow().shape_seq, 1);
        assert!(matches!(rx.borrow().shape, Some(CursorShape::Visible { .. })));

        // Identical shape is deduplicated.
        tracker.set_image(dummy_cursor(1));
        assert_eq!(rx.borrow().shape_seq, 1);

        // Hidden transition updates watch; repeated Hidden is deduplicated.
        tracker.set_hidden();
        assert_eq!(rx.borrow().shape_seq, 2);
        assert!(matches!(rx.borrow().shape, Some(CursorShape::Hidden)));
        tracker.set_hidden();
        assert_eq!(rx.borrow().shape_seq, 2);

        // Restore visible shape after Hidden.
        tracker.set_image(dummy_cursor(1));
        assert_eq!(rx.borrow().shape_seq, 3);
        assert!(matches!(rx.borrow().shape, Some(CursorShape::Visible { .. })));

        // Remote driving tracks last_norm without emitting phantom CursorPos 150ms later.
        last_inject_ms.store(1000, Ordering::Relaxed);
        tracker.update_position(Some((1000, 2000)), 1050);
        assert_eq!(rx.borrow().pos_seq, 0);
        tracker.update_position(Some((1000, 2000)), 1300);
        assert_eq!(rx.borrow().pos_seq, 0);

        // Genuine local movement after remote driving ends DOES emit CursorPos.
        tracker.update_position(Some((1500, 2000)), 1350);
        assert_eq!(rx.borrow().pos_seq, 1);
        assert_eq!(rx.borrow().pos, Some(Some((1500, 2000))));

        // Monitors emitted once per physical area change.
        let area = Area::new((2560, 1600), None).unwrap();
        tracker.note_monitors(area);
        assert_eq!(rx.borrow().monitors, Some((2560, 1600)));
    }
}
