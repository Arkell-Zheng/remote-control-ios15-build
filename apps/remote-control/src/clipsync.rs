//! Clipboard over the connection, the same on host and viewer. A local change
//! is announced on the control stream (`ClipOffer`, small) and its data goes
//! on a unidirectional stream of its own, below the control stream's
//! priority, so a large image does not hold up input.
//! Data stream: u8 kind (`proto::STREAM_CLIPBOARD`), u32 seq, u32 seen,
//! u8 format, u32 length, then the data.
//!
//! The newest copy wins (see `ClipOrder`): a transfer is dropped when a newer
//! offer came from the other side, or when the user copied something here
//! after it was offered. Each copy carries the newest seq the sender had
//! heard of from the other side (`seen`), so two copies made at the same
//! moment on both sides are told apart from one made after the other; the
//! host's copy wins such a tie, so both sides end up the same.
//!
//! Copied files go as their list (`clipfiles`); the side that pastes asks for
//! each file on a bidirectional stream, answered from that side's last few
//! copies only.

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use iroh::endpoint::{Connection, RecvStream};
use rc_proto::clipboard::{ClipOrder, decode_stream_header, encode_stream_header};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    sync::{OwnedSemaphorePermit, Semaphore, mpsc},
    task::AbortHandle,
};

use crate::{
    clipboard::{Clipboard, Content, FORMAT_FILES, FORMAT_TEXT, MAX_TRANSFER, Remote},
    clipfiles::{self, Source},
    log,
    proto::{Msg, STREAM_FILE},
};

/// Copies of files here whose files the other side may still read (a paste
/// in progress can outlast a newer copy).
const SERVED: usize = 8;

/// Windows keeps one OLE apartment for the viewer window, across connections.
#[derive(Clone)]
pub struct SessionClipboard {
    service: bool,
    #[cfg(windows)]
    sta: Arc<Clipboard>,
}

impl SessionClipboard {
    pub fn new(service: bool) -> Result<Self> {
        Ok(Self {
            service,
            #[cfg(windows)]
            sta: Arc::new(Clipboard::start(service)?),
        })
    }

    pub fn disconnect(&self) {
        #[cfg(windows)]
        if let Err(e) = self.sta.bind(None) {
            log!("clipboard: disconnect failed: {e:#}");
        }
    }
}

/// Ordered bind/disconnect commands keep a late STA start out of the media path.
#[derive(Clone)]
pub(crate) struct ViewerClipboard(std::sync::mpsc::Sender<Option<(Connection, mpsc::UnboundedSender<Msg>, Arc<PendingClip>)>>);

#[derive(Default)]
pub(crate) struct PendingClip {
    state: Mutex<(Option<Arc<ClipSync>>, Option<u32>)>,
    ready: tokio::sync::watch::Sender<bool>,
}

impl PendingClip {
    pub(crate) fn offer(&self, seq: u32) {
        let mut state = self.state.lock().unwrap();
        if let Some(sync) = &state.0 { sync.on_offer(seq); } else { state.1 = Some(seq); }
    }

    fn complete(&self, sync: Option<Arc<ClipSync>>) {
        let mut state = self.state.lock().unwrap();
        if let (Some(sync), Some(seq)) = (&sync, state.1.take()) { sync.on_offer(seq); }
        state.0 = sync;
        self.ready.send_replace(true);
    }

    pub(crate) async fn binding(&self) -> Option<Weak<ClipSync>> {
        self.ready.subscribe().wait_for(|ready| *ready).await.ok()?;
        self.state.lock().unwrap().0.as_ref().map(Arc::downgrade)
    }
}

impl ViewerClipboard {
    pub(crate) fn start(rt: tokio::runtime::Handle) -> Result<Self> {
        let (tx, rx) = std::sync::mpsc::channel::<Option<(Connection, mpsc::UnboundedSender<Msg>, Arc<PendingClip>)>>();
        std::thread::Builder::new().name("viewer-clipboard".into()).spawn(crate::session_log::worker(move || {
            let _runtime = rt.enter();
            let sta = match SessionClipboard::new(false) {
                Ok(c) => Some(c),
                Err(e) => { log!("clipboard sharing off: {e:#}"); None }
            };
            while let Ok(command) = rx.recv() {
                match command {
                    Some((conn, tx, pending)) => {
                        let binding = sta.as_ref().filter(|_| conn.close_reason().is_none()).and_then(|sta|
                            ClipSync::attach(&conn, tx, false, sta).map_err(|e| log!("clipboard sharing off: {e:#}")).ok());
                        pending.complete(binding);
                    }
                    None => { if let Some(sta) = &sta { sta.disconnect(); } }
                }
            }
            if let Some(sta) = &sta { sta.disconnect(); }
        }))?;
        Ok(Self(tx))
    }

    pub(crate) fn bind(&self, conn: &Connection, tx: mpsc::UnboundedSender<Msg>, pending: Arc<PendingClip>) {
        if self.0.send(Some((conn.clone(), tx, pending.clone()))).is_err() { pending.complete(None); }
    }
    pub(crate) fn disconnect(&self) { let _ = self.0.send(None); }
}

pub struct ClipSync {
    #[cfg(not(windows))]
    clip: Clipboard,
    #[cfg(windows)]
    clip: Arc<Clipboard>,
    #[cfg(windows)]
    binding: mpsc::UnboundedSender<Content>,
    #[cfg(target_os = "linux")]
    decode: Arc<tokio::sync::Semaphore>,
    order: Mutex<ClipOrder>,
    /// Files copied here, by copy seq: where each entry of the list sent is.
    served: Mutex<VecDeque<(u32, Arc<Vec<PathBuf>>)>>,
    /// Files are read as the console user (a host running as the service).
    service: bool,
}

impl ClipSync {
    /// Starts watching the local clipboard and serving pasted files without
    /// claiming `conn.accept_uni()`. Pair with [`crate::uni_demux::accept_uni_loop`]
    /// so audio uni-streams still run even if the clipboard fails to start.
    pub fn start_clip(
        conn: &Connection,
        ctrl: mpsc::UnboundedSender<Msg>,
        host: bool,
        service: bool,
    ) -> Result<Arc<ClipSync>> {
        Self::attach(conn, ctrl, host, &SessionClipboard::new(service)?)
    }

    pub fn attach(
        conn: &Connection,
        ctrl: mpsc::UnboundedSender<Msg>,
        host: bool,
        session: &SessionClipboard,
    ) -> Result<Arc<ClipSync>> {
        let service = session.service;
        #[cfg(target_os = "linux")]
        let (changed_tx, changed_rx) = tokio::sync::watch::channel(Mutex::new(None));
        #[cfg(not(target_os = "linux"))]
        let (changed_tx, changed_rx) = mpsc::unbounded_channel();
        #[cfg(windows)]
        session.sta.bind(Some(changed_tx.clone()))?;
        let sync = Arc::new(ClipSync {
            #[cfg(windows)]
            clip: session.sta.clone(),
            #[cfg(windows)]
            binding: changed_tx,
            #[cfg(not(windows))]
            clip: Clipboard::start(changed_tx, service)?,
            #[cfg(target_os = "linux")]
            decode: Arc::new(tokio::sync::Semaphore::new(1)),
            order: Mutex::new(ClipOrder::new(host)),
            served: Mutex::default(),
            service,
        });
        #[cfg(target_os = "macos")]
        {
            let (conn, clip) = (conn.clone(), Arc::downgrade(&sync));
            tokio::spawn(async move {
                conn.closed().await;
                if let Some(sync) = clip.upgrade() { sync.clip.stop(); }
            });
        }
        tokio::spawn(crate::session_log::task(send_loop(conn.clone(), ctrl, changed_rx, Arc::downgrade(&sync))));
        tokio::spawn(crate::session_log::task(serve_loop(conn.clone(), Arc::downgrade(&sync))));
        Ok(sync)
    }

    fn served_path(&self, seq: u32, index: u32) -> Option<PathBuf> {
        let s = self.served.lock().unwrap();
        s.iter().find(|(q, _)| *q == seq).and_then(|(_, p)| p.get(index as usize).cloned())
    }

    pub fn on_offer(&self, seq: u32) {
        self.order.lock().unwrap().heard(seq);
    }
}

struct AbortOnDrop(Option<AbortHandle>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(h) = self.0.take() {
            h.abort();
        }
    }
}

#[cfg(target_os = "linux")]
type Changes = tokio::sync::watch::Receiver<Mutex<Option<Content>>>;
#[cfg(not(target_os = "linux"))]
type Changes = mpsc::UnboundedReceiver<Content>;

#[cfg(target_os = "linux")]
async fn next_change(changed: &mut Changes) -> Option<Content> {
    changed.changed().await.ok()?;
    changed.borrow_and_update().lock().unwrap().take()
}

async fn send_loop(
    conn: Connection,
    ctrl: mpsc::UnboundedSender<Msg>,
    mut changed: Changes,
    sync: Weak<ClipSync>,
) {
    let mut current = AbortOnDrop(None);
    loop {
        #[cfg(target_os = "linux")]
        let next = next_change(&mut changed);
        #[cfg(not(target_os = "linux"))]
        let next = changed.recv();
        let content = tokio::select! {
            _ = conn.closed() => break,
            c = next => match c {
                Some(c) => c,
                None => break,
            },
        };
        let mut what = content.describe();
        let (seq, seen, service) = {
            let Some(s) = sync.upgrade() else { break };
            let (seq, seen) = s.order.lock().unwrap().local_copy();
            (seq, seen, s.service)
        };
        let t0 = Instant::now();
        let encoded = match content {
            Content::Text(text) => Ok(Ok((FORMAT_TEXT, text.into_bytes(), None))),
            Content::Files(roots) => {
                let listed = tokio::task::spawn_blocking(crate::session_log::worker(move || crate::term_proc::as_user(service, || clipfiles::scan(&roots))?)).await;
                match listed {
                    Ok(Ok((entries, paths))) => {
                        what = clipfiles::describe(&entries);
                        Ok(Ok((FORMAT_FILES, clipfiles::encode_list(&entries), Some(paths))))
                    }
                    Ok(Err(e)) => Ok(Err(e)),
                    Err(e) => Err(e),
                }
            }
            #[cfg(windows)]
            content => tokio::task::spawn_blocking(crate::session_log::worker(move || content.into_encoded().map(|(f, d)| (f, d, None)))).await,
            #[cfg(not(windows))]
            content => tokio::task::spawn_blocking(crate::session_log::worker(move || content.encode().map(|(f, d)| (f, d, None)))).await,
        };
        let encoded = match encoded {
            Ok(Ok(e)) if e.1.len() > MAX_TRANSFER => {
                log!("clipboard: {what} not sent: {} MB is over the {} MB limit", e.1.len() >> 20, MAX_TRANSFER >> 20);
                None
            }
            Ok(Ok(e)) => Some(e),
            Ok(Err(e)) => {
                log!("clipboard: {what} not sent: {e:#}");
                None
            }
            Err(_) => None,
        };
        let (format, data) = {
            let Some(s) = sync.upgrade() else { break };
            let Some((format, data, paths)) = encoded else {
                s.order.lock().unwrap().unsent();
                continue;
            };
            if let Some(paths) = paths {
                let mut served = s.served.lock().unwrap();
                served.push_back((seq, Arc::new(paths)));
                if served.len() > SERVED {
                    served.pop_front();
                }
            }
            (format, data)
        };
        if ctrl.send(Msg::ClipOffer { seq, seen, format, bytes: data.len() as u32 }).is_err() {
            break;
        }
        // A newer copy replaces one still being sent.
        if let Some(h) = current.0.take() {
            h.abort();
        }
        let conn = conn.clone();
        let encode_ms = t0.elapsed().as_millis();
        current.0 = Some(
            tokio::spawn(crate::session_log::task(async move {
                let t1 = Instant::now();
                match send_one(&conn, seq, seen, format, &data).await {
                    Ok(()) => log!(
                        "clipboard: sent {what} as {} KB (encode {encode_ms} ms, send {} ms)",
                        data.len().div_ceil(1024),
                        t1.elapsed().as_millis()
                    ),
                    Err(e) => log!("clipboard: sending {what} failed: {e:#}"),
                }
            }))
            .abort_handle(),
        );
    }
}

async fn send_one(conn: &Connection, seq: u32, seen: u32, format: u8, data: &[u8]) -> Result<()> {
    let mut s = conn.open_uni().await?;
    s.set_priority(-1)?;
    let head = encode_stream_header(seq, seen, format, data.len() as u32);
    s.write_all(&head).await?;
    s.write_all(data).await?;
    s.finish()?;
    s.stopped().await?;
    Ok(())
}

/// Handles an incoming `STREAM_CLIPBOARD` unidirectional stream.
pub(crate) async fn handle_incoming_stream(
    mut recv: RecvStream,
    clip: Option<Weak<ClipSync>>,
    conn: Connection,
) {
    let Some(sync) = clip.as_ref().and_then(Weak::upgrade) else {
        let _ = recv.stop(0u32.into());
        return;
    };
    if let Err(e) = receive_clipboard(recv, &sync, &conn).await {
        log!("clipboard: receive failed: {e:#}");
    }
}

async fn next_serve_slot<T>(
    sem: Arc<Semaphore>,
    closed: impl Future<Output = T>,
) -> Option<OwnedSemaphorePermit> {
    tokio::select! {
        biased;
        _ = closed => None,
        permit = sem.acquire_owned() => permit.ok(),
    }
}

async fn is_file_request(recv: &mut (impl AsyncRead + Unpin), wait: Duration) -> bool {
    let mut kind = [0u8; 1];
    matches!(tokio::time::timeout(wait, recv.read_exact(&mut kind)).await, Ok(Ok(_)))
        && kind[0] == STREAM_FILE
}

/// The other side pasting files copied here asks for them one by one.
async fn serve_loop(conn: Connection, sync: Weak<ClipSync>) {
    let sem = Arc::new(Semaphore::new(clipfiles::MAX_CONCURRENT_SERVES));
    while let Some(permit) = next_serve_slot(sem.clone(), conn.closed()).await {
        let (mut send, mut recv) = tokio::select! {
            _ = conn.closed() => break,
            r = conn.accept_bi() => match r {
                Ok(s) => s,
                Err(_) => break,
            },
        };
        let sync = sync.clone();
        tokio::spawn(crate::session_log::task(async move {
            // Hold the slot through the entire serve, not just the header.
            let _permit = permit;
            if !is_file_request(&mut recv, clipfiles::SERVE_HEAD_TIMEOUT).await {
                let _ = recv.stop(0u32.into());
                let _ = send.reset(0u32.into());
                return;
            }
            let Some(sync) = sync.upgrade() else {
                let _ = recv.stop(0u32.into());
                let _ = send.reset(0u32.into());
                return;
            };
            let t0 = Instant::now();
            let lookup = |seq, index| sync.served_path(seq, index);
            match clipfiles::serve(send, recv, lookup, sync.service).await {
                Ok(n) => log!("clipboard: sent a pasted file ({} KB in {} ms)", n.div_ceil(1024), t0.elapsed().as_millis()),
                Err(e) => log!("clipboard: sending a pasted file failed: {e:#}"),
            }
        }));
    }
}

fn initial_transfer_capacity(len: usize) -> usize {
    // Grow with arriving data rather than reserving the entire advertised length.
    len.min(64 * 1024)
}

async fn receive_clipboard(mut r: RecvStream, sync: &ClipSync, conn: &Connection) -> Result<()> {
    let mut head = [0u8; 13];
    r.read_exact(&mut head).await?;
    let (seq, seen, format, len) = decode_stream_header(&head);
    if len > MAX_TRANSFER {
        let _ = r.stop(0u32.into());
        bail!("{len} bytes is over the limit");
    }
    sync.order.lock().unwrap().heard(seq);
    #[cfg(target_os = "linux")]
    if format == FORMAT_FILES {
        let _ = r.stop(0u32.into());
        bail!("file selections are not supported by the Linux viewer clipboard");
    }
    let superseded = || !sync.order.lock().unwrap().wanted(seq);
    let t0 = Instant::now();
    let mut data = Vec::with_capacity(initial_transfer_capacity(len));
    while data.len() < len {
        if superseded() {
            let _ = r.stop(0u32.into());
            log!("clipboard: dropped transfer {seq}, a newer copy exists");
            return Ok(());
        }
        match r.read_chunk(len - data.len()).await? {
            Some(c) => data.extend_from_slice(&c),
            None => bail!("transfer {seq} ended after {} of {len} bytes", data.len()),
        }
    }
    let recv_ms = t0.elapsed().as_millis();
    #[cfg(target_os = "linux")]
    let _decode_slot;
    let content = if format == FORMAT_FILES {
        let entries = Arc::new(clipfiles::decode_list(&data)?);
        #[cfg(target_os = "macos")]
        crate::clipboard::validate_offer(&entries)?; // before changing order or describing/logging the offer
        let src = Arc::new(Source { conn: conn.clone(), rt: tokio::runtime::Handle::current(), seq });
        Content::Remote(Remote { src, entries })
    } else if format == FORMAT_TEXT {
        #[cfg(windows)]
        { Content::decode_owned(format, data)? }
        #[cfg(not(windows))]
        {
            if data.len() > crate::clipboard::MAX_TEXT {
                anyhow::bail!("text of {} bytes is too long", data.len());
            }
            let text = String::from_utf8(data)
                .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
            Content::Text(text)
        }
    } else {
        #[cfg(windows)]
        { tokio::task::spawn_blocking(crate::session_log::worker(move || Content::decode_owned(format, data))).await?? }
        #[cfg(target_os = "linux")]
        {
            let permit = sync.decode.clone().acquire_owned().await?;
            if superseded() { return Ok(()); }
            let (result, slot) = tokio::task::spawn_blocking(crate::session_log::worker(move || {
                (Content::decode(format, &data), permit)
            })).await?;
            _decode_slot = slot;
            result?
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        { tokio::task::spawn_blocking(crate::session_log::worker(move || Content::decode(format, &data))).await?? }
    };
    // Keep the Linux latest-value slot and accepted sequence in the same order.
    let mut order = sync.order.lock().unwrap();
    if !order.apply(seq, seen) {
        log!("clipboard: dropped {}, a newer copy exists", content.describe());
        return Ok(());
    }
    #[cfg(not(target_os = "linux"))]
    drop(order);
    log!("clipboard: received {} ({} KB in {recv_ms} ms)", content.describe(), len.div_ceil(1024));
    #[cfg(windows)]
    sync.clip.set(&sync.binding, content)?;
    #[cfg(not(windows))]
    sync.clip.set(content);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Arc, ClipOrder as Order, Duration, MAX_TRANSFER, STREAM_FILE, Semaphore, clipfiles,
                initial_transfer_capacity, is_file_request, next_serve_slot};

    #[test]
    fn initial_allocation_is_bounded() {
        let limit = 64 * 1024;
        for (len, expected) in [
            (0, 0), (limit - 1, limit - 1), (limit, limit),
            (limit + 1, limit), (MAX_TRANSFER, limit), (usize::MAX, limit),
        ] {
            assert_eq!(initial_transfer_capacity(len), expected);
        }
    }

    #[tokio::test]
    async fn serve_slots_wait_for_release_or_connection_close() {
        use std::future::{pending, ready};

        let sem = Arc::new(Semaphore::new(clipfiles::MAX_CONCURRENT_SERVES));
        assert_eq!(sem.available_permits(), 4);
        let mut held = Vec::new();
        for _ in 0..4 {
            held.push(next_serve_slot(sem.clone(), pending::<()>()).await.unwrap());
        }
        let waiting = next_serve_slot(sem.clone(), pending::<()>());
        tokio::pin!(waiting);
        tokio::select! {
            biased;
            _ = &mut waiting => panic!("a fifth serve was admitted"),
            _ = ready(()) => {}
        }
        assert!(next_serve_slot(sem.clone(), ready(())).await.is_none());
        drop(held.pop());
        let fifth = waiting.await.unwrap();
        assert_eq!(sem.available_permits(), 0);
        drop((held, fifth));
        assert_eq!(sem.available_permits(), 4);
        assert!(next_serve_slot(sem, ready(())).await.is_none());
    }

    #[tokio::test]
    async fn file_header_requires_the_right_byte_before_timeout() {
        let wait = clipfiles::SERVE_HEAD_TIMEOUT;
        assert_eq!(wait, Duration::from_secs(5));
        assert!(is_file_request(&mut &[STREAM_FILE][..], wait).await);
        assert!(!is_file_request(&mut &[!STREAM_FILE][..], wait).await);
        assert!(!is_file_request(&mut &[][..], wait).await);
        let (_peer, mut idle) = tokio::io::duplex(1);
        assert!(!is_file_request(&mut idle, Duration::from_millis(1)).await);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_pending_encode_keeps_only_the_latest_copy() {
        use super::{Content, Mutex, next_change};
        let (tx, mut rx) = tokio::sync::watch::channel(Mutex::new(None));
        for n in 0..3 {
            tx.send(Mutex::new(Some(Content::Image(crate::clipboard::Image {
                width: 1, height: 1, rgba: vec![n; 4],
            })))).unwrap();
        }
        let Some(Content::Image(image)) = next_change(&mut rx).await else { panic!("missing image") };
        assert_eq!(image.rgba, vec![2; 4]);
        drop(tx);
        assert!(next_change(&mut rx).await.is_none());
    }

    #[test]
    fn a_copy_made_after_the_other_arrived_wins() {
        let (mut h, mut v) = (Order::new(true), Order::new(false));
        let (s, seen) = v.local_copy();
        assert!(h.apply(s, seen));
        // The host copies after that: the viewer takes it.
        let (s, seen) = h.local_copy();
        assert_eq!(seen, 1);
        v.heard(s);
        assert!(v.apply(s, seen));
        // And the viewer may copy again on top.
        let (s, seen) = v.local_copy();
        assert!(h.apply(s, seen));
    }

    #[test]
    fn a_local_copy_while_a_transfer_is_on_its_way_wins() {
        let (mut h, mut v) = (Order::new(true), Order::new(false));
        let (s, seen) = h.local_copy();
        v.heard(s);
        // The user copies on the viewer before the host's image has arrived.
        let (vs, vseen) = v.local_copy();
        assert_eq!(vseen, 1);
        assert!(!v.wanted(s));
        assert!(!v.apply(s, seen));
        // The host takes the viewer's copy: it was made knowing the host's.
        assert!(h.apply(vs, vseen));
    }

    #[test]
    fn copies_at_the_same_moment_end_the_same_on_both_sides() {
        let (mut h, mut v) = (Order::new(true), Order::new(false));
        let (hs, hseen) = h.local_copy();
        let (vs, vseen) = v.local_copy();
        // Neither knew of the other: the host keeps its own, the viewer takes it.
        assert!(!h.apply(vs, vseen));
        assert!(v.apply(hs, hseen));
    }

    #[test]
    fn a_copy_that_was_not_sent_does_not_block_the_other_side() {
        let (mut h, mut v) = (Order::new(true), Order::new(false));
        // The host's copy was too large to send: the viewer never hears of it.
        h.local_copy();
        h.unsent();
        let (s, seen) = v.local_copy();
        assert!(h.apply(s, seen));
    }

    #[test]
    fn only_the_newest_remote_copy_is_applied() {
        let mut v = Order::new(false);
        v.heard(1);
        v.heard(2);
        assert!(!v.wanted(1));
        assert!(!v.apply(1, 0));
        assert!(v.apply(2, 0));
        assert!(!v.apply(2, 0));
    }
}
