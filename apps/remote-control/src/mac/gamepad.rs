//! macOS: no virtual Xbox controller on the Mac (ViGEmBus is Windows only),
//! so the host reports the driver as missing. The viewer side forwards local
//! physical gamepads via the shared `gamepad_viewer` (`gilrs`).

#![allow(dead_code)]

use anyhow::{Result, bail};
use tokio::sync::mpsc;

use crate::proto::{GamepadState, Msg};

pub use crate::gamepad_viewer::GamepadViewer;

pub fn is_driver_installing() -> bool {
    false
}

pub fn last_driver_error() -> Option<String> {
    None
}

pub fn driver_installed() -> bool {
    false
}

pub async fn install_driver() -> Result<()> {
    bail!("{}", crate::i18n::tr("Mac 不支持虚拟手柄", "Virtual gamepads are not supported on macOS"))
}

pub async fn uninstall_driver() -> Result<()> {
    bail!("{}", crate::i18n::tr("Mac 不支持虚拟手柄", "Virtual gamepads are not supported on macOS"))
}

pub struct GamepadHost;

impl GamepadHost {
    pub fn new(_rumble_tx: mpsc::UnboundedSender<Msg>) -> Self {
        GamepadHost
    }

    pub fn reset_driver_notice(&mut self) {}

    pub fn active_slot_count(&self) -> usize {
        0
    }

    pub fn apply(&mut self, _state: GamepadState) {}

    pub fn release_all(&mut self) {}
}
