//! Automatic bidirectional text clipboard and system audio sharing for an
//! approved desktop session.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    thread::JoinHandle,
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use iroh::endpoint::{Connection, RecvStream};
use rc_proto::clipboard::{ClipOrder, encode_stream_header};
use tokio::{
    sync::{mpsc, watch},
    time::timeout,
};

use super::{Channels, ClipboardWrite};
use crate::proto::{AudioCfg, Msg, STREAM_CLIPBOARD};

pub(super) const CLIP_LIMIT: usize = 1024 * 1024;

#[cfg(test)]
async fn pause(input: &mpsc::Sender<super::Input>) -> Result<()> {
    let (reply, released) = tokio::sync::oneshot::channel();
    input.send(super::Input::Pause(reply)).await?;
    released.await?;
    Ok(())
}

pub(super) type Offer = (u32, u32, u8, usize);

pub(super) fn supported(offer: Offer) -> bool {
    offer.0 != 0
        && offer.2 == rc_viewer::clipboard::FORMAT_TEXT
        && (1..=CLIP_LIMIT).contains(&offer.3)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Decision {
    pub offer: Offer,
    pub allowed: bool,
    pub generation: u64,
}

pub(super) struct Transfer {
    decision: Decision,
    text: String,
}

/// QUIC delivers the offer and the uni stream independently. Never pair them
/// by arrival order. A rejected or superseded copy cannot authorize a body.
async fn permission(
    mut decisions: watch::Receiver<Option<Decision>>,
    offer: Offer,
) -> Option<Decision> {
    if !supported(offer) {
        return None;
    }
    loop {
        let current = *decisions.borrow_and_update();
        if let Some(d) = current
            && d.offer.0 >= offer.0
        {
            return (d.allowed && d.offer == offer).then_some(d);
        }
        decisions.changed().await.ok()?;
    }
}

async fn read_clip(
    stream: &mut RecvStream,
    mut decisions: watch::Receiver<Option<Decision>>,
) -> Option<Transfer> {
    let mut kind = [0];
    stream.read_exact(&mut kind).await.ok()?;
    // Audio/video are outbound at this endpoint. Reject an unsupported kind
    // without reading it as either a clipboard header or a clipboard payload.
    if kind[0] != STREAM_CLIPBOARD {
        return None;
    }
    let mut header = [0; 13];
    stream.read_exact(&mut header).await.ok()?;
    let offer = rc_proto::clipboard::decode_stream_header(&header);
    let decision = permission(decisions.clone(), offer).await?;
    if *decisions.borrow_and_update() != Some(decision) {
        return None;
    }
    let bytes = tokio::select! {
        biased;
        _ = decisions.changed() => return None,
        result = stream.read_to_end(offer.3) => result.ok()?,
    };
    if bytes.len() != offer.3 || bytes.contains(&0) || *decisions.borrow() != Some(decision) {
        return None;
    }
    Some(Transfer {
        decision,
        text: String::from_utf8(bytes).ok()?,
    })
}

/// The accept loop remains live during the session, even with clipboard
/// disabled. Bounded readers, per-stream deadlines and a single completed
/// transfer keep the memory budget independent of the number of offers.
pub(super) async fn incoming(
    conn: &Connection,
    decisions: watch::Receiver<Option<Decision>>,
    sink: mpsc::Sender<Transfer>,
    enabled: bool,
    gate: &super::InputGate,
) -> Result<()> {
    let mut readers = tokio::task::JoinSet::new();
    loop {
        tokio::select! {
            biased;
            Some(done) = readers.join_next(), if !readers.is_empty() => { done?; }
            next = conn.accept_uni(), if readers.len() < 4 => {
                let mut stream = next?;
                if !enabled || !gate.enabled() {
                    let _ = stream.stop(0u32.into());
                    continue;
                }
                let decisions = decisions.clone();
                let tx = sink.clone();
                readers.spawn(async move {
                    match timeout(Duration::from_secs(5), read_clip(&mut stream, decisions)).await {
                        Ok(Some(copy)) => {
                            // A newer decision already invalidated older queued transfers.
                            // Wait for a slot rather than dropping the only current one.
                            let _ = tx.send(copy).await;
                        }
                        _ => { let _ = stream.stop(0u32.into()); }
                    }
                });
            }
        }
    }
}

async fn send_text(
    conn: &Connection,
    ch: &Channels,
    text: &str,
    order: &mut ClipOrder,
) -> Result<()> {
    ensure!(
        (1..=CLIP_LIMIT).contains(&text.len()) && !text.contains('\0'),
        "expected 1-{CLIP_LIMIT} bytes of UTF-8 text"
    );
    let (seq, seen) = order.local_copy();
    let bytes = text.len() as u32;
    let format = rc_viewer::clipboard::FORMAT_TEXT;
    let result = timeout(Duration::from_secs(6), async {
        let mut stream = conn.open_uni().await?;
        ch.response.send(Msg::ClipOffer { seq, seen, format, bytes }).await?;
        stream.write_all(&encode_stream_header(seq, seen, format, bytes)).await?;
        stream.write_all(text.as_bytes()).await?;
        stream.finish()?;
        Ok::<(), anyhow::Error>(())
    }).await.context("clipboard send timed out").and_then(|sent| sent);
    if result.is_err() {
        order.unsent();
    }
    result
}

pub(super) async fn clipboard(
    conn: &Connection,
    ch: &Channels,
    mut transfers: mpsc::Receiver<Transfer>,
    output: mpsc::Sender<ClipboardWrite>,
    mut local_clips: mpsc::Receiver<String>,
) -> Result<()> {
    let mut order = ClipOrder::new(true);
    loop {
        tokio::select! {
            Some(text) = local_clips.recv() => {
                // A route pause may start while recv() waits. Retain the copy
                // until the first frame and a usable path, never past revocation.
                while ch.gate.enabled() && !local_clips.is_closed()
                    && (!ch.ready.load(Ordering::Acquire) || !ch.output.permits(ch.output.generation()))
                {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
                if ch.gate.enabled() && !local_clips.is_closed()
                    && let Err(e) = send_text(conn, ch, &text, &mut order).await
                {
                    crate::log!("outbound clipboard sync failed: {e:#}");
                }
            }
            Some(Transfer { decision, text }) = transfers.recv() => {
                let offer = decision.offer;
                if !ch.permitted(decision.generation) || *ch.clips.borrow() != Some(decision)
                    || output.is_closed()
                {
                    continue;
                }
                order.heard(offer.0);
                let mut next = order.clone();
                if next.apply(offer.0, offer.1) {
                    let (applied, ack) = tokio::sync::oneshot::channel();
                    if output.send(ClipboardWrite { text, applied }).await.is_ok()
                        && let Ok(fresh) = ack.await
                    {
                        local_clips = fresh;
                        order = next;
                    } else {
                        crate::log!("clipboard write was not confirmed");
                    }
                }
            }
        }
    }
}

/// Signal shutdown on every path, including cancellation of the surrounding
/// select. The playback/capture worker never blocks the async session thread.
struct AudioStop {
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for AudioStop {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            tokio::task::spawn_blocking(move || {
                let _ = worker.join();
            });
        }
    }
}

pub(super) async fn audio(
    conn: &Connection,
    ch: &Channels,
    mut enabled: watch::Receiver<bool>,
    red: Arc<AtomicU8>,
) -> Result<()> {
    'listen: loop {
        enabled.wait_for(|on| *on).await?;
        while (!ch.ready.load(Ordering::Acquire) || !ch.output.permits(ch.output.generation())) && *enabled.borrow() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if *enabled.borrow_and_update() {
            let mut audio = AudioStop {
                stop: Arc::default(),
                worker: None,
            };
            match crate::sound::capture(conn.clone(), audio.stop.clone(), red.clone()) {
                Ok(worker) => {
                    audio.worker = Some(worker);
                    loop {
                        tokio::select! {
                            result = enabled.wait_for(|on| !*on) => { result?; break; }
                            _ = tokio::time::sleep(Duration::from_millis(100)) => {
                                if !ch.output.permits(ch.output.generation()) { continue 'listen; }
                                if audio.worker.as_ref().is_none_or(|w| w.is_finished()) { break; }
                            }
                        }
                    }
                }
                Err(e) => crate::log!("system audio unavailable: {e:#}"),
            }
        }
        if *enabled.borrow_and_update() {
            ch.audio.send_replace(false);
            ch.response
                .send(Msg::Audio(AudioCfg {
                    enabled: false,
                    ..Default::default()
                }))
                .await?;
            ch.gate
                .reject("Audio sharing is unavailable on this computer.".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn confirmed_write_discards_only_pre_write_observations() {
        let (mut tx, mut stale) = mpsc::channel(2);
        tx.try_send("old".into()).unwrap();
        let (applied, mut ack) = tokio::sync::oneshot::channel();
        let copy = ClipboardWrite { text: "remote".into(), applied };
        assert_eq!(copy.confirm(&mut tx), "remote");
        tx.try_send("new".into()).unwrap();
        let mut local = ack.try_recv().unwrap();
        assert_eq!(local.try_recv().unwrap(), "new");
        assert!(local.is_empty());
        assert_eq!(stale.try_recv().unwrap(), "old");
        assert!(stale.is_closed());
    }

    #[tokio::test]
    async fn outbound_failure_rolls_back_before_the_next_inbound_copy() -> Result<()> {
        use iroh::{Endpoint, EndpointAddr, RelayMode, endpoint::presets::Minimal};
        let bind = || Endpoint::builder(Minimal).relay_mode(RelayMode::Disabled)
            .bind_addr("127.0.0.1:0").unwrap();
        let alpn = b"test/clip";
        let host = bind().alpns(vec![alpn.to_vec()]).bind().await?;
        let peer = bind().bind().await?;
        let addr = EndpointAddr::new(host.id()).with_ip_addr(host.bound_sockets()[0]);
        let (remote, local) = tokio::join!(peer.connect(addr, alpn), async {
            host.accept().await.unwrap().await
        });
        let (_remote, local) = (remote?, local?);
        let (mut ch, _input) = super::super::tests::test_channels();
        // The control receiver was dropped: open_uni succeeds but no offer can be sent.
        let mut order = ClipOrder::new(true);
        assert!(send_text(&local, &ch, "fixture", &mut order).await.is_err());
        assert!(order.apply(1, 0));
        let (full, _rx) = mpsc::channel(1);
        full.try_send(Msg::Waiting)?;
        ch.response = full;
        let err = send_text(&local, &ch, "fixture", &mut order).await.unwrap_err();
        assert_eq!(err.to_string(), "clipboard send timed out");
        assert!(order.apply(2, 0));
        local.close(0u32.into(), b"test");
        assert!(send_text(&local, &ch, "fixture", &mut order).await.is_err());
        assert!(order.apply(3, 0));
        Ok(())
    }

    #[tokio::test]
    async fn rejection_does_not_shift_the_next_transfer() {
        let (tx, rx) = watch::channel(None);
        let rejected = Decision {
            offer: (1, 0, 1, 64),
            allowed: false,
            generation: 0,
        };
        let accepted = Decision {
            offer: (2, 0, 1, 32),
            allowed: true,
            generation: 2,
        };
        tx.send_replace(Some(rejected));
        assert_eq!(permission(rx.clone(), rejected.offer).await, None);
        // The next data stream can arrive before its own control stream.
        let waiting = permission(rx.clone(), accepted.offer);
        tokio::pin!(waiting);
        tokio::select! {
            biased;
            _ = &mut waiting => panic!("authorized too early"),
            _ = tokio::task::yield_now() => {}
        }
        tx.send_replace(Some(accepted));
        assert_eq!(waiting.await, Some(accepted));
        for other in [
            rejected.offer,
            (2, 1, 1, 32),
            (2, 0, 1, 33),
            (2, 0, 2, 32),
            (2, 0, 1, 0),
            (2, 0, 1, CLIP_LIMIT + 1),
        ] {
            assert_eq!(permission(rx.clone(), other).await, None);
        }
        assert_eq!(permission(rx, accepted.offer).await, Some(accepted));
    }

    #[tokio::test]
    async fn pause_waits_for_both_queue_space_and_backend_release() {
        let (tx, mut rx) = mpsc::channel(1);
        assert!(tx.try_send(super::super::Input::Event(Msg::ReleaseAll)).is_ok());
        let barrier = pause(&tx);
        tokio::pin!(barrier);
        tokio::select! {
            biased;
            _ = &mut barrier => panic!("a full queue must not cancel a grant"),
            _ = tokio::task::yield_now() => {}
        }
        let _ = rx.recv().await;
        let ack = tokio::select! {
            _ = &mut barrier => panic!("must wait for release"),
            event = rx.recv() => match event {
                Some(super::super::Input::Pause(ack)) => ack,
                _ => panic!("missing barrier"),
            }
        };
        ack.send(()).unwrap();
        barrier.await.unwrap();
        drop(rx);
        assert!(pause(&tx).await.is_err());
    }
}
