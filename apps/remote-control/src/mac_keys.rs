//! Shortcuts of a Mac host that a viewer offers in a menu: those its own
//! system would keep for itself (⌘Tab, Spotlight, Mission Control…) and
//! those a PC keyboard user would not know how to type. The scan codes are
//! what a PC keyboard sends; the Mac host maps Ctrl to ⌘, Win to ⌃ and Alt
//! to ⌥ (`mac/inject.rs`), so the same keys work typed or sent from a menu.

use crate::i18n::tr;

const CTRL: u16 = 0x1D;
const WIN: u16 = 0xE05B;
const ALT: u16 = 0x38;
const SHIFT: u16 = 0x2A;

/// Force Quit (⌥⌘Esc) on a PC keyboard. A viewer's Ctrl+Alt+Del (Ctrl+Alt+End
/// in the Windows viewer) sends it too: a Mac host takes it as Force Quit.
pub const FORCE_QUIT_PC: &str = "Ctrl+Alt+Esc";

pub struct Shortcut {
    zh: &'static str,
    en: &'static str,
    /// As a Mac writes it.
    #[cfg_attr(windows, allow(dead_code))]
    pub mac: &'static str,
    /// The same keys on a PC keyboard.
    pub pc: &'static str,
    /// Pressed in order, let go in reverse.
    pub scans: &'static [u16],
}

impl Shortcut {
    /// Display only: the host shortcut's transmitted chord never changes.
    #[allow(dead_code)]
    pub fn pc_hint(&self, swap_ctrl_cmd: bool) -> std::borrow::Cow<'static, str> {
        if !swap_ctrl_cmd {
            for (prefix, replacement) in [("Ctrl+", "Win+"), ("Win+", "Ctrl+")] {
                if let Some(rest) = self.pc.strip_prefix(prefix) {
                    return format!("{replacement}{rest}").into();
                }
            }
        }
        self.pc.into()
    }

    pub fn label(&self) -> &'static str {
        tr(self.zh, self.en)
    }
}

pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut { zh: "切换应用", en: "Switch apps", mac: "⌘Tab", pc: "Ctrl+Tab", scans: &[CTRL, 0x0F] },
    Shortcut { zh: "聚焦搜索", en: "Spotlight", mac: "⌘Space", pc: "Ctrl+Space", scans: &[CTRL, 0x39] },
    Shortcut { zh: "调度中心", en: "Mission Control", mac: "⌃↑", pc: "Win+↑", scans: &[WIN, 0xE048] },
    Shortcut { zh: "应用窗口", en: "App windows", mac: "⌃↓", pc: "Win+↓", scans: &[WIN, 0xE050] },
    Shortcut { zh: "左边的桌面", en: "Desktop on the left", mac: "⌃←", pc: "Win+←", scans: &[WIN, 0xE04B] },
    Shortcut { zh: "右边的桌面", en: "Desktop on the right", mac: "⌃→", pc: "Win+→", scans: &[WIN, 0xE04D] },
    Shortcut { zh: "切换输入法", en: "Input source", mac: "⌃Space", pc: "Win+Space", scans: &[WIN, 0x39] },
    Shortcut { zh: "截屏与录屏", en: "Screenshot", mac: "⇧⌘5", pc: "Ctrl+Shift+5", scans: &[SHIFT, CTRL, 0x06] },
    Shortcut { zh: "强制退出应用", en: "Force Quit", mac: "⌥⌘Esc", pc: FORCE_QUIT_PC, scans: &[ALT, CTRL, 0x01] },
];

/// Which PC key is which Mac key (`mac/inject.rs`), in words: the Windows
/// UI font has no Mac key symbols.
pub fn key_map_for(swap_ctrl_cmd: bool) -> [(&'static str, &'static str); 5] {
    [
        ("Ctrl", if swap_ctrl_cmd { "Command" } else { "Control" }),
        ("Win", if swap_ctrl_cmd { "Control" } else { "Command" }),
        ("Alt", "Option"),
        ("Backspace", "Delete"),
        ("Delete", tr("向前删除", "Forward Delete")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pc_hints_change_without_rewriting_the_chord() {
        let app = &SHORTCUTS[0];
        assert_eq!(app.pc_hint(true), "Ctrl+Tab");
        assert_eq!(app.pc_hint(false), "Win+Tab");
        assert_eq!(app.scans, &[0x1D, 0x0F]);
        assert_eq!(SHORTCUTS[2].pc_hint(false), "Ctrl+↑");
        assert_eq!(key_map_for(false)[0], ("Ctrl", "Control"));
    }

    #[test]
    fn every_shortcut_lets_go_of_what_it_pressed() {
        for s in SHORTCUTS {
            assert!(s.scans.len() >= 2, "{}", s.en);
            let mut seen = std::collections::HashSet::new();
            assert!(s.scans.iter().all(|k| seen.insert(*k)), "{}", s.en);
            assert!(s.pc.split('+').count() == s.scans.len(), "{}", s.en);
        }
    }
}
