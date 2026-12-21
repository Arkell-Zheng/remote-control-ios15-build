//! Unidirectional QUIC stream demultiplexer for clipboard transfers and lossless audio.

use std::sync::Weak;

use bytes::Bytes;
use iroh::endpoint::Connection;
use tokio::sync::mpsc;

use crate::{
    clipsync::ClipSync,
    log,
    proto::{STREAM_AUDIO, STREAM_CLIPBOARD},
};

// A full viewer queue drops the incoming packet, never stalls QUIC or closes a
// healthy lossless stream. A closed receiver, unlike a full one, is terminal.
pub(crate) const AUDIO_PACKETS: usize = 64;

pub(crate) fn offer_audio(tx: &mpsc::Sender<Bytes>, packet: Bytes) -> bool {
    !matches!(tx.try_send(packet), Err(mpsc::error::TrySendError::Closed(_)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamKind {
    Clipboard,
    Audio,
    Unknown(u8),
}

pub(crate) fn classify_stream(tag: u8) -> StreamKind {
    match tag {
        STREAM_CLIPBOARD => StreamKind::Clipboard,
        STREAM_AUDIO => StreamKind::Audio,
        other => StreamKind::Unknown(other),
    }
}

/// Accepts incoming unidirectional streams on `conn`, dispatching clipboard
/// transfers to `clip` (when alive) and lossless audio frames to `audio_tx`.
pub async fn accept_uni_loop(
    conn: Connection,
    clip: Option<Weak<ClipSync>>,
    audio_tx: Option<mpsc::Sender<Bytes>>,
) {
    dispatch(conn, ClipTarget::Active(clip), audio_tx).await;
}

#[derive(Clone)]
pub(crate) enum ClipTarget {
    Active(Option<Weak<ClipSync>>),
    Viewer(Option<std::sync::Weak<crate::clipsync::PendingClip>>),
}

pub(crate) async fn dispatch(conn: Connection, clip: ClipTarget, audio_tx: Option<mpsc::Sender<Bytes>>) {
    loop {
        let mut recv = tokio::select! {
            _ = conn.closed() => break,
            r = conn.accept_uni() => match r {
                Ok(r) => r,
                Err(_) => break,
            },
        };
        let (clip, conn, audio_tx) = (clip.clone(), conn.clone(), audio_tx.clone());
        tokio::spawn(crate::session_log::task(async move {
            let mut kind = [0u8; 1];
            if recv.read_exact(&mut kind).await.is_err() {
                return;
            }
            match classify_stream(kind[0]) {
                StreamKind::Clipboard => {
                    let binding = match clip {
                        ClipTarget::Active(clip) => clip,
                        ClipTarget::Viewer(clip) => match clip.and_then(|w| w.upgrade()) {
                            Some(pending) => tokio::select! { _ = conn.closed() => return, c = pending.binding() => c },
                            None => None,
                        },
                    };
                    crate::clipsync::handle_incoming_stream(recv, binding, conn).await;
                }
                StreamKind::Audio => {
                    if let Some(tx) = audio_tx {
                        crate::audio::wasapi::recv_lossless_stream(recv, tx).await;
                    } else {
                        let _ = recv.stop(0u32.into());
                    }
                }
                StreamKind::Unknown(other) => {
                    let _ = recv.stop(0u32.into());
                    log!("uni stream: unknown kind {other}");
                }
            }
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_audio_drops_overflow_without_closing_the_stream() {
        let (tx, mut rx) = mpsc::channel(AUDIO_PACKETS);
        for i in 0..AUDIO_PACKETS {
            assert!(offer_audio(&tx, Bytes::from(vec![i as u8])));
        }
        assert!(offer_audio(&tx, Bytes::from_static(b"overflow")));
        for i in 0..AUDIO_PACKETS { assert_eq!(rx.try_recv().unwrap()[0], i as u8); }
        assert!(rx.try_recv().is_err());
        assert!(offer_audio(&tx, Bytes::from_static(b"new")));
        assert_eq!(&rx.try_recv().unwrap()[..], b"new");
        drop(rx);
        assert!(!offer_audio(&tx, Bytes::new()));
    }

    #[test]
    fn classifies_stream_kinds() {
        assert_eq!(classify_stream(STREAM_CLIPBOARD), StreamKind::Clipboard);
        assert_eq!(classify_stream(STREAM_AUDIO), StreamKind::Audio);
        assert_eq!(classify_stream(0xFF), StreamKind::Unknown(0xFF));
    }
}
