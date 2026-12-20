//! One datagram reader per connection. Playback queues, audio sinks and diagnostics
//! belong to the endpoint, but ACK timing, repair and ordering do not.

use std::{collections::VecDeque, time::{Duration, Instant}};

use bytes::Bytes;
use iroh::endpoint::Connection;
use rc_proto::{
    proto::{FrameHeader, Msg},
    reorder::{Delivered, FRAME_LINGER, PROBE_DONE, REPORT_EVERY, RESEND_SLACK, Reorder},
};
use rc_stream::{
    fec::Assembler,
    wire::{self, Ack, ProbeResult, Resend, ShardHeader, T_AUDIO, T_AUDIO_RED, T_PROBE},
};
use tokio::sync::mpsc;

pub enum FramePush {
    Queued,
    DroppedPFrame,
    Closed,
}

/// Synchronous taps for tracing and counters, not a second media queue.
pub enum Sample {
    Shard(ShardHeader, usize),
    Complete(u32),
    Picture { frame: u32, host_us: u32, bytes: usize, recovered: bool },
    Recovered(Duration, Option<Duration>),
    Loss { missing: Option<u32>, asked: bool },
    Report { key_requests: u64, lost: u64, resend_asked: u64, resend_saved: u64, failed: u16 },
}

struct Pictures {
    asm: Assembler,
    ro: Reorder,
    recent_acked: VecDeque<u32>,
}

impl Pictures {
    fn new() -> Self {
        Self {
            asm: Assembler::new(FRAME_LINGER),
            ro: Reorder::default(),
            recent_acked: VecDeque::with_capacity(64),
        }
    }

    fn push(
        &mut self,
        datagram: &[u8],
        now: Instant,
        out: &mut Vec<Delivered>,
        ack: impl FnOnce(Ack),
        sample: &mut impl FnMut(Sample),
    ) {
        if let Some((h, payload)) = ShardHeader::parse(datagram) {
            let key_hint = if h.index == 0 {
                FrameHeader::parse(payload).map(|(fh, _)| fh.key)
            } else {
                None
            };
            self.ro.on_shard_meta(h.frame, h.index, h.data, key_hint, now);
            sample(Sample::Shard(h, datagram.len()));
        }
        let Some(c) = self.asm.push(datagram, now) else { return };
        sample(Sample::Complete(c.frame));
        let mut prev_mask = 0u32;
        for &f in &self.recent_acked {
            let diff = c.frame.wrapping_sub(f);
            if (1..=32).contains(&diff) {
                prev_mask |= 1u32 << (diff - 1);
            }
        }
        if self.recent_acked.len() == 64 {
            self.recent_acked.pop_front();
        }
        self.recent_acked.push_back(c.frame);
        // ACK assembly, not playout: out-of-order frames can wait for their predecessors.
        ack(Ack { frame: c.frame, recovered: c.recovered, resent: c.resent, prev_mask });

        let Some((header, body)) = FrameHeader::parse(&c.data) else { return };
        let bytes = c.data.len();
        let body_at = bytes - body.len();
        sample(Sample::Picture { frame: c.frame, host_us: header.host_us, bytes, recovered: c.recovered });
        let d = Delivered { header, data: Bytes::from_owner(self.asm.pooled_data(c.data)).slice(body_at..), complete_at: now, frame: c.frame };
        self.ro.push_into(c.frame, d, now, out);
    }
}

pub async fn run(
    conn: Connection,
    ctrl: mpsc::UnboundedSender<Msg>,
    mut push: impl FnMut(Delivered) -> FramePush,
    mut audio: impl FnMut(Bytes),
    mut drop_shard: impl FnMut() -> bool,
    mut sample: impl FnMut(Sample),
) {
    let mut first_idr_since = Some(Instant::now());
    let mut rx = Pictures::new();
    let mut tick = tokio::time::interval(REPORT_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut delivered = Vec::new();
    let mut prev_key_requests = 0u64;
    let mut prev_lost = 0u64;
    let mut prev_resends = (0u64, 0u64);
    // Video and probe datagram bytes received so far (what the host counts
    // as sent while it probes), and the probe arriving: its number, first
    // and last datagram's arrival and the count at each.
    let mut total = 0u64;
    let mut probe: Option<(u16, Instant, u64, Instant, u64)> = None;
    let mut probe_again: Option<ProbeResult> = None;
    loop {
        // Both timers stop while there is nothing to look for or report.
        let now = Instant::now();
        let mut deadline = rx.ro.next_deadline(now);
        if deadline.is_some_and(|d| d <= now) {
            run_deadline(&mut rx, &conn, &ctrl, now, &mut sample);
            deadline = rx.ro.next_deadline(Instant::now());
        }
        let reporting = deadline.is_some() || rx.asm.has_partials() || probe.is_some() || probe_again.is_some();
        tokio::select! {
            d = conn.read_datagram() => {
                let Ok(d) = d else { return };
                if matches!(d.first(), Some(&T_AUDIO | &T_AUDIO_RED)) {
                    audio(d);
                    continue;
                }
                if d.first() == Some(&T_PROBE) && d.len() >= 3 {
                    total += d.len() as u64;
                    let (id, now) = (u16::from_be_bytes([d[1], d[2]]), Instant::now());
                    match probe.as_mut() {
                        Some(p) if p.0 == id => (p.3, p.4) = (now, total),
                        _ => {
                            if let Some(p) = probe.take() {
                                probe_again = send_probe_result(&conn, p);
                            }
                            probe = Some((id, now, total, now, total));
                        }
                    }
                    continue;
                }
                if !wire::is_shard(&d) || drop_shard() {
                    continue;
                }
                total += d.len() as u64;
                let now = Instant::now();
                let ack = |a: Ack| {
                    let _ = conn.send_datagram(Bytes::copy_from_slice(&a.encode()));
                };
                rx.push(&d, now, &mut delivered, ack, &mut sample);
                for f in delivered.drain(..) {
                    // Assembly time is carried by the reordered frame. Report it only
                    // after the decoder queue accepted a complete keyframe, once per reader.
                    let first_idr = first_idr_since.filter(|_| f.header.key && !f.data.is_empty())
                        .map(|start| (start, f.frame, f.complete_at));
                    match push(f) {
                        FramePush::Queued => {
                            if let Some((start, frame, assembled)) = first_idr {
                                first_idr_since = None;
                                tracing::info!(frame, assembled_us = assembled.duration_since(start).as_micros() as u64,
                                    queued_us = start.elapsed().as_micros() as u64, "first_idr_assembled");
                            }
                        }
                        FramePush::DroppedPFrame => {
                            // The frames after it cannot be decoded either.
                            if rx.ro.mark_need_key(now) {
                                let _ = ctrl.send(Msg::RequestKeyframe);
                            }
                            break;
                        }
                        FramePush::Closed => return,
                    }
                }
                if let Some((after, still)) = rx.ro.recovered.take() {
                    sample(Sample::Recovered(after, still));
                }
            }
            _ = tokio::time::sleep_until(deadline.unwrap_or(now).into()), if deadline.is_some() => {
                run_deadline(&mut rx, &conn, &ctrl, Instant::now(), &mut sample);
            }
            _ = tick.tick(), if reporting => {
                let now = Instant::now();
                rx.ro.rtt = Duration::from_secs_f64(rc_net::net::selected_path(&conn).1.max(0.0) / 1000.0);
                // Shards sent again must still find their frame.
                rx.asm.set_linger(FRAME_LINGER.max(rx.ro.rtt * 2 + RESEND_SLACK));
                rx.asm.expire(now);
                let r = rx.asm.take_report();
                if r.shards_expected > 0 {
                    let _ = conn.send_datagram(r.encode().into());
                }
                if let Some(r) = probe_again.take() {
                    let _ = conn.send_datagram(Bytes::copy_from_slice(&r.encode()));
                }
                if let Some(p) = probe.take_if(|p| now.duration_since(p.3) >= PROBE_DONE) {
                    probe_again = send_probe_result(&conn, p);
                }
                sample(Sample::Report {
                    key_requests: rx.ro.key_requests - prev_key_requests,
                    lost: rx.ro.lost - prev_lost,
                    resend_asked: rx.ro.resend_asked - prev_resends.0,
                    resend_saved: rx.ro.resend_saved - prev_resends.1,
                    failed: r.frames_failed,
                });
                prev_key_requests = rx.ro.key_requests;
                prev_lost = rx.ro.lost;
                prev_resends = (rx.ro.resend_asked, rx.ro.resend_saved);
            }
        }
    }
}

fn run_deadline(
    rx: &mut Pictures,
    conn: &Connection,
    ctrl: &mpsc::UnboundedSender<Msg>,
    now: Instant,
    sample: &mut impl FnMut(Sample),
) {
    for f in rx.ro.resends(now) {
        if let Some(shards) = rx.asm.wanted(f) {
            let _ = conn.send_datagram(Resend { frame: f, shards }.encode().into());
        }
    }
    let lost = rx.ro.lost;
    let asked = rx.ro.tick(now);
    if asked {
        let _ = ctrl.send(Msg::RequestKeyframe);
    }
    if rx.ro.lost > lost || asked {
        let missing = (rx.ro.lost > lost).then(|| rx.ro.next().unwrap_or(0));
        sample(Sample::Loss { missing, asked });
    }
}

/// Tells the host what arrived while its probe did (`rc_stream::rate`):
/// the bytes after the probe's first datagram up to its last, and the time
/// between them. `p`: number, first arrival and byte count, last ones.
/// Returns the answer, to be sent once more a report interval later: it is
/// one datagram, and a lost answer wastes the probe.
fn send_probe_result(conn: &Connection, p: (u16, Instant, u64, Instant, u64)) -> Option<ProbeResult> {
    let (id, first, first_total, last, last_total) = p;
    let span = last.duration_since(first);
    if span.is_zero() {
        return None;
    }
    let r = ProbeResult {
        id,
        bytes: (last_total - first_total).min(u32::MAX as u64) as u32,
        span_us: span.as_micros().min(u32::MAX as u128) as u32,
    };
    let _ = conn.send_datagram(Bytes::copy_from_slice(&r.encode()));
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rc_stream::fec::FrameEncoder;

    #[test]
    fn ack_recovered_frame_and_reorder_before_playout() {
        let now = Instant::now();
        let mut rx = Pictures::new();
        let mut encoder = FrameEncoder::new();
        let mut acks = Vec::new();
        let mut delivered = Vec::new();
        for frame in [10, 12, 11] {
            let header = FrameHeader { key: frame == 10, hevc: false, yuv444: false, width: 640, height: 480, host_us: frame };
            let body = [frame as u8; 12];
            let shards = encoder.encode_frame_parts(frame, &header.to_bytes(), &body, wire::SHARD_HDR + 12, 50, 1);
            // Recover one missing data shard with parity; frame 12 must ACK before 11 arrives.
            for i in [0, if frame == 10 { 2 } else { 1 }] {
                rx.push(&shards[i], now, &mut delivered, |a| acks.push(a), &mut |_| {});
            }
            if frame == 12 {
                assert_eq!(acks[1].frame, 12);
                assert_eq!(acks[1].prev_mask, 0b10);
                assert_eq!(delivered.len(), 1);
            }
        }
        assert!(acks[0].recovered);
        assert_eq!(acks[2].prev_mask, 1);
        assert_eq!(delivered.iter().map(|d| d.frame).collect::<Vec<_>>(), [10, 11, 12]);
        for d in delivered {
            assert_eq!(d.header.host_us, d.frame);
            assert_eq!(&d.data[..], &[d.frame as u8; 12]);
        }
    }
}
