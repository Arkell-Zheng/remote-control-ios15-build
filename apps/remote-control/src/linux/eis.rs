//! Pure-Rust EIS (Emulated Input Server) client via `reis` for Wayland
//! RemoteDesktop portal v2+ (`ConnectToEIS`).
//!
//! Replaces D-Bus `NotifyPointer*` / `NotifyKeyboard*` with direct Unix socket
//! input injection, cutting per-event round-trips and handling fractional
//! display scaling via EIS regions.

use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use reis::{
    ei,
    enumflags2::BitFlags,
    event::{self, DeviceCapability, EiEvent},
};

use super::capture::Area;

fn wanted_caps() -> BitFlags<DeviceCapability> {
    DeviceCapability::Pointer
        | DeviceCapability::PointerAbsolute
        | DeviceCapability::Keyboard
        | DeviceCapability::Button
        | DeviceCapability::Scroll
}

struct DeviceState {
    dev: event::Device,
    resumed: bool,
    emulating: bool,
}

pub(super) struct Client {
    conn: event::Connection,
    events: reis::tokio::EiConvertEventStream,
    devices: Vec<DeviceState>,
    sequence: u32,
    origin: Instant,
    stream_mapping_id: Option<String>,
    stream_pos: Option<(i32, i32)>,
    stream_size: Option<(u32, u32)>,
}

impl Drop for Client {
    fn drop(&mut self) {
        let serial = self.conn.serial();
        for d in &mut self.devices {
            if d.emulating {
                d.dev.device().stop_emulating(serial);
                d.emulating = false;
            }
        }
        let _ = self.conn.flush();
    }
}

impl Client {
    pub(super) async fn connect(
        fd: OwnedFd,
        stream_mapping_id: Option<&str>,
        stream_pos: Option<(i32, i32)>,
        stream_size: Option<(u32, u32)>,
    ) -> Result<Self> {
        let stream = UnixStream::from(fd);
        let ctx = ei::Context::new(stream).context("EIS context")?;
        let (conn, events) = tokio::time::timeout(
            Duration::from_secs(5),
            ctx.handshake_tokio("remote-control", ei::handshake::ContextType::Sender),
        )
        .await
        .context("EIS handshake timed out")??;

        let mut client = Self {
            conn,
            events,
            devices: Vec::new(),
            sequence: 0,
            origin: Instant::now(),
            stream_mapping_id: stream_mapping_id.map(ToOwned::to_owned),
            stream_pos,
            stream_size,
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while !client.ready() {
                client.pump().await?;
            }
            Ok::<_, anyhow::Error>(())
        })
        .await
        .context("EIS device setup timed out")??;
        Ok(client)
    }

    fn ready(&self) -> bool {
        let has_abs = self
            .devices
            .iter()
            .any(|d| d.resumed && d.dev.has_capability(DeviceCapability::PointerAbsolute));
        let has_kbd = self
            .devices
            .iter()
            .any(|d| d.resumed && d.dev.has_capability(DeviceCapability::Keyboard));
        has_abs && has_kbd
    }

    pub(super) async fn pump(&mut self) -> Result<()> {
        match self.events.next().await {
            None => bail!("EIS session disconnected"),
            Some(Err(e)) => Err(e.into()),
            Some(Ok(ev)) => self.handle(ev),
        }
    }

    fn handle(&mut self, ev: EiEvent) -> Result<()> {
        match ev {
            EiEvent::Disconnected(d) => {
                bail!("EIS disconnected ({:?}): {}", d.reason, d.explanation.as_deref().unwrap_or(""));
            }
            EiEvent::SeatAdded(s) => {
                s.seat.bind_capabilities(wanted_caps());
                self.conn.flush().context("EIS flush bind")?;
            }
            EiEvent::DeviceAdded(d) => {
                if d.device.device().version() >= 3 {
                    d.device.device().ready();
                    self.conn.flush().context("EIS flush device ready")?;
                }
                self.devices.push(DeviceState { dev: d.device, resumed: false, emulating: false });
            }
            EiEvent::DeviceRemoved(d) => {
                self.devices.retain(|x| x.dev != d.device);
            }
            EiEvent::DeviceResumed(d) => {
                if let Some(x) = self.devices.iter_mut().find(|x| x.dev == d.device) {
                    x.resumed = true;
                }
            }
            EiEvent::DevicePaused(d) => {
                if let Some(x) = self.devices.iter_mut().find(|x| x.dev == d.device) {
                    x.resumed = false;
                    x.emulating = false;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn find_device(&self, cap: DeviceCapability) -> Option<usize> {
        self.devices.iter().position(|d| d.resumed && d.dev.has_capability(cap))
    }

    fn ensure_emulating(&mut self, idx: usize) -> &event::Device {
        let d = &mut self.devices[idx];
        if !d.emulating {
            self.sequence = self.sequence.wrapping_add(1);
            d.dev.device().start_emulating(self.conn.serial(), self.sequence);
            d.emulating = true;
        }
        &d.dev
    }

    fn frame(&self, dev: &event::Device) {
        dev.device().frame(self.conn.serial(), self.origin.elapsed().as_micros() as u64);
        let _ = self.conn.flush();
    }

    pub(super) fn region_summary(&self) -> String {
        let Some(idx) = self.find_device(DeviceCapability::PointerAbsolute) else {
            return "none".into();
        };
        let Some(r) = select_region(
            self.devices[idx].dev.regions(),
            self.stream_mapping_id.as_deref(),
            self.stream_pos,
            self.stream_size,
        ) else {
            return format!("fallback({:?})", self.stream_size);
        };
        format!("({},{}) {}x{}", r.x, r.y, r.width, r.height)
    }

    pub(super) fn motion_absolute(&mut self, area: Area, x: f64, y: f64) -> Result<()> {
        let idx = self.find_device(DeviceCapability::PointerAbsolute).context("no resumed EIS absolute pointer")?;
        let target = select_region(
            self.devices[idx].dev.regions(),
            self.stream_mapping_id.as_deref(),
            self.stream_pos,
            self.stream_size,
        )
        .map(|r| (r.x, r.y, r.width, r.height))
        .or_else(|| self.stream_size.map(|(w, h)| (0, 0, w, h)))
        .context("missing EIS pointer region")?;
        let (rx, ry, rw, rh) = target;
        ensure!(rw > 0 && rh > 0, "empty EIS pointer region");
        let (lx, ly) = area.logical(x, y, (rw, rh));
        let dev = self.ensure_emulating(idx).clone();
        let ptr = dev.interface::<ei::PointerAbsolute>().context("missing ei_pointer_absolute")?;
        ptr.motion_absolute((f64::from(rx) + lx) as f32, (f64::from(ry) + ly) as f32);
        self.frame(&dev);
        Ok(())
    }

    pub(super) fn region(&self) -> Option<(i32, i32, u32, u32)> {
        let idx = self.find_device(DeviceCapability::PointerAbsolute)?;
        let r = select_region(
            self.devices[idx].dev.regions(),
            self.stream_mapping_id.as_deref(),
            self.stream_pos,
            self.stream_size,
        )?;
        Some((r.x as i32, r.y as i32, r.width, r.height))
    }

    /// Moves the pointer to global compositor-logical coordinates without
    /// applying physical-to-logical `Area::logical` rescaling (used by agent GUI).
    pub(super) fn motion_absolute_logical(&mut self, gx: f64, gy: f64) -> Result<()> {
        let idx = self.find_device(DeviceCapability::PointerAbsolute).context("no resumed EIS absolute pointer")?;
        let regions = self.devices[idx].dev.regions();
        let target = regions
            .iter()
            .find(|r| {
                let x0 = f64::from(r.x);
                let y0 = f64::from(r.y);
                gx >= x0 && gx < x0 + f64::from(r.width) && gy >= y0 && gy < y0 + f64::from(r.height)
            })
            .or_else(|| {
                select_region(
                    regions,
                    self.stream_mapping_id.as_deref(),
                    self.stream_pos,
                    self.stream_size,
                )
            })
            .map(|r| (r.x, r.y, r.width, r.height))
            .or_else(|| self.stream_size.map(|(w, h)| (0, 0, w, h)))
            .context("missing EIS pointer region")?;
        let (rx, ry, rw, rh) = target;
        ensure!(rw > 0 && rh > 0, "empty EIS pointer region");
        let cx = gx.clamp(f64::from(rx), f64::from(rx) + f64::from(rw - 1));
        let cy = gy.clamp(f64::from(ry), f64::from(ry) + f64::from(rh - 1));
        let dev = self.ensure_emulating(idx).clone();
        let ptr = dev.interface::<ei::PointerAbsolute>().context("missing ei_pointer_absolute")?;
        ptr.motion_absolute(cx as f32, cy as f32);
        self.frame(&dev);
        Ok(())
    }

    pub(super) fn motion_relative(&mut self, dx: f64, dy: f64) {
        let Some(idx) = self.find_device(DeviceCapability::Pointer) else { return };
        let dev = self.ensure_emulating(idx).clone();
        if let Some(ptr) = dev.interface::<ei::Pointer>() {
            ptr.motion_relative(dx as f32, dy as f32);
            self.frame(&dev);
        }
    }

    pub(super) fn button(&mut self, code: u32, down: bool) {
        let idx = self
            .devices
            .iter()
            .position(|d| {
                d.resumed
                    && d.dev.has_capability(DeviceCapability::PointerAbsolute)
                    && d.dev.has_capability(DeviceCapability::Button)
            })
            .or_else(|| self.find_device(DeviceCapability::Button));
        let Some(idx) = idx else { return };
        let dev = self.ensure_emulating(idx).clone();
        if let Some(btn) = dev.interface::<ei::Button>() {
            let state = if down { ei::button::ButtonState::Press } else { ei::button::ButtonState::Released };
            btn.button(code, state);
            self.frame(&dev);
        }
    }

    pub(super) fn scroll_discrete(&mut self, dx_120: i32, dy_120: i32) {
        if dx_120 == 0 && dy_120 == 0 {
            return;
        }
        let idx = self
            .devices
            .iter()
            .position(|d| {
                d.resumed
                    && d.dev.has_capability(DeviceCapability::PointerAbsolute)
                    && d.dev.has_capability(DeviceCapability::Scroll)
            })
            .or_else(|| self.find_device(DeviceCapability::Scroll));
        let Some(idx) = idx else { return };
        let dev = self.ensure_emulating(idx).clone();
        if let Some(scroll) = dev.interface::<ei::Scroll>() {
            scroll.scroll_discrete(dx_120, dy_120);
            self.frame(&dev);
        }
    }

    pub(super) fn key(&mut self, code: u32, down: bool) {
        let Some(idx) = self.find_device(DeviceCapability::Keyboard) else { return };
        let dev = self.ensure_emulating(idx).clone();
        if let Some(kbd) = dev.interface::<ei::Keyboard>() {
            let state = if down { ei::keyboard::KeyState::Press } else { ei::keyboard::KeyState::Released };
            kbd.key(code, state);
            self.frame(&dev);
        }
    }

    pub(super) fn text_ascii(&mut self, keysym: u32) {
        let Some((code, shift)) = ascii_to_evdev(keysym) else { return };
        const KEY_LEFTSHIFT: u32 = 42;
        if shift { self.key(KEY_LEFTSHIFT, true); }
        self.key(code, true);
        self.key(code, false);
        if shift { self.key(KEY_LEFTSHIFT, false); }
    }
}

fn select_region<'a>(
    regions: &'a [event::Region],
    mapping_id: Option<&str>,
    pos: Option<(i32, i32)>,
    size: Option<(u32, u32)>,
) -> Option<&'a event::Region> {
    if let Some(id) = mapping_id
        && let Some(r) = regions.iter().find(|r| r.mapping_id.as_deref() == Some(id))
    {
        return Some(r);
    }
    if let (Some((px, py)), Some((sw, sh))) = (pos, size)
        && let (Ok(px), Ok(py)) = (u32::try_from(px), u32::try_from(py))
        && let Some(r) = regions.iter().find(|r| r.x == px && r.y == py && r.width == sw && r.height == sh)
    {
        return Some(r);
    }
    if regions.len() == 1 {
        return regions.first();
    }
    None
}

/// US-layout evdev `(keycode, shift)` mapping for printable ASCII `0x20..=0x7e`.
fn ascii_to_evdev(keysym: u32) -> Option<(u32, bool)> {
    let b = u8::try_from(keysym).ok()?;
    let pair = match b {
        b' ' => (57, false),
        b'a' => (30, false), b'A' => (30, true),
        b'b' => (48, false), b'B' => (48, true),
        b'c' => (46, false), b'C' => (46, true),
        b'd' => (32, false), b'D' => (32, true),
        b'e' => (18, false), b'E' => (18, true),
        b'f' => (33, false), b'F' => (33, true),
        b'g' => (34, false), b'G' => (34, true),
        b'h' => (35, false), b'H' => (35, true),
        b'i' => (23, false), b'I' => (23, true),
        b'j' => (36, false), b'J' => (36, true),
        b'k' => (37, false), b'K' => (37, true),
        b'l' => (38, false), b'L' => (38, true),
        b'm' => (50, false), b'M' => (50, true),
        b'n' => (49, false), b'N' => (49, true),
        b'o' => (24, false), b'O' => (24, true),
        b'p' => (25, false), b'P' => (25, true),
        b'q' => (16, false), b'Q' => (16, true),
        b'r' => (19, false), b'R' => (19, true),
        b's' => (31, false), b'S' => (31, true),
        b't' => (20, false), b'T' => (20, true),
        b'u' => (22, false), b'U' => (22, true),
        b'v' => (47, false), b'V' => (47, true),
        b'w' => (17, false), b'W' => (17, true),
        b'x' => (45, false), b'X' => (45, true),
        b'y' => (21, false), b'Y' => (21, true),
        b'z' => (44, false), b'Z' => (44, true),
        b'1' => (2, false),  b'!' => (2, true),
        b'2' => (3, false),  b'@' => (3, true),
        b'3' => (4, false),  b'#' => (4, true),
        b'4' => (5, false),  b'$' => (5, true),
        b'5' => (6, false),  b'%' => (6, true),
        b'6' => (7, false),  b'^' => (7, true),
        b'7' => (8, false),  b'&' => (8, true),
        b'8' => (9, false),  b'*' => (9, true),
        b'9' => (10, false), b'(' => (10, true),
        b'0' => (11, false), b')' => (11, true),
        b'-' => (12, false), b'_' => (12, true),
        b'=' => (13, false), b'+' => (13, true),
        b'[' => (26, false), b'{' => (26, true),
        b']' => (27, false), b'}' => (27, true),
        b'\\' => (43, false), b'|' => (43, true),
        b';' => (39, false), b':' => (39, true),
        b'\'' => (40, false), b'"' => (40, true),
        b'`' => (41, false), b'~' => (41, true),
        b',' => (51, false), b'<' => (51, true),
        b'.' => (52, false), b'>' => (52, true),
        b'/' => (53, false), b'?' => (53, true),
        _ => return None,
    };
    Some(pair)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn select_region_prefers_mapping_id_then_geometry_then_single() {
        let regs = [
            event::Region { x: 0, y: 0, width: 1536, height: 960, scale: 1.0, mapping_id: Some("a".into()) },
            event::Region { x: 1536, y: 0, width: 1920, height: 1080, scale: 1.0, mapping_id: Some("b".into()) },
        ];
        assert_eq!(select_region(&regs, Some("b"), Some((0, 0)), Some((1536, 960))).map(|r| r.x), Some(1536));
        assert_eq!(select_region(&regs, None, Some((1536, 0)), Some((1920, 1080))).map(|r| r.x), Some(1536));
        assert!(select_region(&regs, None, None, None).is_none());
        assert_eq!(select_region(&regs[..1], None, None, None).map(|r| r.x), Some(0));
    }

    #[test]
    fn ascii_to_evdev_covers_all_printable_ascii() {
        for b in 0x20u32..=0x7e {
            assert!(ascii_to_evdev(b).is_some(), "missing mapping for {b:#x}");
        }
        assert!(ascii_to_evdev(0x1f).is_none());
        assert!(ascii_to_evdev(0x7f).is_none());
    }
}
