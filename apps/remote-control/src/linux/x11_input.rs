//! XTEST is used only after explicit local control approval. Release only
//! events pressed through this session, including on an error or a disconnect.
use std::collections::BTreeSet;

use anyhow::{Context, Result, bail, ensure};
use x11rb::{
    connection::Connection,
    protocol::{
        xkb::{self, ConnectionExt as _},
        xproto::{self, ConnectionExt as _},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

use crate::input::Event;

pub(super) enum Delivery {
    Applied,
    Rejected(&'static str),
}

const XK_CAPS_LOCK: u32 = 0xffe5;
const XK_NUM_LOCK: u32 = 0xff7f;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct XkbLockMap {
    pub(super) caps_mod: u8,
    pub(super) num_mod: u8,
}

pub(super) fn resolve_lock_mods(
    min_keycode: u8,
    keysyms_per_keycode: u8,
    keysyms: &[u32],
    mod_keycodes: &[u8],
    keycodes_per_modifier: u8,
) -> XkbLockMap {
    let cols = usize::from(keysyms_per_keycode);
    let kpm = usize::from(keycodes_per_modifier);
    if cols == 0 || kpm == 0 {
        return XkbLockMap::default();
    }
    let mut map = XkbLockMap::default();
    for m in 0..8usize {
        let Some(slice) = mod_keycodes.get(m * kpm..(m + 1) * kpm) else {
            break;
        };
        for &kc in slice {
            if kc == 0 || kc < min_keycode {
                continue;
            }
            let idx = usize::from(kc - min_keycode);
            let Some(syms) = keysyms.get(idx * cols..(idx + 1) * cols) else {
                continue;
            };
            if syms.contains(&XK_CAPS_LOCK) {
                map.caps_mod |= 1u8 << m;
            }
            if syms.contains(&XK_NUM_LOCK) {
                map.num_mod |= 1u8 << m;
            }
        }
    }
    map
}

impl XkbLockMap {
    pub(super) fn probe(conn: &RustConnection) -> Result<Self> {
        let setup = conn.setup();
        let first = setup.min_keycode;
        let kmap = conn.get_keyboard_mapping(first, setup.max_keycode - first + 1)?.reply()?;
        let mmap = conn.get_modifier_mapping()?.reply()?;
        Ok(resolve_lock_mods(
            first,
            kmap.keysyms_per_keycode,
            &kmap.keysyms,
            &mmap.keycodes,
            mmap.keycodes_per_modifier(),
        ))
    }

    pub(super) fn supported_mask(self) -> u8 {
        u8::from(self.caps_mod != 0) | (u8::from(self.num_mod != 0) << 1)
    }

    pub(super) fn read_state(self, conn: &RustConnection) -> Result<(u8, u8)> {
        let valid = self.supported_mask();
        if valid == 0 {
            return Ok((0, 0));
        }
        let locked = u16::from(conn.xkb_get_state(xkb::ID::USE_CORE_KBD.into())?.reply()?.locked_mods) as u8;
        let mut mask = 0u8;
        if self.caps_mod != 0 && (locked & self.caps_mod) != 0 {
            mask |= 1;
        }
        if self.num_mod != 0 && (locked & self.num_mod) != 0 {
            mask |= 2;
        }
        Ok((valid, mask))
    }

    pub(super) fn apply_state(self, conn: &RustConnection, valid: u8, mask: u8) -> Result<()> {
        let mut affect = 0u8;
        let mut values = 0u8;
        if (valid & 1) != 0 && self.caps_mod != 0 {
            affect |= self.caps_mod;
            if (mask & 1) != 0 {
                values |= self.caps_mod;
            }
        }
        if (valid & 2) != 0 && self.num_mod != 0 {
            affect |= self.num_mod;
            if (mask & 2) != 0 {
                values |= self.num_mod;
            }
        }
        if affect != 0 {
            conn.xkb_latch_lock_state(
                xkb::ID::USE_CORE_KBD.into(),
                xproto::ModMask::from(affect),
                xproto::ModMask::from(values),
                false,
                xkb::Group::M1,
                xproto::ModMask::default(),
                false,
                0,
            )?
            .check()?;
        }
        Ok(())
    }
}

pub(super) struct Controls<'a> {
    conn: &'a RustConnection,
    root: u32,
    held: BTreeSet<(u8, u8)>,
    wheel: [f64; 2],
    magnify_rem: f64,
    magnify_ctrl: Option<u8>,
    buttons: usize,
    locks: XkbLockMap,
}

impl<'a> Controls<'a> {
    pub fn new(conn: &'a RustConnection, root: u32) -> Result<Self> {
        conn.xtest_get_version(2, 2)?.reply().context("XTEST not available")?;
        ensure!(conn.xkb_use_extension(1, 0)?.reply()?.supported, "XKB 1.0 required");
        let buttons = conn.get_pointer_mapping()?.reply()?.map.len();
        let locks = XkbLockMap::probe(conn).unwrap_or_default();
        Ok(Self { conn, root, held: BTreeSet::new(), wheel: [0.0; 2], magnify_rem: 0.0, magnify_ctrl: None, buttons, locks })
    }

    pub fn lock_keys_supported(&self) -> u8 {
        self.locks.supported_mask()
    }

    pub fn sync_lock_keys(&self, valid: u8, mask: u8) -> Result<()> {
        self.locks.apply_state(self.conn, valid, mask)
    }

    fn press(&mut self, kind: u8, code: u8, down: bool) -> Result<()> {
        let entry = (kind, code);
        if !down && !self.held.contains(&entry) {
            return Ok(());
        }
        // For key and button events the X11 release opcode follows press.
        self.conn.xtest_fake_input(kind + u8::from(!down), code, 0, 0, 0, 0, 0)?.check()?;
        if down { self.held.insert(entry); } else { self.held.remove(&entry); }
        Ok(())
    }

    fn release(&mut self) -> Result<()> {
        let mut result = Ok(());
        for (kind, code) in self.held.clone() {
            // Try all releases even after a failure. Never acknowledge a
            // permission barrier when a key or button could still be down.
            result = result.and(self.press(kind, code, false));
        }
        self.wheel = [0.0; 2];
        self.magnify_rem = 0.0;
        self.magnify_ctrl = None;
        result
    }

    pub fn pause(&mut self) -> Result<()> {
        self.release()?;
        // A response behind the releases, not merely a flush: a local prompt
        // must not appear while the peer can still hold a key or button.
        self.conn.get_input_focus()?.reply()?;
        Ok(())
    }

    // A missing symbol/layout is a rejected request, not a lost connection.
    // Validate the complete string before the first XTEST request.
    fn text_keys(&self, events: &[Event]) -> Result<Option<Vec<(u8, Option<u8>)>>> {
        let state = self.conn.xkb_get_state(xkb::ID::USE_CORE_KBD.into())?.reply()?;
        if state.group != xkb::Group::M1 || (u16::from(state.mods) & !u16::from(xproto::ModMask::M2)) != 0 {
            return Ok(None);
        }
        let setup = self.conn.setup();
        let first = setup.min_keycode;
        let map = self.conn.get_keyboard_mapping(first, setup.max_keycode - first + 1)?.reply()?;
        let cols = usize::from(map.keysyms_per_keycode);
        if cols < 2 {
            return Ok(None);
        }
        let shift = map.keysyms.chunks_exact(cols).position(|syms| syms[0] == 0xffe1)
            .map(|i| first + i as u8);
        let keys = events.iter().map(|event| {
            let Event::Text { keysym } = event else { return None };
            let (code, shifted) = map.keysyms.chunks_exact(cols).enumerate().find_map(|(i, syms)| {
                syms[..2].iter().position(|v| v == keysym)
                    .map(|level| (first + i as u8, level == 1))
            })?;
            Some((code, if shifted { Some(shift?) } else { None }))
        }).collect();
        Ok(keys)
    }

    pub fn dispatch(&mut self, events: &[Event], mut allowed: impl FnMut() -> Result<()>) -> Result<Delivery> {
        use xproto::{BUTTON_PRESS_EVENT as BUTTON, KEY_PRESS_EVENT as KEY, MOTION_NOTIFY_EVENT as MOTION};
        if matches!(events.first(), Some(Event::Text { .. })) {
            allowed()?;
            let Some(keys) = self.text_keys(events)? else {
                return Ok(Delivery::Rejected("Text rejected: check X11 keyboard layout, Caps Lock and modifier keys."));
            };
            for (code, shift) in keys {
                allowed()?;
                if let Some(modifier) = shift { self.press(KEY, modifier, true)?; }
                self.press(KEY, code, true)?;
                self.press(KEY, code, false)?;
                if let Some(modifier) = shift { self.press(KEY, modifier, false)?; }
            }
            return Ok(Delivery::Applied);
        }
        for &event in events {
            allowed()?;
            match event {
                Event::Key { code, down } => {
                    let setup = self.conn.setup();
                    let Some(keycode) = code.checked_add(8).and_then(|k| u8::try_from(k).ok())
                        .filter(|k| (setup.min_keycode..=setup.max_keycode).contains(k)) else {
                        return Ok(Delivery::Rejected("Unsupported physical key on this X11 display."));
                    };
                    if self.magnify_ctrl == Some(keycode) {
                        self.magnify_ctrl = None;
                    }
                    self.press(KEY, keycode, down)?;
                }
                Event::Button { code, down } => {
                    let button = match code {
                        0x110 => 1, 0x111 => 3, 0x112 => 2, 0x113 => 8, 0x114 => 9,
                        _ => return Ok(Delivery::Rejected("Unknown mouse button.")),
                    };
                    if usize::from(button) > self.buttons {
                        return Ok(Delivery::Rejected("Mouse button unavailable on this X11 display."));
                    }
                    self.press(BUTTON, button, down)?;
                }
                Event::Move { x, y } => {
                    self.conn.xtest_fake_input(MOTION, 0, 0, self.root, x.round() as i16, y.round() as i16, 0)?.check()?;
                }
                Event::Relative { dx, dy } => {
                    self.conn.xtest_fake_input(MOTION, 1, 0, self.root, dx as i16, dy as i16, 0)?.check()?;
                }
                Event::Axis { x, y } => {
                    for (axis, delta, negative, positive) in [(0, x, 6, 7), (1, y, 4, 5)] {
                        if delta != 0.0 && usize::from(positive) > self.buttons {
                            return Ok(Delivery::Rejected("Wheel axis unavailable on this X11 display."));
                        }
                        self.wheel[axis] += delta;
                        while self.wheel[axis].abs() >= 1.0 {
                            allowed()?;
                            let dir = self.wheel[axis].signum();
                            let button = if dir < 0.0 { negative } else { positive };
                            self.press(BUTTON, button, true)?;
                            self.press(BUTTON, button, false)?;
                            self.wheel[axis] -= dir;
                        }
                    }
                }
                Event::Magnify { phase, delta } => {
                    use crate::proto::{MAGNIFY_BEGAN, MAGNIFY_CANCELLED, MAGNIFY_ENDED};
                    if phase == MAGNIFY_BEGAN {
                        self.magnify_rem = 0.0;
                    }
                    if delta != 0 {
                        if 5 > self.buttons {
                            return Ok(Delivery::Rejected("Wheel axis unavailable on this X11 display."));
                        }
                        self.magnify_rem += f64::from(delta) / 1000.0;
                        while self.magnify_rem.abs() >= 1.0 {
                            allowed()?;
                            if self.magnify_ctrl.is_none() {
                                let setup = self.conn.setup();
                                let lctrl = 37u8; // KEY_LEFTCTRL (29) + 8
                                let rctrl = 105u8; // KEY_RIGHTCTRL (97) + 8
                                if (setup.min_keycode..=setup.max_keycode).contains(&lctrl)
                                    && !self.held.contains(&(KEY, lctrl))
                                    && !self.held.contains(&(KEY, rctrl))
                                {
                                    self.press(KEY, lctrl, true)?;
                                    self.magnify_ctrl = Some(lctrl);
                                }
                            }
                            let dir = self.magnify_rem.signum();
                            let button = if dir > 0.0 { 4 } else { 5 };
                            self.press(BUTTON, button, true)?;
                            self.press(BUTTON, button, false)?;
                            self.magnify_rem -= dir;
                        }
                    }
                    if matches!(phase, MAGNIFY_ENDED | MAGNIFY_CANCELLED) {
                        self.magnify_rem = 0.0;
                        if let Some(kc) = self.magnify_ctrl.take() {
                            self.press(KEY, kc, false)?;
                        }
                    }
                }
                Event::ReleaseAll => self.release()?,
                Event::Text { .. } => bail!("mixed input packet"),
            }
        }
        Ok(Delivery::Applied)
    }
}

impl Drop for Controls<'_> {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_lock_mods_uses_modifier_mapping_not_fixed_mod2() {
        // Keycodes 8..=11, 2 keysyms per keycode: 9 = CapsLock, 10 = NumLock.
        let keysyms = vec![0, 0, XK_CAPS_LOCK, 0, XK_NUM_LOCK, 0, 0, 0];
        // 8 modifiers, 2 keycodes per modifier: Lock(1)=9, Mod3(5)=10.
        let mut mods = vec![0u8; 16];
        mods[1 * 2] = 9;
        mods[5 * 2] = 10;
        let map = resolve_lock_mods(8, 2, &keysyms, &mods, 2);
        assert_eq!(map, XkbLockMap { caps_mod: 1 << 1, num_mod: 1 << 5 });
        assert_eq!(map.supported_mask(), 0x03);

        // Without NumLock bound to any modifier, only CapsLock is advertised.
        mods[5 * 2] = 0;
        let caps_only = resolve_lock_mods(8, 2, &keysyms, &mods, 2);
        assert_eq!(caps_only, XkbLockMap { caps_mod: 1 << 1, num_mod: 0 });
        assert_eq!(caps_only.supported_mask(), 0x01);
    }
}
