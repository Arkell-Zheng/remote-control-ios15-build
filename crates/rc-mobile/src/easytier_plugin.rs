//! A room is opt-in. Only the app-private, verified plugin at the fixed install path is loaded.
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    pub n: String,
    pub s: String,
    pub p: Vec<String>,
}

pub fn decode_room(code: &str) -> Result<Room> {
    ensure!(code.len() <= 512, "room code too long");
    let body = code.strip_prefix("rcet1:").ok_or_else(|| anyhow::anyhow!("invalid room prefix"))?;
    // Canonical unpadded base64url; no permissive padding or tail bits.
    let (mut bits, mut acc) = (0u8, 0u16);
    let mut bytes = Vec::with_capacity(body.len() * 3 / 4);
    for c in body.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52, b'-' => 62, b'_' => 63,
            _ => anyhow::bail!("invalid room encoding"),
        };
        acc = acc << 6 | u16::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    ensure!(bits < 6 && acc == 0, "invalid room encoding");
    let room: Room = serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("invalid room data"))?;
    ensure!(!room.n.trim().is_empty() && !room.s.is_empty() && !room.p.is_empty(), "incomplete room");
    for peer in &room.p {
        let (scheme, addr) = peer.split_once("://").ok_or_else(|| anyhow::anyhow!("invalid room peer"))?;
        ensure!(matches!(scheme, "tcp" | "udp") && !addr.contains(['/', '?', '#', '@']) && !addr.chars().any(char::is_whitespace), "invalid room peer");
        let (host, port) = addr.rsplit_once(':').ok_or_else(|| anyhow::anyhow!("missing peer port"))?;
        ensure!(!host.is_empty() && port.parse::<u16>().is_ok_and(|p| p != 0), "invalid room peer");
    }
    Ok(room)
}

#[cfg(target_os = "android")]
mod native {
    use super::*;
    use std::{ffi::{CStr, CString, c_char}, os::unix::{ffi::OsStrExt, fs::MetadataExt}, sync::OnceLock};
    type Start = unsafe extern "C" fn(*const c_char) -> i32;
    type Stop = unsafe extern "C" fn() -> i32;
    type Status = unsafe extern "C" fn() -> *mut c_char;
    type Free = unsafe extern "C" fn(*mut c_char);
    pub struct Api { start: Start, stop: Stop, forward: Start, status: Status, free: Free }
    // One process-lifetime reference, including an unusable ABI. Never unload running Rust.
    static API: OnceLock<Option<(u64, Api)>> = OnceLock::new();

    impl Api {
        pub fn load(path: &Path) -> Result<&'static Self> {
            let cpath = CString::new(path.as_os_str().as_bytes())?;
            let meta = path.symlink_metadata()?;
            ensure!(meta.is_file() && meta.mode() & 0o222 == 0, "plugin missing or writable");
            let inode = meta.ino();
            API.get_or_init(|| unsafe {
                let handle = libc::dlopen(cpath.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
                if handle.is_null() { return None; }
                macro_rules! symbol {
                    ($name:expr, $ty:ty) => {{
                        let p = libc::dlsym(handle, $name.as_ptr());
                        if p.is_null() { return None; }
                        std::mem::transmute::<*mut libc::c_void, $ty>(p)
                    }}
                }
                Some((inode, Api {
                    start: symbol!(c"rc_et_start", Start), stop: symbol!(c"rc_et_stop", Stop),
                    forward: symbol!(c"rc_et_ensure_forward", Start),
                    status: symbol!(c"rc_et_status_json", Status), free: symbol!(c"rc_et_free_string", Free),
                }))
            }).as_ref().filter(|(id, _)| *id == inode).map(|(_, api)| api)
                .ok_or_else(|| anyhow::anyhow!("plugin load or ABI failure; restart after reinstall"))
        }

        pub fn start(&self, cfg: &str, target: &str) -> Result<u16> {
            let cfg = CString::new(cfg)?;
            let hostname = CString::new(target)?;
            let r = unsafe { (self.start)(cfg.as_ptr()) };
            ensure!(r == 0, "plugin start failed ({r})");
            let port = unsafe { (self.forward)(hostname.as_ptr()) };
            ensure!((1..=65535).contains(&port), "plugin forward failed");
            let status = unsafe { (self.status)() };
            ensure!(!status.is_null(), "plugin status unavailable");
            let running = unsafe {
                let json = serde_json::from_slice::<serde_json::Value>(CStr::from_ptr(status).to_bytes());
                (self.free)(status);
                json.ok().and_then(|v| v["running"].as_bool())
            };
            ensure!(running == Some(true), "plugin is not running");
            Ok(port as u16)
        }

        pub fn stop(&self) -> Result<()> {
            let r = unsafe { (self.stop)() };
            ensure!(r == 0, "plugin stop failed ({r})");
            Ok(())
        }
    }
}
#[cfg(target_os = "android")]
pub use native::Api;

#[cfg(not(target_os = "android"))]
pub struct Api;
#[cfg(not(target_os = "android"))]
impl Api {
    pub fn load(_: &Path) -> Result<&'static Self> { anyhow::bail!("Android plugin unavailable") }
    pub fn start(&self, _: &str, _: &str) -> Result<u16> { anyhow::bail!("Android plugin unavailable") }
    pub fn stop(&self) -> Result<()> { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_room_code_only() {
        let code = "rcet1:eyJuIjoiYSIsInMiOiJiIiwicCI6WyJ0Y3A6Ly94OjEiXX0";
        assert_eq!(decode_room(code).unwrap().p, ["tcp://x:1"]);
        for bad in [format!("{code}="), format!("{code}A"), "rc1:x".into(), format!("rcet1:{}", "x".repeat(507))] {
            assert!(decode_room(&bad).is_err());
        }
    }
}
