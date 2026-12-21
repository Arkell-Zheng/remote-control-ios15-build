//! Platform-independent rows for the macOS session menus. No command is sent while building a menu.
use crate::{
    i18n::tr,
    proto::{
        AudioCfg, MonitorDesc, VDISP_KIND_AUTO, VDISP_KIND_PERSISTENT, VDRIVER_FAILED,
        VDRIVER_INSTALLED, VDRIVER_INSTALLING, VdisplaySpec, WindowDesc, dpi_steps_for,
    },
    quality::{self, Choice, Res},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Res(Res),
    Fps(u8),
    Rate(u16),
    Sharp(bool),
    Relay(bool),
    Sound(bool),
    Lossless(bool),
    Channels(u8),
    Display(usize, String),
    PopOut(String, String),
    Dpi(String, u16),
    RememberDpi,
    RememberVdisplays,
    DismissVdisplayError,
    DismissPrivacyError,
    Move(u64, String, u64),
    Create(VdisplaySpec, bool),
    CustomVdisplay,
    Close(String),
    /// Install (or retry) the virtual display driver on a Windows host.
    InstallDriver,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SliderKind {
    Viewer,
    Host,
}

#[derive(Debug)]
pub(super) enum Row {
    Option {
        title: String,
        action: Action,
        checked: bool,
        enabled: bool,
    },
    Slider {
        title: String,
        kind: SliderKind,
        value: u8,
        enabled: bool,
        muted: bool,
    },
    Group(String, Vec<Row>),
    Note(String),
    Pull,
}

fn opt(title: impl Into<String>, action: Action, checked: bool, enabled: bool) -> Row {
    Row::Option { title: title.into(), action, checked, enabled }
}

fn group(title: impl Into<String>, choices: impl IntoIterator<Item = Row>) -> Row {
    Row::Group(title.into(), choices.into_iter().collect())
}

fn auto(v: u16, unit: &str) -> String {
    if v == 0 {
        tr("自动", "Auto").into()
    } else {
        format!("{v} {unit}")
    }
}

pub(super) fn picture(c: Choice, sharp: bool, route: bool, footer: String) -> Vec<Row> {
    use Action::*;
    let mut rows = vec![
        group(
            tr("分辨率", "Resolution"),
            quality::RESOLUTIONS.map(|r| opt(r.label(), Res(r), c.res == r, true)),
        ),
        group(
            tr("帧率", "Frame Rate"),
            quality::FRAME_RATES.map(|v| opt(auto(v.into(), "fps"), Fps(v), c.fps == v, true)),
        ),
        group(
            tr("码率", "Bitrate"),
            quality::BITRATES.map(|v| opt(auto(v, "Mbps"), Rate(v), c.mbps == v, true)),
        ),
    ];
    if sharp {
        rows.push(opt(tr("文字清晰（4:4:4）", "Sharp Text (4:4:4)"), Sharp(!c.sharp), c.sharp, true));
    }
    if route {
        rows.push(opt(tr("只走中转", "Relay Only"), Relay(!c.relay_only), c.relay_only, true));
    }
    rows.push(Row::Note(footer));
    rows
}

pub(super) fn sound(
    c: AudioCfg,
    vol: u8,
    host_vol: u8,
    host_muted: bool,
    interactive: bool,
    footer: String,
) -> Vec<Row> {
    vec![
        opt(tr("声音传回本机", "Play Remote Audio"), Action::Sound(!c.enabled), c.enabled, true),
        group(
            tr("音质", "Audio Quality"),
            [
                opt(tr("标准", "Standard"), Action::Lossless(false), !c.lossless, true),
                opt(tr("无损", "Lossless"), Action::Lossless(true), c.lossless, true),
            ],
        ),
        group(
            tr("声道", "Channels"),
            [
                opt(tr("立体声", "Stereo"), Action::Channels(2), c.channels == 2, true),
                opt(tr("单声道", "Mono"), Action::Channels(1), c.channels == 1, true),
            ],
        ),
        Row::Slider {
            title: tr("传回音量", "Playback Volume").into(),
            kind: SliderKind::Viewer,
            value: vol,
            enabled: true,
            muted: !c.enabled || vol == 0,
        },
        Row::Slider {
            title: tr("对方扬声器", "Host Speakers").into(),
            kind: SliderKind::Host,
            value: host_vol,
            enabled: interactive,
            muted: host_muted || host_vol == 0,
        },
        Row::Note(footer),
    ]
}

/// What the privacy screen items depend on.
#[derive(Clone, Copy, Debug)]
pub(super) struct PrivacyState {
    pub input: bool,
    pub allowed: bool,
    pub pending: Option<bool>,
    pub on: bool,
    pub mac: bool,
    pub driver: u8,
}

/// Presentation of an existing action, never a request to the host.
pub(super) struct PrivacyStatus {
    pub title: &'static str,
    /// Why it cannot be used, or what it does (as the Windows viewer says).
    pub note: &'static str,
    pub enabled: bool,
    /// A Windows host needs its virtual display driver first: the item that installs it.
    pub install: Option<&'static str>,
}

pub(super) fn privacy_status(s: PrivacyState) -> PrivacyStatus {
    let title = match s.pending {
        Some(true) => tr("正在开启…", "Turning on…"),
        Some(false) => tr("正在关闭…", "Turning off…"),
        None => tr("隐私屏", "Privacy Screen"),
    };
    let note = if !s.allowed {
        tr("仅免确认设备（我的设备）可用", "Only auto-accept devices (My devices)")
    } else if !s.input {
        tr("只读会话不能更改隐私屏", "Privacy screen is unavailable in a read-only session")
    } else if s.on && s.mac {
        tr("断开后先锁屏再移除遮挡", "Locks the Mac before uncovering it")
    } else if s.on {
        tr("断开后自动锁屏并恢复对方显示", "Locks PC and restores display on disconnect")
    } else if s.mac {
        tr("开启后，Mac 屏幕被遮挡且本机键鼠失效", "Covers the Mac's screens and blocks its input")
    } else {
        tr("遮住对方桌面并阻止本地键鼠输入", "Covers the remote desktop and blocks local input")
    };
    PrivacyStatus { title, note, enabled: s.input && s.allowed && s.pending.is_none(), install: None }
}

/// What the "Privacy mode" switcher items depend on.
#[derive(Clone, Copy, Debug)]
pub(super) struct PrivacyModeState {
    pub mac: bool,
    pub input: bool,
    pub allowed: bool,
    pub pending: bool,
    pub on: bool,
    pub physical: bool,
    pub overlay_pref: bool,
}

/// Presentation of the "Privacy mode" switcher (Windows hosts only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PrivacyModeMenu {
    pub visible: bool,
    pub header: String,
    pub overlay_selected: bool,
    pub enabled: bool,
}

pub(super) fn privacy_mode(s: PrivacyModeState) -> PrivacyModeMenu {
    let header = if s.on {
        format!("{} · {}", tr("隐私方式", "Privacy mode"), tr("关闭隐私屏后可切换", "Turn off privacy to switch"))
    } else {
        tr("隐私方式", "Privacy mode").into()
    };
    PrivacyModeMenu {
        visible: !s.mac,
        header,
        overlay_selected: if s.on { !s.physical } else { s.overlay_pref },
        enabled: !s.mac && s.input && s.allowed && !s.on && !s.pending,
    }
}

// Cap advertised by the Windows vdisplay provider; the wire protocol has no limit field.
pub(super) const HOST_VDISPLAY_LIMIT: usize = crate::vdisplay::MAX_VIRTUAL_DISPLAYS;

pub(super) struct DisplayState<'a> {
    pub mac: bool,
    pub input: bool,
    pub current: usize,
    pub list: &'a [MonitorDesc],
    pub scale: u16,
    pub remember: bool,
    pub vdisp_mem_supported: bool,
    pub remember_vdisplays: bool,
    pub remembered_vdisplay_count: usize,
    pub privacy: bool,
    pub privacy_physical: bool,
    pub can_switch: bool,
    pub closing: &'a std::collections::HashSet<String>,
    pub driver: u8,
    pub follow: VdisplaySpec,
    pub detached: bool,
    pub can_popout: bool,
    pub opening: &'a [String],
    pub failed: &'a [String],
}

pub(super) fn displays(s: &DisplayState<'_>) -> Vec<Row> {
    let mut rows = Vec::new();
    let (mut phys, mut virt) = (0, 0);
    let mut closes = Vec::new();
    for (idx, m) in s.list.iter().enumerate() {
        let name = if m.is_virtual {
            virt += 1;
            let kind = if m.kind == VDISP_KIND_PERSISTENT {
                tr("常驻", "Pinned")
            } else if m.kind == VDISP_KIND_AUTO || m.protected {
                tr("兜底", "Fallback")
            } else {
                tr("临时", "Temp")
            };
            format!(
                "{} {} · {kind}",
                tr("虚拟屏", "Virtual Display"),
                if m.slot > 0 { m.slot as usize } else { virt },
            )
        } else {
            phys += 1;
            format!("{} {phys}", if m.primary { tr("主屏", "Primary Display") } else { tr("屏幕", "Display") })
        };
        let scale = if m.dpi_percent == 0 { String::new() } else { format!(" · {}%", m.dpi_percent) };
        let title = format!("{name} · {}×{} · {} Hz{scale}", m.width, m.height, m.hz);
        rows.push(opt(title, Action::Display(idx, m.id.clone()), idx == s.current, s.can_switch && idx != s.current));
        if m.is_virtual && m.kind != VDISP_KIND_PERSISTENT && !m.id.is_empty() {
            let pending = s.closing.contains(&m.id);
            let title = if pending { format!("{name} · {}", tr("正在关闭…", "Closing…")) } else { name };
            closes.push(opt(title, Action::Close(m.id.clone()), false, s.input && !pending && (!s.privacy || (s.can_switch && idx != s.current))));
        }
    }
    if s.list.is_empty() {
        rows.push(Row::Note(tr("暂无显示器", "No Displays Available").into()));
    }
    if !s.detached && s.can_popout && s.list.len() > 1 {
        let mut popouts = Vec::new();
        for (idx, m) in s.list.iter().enumerate() {
            if m.id.is_empty() {
                continue;
            }
            if !s.mac && s.privacy_physical && !crate::view::private_target(m, idx == s.current) {
                continue;
            }
            let label = monitor_label(s.list, idx);
            let is_opening = s.opening.iter().any(|id| id == &m.id);
            let is_failed = s.failed.iter().any(|id| id == &m.id);
            let title = if is_opening {
                format!("{label} · {}", tr("正在打开…", "Opening…"))
            } else if is_failed {
                format!("{label} · {}", tr("打开失败", "Failed to open"))
            } else {
                format!("{label} · {}×{}", m.width, m.height)
            };
            popouts.push(opt(title, Action::PopOut(m.id.clone(), label), false, !is_opening));
        }
        if !popouts.is_empty() {
            rows.push(group(tr("独立窗口打开", "Pop Out Display"), popouts));
        }
    }
    if let Some(m) = s.list.get(s.current).filter(|m| !m.id.is_empty()) {
        let steps = dpi_steps_for(m);
        if !steps.is_empty() || s.scale != 0 {
            let mut options = vec![opt(tr("还原", "Restore"), Action::Dpi(m.id.clone(), 0), s.scale == 0, s.input)];
            options.extend(steps.iter().copied().map(|d| opt(format!("{d}%"), Action::Dpi(m.id.clone(), d), d == s.scale, s.input)));
            rows.push(group(tr("显示器缩放", "Display Scale"), options));
            if !steps.is_empty() {
                rows.push(opt(tr("记住缩放", "Remember Scale"), Action::RememberDpi, s.remember, s.input));
            }
        }
    }
    if s.input {
        if s.driver == VDRIVER_INSTALLED && virt >= HOST_VDISPLAY_LIMIT {
            rows.push(Row::Note(tr("新建虚拟显示器：已达到数量上限", "Create Virtual Display: limit reached").into()));
        } else if s.driver == VDRIVER_INSTALLED {
            let f = s.follow;
            let mut choices = vec![opt(
                format!("{} ({}×{} · {} Hz)", tr("跟随本机屏幕", "Match This Display"), f.width, f.height, f.hz),
                Action::Create(f, true),
                false,
                true,
            )];
            for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (2560, 1600), (3840, 2160)] {
                let mut hz = vec![60, 120, 144, 165, 240];
                if !hz.contains(&f.hz) && (60..=240).contains(&f.hz) {
                    hz.push(f.hz);
                    hz.sort_unstable();
                }
                choices.push(group(
                    format!("{w}×{h}"),
                    hz.into_iter().map(|hz| {
                        opt(
                            format!("{hz} Hz"),
                            Action::Create(VdisplaySpec { width: w, height: h, hz, dpi_percent: f.dpi_percent }, false),
                            false,
                            true,
                        )
                    }),
                ));
            }
            choices.push(opt(tr("自定义…", "Custom…"), Action::CustomVdisplay, false, true));
            rows.push(group(tr("新建虚拟显示器", "Create Virtual Display"), choices));
        } else if !s.mac {
            // As the Windows viewer: say so, and offer to install it there (toolbar.rs, InstallDriver).
            rows.push(Row::Note(
                match s.driver {
                    VDRIVER_INSTALLING => tr("对方正在安装虚拟屏驱动…", "Installing the virtual display driver…"),
                    VDRIVER_FAILED => tr("虚拟屏驱动安装失败", "Virtual display driver install failed"),
                    _ => tr("对方未安装虚拟屏驱动", "Virtual display driver not installed"),
                }
                .into(),
            ));
            if s.driver != VDRIVER_INSTALLING {
                let title = if s.driver == VDRIVER_FAILED {
                    tr("重试安装", "Retry Install")
                } else {
                    tr("远程安装（装好后即可新建虚拟屏）", "Install Driver (to add virtual displays)")
                };
                rows.push(opt(title, Action::InstallDriver, false, true));
            }
        } else if s.driver == VDRIVER_FAILED {
            rows.push(Row::Note(tr("对方 Mac 虚拟屏不可用", "Virtual displays unavailable on this Mac").into()));
        }
        if s.driver == VDRIVER_INSTALLED {
            let mem_enabled = s.vdisp_mem_supported || s.remember_vdisplays;
            let mem_title = if !s.vdisp_mem_supported {
                format!(
                    "{}（{}）",
                    tr("连接此电脑时恢复虚拟屏", "Restore virtual displays"),
                    tr("对方尚未确认支持", "Host support unconfirmed"),
                )
            } else if s.remember_vdisplays && s.remembered_vdisplay_count > 0 {
                let n = s.remembered_vdisplay_count;
                format!(
                    "{}（{}）",
                    tr("连接此电脑时恢复虚拟屏", "Restore virtual displays"),
                    tr("已记住 {n} 块", "{n} saved").replace("{n}", &n.to_string()),
                )
            } else {
                tr("连接此电脑时恢复虚拟屏", "Restore virtual displays").into()
            };
            rows.push(opt(mem_title, Action::RememberVdisplays, s.remember_vdisplays, mem_enabled));
        }
        if !closes.is_empty() {
            rows.push(group(tr("关闭虚拟显示器", "Close Virtual Display"), closes));
        }
    }
    if s.input && s.list.len() > 1 {
        rows.push(Row::Pull);
    }
    rows
}

pub(super) fn monitor_label(displays: &[MonitorDesc], index: usize) -> String {
    let Some(m) = displays.get(index) else { return String::new() };
    if m.is_virtual {
        let n = if m.slot > 0 {
            m.slot as usize
        } else {
            displays[..=index].iter().filter(|d| d.is_virtual).count()
        };
        format!("{} {n}", tr("虚拟屏", "Virtual"))
    } else {
        let n = displays[..=index].iter().filter(|d| !d.is_virtual).count();
        format!("{} {n}", if m.primary { tr("主屏", "Primary") } else { tr("屏幕", "Display") })
    }
}

pub(super) fn pull(current: usize, displays: &[MonitorDesc], list: &[WindowDesc], revision: u64) -> Vec<Row> {
    let Some(to) = displays.get(current).filter(|m| !m.id.is_empty()) else {
        return vec![];
    };
    list.iter()
        .filter(|w| {
            w.hwnd != 0
                && usize::from(w.monitor) != current
                && usize::from(w.monitor) < displays.len()
                && (!w.title.trim().is_empty() || !w.app_name.trim().is_empty())
        })
        .take(6)
        .map(|w| {
            let app = w.app_name.trim();
            let title = w.title.trim();
            let body = if !app.is_empty() && !title.is_empty() && app != title {
                format!("{app} — {title}")
            } else if !app.is_empty() {
                app.to_owned()
            } else {
                title.to_owned()
            };
            let src = monitor_label(displays, usize::from(w.monitor));
            let label = if src.is_empty() { body } else { format!("{body} ({src})") };
            opt(label, Action::Move(w.hwnd, to.id.clone(), revision), false, true)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has(rows: &[Row], f: &impl Fn(&Action, bool, bool) -> bool) -> bool {
        rows.iter().any(|r| match r {
            Row::Option { action, checked, enabled, .. } => f(action, *checked, *enabled),
            Row::Group(_, children) => has(children, f),
            _ => false,
        })
    }

    #[test]
    fn privacy_status_disables_pending_or_unavailable_actions() {
        let ready = PrivacyState {
            input: true,
            allowed: true,
            pending: None,
            on: false,
            mac: false,
            driver: VDRIVER_INSTALLED,
        };
        for pending in [Some(true), Some(false)] {
            assert!(!privacy_status(PrivacyState { pending, ..ready }).enabled);
        }
        for s in [PrivacyState { input: false, ..ready }, PrivacyState { allowed: false, ..ready }] {
            let status = privacy_status(s);
            assert!(!status.enabled && status.install.is_none());
        }
        let status = privacy_status(ready);
        assert!(status.enabled && status.install.is_none());
        // Default Windows black-screen overlay works even without the virtual display driver.
        let missing = PrivacyState { driver: crate::proto::VDRIVER_NOT_INSTALLED, ..ready };
        let status = privacy_status(missing);
        assert!(status.enabled && status.install.is_none());
        assert!(privacy_status(PrivacyState { driver: VDRIVER_FAILED, ..ready }).install.is_none());
        assert!(privacy_status(PrivacyState { driver: VDRIVER_INSTALLING, ..ready }).install.is_none());
        // Turning it off never needs the driver; a Mac host never does.
        assert!(privacy_status(PrivacyState { on: true, ..missing }).enabled);
        let mac = privacy_status(PrivacyState { mac: true, ..missing });
        assert!(mac.enabled && mac.install.is_none());
    }

    #[test]
    fn privacy_mode_tracks_active_state_and_locks_while_on() {
        let off_overlay = PrivacyModeState {
            mac: false,
            input: true,
            allowed: true,
            pending: false,
            on: false,
            physical: false,
            overlay_pref: true,
        };
        let m = privacy_mode(off_overlay);
        assert!(m.visible && m.enabled && m.overlay_selected);
        assert!(!m.header.contains("·"));

        let off_phys = privacy_mode(PrivacyModeState { overlay_pref: false, ..off_overlay });
        assert!(off_phys.visible && off_phys.enabled && !off_phys.overlay_selected);

        // When ON, reflects actual host privacy_physical and disables switching.
        let on_phys = privacy_mode(PrivacyModeState { on: true, physical: true, overlay_pref: true, ..off_overlay });
        assert!(on_phys.visible && !on_phys.enabled && !on_phys.overlay_selected);
        assert!(on_phys.header.contains("·"));

        let on_overlay = privacy_mode(PrivacyModeState { on: true, physical: false, overlay_pref: false, ..off_overlay });
        assert!(on_overlay.visible && !on_overlay.enabled && on_overlay.overlay_selected);

        // Pending or read-only disables switching; Mac host hides the switcher.
        assert!(!privacy_mode(PrivacyModeState { pending: true, ..off_overlay }).enabled);
        assert!(!privacy_mode(PrivacyModeState { input: false, ..off_overlay }).enabled);
        let mac = privacy_mode(PrivacyModeState { mac: true, ..off_overlay });
        assert!(!mac.visible && !mac.enabled);
    }

    #[test]
    fn picture_tracks_choice_and_capabilities() {
        let c = Choice { fps: 120, ..Default::default() };
        let items = picture(c, false, false, String::new());
        assert!(has(&items, &|a, on, _| *a == Action::Fps(120) && on));
        assert!(!has(&items, &|a, _, _| matches!(a, Action::Sharp(_) | Action::Relay(_))));
        let yes = picture(c, true, true, String::new());
        assert!(has(&yes, &|a, _, _| matches!(a, Action::Sharp(true))));
        assert!(has(&yes, &|a, _, _| matches!(a, Action::Relay(true))));
    }

    #[test]
    fn display_host_range_and_read_only_gates() {
        let list = [MonitorDesc {
            id: "screen".into(),
            is_virtual: true,
            dpi_percent: 150,
            dpi_min_percent: 125,
            dpi_max_percent: 150,
            ..Default::default()
        }];
        let mut s = DisplayState {
            mac: false,
            input: true,
            current: 0,
            list: &list,
            scale: 150,
            remember: true,
            vdisp_mem_supported: true,
            remember_vdisplays: false,
            remembered_vdisplay_count: 0,
            privacy: true,
            privacy_physical: true,
            can_switch: false,
            closing: &Default::default(),
            driver: VDRIVER_INSTALLED,
            follow: Default::default(),
            detached: false,
            can_popout: false,
            opening: &[],
            failed: &[],
        };
        let rows = displays(&s);
        assert!(has(&rows, &|a, on, _| matches!(a, Action::Dpi(_, 150)) && on));
        assert!(!has(&rows, &|a, _, _| matches!(a, Action::Dpi(_, 100))));
        assert!(has(&rows, &|a, _, enabled| matches!(a, Action::Close(_)) && !enabled));
        let mac_virt = [MonitorDesc {
            id: "mac-vd".into(),
            is_virtual: true,
            dpi_percent: 100,
            dpi_min_percent: 100,
            dpi_max_percent: 200,
            dpi_two_step: true,
            ..Default::default()
        }];
        s.mac = true;
        s.list = &mac_virt;
        let mac_rows = displays(&s);
        assert!(has(&mac_rows, &|a, _, enabled| matches!(a, Action::Dpi(_, 100)) && enabled));
        assert!(has(&mac_rows, &|a, _, enabled| matches!(a, Action::Dpi(_, 200)) && enabled));
        assert!(!has(&mac_rows, &|a, _, _| matches!(a, Action::Dpi(_, 125 | 150 | 175))));
        assert!(has(&mac_rows, &|a, _, enabled| matches!(a, Action::Create(..)) && enabled));
        assert!(has(&mac_rows, &|a, _, _| matches!(a, Action::Close(_))));
        s.mac = false;
        s.list = &list;
        s.input = false;
        assert!(!has(&displays(&s), &|a, _, enabled| matches!(a, Action::Create(..) | Action::Dpi(..)) && enabled));
    }

    #[test]
    fn mirror_restores_only_and_keeps_pending_close_disabled() {
        let mut monitor = MonitorDesc { id: "mirror".into(), is_virtual: true, ..Default::default() };
        monitor.dpi_min_percent = 0;
        let state = DisplayState {
            mac: false, input: true, current: 0, list: std::slice::from_ref(&monitor),
            scale: 150, remember: true, vdisp_mem_supported: false, remember_vdisplays: false, remembered_vdisplay_count: 0,
            privacy: false, privacy_physical: false, can_switch: true,
            closing: &["mirror".to_string()].into_iter().collect(), driver: VDRIVER_INSTALLED, follow: Default::default(),
            detached: false, can_popout: false, opening: &[], failed: &[],
        };
        let rows = displays(&state);
        assert!(has(&rows, &|a, _, en| matches!(a, Action::Dpi(_, 0)) && en));
        assert!(!has(&rows, &|a, _, _| matches!(a, Action::Dpi(_, n) if *n != 0)));
        assert!(has(&rows, &|a, _, en| matches!(a, Action::Close(_)) && !en));
    }

    #[test]
    fn full_virtual_display_list_has_no_create_action() {
        let list: Vec<_> = (0..HOST_VDISPLAY_LIMIT)
            .map(|n| MonitorDesc { id: n.to_string(), is_virtual: true, ..Default::default() })
            .collect();
        let state = DisplayState {
            mac: false, input: true, current: 0, list: &list, scale: 0, remember: false,
            vdisp_mem_supported: false, remember_vdisplays: false, remembered_vdisplay_count: 0,
            privacy: true, privacy_physical: true, can_switch: false, closing: &Default::default(),
            driver: VDRIVER_INSTALLED, follow: Default::default(),
            detached: false, can_popout: false, opening: &[], failed: &[],
        };
        let rows = displays(&state);
        assert!(!has(&rows, &|a, _, en| matches!(a, Action::Create(..)) && en));
        assert!(!has(&rows, &|a, _, en| matches!(a, Action::Display(i, _) if *i != 0) && en));
    }

    #[test]
    fn a_missing_driver_can_be_installed_from_here_unless_it_is_installing() {
        let mut state = DisplayState {
            mac: false,
            input: true,
            current: 0,
            list: &[],
            scale: 0,
            remember: false,
            vdisp_mem_supported: false,
            remember_vdisplays: false,
            remembered_vdisplay_count: 0,
            privacy: false,
            privacy_physical: false,
            can_switch: true,
            closing: &Default::default(),
            driver: crate::proto::VDRIVER_NOT_INSTALLED,
            follow: Default::default(),
            detached: false,
            can_popout: false,
            opening: &[],
            failed: &[],
        };
        for (driver, install) in
            [(crate::proto::VDRIVER_NOT_INSTALLED, true), (VDRIVER_INSTALLING, false), (VDRIVER_FAILED, true)]
        {
            state.driver = driver;
            let rows = displays(&state);
            assert!(rows.iter().any(|row| matches!(row, Row::Note(_))));
            assert_eq!(has(&rows, &|a, _, enabled| *a == Action::InstallDriver && enabled), install);
            assert!(!has(&rows, &|a, _, enabled| *a != Action::InstallDriver && enabled));
        }
        // Not for a Mac host, nor when only watching.
        state.driver = crate::proto::VDRIVER_NOT_INSTALLED;
        state.mac = true;
        assert!(!has(&displays(&state), &|a, _, _| *a == Action::InstallDriver));
        state.mac = false;
        state.input = false;
        assert!(!has(&displays(&state), &|a, _, _| *a == Action::InstallDriver));
    }

    #[test]
    fn playback_does_not_require_host_input() {
        let rows = sound(Default::default(), 50, 75, false, false, String::new());
        assert!(rows.iter().any(|r| matches!(
            r,
            Row::Slider { kind: SliderKind::Viewer, value: 50, enabled: true, muted: false, .. }
        )));
        assert!(rows.iter().any(|r| matches!(
            r,
            Row::Slider { kind: SliderKind::Host, value: 75, enabled: false, muted: false, .. }
        )));
    }

    #[test]
    fn popout_submenu_tracks_opening_failed_detached_and_privacy_filter() {
        let list = [
            MonitorDesc { id: "p1".into(), primary: true, width: 1920, height: 1080, ..Default::default() },
            MonitorDesc { id: "v1".into(), is_virtual: true, slot: 1, width: 2560, height: 1440, ..Default::default() },
        ];
        let opening = vec!["p1".to_string()];
        let failed = vec!["v1".to_string()];
        let mut s = DisplayState {
            mac: false,
            input: true,
            current: 0,
            list: &list,
            scale: 0,
            remember: false,
            vdisp_mem_supported: true,
            remember_vdisplays: false,
            remembered_vdisplay_count: 0,
            privacy: false,
            privacy_physical: false,
            can_switch: true,
            closing: &Default::default(),
            driver: VDRIVER_INSTALLED,
            follow: Default::default(),
            detached: false,
            can_popout: true,
            opening: &opening,
            failed: &failed,
        };
        let rows = displays(&s);
        assert!(has(&rows, &|a, _, en| matches!(a, Action::PopOut(id, _) if id == "p1") && !en));
        assert!(has(&rows, &|a, _, en| matches!(a, Action::PopOut(id, _) if id == "v1") && en));
        assert!(has(&rows, &|a, _, en| *a == Action::CustomVdisplay && en));

        // Windows black-overlay privacy keeps physical displays popout-eligible.
        s.privacy = true;
        let overlay_rows = displays(&s);
        assert!(has(&overlay_rows, &|a, _, _| matches!(a, Action::PopOut(id, _) if id == "p1")));
        assert!(has(&overlay_rows, &|a, _, _| matches!(a, Action::PopOut(id, _) if id == "v1")));

        // Windows physical screen-off privacy filters to non-current virtual displays only.
        s.privacy_physical = true;
        let priv_rows = displays(&s);
        assert!(!has(&priv_rows, &|a, _, _| matches!(a, Action::PopOut(id, _) if id == "p1")));
        assert!(has(&priv_rows, &|a, _, _| matches!(a, Action::PopOut(id, _) if id == "v1")));

        // Detached windows hide Pop Out Display.
        s.privacy = false;
        s.privacy_physical = false;
        s.detached = true;
        assert!(!has(&displays(&s), &|a, _, _| matches!(a, Action::PopOut(..))));
    }

    #[test]
    fn window_menu_filters_its_own_screen_and_empty_titles() {
        let ds = [MonitorDesc { id: "here".into(), ..Default::default() }, MonitorDesc::default()];
        let w = |id, mon, t: &str| WindowDesc { hwnd: id, monitor: mon, title: t.into(), ..Default::default() };
        let rows = pull(0, &ds, &[w(3, 0, "same"), w(4, 1, ""), w(5, 3, "gone"), w(6, 1, "other")], 42);
        assert_eq!(rows.len(), 1);
        assert!(has(&rows, &|a, _, en| matches!(a, Action::Move(6, to, 42) if to == "here") && en));
    }
}
