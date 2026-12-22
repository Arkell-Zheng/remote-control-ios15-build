//! Linux power management hooks (minimal Phase 1 stub).

use std::sync::atomic::{AtomicBool, Ordering};

pub static STAY_AWAKE: AtomicBool = AtomicBool::new(true);
static WAKE_ON_CONNECT: AtomicBool = AtomicBool::new(true);

pub fn set_wake_on_connect(on: bool) {
    WAKE_ON_CONNECT.store(on, Ordering::SeqCst);
}

pub fn wake_on_connect() -> bool {
    WAKE_ON_CONNECT.load(Ordering::SeqCst)
}

pub fn wake_display() {}

pub fn stay_awake_on_mains() {}

pub struct Awake;

impl Awake {
    pub fn enter() -> Self {
        Awake
    }
}