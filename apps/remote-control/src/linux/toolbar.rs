//! Linux viewer toolbar: custom windowed caption bar, fullscreen draggable pill
//! handle / Liquid Glass floating capsule, live stats / display / picture / audio / more
//! popovers, and No-Display modal card.

use std::{
    collections::HashSet,
    sync::Mutex,
    time::{Duration, Instant},
};

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, Sense, Shadow, Shape,
    Stroke, StrokeKind, UiBuilder, Vec2, text::LayoutJob, vec2,
};
use winit::window::Window;

use crate::{
    audio::config as audio,
    hotkeys::{Action as HotkeyAction, Hotkeys},
    i18n::{is_en, tr},
    mac_keys,
    proto::{
        DPI_SCALE_STEPS, Msg, VDISP_KIND_AUTO, VDISP_KIND_PERSISTENT, VDRIVER_FAILED,
        VDRIVER_INSTALLED, VDRIVER_INSTALLING, VDRIVER_NOT_INSTALLED,
    },
    quality::{self, BITRATES, FRAME_RATES, RESOLUTIONS},
    theme,
    vdisplay::{
        DEFAULT_HEIGHT, DEFAULT_HZ, DEFAULT_WIDTH, MAX_HZ, MAX_LONG_SIDE, MAX_SHORT_SIDE,
        MAX_VIRTUAL_DISPLAYS, MIN_HZ, MIN_LONG_SIDE, MIN_SHORT_SIDE,
    },
    window,
};

/// Windowed custom title bar height in logical points (matches Windows `CAPTION = 34`).
pub(crate) const CAPTION_H: f32 = 34.0;
const CAP_BTN_W: f32 = 46.0;
const ICON_W: f32 = 30.0;
const ICON_H_WIN: f32 = 26.0;
const ICON_H_FULL: f32 = 28.0;
const BADGE_H_WIN: f32 = 24.0;
const BADGE_H_FULL: f32 = 28.0;
const DISC_H_WIN: f32 = 24.0;
const DISC_H_FULL: f32 = 28.0;
const DISC_MIN_W_WIN: f32 = 50.0;
const DISC_MIN_W_FULL: f32 = 52.0;
const CHIP_H: f32 = 26.0;
const BAR_H: f32 = 38.0;
const BAR_FLOAT_Y: f32 = 10.0;
const BAR_TAB_W: f32 = 56.0;
const BAR_TAB_H: f32 = 4.0;
const BAR_TAB_Y: f32 = 4.0;
const BAR_TAB_HIT_W: f32 = 76.0;
const BAR_TAB_HIT_H: f32 = 18.0;
const BAR_TAB_DRAG_THRESHOLD: f32 = 8.0;
const POPUP_RADIUS: f32 = 16.0;
const POPUP_MARGIN: i8 = 14;
const BAR_ANIM_SECS: f32 = 0.22;
const POPUP_ANIM_SECS: f32 = 0.15;
const FIRST_SHOW: Duration = Duration::from_millis(1500);
const LINGER: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tone {
    #[default]
    Good,
    Fair,
    Bad,
}

#[derive(Default, Clone)]
pub struct Info {
    pub tone: Tone,
    pub badge: String,
    pub rows: Vec<(String, String)>,
    pub hold: bool,
    pub closed: Option<String>,
}

static INFO: Mutex<Option<Info>> = Mutex::new(None);

pub fn info() -> Info {
    INFO.lock().unwrap().clone().unwrap_or_default()
}

pub fn update(tone: Tone, badge: String, rows: Vec<(String, String)>, hold: bool) {
    {
        let mut g = INFO.lock().unwrap();
        let closed = g.as_ref().and_then(|i| i.closed.clone());
        *g = Some(Info { tone, badge, rows, hold, closed });
    }
    refresh();
}

pub fn closed(why: &str) {
    {
        let mut g = INFO.lock().unwrap();
        let i = g.get_or_insert_with(Info::default);
        i.tone = Tone::Bad;
        i.closed = Some(why.to_string());
    }
    refresh();
}

pub fn refresh() {
    crate::window::refresh_chrome();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Popup {
    Stats,
    Display,
    Picture,
    Audio,
    More,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DisplayView {
    List,
    Create,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VdispPreset {
    Follow,
    Custom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MoreView {
    Main,
    Privacy,
    Guide,
    MacKeys,
    Unlock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarIcon {
    Monitor,
    Quality,
    Audio,
    More,
    Fullscreen(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CapBtn {
    Min,
    Max,
    Close,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActionIcon {
    Popout,
    PullWindow,
    Close,
    GameMouse,
    SendSas,
    ForceQuit,
    Release,
    Terminal,
    Privacy,
    Guide,
}

/// Pure-Rust state machine for the fullscreen top-edge pill handle and floating capsule.
/// Click-to-expand only (never hover auto-pop); horizontal drag repositions along top edge.
#[derive(Clone, Debug)]
pub(crate) struct FullscreenPill {
    pub open: bool,
    pub center_frac: f32,
    dragging: bool,
    drag_moved: bool,
    drag_start_x: f32,
    drag_start_frac: f32,
    started: Instant,
    last_near: Instant,
}

impl FullscreenPill {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            open: false,
            center_frac: 0.5,
            dragging: false,
            drag_moved: false,
            drag_start_x: 0.0,
            drag_start_frac: 0.5,
            started: now,
            last_near: now,
        }
    }

    pub(crate) fn on_enter_fullscreen(&mut self, now: Instant) {
        self.open = true;
        self.dragging = false;
        self.drag_moved = false;
        self.started = now;
        self.last_near = now;
    }

    pub(crate) fn on_exit_fullscreen(&mut self) {
        self.open = false;
        self.dragging = false;
        self.drag_moved = false;
    }

    pub(crate) fn on_handle_press(&mut self, x: f32) {
        self.dragging = true;
        self.drag_moved = false;
        self.drag_start_x = x;
        self.drag_start_frac = self.center_frac;
    }

    pub(crate) fn on_handle_drag(&mut self, x: f32, screen_w: f32) {
        if !self.dragging || screen_w <= 1.0 {
            return;
        }
        let dx = x - self.drag_start_x;
        if !self.drag_moved && dx.abs() >= BAR_TAB_DRAG_THRESHOLD {
            self.drag_moved = true;
        }
        if self.drag_moved {
            self.center_frac = (self.drag_start_frac + dx / screen_w).clamp(0.08, 0.92);
        }
    }

    /// Returns `true` if the release was a click (expanding the floating capsule).
    pub(crate) fn on_handle_release(&mut self, now: Instant) -> bool {
        if !self.dragging {
            return false;
        }
        let clicked = !self.drag_moved;
        self.dragging = false;
        self.drag_moved = false;
        if clicked {
            self.open = true;
            self.last_near = now;
        }
        clicked
    }

    pub(crate) fn on_canvas_click(&mut self, held: bool, now: Instant) {
        if self.open && !held {
            self.open = false;
            self.started = now.checked_sub(FIRST_SHOW).unwrap_or(now);
            self.last_near = now.checked_sub(LINGER).unwrap_or(now);
        }
    }

    /// Updates auto-hide timer. Returns the next deadline to wake if the bar will auto-hide.
    pub(crate) fn tick(&mut self, now: Instant, pointer_near: bool, held: bool) -> Option<Instant> {
        if held {
            self.open = true;
            self.last_near = now;
            return None;
        }
        if !self.open {
            return None;
        }
        if pointer_near {
            self.last_near = now;
            return None;
        }
        let first_end = self.started + FIRST_SHOW;
        let linger_end = self.last_near + LINGER;
        let hide_at = first_end.max(linger_end);
        if now >= hide_at {
            self.open = false;
            None
        } else {
            Some(hide_at)
        }
    }

    pub(crate) fn handle_hit_rect(&self, screen_w: f32) -> Rect {
        let cx = (self.center_frac * screen_w)
            .clamp(BAR_TAB_HIT_W * 0.5, (screen_w - BAR_TAB_HIT_W * 0.5).max(BAR_TAB_HIT_W * 0.5));
        Rect::from_min_size(Pos2::new(cx - BAR_TAB_HIT_W * 0.5, 0.0), Vec2::new(BAR_TAB_HIT_W, BAR_TAB_HIT_H))
    }

    pub(crate) fn bar_origin_x(&self, screen_w: f32, bar_w: f32) -> f32 {
        let half = bar_w * 0.5;
        let margin = 12.0;
        let min_cx = (half + margin).min(screen_w * 0.5);
        let max_cx = (screen_w - half - margin).max(min_cx);
        let cx = (self.center_frac * screen_w).clamp(min_cx, max_cx);
        (cx - half).max(0.0)
    }
}

/// Logical-point rounded rectangle eligible for the Liquid Glass backdrop pass.
#[derive(Clone, Copy, Debug)]
pub(crate) struct GlassRect {
    pub rect: Rect,
    pub corner_radius: f32,
    pub alpha: f32,
}

#[derive(Default, Clone, Copy, Debug)]
pub(crate) struct ToolbarOutput {
    pub start_drag: bool,
    pub toggle_fullscreen: bool,
    pub toggle_game_mouse: bool,
    pub release_input: bool,
    pub close_window: bool,
    pub minimize: bool,
}

pub(crate) struct ToolbarUi {
    popup: Option<Popup>,
    popup_anchor_x: Option<f32>,
    popup_opened_at: Option<Instant>,
    display_view: DisplayView,
    more_view: MoreView,
    no_disp_create_open: bool,
    vdisp_preset: VdispPreset,
    vdisp_w_buf: String,
    vdisp_h_buf: String,
    vdisp_hz_buf: String,
    vdisp_synced_dev: String,
    unlock_password: String,
    closing_vdisp: HashSet<String>,
    cached_hotkeys: Option<Hotkeys>,
    pill: FullscreenPill,
    bar_anim: f32,
    bar_anim_at: Instant,
    last_fullscreen: bool,
    bar_rect: Option<Rect>,
    popup_rect: Option<Rect>,
    no_display_rect: Option<Rect>,
    glass_rects: Vec<GlassRect>,
    bar_width: f32,
}

impl ToolbarUi {
    pub(crate) fn new() -> Self {
        let now = Instant::now();
        Self {
            popup: None,
            popup_anchor_x: None,
            popup_opened_at: None,
            display_view: DisplayView::List,
            more_view: MoreView::Main,
            no_disp_create_open: false,
            vdisp_preset: VdispPreset::Follow,
            vdisp_w_buf: DEFAULT_WIDTH.to_string(),
            vdisp_h_buf: DEFAULT_HEIGHT.to_string(),
            vdisp_hz_buf: DEFAULT_HZ.to_string(),
            vdisp_synced_dev: String::new(),
            unlock_password: String::new(),
            closing_vdisp: HashSet::new(),
            cached_hotkeys: None,
            pill: FullscreenPill::new(now),
            bar_anim: 0.0,
            bar_anim_at: now,
            last_fullscreen: false,
            bar_rect: None,
            popup_rect: None,
            no_display_rect: None,
            glass_rects: Vec::new(),
            bar_width: 348.0,
        }
    }

    pub(crate) fn glass_rects(&self) -> &[GlassRect] {
        &self.glass_rects
    }

    fn set_popup(&mut self, next: Option<Popup>) {
        let prev = self.popup;
        if prev == next {
            return;
        }
        if prev == Some(Popup::Display) {
            window::request_remote_windows(false);
            self.display_view = DisplayView::List;
            self.closing_vdisp.clear();
        }
        if next == Some(Popup::Display) && !window::detached() {
            window::request_remote_windows(true);
            self.sync_vdisp_pref();
        }
        if next == Some(Popup::More) {
            self.cached_hotkeys = Some(Hotkeys::load_for_key(&crate::net::default_key_path()));
        }
        if next != Some(Popup::More) {
            self.more_view = MoreView::Main;
            window::wipe_string(&mut self.unlock_password);
        }
        self.popup = next;
        self.popup_opened_at = next.map(|_| Instant::now());
        if next.is_none() {
            self.popup_anchor_x = None;
        }
    }

    fn sync_vdisp_pref(&mut self) {
        let Some(dev) = quality::current_device_id() else { return };
        if self.vdisp_synced_dev == dev {
            return;
        }
        self.vdisp_synced_dev = dev.clone();
        let pref = quality::vdisp_pref(&dev);
        self.vdisp_preset = if pref.auto_mode { VdispPreset::Follow } else { VdispPreset::Custom };
        self.vdisp_w_buf = pref.custom_w.to_string();
        self.vdisp_h_buf = pref.custom_h.to_string();
        self.vdisp_hz_buf = pref.custom_hz.to_string();
    }

    fn validate_vdisp_draft(&self) -> Option<&'static str> {
        if self.vdisp_preset == VdispPreset::Follow {
            return None;
        }
        let w = self.vdisp_w_buf.trim().parse::<u16>().ok();
        let h = self.vdisp_h_buf.trim().parse::<u16>().ok();
        let hz = self.vdisp_hz_buf.trim().parse::<u16>().ok();
        let res_ok = matches!((w, h), (Some(w), Some(h)) if {
            let (long, short) = if w >= h { (w, h) } else { (h, w) };
            (MIN_LONG_SIDE..=MAX_LONG_SIDE).contains(&long)
                && (MIN_SHORT_SIDE..=MAX_SHORT_SIDE).contains(&short)
        });
        if !res_ok {
            return Some(tr(
                "分辨率范围：1280×720 到 3840×2160（横竖都可以）",
                "Resolution: 1280×720 to 3840×2160 (landscape or portrait)",
            ));
        }
        if !matches!(hz, Some(v) if (MIN_HZ..=MAX_HZ).contains(&v)) {
            return Some(tr("刷新率范围：60 到 240 Hz", "Refresh rate: 60 to 240 Hz"));
        }
        None
    }

    fn submit_vdisp_create(&mut self) {
        if self.validate_vdisp_draft().is_some() {
            return;
        }
        let follow = quality::follow_vdisplay_spec();
        let follow_controller = self.vdisp_preset == VdispPreset::Follow;
        let is_no_display = window::no_display();
        let has_fallback = is_no_display
            || window::monitors_list().1.iter().any(|m| {
                m.is_virtual
                    && m.kind != VDISP_KIND_PERSISTENT
                    && (m.kind == VDISP_KIND_AUTO || m.protected)
            });
        let (w, h, hz) = if follow_controller {
            (follow.width, follow.height, follow.hz)
        } else {
            let Ok(pw) = self.vdisp_w_buf.trim().parse::<u16>() else { return };
            let Ok(ph) = self.vdisp_h_buf.trim().parse::<u16>() else { return };
            let Ok(phz) = self.vdisp_hz_buf.trim().parse::<u16>() else { return };
            (pw & !1, ph & !1, phz)
        };
        window::clear_vdisplay_error();
        if !window::try_send_ctrl(Msg::VirtualDisplayCreate {
            width: w,
            height: h,
            hz,
            dpi_percent: follow.dpi_percent,
            auto: is_no_display,
        }) {
            window::set_vdisplay_error(
                tr("连接已断开，未发送创建请求", "Disconnected; display creation was not sent")
                    .into(),
            );
            return;
        }
        self.no_disp_create_open = false;
        self.set_popup(None);
        if let Some(dev) = quality::current_device_id() {
            quality::save_vdisp_pref(&dev, |p| {
                p.auto_mode = follow_controller;
                if has_fallback {
                    p.has_auto = true;
                }
                if !follow_controller {
                    p.custom_w = w;
                    p.custom_h = h;
                    p.custom_hz = hz;
                }
            });
        }
    }

    pub(crate) fn caption_height(&self, fullscreen: bool) -> f32 {
        if fullscreen { 0.0 } else { CAPTION_H }
    }

    pub(crate) fn has_popup(&self) -> bool {
        self.popup.is_some()
    }

    pub(crate) fn is_dragging(&self) -> bool {
        self.pill.dragging
    }

    /// Returns `(closed_popup, collapsed_pill)`.
    pub(crate) fn dismiss(&mut self, now: Instant, fullscreen: bool) -> (bool, bool) {
        let closed_popup = self.popup.is_some();
        if closed_popup {
            self.set_popup(None);
        }
        let was_open = self.pill.open;
        if fullscreen {
            let held = self.is_held(&info());
            self.pill.on_canvas_click(held, now);
        }
        (closed_popup, was_open && !self.pill.open)
    }

    pub(crate) fn pointer_over_chrome(&self, logical_pos: Pos2, fullscreen: bool, screen_w: f32) -> bool {
        if !fullscreen && logical_pos.y <= CAPTION_H {
            return true;
        }
        if self.popup_rect.is_some_and(|r| r.contains(logical_pos)) {
            return true;
        }
        if self.no_display_rect.is_some_and(|r| r.contains(logical_pos)) {
            return true;
        }
        if fullscreen {
            if self.pill.open || self.bar_anim > 0.01 {
                if self.bar_rect.is_some_and(|r| r.expand(4.0).contains(logical_pos)) {
                    return true;
                }
            } else if self.pill.handle_hit_rect(screen_w).contains(logical_pos) {
                return true;
            }
        }
        false
    }

    /// Returns `(next_auto_hide_deadline, open_state_changed)`.
    pub(crate) fn next_deadline(
        &mut self,
        now: Instant,
        fullscreen: bool,
        pointer_logical: Option<Pos2>,
    ) -> (Option<Instant>, bool) {
        if !fullscreen {
            return (None, false);
        }
        let info = info();
        let held = self.is_held(&info);
        let near = pointer_logical.is_some_and(|p| {
            self.bar_rect.is_some_and(|r| r.expand(10.0).contains(p))
                || self.popup_rect.is_some_and(|r| r.expand(10.0).contains(p))
        });
        let was_open = self.pill.open;
        let deadline = self.pill.tick(now, near, held);
        (deadline, was_open != self.pill.open)
    }

    fn is_held(&self, info: &Info) -> bool {
        self.popup.is_some()
            || window::no_display()
            || info.hold
            || info.closed.is_some()
            || (window::input() && !window::captured())
    }

    fn toggle_popup(&mut self, target: Popup, anchor_x: f32) {
        if self.popup == Some(target) {
            self.set_popup(None);
        } else {
            self.popup_anchor_x = Some(anchor_x);
            self.set_popup(Some(target));
        }
    }

    pub(crate) fn show(
        &mut self,
        ui: &mut egui::Ui,
        win: &Window,
        fullscreen: bool,
    ) -> ToolbarOutput {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        if fullscreen != self.last_fullscreen {
            self.last_fullscreen = fullscreen;
            self.set_popup(None);
            self.bar_anim_at = now;
            if fullscreen {
                self.pill.on_enter_fullscreen(now);
                self.bar_anim = 0.0;
            } else {
                self.pill.on_exit_fullscreen();
                self.bar_anim = 0.0;
            }
        }
        if window::detached() && self.popup == Some(Popup::Audio) {
            self.set_popup(None);
        }
        if !window::no_display() {
            self.no_disp_create_open = false;
        }

        let info = info();
        let pal = Palette::current();
        let screen = ctx.content_rect();
        let mut out = ToolbarOutput::default();
        self.bar_rect = None;
        self.popup_rect = None;
        self.no_display_rect = None;
        self.glass_rects.clear();

        if fullscreen {
            self.show_fullscreen(&ctx, &info, pal, screen, now, &mut out);
        } else {
            self.show_windowed(ui, win, &info, pal, &mut out);
        }

        if let Some(pop) = self.popup {
            let anchor_y = if fullscreen { BAR_FLOAT_Y + BAR_H + 8.0 } else { CAPTION_H + 6.0 };
            let anchor_x = self
                .popup_anchor_x
                .or_else(|| self.bar_rect.map(|r| r.center().x))
                .unwrap_or(screen.center().x);
            self.show_popup(&ctx, pop, &info, pal, screen, anchor_x, anchor_y, now, &mut out);
        } else if window::no_display() {
            self.show_no_display_card(&ctx, pal, screen, fullscreen);
        }

        out
    }

    fn show_windowed(
        &mut self,
        ui: &mut egui::Ui,
        win: &Window,
        info: &Info,
        pal: Palette,
        out: &mut ToolbarOutput,
    ) {
        let frame = egui::Frame::NONE.fill(pal.bar_bg);

        let resp = egui::Panel::top("rc_caption")
            .resizable(false)
            .exact_size(CAPTION_H)
            .frame(frame)
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.visuals_mut().override_text_color = Some(pal.text);
                let bar = ui.max_rect();
                let caps_w = CAP_BTN_W * 3.0;
                let caps_left = bar.right() - caps_w;
                let left_pad = 14.0;

                // Measure title & centered control group widths (matches Windows paint_caption).
                let title = window::name();
                let title_font = FontId::proportional(13.0);
                let title_w = if title.is_empty() {
                    0.0
                } else {
                    ui.painter().layout_no_wrap(title.clone(), title_font.clone(), pal.text).size().x
                };

                let bar_font = FontId::proportional(12.0);
                let badge_text = badge_display_text(info, false);
                let badge_w = 22.0 + stable_badge_text_width(ui.painter(), badge_text, bar_font.clone()) + 10.0;
                let disc_label = disconnect_label();
                let disc_w = DISC_MIN_W_WIN
                    .max(ui.painter().layout_no_wrap(disc_label.to_owned(), bar_font.clone(), pal.disc_fg).size().x + 22.0);
                let n_icons = if window::detached() { 4 } else { 5 } as f32;
                let icons_w = n_icons * ICON_W + (n_icons - 1.0) * 2.0;
                let controls_w = badge_w + 14.0 + icons_w + 12.0 + disc_w;
                let status_text = status_chip_text(false);
                let status_w = status_text.map_or(0.0, |t| {
                    10.0 + ui.painter().layout_no_wrap(t.to_owned(), FontId::proportional(11.0), pal.text).size().x + 14.0
                });
                let total_w = controls_w + status_w;

                let dx = ((bar.width() - controls_w) * 0.5)
                    .max(left_pad + title_w + if title_w > 0.0 { 14.0 } else { 0.0 })
                    .min(bar.width() - caps_w - 8.0 - total_w)
                    .max(left_pad);
                let group_left = bar.left() + dx;
                let group_right = (group_left + total_w).min(caps_left);

                // Drag & double-click maximize zones (left of controls + right of controls).
                let left_drag = Rect::from_min_max(bar.left_top(), Pos2::new(group_left, bar.bottom()));
                if left_drag.width() > 2.0 {
                    let drag = ui.interact(left_drag, Id::new("rc_caption_drag_l"), Sense::click_and_drag());
                    if drag.double_clicked() {
                        win.set_maximized(!win.is_maximized());
                    } else if drag.drag_started_by(egui::PointerButton::Primary) {
                        let _ = win.drag_window();
                        out.start_drag = true;
                    }
                }
                let right_drag = Rect::from_min_max(Pos2::new(group_right, bar.top()), Pos2::new(caps_left, bar.bottom()));
                if right_drag.width() > 2.0 {
                    let drag = ui.interact(right_drag, Id::new("rc_caption_drag_r"), Sense::click_and_drag());
                    if drag.double_clicked() {
                        win.set_maximized(!win.is_maximized());
                    } else if drag.drag_started_by(egui::PointerButton::Primary) {
                        let _ = win.drag_window();
                        out.start_drag = true;
                    }
                }

                // Window title on the left, truncated cleanly if narrow.
                if !title.is_empty() {
                    let title_max_w = (dx - left_pad - 12.0).max(0.0);
                    if title_max_w >= 24.0 {
                        let g = single_line(ui.painter(), &title, title_font, pal.text, title_max_w);
                        let pos = Pos2::new(bar.left() + left_pad, bar.center().y - g.size().y * 0.5);
                        ui.painter().galley(pos, g, pal.text);
                    }
                }

                // Centered control strip (clipped before caption buttons).
                let controls_rect = Rect::from_min_max(
                    Pos2::new(group_left, bar.top()),
                    Pos2::new(caps_left, bar.bottom()),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .max_rect(controls_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        ui.set_clip_rect(controls_rect);
                        self.draw_controls(ui, info, pal, false, out);
                    },
                );

                // 46px-wide pixel-snapped vector caption buttons on the right (Windows 11 style).
                let maxed = win.is_maximized();
                for (i, kind) in [CapBtn::Min, CapBtn::Max, CapBtn::Close].into_iter().enumerate() {
                    let r = Rect::from_min_size(
                        Pos2::new(caps_left + CAP_BTN_W * i as f32, bar.top()),
                        Vec2::new(CAP_BTN_W, CAPTION_H),
                    );
                    if caption_btn(ui, r, kind, maxed, pal).clicked() {
                        match kind {
                            CapBtn::Min => out.minimize = true,
                            CapBtn::Max => win.set_maximized(!maxed),
                            CapBtn::Close => out.close_window = true,
                        }
                    }
                }
            });

        let rect = resp.response.rect;
        ui.ctx()
            .layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("rc_caption_sep")))
            .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, pal.sep));
        self.bar_rect = Some(rect);
    }

    fn show_fullscreen(
        &mut self,
        ctx: &egui::Context,
        info: &Info,
        pal: Palette,
        screen: Rect,
        now: Instant,
        out: &mut ToolbarOutput,
    ) {
        let held = self.is_held(info);
        if held {
            self.pill.open = true;
        }

        let dt = (now.saturating_duration_since(self.bar_anim_at)).as_secs_f32().min(0.05);
        self.bar_anim_at = now;
        let target = if self.pill.open { 1.0 } else { 0.0 };
        if (self.bar_anim - target).abs() > 0.001 {
            let step = dt / BAR_ANIM_SECS;
            if self.bar_anim < target {
                self.bar_anim = (self.bar_anim + step).min(1.0);
            } else {
                self.bar_anim = (self.bar_anim - step).max(0.0);
            }
            ctx.request_repaint();
        } else {
            self.bar_anim = target;
        }

        if self.bar_anim <= 0.001 {
            // Slim draggable top-edge pill handle: click-to-expand only, NO hover auto-pop.
            let hit = self.pill.handle_hit_rect(screen.width());
            egui::Area::new(Id::new("rc_fs_pill_handle"))
                .order(egui::Order::Foreground)
                .fixed_pos(hit.min)
                .show(ctx, |ui| {
                    let (rect, resp) = ui.allocate_exact_size(hit.size(), Sense::click_and_drag());
                    if let Some(pos) = ctx.input(|i| i.pointer.interact_pos()) {
                        if resp.is_pointer_button_down_on() && !self.pill.dragging {
                            self.pill.on_handle_press(pos.x);
                        }
                        if self.pill.dragging {
                            self.pill.on_handle_drag(pos.x, screen.width());
                        }
                    }
                    if !ctx.input(|i| i.pointer.primary_down())
                        && self.pill.dragging
                        && self.pill.on_handle_release(now)
                    {
                        ctx.request_repaint();
                    }
                    let active = resp.hovered() || self.pill.dragging;
                    let pill_w = if active { BAR_TAB_W + 6.0 } else { BAR_TAB_W };
                    let pill_h = if active { BAR_TAB_H + 1.0 } else { BAR_TAB_H };
                    let pill_rect = Rect::from_center_size(
                        Pos2::new(rect.center().x, BAR_TAB_Y + pill_h * 0.5),
                        Vec2::new(pill_w, pill_h),
                    );
                    let rad = (pill_h * 0.5).ceil() as u8;
                    let color = if active {
                        Color32::from_rgba_unmultiplied(248, 249, 252, 235)
                    } else {
                        Color32::from_rgba_unmultiplied(248, 249, 252, 138)
                    };
                    ui.painter().rect_filled(pill_rect, CornerRadius::same(rad), color);
                    ui.painter().rect_stroke(
                        pill_rect,
                        CornerRadius::same(rad),
                        Stroke::new(0.75, Color32::from_rgba_unmultiplied(18, 20, 26, if active { 76 } else { 52 })),
                        StrokeKind::Outside,
                    );
                });
            return;
        }

        let e = ease_out_cubic(self.bar_anim);
        let bar_y = -24.0 + (BAR_FLOAT_Y + 24.0) * e;
        let bar_x = self.pill.bar_origin_x(screen.width(), self.bar_width);
        let pill_rad = BAR_H * 0.5;
        let glass = window::ENABLE_LIQUID_GLASS;

        let area_resp = egui::Area::new(Id::new("rc_fs_capsule"))
            .order(egui::Order::Foreground)
            .fixed_pos(Pos2::new(bar_x, bar_y))
            .show(ctx, |ui| {
                ui.multiply_opacity(e);
                let frame = if glass {
                    egui::Frame::NONE
                        .fill(Color32::TRANSPARENT)
                        .corner_radius(CornerRadius::same(pill_rad.round() as u8))
                        .stroke(Stroke::NONE)
                        .shadow(pal.glass_shadow())
                        .inner_margin(egui::Margin::symmetric(8, 5))
                } else {
                    egui::Frame::NONE
                        .fill(pal.capsule_bg)
                        .corner_radius(CornerRadius::same(pill_rad.round() as u8))
                        .stroke(Stroke::new(1.0, pal.capsule_border))
                        .shadow(pal.glass_shadow())
                        .inner_margin(egui::Margin::symmetric(8, 5))
                };
                frame.show(ui, |ui| {
                    ui.set_min_height(BAR_H - 10.0);
                    ui.visuals_mut().override_text_color = Some(pal.text);
                    ui.horizontal_centered(|ui| {
                        self.draw_controls(ui, info, pal, true, out);
                    });
                });
            });

        let rect = area_resp.response.rect;
        self.bar_width = rect.width();
        self.bar_rect = Some(rect);
        if glass {
            self.glass_rects.push(GlassRect {
                rect,
                corner_radius: pill_rad,
                alpha: e,
            });
        }
    }

    /// Draws the unified control strip `[Badge] [Icons...] [Disconnect] [Status?]`.
    fn draw_controls(
        &mut self,
        ui: &mut egui::Ui,
        info: &Info,
        pal: Palette,
        fullscreen: bool,
        out: &mut ToolbarOutput,
    ) {
        ui.spacing_mut().item_spacing.x = 0.0;
        let show_tips = self.popup.is_none();
        let on_glass = fullscreen && window::ENABLE_LIQUID_GLASS;

        // 1. Quality badge (clickable -> Stats popover)
        let badge_resp = self.quality_badge(ui, info, pal, fullscreen, on_glass);
        if self.popup == Some(Popup::Stats) {
            self.popup_anchor_x = Some(badge_resp.rect.center().x);
        }
        if badge_resp.clicked() {
            self.toggle_popup(Popup::Stats, badge_resp.rect.center().x);
        }

        if fullscreen {
            ui.add_space(6.0);
            sep(ui, pal.sep_for(on_glass), 14.0);
            ui.add_space(6.0);
        } else {
            ui.add_space(6.0);
            sep(ui, pal.sep, 14.0);
            ui.add_space(6.0);
        }

        // 2. Action icon buttons
        let detached = window::detached();
        let privacy = !detached && window::privacy_screen();
        let icons: &[BarIcon] = if detached {
            &[BarIcon::Monitor, BarIcon::Quality, BarIcon::More, BarIcon::Fullscreen(fullscreen)]
        } else {
            &[
                BarIcon::Monitor,
                BarIcon::Quality,
                BarIcon::Audio,
                BarIcon::More,
                BarIcon::Fullscreen(fullscreen),
            ]
        };

        for (idx, &icon) in icons.iter().enumerate() {
            if idx > 0 {
                ui.add_space(2.0);
            }
            let active = match icon {
                BarIcon::Monitor => self.popup == Some(Popup::Display),
                BarIcon::Quality => self.popup == Some(Popup::Picture),
                BarIcon::Audio => self.popup == Some(Popup::Audio),
                BarIcon::More => self.popup == Some(Popup::More),
                BarIcon::Fullscreen(_) => false,
            };
            let mut resp = icon_btn(ui, icon, active, fullscreen, on_glass, privacy, pal);
            if active {
                self.popup_anchor_x = Some(resp.rect.center().x);
            }
            if show_tips {
                resp = resp.on_hover_text(icon_tooltip(icon, privacy));
            }
            if icon == BarIcon::Audio && resp.secondary_clicked() {
                audio::current().toggle_enabled();
            } else if resp.clicked() {
                match icon {
                    BarIcon::Monitor => self.toggle_popup(Popup::Display, resp.rect.center().x),
                    BarIcon::Quality => self.toggle_popup(Popup::Picture, resp.rect.center().x),
                    BarIcon::Audio => self.toggle_popup(Popup::Audio, resp.rect.center().x),
                    BarIcon::More => self.toggle_popup(Popup::More, resp.rect.center().x),
                    BarIcon::Fullscreen(_) => out.toggle_fullscreen = true,
                }
            }
        }

        if fullscreen {
            ui.add_space(6.0);
            sep(ui, pal.sep_for(on_glass), 14.0);
            ui.add_space(6.0);
        } else {
            ui.add_space(4.0);
            sep(ui, pal.sep, 14.0);
            ui.add_space(6.0);
        }

        // 3. Disconnect / Close button
        if disconnect_btn(ui, disconnect_label(), fullscreen, on_glass, pal).clicked() {
            out.close_window = true;
        }

        // 4. Optional status chip (released input / game mouse)
        if let Some(status) = status_chip_text(fullscreen) {
            ui.add_space(8.0);
            let (bg, fg) = if window::input() && !window::captured() {
                (pal.amber_tint_for(on_glass), pal.amber_fg)
            } else {
                (pal.green_tint_for(on_glass), pal.green_fg)
            };
            pill_chip(ui, status, bg, fg);
        }
    }

    fn quality_badge(
        &self,
        ui: &mut egui::Ui,
        info: &Info,
        pal: Palette,
        fullscreen: bool,
        on_glass: bool,
    ) -> egui::Response {
        let (dot, tint, tfg) = match info.tone {
            Tone::Good => (pal.green, pal.green_tint_for(on_glass), pal.green_fg),
            Tone::Fair => (pal.amber, pal.amber_tint_for(on_glass), pal.amber_fg),
            Tone::Bad => (pal.red, pal.red_tint_for(on_glass), pal.red_fg),
        };
        let text = badge_display_text(info, fullscreen);
        let font = FontId::proportional(12.0);
        let text_w = stable_badge_text_width(ui.painter(), text, font.clone());
        let h = if fullscreen { BADGE_H_FULL } else { BADGE_H_WIN };
        let w = 22.0 + text_w + 10.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());

        let active = self.popup == Some(Popup::Stats);
        let hot = resp.hovered();
        let down = resp.is_pointer_button_down_on();
        let alert = info.hold || info.tone != Tone::Good || info.closed.is_some();
        let rad = CornerRadius::same((h * 0.5).round() as u8);

        let (fill, fg) = if alert {
            let fill = if down {
                tint.gamma_multiply(0.85)
            } else if hot || active {
                tint.lerp_to_gamma(tfg, 0.16)
            } else {
                tint
            };
            (Some(fill), tfg)
        } else {
            let fill = if down {
                Some(pal.down_for(on_glass))
            } else if hot {
                Some(pal.hover_for(on_glass))
            } else if active {
                Some(pal.open_for(on_glass))
            } else {
                None
            };
            (fill, pal.text)
        };

        let p = ui.painter();
        if let Some(fill) = fill {
            p.rect_filled(rect, rad, fill);
        }
        let dot_pos = Pos2::new(rect.left() + 12.0, rect.center().y);
        if fullscreen && !alert {
            p.circle_filled(dot_pos, 6.0, dot.gamma_multiply(0.24));
        }
        p.circle_filled(dot_pos, 3.5, dot);
        p.text(
            Pos2::new(rect.left() + 22.0, rect.center().y),
            Align2::LEFT_CENTER,
            text,
            font,
            fg,
        );
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    #[allow(clippy::too_many_arguments)]
    fn show_popup(
        &mut self,
        ctx: &egui::Context,
        pop: Popup,
        info: &Info,
        pal: Palette,
        screen: Rect,
        anchor_x: f32,
        anchor_y: f32,
        now: Instant,
        out: &mut ToolbarOutput,
    ) {
        let elapsed = self
            .popup_opened_at
            .map_or(POPUP_ANIM_SECS, |t| now.saturating_duration_since(t).as_secs_f32());
        let t = (elapsed / POPUP_ANIM_SECS).clamp(0.0, 1.0);
        if t < 1.0 {
            ctx.request_repaint();
        }
        let e = ease_out_cubic(t);
        let y = anchor_y - 6.0 * (1.0 - e);

        let host_mac = quality::host_mac();
        let width = match pop {
            Popup::Stats => 332.0,
            Popup::Display => match self.display_view {
                DisplayView::Create => 420.0,
                DisplayView::List => if window::detached() { 336.0 } else { 392.0 },
            },
            Popup::Picture => if is_en() { 386.0 } else { 366.0 },
            Popup::Audio => if is_en() { 346.0 } else { 326.0 },
            Popup::More => match self.more_view {
                MoreView::Main => if host_mac && window::input() && !window::detached() { 320.0 } else { 276.0 },
                MoreView::Privacy => 388.0,
                MoreView::Guide => 368.0,
                MoreView::MacKeys => 340.0,
                MoreView::Unlock => 320.0,
            },
        };
        let x = (anchor_x - width * 0.5).clamp(8.0, (screen.width() - width - 8.0).max(8.0));
        let glass = window::ENABLE_LIQUID_GLASS;

        let resp = egui::Area::new(Id::new("rc_toolbar_popup"))
            .order(egui::Order::Tooltip)
            .fixed_pos(Pos2::new(x, y))
            .show(ctx, |ui| {
                ui.multiply_opacity(e);
                let frame = if glass {
                    egui::Frame::NONE
                        .fill(Color32::TRANSPARENT)
                        .corner_radius(CornerRadius::same(POPUP_RADIUS as u8))
                        .stroke(Stroke::NONE)
                        .shadow(pal.glass_shadow())
                        .inner_margin(egui::Margin::same(POPUP_MARGIN))
                } else {
                    egui::Frame::NONE
                        .fill(pal.pop_bg)
                        .corner_radius(CornerRadius::same(POPUP_RADIUS as u8))
                        .stroke(Stroke::new(1.0, pal.capsule_border))
                        .shadow(pal.glass_shadow())
                        .inner_margin(egui::Margin::same(POPUP_MARGIN))
                };
                frame.show(ui, |ui| {
                    ui.set_width(width - f32::from(POPUP_MARGIN) * 2.0);
                    ui.visuals_mut().override_text_color = Some(pal.text);
                    match pop {
                        Popup::Stats => self.popup_stats(ui, info, pal),
                        Popup::Display => self.popup_display(ui, pal, glass),
                        Popup::Picture => self.popup_picture(ui, pal, glass),
                        Popup::Audio => self.popup_audio(ui, pal, glass),
                        Popup::More => self.popup_more(ui, pal, glass, out),
                    }
                });
            });
        self.popup_rect = Some(resp.response.rect);
        if glass {
            self.glass_rects.push(GlassRect {
                rect: resp.response.rect,
                corner_radius: POPUP_RADIUS,
                alpha: e,
            });
        }
    }

    fn show_no_display_card(
        &mut self,
        ctx: &egui::Context,
        pal: Palette,
        screen: Rect,
        fullscreen: bool,
    ) {
        let host_mac = quality::host_mac();
        let (vdriver_status, vdriver_error) = window::vdriver_status();
        let input = window::input();
        let expanded = !host_mac && vdriver_status == VDRIVER_INSTALLED && input && self.no_disp_create_open;
        let width = if expanded { 430.0 } else { 360.0 };
        let glass = window::ENABLE_LIQUID_GLASS;
        let top_offset = if fullscreen { BAR_FLOAT_Y + BAR_H + 24.0 } else { CAPTION_H + 24.0 };
        let center_y = ((screen.height() + top_offset) * 0.5).max(top_offset + 80.0);

        let resp = egui::Area::new(Id::new("rc_no_display_card"))
            .order(egui::Order::Foreground)
            .pivot(Align2::CENTER_CENTER)
            .fixed_pos(Pos2::new(screen.center().x, center_y))
            .show(ctx, |ui| {
                let frame = if glass {
                    egui::Frame::NONE
                        .fill(Color32::TRANSPARENT)
                        .corner_radius(CornerRadius::same(POPUP_RADIUS as u8))
                        .stroke(Stroke::NONE)
                        .shadow(pal.glass_shadow())
                        .inner_margin(egui::Margin::same(18))
                } else {
                    egui::Frame::NONE
                        .fill(pal.pop_bg)
                        .corner_radius(CornerRadius::same(POPUP_RADIUS as u8))
                        .stroke(Stroke::new(1.0, pal.capsule_border))
                        .shadow(pal.glass_shadow())
                        .inner_margin(egui::Margin::same(18))
                };
                frame.show(ui, |ui| {
                    ui.set_width(width - 36.0);
                    ui.visuals_mut().override_text_color = Some(pal.text);

                    if host_mac {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(tr("对方 Mac 没有可用显示器", "No display available on the Mac"))
                                    .strong()
                                    .size(14.0),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(tr(
                                    "唤醒 Mac 或接上显示器后即可远程查看",
                                    "Wake the Mac or connect a display to continue",
                                ))
                                .size(12.0)
                                .color(pal.text2),
                            );
                        });
                        return;
                    }

                    if expanded {
                        ui.label(
                            egui::RichText::new(tr(
                                "对方没有显示器，新建一块虚拟屏",
                                "Remote PC has no display — create one",
                            ))
                            .strong()
                            .size(13.5),
                        );
                        ui.add_space(8.0);
                        if let Some(err) = window::vdisplay_error() {
                            error_banner(ui, &err, pal, glass, || window::clear_vdisplay_error());
                            ui.add_space(6.0);
                        }
                        if self.draw_vdisp_create_form(ui, pal, glass) {
                            self.no_disp_create_open = false;
                        }
                        return;
                    }

                    let (title, sub, action): (&str, &str, Option<(&str, bool)>) = match vdriver_status {
                        VDRIVER_INSTALLED if input => (
                            tr("对方没有可用显示器", "No display available on remote PC"),
                            tr("新建一块虚拟屏即可远程查看", "Create a virtual display to continue"),
                            Some((tr("新建虚拟屏", "New virtual display"), true)),
                        ),
                        VDRIVER_NOT_INSTALLED if input => (
                            tr("对方没有可用显示器", "No display available on remote PC"),
                            tr("安装虚拟屏驱动后即可远程查看", "Install the virtual display driver to continue"),
                            Some((tr("远程安装", "Install driver"), false)),
                        ),
                        VDRIVER_FAILED if input => (
                            tr("虚拟屏驱动安装失败", "Virtual display driver install failed"),
                            if vdriver_error.is_empty() {
                                tr("请重试安装虚拟屏驱动", "Please retry installing the driver")
                            } else {
                                vdriver_error.as_str()
                            },
                            Some((tr("重试安装", "Retry install"), false)),
                        ),
                        VDRIVER_INSTALLING => (
                            tr("正在远程安装虚拟屏驱动…", "Installing virtual display driver…"),
                            tr("对方电脑上不会弹窗", "No prompt on remote PC"),
                            None,
                        ),
                        _ => (
                            tr("对方没有可用显示器", "No display available on remote PC"),
                            tr("仅观看模式下无法创建虚拟屏", "Read-only mode: cannot create a virtual display"),
                            None,
                        ),
                    };

                    ui.vertical_centered(|ui| {
                        ui.label(egui::RichText::new(title).strong().size(14.0));
                        ui.add_space(6.0);
                        let sub_col = if vdriver_status == VDRIVER_FAILED { pal.red_fg } else { pal.text2 };
                        ui.label(egui::RichText::new(sub).size(12.0).color(sub_col));
                        if let Some(err) = window::vdisplay_error() {
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(err).size(11.5).color(pal.red_fg));
                        }
                        if let Some((btxt, open_create)) = action {
                            ui.add_space(12.0);
                            let label = if open_create { format!("+ {btxt}") } else { btxt.to_owned() };
                            if primary_pill_btn(ui, &label, true, 32.0, pal).clicked() {
                                if open_create {
                                    self.sync_vdisp_pref();
                                    self.no_disp_create_open = true;
                                } else {
                                    window::clear_vdisplay_error();
                                    window::send_ctrl(Msg::VirtualDisplayDriverInstall);
                                }
                            }
                        }
                    });
                });
            });

        let rect = resp.response.rect;
        self.no_display_rect = Some(rect);
        if glass {
            self.glass_rects.push(GlassRect {
                rect,
                corner_radius: POPUP_RADIUS,
                alpha: 1.0,
            });
        }
    }

    fn popup_stats(&self, ui: &mut egui::Ui, info: &Info, pal: Palette) {
        ui.label(egui::RichText::new(tr("实时状态", "Live Stats")).strong().size(13.0));
        if window::remote_locked() {
            ui.label(
                egui::RichText::new(tr("对方已锁屏或正在显示屏保", "Remote screen is locked or showing a screensaver"))
                    .size(12.0)
                    .color(pal.text2),
            );
        }
        if let Some(why) = &info.closed {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(why).size(12.0).color(pal.red_fg));
        }
        ui.add_space(8.0);
        if info.rows.is_empty() {
            ui.label(egui::RichText::new(tr("暂无数据", "No stats yet")).size(12.0).color(pal.text2));
            return;
        }
        egui::Grid::new("rc_stats_grid")
            .num_columns(2)
            .spacing([14.0, 5.0])
            .show(ui, |ui| {
                for (k, v) in &info.rows {
                    ui.label(egui::RichText::new(k).size(12.0).color(pal.text2));
                    ui.label(egui::RichText::new(v).size(12.0).color(pal.text));
                    ui.end_row();
                }
            });
    }

    fn popup_display(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        let host_mac = quality::host_mac();
        let (cur, list) = window::monitors_list();
        let vdisplay_err = window::vdisplay_error();

        if !self.closing_vdisp.is_empty() {
            if vdisplay_err.is_some() {
                self.closing_vdisp.clear();
            } else {
                self.closing_vdisp.retain(|id| list.iter().any(|m| m.is_virtual && m.id == *id));
            }
        }

        if let Some(err) = vdisplay_err {
            error_banner(ui, &err, pal, on_glass, || window::clear_vdisplay_error());
            ui.add_space(8.0);
        }

        if !host_mac && self.display_view == DisplayView::Create {
            self.popup_display_create(ui, pal, on_glass);
            return;
        }

        ui.label(egui::RichText::new(tr("显示器", "Displays")).size(11.5).color(pal.text3));
        ui.add_space(6.0);

        let is_detached = window::detached();
        let input = window::input();
        let popouts_supported = !host_mac && !is_detached && crate::view::can_detach_display();
        let privacy_screen = window::privacy_screen();
        let privacy_physical = window::privacy_physical();
        let pending_privacy = window::pending_privacy();
        let private = (privacy_screen && privacy_physical) || pending_privacy == Some(true);

        let (opening, failed) = if popouts_supported {
            let mut opening = window::opening_ids();
            opening.extend(crate::view::pending_popouts());
            (opening, window::failed_ids())
        } else {
            (Vec::new(), Vec::new())
        };

        let mut row_names: Vec<String> = Vec::with_capacity(list.len());
        let mut phys_n = 0usize;
        let mut virt_n = 0usize;

        if list.is_empty() {
            ui.label(
                egui::RichText::new(tr("当前没有可用屏幕", "No displays available"))
                    .size(12.5)
                    .color(pal.text2),
            );
            ui.add_space(4.0);
        } else {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (i, m) in list.iter().enumerate() {
                let (name, tag) = if !host_mac && m.is_virtual {
                    virt_n += 1;
                    let name = if is_en() {
                        format!("Virtual {virt_n}")
                    } else {
                        format!("虚拟屏 {virt_n}")
                    };
                    let tag = if m.kind == VDISP_KIND_PERSISTENT {
                        (tr("常驻", "Pinned"), pal.tag_host_bg_for(on_glass), pal.tag_host_fg)
                    } else if m.kind == VDISP_KIND_AUTO || m.protected {
                        (tr("兜底", "Fallback"), pal.tag_auto_bg_for(on_glass), pal.tag_auto_fg)
                    } else {
                        (tr("临时", "Temp"), pal.tag_temp_bg_for(on_glass), pal.tag_temp_fg)
                    };
                    (name, Some(tag))
                } else {
                    phys_n += 1;
                    let n = if host_mac { i + 1 } else { phys_n };
                    let name = if m.primary {
                        format!("{} {n}", tr("主屏", "Primary"))
                    } else {
                        format!("{} {n}", tr("屏幕", "Display"))
                    };
                    (name, None)
                };
                row_names.push(name.clone());

                let mut spec = format!("{}×{} · {}Hz", m.width, m.height, m.hz);
                if !host_mac && m.dpi_percent != 0 {
                    spec.push_str(&format!(" · {}%", m.dpi_percent));
                }

                let active = i == cur;
                let switch_disabled = !host_mac && privacy_screen && privacy_physical && !active;

                let is_opening = popouts_supported && opening.contains(&m.id);
                let did_fail = popouts_supported && !is_opening && failed.contains(&m.id);
                let can_popout = popouts_supported
                    && pending_privacy != Some(false)
                    && !m.id.is_empty()
                    && !is_opening
                    && !did_fail
                    && (!private || crate::view::private_target(m, active));
                let show_close = !host_mac
                    && !is_detached
                    && m.is_virtual
                    && m.kind != VDISP_KIND_PERSISTENT
                    && input
                    && !m.id.is_empty();

                let row_h = 32.0;
                let (row_rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());

                // Compute right-aligned trailing action buttons first so row click doesn't overlap them.
                let mut right_x = row_rect.right() - 6.0;
                let close_rect = if show_close {
                    let closing = !m.protected && self.closing_vdisp.contains(&m.id);
                    let lbl = if m.protected {
                        tr("保护中", "Protected")
                    } else if closing {
                        tr("关闭中", "Closing")
                    } else {
                        tr("关闭", "Close")
                    };
                    let cw = ui.painter().layout_no_wrap(lbl.to_owned(), FontId::proportional(11.0), pal.text).size().x + 14.0;
                    let r = Rect::from_min_size(Pos2::new(right_x - cw, row_rect.center().y - 11.0), Vec2::new(cw, 22.0));
                    right_x = r.left() - 6.0;
                    Some((r, lbl, m.protected || closing))
                } else {
                    None
                };

                enum PopoutWidget {
                    Btn(Rect),
                    Status(Rect, &'static str),
                    None,
                }
                let popout_widget = if can_popout {
                    let r = Rect::from_min_size(Pos2::new(right_x - 24.0, row_rect.center().y - 11.0), Vec2::new(24.0, 22.0));
                    right_x = r.left() - 6.0;
                    PopoutWidget::Btn(r)
                } else if is_opening {
                    let lbl = tr("正在打开…", "Opening…");
                    let pw = ui.painter().layout_no_wrap(lbl.to_owned(), FontId::proportional(11.0), pal.text2).size().x + 14.0;
                    let r = Rect::from_min_size(Pos2::new(right_x - pw, row_rect.center().y - 11.0), Vec2::new(pw, 22.0));
                    right_x = r.left() - 6.0;
                    PopoutWidget::Status(r, lbl)
                } else if did_fail {
                    let lbl = tr("没能打开", "Could not open");
                    let pw = ui.painter().layout_no_wrap(lbl.to_owned(), FontId::proportional(11.0), pal.text2).size().x + 14.0;
                    let r = Rect::from_min_size(Pos2::new(right_x - pw, row_rect.center().y - 11.0), Vec2::new(pw, 22.0));
                    right_x = r.left() - 6.0;
                    PopoutWidget::Status(r, lbl)
                } else {
                    PopoutWidget::None
                };

                // Main row click area (left of trailing controls)
                let main_rect = Rect::from_min_max(row_rect.left_top(), Pos2::new(right_x.max(row_rect.left() + 40.0), row_rect.bottom()));
                let row_resp = ui.interact(
                    main_rect,
                    Id::new(("rc_disp_row", i)),
                    if switch_disabled { Sense::hover() } else { Sense::click() },
                );
                let p = ui.painter();
                if !switch_disabled {
                    if row_resp.is_pointer_button_down_on() {
                        p.rect_filled(row_rect, CornerRadius::same(8), pal.down_for(on_glass));
                    } else if row_resp.hovered() {
                        p.rect_filled(row_rect, CornerRadius::same(8), pal.hover_for(on_glass));
                    }
                }

                // Vector radio indicator (neutral monochrome, matching macOS Liquid Glass restraint)
                let radio_c = Pos2::new(row_rect.left() + 14.0, row_rect.center().y);
                let ring_col = if active {
                    pal.text
                } else if switch_disabled {
                    pal.text3
                } else {
                    pal.text2
                };
                p.circle_stroke(radio_c, 5.5, Stroke::new(1.5, ring_col));
                if active {
                    p.circle_filled(radio_c, 2.7, ring_col);
                }

                // Name + optional virtual tag + spec
                let mut x = row_rect.left() + 28.0;
                let name_font = FontId::proportional(12.5);
                let name_col = if switch_disabled { pal.text3 } else { pal.text };
                let name_g = p.layout_no_wrap(name.clone(), name_font, name_col);
                let name_w = name_g.size().x;
                p.galley(Pos2::new(x, row_rect.center().y - name_g.size().y * 0.5), name_g, name_col);
                x += name_w + 6.0;

                if let Some((tag_txt, tag_bg, tag_fg)) = tag {
                    let tf = FontId::proportional(10.5);
                    let tw = p.layout_no_wrap(tag_txt.to_owned(), tf.clone(), tag_fg).size().x + 12.0;
                    let tr_rect = Rect::from_min_size(Pos2::new(x, row_rect.center().y - 9.0), Vec2::new(tw, 18.0));
                    p.rect_filled(tr_rect, CornerRadius::same(9), tag_bg);
                    p.text(tr_rect.center(), Align2::CENTER_CENTER, tag_txt, tf, tag_fg);
                    x += tw + 6.0;
                }

                let spec_max = (right_x - x - 4.0).max(0.0);
                if spec_max >= 20.0 {
                    let spec_g = single_line(p, &spec, FontId::proportional(11.5), pal.text2, spec_max);
                    p.galley(Pos2::new(x, row_rect.center().y - spec_g.size().y * 0.5), spec_g, pal.text2);
                }

                if !switch_disabled && row_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    window::select_monitor_index(i);
                    self.set_popup(None);
                }

                // Pop-out button / status pill
                match popout_widget {
                    PopoutWidget::Btn(r) => {
                        let resp = ui
                            .interact(r, Id::new(("rc_disp_popout", i)), Sense::click())
                            .on_hover_text(tr("在新窗口中打开此屏幕", "Open this display in a new window"));
                        let bg = if resp.is_pointer_button_down_on() {
                            pal.down_for(on_glass)
                        } else if resp.hovered() {
                            pal.chip_hover_for(on_glass)
                        } else {
                            pal.chip_bg_for(on_glass)
                        };
                        ui.painter().rect_filled(r, CornerRadius::same(6), bg);
                        paint_action_icon(
                            ui.painter(),
                            r.center(),
                            ActionIcon::Popout,
                            if resp.hovered() { pal.text } else { pal.text2 },
                        );
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            crate::view::detach_display(m.id.clone(), name.clone(), private);
                            self.set_popup(None);
                        }
                    }
                    PopoutWidget::Status(r, lbl) => {
                        ui.painter().rect_filled(r, CornerRadius::same(11), pal.chip_bg_for(on_glass));
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, lbl, FontId::proportional(10.5), pal.text3);
                    }
                    PopoutWidget::None => {}
                }

                // Close virtual display button
                if let Some((r, lbl, disabled)) = close_rect {
                    let resp = ui.interact(
                        r,
                        Id::new(("rc_disp_close", i)),
                        if disabled { Sense::hover() } else { Sense::click() },
                    );
                    let (bg, fg) = if disabled {
                        (pal.chip_bg_for(on_glass), pal.text3)
                    } else if resp.is_pointer_button_down_on() {
                        (pal.disc_down, Color32::WHITE)
                    } else if resp.hovered() {
                        (pal.disc_hover, Color32::WHITE)
                    } else {
                        (pal.disc_bg_for(on_glass), pal.red_fg)
                    };
                    ui.painter().rect_filled(r, CornerRadius::same(11), bg);
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, lbl, FontId::proportional(10.5), fg);
                    if !disabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.closing_vdisp.insert(m.id.clone());
                        window::clear_vdisplay_error();
                        window::send_ctrl(Msg::VirtualDisplayClose { id: m.id.clone() });
                    }
                }
            }
        }

        // Current Display DPI Scale (Windows host only)
        if !host_mac && input {
            let pref = quality::current().display_pref();
            if let Some(mon) = list.get(cur)
                && !mon.id.is_empty()
            {
                let remembered_dpi = window::active_monitor_dpi(&mon.id, &pref);
                if mon.dpi_min_percent != 0 || remembered_dpi != 0 {
                    ui.add_space(6.0);
                    hsep(ui, pal.sep_for(on_glass));
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(tr("当前屏缩放", "Current display scale"))
                                .size(11.5)
                                .color(pal.text2),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let sw = apple_toggle(
                                ui,
                                Id::new("rc_rem_dpi_sw"),
                                pref.remember_monitor_dpi,
                                true,
                                pal,
                                on_glass,
                            );
                            if sw.clicked() {
                                window::toggle_remember_monitor_dpi();
                            }
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(tr("记住缩放", "Remember"))
                                    .size(11.5)
                                    .color(if pref.remember_monitor_dpi { pal.text } else { pal.text2 }),
                            );
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(5.0);
                        for dpi in std::iter::once(0u16).chain(
                            DPI_SCALE_STEPS
                                .iter()
                                .copied()
                                .filter(|&v| window::supports_dpi(mon, v)),
                        ) {
                            let lbl = if dpi == 0 {
                                tr("还原", "Restore").to_owned()
                            } else {
                                format!("{dpi}%")
                            };
                            if chip_btn(ui, &lbl, remembered_dpi == dpi, pal, on_glass).clicked() {
                                window::set_monitor_dpi(mon.id.clone(), dpi);
                            }
                        }
                    });
                }
            }
        }

        // Virtual display controls (Windows host, non-detached)
        if !host_mac && !is_detached {
            ui.add_space(6.0);
            hsep(ui, pal.sep_for(on_glass));
            ui.add_space(4.0);

            let virt_count = list.iter().filter(|m| m.is_virtual && !m.is_privacy_auto).count();
            let full = virt_count >= MAX_VIRTUAL_DISPLAYS;
            let can_add = input && !full;
            let aux = if !input {
                Some(tr("仅观看模式", "View-only"))
            } else if full {
                Some(tr("最多 4 块虚拟屏", "Max 4 virtual displays"))
            } else {
                None
            };

            let (add_rect, add_resp) = ui.allocate_exact_size(
                Vec2::new(ui.available_width(), 30.0),
                if can_add { Sense::click() } else { Sense::hover() },
            );
            let p = ui.painter();
            if can_add {
                if add_resp.is_pointer_button_down_on() {
                    p.rect_filled(add_rect, CornerRadius::same(8), pal.down_for(on_glass));
                } else if add_resp.hovered() {
                    p.rect_filled(add_rect, CornerRadius::same(8), pal.hover_for(on_glass));
                }
            }
            let add_col = if can_add { pal.text } else { pal.text3 };
            let cx = add_rect.left() + 14.0;
            let cy = add_rect.center().y;
            let plus_stroke = Stroke::new(1.6, add_col);
            p.line_segment([Pos2::new(cx - 4.5, cy), Pos2::new(cx + 4.5, cy)], plus_stroke);
            p.line_segment([Pos2::new(cx, cy - 4.5), Pos2::new(cx, cy + 4.5)], plus_stroke);
            p.text(
                Pos2::new(add_rect.left() + 28.0, cy),
                Align2::LEFT_CENTER,
                tr("新建虚拟屏", "New virtual display"),
                FontId::proportional(12.5),
                add_col,
            );
            if let Some(aux_txt) = aux {
                p.text(
                    Pos2::new(add_rect.right() - 8.0, cy),
                    Align2::RIGHT_CENTER,
                    aux_txt,
                    FontId::proportional(11.0),
                    pal.text3,
                );
            }
            if can_add && add_resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                self.sync_vdisp_pref();
                self.display_view = DisplayView::Create;
            }

            if input {
                let pref = quality::current().display_pref();
                let mem_supported = window::vdisplay_memory_supported();
                let mem_disabled = !mem_supported && !pref.remember_vdisplays;
                let aux_mem = if !mem_supported {
                    Some(tr("对方尚未确认支持", "Host support unconfirmed").to_owned())
                } else if pref.remember_vdisplays && !pref.remembered_vdisplays.is_empty() {
                    let n = pref.remembered_vdisplays.len();
                    Some(tr("已记住 {n} 块", "{n} saved").replace("{n}", &n.to_string()))
                } else {
                    None
                };

                ui.add_space(2.0);
                if toggle_row(
                    ui,
                    Id::new("rc_rem_vdisp_sw"),
                    tr("连接此电脑时恢复虚拟屏", "Restore virtual displays"),
                    aux_mem.as_deref(),
                    pref.remember_vdisplays,
                    !mem_disabled,
                    pal,
                    on_glass,
                ) {
                    window::toggle_remember_vdisplays();
                }
            }
        }

        // Other displays' open windows (click to pull here)
        if !is_detached && input && list.len() > 1 {
            let remote_wins = window::remote_windows();
            let other_wins: Vec<_> = remote_wins
                .iter()
                .filter(|w| {
                    let m = w.monitor as usize;
                    m != cur && m < list.len() && !w.title.is_empty()
                })
                .take(6)
                .collect();

            if !other_wins.is_empty() {
                ui.add_space(6.0);
                hsep(ui, pal.sep_for(on_glass));
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(tr("其他屏的窗口（点选拉到此屏）", "Other displays (click to pull here)"))
                        .size(11.5)
                        .color(pal.text3),
                );
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.y = 2.0;

                for (idx, w) in other_wins.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
                    let p = ui.painter();
                    if resp.is_pointer_button_down_on() {
                        p.rect_filled(rect, CornerRadius::same(8), pal.down_for(on_glass));
                    } else if resp.hovered() {
                        p.rect_filled(rect, CornerRadius::same(8), pal.hover_for(on_glass));
                    }
                    paint_action_icon(p, Pos2::new(rect.left() + 14.0, rect.center().y), ActionIcon::PullWindow, pal.text2);

                    let src_name = row_names.get(w.monitor as usize).map(String::as_str).unwrap_or("");
                    let text_r = if !src_name.is_empty() {
                        let pf = FontId::proportional(10.5);
                        let pw = p.layout_no_wrap(src_name.to_owned(), pf.clone(), pal.text2).size().x + 12.0;
                        let pr = Rect::from_min_size(Pos2::new(rect.right() - 6.0 - pw, rect.center().y - 9.0), Vec2::new(pw, 18.0));
                        p.rect_filled(pr, CornerRadius::same(9), pal.tag_host_bg_for(on_glass));
                        p.text(pr.center(), Align2::CENTER_CENTER, src_name, pf, pal.text2);
                        pr.left() - 8.0
                    } else {
                        rect.right() - 6.0
                    };

                    let app = if w.app_name.is_empty() { w.title.as_str() } else { w.app_name.as_str() };
                    let text_l = rect.left() + 28.0;
                    let show_sub = !w.title.is_empty() && w.title != app;
                    let display = if show_sub {
                        format!("{app} · {}", w.title)
                    } else {
                        app.to_owned()
                    };
                    let max_w = (text_r - text_l).max(20.0);
                    let g = single_line(p, &display, FontId::proportional(12.0), pal.text, max_w);
                    p.galley(Pos2::new(text_l, rect.center().y - g.size().y * 0.5), g, pal.text);

                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        let _ = idx;
                        window::move_window_to_monitor(w.hwnd, cur);
                        self.set_popup(None);
                    }
                }
            }
        }

        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(tr("Ctrl+Alt+Shift+→ 切到下一块", "Ctrl+Alt+Shift+→ Next display"))
                .size(11.0)
                .color(pal.text3),
        );
    }

    fn popup_display_create(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        if sub_header(ui, tr("新建虚拟屏", "New virtual display"), pal, on_glass) {
            self.display_view = DisplayView::List;
            return;
        }
        ui.add_space(8.0);

        let (vdriver_status, vdriver_error) = window::vdriver_status();
        let input = window::input();
        match vdriver_status {
            VDRIVER_INSTALLED if input => {
                if self.draw_vdisp_create_form(ui, pal, on_glass) {
                    self.display_view = DisplayView::List;
                }
            }
            VDRIVER_INSTALLING => {
                ui.label(
                    egui::RichText::new(tr("正在远程安装虚拟屏驱动…", "Installing virtual display driver…"))
                        .size(12.5)
                        .color(pal.text),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(tr("对方电脑上不会弹窗", "No prompt on remote PC"))
                        .size(11.5)
                        .color(pal.text3),
                );
            }
            _ => {
                let hint = if vdriver_status == VDRIVER_FAILED && !vdriver_error.is_empty() {
                    vdriver_error
                } else if vdriver_status == VDRIVER_FAILED {
                    tr("虚拟屏驱动安装失败", "Virtual display driver install failed").into()
                } else {
                    tr("对方未安装虚拟屏驱动", "Virtual display driver not installed").into()
                };
                let hint_col = if vdriver_status == VDRIVER_FAILED { pal.red_fg } else { pal.text };
                ui.label(egui::RichText::new(hint).size(12.5).color(hint_col));
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(tr("安装后即可新建虚拟屏", "Install to add virtual displays"))
                            .size(11.5)
                            .color(pal.text2),
                    );
                    if input {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let btxt = if vdriver_status == VDRIVER_FAILED {
                                tr("重试安装", "Retry install")
                            } else {
                                tr("远程安装", "Install driver")
                            };
                            if primary_pill_btn(ui, btxt, true, 28.0, pal).clicked() {
                                window::clear_vdisplay_error();
                                window::send_ctrl(Msg::VirtualDisplayDriverInstall);
                            }
                        });
                    }
                });
            }
        }
    }

    /// Renders the shared virtual display creation form. Returns `true` if Cancel was clicked.
    fn draw_vdisp_create_form(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) -> bool {
        let label_w = if is_en() { 58.0 } else { 48.0 };
        let follow = quality::follow_vdisplay_spec();
        let follow_on = self.vdisp_preset == VdispPreset::Follow;

        // Spec row
        labeled_row(ui, label_w, tr("规格", "Spec"), pal, |ui| {
            let auto_lbl = format!(
                "{} {}×{} · {}Hz",
                tr("自动", "Auto"),
                follow.width,
                follow.height,
                follow.hz
            );
            if chip_btn(ui, &auto_lbl, follow_on, pal, on_glass).clicked() {
                self.vdisp_preset = VdispPreset::Follow;
            }
            if chip_btn(ui, tr("自定义", "Custom"), !follow_on, pal, on_glass).clicked() {
                self.vdisp_preset = VdispPreset::Custom;
            }
        });

        if !follow_on {
            let cur_w = self.vdisp_w_buf.trim().parse::<u16>().ok();
            let cur_h = self.vdisp_h_buf.trim().parse::<u16>().ok();
            let cur_hz = self.vdisp_hz_buf.trim().parse::<u16>().ok();

            ui.add_space(6.0);
            labeled_row(ui, label_w, tr("分辨率", "Size"), pal, |ui| {
                for (pw, ph) in [
                    (1280u16, 720u16),
                    (1920, 1080),
                    (2560, 1440),
                    (2560, 1600),
                    (3840, 2160),
                ] {
                    let lbl = format!("{pw}×{ph}");
                    if chip_btn(ui, &lbl, cur_w == Some(pw) && cur_h == Some(ph), pal, on_glass).clicked() {
                        self.vdisp_w_buf = pw.to_string();
                        self.vdisp_h_buf = ph.to_string();
                    }
                }
            });

            ui.add_space(4.0);
            labeled_row(ui, label_w, "", pal, |ui| {
                numeric_input(ui, &mut self.vdisp_w_buf, 4, 64.0, pal, on_glass);
                ui.label(egui::RichText::new("×").size(12.0).color(pal.text2));
                numeric_input(ui, &mut self.vdisp_h_buf, 4, 64.0, pal, on_glass);
            });

            ui.add_space(6.0);
            labeled_row(ui, label_w, tr("刷新率", "Refresh"), pal, |ui| {
                for hz in [60u16, 120, 144, 165, 240] {
                    let lbl = hz.to_string();
                    if chip_btn(ui, &lbl, cur_hz == Some(hz), pal, on_glass).clicked() {
                        self.vdisp_hz_buf = hz.to_string();
                    }
                }
            });

            ui.add_space(4.0);
            labeled_row(ui, label_w, "", pal, |ui| {
                numeric_input(ui, &mut self.vdisp_hz_buf, 3, 64.0, pal, on_glass);
                ui.label(egui::RichText::new("Hz").size(12.0).color(pal.text2));
            });

            if let Some(err) = self.validate_vdisp_draft() {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(err).size(11.0).color(pal.red_fg));
            }
        }

        let valid = self.validate_vdisp_draft().is_none();
        ui.add_space(10.0);
        let mut cancelled = false;
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(tr("断开 2 分钟后删除", "Removed 2 min after disconnect"))
                    .size(11.0)
                    .color(pal.text3),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if primary_pill_btn(ui, tr("创建", "Create"), valid, 28.0, pal).clicked() && valid {
                    self.submit_vdisp_create();
                }
                if ghost_pill_btn(ui, tr("取消", "Cancel"), 28.0, pal, on_glass).clicked() {
                    cancelled = true;
                }
            });
        });
        cancelled
    }

    fn popup_picture(&self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        let choice = quality::choice();
        let label_w = if is_en() { 70.0 } else { 52.0 };
        let auto = tr("自动", "Auto");

        labeled_row(ui, label_w, tr("分辨率", "Resolution"), pal, |ui| {
            for r in RESOLUTIONS {
                if chip_btn(ui, r.label(), choice.res == r, pal, on_glass).clicked() {
                    quality::choose(|c| c.res = r);
                }
            }
        });
        ui.add_space(6.0);

        labeled_row(ui, label_w, tr("帧率", "Frame rate"), pal, |ui| {
            for fps in FRAME_RATES {
                let lbl = if fps == 0 { auto.to_owned() } else { fps.to_string() };
                if chip_btn(ui, &lbl, choice.fps == fps, pal, on_glass).clicked() {
                    quality::choose(|c| c.fps = fps);
                }
            }
        });
        ui.add_space(6.0);

        labeled_row(ui, label_w, tr("码率上限", "Max bitrate"), pal, |ui| {
            for mbps in BITRATES {
                let lbl = if mbps == 0 { auto.to_owned() } else { format!("{mbps}M") };
                if chip_btn(ui, &lbl, choice.mbps == mbps, pal, on_glass).clicked() {
                    quality::choose(|c| c.mbps = mbps);
                }
            }
        });

        if quality::streaming().is_some_and(|(_, s)| s.can444) {
            ui.add_space(6.0);
            labeled_row(ui, label_w, tr("文字", "Text"), pal, |ui| {
                if chip_btn(ui, tr("标准", "Standard"), !choice.sharp, pal, on_glass).clicked() {
                    quality::choose(|c| c.sharp = false);
                }
                if chip_btn(ui, tr("清晰", "Sharp"), choice.sharp, pal, on_glass).clicked() {
                    quality::choose(|c| c.sharp = true);
                }
            });
        }

        if quality::line_offered() {
            ui.add_space(6.0);
            labeled_row(ui, label_w, tr("线路", "Route"), pal, |ui| {
                if chip_btn(ui, auto, !choice.relay_only, pal, on_glass).clicked() {
                    quality::choose(|c| c.relay_only = false);
                }
                if chip_btn(ui, tr("只走中转", "Relay only"), choice.relay_only, pal, on_glass).clicked() {
                    quality::choose(|c| c.relay_only = true);
                }
            });
        }

        ui.add_space(8.0);
        hsep(ui, pal.sep_for(on_glass));
        ui.add_space(6.0);
        ui.label(egui::RichText::new(picture_menu_footer()).size(11.5).color(pal.text3));
    }

    fn popup_audio(&self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        let cfg = audio::choice();
        let label_w = if is_en() { 86.0 } else { 66.0 };

        labeled_row(ui, label_w, tr("传回本机", "Remote audio"), pal, |ui| {
            if chip_btn(ui, tr("开启", "On"), cfg.enabled, pal, on_glass).clicked() {
                audio::choose(|c| c.enabled = true);
            }
            if chip_btn(ui, tr("静音", "Muted"), !cfg.enabled, pal, on_glass).clicked() {
                audio::choose(|c| c.enabled = false);
            }
        });
        ui.add_space(6.0);

        let mut vol = audio::display_volume();
        let (v_chg, v_done) = slider_row(
            ui,
            Id::new("rc_vol_viewer"),
            label_w,
            tr("传回音量", "Volume"),
            &mut vol,
            false,
            pal,
            on_glass,
        );
        if v_chg {
            audio::set_volume_live(vol);
        }
        if v_done {
            audio::commit_volume();
        }
        ui.add_space(4.0);

        let mut hvol = audio::display_host_volume();
        let (h_chg, h_done) = slider_row(
            ui,
            Id::new("rc_vol_host"),
            label_w,
            tr("对方扬声器", "Host speakers"),
            &mut hvol,
            true,
            pal,
            on_glass,
        );
        if h_chg {
            audio::set_host_volume_live(hvol);
        }
        if h_done {
            audio::commit_host_volume();
        }
        ui.add_space(6.0);

        labeled_row(ui, label_w, tr("音质", "Quality"), pal, |ui| {
            if chip_btn(ui, tr("标准", "Standard"), !cfg.lossless, pal, on_glass).clicked() {
                audio::choose(|c| c.lossless = false);
            }
            if chip_btn(ui, tr("无损", "Lossless"), cfg.lossless, pal, on_glass).clicked() {
                audio::choose(|c| c.lossless = true);
            }
        });
        ui.add_space(6.0);

        labeled_row(ui, label_w, tr("声道", "Channels"), pal, |ui| {
            if chip_btn(ui, tr("立体声", "Stereo"), cfg.channels != 1, pal, on_glass).clicked() {
                audio::choose(|c| c.channels = 2);
            }
            if chip_btn(ui, tr("单声道", "Mono"), cfg.channels == 1, pal, on_glass).clicked() {
                audio::choose(|c| c.channels = 1);
            }
        });

        ui.add_space(8.0);
        hsep(ui, pal.sep_for(on_glass));
        ui.add_space(6.0);
        ui.label(egui::RichText::new(audio_menu_footer()).size(11.5).color(pal.text3));
    }

    fn popup_more(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool, out: &mut ToolbarOutput) {
        match self.more_view {
            MoreView::Privacy => {
                self.popup_more_privacy(ui, pal, on_glass);
                return;
            }
            MoreView::Guide => {
                self.popup_more_guide(ui, pal, on_glass);
                return;
            }
            MoreView::MacKeys => {
                self.popup_more_mac_keys(ui, pal, on_glass);
                return;
            }
            MoreView::Unlock => {
                if !window::input() || window::detached() || !window::remote_can_unlock() {
                    window::wipe_string(&mut self.unlock_password);
                    self.more_view = MoreView::Main;
                } else {
                    self.popup_more_unlock(ui, pal, on_glass);
                    return;
                }
            }
            MoreView::Main => {}
        }

        let host_mac = quality::host_mac();
        let input = window::input();
        let detached = window::detached();
        let keys = self.cached_hotkeys.unwrap_or_default();
        let hk_str = |a: HotkeyAction| keys.get(a).map(|h| h.label());

        ui.spacing_mut().item_spacing.y = 2.0;

        if input && !detached && window::remote_can_unlock() {
            if menu_row(
                ui,
                ActionIcon::Privacy,
                pal.green,
                tr("解锁屏幕", "Unlock screen"),
                Some(tr("输入密码", "Password")),
                pal.text3,
                true,
                pal,
                on_glass,
            )
            .clicked()
            {
                self.more_view = MoreView::Unlock;
            }
            ui.add_space(4.0);
            hsep(ui, pal.sep_for(on_glass));
            ui.add_space(4.0);
        }

        if host_mac {
            if input && !detached {
                if let Some(err) = window::privacy_error() {
                    error_banner(ui, &err, pal, on_glass, || window::clear_privacy_error());
                    ui.add_space(6.0);
                }
                draw_privacy_card(
                    ui,
                    pal,
                    on_glass,
                    tr("断开后先锁屏再移除遮挡", "Locks the Mac before uncovering it"),
                    tr("开启后，Mac 屏幕被遮挡且本机键鼠失效", "Covers the Mac's screens and blocks its input"),
                    tr("连接此 Mac 时自动开启", "Auto-enable on connect"),
                    tr("断开后自动锁屏", "Auto-lock on disconnect"),
                );
                ui.add_space(6.0);
                hsep(ui, pal.sep_for(on_glass));
                ui.add_space(4.0);
            }

            if input {
                let gm_on = window::game_mouse::active();
                let gm_hint = hk_str(HotkeyAction::GameMouse);
                if menu_row(
                    ui,
                    ActionIcon::GameMouse,
                    if gm_on { pal.green } else { pal.text2 },
                    tr("游戏鼠标", "Game mouse"),
                    gm_hint.as_deref(),
                    pal.text3,
                    false,
                    pal,
                    on_glass,
                )
                .clicked()
                {
                    out.toggle_game_mouse = true;
                    self.set_popup(None);
                }

                if menu_row(
                    ui,
                    ActionIcon::SendSas,
                    pal.text2,
                    tr("Mac 快捷键", "Mac shortcuts"),
                    Some(tr("切换应用等", "App switcher…")),
                    pal.text3,
                    true,
                    pal,
                    on_glass,
                )
                .clicked()
                {
                    self.more_view = MoreView::MacKeys;
                }

                let q = quality::current();
                let fq = mac_keys::SHORTCUTS
                    .iter()
                    .find(|s| s.pc == mac_keys::FORCE_QUIT_PC)
                    .expect("FORCE_QUIT_PC in mac_keys::SHORTCUTS");
                let fq_hint = fq.pc_hint(q.effective_swap_ctrl_cmd());
                if menu_row(
                    ui,
                    ActionIcon::ForceQuit,
                    pal.text2,
                    tr("强制退出应用", "Force Quit"),
                    Some(fq_hint.as_ref()),
                    pal.text3,
                    false,
                    pal,
                    on_glass,
                )
                .clicked()
                {
                    window::send_chord(fq.scans);
                    self.set_popup(None);
                }

                let rel_lbl = if window::captured() {
                    tr("释放键鼠", "Release input")
                } else {
                    tr("恢复键鼠控制", "Resume input")
                };
                let rel_hint = hk_str(HotkeyAction::Release);
                if menu_row(
                    ui,
                    ActionIcon::Release,
                    if window::captured() { pal.text2 } else { pal.amber },
                    rel_lbl,
                    rel_hint.as_deref(),
                    pal.text3,
                    false,
                    pal,
                    on_glass,
                )
                .clicked()
                {
                    out.release_input = true;
                    self.set_popup(None);
                }

                let inv = q.invert_scroll();
                if toggle_row(
                    ui,
                    Id::new("more_invert_scroll"),
                    tr("反转滚轮方向", "Invert scroll direction"),
                    None,
                    inv,
                    true,
                    pal,
                    on_glass,
                ) {
                    q.set_invert_scroll(!inv);
                }

                if q.show_swap_ctrl_cmd() {
                    let swap = q.effective_swap_ctrl_cmd();
                    if toggle_row(
                        ui,
                        Id::new("more_swap_ctrl_cmd"),
                        tr("互换 Ctrl / Cmd", "Swap Ctrl / Cmd"),
                        None,
                        swap,
                        true,
                        pal,
                        on_glass,
                    ) {
                        q.set_swap_ctrl_cmd(!swap);
                    }
                }

                ui.add_space(4.0);
                hsep(ui, pal.sep_for(on_glass));
                ui.add_space(4.0);
            }

            if menu_row(
                ui,
                ActionIcon::Terminal,
                pal.text2,
                tr("打开远程终端", "Open remote terminal"),
                Some("zsh"),
                pal.text3,
                false,
                pal,
                on_glass,
            )
            .clicked()
            {
                crate::term::open_for_session();
                self.set_popup(None);
            }

            if menu_row(
                ui,
                ActionIcon::Guide,
                pal.text2,
                tr("使用指南", "User guide"),
                Some(tr("按键对应", "Key map")),
                pal.text3,
                true,
                pal,
                on_glass,
            )
            .clicked()
            {
                self.more_view = MoreView::Guide;
            }
            return;
        }

        // Windows host More menu
        if input && !detached {
            let on = window::privacy_screen();
            let pending = window::pending_privacy();
            let hint = match pending {
                Some(true) => tr("开启中…", "Turning on…"),
                Some(false) => tr("关闭中…", "Turning off…"),
                None if on => tr("已开启", "On"),
                None => tr("已关闭", "Off"),
            };
            if menu_row(
                ui,
                ActionIcon::Privacy,
                if on { pal.green } else { pal.text2 },
                tr("隐私屏", "Privacy screen"),
                Some(hint),
                if on { pal.green_fg } else { pal.text3 },
                true,
                pal,
                on_glass,
            )
            .clicked()
            {
                self.more_view = MoreView::Privacy;
            }
        }

        if input {
            let gm_on = window::game_mouse::active();
            let gm_hint = hk_str(HotkeyAction::GameMouse);
            if menu_row(
                ui,
                ActionIcon::GameMouse,
                if gm_on { pal.green } else { pal.text2 },
                tr("游戏鼠标", "Game mouse"),
                gm_hint.as_deref(),
                pal.text3,
                false,
                pal,
                on_glass,
            )
            .clicked()
            {
                out.toggle_game_mouse = true;
                self.set_popup(None);
            }

            let sas_hint = hk_str(HotkeyAction::Sas);
            if menu_row(
                ui,
                ActionIcon::SendSas,
                pal.text2,
                tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"),
                sas_hint.as_deref(),
                pal.text3,
                false,
                pal,
                on_glass,
            )
            .clicked()
            {
                window::send_sas();
                self.set_popup(None);
            }

            let rel_lbl = if window::captured() {
                tr("释放键鼠", "Release input")
            } else {
                tr("恢复键鼠控制", "Resume input")
            };
            let rel_hint = hk_str(HotkeyAction::Release);
            if menu_row(
                ui,
                ActionIcon::Release,
                if window::captured() { pal.text2 } else { pal.amber },
                rel_lbl,
                rel_hint.as_deref(),
                pal.text3,
                false,
                pal,
                on_glass,
            )
            .clicked()
            {
                out.release_input = true;
                self.set_popup(None);
            }

            let q = quality::current();
            let inv = q.invert_scroll();
            if toggle_row(
                ui,
                Id::new("more_invert_scroll"),
                tr("反转滚轮方向", "Invert scroll direction"),
                None,
                inv,
                true,
                pal,
                on_glass,
            ) {
                q.set_invert_scroll(!inv);
            }

            ui.add_space(4.0);
            hsep(ui, pal.sep_for(on_glass));
            ui.add_space(4.0);
        }

        if menu_row(
            ui,
            ActionIcon::Terminal,
            pal.text2,
            tr("打开远程终端", "Open remote terminal"),
            Some("PowerShell"),
            pal.text3,
            false,
            pal,
            on_glass,
        )
        .clicked()
        {
            crate::term::open_for_session();
            self.set_popup(None);
        }

        if menu_row(
            ui,
            ActionIcon::Guide,
            pal.text2,
            tr("使用指南", "User guide"),
            Some(tr("快捷键", "Shortcuts")),
            pal.text3,
            true,
            pal,
            on_glass,
        )
        .clicked()
        {
            self.more_view = MoreView::Guide;
        }
    }

    fn popup_more_unlock(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        if sub_header(ui, tr("解锁屏幕", "Unlock screen"), pal, on_glass) {
            window::wipe_string(&mut self.unlock_password);
            self.more_view = MoreView::Main;
            return;
        }
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(tr(
                "输入对方系统密码以解锁；若仅处于无密码屏保，可直接点击画面唤醒。",
                "Enter the remote password to unlock; tap the screen directly for a passwordless screensaver.",
            ))
            .size(11.5)
            .color(pal.text2),
        );
        ui.add_space(8.0);

        let edit = ui.add(
            egui::TextEdit::singleline(&mut self.unlock_password)
                .password(true)
                .desired_width(f32::INFINITY)
                .hint_text(tr("输入解锁密码", "Password")),
        );
        let submit_enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

        if let Some((ok, msg)) = window::unlock_feedback() {
            ui.add_space(6.0);
            let color = if ok { pal.green_fg } else { pal.red_fg };
            ui.label(egui::RichText::new(msg).size(12.0).color(color));
        }

        ui.add_space(8.0);
        let can_submit = !self.unlock_password.is_empty();
        let clicked = ui
            .add_enabled(
                can_submit,
                egui::Button::new(tr("解锁", "Unlock")).min_size(egui::vec2(ui.available_width(), 30.0)),
            )
            .clicked();
        if (clicked || submit_enter) && can_submit {
            let secret = std::mem::take(&mut self.unlock_password);
            window::submit_unlock_password(secret);
        }
    }

    fn popup_more_privacy(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        if sub_header(ui, tr("隐私屏", "Privacy screen"), pal, on_glass) {
            self.more_view = MoreView::Main;
            return;
        }
        ui.add_space(8.0);

        if let Some(err) = window::privacy_error() {
            error_banner(ui, &err, pal, on_glass, || window::clear_privacy_error());
            ui.add_space(6.0);
        }

        draw_privacy_card(
            ui,
            pal,
            on_glass,
            tr("断开后自动锁屏并恢复对方显示", "Locks PC and restores display on disconnect"),
            tr("遮住对方桌面并阻止本地键鼠输入", "Covers the remote desktop and blocks local input"),
            tr("连接此电脑时自动开启", "Auto-enable on connect"),
            tr("断开后自动锁屏（不开隐私屏也生效）", "Auto-lock on disconnect (even without privacy)"),
        );

        let on = window::privacy_screen();
        let physical = window::privacy_physical();
        let allowed = window::privacy_allowed();
        let pending = window::pending_privacy();
        let q = quality::current();

        ui.add_space(8.0);
        hsep(ui, pal.sep_for(on_glass));
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("隐私方式", "Privacy mode")).size(11.5).color(pal.text3));
            if on {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new(tr("关闭隐私屏后可切换", "Turn off privacy to switch"))
                        .size(11.0)
                        .color(pal.text3),
                );
            }
        });
        ui.add_space(4.0);

        let overlay_selected = if on { !physical } else { q.privacy_overlay() };
        let mode_locked = on || pending.is_some() || !allowed;
        if radio_row(
            ui,
            tr("黑屏遮罩（兼容性强）", "Black-screen overlay (Best compatibility)"),
            overlay_selected,
            !mode_locked,
            pal,
            on_glass,
        )
        .clicked()
            && !mode_locked
        {
            q.set_privacy_overlay(true);
        }
        if radio_row(
            ui,
            tr("物理熄屏", "Physical screen off"),
            !overlay_selected,
            !mode_locked,
            pal,
            on_glass,
        )
        .clicked()
            && !mode_locked
        {
            q.set_privacy_overlay(false);
        }

        ui.add_space(8.0);
        hsep(ui, pal.sep_for(on_glass));
        ui.add_space(6.0);

        let guide_lines = [
            tr(
                "黑屏遮罩：叠加黑幕并隐藏光标，不改显示器布局。",
                "Black-screen overlay: covers local monitors and hides cursor without changing display layout.",
            ),
            tr(
                "物理熄屏：切到虚拟屏并断开本地屏，不可用时自动回退遮罩。",
                "Physical screen off: switches to a virtual display and disconnects local monitors; falls back to overlay if unavailable.",
            ),
            tr(
                "手动关闭仅解除隐私保护（不锁屏）；断线后恢复原屏幕并按断开策略锁屏。",
                "Turning off only removes privacy protection (no lock); disconnecting restores monitors and locks per disconnect policy.",
            ),
            tr(
                "本地应急：遮罩按 Ctrl+Alt+Del；熄屏异常可按 Ctrl+Alt+Del 注销或长按电源键重启恢复。",
                "Local recovery: press Ctrl+Alt+Del for overlay; use Ctrl+Alt+Del to sign out or hold the power button to reboot if screen-off gets stuck.",
            ),
        ];
        ui.spacing_mut().item_spacing.y = 4.0;
        for line in guide_lines {
            ui.label(egui::RichText::new(format!("· {line}")).size(11.0).color(pal.text2));
        }
    }

    fn popup_more_guide(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        if sub_header(ui, tr("使用指南", "User guide"), pal, on_glass) {
            self.more_view = MoreView::Main;
            return;
        }
        ui.add_space(6.0);

        let host_mac = quality::host_mac();
        let keys = self.cached_hotkeys.unwrap_or_default();
        let hk_label = |a: HotkeyAction| {
            keys.get(a)
                .map_or_else(|| tr("已禁用", "Disabled").to_owned(), |h| h.label())
        };

        let swap = quality::current().effective_swap_ctrl_cmd();
        if host_mac {
            ui.label(
                egui::RichText::new(tr("按键对应（本机 → Mac）", "Keys (here → Mac)"))
                    .size(11.5)
                    .color(pal.text3),
            );
            ui.add_space(4.0);
            for (pc, mac) in mac_keys::key_map_for(swap) {
                keycap_row(ui, pc, mac, false, pal, on_glass);
            }
            ui.add_space(6.0);
            hsep(ui, pal.sep_for(on_glass));
            ui.add_space(6.0);
        }

        ui.label(egui::RichText::new(tr("常用快捷键", "Shortcuts")).size(11.5).color(pal.text3));
        ui.add_space(4.0);

        let last_row = if host_mac {
            let base = if swap { "Ctrl+Alt+Esc" } else { "Win+Alt+Esc" };
            let fq_hint = match keys.get(HotkeyAction::Sas) {
                Some(h) => format!("{base} {} {}", tr("或", "or"), h.label()),
                None => base.to_owned(),
            };
            (tr("强制退出应用", "Force Quit"), fq_hint)
        } else {
            (tr("发送 Ctrl+Alt+Del", "Send Ctrl+Alt+Del"), hk_label(HotkeyAction::Sas))
        };
        let shortcuts = [
            (tr("老板模式", "Boss mode"), hk_label(HotkeyAction::Boss)),
            (tr("全屏 / 退出全屏", "Toggle fullscreen"), hk_label(HotkeyAction::Fullscreen)),
            (tr("释放键鼠（切回本机）", "Release mouse & keyboard"), hk_label(HotkeyAction::Release)),
            (tr("切换游戏鼠标", "Toggle game mouse"), hk_label(HotkeyAction::GameMouse)),
            (tr("退出游戏鼠标", "Leave game mouse"), tr("长按 Esc", "Hold Esc").to_owned()),
            (tr("退出远程会话", "Close remote session"), hk_label(HotkeyAction::Quit)),
            (tr("切换远端显示器", "Switch remote display"), "Ctrl+Alt+Shift+←/→/1-9".to_owned()),
            last_row,
        ];
        for (lbl, key) in shortcuts {
            keycap_row(ui, lbl, &key, false, pal, on_glass);
        }

        ui.add_space(6.0);
        hsep(ui, pal.sep_for(on_glass));
        ui.add_space(6.0);

        ui.label(egui::RichText::new(tr("操作提示", "Tips")).size(11.5).color(pal.text3));
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 3.0;
        if host_mac {
            let copy_tip = if swap {
                tr("复制粘贴照常按 Ctrl+C / Ctrl+V", "Copy and paste: Ctrl+C / Ctrl+V as usual")
            } else {
                tr(
                    "复制粘贴按 Super+C / Super+V（Ctrl / Cmd 未互换）",
                    "Copy and paste: Super+C / Super+V (Ctrl / Cmd not swapped)",
                )
            };
            ui.label(
                egui::RichText::new(format!("· {copy_tip}"))
                    .size(11.0)
                    .color(pal.text2),
            );
        }
        for tip in [
            tr("全屏：点击顶部白条展开工具栏，可左右拖动", "Fullscreen: click top pill to expand, drag to move"),
            tr("切回本机：窗口模式点窗外；释放后点画面恢复", "Switch back: click outside; click canvas to resume"),
        ] {
            ui.label(egui::RichText::new(format!("· {tip}")).size(11.0).color(pal.text2));
        }
    }

    fn popup_more_mac_keys(&mut self, ui: &mut egui::Ui, pal: Palette, on_glass: bool) {
        if sub_header(ui, tr("Mac 快捷键", "Mac shortcuts"), pal, on_glass) {
            self.more_view = MoreView::Main;
            return;
        }
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(tr(
                "点按发送到 Mac；右侧是本机键盘的按法",
                "Click to send; right: the same keys here",
            ))
            .size(11.0)
            .color(pal.text3),
        );
        ui.add_space(4.0);
        ui.spacing_mut().item_spacing.y = 2.0;

        let swap = quality::current().effective_swap_ctrl_cmd();
        for k in mac_keys::SHORTCUTS {
            let hint = k.pc_hint(swap);
            if keycap_row(ui, k.label(), &hint, true, pal, on_glass).clicked() {
                window::send_chord(k.scans);
                self.set_popup(None);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    light: bool,
    bar_bg: Color32,
    pop_bg: Color32,
    capsule_bg: Color32,
    capsule_border: Color32,
    text: Color32,
    text2: Color32,
    text3: Color32,
    sep: Color32,
    glass_sep: Color32,
    hover: Color32,
    glass_hover: Color32,
    down: Color32,
    glass_down: Color32,
    open: Color32,
    glass_open: Color32,
    card_bg: Color32,
    glass_card_bg: Color32,
    chip_bg: Color32,
    glass_chip_bg: Color32,
    chip_hover: Color32,
    glass_chip_hover: Color32,
    chip_edge: Color32,
    chip_on: Color32,
    chip_on_fg: Color32,
    slider_track: Color32,
    glass_slider_track: Color32,
    slider_fill: Color32,
    input_bg: Color32,
    glass_input_bg: Color32,
    input_edge: Color32,
    glass_input_edge: Color32,
    green: Color32,
    green_tint: Color32,
    glass_green_tint: Color32,
    green_fg: Color32,
    amber: Color32,
    amber_tint: Color32,
    glass_amber_tint: Color32,
    amber_fg: Color32,
    red: Color32,
    red_tint: Color32,
    glass_red_tint: Color32,
    red_fg: Color32,
    disc_bg: Color32,
    glass_disc_bg: Color32,
    disc_hover: Color32,
    disc_down: Color32,
    disc_fg: Color32,
    disc_hover_fg: Color32,
    close_hover: Color32,
    close_down: Color32,
    tag_host_bg: Color32,
    glass_tag_host_bg: Color32,
    tag_host_fg: Color32,
    tag_temp_bg: Color32,
    glass_tag_temp_bg: Color32,
    tag_temp_fg: Color32,
    tag_auto_bg: Color32,
    glass_tag_auto_bg: Color32,
    tag_auto_fg: Color32,
}

impl Palette {
    fn current() -> Self {
        if theme::light() {
            Self {
                light: true,
                bar_bg: Color32::from_rgb(0xf3, 0xf4, 0xf7),
                pop_bg: Color32::from_rgb(0xf7, 0xf8, 0xfb),
                capsule_bg: Color32::from_rgba_unmultiplied(0xf4, 0xf6, 0xfa, 238),
                capsule_border: Color32::from_rgba_unmultiplied(0x18, 0x1c, 0x24, 34),
                text: Color32::from_rgb(0x1d, 0x1d, 0x1f),
                text2: Color32::from_rgb(0x4f, 0x52, 0x5c),
                text3: Color32::from_rgb(0x76, 0x79, 0x85),
                sep: Color32::from_rgb(0xdc, 0xdd, 0xe3),
                glass_sep: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                hover: Color32::from_rgb(0xe4, 0xe6, 0xed),
                glass_hover: Color32::from_rgba_unmultiplied(0, 0, 0, 15),
                down: Color32::from_rgb(0xd9, 0xdc, 0xe4),
                glass_down: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                open: Color32::from_rgb(0xe1, 0xe4, 0xec),
                glass_open: Color32::from_rgba_unmultiplied(0, 0, 0, 26),
                card_bg: Color32::from_rgb(0xed, 0xef, 0xf4),
                glass_card_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 12),
                chip_bg: Color32::from_rgb(0xed, 0xef, 0xf4),
                glass_chip_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 15),
                chip_hover: Color32::from_rgb(0xe2, 0xe5, 0xec),
                glass_chip_hover: Color32::from_rgba_unmultiplied(0, 0, 0, 28),
                chip_edge: Color32::from_rgb(0xd7, 0xda, 0xe3),
                chip_on: Color32::from_rgb(0x1d, 0x1d, 0x1f),
                chip_on_fg: Color32::WHITE,
                slider_track: Color32::from_rgb(0xd8, 0xdb, 0xe3),
                glass_slider_track: Color32::from_rgba_unmultiplied(0, 0, 0, 36),
                slider_fill: Color32::from_rgb(0x1d, 0x1d, 0x1f),
                input_bg: Color32::from_rgb(0xf1, 0xf3, 0xf7),
                glass_input_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 158),
                input_edge: Color32::from_rgb(0xd0, 0xd4, 0xde),
                glass_input_edge: Color32::from_rgba_unmultiplied(0, 0, 0, 36),
                green: Color32::from_rgb(0x28, 0xb4, 0x4c),
                green_tint: Color32::from_rgb(0xe3, 0xf6, 0xe8),
                glass_green_tint: Color32::from_rgba_unmultiplied(0x28, 0xb4, 0x4c, 36),
                green_fg: Color32::from_rgb(0x1e, 0x8e, 0x3e),
                amber: Color32::from_rgb(0xf0, 0x8c, 0x00),
                amber_tint: Color32::from_rgb(0xff, 0xf3, 0xde),
                glass_amber_tint: Color32::from_rgba_unmultiplied(0xf0, 0x8c, 0x00, 36),
                amber_fg: Color32::from_rgb(0xb8, 0x62, 0x00),
                red: Color32::from_rgb(0xff, 0x3b, 0x30),
                red_tint: Color32::from_rgb(0xfd, 0xeb, 0xec),
                glass_red_tint: Color32::from_rgba_unmultiplied(0xff, 0x3b, 0x30, 36),
                red_fg: Color32::from_rgb(0xd9, 0x2d, 0x20),
                disc_bg: Color32::from_rgb(0xfd, 0xeb, 0xec),
                glass_disc_bg: Color32::from_rgba_unmultiplied(0xff, 0x3b, 0x30, 38),
                disc_hover: Color32::from_rgb(0xff, 0x3b, 0x30),
                disc_down: Color32::from_rgb(0xd7, 0x32, 0x28),
                disc_fg: Color32::from_rgb(0xd9, 0x2d, 0x20),
                disc_hover_fg: Color32::WHITE,
                close_hover: Color32::from_rgb(0xc4, 0x2b, 0x1c),
                close_down: Color32::from_rgb(0xa8, 0x2a, 0x1c),
                tag_host_bg: Color32::from_rgb(0xe4, 0xe6, 0xec),
                glass_tag_host_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 17),
                tag_host_fg: Color32::from_rgb(0x2c, 0x2e, 0x34),
                tag_temp_bg: Color32::from_rgb(0xed, 0xe6, 0xff),
                glass_tag_temp_bg: Color32::from_rgba_unmultiplied(0x6d, 0x47, 0xd9, 32),
                tag_temp_fg: Color32::from_rgb(0x6d, 0x47, 0xd9),
                tag_auto_bg: Color32::from_rgb(0xdf, 0xf5, 0xe5),
                glass_tag_auto_bg: Color32::from_rgba_unmultiplied(0x28, 0xb4, 0x4c, 34),
                tag_auto_fg: Color32::from_rgb(0x1e, 0x8e, 0x3e),
            }
        } else {
            Self {
                light: false,
                bar_bg: Color32::from_rgb(0x1b, 0x1d, 0x24),
                pop_bg: Color32::from_rgb(0x22, 0x25, 0x2e),
                capsule_bg: Color32::from_rgba_unmultiplied(0x1b, 0x1d, 0x26, 236),
                capsule_border: Color32::from_rgba_unmultiplied(0xff, 0xff, 0xff, 34),
                text: Color32::from_rgb(0xf5, 0xf5, 0xf7),
                text2: Color32::from_rgb(0xb4, 0xb8, 0xc4),
                text3: Color32::from_rgb(0x82, 0x86, 0x94),
                sep: Color32::from_rgb(0x32, 0x35, 0x40),
                glass_sep: Color32::from_rgba_unmultiplied(255, 255, 255, 31),
                hover: Color32::from_rgb(0x2e, 0x31, 0x3c),
                glass_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 28),
                down: Color32::from_rgb(0x25, 0x27, 0x30),
                glass_down: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                open: Color32::from_rgb(0x31, 0x34, 0x40),
                glass_open: Color32::from_rgba_unmultiplied(255, 255, 255, 41),
                card_bg: Color32::from_rgb(0x2b, 0x2e, 0x38),
                glass_card_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
                chip_bg: Color32::from_rgb(0x31, 0x34, 0x3f),
                glass_chip_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 23),
                chip_hover: Color32::from_rgb(0x3c, 0x40, 0x4d),
                glass_chip_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 41),
                chip_edge: Color32::from_rgb(0x42, 0x46, 0x54),
                chip_on: Color32::from_rgb(0xf5, 0xf5, 0xf7),
                chip_on_fg: Color32::from_rgb(0x14, 0x15, 0x19),
                slider_track: Color32::from_rgb(0x3d, 0x40, 0x4d),
                glass_slider_track: Color32::from_rgba_unmultiplied(255, 255, 255, 46),
                slider_fill: Color32::from_rgb(0xf5, 0xf5, 0xf7),
                input_bg: Color32::from_rgb(0x1a, 0x1c, 0x23),
                glass_input_bg: Color32::from_rgba_unmultiplied(0, 0, 0, 72),
                input_edge: Color32::from_rgb(0x3c, 0x3f, 0x4c),
                glass_input_edge: Color32::from_rgba_unmultiplied(255, 255, 255, 36),
                green: Color32::from_rgb(0x30, 0xd1, 0x58),
                green_tint: Color32::from_rgb(0x1f, 0x38, 0x29),
                glass_green_tint: Color32::from_rgba_unmultiplied(0x30, 0xd1, 0x58, 44),
                green_fg: Color32::from_rgb(0x6e, 0xe5, 0x9a),
                amber: Color32::from_rgb(0xff, 0xb3, 0x40),
                amber_tint: Color32::from_rgb(0x3c, 0x30, 0x1c),
                glass_amber_tint: Color32::from_rgba_unmultiplied(0xff, 0xb3, 0x40, 44),
                amber_fg: Color32::from_rgb(0xff, 0xc8, 0x65),
                red: Color32::from_rgb(0xff, 0x45, 0x3a),
                red_tint: Color32::from_rgb(0x3f, 0x23, 0x27),
                glass_red_tint: Color32::from_rgba_unmultiplied(0xff, 0x45, 0x3a, 52),
                red_fg: Color32::from_rgb(0xff, 0x75, 0x6c),
                disc_bg: Color32::from_rgb(0x3c, 0x23, 0x27),
                glass_disc_bg: Color32::from_rgba_unmultiplied(0xff, 0x45, 0x3a, 61),
                disc_hover: Color32::from_rgb(0xff, 0x45, 0x3a),
                disc_down: Color32::from_rgb(0xd7, 0x3a, 0x30),
                disc_fg: Color32::from_rgb(0xff, 0x75, 0x6c),
                disc_hover_fg: Color32::WHITE,
                close_hover: Color32::from_rgb(0xc4, 0x2b, 0x1c),
                close_down: Color32::from_rgb(0xa8, 0x2a, 0x1c),
                tag_host_bg: Color32::from_rgb(0x31, 0x34, 0x40),
                glass_tag_host_bg: Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                tag_host_fg: Color32::from_rgb(0xe6, 0xe7, 0xec),
                tag_temp_bg: Color32::from_rgb(0x35, 0x30, 0x4a),
                glass_tag_temp_bg: Color32::from_rgba_unmultiplied(0x9c, 0x82, 0xff, 52),
                tag_temp_fg: Color32::from_rgb(0xc8, 0xba, 0xff),
                tag_auto_bg: Color32::from_rgb(0x1f, 0x38, 0x29),
                glass_tag_auto_bg: Color32::from_rgba_unmultiplied(0x30, 0xd1, 0x58, 46),
                tag_auto_fg: Color32::from_rgb(0x7c, 0xe3, 0x9c),
            }
        }
    }

    fn hover_for(self, g: bool) -> Color32 { if g { self.glass_hover } else { self.hover } }
    fn down_for(self, g: bool) -> Color32 { if g { self.glass_down } else { self.down } }
    fn open_for(self, g: bool) -> Color32 { if g { self.glass_open } else { self.open } }
    fn sep_for(self, g: bool) -> Color32 { if g { self.glass_sep } else { self.sep } }
    fn card_bg_for(self, g: bool) -> Color32 { if g { self.glass_card_bg } else { self.card_bg } }
    fn chip_bg_for(self, g: bool) -> Color32 { if g { self.glass_chip_bg } else { self.chip_bg } }
    fn chip_hover_for(self, g: bool) -> Color32 { if g { self.glass_chip_hover } else { self.chip_hover } }
    fn disc_bg_for(self, g: bool) -> Color32 { if g { self.glass_disc_bg } else { self.disc_bg } }
    fn slider_track_for(self, g: bool) -> Color32 { if g { self.glass_slider_track } else { self.slider_track } }
    fn input_bg_for(self, g: bool) -> Color32 { if g { self.glass_input_bg } else { self.input_bg } }
    fn input_edge_for(self, g: bool) -> Color32 { if g { self.glass_input_edge } else { self.input_edge } }
    fn green_tint_for(self, g: bool) -> Color32 { if g { self.glass_green_tint } else { self.green_tint } }
    fn amber_tint_for(self, g: bool) -> Color32 { if g { self.glass_amber_tint } else { self.amber_tint } }
    fn red_tint_for(self, g: bool) -> Color32 { if g { self.glass_red_tint } else { self.red_tint } }
    fn tag_host_bg_for(self, g: bool) -> Color32 { if g { self.glass_tag_host_bg } else { self.tag_host_bg } }
    fn tag_temp_bg_for(self, g: bool) -> Color32 { if g { self.glass_tag_temp_bg } else { self.tag_temp_bg } }
    fn tag_auto_bg_for(self, g: bool) -> Color32 { if g { self.glass_tag_auto_bg } else { self.tag_auto_bg } }

    fn glass_shadow(self) -> Shadow {
        Shadow {
            offset: [0, 10],
            blur: 28,
            spread: 0,
            color: if self.light {
                Color32::from_rgba_unmultiplied(0x18, 0x1c, 0x24, 38)
            } else {
                Color32::from_rgba_unmultiplied(0, 0, 0, 95)
            },
        }
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

fn mbps_text(kbps: u32) -> String {
    let m = kbps as f64 / 1000.0;
    if m < 10.0 { format!("{m:.1}") } else { format!("{m:.0}") }
}

fn picture_menu_footer() -> String {
    match quality::streaming() {
        None => tr("等对方发来画面…", "Waiting for remote display…").into(),
        Some(((w, h), s)) => {
            if is_en() {
                format!(
                    "Now {w}×{h} · {} fps · max {} Mbps{}",
                    s.fps,
                    mbps_text(s.max_kbps),
                    if s.yuv444 { " · Sharp text" } else { "" }
                )
            } else {
                format!(
                    "现在 {w}×{h} · {} 帧/秒 · 最高 {} Mbps{}",
                    s.fps,
                    mbps_text(s.max_kbps),
                    if s.yuv444 { " · 文字清晰" } else { "" }
                )
            }
        }
    }
}

fn audio_menu_footer() -> String {
    let c = audio::choice();
    let host_muted = audio::host_muted();
    if !c.enabled {
        return if host_muted {
            tr("未传回本机 · 对方已静音", "Remote audio off · Host muted").into()
        } else {
            tr("未传回本机", "Remote audio off").into()
        };
    }
    let ch = if c.channels == 1 { tr("单声道", "Mono") } else { tr("立体声", "Stereo") };
    let rate_hz = audio::active_rate_hz();
    let rate_str = if rate_hz.is_multiple_of(1000) {
        format!("{} kHz", rate_hz / 1000)
    } else {
        format!("{:.1} kHz", rate_hz as f32 / 1000.0)
    };
    let q = if c.lossless { tr("无损 PCM", "Lossless PCM") } else { "Opus" };
    let mute = if host_muted { tr(" · 对方已静音", " · Host muted") } else { "" };
    format!("{q} · {ch} · {rate_str}{mute}")
}

fn disconnect_label() -> &'static str {
    if window::detached() {
        tr("关闭", "Close")
    } else {
        tr("断开", "Disconnect")
    }
}

fn status_chip_text(fullscreen: bool) -> Option<&'static str> {
    if window::input() && !window::captured() {
        Some(if fullscreen {
            tr("已释放", "Released")
        } else {
            tr("键鼠已释放，点画面继续", "Input released — click screen to resume")
        })
    } else if window::game_mouse::active() {
        Some(tr("游戏鼠标", "Game Mouse"))
    } else {
        None
    }
}

/// Compact badge text in full-screen when healthy (e.g. "3 ms" instead of "局域网直连 · 3 ms").
fn badge_display_text(info: &Info, fullscreen: bool) -> &str {
    if let Some(closed) = info.closed.as_deref().filter(|s| !s.is_empty()) {
        return closed;
    }
    if info.badge.is_empty() {
        return tr("连接中", "Connecting");
    }
    if fullscreen && info.tone == Tone::Good && !info.hold {
        info.badge.rsplit_once(" · ").map_or(info.badge.as_str(), |(_, tail)| tail)
    } else {
        info.badge.as_str()
    }
}

/// Reserves at least 3-digit latency width ("888 ms") so the top bar does not
/// jump horizontally when RTT fluctuates across 1/2/3 digits.
fn stable_badge_text_width(painter: &egui::Painter, text: &str, font: FontId) -> f32 {
    let mut w = painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x;
    if let Some(before_ms) = text.strip_suffix(" ms") {
        let prefix = before_ms.trim_end_matches(|ch: char| ch.is_ascii_digit());
        if prefix.len() < before_ms.len() {
            let sample = format!("{prefix}888 ms");
            w = w.max(painter.layout_no_wrap(sample, font, Color32::WHITE).size().x);
        }
    }
    w.ceil()
}

fn single_line(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = max_width.max(1.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    painter.layout_job(job)
}

fn icon_tooltip(icon: BarIcon, privacy_screen: bool) -> String {
    let host_mac = quality::host_mac();
    match icon {
        BarIcon::Monitor => {
            let (current, count) = window::monitors();
            if count == 0 {
                tr("屏幕：无可用屏幕", "Displays: none available").into()
            } else if window::detached() {
                if is_en() {
                    format!("Display {}/{count} (switch display for this window)", current + 1)
                } else {
                    format!("屏幕 {}/{count}（切换此窗口显示的屏幕）", current + 1)
                }
            } else if host_mac {
                if is_en() {
                    format!("Display {}/{count} (switch, pull windows)", current + 1)
                } else {
                    format!("屏幕 {}/{count}（切屏、拉窗口）", current + 1)
                }
            } else if is_en() {
                format!("Display {}/{count} (switch, virtual displays)", current + 1)
            } else {
                format!("屏幕 {}/{count}（切屏、虚拟屏）", current + 1)
            }
        }
        BarIcon::Quality => tr("画面：分辨率、帧率、码率", "Display: resolution, frame rate, bitrate").into(),
        BarIcon::Audio => {
            let main = if audio::viewer_enabled() {
                tr("声音：点开调音量，右键静音", "Audio: click for settings, right-click to mute")
            } else {
                tr("声音：已静音（点开设置，右键恢复）", "Audio: muted (click for settings, right-click to unmute)")
            };
            if audio::host_muted() {
                if is_en() {
                    format!("{main} · Host speakers muted")
                } else {
                    format!("{main} · 对方扬声器已静音")
                }
            } else {
                main.into()
            }
        }
        BarIcon::More => {
            if window::detached() {
                if host_mac {
                    tr("更多：Mac 快捷键、终端、指南", "More: Mac shortcuts, terminal, guide").into()
                } else {
                    tr("更多：Ctrl+Alt+Del、终端、指南", "More: Ctrl+Alt+Del, terminal, guide").into()
                }
            } else {
                let base = if host_mac {
                    tr(
                        "更多：隐私屏、锁屏、Mac 快捷键、终端",
                        "More: privacy screen, auto-lock, Mac shortcuts, terminal",
                    )
                } else {
                    tr(
                        "更多：隐私屏、锁屏、Ctrl+Alt+Del、终端",
                        "More: privacy screen, auto-lock, Ctrl+Alt+Del, terminal",
                    )
                };
                if privacy_screen {
                    if is_en() {
                        if !host_mac && window::privacy_physical() {
                            format!("Privacy screen ON (physical display off) · {base}")
                        } else {
                            format!("Privacy screen ON · {base}")
                        }
                    } else {
                        format!("隐私屏已开启 · {base}")
                    }
                } else {
                    base.into()
                }
            }
        }
        BarIcon::Fullscreen(true) => tr("退出全屏", "Exit full screen").into(),
        BarIcon::Fullscreen(false) => tr("全屏", "Full screen").into(),
    }
}

/// Icon-only toolbar button drawn with 16x16 vector paths.
fn icon_btn(
    ui: &mut egui::Ui,
    icon: BarIcon,
    active: bool,
    fullscreen: bool,
    on_glass: bool,
    privacy_screen: bool,
    pal: Palette,
) -> egui::Response {
    let h = if fullscreen { ICON_H_FULL } else { ICON_H_WIN };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ICON_W, h), Sense::click());
    let hot = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let rad = CornerRadius::same((h * 0.5).round() as u8);

    let fill = if down {
        Some(pal.down_for(on_glass))
    } else if hot {
        Some(pal.hover_for(on_glass))
    } else if active {
        Some(pal.open_for(on_glass))
    } else {
        None
    };

    let p = ui.painter();
    if let Some(fill) = fill {
        p.rect_filled(rect, rad, fill);
    }

    let color = if icon == BarIcon::More && privacy_screen {
        pal.green
    } else if hot || active {
        pal.text
    } else {
        pal.text2
    };

    let ox = rect.center().x - 8.0;
    let oy = rect.center().y - 8.0;
    let pt = |x: f32, y: f32| Pos2::new(ox + x, oy + y);
    let stroke = Stroke::new(1.5, color);
    let poly = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke));
    };
    let frame = |l: f32, t: f32, r: f32, b: f32| {
        poly(&[(l, t), (r, t), (r, b), (l, b), (l, t)]);
    };

    match icon {
        BarIcon::Monitor => {
            frame(1.8, 2.8, 14.2, 10.8);
            poly(&[(8.0, 10.8), (8.0, 13.5)]);
            poly(&[(5.5, 13.5), (10.5, 13.5)]);
        }
        BarIcon::Quality => {
            for (y, k) in [(4.0, 10.5), (8.0, 5.0), (12.0, 9.0)] {
                poly(&[(1.5, y), (k - 1.8, y)]);
                poly(&[(k + 1.8, y), (14.5, y)]);
                frame(k - 1.8, y - 1.8, k + 1.8, y + 1.8);
            }
        }
        BarIcon::Audio => {
            poly(&[(2.2, 6.2), (4.6, 6.2), (8.0, 3.2), (8.0, 12.8), (4.6, 9.8), (2.2, 9.8), (2.2, 6.2)]);
            if audio::viewer_enabled() {
                poly(&[(10.2, 5.8), (11.2, 8.0), (10.2, 10.2)]);
                poly(&[(12.2, 3.8), (13.8, 8.0), (12.2, 12.2)]);
            } else {
                poly(&[(10.2, 6.0), (13.8, 10.0)]);
                poly(&[(13.8, 6.0), (10.2, 10.0)]);
            }
            if audio::host_muted() {
                let rim_col = fill.unwrap_or(if fullscreen { pal.capsule_bg } else { pal.bar_bg });
                let dot_pos = pt(13.8, 2.2);
                p.circle(dot_pos, 2.4, pal.amber, Stroke::new(1.0, rim_col));
            }
        }
        BarIcon::More => {
            for x in [3.0, 8.0, 13.0] {
                p.circle_filled(pt(x, 8.0), 1.25, color);
            }
            if privacy_screen {
                p.circle_filled(Pos2::new(rect.right() - 5.0, rect.top() + 5.0), 3.0, pal.green);
            }
        }
        BarIcon::Fullscreen(true) => {
            poly(&[(6.0, 2.5), (6.0, 6.0), (2.5, 6.0)]);
            poly(&[(10.0, 2.5), (10.0, 6.0), (13.5, 6.0)]);
            poly(&[(13.5, 10.0), (10.0, 10.0), (10.0, 13.5)]);
            poly(&[(2.5, 10.0), (6.0, 10.0), (6.0, 13.5)]);
        }
        BarIcon::Fullscreen(false) => {
            poly(&[(2.5, 6.0), (2.5, 2.5), (6.0, 2.5)]);
            poly(&[(10.0, 2.5), (13.5, 2.5), (13.5, 6.0)]);
            poly(&[(13.5, 10.0), (13.5, 13.5), (10.0, 13.5)]);
            poly(&[(6.0, 13.5), (2.5, 13.5), (2.5, 10.0)]);
        }
    }

    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn disconnect_btn(
    ui: &mut egui::Ui,
    label: &str,
    fullscreen: bool,
    on_glass: bool,
    pal: Palette,
) -> egui::Response {
    let font = FontId::proportional(12.0);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), pal.disc_fg).size().x;
    let h = if fullscreen { DISC_H_FULL } else { DISC_H_WIN };
    let min_w = if fullscreen { DISC_MIN_W_FULL } else { DISC_MIN_W_WIN };
    let w = min_w.max(text_w + 22.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click());

    let hot = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let fill = match (hot, down) {
        (true, true) => pal.disc_down,
        (true, false) => pal.disc_hover,
        _ => pal.disc_bg_for(on_glass),
    };
    let fg = if hot { pal.disc_hover_fg } else { pal.disc_fg };
    let rad = CornerRadius::same((h * 0.5).round() as u8);

    let p = ui.painter();
    p.rect_filled(rect, rad, fill);
    p.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// 46px-wide pixel-snapped vector caption button matching Windows & lobby chrome.rs.
fn caption_btn(ui: &mut egui::Ui, rect: Rect, kind: CapBtn, maxed: bool, pal: Palette) -> egui::Response {
    let id = Id::new(("rc_cap_btn", kind as u8));
    let resp = ui.interact(rect, id, Sense::click());
    let hot = resp.hovered();
    let down = resp.is_pointer_button_down_on();
    let close = kind == CapBtn::Close;
    let p = ui.painter();

    if hot {
        let bg = match (close, down) {
            (true, false) => pal.close_hover,
            (true, true) => pal.close_down,
            (false, false) => pal.hover,
            (false, true) => pal.down,
        };
        p.rect_filled(rect, CornerRadius::ZERO, bg);
    }

    let fg = if hot && close {
        Color32::WHITE
    } else if hot {
        pal.text
    } else {
        pal.text2
    };

    let ppp = ui.ctx().pixels_per_point();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let half = 0.5 / ppp;
    let c = Pos2::new(snap(rect.center().x) + half, snap(rect.center().y) + half);
    let s = snap(5.0);
    let stroke = Stroke::new(1.1, fg);

    match kind {
        CapBtn::Min => {
            p.line_segment([c - vec2(s, 0.0), c + vec2(s, 0.0)], stroke);
        }
        CapBtn::Max if maxed => {
            let o = snap(2.0);
            let front = Rect::from_min_max(c + vec2(-s, -s + o), c + vec2(s - o, s));
            p.rect_stroke(front, 0.0, stroke, StrokeKind::Middle);
            p.add(Shape::line(
                vec![
                    c + vec2(-s + o, -s + o),
                    c + vec2(-s + o, -s),
                    c + vec2(s, -s),
                    c + vec2(s, s - o),
                    c + vec2(s - o, s - o),
                ],
                stroke,
            ));
        }
        CapBtn::Max => {
            let sq = Rect::from_center_size(c, vec2(s * 2.0, s * 2.0));
            p.rect_stroke(sq, 0.0, stroke, StrokeKind::Middle);
        }
        CapBtn::Close => {
            p.line_segment([c + vec2(-s, -s), c + vec2(s, s)], stroke);
            p.line_segment([c + vec2(s, -s), c + vec2(-s, s)], stroke);
        }
    }
    resp
}

/// Pill-style chip button (`rounding = CHIP_H / 2`, borderless on glass).
fn chip_btn(ui: &mut egui::Ui, label: &str, on: bool, pal: Palette, on_glass: bool) -> egui::Response {
    let font = FontId::proportional(11.5);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), pal.text).size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(text_w + 20.0, CHIP_H), Sense::click());
    let hot = resp.hovered();
    let rad = CornerRadius::same((CHIP_H * 0.5).round() as u8);
    let (bg, fg, stroke) = if on {
        (pal.chip_on, pal.chip_on_fg, Stroke::NONE)
    } else if on_glass {
        (
            if hot { pal.glass_chip_hover } else { pal.glass_chip_bg },
            pal.text,
            Stroke::NONE,
        )
    } else {
        (
            if hot { pal.chip_hover } else { pal.chip_bg },
            pal.text,
            Stroke::new(1.0, pal.chip_edge),
        )
    };
    let p = ui.painter();
    p.rect(rect, rad, bg, stroke, StrokeKind::Inside);
    p.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn primary_pill_btn(
    ui: &mut egui::Ui,
    label: &str,
    enabled: bool,
    height: f32,
    pal: Palette,
) -> egui::Response {
    let font = FontId::proportional(12.0);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE).size().x;
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(text_w + 26.0, height),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let bg = if !enabled {
        pal.chip_on.gamma_multiply(0.38)
    } else if resp.is_pointer_button_down_on() {
        pal.chip_on.gamma_multiply(0.82)
    } else if resp.hovered() {
        pal.chip_on.gamma_multiply(0.92)
    } else {
        pal.chip_on
    };
    let fg = if enabled { pal.chip_on_fg } else { pal.chip_on_fg.gamma_multiply(0.6) };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same((height * 0.5).round() as u8), bg);
    p.text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn ghost_pill_btn(
    ui: &mut egui::Ui,
    label: &str,
    height: f32,
    pal: Palette,
    on_glass: bool,
) -> egui::Response {
    let font = FontId::proportional(12.0);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), pal.text2).size().x;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(text_w + 22.0, height), Sense::click());
    let bg = if resp.is_pointer_button_down_on() {
        Some(pal.down_for(on_glass))
    } else if resp.hovered() {
        Some(pal.hover_for(on_glass))
    } else {
        None
    };
    let p = ui.painter();
    if let Some(bg) = bg {
        p.rect_filled(rect, CornerRadius::same((height * 0.5).round() as u8), bg);
    }
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        font,
        if resp.hovered() { pal.text } else { pal.text2 },
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Custom-painted iOS/macOS pill toggle switch (`32x18` capsule with animated sliding white knob).
fn apple_toggle(
    ui: &mut egui::Ui,
    id: Id,
    on: bool,
    enabled: bool,
    pal: Palette,
    on_glass: bool,
) -> egui::Response {
    let size = Vec2::new(32.0, 18.0);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let t = ui.ctx().animate_bool_with_time(id, on, 0.14);
    let off_bg = pal.slider_track_for(on_glass);
    let on_bg = pal.green;
    let track_col = off_bg.lerp_to_gamma(on_bg, t);
    let track_col = if enabled { track_col } else { track_col.gamma_multiply(0.55) };

    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(9), track_col);

    let knob_r = 7.0;
    let knob_x = egui::lerp((rect.left() + 9.0)..=(rect.right() - 9.0), t);
    let knob_c = Pos2::new(knob_x, rect.center().y);
    p.circle_filled(
        knob_c + Vec2::new(0.0, 0.8),
        knob_r,
        Color32::from_rgba_unmultiplied(0, 0, 0, if pal.light { 36 } else { 64 }),
    );
    let knob_col = if enabled { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.75) };
    p.circle_filled(knob_c, knob_r, knob_col);

    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

#[allow(clippy::too_many_arguments)]
fn toggle_row(
    ui: &mut egui::Ui,
    id: Id,
    label: &str,
    aux: Option<&str>,
    on: bool,
    enabled: bool,
    pal: Palette,
    on_glass: bool,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 30.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let p = ui.painter();
    if enabled {
        if resp.is_pointer_button_down_on() {
            p.rect_filled(rect, CornerRadius::same(8), pal.down_for(on_glass));
        } else if resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(8), pal.hover_for(on_glass));
        }
    }

    let sw_rect = Rect::from_min_size(
        Pos2::new(rect.right() - 38.0, rect.center().y - 9.0),
        Vec2::new(32.0, 18.0),
    );
    let t = ui.ctx().animate_bool_with_time(id, on, 0.14);
    let track_col = pal.slider_track_for(on_glass).lerp_to_gamma(pal.green, t);
    let track_col = if enabled { track_col } else { track_col.gamma_multiply(0.55) };
    p.rect_filled(sw_rect, CornerRadius::same(9), track_col);
    let knob_x = egui::lerp((sw_rect.left() + 9.0)..=(sw_rect.right() - 9.0), t);
    let knob_c = Pos2::new(knob_x, sw_rect.center().y);
    p.circle_filled(
        knob_c + Vec2::new(0.0, 0.8),
        7.0,
        Color32::from_rgba_unmultiplied(0, 0, 0, if pal.light { 36 } else { 64 }),
    );
    p.circle_filled(
        knob_c,
        7.0,
        if enabled { Color32::WHITE } else { Color32::WHITE.gamma_multiply(0.75) },
    );

    let mut text_r = sw_rect.left() - 8.0;
    if let Some(aux_txt) = aux {
        let af = FontId::proportional(11.0);
        let aw = p.layout_no_wrap(aux_txt.to_owned(), af.clone(), pal.text3).size().x;
        p.text(Pos2::new(text_r, rect.center().y), Align2::RIGHT_CENTER, aux_txt, af, pal.text3);
        text_r -= aw + 8.0;
    }

    let text_col = if enabled { pal.text2 } else { pal.text3 };
    let max_w = (text_r - (rect.left() + 8.0)).max(20.0);
    let g = single_line(p, label, FontId::proportional(12.0), text_col, max_w);
    p.galley(Pos2::new(rect.left() + 8.0, rect.center().y - g.size().y * 0.5), g, text_col);

    enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Custom-painted Apple volume slider row: label | 4pt rounded track + active fill + crisp thumb | `{pct}%`.
#[allow(clippy::too_many_arguments)]
fn slider_row(
    ui: &mut egui::Ui,
    id: Id,
    label_w: f32,
    label: &str,
    value: &mut u8,
    amber_at_zero: bool,
    pal: Palette,
    on_glass: bool,
) -> (bool, bool) {
    let row_h = 30.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
    let cy = rect.center().y;
    let p = ui.painter();

    p.text(
        Pos2::new(rect.left(), cy),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        pal.text2,
    );

    let val_w = 38.0;
    let track_l = rect.left() + label_w + 6.0;
    let track_r = (rect.right() - val_w - 10.0).max(track_l + 40.0);
    let hit_rect = Rect::from_min_max(
        Pos2::new(track_l - 6.0, rect.top() + 2.0),
        Pos2::new(track_r + 6.0, rect.bottom() - 2.0),
    );
    let resp = ui
        .interact(hit_rect, id, Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);

    let mut changed = false;
    if (resp.dragged() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let frac = ((pos.x - track_l) / (track_r - track_l)).clamp(0.0, 1.0);
        let next = (frac * 100.0).round() as u8;
        if next != *value {
            *value = next;
            changed = true;
        }
    }
    let done = resp.drag_stopped() || resp.clicked();

    let pct = (*value).min(100);
    let frac = f32::from(pct) / 100.0;
    let knob_x = track_l + (track_r - track_l) * frac;
    let track_rect = Rect::from_min_max(Pos2::new(track_l, cy - 2.0), Pos2::new(track_r, cy + 2.0));
    p.rect_filled(track_rect, CornerRadius::same(2), pal.slider_track_for(on_glass));
    if knob_x > track_l + 0.5 {
        let fill_rect = Rect::from_min_max(Pos2::new(track_l, cy - 2.0), Pos2::new(knob_x, cy + 2.0));
        p.rect_filled(fill_rect, CornerRadius::same(2), pal.slider_fill.gamma_multiply(0.92));
    }

    let active = resp.hovered() || resp.dragged();
    let knob_r = if active { 7.0 } else { 6.0 };
    let host_muted = amber_at_zero && pct == 0;
    let knob_fill = if host_muted { pal.amber } else { Color32::WHITE };
    p.circle_filled(
        Pos2::new(knob_x, cy + 0.9),
        knob_r,
        Color32::from_rgba_unmultiplied(0, 0, 0, if pal.light { 38 } else { 72 }),
    );
    let rim = if pal.light {
        Stroke::new(0.8, Color32::from_rgba_unmultiplied(0, 0, 0, 42))
    } else {
        Stroke::NONE
    };
    p.circle(Pos2::new(knob_x, cy), knob_r, knob_fill, rim);

    let val_col = if host_muted {
        pal.amber_fg
    } else if pct > 0 {
        pal.text
    } else {
        pal.text2
    };
    p.text(
        Pos2::new(rect.right(), cy),
        Align2::RIGHT_CENTER,
        format!("{pct}%"),
        FontId::proportional(12.0),
        val_col,
    );

    (changed, done)
}

fn labeled_row(
    ui: &mut egui::Ui,
    label_w: f32,
    label: &str,
    pal: Palette,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (lrect, _) = ui.allocate_exact_size(Vec2::new(label_w, CHIP_H), Sense::hover());
        if !label.is_empty() {
            ui.painter().text(
                Pos2::new(lrect.left(), lrect.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(12.0),
                pal.text2,
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::splat(5.0);
            add_contents(ui);
        });
    });
}

fn numeric_input(
    ui: &mut egui::Ui,
    buf: &mut String,
    max_len: usize,
    width: f32,
    pal: Palette,
    on_glass: bool,
) {
    let frame = egui::Frame::NONE
        .fill(pal.input_bg_for(on_glass))
        .corner_radius(CornerRadius::same(8))
        .stroke(Stroke::new(1.0, pal.input_edge_for(on_glass)))
        .inner_margin(egui::Margin::symmetric(8, 4));
    frame.show(ui, |ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(buf)
                .desired_width(width - 16.0)
                .frame(egui::Frame::NONE)
                .font(FontId::proportional(12.0))
                .text_color(pal.text)
                .horizontal_align(Align::Center),
        );
        if resp.changed() {
            buf.retain(|c| c.is_ascii_digit());
            if buf.len() > max_len {
                buf.truncate(max_len);
            }
        }
    });
}

fn draw_privacy_card(
    ui: &mut egui::Ui,
    pal: Palette,
    on_glass: bool,
    sub_on: &str,
    sub_off: &str,
    auto_label: &str,
    lock_off_label: &str,
) {
    let on = window::privacy_screen();
    let allowed = window::privacy_allowed();
    let pending = window::pending_privacy();
    let q = quality::current();

    let bg = if on { pal.green_tint_for(on_glass) } else { pal.card_bg_for(on_glass) };
    let border = if on { Stroke::new(1.0, pal.green.gamma_multiply(0.5)) } else { Stroke::NONE };

    let frame = egui::Frame::NONE
        .fill(bg)
        .corner_radius(CornerRadius::same(10))
        .stroke(border)
        .inner_margin(egui::Margin::symmetric(10, 8));

    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                let title = if on {
                    tr("隐私屏已开启", "Privacy screen on")
                } else {
                    tr("隐私屏", "Privacy screen")
                };
                let title_col = if on {
                    pal.green_fg
                } else if allowed {
                    pal.text
                } else {
                    pal.text2
                };
                ui.label(egui::RichText::new(title).strong().size(12.5).color(title_col));

                let sub = if !allowed {
                    tr("仅免确认设备（我的设备）可用", "Only auto-accept devices (My devices)")
                } else if on {
                    sub_on
                } else {
                    sub_off
                };
                ui.label(
                    egui::RichText::new(sub)
                        .size(11.0)
                        .color(if on { pal.green_fg } else { pal.text3 }),
                );
            });

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let btn_txt = match pending {
                    Some(true) => tr("正在开启…", "Turning on…"),
                    Some(false) => tr("正在关闭…", "Turning off…"),
                    None if on => tr("关闭", "Turn off"),
                    None => tr("开启", "Turn on"),
                };
                let enabled = allowed && pending.is_none();
                let font = FontId::proportional(11.5);
                let bw = ui.painter().layout_no_wrap(btn_txt.to_owned(), font.clone(), Color32::WHITE).size().x + 20.0;
                let (rect, resp) = ui.allocate_exact_size(
                    Vec2::new(bw, 24.0),
                    if enabled { Sense::click() } else { Sense::hover() },
                );
                let (bfill, bfg) = if !enabled {
                    (pal.chip_bg_for(on_glass), pal.text3)
                } else if on {
                    let f = if resp.is_pointer_button_down_on() {
                        pal.disc_down
                    } else if resp.hovered() {
                        pal.disc_hover
                    } else {
                        pal.disc_bg_for(on_glass)
                    };
                    (f, if resp.hovered() { Color32::WHITE } else { pal.red_fg })
                } else {
                    let f = if resp.is_pointer_button_down_on() {
                        pal.chip_on.gamma_multiply(0.82)
                    } else if resp.hovered() {
                        pal.chip_on.gamma_multiply(0.92)
                    } else {
                        pal.chip_on
                    };
                    (f, pal.chip_on_fg)
                };
                ui.painter().rect_filled(rect, CornerRadius::same(12), bfill);
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, btn_txt, font, bfg);
                if enabled && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    window::clear_vdisplay_error();
                    window::request_privacy_screen(!on);
                }
            });
        });

        if allowed {
            ui.add_space(6.0);
            hsep(ui, pal.sep_for(on_glass));
            ui.add_space(2.0);
            if toggle_row(
                ui,
                Id::new("rc_auto_privacy_sw"),
                auto_label,
                None,
                q.auto_privacy(),
                true,
                pal,
                on_glass,
            ) {
                q.toggle_auto_privacy();
            }
            hsep(ui, pal.sep_for(on_glass));
            let lock_lbl = if on {
                tr("断开后自动锁屏（隐私屏已强制开启）", "Auto-lock on disconnect (forced by privacy)")
            } else {
                lock_off_label
            };
            if toggle_row(
                ui,
                Id::new("rc_lock_disc_sw"),
                lock_lbl,
                None,
                on || q.lock_on_disconnect(),
                !on,
                pal,
                on_glass,
            ) {
                let next = q.toggle_lock_on_disconnect();
                window::send_ctrl(Msg::SetLockOnDisconnect { on: next });
            }
        }
    });
}

fn error_banner(
    ui: &mut egui::Ui,
    err: &str,
    pal: Palette,
    on_glass: bool,
    on_dismiss: impl FnOnce(),
) {
    let frame = egui::Frame::NONE
        .fill(pal.red_tint_for(on_glass))
        .corner_radius(CornerRadius::same(8))
        .stroke(Stroke::new(1.0, pal.red.gamma_multiply(0.45)))
        .inner_margin(egui::Margin::symmetric(10, 6));
    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(err).size(11.5).color(pal.red_fg));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(r, CornerRadius::same(6), pal.disc_bg_for(on_glass));
                }
                paint_action_icon(ui.painter(), r.center(), ActionIcon::Close, pal.red_fg);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    on_dismiss();
                }
            });
        });
    });
}

/// Sub-view header with vector-drawn left chevron + title + divider. Returns `true` if Back clicked.
fn sub_header(ui: &mut egui::Ui, title: &str, pal: Palette, on_glass: bool) -> bool {
    let mut back = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
        if resp.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, CornerRadius::same(6), pal.down_for(on_glass));
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(6), pal.hover_for(on_glass));
        }
        paint_chevron_left(ui.painter(), rect.center(), pal.text);
        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            back = true;
        }
        ui.label(egui::RichText::new(title).strong().size(13.0));
    });
    ui.add_space(6.0);
    hsep(ui, pal.sep_for(on_glass));
    back
}

fn paint_chevron_left(p: &egui::Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.6, color);
    p.add(Shape::line(
        vec![
            Pos2::new(c.x + 2.5, c.y - 4.5),
            Pos2::new(c.x - 2.0, c.y),
            Pos2::new(c.x + 2.5, c.y + 4.5),
        ],
        stroke,
    ));
}

fn paint_chevron_right(p: &egui::Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    p.add(Shape::line(
        vec![
            Pos2::new(c.x - 2.0, c.y - 4.0),
            Pos2::new(c.x + 2.0, c.y),
            Pos2::new(c.x - 2.0, c.y + 4.0),
        ],
        stroke,
    ));
}

#[allow(clippy::too_many_arguments)]
fn menu_row(
    ui: &mut egui::Ui,
    icon: ActionIcon,
    icon_color: Color32,
    label: &str,
    hint: Option<&str>,
    hint_color: Color32,
    chevron: bool,
    pal: Palette,
    on_glass: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::click());
    let p = ui.painter();
    if resp.is_pointer_button_down_on() {
        p.rect_filled(rect, CornerRadius::same(8), pal.down_for(on_glass));
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(8), pal.hover_for(on_glass));
    }
    paint_action_icon(p, Pos2::new(rect.left() + 14.0, rect.center().y), icon, icon_color);
    p.text(
        Pos2::new(rect.left() + 30.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        pal.text,
    );
    let mut right_x = rect.right() - 8.0;
    if chevron {
        paint_chevron_right(p, Pos2::new(right_x - 3.0, rect.center().y), pal.text3);
        right_x -= 12.0;
    }
    if let Some(h) = hint {
        p.text(
            Pos2::new(right_x, rect.center().y),
            Align2::RIGHT_CENTER,
            h,
            FontId::proportional(11.0),
            hint_color,
        );
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn keycap_row(
    ui: &mut egui::Ui,
    label: &str,
    keys: &str,
    clickable: bool,
    pal: Palette,
    on_glass: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 28.0),
        if clickable { Sense::click() } else { Sense::hover() },
    );
    let p = ui.painter();
    if clickable {
        if resp.is_pointer_button_down_on() {
            p.rect_filled(rect, CornerRadius::same(8), pal.down_for(on_glass));
        } else if resp.hovered() {
            p.rect_filled(rect, CornerRadius::same(8), pal.hover_for(on_glass));
        }
    }
    let kf = FontId::proportional(10.5);
    let kw = p.layout_no_wrap(keys.to_owned(), kf.clone(), pal.text2).size().x + 12.0;
    let kr = Rect::from_min_size(Pos2::new(rect.right() - 6.0 - kw, rect.center().y - 10.0), Vec2::new(kw, 20.0));
    p.rect_filled(kr, CornerRadius::same(6), pal.chip_bg_for(on_glass));
    p.text(kr.center(), Align2::CENTER_CENTER, keys, kf, pal.text2);

    let max_w = (kr.left() - rect.left() - 14.0).max(20.0);
    let g = single_line(p, label, FontId::proportional(12.0), pal.text, max_w);
    p.galley(Pos2::new(rect.left() + 6.0, rect.center().y - g.size().y * 0.5), g, pal.text);

    if clickable {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

fn radio_row(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    enabled: bool,
    pal: Palette,
    on_glass: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), 28.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let p = ui.painter();
    if enabled && resp.is_pointer_button_down_on() {
        p.rect_filled(rect, CornerRadius::same(8), pal.down_for(on_glass));
    } else if enabled && resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(8), pal.hover_for(on_glass));
    }
    let center = Pos2::new(rect.left() + 12.0, rect.center().y);
    let ring_col = if selected {
        if enabled { pal.text } else { pal.text3 }
    } else if enabled {
        pal.text2
    } else {
        pal.text2.gamma_multiply(0.5)
    };
    p.circle_stroke(center, 5.5, Stroke::new(1.5, ring_col));
    if selected {
        p.circle_filled(center, 2.7, ring_col);
    }
    let text_col = if enabled { pal.text } else { pal.text3 };
    p.text(
        Pos2::new(rect.left() + 25.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.0),
        text_col,
    );
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// 14x14 vector icons for popup rows, matching Windows `toolbar/monitor.rs::paint_action_icon`.
fn paint_action_icon(p: &egui::Painter, center: Pos2, kind: ActionIcon, color: Color32) {
    let ox = center.x - 7.0;
    let oy = center.y - 7.0;
    let pt = |x: f32, y: f32| Pos2::new(ox + x, oy + y);
    let stroke = Stroke::new(1.4, color);
    let ln = |pts: &[(f32, f32)]| {
        p.add(Shape::line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), stroke));
    };
    match kind {
        ActionIcon::Popout => {
            let pstroke = Stroke::new(1.35, color);
            let pln = |pts: &[(f32, f32)]| {
                p.add(Shape::line(pts.iter().map(|&(x, y)| pt(x, y)).collect(), pstroke));
            };
            pln(&[
                (6.2, 2.5),
                (3.4, 2.5),
                (2.5, 3.4),
                (2.5, 10.6),
                (3.4, 11.5),
                (10.6, 11.5),
                (11.5, 10.6),
                (11.5, 7.8),
            ]);
            pln(&[(8.1, 2.5), (11.5, 2.5), (11.5, 5.9)]);
            pln(&[(6.4, 7.6), (11.3, 2.7)]);
        }
        ActionIcon::PullWindow => {
            ln(&[(2.0, 2.5), (12.0, 2.5), (12.0, 11.5), (2.0, 11.5), (2.0, 2.5)]);
            ln(&[(2.0, 5.2), (12.0, 5.2)]);
            ln(&[(8.8, 7.2), (5.4, 9.6)]);
            ln(&[(5.4, 7.2), (5.4, 9.6), (7.8, 9.6)]);
        }
        ActionIcon::Close => {
            ln(&[(3.5, 3.5), (10.5, 10.5)]);
            ln(&[(10.5, 3.5), (3.5, 10.5)]);
        }
        ActionIcon::GameMouse => {
            ln(&[(7.0, 1.0), (7.0, 5.0)]);
            ln(&[(7.0, 9.0), (7.0, 13.0)]);
            ln(&[(1.0, 7.0), (5.0, 7.0)]);
            ln(&[(9.0, 7.0), (13.0, 7.0)]);
        }
        ActionIcon::SendSas => {
            ln(&[(1.5, 3.5), (12.5, 3.5), (12.5, 10.5), (1.5, 10.5), (1.5, 3.5)]);
            p.circle_filled(pt(3.8, 7.0), 0.75, color);
            p.circle_filled(pt(6.0, 7.0), 0.75, color);
            ln(&[(8.2, 7.0), (10.5, 7.0)]);
        }
        ActionIcon::ForceQuit => {
            ln(&[
                (4.8, 1.5),
                (9.2, 1.5),
                (12.5, 4.8),
                (12.5, 9.2),
                (9.2, 12.5),
                (4.8, 12.5),
                (1.5, 9.2),
                (1.5, 4.8),
                (4.8, 1.5),
            ]);
            ln(&[(5.0, 5.0), (9.0, 9.0)]);
            ln(&[(9.0, 5.0), (5.0, 9.0)]);
        }
        ActionIcon::Release => {
            ln(&[
                (3.2, 2.0),
                (3.2, 11.2),
                (5.8, 8.8),
                (8.2, 12.2),
                (9.8, 11.2),
                (7.4, 7.8),
                (10.8, 7.8),
                (3.2, 2.0),
            ]);
        }
        ActionIcon::Terminal => {
            ln(&[(1.5, 2.5), (12.5, 2.5), (12.5, 11.5), (1.5, 11.5), (1.5, 2.5)]);
            ln(&[(3.8, 5.5), (6.0, 7.2), (3.8, 8.9)]);
            ln(&[(7.2, 9.2), (10.2, 9.2)]);
        }
        ActionIcon::Privacy => {
            ln(&[
                (7.0, 1.5),
                (12.0, 3.3),
                (12.0, 7.2),
                (10.3, 10.6),
                (7.0, 12.6),
                (3.7, 10.6),
                (2.0, 7.2),
                (2.0, 3.3),
                (7.0, 1.5),
            ]);
            ln(&[(4.5, 4.5), (9.5, 9.5)]);
        }
        ActionIcon::Guide => {
            ln(&[(1.8, 3.0), (6.4, 3.8), (6.4, 11.4), (1.8, 10.6), (1.8, 3.0)]);
            ln(&[(12.2, 3.0), (7.6, 3.8), (7.6, 11.4), (12.2, 10.6), (12.2, 3.0)]);
        }
    }
}

fn pill_chip(ui: &mut egui::Ui, label: &str, bg: Color32, fg: Color32) {
    let font = FontId::proportional(11.0);
    let text_w = ui.painter().layout_no_wrap(label.to_owned(), font.clone(), fg).size().x;
    let h = 20.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(text_w + 14.0, h), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), bg);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font, fg);
}

fn sep(ui: &mut egui::Ui, color: Color32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(1.0, height), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, color));
}

fn hsep(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, color));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_click_expands_and_drag_repositions_without_expanding() {
        let t0 = Instant::now();
        let mut pill = FullscreenPill::new(t0);
        assert!(!pill.open);

        // Pure click (< threshold) expands
        pill.on_handle_press(500.0);
        pill.on_handle_drag(503.0, 1000.0);
        assert!(pill.on_handle_release(t0 + Duration::from_millis(20)));
        assert!(pill.open);
        assert!((pill.center_frac - 0.5).abs() < 1e-5);

        // Collapse on canvas click
        pill.on_canvas_click(false, t0 + Duration::from_millis(30));
        assert!(!pill.open);

        // Drag >= threshold repositions handle and does NOT expand
        pill.on_handle_press(500.0);
        pill.on_handle_drag(700.0, 1000.0);
        assert!(!pill.on_handle_release(t0 + Duration::from_millis(50)));
        assert!(!pill.open);
        assert!((pill.center_frac - 0.7).abs() < 1e-5);
    }

    #[test]
    fn pill_autohides_after_first_show_and_linger_unless_held() {
        let t0 = Instant::now();
        let mut pill = FullscreenPill::new(t0);
        pill.on_enter_fullscreen(t0);
        assert!(pill.open);

        // Still open before FIRST_SHOW
        let next = pill.tick(t0 + Duration::from_millis(500), false, false);
        assert!(pill.open);
        assert_eq!(next, Some(t0 + FIRST_SHOW));

        // Pointer near extends linger
        let t_near = t0 + Duration::from_millis(1400);
        assert_eq!(pill.tick(t_near, true, false), None);
        assert!(pill.open);

        // After FIRST_SHOW but within LINGER -> still open
        let next = pill.tick(t_near + Duration::from_millis(300), false, false);
        assert!(pill.open);
        assert_eq!(next, Some(t_near + LINGER));

        // Past LINGER -> closes
        assert_eq!(pill.tick(t_near + LINGER, false, false), None);
        assert!(!pill.open);

        // Held forces open
        assert_eq!(pill.tick(t_near + LINGER + Duration::from_secs(1), false, true), None);
        assert!(pill.open);
    }

    #[test]
    fn badge_compacts_in_fullscreen_only_when_healthy() {
        let mut i = Info {
            tone: Tone::Good,
            badge: "局域网直连 · 3 ms".into(),
            rows: vec![],
            hold: false,
            closed: None,
        };
        assert_eq!(badge_display_text(&i, false), "局域网直连 · 3 ms");
        assert_eq!(badge_display_text(&i, true), "3 ms");

        i.tone = Tone::Fair;
        assert_eq!(badge_display_text(&i, true), "局域网直连 · 3 ms");

        i.tone = Tone::Good;
        i.hold = true;
        assert_eq!(badge_display_text(&i, true), "局域网直连 · 3 ms");
    }
}
