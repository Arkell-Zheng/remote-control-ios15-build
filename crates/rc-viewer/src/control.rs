//! Control-stream wire encoding. Queue scheduling and takeover policy stay with the endpoint.

use std::time::{Duration, Instant};

use rc_proto::proto::Msg;

/// Stale across a writer change on both desktop and mobile. Lock-key sync,
/// touch frames and releases have endpoint-specific rules.
pub fn is_common_input(m: &Msg) -> bool {
    matches!(
        m,
        Msg::MouseMove { .. }
            | Msg::MouseDelta { .. }
            | Msg::MouseButton { .. }
            | Msg::ImeTapUp { .. }
            | Msg::ImeProbe { .. }
            | Msg::Pen { .. }
            | Msg::Wheel { .. }
            | Msg::Key { .. }
            | Msg::TextInput { .. }
            | Msg::GamepadState(_)
    )
}

/// Control message paired with its enqueue-time `InputTick` timestamp (if input).
#[derive(Debug)]
pub struct StampedMsg {
    pub msg: Msg,
    pub tick_ms: Option<u32>,
}

impl StampedMsg {
    pub fn plain(msg: Msg) -> Self {
        Self { msg, tick_ms: None }
    }
}

/// Encodes a batch of stamped control messages into one wire buffer, emitting
/// `Msg::InputTick` before any stamped input message whenever its enqueue
/// timestamp changes (or after `Msg::Throttle`, which may reset `InputGuard`
/// on the host).
pub fn encode_stamped_batch(wire: &mut Vec<u8>, items: impl IntoIterator<Item = StampedMsg>) {
    let mut last_tick: Option<u32> = None;
    for item in items {
        if let Some(ms) = item.tick_ms {
            if last_tick != Some(ms) {
                Msg::InputTick { ms }.append_encoded(wire);
                last_tick = Some(ms);
            }
        } else if matches!(item.msg, Msg::Throttle { .. }) {
            last_tick = None;
        }
        item.msg.append_encoded(wire);
    }
}

#[derive(Clone, Copy)]
pub enum WheelPolicy {
    SameDirectionChecked,
    SameAxisSaturating,
}

pub struct InputCoalescer(pub WheelPolicy);

impl InputCoalescer {
    fn merge_into_new(&self, old: &Msg, new: &mut Msg) -> bool {
        match (old, new) {
            (Msg::MouseMove { .. }, Msg::MouseMove { .. }) => {}
            (Msg::MouseDelta { dx, dy }, Msg::MouseDelta { dx: x, dy: y })
                if matches!(self.0, WheelPolicy::SameDirectionChecked) =>
            {
                let (Some(nx), Some(ny)) = (dx.checked_add(*x), dy.checked_add(*y)) else { return false };
                (*x, *y) = (nx, ny);
            }
            (Msg::Wheel { delta, horizontal }, Msg::Wheel { delta: n, horizontal: h }) if horizontal == h => {
                *n = match self.0 {
                    WheelPolicy::SameDirectionChecked if delta.signum() == n.signum() => {
                        let Some(sum) = delta.checked_add(*n) else { return false };
                        sum
                    }
                    WheelPolicy::SameDirectionChecked => return false,
                    WheelPolicy::SameAxisSaturating => delta.saturating_add(*n),
                };
            }
            _ => return false,
        }
        true
    }

    pub fn merge(&self, old: &StampedMsg, new: &mut StampedMsg) -> bool {
        self.merge_into_new(&old.msg, &mut new.msg)
    }

    pub fn compact(&self, batch: &mut Vec<StampedMsg>) {
        let mut written = 0usize;
        for i in 0..batch.len() {
            let (prefix, rest) = batch.split_at_mut(i);
            if written > 0 && self.merge(&prefix[written - 1], &mut rest[0]) {
                written -= 1;
            }
            batch.swap(written, i);
            written += 1;
        }
        batch.truncate(written);
    }
}

/// Bound continuous absolute motion to 125 Hz, without delaying the first move
/// or letting a click overtake its position. Timestamps belong to the newest move.
#[derive(Default)]
pub struct MousePacer {
    last: Option<Instant>,
    pending: Option<StampedMsg>,
}

impl MousePacer {
    const INTERVAL: Duration = Duration::from_millis(8);

    pub fn deadline(&self) -> Option<Instant> {
        self.pending.as_ref().and(self.last).map(|last| last + Self::INTERVAL)
    }

    pub fn discard_stale(&mut self, accepts: impl FnOnce(Option<u32>) -> bool) {
        if self.pending.as_ref().is_some_and(|m| !accepts(m.tick_ms)) {
            self.pending = None;
        }
    }

    /// The caller has already filtered stale input and coalesced the batch.
    pub fn pace(&mut self, batch: &mut Vec<StampedMsg>, now: Instant) {
        if matches!(batch.as_slice(), [StampedMsg { msg: Msg::MouseMove { .. }, .. }]) {
            if self.last.is_some_and(|last| now < last + Self::INTERVAL) {
                self.pending = batch.pop();
                return;
            }
            self.pending = None;
        } else if let Some(pending) = self.pending.take()
            && !matches!(batch.first().map(|m| &m.msg), Some(Msg::MouseMove { .. }))
        {
            batch.insert(0, pending);
        }
        if batch.iter().any(|m| matches!(m.msg, Msg::MouseMove { .. })) {
            self.last = Some(now);
        }
    }

    pub fn flush(&mut self, now: Instant) -> Option<StampedMsg> {
        let pending = self.pending.take()?;
        self.last = Some(now);
        Some(pending)
    }
}

/// Terminal application refusals; a normal end (zero) isn't a refusal.
pub fn terminal_close_code(reason: &iroh::endpoint::ConnectionError) -> Option<u32> {
    match crate::session::classify_close(Some(reason)) {
        crate::session::CloseAction::End(Some(code)) if code != 0 => u32::try_from(code).ok(),
        _ => None,
    }
}

/// Compact in place so the writer can reuse its receive buffer. Only a run of
/// absolute moves or same-axis wheels can replace the previous event and its tick.
pub fn coalesce_input_batch(mut batch: Vec<Msg>) -> Vec<Msg> {
    if batch.len() < 2 {
        return batch;
    }
    let mut written = 0;
    let mut pending_tick = None;
    for i in 0..batch.len() {
        let (prefix, rest) = batch.split_at_mut(i);
        match (prefix[..written].last(), &mut rest[0]) {
            (_, Msg::InputTick { ms }) => {
                pending_tick = Some(*ms);
                continue;
            }
            (Some(old), next) if matches!(next, Msg::MouseMove { .. } | Msg::Wheel { .. }) => {
                // Merge into the incoming slot: its tick follows the latest event.
                if InputCoalescer(WheelPolicy::SameAxisSaturating).merge_into_new(old, next) {
                    written -= 1;
                }
            }
            _ => {}
        }
        if let Some(ms) = pending_tick.take() {
            // When the run was extended, replace its old tick with the latest.
            if matches!(prefix[..written].last(), Some(Msg::InputTick { .. })) {
                written -= 1;
            }
            prefix[written] = Msg::InputTick { ms };
            written += 1;
        }
        batch.swap(written, i);
        written += 1;
    }
    // recv_many can split a tick from the input at the start of the next batch.
    if let Some(ms) = pending_tick {
        batch[written] = Msg::InputTick { ms };
        written += 1;
    }
    batch.truncate(written);

    // Deduplicate only after the retained events have their final ticks. As in
    // encode_stamped_batch, Throttle can reset the host's input guard.
    let mut last_tick = None;
    batch.retain(|msg| match msg {
        Msg::InputTick { ms } => last_tick.replace(*ms) != Some(*ms),
        Msg::Throttle { .. } => {
            last_tick = None;
            true
        }
        _ => true,
    });
    batch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_pacer_keeps_first_and_latest_then_flushes_before_click() {
        let start = Instant::now();
        let mut pacer = MousePacer::default();
        let mut motion = |ms: u32| {
            let mut batch = vec![StampedMsg { msg: Msg::MouseMove { x: ms as u16, y: 0 }, tick_ms: Some(ms) }];
            pacer.pace(&mut batch, start + Duration::from_millis(ms.into()));
            batch
        };
        assert_eq!(motion(0).len(), 1);
        assert!(motion(1).is_empty());
        assert!(motion(3).is_empty());
        assert_eq!(pacer.deadline(), Some(start + Duration::from_millis(8)));
        let mut click = vec![StampedMsg::plain(Msg::MouseButton { button: 0, down: true })];
        pacer.pace(&mut click, start + Duration::from_millis(4));
        assert_eq!(click.len(), 2);
        assert!(matches!(click[0].msg, Msg::MouseMove { x: 3, .. }));
        assert_eq!(click[0].tick_ms, Some(3));
        assert!(matches!(click[1].msg, Msg::MouseButton { .. }));
        assert!(pacer.deadline().is_none());
    }

    #[test]
    fn mouse_pacer_timer_never_replays_a_stale_move() {
        let now = Instant::now();
        let mut pacer = MousePacer::default();
        let motion = || vec![StampedMsg::plain(Msg::MouseMove { x: 1, y: 2 })];
        pacer.pace(&mut motion(), now);
        pacer.pace(&mut motion(), now);
        pacer.discard_stale(|_| false);
        assert!(pacer.flush(now).is_none());
        pacer.pace(&mut motion(), now);
        let due = pacer.deadline().unwrap();
        assert!(matches!(pacer.flush(due).unwrap().msg, Msg::MouseMove { x: 1, y: 2 }));
        assert!(pacer.flush(due).is_none());
        let mut idle = motion();
        pacer.pace(&mut idle, due + Duration::from_millis(8));
        assert_eq!(idle.len(), 1);
    }

    #[test]
    fn ime_tap_uses_the_mouse_input_route_but_its_reply_does_not() {
        let up = Msg::MouseButton { button: 0, down: false };
        assert!(is_common_input(&up));
        assert_eq!(up.encode(), [0, 0, 0, 3, 3, 0, 0]);
        assert!(is_common_input(&Msg::ImeTapUp { seq: 1 }));
        assert!(is_common_input(&Msg::ImeProbe { seq: 1, x: 0, y: 0 }));
        assert!(!is_common_input(&Msg::ImeTarget { seq: 1, field: 0 }));
    }
}
