//! Automatic bidirectional X11 CLIPBOARD text sync on a dedicated thread so
//! stalled selection owners never block screen capture or input dispatch.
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
    connection::Connection,
    protocol::{
        Event,
        xfixes::{ConnectionExt as _, SelectionEventMask},
        xproto::{Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, Property, Window, WindowClass},
    },
    rust_connection::RustConnection,
};

use crate::host::ClipboardWrite;

pub(super) const LIMIT: usize = 1024 * 1024;
const POLL_INTERVAL: Duration = Duration::from_millis(300);
const TICK_INTERVAL: Duration = Duration::from_millis(40);
const READ_LIMIT: Duration = Duration::from_millis(450);

pub(super) struct Clipboard {
    incoming: Receiver<ClipboardWrite>,
    local_changes: Sender<String>,
    ready: Arc<AtomicBool>,
    // arboard serves paste requests. Reads use a single cancellable X11 client.
    owner: arboard::Clipboard,
    last_text: Option<String>,
    conn: RustConnection,
    root: Window,
    selection: Atom,
    incr: Atom,
    targets: [Atom; 6],
    changed: Option<Window>,
    written: u64,
}

fn valid_text(text: &str) -> bool {
    (1..=LIMIT).contains(&text.len()) && !text.contains('\0')
}

impl Clipboard {
    pub fn new(incoming: Receiver<ClipboardWrite>, local_changes: Sender<String>, ready: Arc<AtomicBool>) -> Result<Self> {
        let (conn, screen) = RustConnection::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let atom = |name: &[u8]| -> Result<Atom> { Ok(conn.intern_atom(false, name)?.reply()?.atom) };
        let selection = atom(b"CLIPBOARD")?;
        let incr = atom(b"INCR")?;
        let targets = [atom(b"UTF8_STRING")?, atom(b"text/plain;charset=utf-8")?,
            atom(b"text/plain;charset=UTF-8")?, atom(b"text/plain")?, atom(b"TEXT")?, AtomEnum::STRING.into()];
        // XFixes notifies even when the same application reasserts ownership.
        // Never read or export the clipboard that predates this subscription.
        conn.xfixes_query_version(1, 0)?.reply()?;
        conn.xfixes_select_selection_input(root, selection, SelectionEventMask::SET_SELECTION_OWNER)?.check()?;
        Ok(Self {
            incoming, local_changes, ready, owner: arboard::Clipboard::new()?,
            last_text: None, conn, root, selection, incr, targets, changed: None, written: 0,
        })
    }

    pub fn apply_incoming(&mut self) -> Result<()> {
        if let Ok(copy) = self.incoming.try_recv() {
            if copy.applied.is_closed() || self.incoming.is_closed() { return Ok(()); }
            if let Err(e) = self.owner.set_text(copy.text.as_str()) {
                crate::log!("x11 clipboard set_text failed: {e}");
                return Ok(());
            }
            // Events older than this X server round trip refer to our write
            // or a superseded selection. Later copies by the same owner count.
            let barrier = self.conn.get_selection_owner(self.selection)?;
            self.written = barrier.sequence_number();
            barrier.reply()?;
            self.changed = None;
            self.last_text = Some(copy.confirm(&mut self.local_changes));
        }
        Ok(())
    }

    pub fn poll_local(&mut self) -> Result<()> {
        let owner = self.conn.get_selection_owner(self.selection)?.reply()?.owner;
        while let Some((event, seq)) = self.conn.poll_for_event_with_sequence()? {
            match event {
                Event::XfixesSelectionNotify(e) if seq >= self.written => self.changed = Some(e.owner),
                Event::Error(e) => bail!("X11 clipboard protocol error: {e:?}"),
                _ => {}
            }
        }
        if !self.ready.load(Ordering::Acquire) || self.local_changes.capacity() == 0 { return Ok(()); }
        let Some(source) = self.changed.take() else { return Ok(()) };
        if source == 0 { return Ok(()); }
        // A notification may have arrived after the owner snapshot.
        if owner != source && self.conn.get_selection_owner(self.selection)?.reply()?.owner != source {
            return Ok(());
        }

        // A distinct requestor isolates late replies from timed-out conversions.
        let window = self.conn.generate_id()?;
        self.conn.create_window(0, window, self.root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE))?.check()?;
        let result = self.read_text(window);
        self.conn.destroy_window(window)?.check()?;
        let text = match result {
            Ok(Some(text)) => text,
            Ok(None) => return Ok(()),
            Err(e) => {
                crate::log!("X11 clipboard read failed: {e:#}");
                return Ok(());
            }
        };
        if valid_text(&text) && self.last_text.as_ref() != Some(&text)
            && self.local_changes.try_send(text.clone()).is_ok()
        {
            self.last_text = Some(text);
        }
        Ok(())
    }

    fn read_text(&mut self, window: Window) -> Result<Option<String>> {
        let deadline = Instant::now() + READ_LIMIT;
        let mut bytes = Vec::new();
        for target in self.targets {
            self.conn.convert_selection(window, self.selection, target, self.selection, x11rb::CURRENT_TIME)?;
            self.conn.flush()?;
            let mut incremental = false;
            loop {
                if self.incoming.is_closed() || !self.incoming.is_empty() { return Ok(None); }
                ensure!(Instant::now() < deadline, "selection owner timed out");
                let Some(event) = self.conn.poll_for_event()? else {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                };
                match event {
                    Event::XfixesSelectionNotify(e) => {
                        self.changed = Some(e.owner);
                        return Ok(None);
                    }
                    Event::SelectionNotify(e) if e.requestor == window && e.target == target && !incremental => {
                        if e.property == 0 { break; }
                        ensure!(e.property == self.selection, "unexpected selection property");
                    }
                    Event::PropertyNotify(e) if incremental && e.window == window
                        && e.atom == self.selection && e.state == Property::NEW_VALUE => {}
                    Event::Error(e) => bail!("X11 clipboard protocol error: {e:?}"),
                    _ => continue,
                }
                let value = self.conn.get_property(true, window, self.selection, AtomEnum::ANY, 0,
                    (LIMIT / 4) as u32)?.reply()?;
                ensure!(value.bytes_after == 0 && bytes.len() + value.value.len() <= LIMIT,
                    "oversized clipboard selection");
                if !incremental && value.type_ == self.incr {
                    incremental = true;
                    continue;
                }
                ensure!(value.format == 8, "invalid clipboard text format");
                let done = !incremental || value.value.is_empty();
                bytes.extend(value.value);
                if done {
                    return Ok(if target == u32::from(AtomEnum::STRING) {
                        Some(bytes.into_iter().map(char::from).collect())
                    } else {
                        Some(String::from_utf8(bytes).map_err(|_| anyhow::anyhow!("clipboard is not UTF-8"))?)
                    });
                }
            }
        }
        Ok(None)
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
                    let mut next_poll = Instant::now();
                    while !stopped.load(Ordering::Acquire) && !clip.incoming.is_closed() {
                        clip.apply_incoming()?;
                        if Instant::now() >= next_poll {
                            next_poll = Instant::now() + POLL_INTERVAL;
                            clip.poll_local()?;
                        }
                        std::thread::sleep(TICK_INTERVAL);
                    }
                    Ok(())
                });
                if let Err(e) = result { crate::log!("X11 clipboard disabled: {e:#}"); }
            })?;
        Ok(())
    }
}
