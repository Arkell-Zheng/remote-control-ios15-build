//! One X11 connection owns CLIPBOARD and reads new external selections.
//! The same event pump serves pastes while a conversion is outstanding.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, bail, ensure};
use tokio::sync::mpsc::{Receiver, Sender};
use x11rb::{
    NONE,
    connection::{Connection, RequestConnection},
    protocol::{
        Event,
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::{
            Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux,
            EventMask, PropMode, Property, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent,
            SelectionRequestEvent, Timestamp, Window, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

use crate::host::ClipboardWrite;

pub(super) const LIMIT: usize = 1024 * 1024;
const READ_LIMIT: Duration = Duration::from_millis(400);
const STEP: Duration = Duration::from_millis(50);
const PAIRS: u32 = 32;

x11rb::atom_manager! {
    Atoms: AtomCookies {
        CLIPBOARD, TARGETS, TIMESTAMP, MULTIPLE, ATOM_PAIR, INCR, UTF8_STRING, TEXT,
        lower: b"text/plain;charset=utf-8", upper: b"text/plain;charset=UTF-8",
        plain: b"text/plain",
    }
}

impl Atoms {
    fn text(&self) -> [Atom; 6] {
        [self.UTF8_STRING, self.lower, self.upper, self.plain, self.TEXT, AtomEnum::STRING.into()]
    }
}

struct Selection {
    time: Timestamp,
    utf8: Arc<[u8]>,
    latin1: Option<Arc<[u8]>>,
}

struct Sending {
    window: Window,
    property: Atom,
    encoding: Atom,
    bytes: Arc<[u8]>,
    offset: usize,
    sequence: u64,
    expires: Instant,
}

struct Change {
    owner: Window,
    time: Timestamp,
    retry_at: Instant,
    remaining: Duration,
    attempts: u8,
    echo: Option<(Instant, Arc<[u8]>)>,
}

pub(super) struct Clipboard {
    incoming: Receiver<ClipboardWrite>,
    local_changes: Sender<String>,
    ready: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    conn: RustConnection,
    root: Window,
    atoms: Atoms,
    window: Window,
    generation: u64,
    owned: Option<Selection>,
    echo: Option<(Instant, Arc<[u8]>)>,
    sending: Vec<Sending>,
    chunk: usize,
    changed: Option<Change>,
}

fn valid_text(text: &str) -> bool {
    (1..=LIMIT).contains(&text.len()) && !text.contains('\0')
}

fn create_window(conn: &RustConnection, root: Window) -> Result<Window> {
    let window = conn.generate_id()?;
    conn.create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE))?.check()?;
    Ok(window)
}

impl Clipboard {
    pub fn new(incoming: Receiver<ClipboardWrite>, local_changes: Sender<String>, ready: Arc<AtomicBool>) -> Result<Self> {
        let (conn, screen) = RustConnection::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let window = create_window(&conn, root)?;
        let atoms = Atoms::new(&conn)?.reply()?;
        // ChangeProperty has a 24-byte header, plus a possible BIG-REQUESTS word.
        // Round down for padding and cap bursts even on large-request servers.
        let chunk = (conn.maximum_request_bytes().saturating_sub(28) & !3).min(128 * 1024);
        ensure!(chunk > 0, "X11 request limit too small");
        conn.xfixes_query_version(1, 0)?.reply()?;
        conn.xfixes_select_selection_input(window, atoms.CLIPBOARD,
            SelectionEventMask::SET_SELECTION_OWNER | SelectionEventMask::SELECTION_WINDOW_DESTROY
                | SelectionEventMask::SELECTION_CLIENT_CLOSE)?.check()?;
        Ok(Self {
            incoming, local_changes, ready, stopped: Arc::new(AtomicBool::new(false)),
            conn, root, atoms, window, generation: 0, owned: None, echo: None,
            sending: Vec::new(), chunk, changed: None,
        })
    }

    fn revoked(&self) -> bool {
        self.stopped.load(Ordering::Acquire) || self.incoming.is_closed()
    }

    fn server_time(&mut self) -> Result<Timestamp> {
        let stamp = self.conn.change_property8(PropMode::REPLACE, self.window, self.atoms.TIMESTAMP,
            AtomEnum::INTEGER, &[])?;
        let sequence = stamp.sequence_number();
        stamp.check()?; // Server barrier: the PropertyNotify is already queued.
        while let Some((event, seq)) = self.conn.poll_for_event_with_sequence()? {
            if let Event::PropertyNotify(e) = event
                && seq == sequence && e.window == self.window && e.atom == self.atoms.TIMESTAMP
                && e.state == Property::NEW_VALUE && e.response_type & 0x80 == 0
            {
                return Ok(e.time);
            }
            self.dispatch(event, seq);
        }
        bail!("missing X11 timestamp notification")
    }

    pub fn apply_incoming(&mut self) -> Result<()> {
        let Ok(copy) = self.incoming.try_recv() else { return Ok(()) };
        if copy.applied.is_closed() || self.revoked() { return Ok(()); }
        if !valid_text(&copy.text) {
            crate::log!("X11 clipboard rejected invalid input");
            return Ok(());
        }
        let time = self.server_time()?;
        if copy.applied.is_closed() || self.revoked() { return Ok(()); }
        let set = self.conn.set_selection_owner(self.window, self.atoms.CLIPBOARD, time)?;
        let generation = set.sequence_number();
        set.check()?;
        if self.conn.get_selection_owner(self.atoms.CLIPBOARD)?.reply()?.owner != self.window {
            crate::log!("X11 clipboard ownership lost before confirmation");
            return Ok(());
        }
        if self.revoked() || copy.applied.is_closed() {
            self.owned = None;
            self.echo = None;
            self.conn.set_selection_owner(NONE, self.atoms.CLIPBOARD, time)?.check()?;
            return Ok(());
        }
        self.generation = generation;
        self.changed = None;
        let text = copy.confirm(&mut self.local_changes);
        let latin1 = text.chars().map(|ch| u8::try_from(ch).ok()).collect::<Option<Vec<_>>>().map(Arc::from);
        let utf8: Arc<[u8]> = text.into_bytes().into();
        // Only the immediate clipboard-manager takeover can echo this write.
        self.echo = Some((Instant::now() + Duration::from_secs(1), utf8.clone()));
        self.owned = Some(Selection { time, utf8, latin1 });
        Ok(())
    }

    fn dispatch(&mut self, event: Event, seq: u64) {
        if self.revoked() { return; }
        self.expire_sends();
        match event {
            Event::SelectionRequest(e) => self.answer(e, seq),
            Event::SelectionClear(e) if e.owner == self.window && e.selection == self.atoms.CLIPBOARD
                && seq >= self.generation && e.response_type & 0x80 == 0 => {
                self.owned = None; // Already-started INCRs keep their snapshots.
            }
            Event::XfixesSelectionNotify(e) if e.window == self.window && e.selection == self.atoms.CLIPBOARD
                && seq >= self.generation && e.owner != self.window && e.response_type & 0x80 == 0 => {
                self.owned = None;
                // Even a reassertion by the same XID starts a new read generation.
                self.changed = Some(Change {
                    owner: e.owner, time: e.timestamp, retry_at: Instant::now(),
                    remaining: READ_LIMIT, attempts: 0, echo: self.echo.take(),
                });
            }
            Event::PropertyNotify(e) if e.state == Property::DELETE && e.response_type & 0x80 == 0 => {
                self.next_chunk(e.window, e.atom, seq);
            }
            Event::DestroyNotify(e) if e.response_type & 0x80 == 0 => {
                self.sending.retain(|s| s.window != e.window);
            }
            Event::Error(e) => crate::log!("X11 clipboard protocol error: {e:?}"),
            _ => {}
        }
    }

    fn answer(&mut self, e: SelectionRequestEvent, seq: u64) {
        let property = if e.property == NONE { e.target } else { e.property };
        let before = self.sending.len();
        let valid = e.owner == self.window && e.selection == self.atoms.CLIPBOARD
            && e.requestor != self.window && seq >= self.generation && e.response_type & 0x80 == 0
            && self.owned.as_ref().is_some_and(|s| {
                e.time == x11rb::CURRENT_TIME || e.time.wrapping_sub(s.time) as i32 >= 0
            });
        let ok = valid && if e.target == self.atoms.MULTIPLE {
            self.multiple(e.requestor, e.property).unwrap_or_else(|err| {
                crate::log!("X11 MULTIPLE failed: {err:#}");
                false
            })
        } else {
            self.provide(e.requestor, e.target, property)
        };
        let notify = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: e.time, requestor: e.requestor,
            selection: e.selection, target: e.target, property: if ok { property } else { NONE },
        };
        let sent = self.conn.send_event(false, e.requestor, EventMask::NO_EVENT, notify)
            .map_err(x11rb::errors::ReplyError::from).and_then(|cookie| cookie.check());
        if !ok || sent.is_err() {
            if let Err(err) = sent { crate::log!("X11 SelectionNotify failed: {err}"); }
            if self.sending.len() > before {
                self.sending.truncate(before);
                self.unwatch(e.requestor);
            }
        }
    }

    fn busy(&self, window: Window, property: Atom) -> bool {
        self.sending.iter().any(|s| s.window == window && s.property == property)
    }

    fn multiple(&mut self, window: Window, property: Atom) -> Result<bool> {
        if property == NONE || self.busy(window, property) { return Ok(false); }
        let value = self.conn.get_property(false, window, property, self.atoms.ATOM_PAIR, 0, PAIRS * 2)?.reply()?;
        ensure!(value.type_ == self.atoms.ATOM_PAIR && value.format == 32
            && value.bytes_after == 0 && value.value_len % 2 == 0, "invalid ATOM_PAIR list");
        let mut pairs: Vec<_> = value.value32().unwrap().collect();
        for index in (0..pairs.len()).step_by(2) {
            let dest = pairs[index + 1];
            if dest == property || pairs[..index].chunks_exact(2).any(|item| item[1] == dest)
                || !self.provide(window, pairs[index], dest)
            {
                pairs[index + 1] = NONE;
            }
        }
        self.conn.change_property32(PropMode::REPLACE, window, property, self.atoms.ATOM_PAIR, &pairs)?.check()?;
        Ok(true)
    }

    fn provide(&mut self, window: Window, target: Atom, property: Atom) -> bool {
        if self.revoked() || property == NONE || self.busy(window, property) { return false; }
        self.write_target(window, target, property).unwrap_or_else(|err| {
            crate::log!("X11 conversion failed for target={target} property={property}: {err:#}");
            false
        })
    }

    fn write_target(&mut self, window: Window, target: Atom, property: Atom) -> Result<bool> {
        let selection = self.owned.as_ref().unwrap();
        let a = self.atoms;
        if target == a.TARGETS {
            let mut targets = vec![a.TARGETS, a.TIMESTAMP, a.MULTIPLE];
            targets.extend(a.text());
            if selection.latin1.is_none() { targets.pop(); }
            self.conn.change_property32(PropMode::REPLACE, window, property, AtomEnum::ATOM, &targets)?.check()?;
        } else if target == a.TIMESTAMP {
            self.conn.change_property32(PropMode::REPLACE, window, property, AtomEnum::INTEGER, &[selection.time])?.check()?;
        } else if a.text().contains(&target) {
            let encoding = if target == a.TEXT { a.UTF8_STRING } else { target };
            let bytes = if target == u32::from(AtomEnum::STRING) {
                let Some(bytes) = &selection.latin1 else { return Ok(false) };
                bytes.clone()
            } else {
                selection.utf8.clone()
            };
            if bytes.len() <= self.chunk {
                self.conn.change_property8(PropMode::REPLACE, window, property, encoding, &bytes)?.check()?;
            } else {
                if self.sending.len() >= 8
                    || self.sending.iter().map(|s| s.bytes.len()).sum::<usize>() + bytes.len() > 4 * LIMIT
                {
                    return Ok(false);
                }
                self.watch(window, EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY)?;
                let header = self.conn.change_property32(PropMode::REPLACE, window, property, a.INCR, &[bytes.len() as u32])?;
                let sequence = header.sequence_number();
                if let Err(err) = header.check() {
                    self.unwatch(window);
                    return Err(err.into());
                }
                self.sending.push(Sending {
                    window, property, encoding, bytes, offset: 0, sequence,
                    expires: Instant::now() + Duration::from_secs(5),
                });
            }
        } else {
            return Ok(false); // Including nested MULTIPLE.
        }
        Ok(true)
    }

    fn watch(&self, window: Window, mask: EventMask) -> Result<()> {
        self.conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().event_mask(mask))?.check()?;
        Ok(())
    }

    fn unwatch(&self, window: Window) {
        if !self.sending.iter().any(|s| s.window == window)
            && let Err(err) = self.watch(window, EventMask::NO_EVENT)
        {
            crate::log!("X11 INCR unwatch failed: {err:#}");
        }
    }

    fn expire_sends(&mut self) {
        let now = Instant::now();
        while let Some(i) = self.sending.iter().position(|s| s.expires <= now) {
            let expired = self.sending.swap_remove(i);
            self.unwatch(expired.window);
            crate::log!("X11 INCR send timed out");
        }
    }

    fn next_chunk(&mut self, window: Window, property: Atom, seq: u64) {
        let Some(i) = self.sending.iter().position(|s| {
            s.window == window && s.property == property && seq >= s.sequence
        }) else { return };
        let mut send = self.sending.swap_remove(i);
        let end = (send.offset + self.chunk).min(send.bytes.len());
        let result = self.conn.change_property8(PropMode::REPLACE, window, property, send.encoding,
            &send.bytes[send.offset..end]).map_err(x11rb::errors::ReplyError::from).and_then(|cookie| {
                send.sequence = cookie.sequence_number();
                cookie.check()
            });
        match result {
            Ok(()) if end != send.offset => {
                send.offset = end;
                self.sending.push(send);
                return;
            }
            Ok(()) => {} // Acknowledgement of the last block triggered the empty terminator.
            Err(err) => crate::log!("X11 INCR send failed: {err}"),
        }
        self.unwatch(window);
    }

    fn pump(&mut self) -> Result<bool> {
        self.expire_sends();
        // Yield to incoming writes even if another client floods us with requests.
        for _ in 0..64 {
            let Some((event, seq)) = self.conn.poll_for_event_with_sequence()? else { return Ok(true) };
            self.dispatch(event, seq);
        }
        Ok(false)
    }

    fn interrupted(&self) -> bool {
        self.revoked() || !self.incoming.is_empty() || self.changed.is_some() || !self.ready.load(Ordering::Acquire)
    }

    pub fn poll_local(&mut self) -> Result<()> {
        if !self.pump()? || !self.ready.load(Ordering::Acquire) || self.local_changes.capacity() == 0
            || !self.incoming.is_empty() || self.revoked()
        {
            return Ok(());
        }
        let Some(mut change) = self.changed.take() else { return Ok(()) };
        if change.owner == NONE { return Ok(()); }
        let start = Instant::now();
        if start < change.retry_at {
            self.changed = Some(change);
            return Ok(());
        }
        if self.conn.get_selection_owner(self.atoms.CLIPBOARD)?.reply()?.owner != change.owner {
            return Ok(());
        }
        let text = self.read_text(change.time, start + change.remaining);
        if self.changed.is_some() || self.revoked() { return Ok(()); }
        if let Some(text) = text {
            // Fence a recopy even when the same application still owns CLIPBOARD.
            if self.conn.get_selection_owner(self.atoms.CLIPBOARD)?.reply()?.owner != change.owner {
                return Ok(());
            }
            let drained = self.pump()?;
            if self.changed.is_some() || self.revoked() { return Ok(()); }
            if drained && !self.interrupted() {
                if change.echo.is_some_and(|(until, bytes)| Instant::now() <= until && bytes.as_ref() == text.as_bytes()) {
                    return Ok(());
                }
                // No other producer can consume the available slot during conversion.
                self.local_changes.try_send(text).map_err(|_| anyhow::anyhow!("clipboard output closed"))?;
                return Ok(());
            }
        }
        if !self.interrupted() {
            change.remaining = change.remaining.saturating_sub(start.elapsed());
            change.attempts += 1;
            if change.attempts >= 2 || change.remaining.is_zero() { return Ok(()); }
            change.retry_at = Instant::now() + Duration::from_millis(25);
        }
        self.changed = Some(change);
        Ok(())
    }

    fn read_text(&mut self, time: Timestamp, deadline: Instant) -> Option<String> {
        let a = self.atoms;
        let candidates = a.text();
        let advertised = match self.convert(a.TARGETS, time, deadline) {
            Ok((_, bytes)) => bytes.chunks_exact(4).map(|word| u32::from_ne_bytes(word.try_into().unwrap()))
                .collect::<Vec<_>>(),
            Err(err) => {
                if self.interrupted() { return None; }
                crate::log!("X11 TARGETS unavailable: {err:#}");
                Vec::new()
            }
        };
        // A well-formed image-only offer is not a reason to probe text formats.
        let probe = advertised.is_empty() || advertised.contains(&NONE);
        for target in candidates {
            if self.interrupted() || Instant::now() >= deadline { break; }
            if !probe && !advertised.contains(&target) { continue; }
            match self.convert(target, time, deadline) {
                Ok((encoding, bytes)) => {
                    let text = if encoding == u32::from(AtomEnum::STRING) {
                        bytes.into_iter().map(char::from).collect()
                    } else {
                        let Ok(text) = String::from_utf8(bytes) else { continue };
                        text
                    };
                    if valid_text(&text) { return Some(text); }
                }
                Err(err) => {
                    if self.interrupted() { break; }
                    crate::log!("X11 clipboard target={target} failed: {err:#}");
                }
            }
        }
        None
    }

    fn convert(&mut self, target: Atom, time: Timestamp, deadline: Instant) -> Result<(Atom, Vec<u8>)> {
        // Isolate even late INCR blocks from a failed *candidate* of this generation.
        let window = create_window(&self.conn, self.root)?;
        let result = self.receive(window, target, time, deadline);
        self.conn.destroy_window(window)?.check()?;
        result
    }

    fn receive(&mut self, window: Window, target: Atom, time: Timestamp, deadline: Instant) -> Result<(Atom, Vec<u8>)> {
        let a = self.atoms;
        self.conn.convert_selection(window, a.CLIPBOARD, target, a.CLIPBOARD, time)?.check()?;
        let limit = if target == a.TARGETS { 4096 } else { LIMIT };
        let mut step = Instant::now() + STEP;
        let mut bytes = Vec::new();
        let mut incremental = false;
        let mut encoding = NONE;
        loop {
            ensure!(!self.interrupted(), "conversion canceled");
            ensure!(Instant::now() < step.min(deadline), "selection owner timed out");
            let Some((event, seq)) = self.conn.poll_for_event_with_sequence()? else {
                self.expire_sends();
                std::thread::sleep(Duration::from_millis(1));
                continue;
            };
            match event {
                Event::SelectionNotify(e) if !incremental && e.requestor == window
                    && e.selection == a.CLIPBOARD && e.target == target => {
                    ensure!(e.property == a.CLIPBOARD, "refused or unexpected selection property");
                }
                Event::PropertyNotify(e) if incremental && e.window == window && e.atom == a.CLIPBOARD
                    && e.state == Property::NEW_VALUE && e.response_type & 0x80 == 0 => {}
                _ => {
                    self.dispatch(event, seq);
                    continue;
                }
            }
            let value = self.conn.get_property(true, window, a.CLIPBOARD, AtomEnum::ANY, 0, (limit / 4) as u32)?.reply()?;
            ensure!(value.bytes_after == 0 && bytes.len() + value.value.len() <= limit, "oversized selection");
            step = Instant::now() + STEP;
            if !incremental && value.type_ == a.INCR {
                let hint = value.value32().and_then(|mut words| words.next());
                ensure!(value.value_len == 1 && hint.is_some_and(|n| n as usize <= limit), "invalid INCR header");
                incremental = true;
                continue;
            }
            let ty = value.type_;
            let valid = if target == a.TARGETS {
                value.format == 32 && ty == u32::from(AtomEnum::ATOM)
            } else if target == a.TEXT {
                value.format == 8 && ty != a.TEXT && a.text().contains(&ty)
            } else if target == u32::from(AtomEnum::STRING) {
                value.format == 8 && ty == target
            } else {
                value.format == 8 && (ty == target || ty == a.UTF8_STRING)
            };
            ensure!(valid && (encoding == NONE || encoding == ty), "invalid selection type or format");
            encoding = ty;
            if value.value.is_empty() { return Ok((encoding, bytes)); }
            bytes.extend(value.value);
            if !incremental { return Ok((encoding, bytes)); }
        }
    }

    pub fn spawn(
        incoming: Receiver<ClipboardWrite>,
        local_changes: Sender<String>,
        ready: Arc<AtomicBool>,
        stopped: Arc<AtomicBool>,
    ) -> Result<()> {
        std::thread::Builder::new()
            .name("x11-clipboard".into())
            .spawn(move || {
                let result = Self::new(incoming, local_changes, ready).and_then(|mut clip| {
                    clip.stopped = stopped;
                    while !clip.revoked() {
                        clip.apply_incoming()?;
                        clip.poll_local()?;
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Ok(())
                });
                if let Err(e) = result { crate::log!("X11 clipboard disabled: {e:#}"); }
            })?;
        Ok(())
    }
}
