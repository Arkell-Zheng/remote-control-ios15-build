//! macOS clipboard sharing. Finder receives ordinary file URLs only after a
//! bounded worker has staged a complete offer. No network or filesystem walk
//! runs in an AppKit data-provider callback. Pasteboard ownership is polled.

#![allow(dead_code)]

use std::{
    fs, io,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc, atomic::{AtomicBool, Ordering}},
    thread::JoinHandle,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, bail};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardTypeTIFF};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use tokio::sync::mpsc::UnboundedSender;

use crate::{
    clipfiles::{self, Entry, Source},
    log,
};

pub const MAX_TEXT: usize = 16 << 20;
pub const MAX_PIXELS: u64 = 40_000_000;
pub const MAX_TRANSFER: usize = 64 << 20;

pub const FORMAT_TEXT: u8 = 1;
pub const FORMAT_PNG: u8 = 2;
pub const FORMAT_FILES: u8 = 3;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// RGBA rows, top-down, straight alpha.
    pub rgba: Vec<u8>,
}

#[derive(Clone)]
pub struct Remote {
    pub src: Arc<Source>,
    pub entries: Arc<Vec<Entry>>,
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Remote(copy {}, {})", self.src.seq, clipfiles::describe(&self.entries))
    }
}

impl PartialEq for Remote {
    fn eq(&self, o: &Remote) -> bool {
        Arc::ptr_eq(&self.src, &o.src)
    }
}

impl Eq for Remote {}

impl Hash for Remote {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.src.seq.hash(h);
        self.entries.hash(h);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Content {
    Text(String),
    Image(Image),
    Files(Vec<PathBuf>),
    Remote(Remote),
}

impl Content {
    pub fn describe(&self) -> String {
        match self {
            Content::Text(t) => format!("text ({} bytes)", t.len()),
            Content::Image(i) => format!("image {}x{}", i.width, i.height),
            Content::Files(p) => format!("{} copied files or folders", p.len()),
            Content::Remote(r) => clipfiles::describe(&r.entries),
        }
    }

    fn digest(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }

    pub fn encode(&self) -> Result<(u8, Vec<u8>)> {
        Ok(match self {
            Content::Text(t) => (FORMAT_TEXT, t.as_bytes().to_vec()),
            Content::Image(i) => (FORMAT_PNG, png_encode(i)?),
            Content::Files(_) | Content::Remote(_) => bail!("files are not sent as clipboard data"),
        })
    }

    pub fn decode(format: u8, data: &[u8]) -> Result<Content> {
        Ok(match format {
            FORMAT_TEXT => {
                if data.len() > MAX_TEXT {
                    bail!("text of {} bytes is too long", data.len());
                }
                Content::Text(String::from_utf8_lossy(data).into_owned())
            }
            FORMAT_PNG => Content::Image(png_decode(data)?),
            f => bail!("unknown clipboard format {f}"),
        })
    }
}

fn check_size(width: u64, height: u64) -> Result<()> {
    if height == 0 || width == 0 || width > MAX_PIXELS / height {
        bail!("image {width}x{height} is empty or larger than {MAX_PIXELS} pixels");
    }
    Ok(())
}

pub fn png_encode(img: &Image) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, img.width, img.height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.set_compression(png::Compression::Fast);
    enc.write_header()?.write_image_data(&img.rgba)?;
    Ok(out)
}

pub fn png_decode(data: &[u8]) -> Result<Image> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(data));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info()?;
    let info = reader.info();
    check_size(info.width as u64, info.height as u64)?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut buf)?;
    let (w, h) = (frame.width, frame.height);
    let rgba = match frame.color_type {
        png::ColorType::Rgba => { buf.truncate(frame.buffer_size()); buf },
        png::ColorType::Rgb => buf[..frame.buffer_size()].chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf[..frame.buffer_size()].chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => buf[..frame.buffer_size()].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => bail!("indexed png after normalization"),
    };
    Ok(Image { width: w, height: h, rgba })
}

/// What the pasteboard holds now: copied files first (Finder also puts their
/// names as text), then an image, then text.
fn read(pb: &NSPasteboard) -> Option<Content> {
    read_with_root(pb, &paste_root())
}

fn read_with_root(pb: &NSPasteboard, root: &Path) -> Option<Content> {
    unsafe {
        if let Some(items) = pb.pasteboardItems() {
            let mut files = Vec::new();
            for item in items.iter() {
                if let Some(s) = item.stringForType(&NSString::from_str("public.file-url")) {
                    if let Some(url) = NSURL::URLWithString(&s)
                        && let Some(p) = url.path()
                    {
                        files.push(PathBuf::from(p.to_string()));
                    }
                }
            }
            if !files.is_empty() {
                // Do not re-offer a different session's private staged files.
                let real_root = fs::canonicalize(root).ok();
                if files.iter().any(|p| is_under_paste_root(p, root, real_root.as_deref())) { return None; }
                return Some(Content::Files(files));
            }
        }
        for ty in [NSPasteboardTypePNG, NSPasteboardTypeTIFF] {
            if let Some(data) = pb.dataForType(ty) {
                if let Some(img) = image_from_data(&data, ty == NSPasteboardTypePNG) {
                    return Some(Content::Image(img));
                }
            }
        }
        if let Some(s) = pb.stringForType(NSPasteboardTypeString) {
            let t = s.to_string();
            if !t.is_empty() && t.len() <= MAX_TEXT {
                return Some(Content::Text(t));
            }
        }
    }
    None
}

/// A PNG (or TIFF, through AppKit's image rep) as RGBA.
fn image_from_data(data: &NSData, is_png: bool) -> Option<Image> {
    image_from_data_bounded(data, is_png, MAX_TRANSFER, MAX_TRANSFER)
}

fn image_from_data_bounded(data: &NSData, is_png: bool, input_limit: usize, converted_limit: usize) -> Option<Image> {
    if !(1..=input_limit).contains(&data.len()) { return None; }
    // NSData can have mutable subclasses. Keep a bounded, owned snapshot for Rust's decoder.
    if is_png { return png_decode(&data.to_vec()).ok(); }
    unsafe {
        use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
        let rep = NSBitmapImageRep::imageRepWithData(data)?;
        check_size(rep.pixelsWide().try_into().ok()?, rep.pixelsHigh().try_into().ok()?).ok()?;
        let props = objc2_foundation::NSDictionary::new();
        let png = rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props)?;
        if !(1..=converted_limit).contains(&png.len()) { return None; }
        png_decode(&png.to_vec()).ok()
    }
}

/// AppKit's `NSPasteboard` is not thread-safe; serialize all accesses across
/// the clipboard worker thread, UI helpers (`get_text`/`set_text`/`copy_image`),
/// and parallel unit tests.
static PASTEBOARD_LOCK: Mutex<()> = Mutex::new(());

fn with_general_pasteboard<R>(f: impl FnOnce(&NSPasteboard) -> R) -> R {
    let _guard = PASTEBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    objc2::rc::autoreleasepool(|_| {
        let pb = NSPasteboard::generalPasteboard();
        f(&pb)
    })
}

pub(crate) fn get_text() -> Option<String> {
    with_general_pasteboard(|pb| unsafe {
        let items = pb.pasteboardItems()?;
        items
            .iter()
            .find_map(|item| item.stringForType(NSPasteboardTypeString))
            .map(|text| text.to_string())
    })
}

pub(crate) fn set_text(text: String) -> Result<()> {
    with_general_pasteboard(|pb| write(pb, &Content::Text(text)))
}

fn file_urls(paths: &[PathBuf]) -> Retained<NSArray<ProtocolObject<dyn objc2_app_kit::NSPasteboardWriting>>> {
    let urls: Vec<_> = paths.iter().map(|p| NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))).collect();
    let objs: Vec<_> = urls.into_iter().map(ProtocolObject::from_retained).collect();
    NSArray::from_retained_slice(&objs)
}

// A failed replacement must not retire a still-published stage. If it already
// cleared our board, restore its ordinary URLs, but never overwrite a newer local copy.
fn replace_board(
    pb: &NSPasteboard, seen: &mut isize, ready: &mut Option<Offer>,
    apply: impl FnOnce(&mut dyn FnMut() -> Result<()>) -> Result<()>,
) -> Result<isize> {
    replace_board_with_restore(pb, seen, ready, apply, |urls| pb.writeObjects(urls))
}

fn replace_board_with_restore(
    pb: &NSPasteboard, seen: &mut isize, ready: &mut Option<Offer>,
    apply: impl FnOnce(&mut dyn FnMut() -> Result<()>) -> Result<()>,
    restore: impl FnOnce(&NSArray<ProtocolObject<dyn objc2_app_kit::NSPasteboardWriting>>) -> bool,
) -> Result<isize> {
    let expected = *seen;
    let mut cleared = None;
    let result = apply(&mut || {
        anyhow::ensure!(pb.changeCount() == expected, "clipboard changed before write");
        let count = pb.clearContents();
        // Remember only the generation we claimed, even if writing or restoring fails.
        // A later local generation still differs and must be picked up by the poll.
        *seen = count;
        cleared = Some(count);
        Ok(())
    });
    if let Err(err) = result {
        if let Some(count) = cleared && let Some(offer) = ready
            && offer.count == expected && let Phase::Ready(stage) = &offer.phase
            && let Some(paths) = &stage.published
        {
            let urls = file_urls(paths);
            if pb.changeCount() == count {
                if restore(&urls) {
                    offer.count = count;
                } else {
                    log!("clipboard: could not restore prior file URLs");
                    ready.take();
                }
            }
        }
        return Err(err);
    }
    let count = cleared.context("clipboard write did not claim the board")?;
    ready.take();
    Ok(count)
}

fn write(pb: &NSPasteboard, c: &Content) -> Result<()> {
    write_owned(pb, c, &mut pb.changeCount(), &mut None).map(|_| ())
}

fn write_owned(pb: &NSPasteboard, c: &Content, seen: &mut isize, ready: &mut Option<Offer>) -> Result<isize> {
    replace_board(pb, seen, ready, |claim| unsafe {
        match c {
            Content::Text(t) => {
                let text = NSString::from_str(t);
                claim()?;
                if !pb.setString_forType(&text, NSPasteboardTypeString) {
                    bail!("NSPasteboard refused the text");
                }
            }
            Content::Image(i) => {
                let png = png_encode(i)?;
                let data = NSData::with_bytes(&png);
                claim()?;
                if !pb.setData_forType(Some(&data), NSPasteboardTypePNG) {
                    bail!("NSPasteboard refused the image");
                }
            }
            Content::Files(paths) => {
                let arr = file_urls(paths);
                claim()?;
                if !pb.writeObjects(&arr) {
                    bail!("NSPasteboard refused the file URLs");
                }
            }
            Content::Remote(_) => bail!("remote files must finish staging before publication"),
        }
        Ok(())
    })
}

// Finder's paste operation synchronously reads public.file-url. Do not make it
// wait on a remote stream or publish URLs pointing to partial files. Stage the
// authorized offer in a worker, then advertise ordinary, fully local file URLs.
fn paste_root() -> PathBuf { std::env::temp_dir().join("remote-control-paste") }
// APFS exposes the same temporary directory through two path spellings.
fn is_under_paste_root(path: &Path, root: &Path, real_root: Option<&Path>) -> bool {
    fn alias(p: &Path) -> &Path {
        if p.starts_with("/private/var") || p.starts_with("/private/tmp") {
            // Keep a common relative namespace for these two absolute aliases.
            p.strip_prefix("/private").unwrap()
        } else if p.starts_with("/var") || p.starts_with("/tmp") {
            p.strip_prefix("/").unwrap()
        } else { p }
    }
    let under = |p: &Path, r: &Path| {
        p.starts_with(r) || (p.is_absolute() && r.is_absolute() && alias(p).starts_with(alias(r)))
    };
    if under(path, root) { return true; }
    if real_root.is_some_and(|r| under(path, r)) { return true; }
    fs::canonicalize(path).is_ok_and(|p| under(&p, root) || real_root.is_some_and(|r| under(&p, &r)))
}

const TRANSFER_TTL: Duration = Duration::from_secs(10 * 60);
const OFFER_TTL: Duration = Duration::from_secs(60 * 60);
const COPY_GRACE: Duration = Duration::from_secs(60 * 60);
const MAX_BYTES: u64 = 1 << 30;
const MAX_STAGES: usize = 256;
const TOTAL_STAGING_BYTES: u64 = 4 << 30;

fn transfer_budget(bytes: u64) -> Duration { TRANSFER_TTL.max(clipfiles::serve_budget(bytes)) }

fn stage_name(s: &str) -> bool {
    s.split_once('-').is_some_and(|(p, n)| p.parse::<u32>().is_ok() && n.parse::<u64>().is_ok()
        && !p.starts_with('+') && !n.starts_with('+'))
}

// Keep a directory lock for the entire period in which any session/process
// could publish or use this stage. Old versions did not lock: for these also
// protect live foreign PIDs. Never follow symlinks or remove the parent.
fn sweep(root: &Path, grace: Duration) {
    if !fs::symlink_metadata(root).is_ok_and(|m| m.is_dir()) { return; }
    let Ok(root_lock) = fs::File::open(root) else { return };
    if root_lock.lock().is_ok() && let Err(e) = sweep_locked(root, grace) {
        log!("clipboard: staging cleanup failed: {e}");
    }
}

struct Staged {
    path: PathBuf,
    charge: u64,
    modified: SystemTime,
    legacy: bool,
    pid: u32,
}

// Only NotFound means a concurrent cleanup removed an entry. Never
// undercharge a surviving legacy directory or a malformed reservation.
fn staged_entry(e: fs::DirEntry) -> io::Result<Option<Staged>> {
    use io::Read;
    let name = e.file_name();
    let Some(name) = name.to_str().filter(|s| stage_name(s)) else { return Ok(None) };
    if !e.file_type()?.is_dir() { return Ok(None); }
    let path = e.path();
    let marker = path.join(".reserved");
    let (legacy, charge) = match fs::symlink_metadata(&marker) {
        Ok(m) if m.is_file() && m.len() == 8 => {
            let mut bytes = [0; 8];
            fs::File::open(marker)?.read_exact(&mut bytes)?;
            (false, u64::from_be_bytes(bytes).min(MAX_BYTES))
        }
        Ok(_) => (false, MAX_BYTES),
        Err(err) if err.kind() == io::ErrorKind::NotFound => (true, MAX_BYTES),
        Err(err) => return Err(err),
    };
    let modified = fs::symlink_metadata(&path)?.modified()?;
    let pid = name.split_once('-').unwrap().0.parse().unwrap();
    Ok(Some(Staged { path, charge, modified, legacy, pid }))
}

fn inventory(root: &Path) -> io::Result<Vec<Staged>> {
    let mut out = Vec::new();
    for e in fs::read_dir(root)? {
        match e.and_then(staged_entry) {
            Ok(Some(s)) => out.push(s),
            Ok(None) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(out)
}

fn remove_retired(s: &Staged, grace: Duration) -> bool {
    if s.legacy && let Ok(pid) = i32::try_from(s.pid)
        && pid > 0 && (unsafe { libc::kill(pid, 0) } == 0
            || io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)) { return false; }
    let Ok(lock) = fs::File::open(&s.path) else { return false };
    if lock.try_lock().is_err() { return false; }
    // Retirement may update mtime after inventory; read it under the stage lock.
    if !grace.is_zero() && !lock.metadata().and_then(|m| m.modified()).ok()
        .and_then(|t| t.elapsed().ok()).is_some_and(|age| age >= grace) { return false; }
    match fs::remove_dir_all(&s.path) {
        Ok(()) => true,
        Err(e) => { log!("clipboard: cannot remove retired stage: {e}"); false }
    }
}

fn sweep_locked(root: &Path, grace: Duration) -> io::Result<()> {
    for s in inventory(root)? { remove_retired(&s, grace); }
    Ok(())
}

fn ensure_capacity(root: &Path, bytes: u64) -> Result<()> {
    let usage = |stages: &[Staged]| stages.iter().fold(bytes, |sum, s| sum.saturating_add(s.charge));
    let fits = |count, total| count < MAX_STAGES && total <= TOTAL_STAGING_BYTES;
    let stages = inventory(root)?;
    if fits(stages.len(), usage(&stages)) { return Ok(()); }
    sweep_locked(root, COPY_GRACE)?;
    let mut stages = inventory(root)?;
    let (mut count, mut total) = (stages.len(), usage(&stages));
    stages.sort_by_key(|s| s.modified);
    for s in stages {
        if fits(count, total) { break; }
        // A legacy stage has no reliable lock protocol. Never evict it early.
        if !s.legacy && remove_retired(&s, Duration::ZERO) {
            count -= 1;
            total -= s.charge;
        }
    }
    anyhow::ensure!(fits(count, total), "clipboard staging area full; earlier Finder copies are being retained");
    Ok(())
}

fn start_sweeper() -> Result<()> {
    static STARTED: std::sync::Mutex<bool> = std::sync::Mutex::new(false);
    let mut started = STARTED.lock().unwrap();
    if !*started {
        std::thread::Builder::new().name("clipboard-cleanup".into()).spawn(|| loop {
            sweep(&paste_root(), COPY_GRACE);
            std::thread::sleep(Duration::from_secs(60));
        })?;
        *started = true;
    }
    Ok(())
}

struct Stage { dir: PathBuf, lock: fs::File, published: Option<Vec<PathBuf>> }
impl Stage {
    fn create(root: &Path, bytes: u64) -> Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        match fs::DirBuilder::new().mode(0o700).create(root) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {},
            r => r?,
        }
        anyhow::ensure!(fs::symlink_metadata(root)?.is_dir(), "clipboard staging root is not a directory");
        // Reserve the declared size under a cross-process lock. Many small
        // copies fit without retiring a directory Finder might still need.
        let allocate = fs::File::open(root)?;
        allocate.lock()?;
        anyhow::ensure!(bytes <= MAX_BYTES, "clipboard offer exceeds 1 GiB staging budget");
        ensure_capacity(root, bytes)?;
        // The remote sequence alone is not unique across simultaneous sessions.
        let dir = root.join(format!("{}-{}", std::process::id(), getrandom::u64().map_err(|e| anyhow::anyhow!("stage id: {e}"))?));
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let lock = match fs::File::open(&dir).and_then(|f| { f.lock()?; Ok(f) }) {
            Ok(f) => f,
            Err(e) => { let _ = fs::remove_dir(&dir); return Err(e.into()); }
        };
        let stage = Self { dir, lock, published: None };
        let init = fs::write(stage.dir.join(".reserved"), bytes.to_be_bytes())
            .and_then(|_| fs::create_dir(stage.dir.join("files")));
        drop(allocate); // Stage::drop may need the same root lock on init failure.
        init?;
        Ok(stage)
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        let result = (|| -> io::Result<()> {
            let root = fs::File::open(self.dir.parent().unwrap())?;
            root.lock()?; // synchronize disappearance and retirement timestamps with inventory
            if self.published.is_some() {
                // Finder does not signal copy completion. Start grace at retirement.
                self.lock.set_modified(SystemTime::now())
            } else { fs::remove_dir_all(&self.dir) }
        })();
        if let Err(e) = result { log!("clipboard: could not retire stage: {e}"); }
    }
}

struct Prepared { stage: Stage, paths: Vec<PathBuf> }
struct Pending {
    done: mpsc::Receiver<Result<Prepared>>,
    stop: tokio::sync::watch::Sender<bool>,
}
impl Drop for Pending {
    fn drop(&mut self) { self.stop.send_replace(true); }
}
static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

const NOTICE_COOLDOWN: Duration = Duration::from_secs(8);

#[derive(Default)]
struct NoticeGate {
    notifying: AtomicBool,
    last: Mutex<Option<Instant>>,
}

struct NoticePermit<'a>(&'a NoticeGate);
impl Drop for NoticePermit<'_> {
    fn drop(&mut self) { self.0.notifying.store(false, Ordering::Release); }
}

impl NoticeGate {
    fn begin(&self, now: Instant) -> Option<NoticePermit<'_>> {
        if self.notifying.swap(true, Ordering::AcqRel) { return None; }
        let permit = NoticePermit(self);
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| now.saturating_duration_since(t) < NOTICE_COOLDOWN) { return None; }
        *last = Some(now);
        Some(permit)
    }
}

#[cfg(test)]
thread_local! { static TEST_NOTICES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) }; }

fn notify_sync_failure(stopping: Option<&Arc<AtomicBool>>) {
    if stopping.is_some_and(|s| s.load(Ordering::Acquire)) { return; }
    #[cfg(test)]
    TEST_NOTICES.with(|n| n.set(n.get() + 1));
    #[cfg(not(test))]
    {
        static GATE: std::sync::LazyLock<NoticeGate> = std::sync::LazyLock::new(NoticeGate::default);
        let Some(permit) = GATE.begin(Instant::now()) else { return; };
        let stopping = stopping.cloned();
        let started = std::thread::Builder::new().name("clipboard-notice".into()).spawn(move || {
            let _permit = permit; // Also releases the gate on thread creation failure or unwind.
            if stopping.is_some_and(|s| s.load(Ordering::Acquire)) { return; }
            let script = crate::i18n::tr(
                r#"display notification "远程复制的文件没能同步到这台 Mac。请在发送端重新复制，或改用文件传输。" with title "Remote Control""#,
                r#"display notification "Copied files from the remote device could not sync to this Mac. Copy again on the remote device, or use File Transfer." with title "Remote Control""#,
            );
            if !std::process::Command::new("/usr/bin/osascript").args(["-e", script]).status().is_ok_and(|s| s.success()) {
                log!("clipboard: local notification unavailable");
            }
        });
        if started.is_err() { log!("clipboard: could not start local notification"); }
    }
}

fn report_file_error(error: &anyhow::Error, current: bool, stopping: &Arc<AtomicBool>) {
    // fetch_file can wrap the cancellation with staging context.
    if current && !matches!(error.root_cause().to_string().as_str(),
        "clipboard transfer cancelled" | "clipboard changed before staging" |
        "clipboard changed while staging" | "clipboard changed before write" | "clipboard session closed"
    ) {
        notify_sync_failure(Some(stopping));
    }
}

// The network receiver validates before queueing. Admission validates independently
// and reports its errors at the point where the current board and session are known.
pub(crate) fn validate_offer(entries: &[Entry]) -> Result<u64> {
    validate_entries(entries).inspect_err(|_| notify_sync_failure(None))
}

fn validate_entries(entries: &[Entry]) -> Result<u64> {
    anyhow::ensure!(!entries.is_empty() && entries.len() <= clipfiles::MAX_ENTRIES, "invalid clipboard offer length");
    clipfiles::validate_tree(entries, true)?;
    let mut bytes = 0u64;
    for e in entries {
        bytes = bytes.checked_add(e.size).filter(|n| *n <= MAX_BYTES)
            .context("clipboard offer exceeds 1 GiB staging budget")?;
    }
    anyhow::ensure!(entries.iter().any(|e| !e.rel.contains('/')), "clipboard offer has no top-level items");
    Ok(bytes)
}

enum Admit<T, P> {
    Started(isize, T),
    Busy(P),
}

// A newer remote batch supersedes pending work even if it can't be admitted.
// Never discard a published owner or clear the pasteboard before staging completes.
fn admit_offer<'a, T, P>(
    pb: &NSPasteboard,
    expected: isize,
    held: &mut Option<Offer>,
    entries: &[Entry],
    payload: P,
    slots: &'a tokio::sync::Semaphore,
    start: impl FnOnce(P, u64, tokio::sync::SemaphorePermit<'a>) -> Result<T>,
) -> Result<Admit<T, P>> {
    if matches!(held, Some(Offer { phase: Phase::Loading(_), .. })) {
        held.take(); // Signals cancellation and disconnects the obsolete result receiver.
    }
    let bytes = validate_entries(entries)?;
    anyhow::ensure!(pb.changeCount() == expected, "clipboard changed before staging");
    let Ok(permit) = slots.try_acquire() else {
        return Ok(Admit::Busy(payload));
    };
    let worker = start(payload, bytes, permit)?;
    Ok(Admit::Started(expected, worker))
}

fn start_or_queue<'a, T, P>(
    pb: &NSPasteboard,
    expected: isize,
    held: &mut Option<Offer>,
    pending_next: &mut Option<P>,
    entries: &[Entry],
    payload: P,
    slots: &'a tokio::sync::Semaphore,
    start: impl FnOnce(P, u64, tokio::sync::SemaphorePermit<'a>) -> Result<T>,
) -> Result<Option<(isize, T)>> {
    *pending_next = None;
    match admit_offer(pb, expected, held, entries, payload, slots, start)? {
        Admit::Started(count, worker) => Ok(Some((count, worker))),
        Admit::Busy(payload) => {
            *pending_next = Some(payload);
            Ok(None)
        }
    }
}

impl Pending {
    fn start(r: Remote, bytes: u64, permit: tokio::sync::SemaphorePermit<'static>) -> Result<(Instant, Self)> {
        let until = Instant::now() + transfer_budget(bytes);
        let (stop, mut cancel) = tokio::sync::watch::channel(false);
        let (tx, done) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("clipboard-prefetch".into()).spawn(move || {
            let mut stage = None;
            let result = (|| -> Result<Vec<PathBuf>> {
                let deadline = tokio::time::Instant::from_std(until);
                let stage = stage.insert(Stage::create(&paste_root(), bytes)?);
                let mut paths = Vec::new();
                for (i, e) in r.entries.iter().enumerate() {
                    anyhow::ensure!(!*cancel.borrow(), "clipboard transfer cancelled");
                    anyhow::ensure!(tokio::time::Instant::now() < deadline, "clipboard transfer timed out");
                    let path = stage.dir.join("files").join(&e.rel);
                    if !e.rel.contains('/') { paths.push(path.clone()); }
                    if e.dir { fs::create_dir_all(&path)?; } else {
                        fs::create_dir_all(path.parent().context("missing staging parent")?)?;
                        clipfiles::fetch_file(&r.src, i as u32, e, &path, deadline, &mut cancel)
                            .with_context(|| format!("staging {}", e.rel))?;
                    }
                }
                anyhow::ensure!(!paths.is_empty(), "clipboard offer has no top-level files");
                Ok(paths)
            })();
            // Cancellation can leave a large directory to delete. Make the
            // worker slot available before dropping it or attempting delivery.
            drop(permit);
            let result = result.map(|paths| Prepared { stage: stage.take().unwrap(), paths });
            let _ = tx.send(result);
        })?;
        Ok((until, Self { done, stop }))
    }
}

enum Phase { Loading(Pending), Ready(Stage) }
struct Offer { count: isize, until: Instant, phase: Phase }
impl Offer {
    fn current(&self, count: isize, now: Instant) -> bool { self.count == count && now < self.until }
}

// Return the pasteboard generation of our write (do not consume a later
// local copy as our own). Never hand Finder a pending directory or partial URL.
fn publish(pb: &NSPasteboard, paths: &[PathBuf], seen: &mut isize, synced: &mut Option<u64>, ready: &mut Option<Offer>) -> Result<isize> {
    let arr = file_urls(paths);
    let count = replace_board(pb, seen, ready, |claim| {
        claim()?;
        anyhow::ensure!(pb.writeObjects(&arr), "NSPasteboard refused the file URLs");
        Ok(())
    })?;
    *synced = None;
    Ok(count)
}


fn retire_stale_offer(pb: &NSPasteboard, held: &mut Option<Offer>, synced: &mut Option<u64>, stopping: Option<&Arc<AtomicBool>>) -> Option<isize> {
    let count = pb.changeCount();
    if held.as_ref()?.current(count, Instant::now()) { return None; }
    let offer = held.take()?;
    if offer.count != count { return None; } // A new local copy owns the pasteboard.
    if !matches!(offer.phase, Phase::Ready(_)) {
        // Staging never cleared or claimed the pasteboard; preserve whatever was there.
        log!("clipboard: file offer staging expired");
        if pb.changeCount() == count { notify_sync_failure(stopping); }
        return None;
    }
    let seen = pb.clearContents();
    *synced = None;
    log!("clipboard: file offer expired");
    Some(seen)
}

/// On session disconnect, cancel any in-flight staging and drop any queued
/// remote offer (releasing its `Source`), while leaving a `Phase::Ready`
/// pasteboard intact so Finder can still paste during `COPY_GRACE`.
fn retire_on_disconnect<P>(held: &mut Option<Offer>, pending_next: &mut Option<P>) {
    pending_next.take();
    held.take();
}

fn take_local_change<P>(now: isize, seen: &mut isize, pending_next: &mut Option<P>, held: &mut Option<Offer>) -> bool {
    if now == *seen { return false; }
    *seen = now;
    pending_next.take();
    if matches!(held, Some(Offer { phase: Phase::Loading(_), .. })) { held.take(); }
    true
}

fn should_forward_local(c: &Content, synced: &mut Option<u64>) -> bool {
    let digest = c.digest();
    if *synced == Some(digest) && !matches!(c, Content::Files(_)) { return false; }
    *synced = Some(digest);
    true
}

/// The clipboard thread. Dropping it stops the thread.
pub struct Clipboard {
    set_tx: mpsc::Sender<Option<Content>>,
    stopping: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Clipboard {
    /// Local changes arrive on `changed`.
    pub fn start(changed: UnboundedSender<Content>, _service: bool) -> Result<Clipboard> {
        start_sweeper()?;
        let (set_tx, set_rx) = mpsc::channel::<Option<Content>>();
        let stopped = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stopped);
        let thread = std::thread::Builder::new().name("clipboard".into()).spawn(move || {
            let mut seen = with_general_pasteboard(|pb| pb.changeCount());
            // What both sides have now (sent or written): not sent again when
            // the pasteboard says so once more (our own write, or a clipboard
            // sharer such as a VM's or another remote tool putting it back).
            let mut synced: Option<u64> = None;
            // Keep the published stage pinned independently while its replacement loads.
            let mut ready: Option<Offer> = None;
            let mut held: Option<Offer> = None;
            let mut pending_next: Option<Remote> = None;
            loop {
                let event = set_rx.recv_timeout(Duration::from_millis(100));
                if stopping.load(Ordering::Acquire) || matches!(&event,
                    Ok(None) | Err(mpsc::RecvTimeoutError::Disconnected)) { break; }
                let keep_running = with_general_pasteboard(|pb| {
                    // A local copy made between polls takes precedence over a
                    // previously queued remote write; process it below instead.
                    if let Ok(Some(c)) = event && pb.changeCount() == seen {
                        // A newer remote copy cancels unfinished work. Published
                        // files keep their on-disk grace period without the session.
                        if let Content::Remote(r) = c {
                            let entries = Arc::clone(&r.entries);
                            match start_or_queue(
                                pb,
                                seen,
                                &mut held,
                                &mut pending_next,
                                &entries,
                                r,
                                &SLOTS,
                                |r, bytes, permit| Pending::start(r, bytes, permit),
                            ) {
                                Ok(Some((count, (until, p)))) => {
                                    held = Some(Offer { count, until, phase: Phase::Loading(p) });
                                }
                                Ok(None) => log!("clipboard: workers busy, queued latest file offer"),
                                Err(e) => {
                                    report_file_error(&e, pb.changeCount() == seen, &stopping);
                                    log!("clipboard: cannot start file offer: {e:#}");
                                }
                            }
                        } else {
                            pending_next = None;
                            held.take();
                            match write_owned(pb, &c, &mut seen, &mut ready) {
                                Ok(count) => { seen = count; synced = Some(c.digest()); }
                                Err(e) => log!("clipboard: {e:#}"),
                            }
                        }
                    }
                    let _ = retire_stale_offer(pb, &mut held, &mut synced, Some(&stopping));
                    // Do not clear the board out from under an accepted replacement.
                    if held.is_none() && let Some(count) = retire_stale_offer(pb, &mut ready, &mut synced, Some(&stopping)) { seen = count; }
                    if pb.changeCount() == seen && let Some(r) = pending_next.take() {
                        let entries = Arc::clone(&r.entries);
                        match start_or_queue(
                            pb,
                            seen,
                            &mut held,
                            &mut pending_next,
                            &entries,
                            r,
                            &SLOTS,
                            |r, bytes, permit| Pending::start(r, bytes, permit),
                        ) {
                            Ok(Some((count, (until, p)))) => {
                                held = Some(Offer { count, until, phase: Phase::Loading(p) });
                            }
                            Ok(None) => {}
                            Err(e) => {
                                report_file_error(&e, pb.changeCount() == seen, &stopping);
                                log!("clipboard: cannot start queued file offer: {e:#}");
                            }
                        }
                    }
                    let result = match held.as_ref().map(|h| &h.phase) {
                        Some(Phase::Loading(p)) => match p.done.try_recv() {
                            Ok(result) => Some(result),
                            Err(mpsc::TryRecvError::Empty) => None,
                            Err(_) => Some(Err(anyhow::anyhow!("clipboard worker stopped"))),
                        },
                        _ => None,
                    };
                    if let Some(result) = result {
                        let expected = held.take().unwrap().count;
                        let next_ready = result.and_then(|mut p| {
                            anyhow::ensure!(!stopping.load(Ordering::Acquire), "clipboard session closed");
                            anyhow::ensure!(seen == expected, "clipboard changed while staging");
                            let count = publish(pb, &p.paths, &mut seen, &mut synced, &mut ready)?;
                            p.stage.published = Some(p.paths);
                            Ok((count, p.stage))
                        });
                        match next_ready {
                            Ok((count, stage)) => {
                                seen = count;
                                ready = Some(Offer { count, until: Instant::now() + OFFER_TTL, phase: Phase::Ready(stage) });
                                log!("clipboard: file URLs ready for Finder");
                            }
                            Err(e) => {
                                report_file_error(&e, pb.changeCount() == seen, &stopping);
                                log!("clipboard: file offer not published: {e:#}");
                            }
                        }
                    }
                    if take_local_change(pb.changeCount(), &mut seen, &mut pending_next, &mut held)
                        && let Some(c) = read(pb)
                    {
                        if !should_forward_local(&c, &mut synced) { return true; }
                        if changed.send(c).is_err() { return false; }
                    }
                    true
                });
                if !keep_running { break; }
            }
            retire_on_disconnect(&mut held, &mut pending_next);
        })?;
        Ok(Clipboard { set_tx, stopping: stopped, thread: Some(thread) })
    }

    /// Also called when the QUIC session closes while an in-flight stream
    /// still temporarily holds ClipSync alive.
    pub(crate) fn stop(&self) {
        self.stopping.store(true, Ordering::Release);
        let _ = self.set_tx.send(None);
    }

    /// Puts what the other side copied on the local clipboard.
    pub fn set(&self, c: Content) {
        let _ = self.set_tx.send(Some(c));
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        self.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Copied files on the clipboard, one path per line (the `clip-files` command).
pub fn print_copied_files() -> Result<()> {
    let files = with_general_pasteboard(|pb| match read(pb) {
        Some(Content::Files(paths)) => Some(paths),
        _ => None,
    });
    if let Some(paths) = files {
        let out: String = paths.iter().map(|p| format!("{}\n", p.display())).collect();
        std::io::Write::write_all(&mut std::io::stdout(), out.as_bytes())?;
    }
    Ok(())
}

/// Copies an RGBA image to the clipboard (the lobby's QR code "copy").
pub fn copy_image<W>(_window: W, img: &Image) -> Result<()> {
    with_general_pasteboard(|pb| write(pb, &Content::Image(img.clone())))
}

#[cfg(test)]
mod paste_tests {
    use super::*;
    use std::future::pending;

    #[test]
    fn transfer_budget_keeps_ten_minute_floor_and_scales_for_large_offers() {
        assert_eq!(transfer_budget(1 << 20), Duration::from_secs(600));
        assert_eq!(transfer_budget(1 << 30), Duration::from_secs(16_384));
    }

    #[tokio::test]
    async fn pending_read_stops_on_cancel_close_or_deadline() {
        for cancel_case in [0, 1, 2] {
            let (tx, mut rx) = tokio::sync::watch::channel(false);
            let ttl = if cancel_case == 2 { Duration::from_millis(10) } else { Duration::from_secs(60) };
            let waiter = tokio::spawn(async move {
                clipfiles::paste_step(tokio::time::Instant::now() + ttl, &mut rx, pending::<Result<()>>()).await
            });
            tokio::task::yield_now().await;
            if cancel_case == 0 { tx.send_replace(true); }
            let _live = if cancel_case == 1 { drop(tx); None } else { Some(tx) };
            let err = tokio::time::timeout(Duration::from_secs(2), waiter).await.unwrap().unwrap().unwrap_err();
            assert!(err.to_string().contains(if cancel_case == 2 { "timed out" } else { "cancelled" }));
        }
    }

    struct TestRoot(PathBuf);
    impl TestRoot {
        fn new() -> Self { Self(std::env::temp_dir().join(format!("rc-paste-test-{}", getrandom::u64().unwrap()))) }
    }
    impl Drop for TestRoot { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }

    #[test]
    fn newer_offer_and_session_end_drop_pending_ownership() {
        let (stop, signal) = tokio::sync::watch::channel(false);
        let (_, done) = mpsc::sync_channel(1);
        let now = Instant::now();
        let mut slot = Some(Offer { count: 7, until: now + TRANSFER_TTL, phase: Phase::Loading(Pending { done, stop }) });
        assert!(slot.as_ref().unwrap().current(7, now));
        assert!(!slot.as_ref().unwrap().current(8, now));
        assert!(!slot.as_ref().unwrap().current(7, now + TRANSFER_TTL));
        drop(slot.take());
        assert!(*signal.borrow());
        assert!(slot.is_none());
    }

    struct TestPasteboard(Retained<NSPasteboard>);
    impl Drop for TestPasteboard {
        fn drop(&mut self) {
            self.0.clearContents();
        }
    }

    fn with_test_pasteboard<R>(f: impl FnOnce(&NSPasteboard) -> R) -> R {
        let _guard = PASTEBOARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        objc2::rc::autoreleasepool(|_| {
            let pb = TestPasteboard(NSPasteboard::pasteboardWithUniqueName());
            f(&pb.0)
        })
    }

    #[test]
    fn failure_notices_are_not_reentrant_and_have_a_cooldown() {
        let gate = NoticeGate::default();
        let t = Instant::now();
        let active = gate.begin(t).unwrap();
        assert!(gate.begin(t + NOTICE_COOLDOWN).is_none());
        drop(active);
        assert!(gate.begin(t + NOTICE_COOLDOWN - Duration::from_millis(1)).is_none());
        assert!(gate.begin(t + NOTICE_COOLDOWN).is_some());
    }

    #[test]
    fn report_only_current_file_failures() {
        let notices = || TEST_NOTICES.with(|n| n.get());
        let before = notices();
        let stopping = Arc::new(AtomicBool::new(false));
        assert!(validate_offer(&[]).is_err());
        assert_eq!(notices(), before + 1);
        for (i, reason) in ["stage capacity", "network error", "clipboard transfer timed out", "size mismatch",
                            "I/O error", "clipboard worker stopped", "NSPasteboard refused the file URLs"].iter().enumerate() {
            let error = anyhow::anyhow!("{reason}").context("staging test");
            report_file_error(&error, true, &stopping);
            assert_eq!(notices(), before + i + 2);
        }
        let before = notices();
        for reason in ["clipboard transfer cancelled", "clipboard changed before staging",
                       "clipboard changed while staging", "clipboard changed before write", "clipboard session closed"] {
            report_file_error(&anyhow::anyhow!(reason).context("staging test"), true, &stopping);
        }
        report_file_error(&anyhow::anyhow!("network error"), false, &stopping);
        stopping.store(true, Ordering::Release);
        report_file_error(&anyhow::anyhow!("clipboard worker stopped"), true, &stopping);
        assert_eq!(notices(), before);
    }

    #[test]
    fn failed_url_restore_retires_stage_without_consuming_a_newer_copy() -> Result<()> {
        with_test_pasteboard(|pb| {
            let root = TestRoot::new();
            let mut stage = Stage::create(&root.0, 1)?;
            let path = stage.dir.join("files/old");
            fs::write(&path, b"x")?;
            let mut seen = pb.changeCount();
            publish(pb, std::slice::from_ref(&path), &mut seen, &mut None, &mut None)?;
            let dir = stage.dir.clone();
            stage.published = Some(vec![path]);
            let mut ready = Some(Offer { count: seen, until: Instant::now() + OFFER_TTL, phase: Phase::Ready(stage) });
            assert!(replace_board_with_restore(pb, &mut seen, &mut ready,
                |claim| { claim()?; bail!("synthetic replacement failure") }, |_| false).is_err());
            assert!(ready.is_none());
            assert_eq!(seen, pb.changeCount());
            assert!(read(pb).is_none());
            assert!(dir.is_dir()); // Grace remains, but the stage lock no longer pins it.
            sweep(&root.0, Duration::ZERO);
            assert!(!dir.exists());
            Ok(())
        })
    }

    #[test]
    fn bounded_png_and_tiff_round_trip_on_private_board() -> Result<()> {
        with_test_pasteboard(|pb| unsafe {
            use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
            let img = Image { width: 2, height: 1, rgba: vec![255, 0, 0, 255, 0, 255, 0, 255] };
            let png = NSData::with_bytes(&png_encode(&img)?);
            let rep = NSBitmapImageRep::imageRepWithData(&png).context("test image rep")?;
            let tiff = rep.representationUsingType_properties(NSBitmapImageFileType::TIFF,
                &objc2_foundation::NSDictionary::new()).context("test TIFF")?;
            for (data, ty, is_png) in [(&png, NSPasteboardTypePNG, true), (&tiff, NSPasteboardTypeTIFF, false)] {
                pb.clearContents();
                assert!(pb.setData_forType(Some(data), ty));
                assert_eq!(read(pb), Some(Content::Image(img.clone())));
                assert!(image_from_data_bounded(data, is_png, data.len() - 1, MAX_TRANSFER).is_none());
                assert!(image_from_data(&NSData::with_bytes(&[]), is_png).is_none());
            }
            // TIFF input is admitted but its converted PNG exceeds this independent budget.
            assert!(image_from_data_bounded(&tiff, false, tiff.len(), 1).is_none());
            assert_eq!(image_from_data_bounded(&png, true, png.len(), MAX_TRANSFER), Some(img));
            assert!(check_size(MAX_PIXELS, 1).is_ok());
            assert!(check_size(MAX_PIXELS + 1, 1).is_err());
            assert!(check_size(u64::MAX, u64::MAX).is_err());
            Ok(())
        })
    }

    #[test]
    fn failed_overwrite_pins_ready_and_does_not_undo_a_new_local_copy() -> Result<()> {
        with_test_pasteboard(|pb| {
            let root = TestRoot::new();
            let mut stage = Stage::create(&root.0, 2)?;
            let path = stage.dir.join("files/old.txt");
            fs::write(&path, b"ok")?;
            let mut synced = None;
            let mut count = publish(pb, std::slice::from_ref(&path), &mut pb.changeCount(), &mut synced, &mut None)?;
            stage.published = Some(vec![path.clone()]);
            let mut ready = Some(Offer { count, until: Instant::now() + OFFER_TTL, phase: Phase::Ready(stage) });

            let invalid_image = Content::Image(Image { width: 1, height: 1, rgba: Vec::new() });
            assert!(write_owned(pb, &invalid_image, &mut count, &mut ready).is_err());
            assert_eq!(pb.changeCount(), count);
            assert!(ready.as_ref().is_some_and(|o| o.current(count, Instant::now())));
            for after_clear in [false, true] {
                let mut prior = pb.changeCount();
                assert!(replace_board(pb, &mut prior, &mut ready, |claim| {
                    if after_clear { claim()?; }
                    bail!("synthetic replacement failure")
                }).is_err());
                let count = pb.changeCount();
                let mut pending_next = Some(17);
                assert_eq!(prior, count);
                assert!(!take_local_change(count, &mut prior, &mut pending_next, &mut None));
                assert_eq!(pending_next, Some(17));
                assert!(ready.as_ref().is_some_and(|o| o.current(count, Instant::now())));
                assert!(retire_stale_offer(pb, &mut ready, &mut synced, None).is_none());
                sweep(&root.0, Duration::ZERO);
                let Some(Content::Files(urls)) = read(pb) else { bail!("lost published URL") };
                assert_eq!(urls.len(), 1);
                assert_eq!(fs::read(&urls[0])?, b"ok");
            }

            let mut seen = pb.changeCount();
            assert!(replace_board(pb, &mut seen, &mut ready, |claim| {
                claim()?;
                write(pb, &Content::Text("local".into()))?;
                bail!("synthetic lost ownership")
            }).is_err());
            let mut queued = Some(19);
            assert!(take_local_change(pb.changeCount(), &mut seen, &mut queued, &mut None));
            assert!(queued.is_none());
            assert_eq!(read(pb), Some(Content::Text("local".into())));
            assert!(retire_stale_offer(pb, &mut ready, &mut synced, None).is_none());
            assert!(ready.is_none());
            Ok(())
        })
    }

    #[test]
    fn private_and_public_temp_spellings_are_not_reoffered() -> Result<()> {
        with_test_pasteboard(|pb| {
            for prefix in ["/var", "/tmp"] {
                let plain = PathBuf::from(prefix).join("rc-alias-test/paste");
                let private = PathBuf::from(format!("/private{}", plain.display()));
                for (root, other) in [(&plain, &private), (&private, &plain)] {
                    let item = other.join("session/files/report.txt");
                    assert!(is_under_paste_root(&item, root, None));
                    assert!(!is_under_paste_root(&other.with_extension("other"), root, None));
                    write(pb, &Content::Files(vec![item]))?;
                    assert!(read_with_root(pb, root).is_none());
                }
            }
            let tmp = TestRoot::new();
            fs::create_dir(&tmp.0)?;
            let root = tmp.0.join("actual");
            fs::create_dir(&root)?;
            let path = root.join("note");
            fs::write(&path, b"ready")?;
            let alias = tmp.0.join("alias");
            std::os::unix::fs::symlink(&root, &alias)?;
            assert!(is_under_paste_root(&alias.join("note"), &root, fs::canonicalize(&root).ok().as_deref()));
            assert!(is_under_paste_root(&path, &alias, fs::canonicalize(&alias).ok().as_deref()));
            Ok(())
        })
    }

    #[test]
    fn live_foreign_pid_only_protects_legacy_stages() -> Result<()> {
        let root = TestRoot::new();
        fs::create_dir(&root.0)?;
        let parent = unsafe { libc::getppid() };
        assert!(parent > 0);
        let modern = root.0.join(format!("{parent}-1"));
        let legacy = root.0.join(format!("{parent}-2"));
        fs::create_dir(&modern)?;
        fs::create_dir(&legacy)?;
        fs::write(modern.join(".reserved"), 8u64.to_be_bytes())?;
        let active = fs::File::open(&modern)?;
        active.lock()?;
        sweep(&root.0, Duration::ZERO);
        assert!(modern.exists() && legacy.exists());
        drop(active);
        sweep(&root.0, COPY_GRACE);
        assert!(modern.exists());
        sweep(&root.0, Duration::ZERO);
        assert!(!modern.exists() && legacy.exists());
        Ok(())
    }

    fn retire(root: &Path, bytes: u64, age: Duration) -> Result<PathBuf> {
        let mut stage = Stage::create(root, bytes)?;
        let path = stage.dir.clone();
        stage.published = Some(Vec::new());
        drop(stage);
        fs::File::open(&path)?.set_modified(SystemTime::now() - age)?;
        Ok(path)
    }

    #[test]
    fn full_budget_sweeps_expired_then_evicts_only_oldest_unlocked() -> Result<()> {
        let root = TestRoot::new();
        let pinned = Stage::create(&root.0, MAX_BYTES)?;
        pinned.lock.set_modified(SystemTime::now() - COPY_GRACE * 2)?;
        let expired = retire(&root.0, MAX_BYTES, COPY_GRACE * 2)?;
        let older = retire(&root.0, MAX_BYTES, Duration::from_secs(5 * 60))?;
        let newer = retire(&root.0, MAX_BYTES, Duration::from_secs(60))?;
        let one = Stage::create(&root.0, MAX_BYTES)?;
        assert!(!expired.exists() && older.exists() && newer.exists() && pinned.dir.exists());
        let two = Stage::create(&root.0, 1)?;
        assert!(!older.exists() && newer.exists() && pinned.dir.exists() && one.dir.exists() && two.dir.exists());
        Ok(())
    }

    #[test]
    fn full_stage_count_can_reclaim_a_single_retired_slot() -> Result<()> {
        let root = TestRoot::new();
        fs::create_dir(&root.0)?;
        // Zero-byte reservations exercise the count cap independently of bytes.
        for i in 0..MAX_STAGES {
            let path = root.0.join(format!("1-{i}"));
            fs::create_dir(&path)?;
            fs::write(path.join(".reserved"), 0u64.to_be_bytes())?;
        }
        let retired = root.0.join("1-0");
        fs::File::open(&retired)?.set_modified(SystemTime::now() - Duration::from_secs(60))?;
        let last = Stage::create(&root.0, 0)?;
        assert!(!retired.exists() && last.dir.exists());
        assert_eq!(fs::read_dir(&root.0)?.count(), MAX_STAGES);
        Ok(())
    }

    #[test]
    fn same_local_copy_is_forwarded_again_after_each_file_offer_change() -> Result<()> {
        with_test_pasteboard(|pb| {
            let root = TestRoot::new();
            let stage = Stage::create(&root.0, 0)?;
            let paths = [stage.dir.join("files/empty")];
            fs::write(&paths[0], b"")?;
            let entries = [Entry { rel: "empty".into(), dir: false, size: 0, mtime: 0 }];
            let slots = tokio::sync::Semaphore::new(1);
            let mut synced = None;
            let text = Content::Text("hello".into());
            let recopy = |synced: &mut Option<u64>| -> Result<()> {
                write(pb, &text)?;
                let local = read(pb).context("missing test text")?;
                assert_eq!(local, text);
                assert!(should_forward_local(&local, synced));
                assert!(!should_forward_local(&local, synced)); // Still suppress a duplicate.
                Ok(())
            };

            recopy(&mut synced)?;
            let mut expected = pb.changeCount();
            let admitted = admit_offer(pb, expected, &mut None, &entries, (), &slots, |(), _, _| Ok(()))?;
            assert!(matches!(admitted, Admit::Started(c, ()) if c == expected));
            // Staging does not clear the pasteboard prematurely.
            assert_eq!(pb.changeCount(), expected);
            assert_eq!(read(pb), Some(text.clone()));
            publish(pb, &paths, &mut expected, &mut synced, &mut None)?;
            recopy(&mut synced)?;
            let mut held = Some(Offer { count: pb.changeCount(), until: Instant::now(), phase: Phase::Ready(stage) });
            assert!(retire_stale_offer(pb, &mut held, &mut synced, None).is_some());
            assert!(held.is_none());
            recopy(&mut synced)?;
            Ok(())
        })
    }

    #[test]
    fn refused_offers_and_busy_slot_preserve_private_pasteboard() -> Result<()> {
        with_test_pasteboard(|pb| {
            let slots = tokio::sync::Semaphore::new(1);
            let file = |name: &str, size| Entry { rel: name.into(), dir: false, size, mtime: 0 };
            write(pb, &Content::Text("keep me".into()))?;
            let expected = pb.changeCount();
            let mut held = None;
            for entries in [
                vec![], vec![file("a", 1), file("a", 2)], vec![file("a", MAX_BYTES), file("b", 1)],
                vec![Entry { dir: true, ..file("dir", 1) }], vec![file("dir/nested", 1)],
            ] {
                assert!(admit_offer(pb, expected, &mut held, &entries, (), &slots, |(), _, _| -> Result<()> { panic!("unexpected worker") }).is_err());
                assert_eq!(pb.changeCount(), expected);
                assert_eq!(read(pb), Some(Content::Text("keep me".into())));
            }
            let permit = slots.try_acquire()?;
            let valid = [file("b", MAX_BYTES)];
            let busy = admit_offer(pb, expected, &mut held, &valid, 42u32, &slots, |_, _, _| -> Result<()> { panic!("unexpected worker") })?;
            assert!(matches!(busy, Admit::Busy(42)));
            assert_eq!(pb.changeCount(), expected);
            assert_eq!(read(pb), Some(Content::Text("keep me".into())));
            drop(permit);
            assert!(admit_offer(pb, expected, &mut held, &valid, (), &slots, |(), _, _| -> Result<()> { bail!("failed to spawn") }).is_err());
            assert_eq!(pb.changeCount(), expected);
            let started = admit_offer(pb, expected, &mut held, &valid, (), &slots, |(), bytes, _| { assert_eq!(bytes, MAX_BYTES); Ok(()) })?;
            assert!(matches!(started, Admit::Started(c, ()) if c == expected));
            assert_eq!(pb.changeCount(), expected);
            assert_eq!(read(pb), Some(Content::Text("keep me".into())));
            Ok(())
        })
    }

    #[test]
    fn busy_replacement_cancels_loading_but_retains_ready_owner() -> Result<()> {
        with_test_pasteboard(|pb| {
            write(pb, &Content::Text("keep me".into()))?;
            let count = pb.changeCount();
            let until = Instant::now() + TRANSFER_TTL;
            let slots = tokio::sync::Semaphore::new(1);
            let _busy = slots.try_acquire()?;
            let entries = [Entry { rel: "new".into(), dir: false, size: 0, mtime: 0 }];
            let reject = |held: &mut Option<Offer>| {
                let res = admit_offer(pb, count, held, &entries, 7u32, &slots, |_, _, _| -> Result<()> {
                    panic!("busy slot admitted a worker")
                }).unwrap();
                assert!(matches!(res, Admit::Busy(7)));
                assert_eq!(pb.changeCount(), count);
                assert_eq!(read(pb), Some(Content::Text("keep me".into())));
            };
            let (stop, cancelled) = tokio::sync::watch::channel(false);
            let (tx, done) = mpsc::sync_channel(1);
            let mut held = Some(Offer { count, until, phase: Phase::Loading(Pending { done, stop }) });
            reject(&mut held);
            assert!(held.is_none() && *cancelled.borrow());
            assert!(matches!(tx.try_send(Err(anyhow::anyhow!("late completion"))), Err(mpsc::TrySendError::Disconnected(_))));

            let root = TestRoot::new();
            let stage = Stage::create(&root.0, 0)?;
            held = Some(Offer { count, until, phase: Phase::Ready(stage) });
            reject(&mut held);
            assert!(matches!(held, Some(Offer { phase: Phase::Ready(_), .. })));
            Ok(())
        })
    }

    #[test]
    fn private_pasteboard_publishes_multiple_roots_with_nested_contents() -> Result<()> {
        with_test_pasteboard(|pb| {
            let root = TestRoot::new();
            let stage = Stage::create(&root.0, 3)?;
            let paths = [stage.dir.join("files/a.txt"), stage.dir.join("files/folder"), stage.dir.join("files/b.txt")];
            fs::create_dir_all(paths[1].join("sub"))?;
            fs::write(&paths[0], b"A")?;
            fs::write(paths[1].join("sub/c.txt"), b"C")?;
            fs::write(&paths[2], b"B")?;
            let count = publish(pb, &paths, &mut pb.changeCount(), &mut None, &mut None)?;
            assert_eq!(count, pb.changeCount());
            let Some(Content::Files(actual)) = read(pb) else { bail!("expected file URLs") };
            assert_eq!(actual.len(), 3);
            assert_eq!(fs::read(&actual[0])?, b"A");
            assert_eq!(fs::read(actual[1].join("sub/c.txt"))?, b"C");
            assert_eq!(fs::read(&actual[2])?, b"B");
            Ok(())
        })
    }

    #[test]
    fn only_expired_retired_stages_are_swept() -> Result<()> {
        let root = TestRoot::new();
        let mut published = Stage::create(&root.0, 1)?;
        published.published = Some(Vec::new());
        let path = published.dir.clone();
        let other = Stage::create(&root.0, 1)?;
        let partial = other.dir.clone();
        let unrelated = root.0.join("not-a-stage");
        fs::create_dir(&unrelated)?;
        sweep(&root.0, Duration::ZERO);
        assert!(path.is_dir() && partial.is_dir() && unrelated.is_dir());
        drop(other);
        assert!(!partial.exists() && path.exists());
        drop(published);
        sweep(&root.0, COPY_GRACE);
        assert!(path.exists());
        sweep(&root.0, Duration::ZERO);
        assert!(!path.exists() && unrelated.is_dir());
        Ok(())
    }

    #[test]
    fn aggregate_budget_retains_old_files_without_charging_tiny_copies_as_large() -> Result<()> {
        let root = TestRoot::new();
        let holders: Vec<_> = (0..4).map(|_| Stage::create(&root.0, MAX_BYTES)).collect::<Result<_>>()?;
        assert!(Stage::create(&root.0, 1).is_err());
        drop(holders);
        let tiny: Vec<_> = (0..12).map(|_| Stage::create(&root.0, 1)).collect::<Result<_>>()?;
        assert_eq!(tiny.len(), 12);
        Ok(())
    }

    #[test]
    fn private_pasteboard_exposes_only_completed_file_urls() -> Result<()> {
        with_test_pasteboard(|pb| {
            let root = TestRoot::new();
            let stage = Stage::create(&root.0, 1)?;
            let path = stage.dir.join("files/Finder test.txt");
            fs::write(&path, b"complete")?;
            let mut first = pb.clearContents();
            assert!(publish(pb, std::slice::from_ref(&path), &mut (first - 1), &mut None, &mut None).is_err());
            let count = publish(pb, std::slice::from_ref(&path), &mut first, &mut None, &mut None)?;
            assert_eq!(count, pb.changeCount());
            let items = pb.pasteboardItems().context("no items")?;
            let url = items.iter().next().context("no URL item")?.stringForType(&NSString::from_str("public.file-url")).context("no file URL")?;
            let local = NSURL::URLWithString(&url).and_then(|u| u.path()).context("invalid URL")?.to_string();
            assert_eq!(fs::read(local)?, b"complete");
            Ok(())
        })
    }

    #[test]
    fn admit_offer_preserves_pasteboard_until_publish_and_on_failure() -> Result<()> {
        with_test_pasteboard(|pb| {
            let root = TestRoot::new();
            let stage = Stage::create(&root.0, 1)?;
            let path = stage.dir.join("files/ready.txt");
            fs::write(&path, b"ok")?;
            write(pb, &Content::Text("original".into()))?;
            let mut expected = pb.changeCount();
            let slots = tokio::sync::Semaphore::new(1);
            let entries = [Entry { rel: "ready.txt".into(), dir: false, size: 1, mtime: 0 }];
            let (stop, cancelled) = tokio::sync::watch::channel(false);
            let (_, done) = mpsc::sync_channel(1);
            let mut held = None;
            let admitted = admit_offer(pb, expected, &mut held, &entries, (), &slots, |(), _, _| Ok(Pending { done, stop }))?;
            let Admit::Started(count, pending) = admitted else { bail!("expected started") };
            assert_eq!(count, expected);
            // Pasteboard is untouched while staging is in progress.
            assert_eq!(pb.changeCount(), expected);
            assert_eq!(read(pb), Some(Content::Text("original".into())));

            // If staging expires before completion, original pasteboard must remain intact.
            held = Some(Offer { count, until: Instant::now(), phase: Phase::Loading(pending) });
            let notices = TEST_NOTICES.with(|n| n.get());
            assert!(retire_stale_offer(pb, &mut held, &mut None, None).is_none());
            assert_eq!(TEST_NOTICES.with(|n| n.get()), notices + 1);
            assert!(held.is_none() && *cancelled.borrow());
            assert_eq!(pb.changeCount(), expected);
            assert_eq!(read(pb), Some(Content::Text("original".into())));

            // If the user copies something locally while staging, publish refuses to overwrite it.
            write(pb, &Content::Text("local copy".into()))?;
            assert!(publish(pb, std::slice::from_ref(&path), &mut expected, &mut None, &mut None).is_err());
            assert_eq!(read(pb), Some(Content::Text("local copy".into())));
            Ok(())
        })
    }

    #[test]
    fn busy_slot_queues_latest_pending_next_and_starts_when_slot_frees() -> Result<()> {
        with_test_pasteboard(|pb| {
            write(pb, &Content::Text("stay".into()))?;
            let expected = pb.changeCount();
            let slots = tokio::sync::Semaphore::new(1);
            let busy_permit = slots.try_acquire()?;
            let mut held = None;
            let mut pending_next: Option<u32> = None;
            let e1 = [Entry { rel: "first.txt".into(), dir: false, size: 1, mtime: 0 }];
            let e2 = [Entry { rel: "second.txt".into(), dir: false, size: 2, mtime: 0 }];

            let notices = TEST_NOTICES.with(|n| n.get());
            assert!(start_or_queue(pb, expected, &mut held, &mut pending_next, &e1, 1, &slots, |_, _, _| Ok(1))?.is_none());
            assert_eq!(pending_next, Some(1));
            // A newer offer overwrites the queued pending_next while slots remain full.
            assert!(start_or_queue(pb, expected, &mut held, &mut pending_next, &e2, 2, &slots, |_, _, _| Ok(2))?.is_none());
            assert_eq!(pending_next, Some(2));
            assert_eq!(TEST_NOTICES.with(|n| n.get()), notices);
            assert_eq!(read(pb), Some(Content::Text("stay".into())));

            // Once a slot frees up, the next poll starts the latest queued offer.
            drop(busy_permit);
            let queued = pending_next.take().unwrap();
            let started = start_or_queue(pb, expected, &mut held, &mut pending_next, &e2, queued, &slots, |id, bytes, _| {
                assert_eq!(bytes, 2);
                Ok(id)
            })?;
            assert_eq!(started, Some((expected, 2)));
            assert!(pending_next.is_none());
            Ok(())
        })
    }

    #[test]
    fn validate_offer_enforces_apfs_segment_limit_parent_tree_and_case_conflicts() {
        let file = |rel: &str, size| Entry { rel: rel.into(), dir: false, size, mtime: 0 };
        let folder = |rel: &str| Entry { rel: rel.into(), dir: true, size: 0, mtime: 0 };

        assert_eq!(validate_offer(&[folder("Docs"), file("Docs/report.pdf", 10)]).unwrap(), 10);
        // 86 CJK chars = 258 UTF-8 bytes (> 255 APFS NAME_MAX) despite <= 259 UTF-16 units.
        assert!(validate_offer(&[file(&"中".repeat(86), 1)]).is_err());
        assert_eq!(validate_offer(&[file(&"中".repeat(85), 1)]).unwrap(), 1);
        // Missing parent directory.
        assert!(validate_offer(&[file("Docs/a.txt", 1)]).is_err());
        // Parent declared as file rather than directory.
        assert!(validate_offer(&[file("Docs", 1), file("Docs/a.txt", 1)]).is_err());
        // Same path declared as both directory and file.
        assert!(validate_offer(&[folder("item"), file("item", 0)]).is_err());
        // APFS case-insensitive collision.
        assert!(validate_offer(&[file("Note.txt", 1), file("note.txt", 1)]).is_err());
        assert!(validate_offer(&[folder("Docs"), file("Docs/A.txt", 1), file("Docs/a.txt", 1)]).is_err());
    }

    #[test]
    fn disconnect_cancels_loading_but_retains_ready_pasteboard_and_stage() -> Result<()> {
        with_test_pasteboard(|pb| {
            // 1. Disconnecting during Phase::Loading cancels the worker and drops pending_next without touching pasteboard.
            write(pb, &Content::Text("before".into()))?;
            let before = pb.changeCount();
            let (stop, cancelled) = tokio::sync::watch::channel(false);
            let (_, done) = mpsc::sync_channel(1);
            let mut held = Some(Offer { count: before, until: Instant::now() + TRANSFER_TTL, phase: Phase::Loading(Pending { done, stop }) });
            let mut pending_next = Some(99u32);
            retire_on_disconnect(&mut held, &mut pending_next);
            assert!(held.is_none() && pending_next.is_none() && *cancelled.borrow());
            assert_eq!(pb.changeCount(), before);
            assert_eq!(read(pb), Some(Content::Text("before".into())));

            // 2. Disconnecting during Phase::Ready preserves the published pasteboard and staged files for COPY_GRACE.
            let root = TestRoot::new();
            let mut stage = Stage::create(&root.0, 4)?;
            let staged_file = stage.dir.join("files/keep.txt");
            fs::write(&staged_file, b"data")?;
            let count = publish(pb, std::slice::from_ref(&staged_file), &mut pb.changeCount(), &mut None, &mut None)?;
            stage.published = Some(vec![staged_file]);
            let stage_dir = stage.dir.clone();
            let mut held = Some(Offer { count, until: Instant::now() + OFFER_TTL, phase: Phase::Ready(stage) });
            let mut pending_next: Option<u32> = None;
            retire_on_disconnect(&mut held, &mut pending_next);
            assert!(held.is_none());
            assert_eq!(pb.changeCount(), count);
            let Some(Content::Files(actual)) = read(pb) else { bail!("ready file URLs were cleared on disconnect") };
            assert_eq!(actual.len(), 1);
            assert_eq!(fs::read(&actual[0])?, b"data");
            assert!(stage_dir.is_dir());
            Ok(())
        })
    }
}
