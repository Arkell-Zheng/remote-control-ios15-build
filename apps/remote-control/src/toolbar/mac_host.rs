//! The title bar's Mac-specific More (`···`) menu and tooltips: Mac privacy
//! screen, Mac shortcuts, Force Quit, and key-map guide (no Ctrl+Alt+Del).
//! Display and virtual-display menus live in `monitor.rs`.
//!
//! Text stays in words ("Command", not "⌘"): Microsoft YaHei UI has no Mac
//! key symbols.

use super::*;
use crate::mac_keys::{self, SHORTCUTS};

/// Tooltips that differ from a Windows host's.
pub(super) fn tip(part: Part, look: &Look) -> Option<String> {
    match part {
        Part::Monitor if !window::detached() => {
            let (current, count) = window::monitors();
            (count > 0).then(|| {
                if is_en() {
                    format!("Display {}/{count} (switch, virtual displays, pull windows)", current + 1)
                } else {
                    format!("屏幕 {}/{count}（切屏、虚拟屏、拉窗口）", current + 1)
                }
            })
        }
        Part::More if window::detached() => {
            Some(tr("更多：Mac 快捷键、终端、指南", "More: Mac shortcuts, terminal, guide").into())
        }
        Part::More => {
            let base = tr("更多：隐私屏、锁屏、Mac 快捷键、终端", "More: privacy screen, auto-lock, Mac shortcuts, terminal");
            Some(if !look.privacy_screen {
                base.into()
            } else if is_en() {
                format!("Privacy screen ON · {base}")
            } else {
                format!("隐私屏已开启 · {base}")
            })
        }
        _ => None,
    }
}


/// ···: privacy screen, game mouse, Mac shortcuts, Force Quit, terminal, guide.
pub(super) fn more_menu_layout_with_dc(
    c: &Canvas,
    fonts: PopupFonts,
    px: &dyn Fn(i32) -> i32,
    st: &State,
    look: &Look,
    pal: &Pal,
) -> MonLayout {
    if st.more_guide {
        return guide_layout(c, fonts, px, pal, look.swap_ctrl_cmd);
    }
    if st.more_mac_keys {
        return keys_layout(c, fonts, px, pal, look.swap_ctrl_cmd);
    }
    let (f, f_xs) = (fonts.regular, fonts.tiny);
    let pad = px(6);
    let game_mouse = window::viewer_hotkeys().get(crate::hotkeys::Action::GameMouse).map(|h| h.to_string());
    let mut items: Vec<(ActionIconKind, &str, Option<&str>, MonAction)> = Vec::new();
    if look.input {
        items.push((
            ActionIconKind::GameMouse,
            tr("游戏鼠标", "Game mouse"),
            game_mouse.as_deref(),
            MonAction::MoreGameMouse,
        ));
        input_preference_rows(&mut items, look);
        items.push((ActionIconKind::SendSas, tr("Mac 快捷键", "Mac shortcuts"), Some(tr("切换应用等 ›", "App switcher… ›")), MonAction::MoreOpenMacKeys));
        items.push((ActionIconKind::ForceQuit, tr("强制退出应用", "Force Quit"), Some(force_quit_hint(look.swap_ctrl_cmd)), MonAction::MoreSendSas));
    }
    items.push((ActionIconKind::Terminal, tr("打开远程终端", "Open remote terminal"), Some("zsh"), MonAction::MoreTerminal));
    items.push((ActionIconKind::Guide, tr("使用指南", "User guide"), Some(tr("按键对应 ›", "Key map ›")), MonAction::MoreOpenGuide));

    let is_detached = window::detached();
    let mut need_w = if look.input && !is_detached { px(286) } else { px(236) };
    for (_, title, hint, _) in &items {
        let hint_w = hint.map_or(0, |h| px(16) + c.text_width(h, f_xs));
        need_w = need_w.max(pad * 2 + px(36) + c.text_width(title, f) + hint_w + px(14));
    }
    let w = need_w.min(px(340));
    let mut elems = Vec::new();
    let mut y = pad;

    // The privacy screen: as on Windows, but the Mac covers its own displays.
    if look.input && !is_detached {
        if let Some(err) = look.privacy_error.as_ref() {
            error_banner(&mut elems, px, pal, pad, w, &mut y, err);
        }
        append_privacy_card(
            c,
            fonts,
            &mut elems,
            px,
            pal,
            pad,
            w,
            &mut y,
            look,
            tr("断开后先锁屏再移除遮挡", "Locks the Mac before uncovering it"),
            tr("开启后，Mac 屏幕被遮挡且本机键鼠失效", "Covers the Mac's screens and blocks its input"),
            tr("连接此 Mac 时自动开启", "Auto-enable on connect"),
            tr("断开后自动锁屏", "Auto-lock on disconnect"),
        );
    }

    append_more_rows(c, fonts, &mut elems, px, pal, pad, w, &mut y, items);
    MonLayout { size: (w, y + pad), radius: px(12), elems }
}

fn force_quit_hint(swap: bool) -> &'static str {
    if swap { mac_keys::FORCE_QUIT_PC } else { "Win+Alt+Esc" }
}

/// ··· › Mac 快捷键: click one to send it; the keys to type it here beside it.
fn keys_layout(c: &Canvas, fonts: PopupFonts, px: &dyn Fn(i32) -> i32, pal: &Pal, swap: bool) -> MonLayout {
    let (f_sm, f_xs) = (fonts.small, fonts.tiny);
    let pad = px(6);
    let note = tr("点按发送到 Mac；右侧是本机键盘的按法", "Click to send; right: the same keys here");
    let mut need_w = px(300).max(pad * 2 + px(24) + c.text_width(note, f_xs));
    for k in SHORTCUTS {
        need_w = need_w.max(pad * 2 + px(16) + c.text_width(k.label(), f_sm) + px(24) + c.text_width(&k.pc_hint(swap), f_xs) + px(20));
    }
    let w = need_w.min(px(380));
    let mut elems = Vec::new();
    let mut y = pad;
    sub_header(&mut elems, px, pal, pad, w, &mut y, tr("Mac 快捷键", "Mac shortcuts"), MonAction::MoreBackFromMacKeys);
    section_heading(&mut elems, px, pal, pad, w, &mut y, note);
    let rh = px(30);
    for (i, k) in SHORTCUTS.iter().enumerate() {
        elems.push(MonElem::Button {
            r: rect(pad, y, w - pad, y + rh),
            radius: px(8),
            text: String::new(),
            action: MonAction::SendMacShortcut(i),
            style: BtnStyle::Row,
            active: false,
            disabled: false,
            font: MonFont::Small,
        });
        key_row(c, f_xs, &mut elems, px, pal, pad, w, y, rh, k.label(), &k.pc_hint(swap));
        y += rh;
    }
    MonLayout { size: (w, y + pad), radius: px(12), elems }
}

/// ··· › 使用指南: which key is which on the Mac, this window's shortcuts, tips.
fn guide_layout(c: &Canvas, fonts: PopupFonts, px: &dyn Fn(i32) -> i32, pal: &Pal, swap: bool) -> MonLayout {
    let (f_sm, f_xs) = (fonts.small, fonts.tiny);
    let pad = px(6);
    let map = mac_keys::key_map_for(swap);
    use crate::hotkeys::Action;
    let keys = crate::window::viewer_hotkeys();
    let label = |action| keys.get(action).map_or_else(|| tr("已禁用", "Disabled").to_owned(), |h| h.to_string());
    let force_quit = match keys.get(Action::Sas) {
        Some(h) => format!("{} {} {}", force_quit_hint(swap), tr("或", "or"), h),
        None => force_quit_hint(swap).to_owned(),
    };
    let shortcuts = [
        (tr("老板模式", "Boss mode"), label(Action::Boss)),
        (tr("全屏 / 退出全屏", "Toggle fullscreen"), label(Action::Fullscreen)),
        (tr("释放键鼠（切回本机）", "Release mouse & keyboard"), label(Action::Release)),
        (tr("切换游戏鼠标", "Toggle game mouse"), label(Action::GameMouse)),
        (tr("退出游戏鼠标", "Leave game mouse"), tr("长按 Esc", "Hold Esc").to_owned()),
        (tr("退出远程会话", "Close remote session"), label(Action::Quit)),
        (tr("切换远端显示器", "Switch remote display"), "Ctrl+Alt+Shift+←/→/1-9".to_owned()),
        (tr("强制退出应用", "Force Quit"), force_quit),
    ];
    let tips: [&str; 3] = [
        if swap { tr("复制粘贴照常按 Ctrl+C / Ctrl+V", "Copy and paste: Ctrl+C / Ctrl+V as usual") }
        else { tr("复制粘贴按 Win+C / Win+V", "Copy and paste: Win+C / Win+V") },
        tr("全屏：点击顶部白条展开工具栏，可左右拖动", "Fullscreen: click top pill to expand, drag to move"),
        tr("切回本机：窗口模式点窗外；释放后点画面恢复", "Switch back: click outside; click canvas to resume"),
    ];
    let mut need_w = px(324);
    for (label, key) in map.iter() {
        need_w = need_w.max(pad * 2 + px(16) + c.text_width(label, f_sm) + px(16) + c.text_width(key, f_xs) + px(22));
    }
    for (label, key) in &shortcuts {
        need_w = need_w.max(pad * 2 + px(16) + c.text_width(label, f_sm) + px(16) + c.text_width(key, f_xs) + px(22));
    }
    for tip in &tips {
        need_w = need_w.max(pad * 2 + px(24) + c.text_width(tip, f_xs));
    }
    let w = need_w.min(px(380));
    let mut elems = Vec::new();
    let mut y = pad;
    sub_header(&mut elems, px, pal, pad, w, &mut y, tr("使用指南", "User guide"), MonAction::MoreBackFromGuide);

    let rh = px(28);
    section_heading(&mut elems, px, pal, pad, w, &mut y, tr("按键对应（本机 → Mac）", "Keys (here → Mac)"));
    for (pc, mac) in map {
        key_row(c, f_xs, &mut elems, px, pal, pad, w, y, rh, pc, mac);
        y += rh;
    }
    y += px(4);
    elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
    y += px(8);

    section_heading(&mut elems, px, pal, pad, w, &mut y, tr("常用快捷键", "Shortcuts"));
    for (label, key) in shortcuts {
        key_row(c, f_xs, &mut elems, px, pal, pad, w, y, rh, label, &key);
        y += rh;
    }
    y += px(4);
    elems.push(MonElem::Line { l: pad + px(6), r: w - pad - px(6), y });
    y += px(8);

    elems.push(MonElem::Text {
        r: rect(pad + px(10), y, w - pad - px(10), y + px(16)),
        text: tr("操作提示", "Tips").into(),
        color: pal.text3,
        center: false,
        font: MonFont::Tiny,
    });
    y += px(18);
    for tip in tips {
        elems.push(MonElem::Text {
            r: rect(pad + px(10), y, w - pad - px(10), y + px(20)),
            text: format!("· {tip}"),
            color: pal.text2,
            center: false,
            font: MonFont::Tiny,
        });
        y += px(20);
    }
    MonLayout { size: (w, y + pad), radius: px(12), elems }
}
