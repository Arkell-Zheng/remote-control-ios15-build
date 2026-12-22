//! Linux: Wi-Fi background scans are managed by the system.

pub struct LowLatency;

impl LowLatency {
    pub fn enter() -> Self {
        LowLatency
    }
}