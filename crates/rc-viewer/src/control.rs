//! Control-stream wire encoding. Queue scheduling and takeover policy stay with the endpoint.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_tap_uses_the_mouse_input_route_but_its_reply_does_not() {
        let up = Msg::MouseButton { button: 0, down: false };
        assert!(is_common_input(&up));
        assert_eq!(up.encode(), [0, 0, 0, 3, 3, 0, 0]);
        assert!(is_common_input(&Msg::ImeTapUp { seq: 1 }));
        assert!(!is_common_input(&Msg::ImeTarget { seq: 1, field: 0 }));
    }
}
