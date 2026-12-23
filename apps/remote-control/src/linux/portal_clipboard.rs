//! Text only, within the approved RemoteDesktop clipboard grant. Never read
//! the pre-existing selection or a change belonging to another session.
use std::{
    fs::File,
    io::{Read, Write},
    os::fd::{AsRawFd, OwnedFd},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use anyhow::{Result, bail, ensure};
use ashpd::desktop::{
    Session, clipboard::{Clipboard, SelectionOwnerChanged, SetSelectionOptions}, remote_desktop::RemoteDesktop,
};
use futures_util::StreamExt;
use tokio::{io::{Interest, unix::AsyncFd}, sync::mpsc::{Receiver, Sender}, time::timeout};

use crate::host::{ClipboardWrite, IncomingClip, LocalClip};

pub(super) const TEXT: &[&str] = &["text/plain;charset=utf-8", "text/plain"];
pub(super) const LIMIT: usize = 1024 * 1024;
pub(super) const WAIT: Duration = Duration::from_secs(3);

fn pipe(fd: OwnedFd, interest: Interest) -> Result<AsyncFd<File>> {
    // Keep both directions cancellable on lock, even if the other app stalls.
    let raw = fd.as_raw_fd();
    let flags = unsafe { libc::fcntl(raw, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    // SAFETY: File owns this stable descriptor until AsyncFd is dropped.
    Ok(unsafe { AsyncFd::register_with_interest(File::from(fd), interest) }?)
}

pub(super) async fn write(fd: OwnedFd, mut text: &[u8]) -> Result<()> {
    let file = pipe(fd, Interest::WRITABLE)?;
    while !text.is_empty() {
        let mut ready = file.writable().await?;
        if let Ok(result) = ready.try_io(|inner| inner.get_ref().write(text)) {
            let n = result?;
            ensure!(n > 0, "clipboard consumer closed");
            text = &text[n..];
        }
    }
    Ok(())
}

async fn read(fd: OwnedFd) -> Result<String> {
    let file = pipe(fd, Interest::READABLE)?;
    let mut text = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let mut ready = file.readable().await?;
        if let Ok(result) = ready.try_io(|inner| inner.get_ref().read(&mut buf)) {
            let n = result?;
            if n == 0 { break; }
            ensure!(text.len() + n <= LIMIT && !buf[..n].contains(&0), "invalid or oversized clipboard text");
            text.extend_from_slice(&buf[..n]);
        }
    }
    ensure!(!text.is_empty(), "no clipboard text");
    // Never include an invalid selection in an error returned to a peer.
    String::from_utf8(text).map_err(|_| anyhow::anyhow!("clipboard is not UTF-8"))
}

#[derive(Default)]
struct Publication {
    text: Option<String>,
    // Owner signals arrive in order, one for each successful SetSelection.
    awaiting_owner: usize,
}

impl Publication {
    fn publish(&mut self, text: String) {
        self.text = Some(text);
        self.awaiting_owner += 1;
    }

    // Return true only when an external selection may be read.
    fn owner_changed(&mut self, ours: Option<bool>) -> bool {
        if ours == Some(true) {
            self.awaiting_owner = self.awaiting_owner.saturating_sub(1);
        } else if self.awaiting_owner == 0 {
            self.text = None;
            return ours == Some(false);
        }
        false
    }

    fn current(&self) -> Option<&str> {
        if self.awaiting_owner == 0 { self.text.as_deref() } else { None }
    }
}

pub(super) async fn run(
    session: &Session<RemoteDesktop>, api: &Clipboard,
    mut rx: Receiver<ClipboardWrite>, mut local_clip_tx: Sender<LocalClip>, stopped: &AtomicBool,
) -> Result<()> {
    // Read both signals in bus order: an old transfer must not see a later publication.
    let mut signals = api.receive_all_signals().await?;
    let path: zbus::wire::OwnedObjectPath = serde_json::from_value(serde_json::to_value(session)?)?;
    let mut selection = Publication::default();
    let mut pending = None;
    let fetch = |kind: String| Box::pin(timeout(WAIT, async move {
        let fd = api.selection_read(session, &kind).await?;
        read(fd.into()).await
    }));
    let mut reading = None;
    while !stopped.load(Ordering::Acquire) {
        tokio::select! {
            event = signals.next() => {
                let Some(event) = event else { bail!("clipboard portal disconnected") };
                let header = event.header();
                match header.member().map(|m| m.as_str()) {
                    Some("SelectionOwnerChanged") => {
                        let (owner, info): (zbus::wire::OwnedObjectPath, SelectionOwnerChanged) = event.body().deserialize()?;
                        if owner != path { continue; }
                        pending = None;
                        reading = None;
                        if selection.owner_changed(info.session_is_owner()) {
                            reading = TEXT.iter()
                                .find_map(|t| info.mime_types().iter().find(|m| m.eq_ignore_ascii_case(t)))
                                .cloned().map(fetch);
                        }
                    }
                    Some("SelectionTransfer") => {
                        let (owner, mime, serial): (zbus::wire::OwnedObjectPath, String, u32) = event.body().deserialize()?;
                        if owner != path { continue; }
                        let ok = if let Some(text) = selection.current()
                            && TEXT.contains(&mime.as_str()) && !stopped.load(Ordering::Acquire)
                        {
                            let fd = api.selection_write(session, serial).await?;
                            matches!(timeout(WAIT, write(fd.into(), text.as_bytes())).await, Ok(Ok(())))
                        } else { false };
                        api.selection_write_done(session, serial, ok).await?;
                    }
                    _ => {}
                }
            }
            result = async { reading.as_mut().unwrap().await }, if reading.is_some() => {
                reading = None;
                match result {
                    Ok(Ok(text)) => pending = Some(text),
                    Ok(Err(e)) => crate::log!("portal clipboard read failed: {e:#}"),
                    Err(_) => crate::log!("portal clipboard read timed out"),
                }
            }
            slot = local_clip_tx.clone().reserve_owned(), if pending.is_some() => {
                if stopped.load(Ordering::Acquire) { break; }
                slot?.send(LocalClip::Text(pending.take().unwrap()));
            }
            Some(copy) = rx.recv() => {
                if stopped.load(Ordering::Acquire) { break; }
                if copy.applied.is_closed() { continue; }
                let IncomingClip::Text(text) = &copy.content else { continue };
                ensure!(!text.is_empty() && text.len() <= LIMIT && !text.contains('\0'), "invalid clipboard text");
                timeout(WAIT, api.set_selection(session, SetSelectionOptions::default().set_mime_types(TEXT))).await??;
                reading = None;
                pending = None;
                let IncomingClip::Text(text) = copy.confirm(&mut local_clip_tx) else { unreachable!() };
                selection.publish(text);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_owner_signals_cannot_clear_or_serve_a_newer_publication() {
        let mut selection = Publication::default();
        selection.publish("old".into());
        selection.publish("new".into());
        assert!(!selection.owner_changed(Some(false)));
        assert!(selection.current().is_none());
        assert!(!selection.owner_changed(Some(true)));
        assert!(selection.current().is_none());
        assert!(!selection.owner_changed(Some(false)));
        assert!(!selection.owner_changed(Some(true)));
        assert_eq!(selection.current(), Some("new"));
        assert!(selection.owner_changed(Some(false)));
        assert!(selection.current().is_none());
    }

    #[tokio::test]
    async fn transfer_keeps_utf8_atomic_and_bounded() -> Result<()> {
        let (rx, tx) = std::io::pipe()?;
        let text = "中🖱".repeat(2000);
        let (got, ()) = tokio::try_join!(read(rx.into()), write(tx.into(), text.as_bytes()))?;
        assert_eq!(got, text);
        for invalid in [vec![0xff], vec![0], vec![b'x'; LIMIT + 1]] {
            let (rx, tx) = std::io::pipe()?;
            let (got, _) = tokio::join!(read(rx.into()), write(tx.into(), &invalid));
            assert!(got.is_err());
        }
        Ok(())
    }
}
