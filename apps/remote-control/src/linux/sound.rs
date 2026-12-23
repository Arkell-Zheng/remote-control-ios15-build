//! System audio for an approved Linux desktop session. CaptureLoop owns the
//! corked, verified output monitor; the session owns both network transports.
use std::sync::{Arc, atomic::{AtomicU8, Ordering}};

use anyhow::Result;
use bytes::Bytes;
use iroh::endpoint::{Connection, SendStream};
use tokio::sync::{mpsc, watch};

use crate::{
    audio::{red::{MAX_RED_DATAGRAM, RedEncoder}, wasapi::{CaptureEvent, CaptureLoop, CaptureState}},
    proto::{AudioCfg, Msg, STREAM_AUDIO},
};

struct Stop(Arc<CaptureState>);

impl Drop for Stop {
    fn drop(&mut self) {
        self.0.stop.store(true, Ordering::Release);
        self.0.notify();
    }
}

fn configure(state: &CaptureState, cfg: AudioCfg) {
    state.channels.store(cfg.channels, Ordering::Relaxed);
    state.lossless.store(cfg.lossless, Ordering::Relaxed);
    state.max_rate_hz.store(cfg.max_rate_hz, Ordering::Relaxed);
    state.host_volume.store(cfg.host_volume, Ordering::Relaxed);
    if cfg.host_volume <= 100 { state.host_volume_gen.fetch_add(1, Ordering::Relaxed); }
    state.notify();
}

pub async fn capture(
    conn: &Connection, cfg: AudioCfg, config: &mut watch::Receiver<AudioCfg>, red: Arc<AtomicU8>, replies: &mpsc::Sender<Msg>,
    seq: &mut u16, permitted: impl Fn() -> bool,
) -> Result<()> {
    let state = Arc::new(CaptureState::new_with_red_level(true, cfg.channels, cfg.lossless, red.clone()));
    configure(&state, cfg);
    let stop = Stop(state.clone());
    // Bound lossless backpressure without ever blocking the PulseAudio mainloop.
    let (tx, mut frames) = mpsc::channel(16);
    let replies = replies.clone();
    let worker = tokio::task::spawn_blocking(move || CaptureLoop::run(&state, |event| {
        if state.stop.load(Ordering::Acquire) { return false; }
        match event {
            CaptureEvent::HostState { volume, muted } => {
                let _ = replies.try_send(Msg::HostAudioState { volume, muted });
            }
            CaptureEvent::Packet { codec, ch, rate, payload, .. } => {
                if let Err(mpsc::error::TrySendError::Closed(_)) = tx.try_send((codec, ch, rate, payload.to_vec())) {
                    return false;
                }
            }
        }
        true
    }));
    let forward = async {
        let mut encoder = RedEncoder::new();
        let mut pcm: Option<SendStream> = None;
        while let Some((codec, ch, rate, payload)) = frames.recv().await {
            if !permitted() { return Ok(()); }
            let n = *seq;
            *seq = n.wrapping_add(1);
            if codec == rc_audio::CODEC_PCM24 {
                encoder.reset();
                let stream = match &mut pcm {
                    Some(s) => s,
                    None => {
                        let mut s = conn.open_uni().await?;
                        let _ = s.set_priority(10);
                        s.write_all(&[STREAM_AUDIO]).await?;
                        pcm.insert(s)
                    }
                };
                let mut wire = Vec::with_capacity(12 + payload.len());
                wire.extend_from_slice(&(8 + payload.len() as u32).to_be_bytes());
                wire.push(codec);
                wire.extend_from_slice(&n.to_be_bytes());
                wire.push(ch);
                wire.extend_from_slice(&rate.to_be_bytes());
                wire.extend_from_slice(&payload);
                if !permitted() { return Ok(()); }
                stream.write_all(&wire).await?;
            } else {
                if let Some(mut s) = pcm.take() { s.finish()?; }
                let limit = conn.max_datagram_size().unwrap_or(MAX_RED_DATAGRAM).min(MAX_RED_DATAGRAM);
                let wire = encoder.encode_with_limit(n, ch, &payload, red.load(Ordering::Relaxed),
                                                     crate::stats::now_us() / 1000, limit);
                conn.send_datagram(Bytes::from(wire))?;
            }
        }
        worker.await?
    };
    tokio::pin!(forward);
    loop {
        tokio::select! {
            biased;
            changed = config.changed() => {
                changed?;
                let next = *config.borrow_and_update();
                if !next.enabled { return Ok(()); }
                configure(&stop.0, next);
            }
            result = &mut forward => return result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_precedes_audio_server_access() {
        let state = Arc::new(CaptureState::new(true, 2, false));
        drop(Stop(state.clone()));
        CaptureLoop::run(&state, |_| panic!("cancelled capture emitted an event")).unwrap();
    }
}
