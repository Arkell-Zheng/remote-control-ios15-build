//! Platform-independent physical gamepad viewer (`gilrs`), shared by Windows and macOS.
//!
//! Polls local physical gamepads via `gilrs` at ~125 Hz only while the viewer
//! window is focused and the host is ready, normalizes axes/triggers with a ±5%
//! stick deadzone, emits change-triggered `Msg::GamepadState` snapshots (0 traffic
//! when idle), and plays incoming `Msg::GamepadRumble` feedback via force-feedback.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Replay, Repeat, Ticks};
use gilrs::{Axis, Button, GamepadId, Gilrs};

use crate::log;
use crate::proto::{
    GP_A, GP_B, GP_BACK, GP_DPAD_DOWN, GP_DPAD_LEFT, GP_DPAD_RIGHT, GP_DPAD_UP, GP_GUIDE, GP_LB,
    GP_LTHUMB, GP_RB, GP_RTHUMB, GP_START, GP_X, GP_Y, GamepadState, MAX_GAMEPAD_SLOTS, Msg,
};
use crate::view::CtrlTx;

/// Symmetric stick deadzone (±5%).
pub const STICK_DEADZONE: f32 = 0.05;

/// Viewer gamepad polling interval (~125 Hz) while focused with a connected gamepad.
const POLL_INTERVAL: Duration = Duration::from_millis(8);

/// Slow backoff interval when unfocused or no physical gamepad is connected.
const IDLE_POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Brief grace before unplugging virtual controllers on focus loss while sibling
/// display windows exist, absorbing cross-process focus transitions.
const SIBLING_UNFOCUS_GRACE: Duration = Duration::from_millis(80);

enum ViewerCmd {
    Rumble(u8, u8, u8),
    Stop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FocusDecision {
    Forward { force_resync: bool },
    Hold,
    Release,
    Idle,
}

#[derive(Default)]
struct FocusGate {
    active: bool,
    lost_since: Option<Instant>,
    last_epoch: u64,
}

impl FocusGate {
    fn step(
        &mut self,
        focused: bool,
        host_ready: bool,
        has_siblings: bool,
        resync_epoch: u64,
        now: Instant,
    ) -> FocusDecision {
        if focused && host_ready {
            self.lost_since = None;
            let force_resync = self.active && resync_epoch != self.last_epoch;
            self.last_epoch = resync_epoch;
            self.active = true;
            return FocusDecision::Forward { force_resync };
        }
        if !self.active {
            self.lost_since = None;
            self.last_epoch = resync_epoch;
            return FocusDecision::Idle;
        }
        if !host_ready || !has_siblings {
            self.active = false;
            self.lost_since = None;
            self.last_epoch = resync_epoch;
            return FocusDecision::Release;
        }
        let since = *self.lost_since.get_or_insert(now);
        if now.duration_since(since) >= SIBLING_UNFOCUS_GRACE {
            self.active = false;
            self.lost_since = None;
            self.last_epoch = resync_epoch;
            FocusDecision::Release
        } else {
            FocusDecision::Hold
        }
    }
}

// ---------------------------------------------------------------------------
// Axis / trigger / button normalization helpers
// ---------------------------------------------------------------------------

/// Normalizes a stick axis in `[-1.0, 1.0]` to XInput `i16` (`-32768..=32767`)
/// with a symmetric ±5% deadzone and smooth rescaling outside the deadzone.
pub fn normalize_axis(raw: f32) -> i16 {
    if !raw.is_finite() {
        return 0;
    }
    let clamped = raw.clamp(-1.0, 1.0);
    let abs = clamped.abs();
    if abs < STICK_DEADZONE {
        return 0;
    }
    let scaled = ((abs - STICK_DEADZONE) / (1.0 - STICK_DEADZONE)).clamp(0.0, 1.0);
    let signed = scaled.copysign(clamped);
    if signed >= 0.0 {
        (signed * 32767.0).round().clamp(0.0, 32767.0) as i16
    } else {
        (signed * 32768.0).round().clamp(-32768.0, 0.0) as i16
    }
}

/// Normalizes a trigger value in `[0.0, 1.0]` to XInput `u8` (`0..=255`).
pub fn normalize_trigger(raw: f32) -> u8 {
    if !raw.is_finite() {
        return 0;
    }
    (raw.clamp(0.0, 1.0) * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Maps a single `gilrs::Button` to its XInput `GP_*` bitmask bit (or `0` if unmapped).
pub fn map_button_bit(btn: Button) -> u16 {
    match btn {
        Button::DPadUp => GP_DPAD_UP,
        Button::DPadDown => GP_DPAD_DOWN,
        Button::DPadLeft => GP_DPAD_LEFT,
        Button::DPadRight => GP_DPAD_RIGHT,
        Button::Start => GP_START,
        Button::Select => GP_BACK,
        Button::LeftThumb => GP_LTHUMB,
        Button::RightThumb => GP_RTHUMB,
        Button::LeftTrigger => GP_LB,
        Button::RightTrigger => GP_RB,
        Button::Mode => GP_GUIDE,
        Button::South => GP_A,
        Button::East => GP_B,
        Button::West => GP_X,
        Button::North => GP_Y,
        _ => 0,
    }
}

/// Builds an XInput `GP_*` button bitmask from an iterator of pressed `gilrs::Button`s.
pub fn buttons_from_iter(buttons: impl IntoIterator<Item = Button>) -> u16 {
    buttons.into_iter().fold(0u16, |mask, b| mask | map_button_bit(b))
}

const MAPPED_BUTTONS: [Button; 15] = [
    Button::DPadUp,
    Button::DPadDown,
    Button::DPadLeft,
    Button::DPadRight,
    Button::Start,
    Button::Select,
    Button::LeftThumb,
    Button::RightThumb,
    Button::LeftTrigger,
    Button::RightTrigger,
    Button::Mode,
    Button::South,
    Button::East,
    Button::West,
    Button::North,
];

// ---------------------------------------------------------------------------
// Viewer-side physical gamepad poller (`gilrs`)
// ---------------------------------------------------------------------------

/// Polls physical gamepads on the viewer and forwards changes as `Msg::GamepadState`.
pub struct GamepadViewer {
    stop: Arc<AtomicBool>,
    rumble_tx: std::sync::mpsc::Sender<ViewerCmd>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl GamepadViewer {
    /// Starts the background gamepad polling thread (~125 Hz, active only while `focused` and `host_ready` are true).
    #[cfg(not(windows))]
    pub fn start(ctrl_tx: CtrlTx, focused: Arc<AtomicBool>, host_ready: Arc<AtomicBool>) -> Self {
        Self::start_with_focus(ctrl_tx, host_ready, move || crate::window::gamepad_focus_state(&focused))
    }

    /// The polling thread must not resolve its own unbound thread-local primary.
    #[cfg(windows)]
    pub fn start_with_window(
        ctrl_tx: CtrlTx,
        focused: Arc<AtomicBool>,
        host_ready: Arc<AtomicBool>,
        window: crate::window::ViewerWindowHandle,
    ) -> Self {
        Self::start_with_focus(ctrl_tx, host_ready, Self::window_focus(window, focused))
    }

    #[cfg(windows)]
    pub(crate) fn window_focus(
        window: crate::window::ViewerWindowHandle,
        focused: Arc<AtomicBool>,
    ) -> impl Fn() -> (bool, bool, u64) {
        move || window.with(|| crate::window::gamepad_focus_state(&focused))
    }

    fn start_with_focus(
        ctrl_tx: CtrlTx,
        host_ready: Arc<AtomicBool>,
        focus: impl Fn() -> (bool, bool, u64) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let (rumble_tx, rumble_rx) = std::sync::mpsc::channel::<ViewerCmd>();
        let stop_bg = stop.clone();

        let thread = std::thread::Builder::new()
            .name("gamepad-poll".into())
            .spawn(crate::session_log::worker(move || {
                Self::poll_loop(ctrl_tx, focus, host_ready, stop_bg, rumble_rx);
            }))
            .inspect_err(|e| log!("gamepad-viewer: cannot start poll thread ({e}); forwarding disabled"))
            .ok();

        Self {
            stop,
            rumble_tx,
            thread,
        }
    }

    /// Forwards an incoming `Msg::GamepadRumble` from the host to the local physical gamepad.
    pub fn rumble(&self, slot: u8, large_motor: u8, small_motor: u8) {
        let _ = self.rumble_tx.send(ViewerCmd::Rumble(slot, large_motor, small_motor));
    }

    pub(crate) fn stop_inner(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.rumble_tx.send(ViewerCmd::Stop);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }

    fn poll_loop(
        ctrl_tx: CtrlTx,
        focus: impl Fn() -> (bool, bool, u64),
        host_ready: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
        rumble_rx: std::sync::mpsc::Receiver<ViewerCmd>,
    ) {
        let mut gilrs = match Gilrs::new() {
            Ok(g) => g,
            Err(e) => {
                log!("gamepad-viewer: gilrs init failed ({e}); physical gamepad forwarding disabled");
                return;
            }
        };

        let mut slots: [Option<GamepadId>; MAX_GAMEPAD_SLOTS] = [None; MAX_GAMEPAD_SLOTS];
        let mut last_sent: [Option<GamepadState>; MAX_GAMEPAD_SLOTS] = [None; MAX_GAMEPAD_SLOTS];
        let mut active_effects: [Option<Effect>; MAX_GAMEPAD_SLOTS] = [None, None, None, None];
        let mut connected_ids: Vec<GamepadId> = Vec::with_capacity(MAX_GAMEPAD_SLOTS);
        let mut pending_rumble: Option<(u8, u8, u8)> = None;
        let mut sent_any_active = false;
        let mut focus_gate = FocusGate::default();

        let wait_next = |dur: Duration, pending: &mut Option<(u8, u8, u8)>| {
            if let Ok(ViewerCmd::Rumble(slot, large, small)) = rumble_rx.recv_timeout(dur) {
                *pending = Some((slot, large, small));
            }
        };

        while !stop.load(Ordering::Acquire) {
            // Drain all pending gilrs events to keep internal state fresh.
            while gilrs.next_event().is_some() {}

            // 1. Remove disconnected gamepads from slots.
            for slot_idx in 0..MAX_GAMEPAD_SLOTS {
                if let Some(gid) = slots[slot_idx]
                    && !gilrs.gamepad(gid).is_connected()
                {
                    log!("gamepad-viewer: slot {slot_idx} disconnected");
                    slots[slot_idx] = None;
                    last_sent[slot_idx] = None;
                    active_effects[slot_idx] = None;
                }
            }

            // 2. Assign newly connected gamepads to free slots (reusing buffer).
            connected_ids.clear();
            connected_ids.extend(
                gilrs
                    .gamepads()
                    .filter(|(_, gp)| gp.is_connected())
                    .map(|(id, _)| id),
            );
            for &gid in &connected_ids {
                if slots.contains(&Some(gid)) {
                    continue;
                }
                if let Some(free_idx) = slots.iter().position(|s| s.is_none()) {
                    let name = gilrs.gamepad(gid).name().to_string();
                    log!("gamepad-viewer: assigned '{name}' to slot {free_idx}");
                    slots[free_idx] = Some(gid);
                }
            }

            let mut active_mask = 0u8;
            for (i, s) in slots.iter().enumerate() {
                if s.is_some() {
                    active_mask |= 1u8 << i;
                }
            }

            // Back off cleanly when no gamepad is connected (skip focus/detached queries).
            if active_mask == 0 && !sent_any_active {
                pending_rumble = None;
                while let Ok(cmd) = rumble_rx.try_recv() {
                    if matches!(cmd, ViewerCmd::Stop) {
                        break;
                    }
                }
                wait_next(IDLE_POLL_INTERVAL, &mut pending_rumble);
                continue;
            }

            let (is_focused, has_siblings, resync_epoch) = focus();
            let decision = focus_gate.step(
                is_focused,
                host_ready.load(Ordering::Acquire),
                has_siblings,
                resync_epoch,
                Instant::now(),
            );
            let allow_rumble = matches!(decision, FocusDecision::Forward { .. });

            // 3. Process incoming rumble commands.
            let mut apply_rumble = |slot: u8, large_motor: u8, small_motor: u8| {
                let idx = slot as usize;
                if idx >= MAX_GAMEPAD_SLOTS {
                    return;
                }
                // Stop previous effect on this slot.
                active_effects[idx] = None;
                if !allow_rumble || (large_motor == 0 && small_motor == 0) {
                    return;
                }
                if let Some(gid) = slots[idx]
                    && gilrs.gamepad(gid).is_ff_supported()
                {
                    active_effects[idx] = start_rumble_effect(&mut gilrs, gid, large_motor, small_motor);
                }
            };
            if let Some((slot, large_motor, small_motor)) = pending_rumble.take() {
                apply_rumble(slot, large_motor, small_motor);
            }
            while let Ok(cmd) = rumble_rx.try_recv() {
                match cmd {
                    ViewerCmd::Rumble(slot, large_motor, small_motor) => {
                        apply_rumble(slot, large_motor, small_motor);
                    }
                    ViewerCmd::Stop => break,
                }
            }

            // 4. Gate forwarding on window-group focus and host gamepad capability.
            match decision {
                FocusDecision::Release => {
                    for eff in &mut active_effects {
                        *eff = None;
                    }
                    if sent_any_active {
                        let _ = ctrl_tx.send(Msg::GamepadState(GamepadState::default()));
                        last_sent = [None; MAX_GAMEPAD_SLOTS];
                        sent_any_active = false;
                    }
                    wait_next(IDLE_POLL_INTERVAL, &mut pending_rumble);
                    continue;
                }
                FocusDecision::Idle => {
                    wait_next(IDLE_POLL_INTERVAL, &mut pending_rumble);
                    continue;
                }
                FocusDecision::Hold => {
                    wait_next(POLL_INTERVAL, &mut pending_rumble);
                    continue;
                }
                FocusDecision::Forward { force_resync } => {
                    if force_resync {
                        last_sent = [None; MAX_GAMEPAD_SLOTS];
                    }
                }
            }

            // 5. Emit change-triggered state snapshots.
            if active_mask == 0 {
                if sent_any_active {
                    let _ = ctrl_tx.send(Msg::GamepadState(GamepadState::default()));
                    last_sent = [None; MAX_GAMEPAD_SLOTS];
                    sent_any_active = false;
                }
                wait_next(IDLE_POLL_INTERVAL, &mut pending_rumble);
            } else {
                for slot_idx in 0..MAX_GAMEPAD_SLOTS {
                    let Some(gid) = slots[slot_idx] else {
                        continue;
                    };
                    let state = read_gamepad_state(&gilrs.gamepad(gid), slot_idx as u8, active_mask);
                    if last_sent[slot_idx] != Some(state) {
                        let _ = ctrl_tx.send(Msg::GamepadState(state));
                        last_sent[slot_idx] = Some(state);
                        sent_any_active = true;
                    }
                }
                wait_next(POLL_INTERVAL, &mut pending_rumble);
            }
        }

        // Clean shutdown: stop rumble and clear any active virtual controllers on host.
        drop(active_effects);
        if sent_any_active {
            let _ = ctrl_tx.send(Msg::GamepadState(GamepadState::default()));
        }
    }
}

impl Drop for GamepadViewer {
    fn drop(&mut self) {
        self.stop_inner();
    }
}

fn read_gamepad_state(gp: &gilrs::Gamepad<'_>, slot: u8, active_mask: u8) -> GamepadState {
    let buttons = buttons_from_iter(
        MAPPED_BUTTONS
            .iter()
            .copied()
            .filter(|&b| gp.is_pressed(b)),
    );

    let lt_raw = gp
        .button_data(Button::LeftTrigger2)
        .map(|d| d.value())
        .filter(|&v| v > 0.0)
        .unwrap_or_else(|| {
            let z = gp.value(Axis::LeftZ);
            if z > 0.0 { z } else { 0.0 }
        });
    let rt_raw = gp
        .button_data(Button::RightTrigger2)
        .map(|d| d.value())
        .filter(|&v| v > 0.0)
        .unwrap_or_else(|| {
            let z = gp.value(Axis::RightZ);
            if z > 0.0 { z } else { 0.0 }
        });

    GamepadState {
        slot,
        active_mask,
        buttons,
        lt: normalize_trigger(lt_raw),
        rt: normalize_trigger(rt_raw),
        lx: normalize_axis(gp.value(Axis::LeftStickX)),
        ly: normalize_axis(gp.value(Axis::LeftStickY)),
        rx: normalize_axis(gp.value(Axis::RightStickX)),
        ry: normalize_axis(gp.value(Axis::RightStickY)),
    }
}

fn start_rumble_effect(
    gilrs: &mut Gilrs,
    gid: GamepadId,
    large_motor: u8,
    small_motor: u8,
) -> Option<Effect> {
    let duration = Ticks::from_ms(1000);
    let mut builder = EffectBuilder::new();
    if large_motor > 0 {
        builder.add_effect(BaseEffect {
            kind: BaseEffectType::Strong {
                magnitude: u16::from(large_motor) * 257,
            },
            scheduling: Replay {
                play_for: duration,
                ..Default::default()
            },
            envelope: Default::default(),
        });
    }
    if small_motor > 0 {
        builder.add_effect(BaseEffect {
            kind: BaseEffectType::Weak {
                magnitude: u16::from(small_motor) * 257,
            },
            scheduling: Replay {
                play_for: duration,
                ..Default::default()
            },
            envelope: Default::default(),
        });
    }
    let effect = builder
        .repeat(Repeat::For(duration))
        .gamepads(&[gid])
        .finish(gilrs)
        .ok()?;
    let _ = effect.play();
    Some(effect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn axis_deadzone_and_normalization() {
        // Inside ±5% deadzone -> 0
        assert_eq!(normalize_axis(0.0), 0);
        assert_eq!(normalize_axis(0.049), 0);
        assert_eq!(normalize_axis(-0.049), 0);
        assert_eq!(normalize_axis(f32::NAN), 0);
        assert_eq!(normalize_axis(f32::INFINITY), 0);

        // Full deflection -> XInput extremes
        assert_eq!(normalize_axis(1.0), 32767);
        assert_eq!(normalize_axis(1.5), 32767);
        assert_eq!(normalize_axis(-1.0), -32768);
        assert_eq!(normalize_axis(-1.5), -32768);

        // Midpoint outside deadzone (~0.525 -> ~0.5 scaled -> ~16384)
        let mid_pos = normalize_axis(0.525);
        assert!((16000..=16800).contains(&mid_pos), "mid_pos={mid_pos}");
        let mid_neg = normalize_axis(-0.525);
        assert!((-16800..=-16000).contains(&mid_neg), "mid_neg={mid_neg}");
    }

    #[test]
    fn trigger_normalization() {
        assert_eq!(normalize_trigger(0.0), 0);
        assert_eq!(normalize_trigger(-0.5), 0);
        assert_eq!(normalize_trigger(f32::NAN), 0);
        assert_eq!(normalize_trigger(0.5), 128);
        assert_eq!(normalize_trigger(1.0), 255);
        assert_eq!(normalize_trigger(1.5), 255);
    }

    #[test]
    fn button_bitmask_mapping() {
        assert_eq!(map_button_bit(Button::DPadUp), GP_DPAD_UP);
        assert_eq!(map_button_bit(Button::DPadDown), GP_DPAD_DOWN);
        assert_eq!(map_button_bit(Button::DPadLeft), GP_DPAD_LEFT);
        assert_eq!(map_button_bit(Button::DPadRight), GP_DPAD_RIGHT);
        assert_eq!(map_button_bit(Button::Start), GP_START);
        assert_eq!(map_button_bit(Button::Select), GP_BACK);
        assert_eq!(map_button_bit(Button::LeftThumb), GP_LTHUMB);
        assert_eq!(map_button_bit(Button::RightThumb), GP_RTHUMB);
        assert_eq!(map_button_bit(Button::LeftTrigger), GP_LB);
        assert_eq!(map_button_bit(Button::RightTrigger), GP_RB);
        assert_eq!(map_button_bit(Button::Mode), GP_GUIDE);
        assert_eq!(map_button_bit(Button::South), GP_A);
        assert_eq!(map_button_bit(Button::East), GP_B);
        assert_eq!(map_button_bit(Button::West), GP_X);
        assert_eq!(map_button_bit(Button::North), GP_Y);
        assert_eq!(map_button_bit(Button::Unknown), 0);

        let combo = buttons_from_iter([
            Button::South,
            Button::RightTrigger,
            Button::DPadUp,
            Button::Start,
        ]);
        assert_eq!(combo, GP_A | GP_RB | GP_DPAD_UP | GP_START);
    }

    #[test]
    fn focus_gate_absorbs_sibling_switch_resyncs_on_epoch_and_releases_after_grace() {
        let t0 = Instant::now();
        let mut gate = FocusGate::default();

        // Starts idle while unfocused.
        assert_eq!(gate.step(false, true, true, 0, t0), FocusDecision::Idle);
        // Focused + host ready -> forward without forced resync.
        assert_eq!(gate.step(true, true, true, 0, t0), FocusDecision::Forward { force_resync: false });

        // Brief focus gap with sibling windows open -> holds without unplugging.
        let t1 = t0 + Duration::from_millis(10);
        assert_eq!(gate.step(false, true, true, 0, t1), FocusDecision::Hold);
        let t2 = t0 + Duration::from_millis(30);
        assert_eq!(gate.step(true, true, true, 0, t2), FocusDecision::Forward { force_resync: false });

        // If a ReleaseAll bumped the resync epoch before sibling focus landed,
        // returning to focus forces a full snapshot resend instead of leaving
        // the host controller ghost-unplugged.
        let t3 = t2 + Duration::from_millis(10);
        assert_eq!(gate.step(false, true, true, 1, t3), FocusDecision::Hold);
        let t4 = t3 + Duration::from_millis(10);
        assert_eq!(gate.step(true, true, true, 1, t4), FocusDecision::Forward { force_resync: true });
        assert_eq!(gate.step(true, true, true, 1, t4), FocusDecision::Forward { force_resync: false });

        // Real unfocus (e.g. switched to local app or sibling crashed) releases after grace.
        let t5 = t4 + Duration::from_millis(10);
        assert_eq!(gate.step(false, true, true, 1, t5), FocusDecision::Hold);
        let t6 = t5 + SIBLING_UNFOCUS_GRACE;
        assert_eq!(gate.step(false, true, true, 1, t6), FocusDecision::Release);
        assert_eq!(gate.step(false, true, true, 1, t6 + Duration::from_millis(8)), FocusDecision::Idle);

        // Single-window mode (no siblings) releases immediately with zero grace.
        assert_eq!(gate.step(true, true, false, 1, t6), FocusDecision::Forward { force_resync: false });
        assert_eq!(gate.step(false, true, false, 1, t6), FocusDecision::Release);
    }
}
