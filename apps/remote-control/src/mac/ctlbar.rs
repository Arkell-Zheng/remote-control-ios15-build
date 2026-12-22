//! Local indication and cutoff for an admitted hosting session. Only the main queue owns AppKit objects.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}},
    time::{Duration, Instant},
};

use dispatch2::DispatchQueue;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send,
    rc::Retained, runtime::{AnyObject, NSObject}, sel};
use objc2_app_kit::{NSBackingStoreType, NSButton, NSColor, NSEvent, NSFloatingWindowLevel, NSFont,
    NSFontWeightRegular, NSLineBreakMode, NSPanel, NSResponder, NSScreen, NSTextField, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView,
    NSWindowCollectionBehavior, NSWindowSharingType, NSWindowStyleMask};
use objc2_foundation::{NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimer};
use objc2_quartz_core::kCACornerCurveContinuous;

use crate::i18n::{is_en, tr};

type Disconnect = Arc<dyn Fn() + Send + Sync>;
static NEXT: AtomicU64 = AtomicU64::new(1);

const EXPANDED_W: f64 = 340.0;
const EXPANDED_H: f64 = 48.0;
const EXPANDED_MARGIN_X: f64 = 8.0;
const EXPANDED_TOP_GAP: f64 = 6.0;

const COLLAPSED_HIT_W: f64 = 84.0;
const COLLAPSED_HIT_H: f64 = 18.0;
const PILL_W: f64 = 64.0;
const PILL_H: f64 = 5.0;
const PILL_TOP_GAP: f64 = 3.0;

const HOVER_PAD: f64 = 6.0;
const DRAG_THRESHOLD: f64 = 4.0;
const TICK_SECS: f64 = 0.25;
const FIRST_SHOW: Duration = Duration::from_millis(1500);
const LINGER: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Expanded,
    Collapsed,
}

#[cfg_attr(test, derive(Default))]
pub struct Bar {
    id: u64,
    gone: Arc<AtomicBool>,
}

fn live(id: u64, gone: &AtomicBool) -> bool {
    id != 0 && !gone.load(Ordering::Acquire)
}

impl Drop for Bar {
    fn drop(&mut self) {
        let id = self.id;
        self.gone.store(true, Ordering::Release);
        if id == 0 { return; } // Inert handle for headless host-state tests.
        crate::lobby::clear_hosting_indicator(id);
        DispatchQueue::main().exec_async(move || {
            let old = PANELS.with(|p| p.borrow_mut().remove(&id));
            if let Some(old) = old {
                old.close();
                display_latest();
            }
        });
    }
}

pub fn show(name: &str, on_click: impl Fn() + Send + 'static) -> Bar {
    show_with_receiving(name, on_click, || false)
}

// Neither a forwarded peer label nor control characters can displace the cutoff button.
fn peer_label(name: &str) -> String {
    let mut chars = name.trim().chars().filter(|c| !c.is_control() && !matches!(
        c, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    ));
    let mut short: String = chars.by_ref().take(24).collect();
    if chars.next().is_some() { short.push('…'); }
    short
}

fn caption(name: &str, en: bool) -> String {
    if name.is_empty() { return if en { "Remote control active" } else { "正在被远程控制" }.into(); }
    if en { format!("{name} is controlling") } else { format!("{name} 正在控制") }
}

fn detail(seconds: u64, receiving: bool, en: bool) -> String {
    let suffix = match (receiving, en) {
        (false, _) => "", (true, true) => " · Receiving files", (true, false) => " · 正在接收文件",
    };
    format!("{:02}:{:02}{suffix}", seconds / 60, seconds % 60)
}

fn frame(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

fn clamp_center_x(area: NSRect, width: f64, margin: f64, center_x: f64) -> f64 {
    let half = width / 2.0;
    let min_x = area.origin.x + margin + half;
    let max_x = area.origin.x + area.size.width - margin - half;
    if min_x <= max_x {
        return center_x.clamp(min_x, max_x);
    }
    let tight_min = area.origin.x + half;
    let tight_max = area.origin.x + area.size.width - half;
    if tight_min <= tight_max {
        center_x.clamp(tight_min, tight_max)
    } else {
        area.origin.x + area.size.width / 2.0
    }
}

fn expanded_geometry(area: NSRect, center_x: f64) -> NSRect {
    let w = (area.size.width - EXPANDED_MARGIN_X * 2.0).clamp(1.0, EXPANDED_W);
    let h = area.size.height.clamp(1.0, EXPANDED_H);
    let cx = clamp_center_x(area, w, EXPANDED_MARGIN_X, center_x);
    let x = cx - w / 2.0;
    let y = area.origin.y + (area.size.height - h - EXPANDED_TOP_GAP).max(0.0);
    frame(x, y, w, h)
}

fn collapsed_geometry(area: NSRect, center_x: f64) -> NSRect {
    let w = area.size.width.clamp(1.0, COLLAPSED_HIT_W);
    let h = area.size.height.clamp(1.0, COLLAPSED_HIT_H);
    let cx = clamp_center_x(area, w, 0.0, center_x);
    let x = cx - w / 2.0;
    let y = area.origin.y + (area.size.height - h).max(0.0);
    frame(x, y, w, h)
}

fn pill_frame(hit_size: NSSize) -> NSRect {
    let w = PILL_W.min(hit_size.width);
    let h = PILL_H.min(hit_size.height);
    let x = (hit_size.width - w) / 2.0;
    let y = (hit_size.height - h - PILL_TOP_GAP).max(0.0);
    frame(x, y, w, h)
}

fn point_in_padded_rect(pt: NSPoint, rect: NSRect, pad: f64) -> bool {
    pt.x >= rect.origin.x - pad
        && pt.x <= rect.origin.x + rect.size.width + pad
        && pt.y >= rect.origin.y - pad
        && pt.y <= rect.origin.y + rect.size.height + pad
}

fn should_collapse(
    mode: Mode,
    pointer_inside: bool,
    dragging: bool,
    since_start: Duration,
    since_inside: Duration,
) -> bool {
    mode == Mode::Expanded
        && !pointer_inside
        && !dragging
        && since_start >= FIRST_SHOW
        && since_inside >= LINGER
}

pub(crate) fn show_with_receiving(
    name: &str, on_click: impl Fn() + Send + 'static, receiving: impl Fn() -> bool + Send + 'static,
) -> Bar {
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let gone = Arc::new(AtomicBool::new(false));
    let bar = Bar { id, gone: gone.clone() };
    if cfg!(feature = "preview") { return bar; }
    let start = Instant::now();
    let name = peer_label(name);
    let once = Mutex::new(Some(on_click));
    let stopping = gone.clone();
    let action: Disconnect = Arc::new(move || {
        if live(id, &stopping) {
            let callback = once.lock().unwrap_or_else(|e| e.into_inner()).take();
            if let Some(call) = callback { call(); }
        }
    });
    crate::lobby::set_hosting_indicator(id, name.clone(), gone.clone(), action.clone());
    DispatchQueue::main().exec_async(move || {
        if !live(id, &gone) { return; }
        let mtm = MainThreadMarker::new().expect("main queue");
        let Some(screen) = NSScreen::mainScreen(mtm).or_else(|| NSScreen::screens(mtm).firstObject()) else { return };
        let panel = Panel::new(mtm, id, &name, start, gone, action, Box::new(receiving), screen.visibleFrame());
        PANELS.with(|p| { p.borrow_mut().insert(id, panel); });
        display_latest();
    });
    bar
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcMacHostBarTarget"]
    #[ivars = u64]
    struct Target;

    impl Target {
        #[unsafe(method(cut:))]
        fn cut(&self, _: Option<&AnyObject>) {
            let action = PANELS.with(|p| p.borrow().get(self.ivars()).map(|p| p.action.clone()));
            if let Some(action) = action {
                let _ = std::thread::Builder::new().name("bar-disconnect".into()).spawn(move || action());
            }
        }

        #[unsafe(method(tick:))]
        fn tick(&self, _: &NSTimer) {
            let id = *self.ivars();
            // Do not capture UI references: drop may be queued before this refresh.
            DispatchQueue::main().exec_async(move || {
                PANELS.with(|p| {
                    if let Ok(mut map) = p.try_borrow_mut()
                        && let Some(panel) = map.get_mut(&id)
                        && live(id, &panel.gone)
                    {
                        panel.on_tick();
                    }
                });
            });
        }
    }
);

define_class!(
    // SAFETY: NSView subclass on main thread; no Drop.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcMacHostBarView"]
    #[ivars = u64]
    struct BarView;

    unsafe impl NSObjectProtocol for BarView {}

    impl BarView {
        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _ev: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method_id(hitTest:))]
        fn hit_test(&self, point: NSPoint) -> Option<Retained<NSView>> {
            let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: point] };
            if let Some(hit) = hit {
                let id = *self.ivars();
                let is_button = PANELS.with(|p| {
                    p.try_borrow().ok().and_then(|map| {
                        let panel = map.get(&id)?;
                        Some(panel.mode == Mode::Expanded && hit.isDescendantOf(&panel.button))
                    })
                }).unwrap_or(false);
                if is_button {
                    Some(hit)
                } else {
                    Some(Retained::into_super(self.retain()))
                }
            } else {
                None
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _ev: &NSEvent) {
            let id = *self.ivars();
            let x = NSEvent::mouseLocation().x;
            PANELS.with(|p| {
                if let Ok(mut map) = p.try_borrow_mut()
                    && let Some(panel) = map.get_mut(&id)
                {
                    panel.begin_drag(x);
                }
            });
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, _ev: &NSEvent) {
            let id = *self.ivars();
            let x = NSEvent::mouseLocation().x;
            PANELS.with(|p| {
                if let Ok(mut map) = p.try_borrow_mut()
                    && let Some(panel) = map.get_mut(&id)
                {
                    panel.update_drag(x);
                }
            });
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _ev: &NSEvent) {
            let id = *self.ivars();
            PANELS.with(|p| {
                if let Ok(mut map) = p.try_borrow_mut()
                    && let Some(panel) = map.get_mut(&id)
                {
                    panel.end_drag();
                }
            });
        }
    }
);

impl BarView {
    fn new(mtm: MainThreadMarker, id: u64, rect: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(id);
        unsafe { msg_send![super(this), initWithFrame: rect] }
    }
}

struct Panel {
    window: Retained<NSPanel>,
    root: Retained<BarView>,
    vev: Retained<NSVisualEffectView>,
    pill: Retained<NSView>,
    button: Retained<NSButton>,
    detail: Retained<NSTextField>,
    timer: Retained<NSTimer>,
    _target: Retained<Target>,
    gone: Arc<AtomicBool>,
    start: Instant,
    last_inside: Instant,
    last_detail: String,
    area: NSRect,
    center_x: f64,
    mode: Mode,
    dragging: bool,
    dragged: bool,
    drag_start_x: f64,
    drag_start_center_x: f64,
    action: Disconnect,
    receiving: Box<dyn Fn() -> bool + Send>,
}

thread_local! { static PANELS: RefCell<BTreeMap<u64, Panel>> = const { RefCell::new(BTreeMap::new()) }; }

fn display_latest() {
    // Independent file sessions may overlap the desktop. Ending the newest must
    // restore the still-active older indicator, not leave the local screen unmarked.
    let windows: Vec<_> = PANELS.with(|p| {
        let p = p.borrow();
        let current = p.iter().rev().find(|(id, e)| live(**id, &e.gone)).map(|(id, _)| *id);
        p.iter().map(|(id, e)| (Some(*id) == current, e.window.clone())).collect()
    });
    for (front, win) in windows {
        if front { win.orderFrontRegardless(); } else { win.orderOut(None); }
    }
}

impl Panel {
    fn new(mtm: MainThreadMarker, id: u64, name: &str, start: Instant, gone: Arc<AtomicBool>,
        action: Disconnect, receiving: Box<dyn Fn() -> bool + Send>, area: NSRect) -> Self {
        let center_x = area.origin.x + area.size.width / 2.0;
        let rect = expanded_geometry(area, center_x);
        let col_rect = collapsed_geometry(area, center_x);

        let window = NSPanel::initWithContentRect_styleMask_backing_defer(NSPanel::alloc(mtm), rect,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel, NSBackingStoreType::Buffered, false);
        unsafe { window.setReleasedWhenClosed(false) };
        window.setFloatingPanel(true);
        window.setBecomesKeyOnlyIfNeeded(true);
        window.setHidesOnDeactivate(false);
        window.setSharingType(NSWindowSharingType::None);
        window.setLevel(NSFloatingWindowLevel);
        window.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle);
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(true);

        let root = BarView::new(mtm, id, frame(0.0, 0.0, rect.size.width, rect.size.height));
        root.setWantsLayer(true);
        window.setContentView(Some(&root));

        let vev = NSVisualEffectView::initWithFrame(
            NSVisualEffectView::alloc(mtm),
            frame(0.0, 0.0, rect.size.width, rect.size.height),
        );
        vev.setMaterial(NSVisualEffectMaterial::HUDWindow);
        vev.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        vev.setState(NSVisualEffectState::Active);
        vev.setWantsLayer(true);
        if let Some(layer) = vev.layer() {
            layer.setCornerRadius(rect.size.height / 2.0);
            layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
            layer.setMasksToBounds(true);
            layer.setBorderWidth(0.5);
            let rim = NSColor::whiteColor().colorWithAlphaComponent(0.22).CGColor();
            layer.setBorderColor(Some(&rim));
        }
        root.addSubview(&vev);

        let w = rect.size.width;
        let h = rect.size.height;
        let dot = NSView::initWithFrame(NSView::alloc(mtm), frame(16.0, (h - 8.0) / 2.0, 8.0, 8.0));
        dot.setWantsLayer(true);
        if let Some(layer) = dot.layer() {
            layer.setCornerRadius(4.0);
            layer.setBackgroundColor(Some(&NSColor::systemRedColor().CGColor()));
        }
        vev.addSubview(&dot);

        let label = |s: &str, font: Retained<NSFont>, color: Retained<NSColor>, rect: NSRect| {
            let label = NSTextField::labelWithString(&NSString::from_str(s), mtm);
            label.setFont(Some(&font));
            label.setTextColor(Some(&color));
            label.setMaximumNumberOfLines(1);
            label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
            label.setFrame(rect);
            vev.addSubview(&label);
            label
        };

        let target: Retained<Target> = unsafe { msg_send![super(Target::alloc(mtm).set_ivars(id)), init] };
        let button = unsafe { NSButton::buttonWithTitle_target_action(
            &NSString::from_str(tr("断开", "Disconnect")), Some(&target), Some(sel!(cut:)), mtm) };
        button.sizeToFit();
        let btn_size = button.frame().size;
        let btn_w = btn_size.width.max(if is_en() { 88.0 } else { 68.0 }).min(w);
        let btn_h = btn_size.height.min(h);
        let btn_x = (w - btn_w - 10.0).max(0.0);
        button.setFrame(frame(btn_x, (h - btn_h) / 2.0, btn_w, btn_h));

        let text_x = 32.0;
        let text_w = (btn_x - text_x - 12.0).max(0.0);
        label(&caption(name, is_en()), NSFont::boldSystemFontOfSize(13.0), NSColor::labelColor(),
            frame(text_x, (h / 2.0).min((h - 18.0).max(0.0)), text_w, 17.0));
        let initial_detail = detail(start.elapsed().as_secs(), receiving(), is_en());
        let status = label(
            &initial_detail,
            NSFont::monospacedDigitSystemFontOfSize_weight(11.5, unsafe { NSFontWeightRegular }),
            NSColor::secondaryLabelColor(),
            frame(text_x, 7.0, text_w, 15.0),
        );
        vev.addSubview(&button);

        let pill_rect = pill_frame(col_rect.size);
        let pill = NSView::initWithFrame(NSView::alloc(mtm), pill_rect);
        pill.setWantsLayer(true);
        if let Some(layer) = pill.layer() {
            layer.setCornerRadius(pill_rect.size.height / 2.0);
            layer.setCornerCurve(unsafe { kCACornerCurveContinuous });
            let red = NSColor::systemRedColor().colorWithAlphaComponent(0.92).CGColor();
            layer.setBackgroundColor(Some(&red));
        }
        pill.setHidden(true);
        root.addSubview(&pill);

        let timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            TICK_SECS, &target, sel!(tick:), None, true) };
        Self {
            window, root, vev, pill, button, detail: status, timer, _target: target, gone,
            start, last_inside: start, last_detail: initial_detail, area, center_x,
            mode: Mode::Expanded, dragging: false, dragged: false,
            drag_start_x: 0.0, drag_start_center_x: center_x, action, receiving,
        }
    }

    fn set_mode(&mut self, mode: Mode) {
        if self.mode == mode { return; }
        self.mode = mode;
        match mode {
            Mode::Collapsed => {
                if let Some(layer) = self.root.layer() {
                    let hit = NSColor::colorWithWhite_alpha(0.0, 0.01).CGColor();
                    layer.setBackgroundColor(Some(&hit));
                }
                self.vev.setHidden(true);
                self.pill.setHidden(false);
                self.window.setHasShadow(false);
                let rect = collapsed_geometry(self.area, self.center_x);
                self.window.setFrame_display(rect, true);
                self.window.invalidateShadow();
            }
            Mode::Expanded => {
                self.last_inside = Instant::now();
                if let Some(layer) = self.root.layer() {
                    layer.setBackgroundColor(None);
                }
                self.pill.setHidden(true);
                self.vev.setHidden(false);
                let rect = expanded_geometry(self.area, self.center_x);
                self.window.setFrame_display(rect, true);
                self.window.setHasShadow(true);
                self.window.invalidateShadow();
            }
        }
    }

    fn on_tick(&mut self) {
        let text = detail(self.start.elapsed().as_secs(), (self.receiving)(), is_en());
        if text != self.last_detail {
            self.detail.setStringValue(&NSString::from_str(&text));
            self.last_detail = text;
        }
        if self.mode == Mode::Expanded {
            let inside = point_in_padded_rect(NSEvent::mouseLocation(), self.window.frame(), HOVER_PAD);
            if inside {
                self.last_inside = Instant::now();
            } else if should_collapse(self.mode, false, self.dragging, self.start.elapsed(), self.last_inside.elapsed()) {
                self.set_mode(Mode::Collapsed);
            }
        }
    }

    fn begin_drag(&mut self, screen_x: f64) {
        self.dragging = true;
        self.dragged = false;
        self.drag_start_x = screen_x;
        self.drag_start_center_x = self.center_x;
    }

    fn update_drag(&mut self, screen_x: f64) {
        if !self.dragging { return; }
        let dx = screen_x - self.drag_start_x;
        if !self.dragged && dx.abs() < DRAG_THRESHOLD { return; }
        self.dragged = true;
        let target_cx = self.drag_start_center_x + dx;
        let rect = match self.mode {
            Mode::Expanded => expanded_geometry(self.area, target_cx),
            Mode::Collapsed => collapsed_geometry(self.area, target_cx),
        };
        self.center_x = rect.origin.x + rect.size.width / 2.0;
        self.window.setFrameOrigin(rect.origin);
        if self.mode == Mode::Expanded {
            self.last_inside = Instant::now();
        }
    }

    fn end_drag(&mut self) {
        if !self.dragging { return; }
        self.dragging = false;
        let was_dragged = self.dragged;
        self.dragged = false;
        if !was_dragged && self.mode == Mode::Collapsed {
            self.set_mode(Mode::Expanded);
        } else if self.mode == Mode::Expanded {
            self.last_inside = Instant::now();
        }
    }

    fn close(self) {
        self.timer.invalidate();
        unsafe { self.button.setTarget(None); self.button.setAction(None); }
        self.window.orderOut(None);
        self.window.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receiving_and_elapsed_are_independent_of_peer_text() {
        assert_eq!(detail(0, false, true), "00:00");
        assert_eq!(detail(3599, true, true), "59:59 · Receiving files");
        assert_eq!(detail(3600, true, false), "60:00 · 正在接收文件");
        assert_eq!(caption("Mac", false), "Mac 正在控制");
        assert_eq!(caption("", true), "Remote control active");
        assert_eq!(peer_label("Jo\n\u{202e}hn"), "John");
        assert!(peer_label(&"甲".repeat(25)).ends_with('…'));
    }

    #[test]
    fn clamp_center_x_respects_margins_and_falls_back_on_tiny_displays() {
        let area = frame(0.0, 0.0, 1440.0, 900.0);
        assert_eq!(clamp_center_x(area, 340.0, 8.0, 720.0), 720.0);
        assert_eq!(clamp_center_x(area, 340.0, 8.0, -500.0), 178.0);
        assert_eq!(clamp_center_x(area, 340.0, 8.0, 2000.0), 1262.0);

        let tiny = frame(80.0, 20.0, 10.0, 10.0);
        assert_eq!(clamp_center_x(tiny, 6.0, 8.0, 0.0), 83.0);
        assert_eq!(clamp_center_x(tiny, 6.0, 8.0, 500.0), 87.0);
    }

    #[test]
    fn expanded_geometry_fits_negative_origin_and_tiny_displays() {
        let std = frame(0.0, 0.0, 1440.0, 900.0);
        let r = expanded_geometry(std, 720.0);
        assert_eq!(r, frame(550.0, 846.0, 340.0, 48.0));

        for area in [frame(-1920.0, -100.0, 1920.0, 1050.0), frame(80.0, 20.0, 190.0, 50.0), frame(80.0, 20.0, 12.0, 12.0)] {
            for cx in [area.origin.x - 500.0, area.origin.x + area.size.width / 2.0, area.origin.x + area.size.width + 500.0] {
                let r = expanded_geometry(area, cx);
                assert!(r.origin.x >= area.origin.x && r.origin.y >= area.origin.y);
                assert!(r.origin.x + r.size.width <= area.origin.x + area.size.width);
                assert!(r.origin.y + r.size.height <= area.origin.y + area.size.height);
            }
        }
    }

    #[test]
    fn collapsed_geometry_anchors_flush_at_top_and_centers_pill() {
        let std = frame(0.0, 0.0, 1440.0, 900.0);
        let r = collapsed_geometry(std, 720.0);
        assert_eq!(r, frame(678.0, 882.0, 84.0, 18.0));
        assert_eq!(pill_frame(r.size), frame(10.0, 10.0, 64.0, 5.0));

        for area in [frame(-1920.0, -100.0, 1920.0, 1050.0), frame(80.0, 20.0, 40.0, 10.0)] {
            for cx in [area.origin.x - 500.0, area.origin.x + area.size.width / 2.0, area.origin.x + area.size.width + 500.0] {
                let r = collapsed_geometry(area, cx);
                assert!(r.origin.x >= area.origin.x && r.origin.y >= area.origin.y);
                assert!(r.origin.x + r.size.width <= area.origin.x + area.size.width);
                assert_eq!(r.origin.y + r.size.height, area.origin.y + area.size.height);
            }
        }
    }

    #[test]
    fn should_collapse_respects_first_show_linger_hover_and_drag() {
        let long = Duration::from_secs(5);
        let short = Duration::from_millis(500);
        assert!(should_collapse(Mode::Expanded, false, false, FIRST_SHOW, LINGER));
        assert!(!should_collapse(Mode::Collapsed, false, false, long, long));
        assert!(!should_collapse(Mode::Expanded, true, false, long, long));
        assert!(!should_collapse(Mode::Expanded, false, true, long, long));
        assert!(!should_collapse(Mode::Expanded, false, false, short, long));
        assert!(!should_collapse(Mode::Expanded, false, false, long, short));
    }

    #[test]
    fn dropped_or_inert_session_never_creates_a_panel() {
        let gone = AtomicBool::new(false);
        assert!(!live(0, &gone));
        assert!(live(1, &gone));
        gone.store(true, Ordering::Release);
        assert!(!live(1, &gone));
    }
}
