//! First-run help for hosting on this Mac. Only the user can grant access.
use std::ffi::c_void;

use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSFontWeight, NSFontWeightMedium, NSFontWeightSemibold, NSImage, NSImageSymbolConfiguration};
use objc2_foundation::NSString;

use super::*;
use crate::macsys::{self, HostPermission};

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(cs: *mut c_void);
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: *mut c_void,
        info: u32,
    ) -> *mut c_void;
    fn CGContextRelease(c: *mut c_void);
    fn CGContextDrawImage(c: *mut c_void, rect: crate::macsys::CGRect, image: *const c_void);
    fn CGContextSetInterpolationQuality(c: *mut c_void, q: i32);
    fn CGImageGetWidth(image: *const c_void) -> usize;
    fn CGImageGetHeight(image: *const c_void) -> usize;
}

/// `kCGImageAlphaPremultipliedLast`: 8-bit RGBA in memory.
const RGBA_PREMULTIPLIED: u32 = 1;

const ICON_BADGE_SZ: f32 = 28.0;
const ICON_BADGE_RADIUS: f32 = 7.0;
const ICON_TEXT_GAP: f32 = 12.0;
const ROW_TEXT_INSET: f32 = ICON_BADGE_SZ + ICON_TEXT_GAP;
const ROW_HEIGHT_PT: f32 = 48.0;
const CAPSULE_BTN_H: f32 = 28.0;
const CAPSULE_BTN_MIN_W: f32 = 64.0;
const CAPSULE_BTN_PAD_X: f32 = 14.0;

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Details {
    #[default]
    Closed,
    Help,
    ConfirmReset(HostPermission),
}

struct SfIcons {
    accessibility: Option<egui::TextureHandle>,
    screen: Option<egui::TextureHandle>,
    checkmark: Option<egui::TextureHandle>,
    chevron_down: Option<egui::TextureHandle>,
    chevron_up: Option<egui::TextureHandle>,
}

pub(super) struct PermissionGuide {
    /// Cached `(screen, input)` grant state matching `macsys::host_permissions()`.
    perms: (bool, bool),
    dismissed: bool,
    asked_input: bool,
    asked_screen: bool,
    details: Details,
    // Briefly poll after an explicit action, not for the lifetime of the lobby.
    polling: Option<(Instant, Instant)>, // (next check, deadline)
    icons: Option<SfIcons>,
}

impl Default for PermissionGuide {
    fn default() -> Self {
        Self {
            perms: (true, true),
            dismissed: false,
            asked_input: false,
            asked_screen: false,
            details: Details::Closed,
            polling: None,
            icons: None,
        }
    }
}

fn dismissed_flag_path() -> std::path::PathBuf {
    crate::net::default_key_path().with_file_name("mac-perm-dismissed")
}

fn load_dismissed() -> bool {
    if cfg!(any(test, feature = "preview")) {
        return false;
    }
    dismissed_flag_path().exists()
}

fn save_dismissed(dismissed: bool) {
    if cfg!(any(test, feature = "preview")) {
        return;
    }
    let path = dismissed_flag_path();
    if dismissed {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, b"1");
    } else {
        let _ = std::fs::remove_file(&path);
    }
}

/// Rasterizes the first available macOS SF Symbol from `candidates` into a pure-white
/// straight-alpha RGBA image so `egui` can tint it cleanly with any `Color32`.
fn rasterize_sf_symbol(
    candidates: &[&str],
    point_size: f64,
    weight: NSFontWeight,
    canvas_px: usize,
) -> Option<egui::ColorImage> {
    autoreleasepool(|_| {
        for &name in candidates {
            let Some(base) = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)
            else {
                continue;
            };
            let cfg = NSImageSymbolConfiguration::configurationWithPointSize_weight(point_size, weight);
            let img = base.imageWithSymbolConfiguration(&cfg).unwrap_or(base);
            let Some(cg) = (unsafe { img.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }) else {
                continue;
            };
            let cg_ptr = &*cg as *const _ as *const c_void;
            let (cw, ch) = unsafe { (CGImageGetWidth(cg_ptr) as f64, CGImageGetHeight(cg_ptr) as f64) };
            if cw <= 0.0 || ch <= 0.0 {
                continue;
            }
            let mut buf = vec![0u8; canvas_px * canvas_px * 4];
            let drawn = unsafe {
                let cs = CGColorSpaceCreateDeviceRGB();
                if cs.is_null() {
                    false
                } else {
                    let ctx = CGBitmapContextCreate(
                        buf.as_mut_ptr() as *mut c_void,
                        canvas_px,
                        canvas_px,
                        8,
                        canvas_px * 4,
                        cs,
                        RGBA_PREMULTIPLIED,
                    );
                    CGColorSpaceRelease(cs);
                    if ctx.is_null() {
                        false
                    } else {
                        CGContextSetInterpolationQuality(ctx, 3);
                        let inner = (canvas_px as f64 - 2.0).max(1.0);
                        let scale = (inner / cw).min(inner / ch);
                        let dw = cw * scale;
                        let dh = ch * scale;
                        let rect = crate::macsys::CGRect {
                            origin: crate::macsys::CGPoint {
                                x: (canvas_px as f64 - dw) * 0.5,
                                y: (canvas_px as f64 - dh) * 0.5,
                            },
                            size: crate::macsys::CGSize { width: dw, height: dh },
                        };
                        CGContextDrawImage(ctx, rect, cg_ptr);
                        CGContextRelease(ctx);
                        true
                    }
                }
            };
            if !drawn {
                continue;
            }
            let (mut min_x, mut min_y, mut max_x, mut max_y) = (canvas_px, canvas_px, 0usize, 0usize);
            for y in 0..canvas_px {
                for x in 0..canvas_px {
                    if buf[(y * canvas_px + x) * 4 + 3] > 0 {
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                }
            }
            if min_x > max_x || min_y > max_y {
                continue;
            }
            let bw = max_x - min_x + 1;
            let bh = max_y - min_y + 1;
            let side = bw.max(bh) + 2;
            let ox = (side - bw) / 2;
            let oy = (side - bh) / 2;
            let mut out = vec![0u8; side * side * 4];
            for y in 0..bh {
                for x in 0..bw {
                    let a = buf[((min_y + y) * canvas_px + (min_x + x)) * 4 + 3];
                    let di = ((oy + y) * side + (ox + x)) * 4;
                    out[di] = 255;
                    out[di + 1] = 255;
                    out[di + 2] = 255;
                    out[di + 3] = a;
                }
            }
            return Some(egui::ColorImage::from_rgba_unmultiplied([side, side], &out));
        }
        None
    })
}

fn load_sf_texture(
    ctx: &egui::Context,
    key: &str,
    candidates: &[&str],
    point_size: f64,
    weight: NSFontWeight,
    canvas_px: usize,
) -> Option<egui::TextureHandle> {
    let img = rasterize_sf_symbol(candidates, point_size, weight, canvas_px)?;
    Some(ctx.load_texture(key, img, egui::TextureOptions::LINEAR))
}

impl SfIcons {
    fn load(ctx: &egui::Context) -> Self {
        let medium = unsafe { NSFontWeightMedium };
        let semibold = unsafe { NSFontWeightSemibold };
        Self {
            accessibility: load_sf_texture(
                ctx,
                "sf-perm-accessibility",
                &["accessibility", "figure.stand.line.dotted.figure.stand", "hand.raised.fill"],
                38.0,
                medium,
                64,
            ),
            screen: load_sf_texture(
                ctx,
                "sf-perm-screen",
                &[
                    "inset.filled.rectangle.and.person.filled",
                    "rectangle.inset.filled.and.person.filled",
                    "record.circle.fill",
                    "display",
                ],
                36.0,
                medium,
                64,
            ),
            checkmark: load_sf_texture(ctx, "sf-perm-checkmark", &["checkmark.circle.fill"], 32.0, semibold, 44),
            chevron_down: load_sf_texture(ctx, "sf-perm-chevron-down", &["chevron.down"], 24.0, semibold, 36),
            chevron_up: load_sf_texture(ctx, "sf-perm-chevron-up", &["chevron.up"], 24.0, semibold, 36),
        }
    }
}

fn paint_sf_texture(p: &egui::Painter, tex: Option<&egui::TextureHandle>, rect: Rect, tint: Color32) {
    if let Some(tex) = tex {
        p.image(tex.id(), rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
    }
}

fn perm_name(perm: HostPermission) -> &'static str {
    match perm {
        HostPermission::Input => tr("辅助功能", "Accessibility"),
        HostPermission::Screen => tr("录屏与系统录音", "Screen Recording"),
    }
}

fn secondary_label_color() -> Color32 {
    if theme::light() { rgba(0x000000, 0.54) } else { rgba(0xebebf5, 0.60) }
}

fn header_action_color(hot: bool) -> Color32 {
    if hot {
        pal().text
    } else if theme::light() {
        rgba(0x000000, 0.68)
    } else {
        rgba(0xebebf5, 0.76)
    }
}

fn header_action_hover_fill() -> Color32 {
    if theme::light() { rgba(0x000000, 0.06) } else { rgba(0xffffff, 0.10) }
}

/// Paints a macOS 26 Tahoe System Settings squircle badge with subtle vertical gloss gradient,
/// top specular highlight, ambient shadow, and centered white SF Symbol texture (~66% optical fill).
fn paint_squircle_icon(p: &egui::Painter, rect: Rect, perm: HostPermission, tex: Option<&egui::TextureHandle>) {
    use egui::epaint::{CornerRadiusF32, tessellator::path::rounded_rectangle};

    let light = theme::light();
    let (top_col, bot_col) = match perm {
        HostPermission::Input => {
            if light {
                (hex(0x1a8cff), hex(0x0066e6))
            } else {
                (hex(0x2694ff), hex(0x006ee6))
            }
        }
        HostPermission::Screen => {
            if light {
                (hex(0x6e6ce8), hex(0x524fd0))
            } else {
                (hex(0x7876f0), hex(0x5a57d8))
            }
        }
    };

    let sh = if light {
        WShadow::outer(0.0, 1.0, 3.0, -0.5, rgba(0x000000, 0.14))
    } else {
        WShadow::outer(0.0, 1.5, 4.0, -1.0, rgba(0x000000, 0.28))
    };
    p.add(w_shadow(rect, ICON_BADGE_RADIUS, sh));

    let mut pts = Vec::new();
    rounded_rectangle(&mut pts, rect, CornerRadiusF32::same(ICON_BADGE_RADIUS));
    if pts.len() >= 3 {
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(rect.center(), top_col.lerp_to_gamma(bot_col, 0.5));
        let h = rect.height().max(1.0);
        for &pt in &pts {
            let t = ((pt.y - rect.top()) / h).clamp(0.0, 1.0);
            mesh.colored_vertex(pt, top_col.lerp_to_gamma(bot_col, t));
        }
        let n = pts.len() as u32;
        for i in 0..n {
            mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
        }
        p.add(egui::Shape::mesh(mesh));
    } else {
        p.rect_filled(rect, ICON_BADGE_RADIUS, bot_col);
    }

    let gloss = rgba(0xffffff, if light { 0.52 } else { 0.34 });
    p.add(w_edge_light(rect, ICON_BADGE_RADIUS, gloss, true, 0.5));
    let border = if light { rgba(0x000000, 0.10) } else { rgba(0xffffff, 0.14) };
    p.rect_stroke(rect, ICON_BADGE_RADIUS, Stroke::new(0.75, border), StrokeKind::Inside);

    let sym_r = Rect::from_center_size(rect.center(), Vec2::splat(18.5));
    paint_sf_texture(p, tex, sym_r, Color32::WHITE);
}

fn divider(ui: &mut egui::Ui, indent: f32) {
    let sep = if theme::light() { rgba(0x000000, 0.07) } else { rgba(0xffffff, 0.08) };
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline((line.left() + indent)..=line.right(), line.center().y, Stroke::new(1.0, sep));
}

fn layout_elided(p: &egui::Painter, text: &str, font_id: FontId, color: Color32, max_width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat::simple(font_id, color));
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_width.max(1.0));
    p.layout_job(job)
}

fn capsule_btn_width(ui: &egui::Ui, label: &str) -> f32 {
    let tw = ui.painter().layout_no_wrap(label.to_string(), font(13.0), Color32::PLACEHOLDER).size().x;
    (tw + CAPSULE_BTN_PAD_X * 2.0).max(CAPSULE_BTN_MIN_W)
}

/// Paints an authentic macOS 26 Tahoe Liquid Glass capsule button without mutating parent layout cursor.
fn paint_glass_capsule_button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: Id,
    label: &str,
    accessible_name: &str,
) -> bool {
    let r = ui.interact(rect, id, Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, accessible_name));
    let ctx = ui.ctx();
    let hot = r.hovered() || r.has_focus();
    let down = r.is_pointer_button_down_on();
    if hot {
        ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let ht = w_anim(ctx, id.with("hot"), hot as u8 as f32, 0.18, W_EASE);
    let press = w_anim(ctx, id.with("down"), down as u8 as f32, if down { 0.09 } else { 0.40 }, W_SPRING);
    let scale = 1.0 - 0.05 * press;
    let br = Rect::from_center_size(rect.center(), rect.size() * scale);
    let rad = br.height() * 0.5;
    let light = theme::light();
    let c = pal();
    let p = ui.painter();

    let shadow = if light {
        WShadow::outer(0.0, 1.0, 2.5, 0.0, rgba(0x000000, 0.09 + 0.03 * ht))
    } else {
        WShadow::outer(0.0, 1.0, 3.0, 0.0, rgba(0x000000, 0.30))
    };
    p.add(w_shadow(br, rad, shadow));

    let fill = if light {
        let base = rgba(0xffffff, 0.92).lerp_to_gamma(Color32::WHITE, ht);
        if down { rgba(0xf0f1f4, 0.96) } else { base }
    } else {
        let base = rgba(0xffffff, 0.13).lerp_to_gamma(rgba(0xffffff, 0.20), ht);
        if down { rgba(0xffffff, 0.10) } else { base }
    };
    let border = if light {
        rgba(0x000000, 0.11 + 0.05 * ht)
    } else {
        rgba(0xffffff, 0.16 + 0.06 * ht)
    };
    p.rect(br, rad, fill, Stroke::new(1.0, border), StrokeKind::Inside);

    let rim_col = if light { rgba(0xffffff, 0.95) } else { rgba(0xffffff, 0.28) };
    p.add(w_edge_light(br, rad, rim_col, true, 1.0));

    let g = p.layout_no_wrap(label.to_string(), font(13.0 * scale), c.text);
    p.galley(br.center() - g.size() * 0.5, g, c.text);
    r.clicked()
}

fn disclosure_content_width(ui: &egui::Ui, label: &str) -> f32 {
    ui.painter().layout_no_wrap(label.to_string(), font(12.0), Color32::PLACEHOLDER).size().x + 4.0 + 9.0
}

fn paint_disclosure(
    ui: &mut egui::Ui,
    content_rect: Rect,
    label: &str,
    chevron_tex: Option<&egui::TextureHandle>,
) -> bool {
    let hit_rect = content_rect.expand2(vec2(7.0, 0.0));
    let r = ui.interact(hit_rect, ui.make_persistent_id(("perm-help-toggle", label)), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let hot = r.hovered() || r.has_focus();
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(hit_rect, hit_rect.height() * 0.5, header_action_hover_fill());
    }
    let col = header_action_color(hot);
    let p = ui.painter();
    let g = p.layout_no_wrap(label.to_string(), font(12.0), col);
    let tw = g.size().x;
    p.galley(pos2(content_rect.left(), content_rect.center().y - g.size().y * 0.5), g, col);
    let chev_r = Rect::from_center_size(pos2(content_rect.left() + tw + 4.0 + 4.5, content_rect.center().y), Vec2::splat(9.0));
    paint_sf_texture(p, chevron_tex, chev_r, col);
    r.clicked()
}

fn paint_header_dismiss(ui: &mut egui::Ui, content_rect: Rect, label: &str) -> bool {
    let hit_rect = content_rect.expand2(vec2(7.0, 0.0));
    let r = ui.interact(hit_rect, ui.make_persistent_id(("perm-dismiss", label)), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    let hot = r.hovered() || r.has_focus();
    if hot {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(hit_rect, hit_rect.height() * 0.5, header_action_hover_fill());
    }
    let col = header_action_color(hot);
    let p = ui.painter();
    let g = p.layout_no_wrap(label.to_string(), font(12.0), col);
    p.galley(pos2(content_rect.right() - g.size().x, content_rect.center().y - g.size().y * 0.5), g, col);
    r.clicked()
}

impl PermissionGuide {
    fn ensure_icons(&mut self, ctx: &egui::Context) {
        if self.icons.is_none() {
            self.icons = Some(SfIcons::load(ctx));
        }
    }

    pub(super) fn new() -> Self {
        Self { dismissed: load_dismissed(), ..Self::default() }
    }

    fn needs_setup(&self) -> bool {
        let (screen, input) = self.perms;
        !screen || !input
    }

    fn show_home_card(&self) -> bool {
        self.needs_setup() && !self.dismissed
    }

    fn dismiss(&mut self) {
        self.dismissed = true;
        self.polling = None;
        self.details = Details::Closed;
        save_dismissed(true);
    }

    fn is_granted(&self, perm: HostPermission) -> bool {
        match perm {
            HostPermission::Screen => self.perms.0,
            HostPermission::Input => self.perms.1,
        }
    }

    fn asked(&self, perm: HostPermission) -> bool {
        match perm {
            HostPermission::Screen => self.asked_screen,
            HostPermission::Input => self.asked_input,
        }
    }

    fn set_asked(&mut self, perm: HostPermission, val: bool) {
        match perm {
            HostPermission::Screen => self.asked_screen = val,
            HostPermission::Input => self.asked_input = val,
        }
    }

    fn start_polling(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.polling = Some((now, now + Duration::from_secs(30)));
        ctx.request_repaint();
    }

    fn sync(&mut self, (screen, input): (bool, bool)) {
        self.perms = (screen, input);
        if input {
            self.asked_input = false;
        }
        if screen {
            self.asked_screen = false;
        }
        // A pending reset confirmation must never leak once that permission is granted.
        if let Details::ConfirmReset(target) = self.details
            && self.is_granted(target)
        {
            self.details = Details::Closed;
        }
        if screen && input {
            if self.dismissed {
                self.dismissed = false;
                save_dismissed(false);
            }
            self.details = Details::Closed;
            self.polling = None;
        }
    }

    fn check(&mut self, ui: &egui::Ui) {
        let now = Instant::now();
        let focused = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::WindowFocused(true))));
        let mut force = focused;
        if let Some((next, until)) = self.polling {
            if now >= until {
                self.polling = None;
            } else if focused || now >= next {
                force = true;
                self.polling = Some((now + Duration::from_millis(500), until));
            }
        }
        self.sync(if force { macsys::refresh_host_permissions() } else { macsys::host_permissions() });
        if let Some((next, _)) = self.polling {
            ui.ctx().request_repaint_after(next.saturating_duration_since(now));
        }
    }

    fn paint_row(&mut self, ui: &mut egui::Ui, perm: HostPermission) -> anyhow::Result<()> {
        let c = pal();
        let granted = self.is_granted(perm);
        let asked = self.asked(perm);
        let title = perm_name(perm);
        let desc = match perm {
            HostPermission::Input => tr("控制鼠标与键盘", "Control mouse and keyboard"),
            HostPermission::Screen => tr("共享画面与系统声音", "Share screen and system audio"),
        };
        let action_label = if asked { tr("打开设置", "Open Settings") } else { tr("授权", "Allow") };

        let row_w = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(row_w, ROW_HEIGHT_PT), Sense::hover());

        // Left: 28x28 Apple Tahoe system icon squircle.
        let icon_r = Rect::from_min_size(
            pos2(rect.left(), rect.center().y - ICON_BADGE_SZ * 0.5),
            Vec2::splat(ICON_BADGE_SZ),
        );
        let badge_tex = self.icons.as_ref().and_then(|ic| match perm {
            HostPermission::Input => ic.accessibility.as_ref(),
            HostPermission::Screen => ic.screen.as_ref(),
        });
        paint_squircle_icon(ui.painter(), icon_r, perm, badge_tex);

        // Right: granted SF Symbol checkmark + label, or macOS 26 Tahoe glass capsule button.
        let check_sz = 15.0;
        let check_gap = 5.0;
        let status_g = granted.then(|| {
            ui.painter().layout_no_wrap(tr("已开启", "Allowed").to_string(), font(12.0), c.green)
        });
        let right_w = match &status_g {
            Some(g) => check_sz + check_gap + g.size().x,
            None => capsule_btn_width(ui, action_label),
        };

        // Middle: single-line title + short description, truncated cleanly on narrow windows.
        let text_x = rect.left() + ROW_TEXT_INSET;
        let max_text_right = (rect.right() - right_w - 12.0).max(text_x + 24.0);
        let avail_text_w = (max_text_right - text_x).max(24.0);
        let title_col = if granted { c.text2 } else { c.text };
        let title_g = layout_elided(ui.painter(), title, bold(13.0), title_col, avail_text_w);
        let title_w = title_g.size().x;
        ui.painter().galley(pos2(text_x, rect.center().y - title_g.size().y * 0.5), title_g, title_col);

        let desc_col = secondary_label_color();
        let desc_x = text_x + title_w + 8.0;
        let desc_avail = max_text_right - desc_x;
        if desc_avail >= 24.0 {
            let desc_g = layout_elided(ui.painter(), desc, font(12.0), desc_col, desc_avail);
            ui.painter().galley(pos2(desc_x, rect.center().y - desc_g.size().y * 0.5 + 0.5), desc_g, desc_col);
        }

        if let Some(g) = status_g {
            let start_x = rect.right() - right_w;
            let check_r = Rect::from_center_size(pos2(start_x + check_sz * 0.5, rect.center().y), Vec2::splat(check_sz));
            let check_tex = self.icons.as_ref().and_then(|ic| ic.checkmark.as_ref());
            paint_sf_texture(ui.painter(), check_tex, check_r, c.green);
            ui.painter().galley(
                pos2(start_x + check_sz + check_gap, rect.center().y - g.size().y * 0.5),
                g,
                c.green,
            );
        } else {
            let btn_r = Rect::from_min_size(
                pos2(rect.right() - right_w, rect.center().y - CAPSULE_BTN_H * 0.5),
                vec2(right_w, CAPSULE_BTN_H),
            );
            let btn_id = ui.make_persistent_id(("perm-grant-btn", perm as u8));
            let accessible_name = format!("{action_label} {title}");
            if paint_glass_capsule_button(ui, btn_r, btn_id, action_label, &accessible_name) {
                // Native prompts are asynchronous: never open Settings alongside one.
                if self.asked(perm) {
                    perm.open_settings()?;
                } else {
                    self.set_asked(perm, true);
                    perm.request();
                }
                self.start_polling(ui.ctx());
            }
        }
        Ok(())
    }

    fn card(&mut self, ui: &mut egui::Ui, in_settings: bool) -> anyhow::Result<()> {
        self.ensure_icons(ui.ctx());
        let c = pal();
        let (screen, input) = self.perms;
        let all_granted = screen && input;
        let show_help = !all_granted;
        let show_dismiss = !in_settings;

        ui.vertical(|ui| -> anyhow::Result<()> {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);

            // Compact top header bar: title + secondary subtitle on the left; optional help toggle and flush-right dismiss on the right.
            let row_w = ui.available_width();
            let help_label = tr("授权未生效", "Not working");
            let skip_label = tr("稍后", "Later");
            let help_w = if show_help { disclosure_content_width(ui, help_label) } else { 0.0 };
            let skip_w = if show_dismiss {
                ui.painter().layout_no_wrap(skip_label.to_string(), font(12.0), Color32::PLACEHOLDER).size().x
            } else {
                0.0
            };
            let controls_gap = if show_help && show_dismiss { 16.0 } else { 0.0 };
            let controls_w = help_w + controls_gap + skip_w;
            let left_avail = if controls_w > 0.0 { (row_w - controls_w - 14.0).max(80.0) } else { row_w };

            let sub_col = secondary_label_color();
            let title_text = tr("允许此 Mac 被远程控制", "Allow Remote Control of This Mac");
            let sub_text = if all_granted {
                tr("已就绪，可被其他设备远程连接", "Ready for remote connections")
            } else {
                tr("仅在被其他设备连接时需要", "Only needed when other devices connect to this Mac")
            };
            let title_full = ui.painter().layout_no_wrap(title_text.to_string(), bold(13.5), c.text);
            let sub_full = ui.painter().layout_no_wrap(sub_text.to_string(), font(11.5), sub_col);
            let single_line_head = title_full.size().x + 8.0 + sub_full.size().x <= left_avail;

            let (head_r, _) = if single_line_head {
                let (r, _) = ui.allocate_exact_size(vec2(row_w, 28.0), Sense::hover());
                let tw = title_full.size().x;
                ui.painter().galley(pos2(r.left(), r.center().y - title_full.size().y * 0.5), title_full, c.text);
                ui.painter().galley(
                    pos2(r.left() + tw + 8.0, r.center().y - sub_full.size().y * 0.5 + 0.5),
                    sub_full,
                    sub_col,
                );
                (r, ())
            } else {
                let title_g = layout_elided(ui.painter(), title_text, bold(13.5), c.text, left_avail);
                let sub_g = layout_elided(ui.painter(), sub_text, font(11.5), sub_col, left_avail);
                let th = title_g.size().y;
                let head_h = (th + 2.0 + sub_g.size().y).max(28.0);
                let (r, _) = ui.allocate_exact_size(vec2(row_w, head_h), Sense::hover());
                ui.painter().galley(r.min, title_g, c.text);
                ui.painter().galley(pos2(r.left(), r.top() + th + 2.0), sub_g, sub_col);
                (r, ())
            };

            if show_help {
                let help_r = Rect::from_min_size(
                    pos2(head_r.right() - controls_w, head_r.center().y - 12.0),
                    vec2(help_w, 24.0),
                );
                let open = self.details != Details::Closed;
                let chev_tex = self.icons.as_ref().and_then(|ic| {
                    if open {
                        ic.chevron_up.as_ref()
                    } else {
                        ic.chevron_down.as_ref()
                    }
                });
                if paint_disclosure(ui, help_r, help_label, chev_tex) {
                    self.details = if open { Details::Closed } else { Details::Help };
                }
            }

            if show_dismiss {
                let skip_r = Rect::from_min_size(
                    pos2(head_r.right() - skip_w, head_r.center().y - 12.0),
                    vec2(skip_w, 24.0),
                );
                if paint_header_dismiss(ui, skip_r, skip_label) {
                    self.dismiss();
                    return Ok(());
                }
            }

            // Two single-line grouped rows separated by a System Settings inset hairline.
            ui.add_space(10.0);
            divider(ui, 0.0);
            self.paint_row(ui, HostPermission::Input)?;
            divider(ui, ROW_TEXT_INSET);
            self.paint_row(ui, HostPermission::Screen)?;

            // Expandable troubleshooting or scoped reset confirmation.
            match self.details {
                Details::Closed => {}
                Details::ConfirmReset(target) => {
                    divider(ui, 0.0);
                    ui.add_space(10.0);
                    let name = perm_name(target);
                    let confirm_text = if is_en() {
                        format!("Reset Remote Control’s {name} permission? You’ll need to turn it on again.")
                    } else {
                        format!("重置 Remote Control 的「{name}」授权记录？之后需要重新开启。")
                    };
                    ui.label(RichText::new(confirm_text).font(font(12.0)).color(c.text2));
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| -> anyhow::Result<()> {
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        if Btn::new(tr("取消", "Cancel")).height(28.0).show(ui).clicked() {
                            self.details = Details::Help;
                        } else if Btn::new(tr("确认重置", "Reset"))
                            .look(Look::Danger)
                            .height(28.0)
                            .show(ui)
                            .clicked()
                        {
                            self.sync(macsys::refresh_host_permissions());
                            if !self.is_granted(target) {
                                self.details = Details::Closed;
                                target.reset()?;
                                self.set_asked(target, false);
                                self.polling = None;
                                self.sync(macsys::refresh_host_permissions());
                            }
                        }
                        Ok(())
                    })
                    .inner?;
                }
                Details::Help => {
                    divider(ui, 0.0);
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(tr(
                            "列表中没有 Remote Control 时，在系统设置里点「+」添加访达中选中的应用；已开启仍无效请重启应用，或重置对应权限。",
                            "If Remote Control isn’t listed, click + in System Settings to add the app shown in Finder. Already enabled? Reopen the app, or reset below.",
                        ))
                        .font(font(12.0))
                        .color(c.text2),
                    );
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| -> anyhow::Result<()> {
                        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                        if Btn::new(tr("在访达中显示", "Show in Finder")).height(28.0).show(ui).clicked() {
                            macsys::reveal_running_app()?;
                        }
                        if !input
                            && Btn::new(tr("重置辅助功能…", "Reset Accessibility…"))
                                .look(Look::Ghost)
                                .height(28.0)
                                .show(ui)
                                .clicked()
                        {
                            self.details = Details::ConfirmReset(HostPermission::Input);
                        }
                        if !screen
                            && Btn::new(tr("重置录屏权限…", "Reset Screen Recording…"))
                                .look(Look::Ghost)
                                .height(28.0)
                                .show(ui)
                                .clicked()
                        {
                            self.details = Details::ConfirmReset(HostPermission::Screen);
                        }
                        Ok(())
                    })
                    .inner?;
                }
            }
            Ok(())
        })
        .inner
    }
}

impl App {
    fn render_permission_card(&mut self, ui: &mut egui::Ui, in_settings: bool) {
        let under = ui.painter().add(egui::Shape::Noop);
        let margin = if self.permissions.details != Details::Closed {
            Margin { left: 16, right: 16, top: 10, bottom: 12 }
        } else {
            Margin { left: 16, right: 16, top: 10, bottom: 0 }
        };
        let inner = Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.permissions.card(ui, in_settings)
        });
        let rect = inner.response.rect;
        let light = theme::light();
        if light {
            ui.painter().set(
                under,
                egui::Shape::Vec(vec![
                    w_shadow(rect, DEV_RADIUS, WShadow::outer(0.0, 1.0, 3.0, 0.0, rgba(0x000000, 0.04))),
                    w_shadow(rect, DEV_RADIUS, WShadow::outer(0.0, 4.0, 12.0, -2.0, rgba(0x000000, 0.03))),
                    egui::Shape::rect_filled(rect, DEV_RADIUS, rgba(0xffffff, 0.58)),
                    egui::Shape::rect_stroke(
                        rect,
                        DEV_RADIUS,
                        Stroke::new(1.0, rgba(0xffffff, 0.75)),
                        StrokeKind::Inside,
                    ),
                    w_edge_light(rect, DEV_RADIUS, rgba(0xffffff, 0.90), true, 1.0),
                ]),
            );
            ui.painter().rect_stroke(rect, DEV_RADIUS, Stroke::new(0.75, rgba(0x000000, 0.06)), StrokeKind::Outside);
        } else {
            ui.painter().set(
                under,
                egui::Shape::Vec(vec![
                    w_shadow(rect, DEV_RADIUS, WShadow::outer(0.0, 2.0, 8.0, -2.0, rgba(0x000000, 0.18))),
                    egui::Shape::rect_filled(rect, DEV_RADIUS, rgba(0xffffff, 0.08)),
                    egui::Shape::rect_stroke(
                        rect,
                        DEV_RADIUS,
                        Stroke::new(1.0, rgba(0xffffff, 0.11)),
                        StrokeKind::Inside,
                    ),
                    w_edge_light(rect, DEV_RADIUS, rgba(0xffffff, 0.22), true, 1.0),
                ]),
            );
        }
        if let Err(e) = inner.inner {
            self.toast(Tone::Err, format!("{e:#}"));
        }
    }

    pub(super) fn mac_permission_card(&mut self, ui: &mut egui::Ui, gap: f32) {
        self.permissions.check(ui);
        let show = self.permissions.show_home_card();
        dev_reveal(ui, Id::new("card-permissions"), show, gap, |ui| {
            if !self.permissions.show_home_card() {
                return;
            }
            self.render_permission_card(ui, false);
        });
    }

    pub(super) fn mac_permission_settings(&mut self, ui: &mut egui::Ui) {
        self.permissions.check(ui);
        ui.add_space(22.0);
        set_head(ui, tr("系统权限", "System Permissions"), None);
        self.render_permission_card(ui, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_asked_state_and_scoped_reset_confirmation() {
        let mut guide = PermissionGuide::default();
        assert!(!guide.needs_setup());

        guide.sync((false, false));
        assert!(guide.needs_setup());
        assert!(guide.show_home_card());
        guide.set_asked(HostPermission::Input, true);
        guide.set_asked(HostPermission::Screen, true);
        guide.details = Details::ConfirmReset(HostPermission::Input);

        // Granting Input clears its asked flag and its pending reset, without disturbing Screen.
        guide.sync((false, true));
        assert!(guide.needs_setup());
        assert!(!guide.asked(HostPermission::Input));
        assert!(guide.asked(HostPermission::Screen));
        assert_eq!(guide.details, Details::Closed);

        // Pending reset for Screen survives while Screen is still ungranted, and clears when granted.
        guide.details = Details::ConfirmReset(HostPermission::Screen);
        guide.sync((false, true));
        assert_eq!(guide.details, Details::ConfirmReset(HostPermission::Screen));

        // Dismissing hides the home card completely, while granting both resets dismissal.
        guide.dismiss();
        assert!(!guide.show_home_card());
        assert_eq!(guide.details, Details::Closed);
        guide.sync((true, true));
        assert!(!guide.needs_setup());
        assert!(!guide.dismissed);
        assert!(!guide.asked(HostPermission::Screen));
        assert_eq!(guide.details, Details::Closed);

        // Revoking a permission later surfaces the card cleanly.
        guide.sync((true, false));
        assert!(guide.needs_setup());
        assert!(guide.show_home_card());
        assert!(!guide.is_granted(HostPermission::Input));
        assert!(guide.is_granted(HostPermission::Screen));
    }
}
