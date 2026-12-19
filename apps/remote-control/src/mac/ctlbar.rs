//! Local indication and cutoff for an admitted hosting session. Only the main queue owns AppKit objects.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{Arc, Mutex, atomic::{AtomicBool, AtomicU64, Ordering}},
    time::Instant,
};

use dispatch2::DispatchQueue;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::{AnyObject, NSObject}, sel};
use objc2_app_kit::{NSBackingStoreType, NSButton, NSColor, NSFloatingWindowLevel, NSFont, NSPanel,
    NSScreen, NSTextField, NSWindowCollectionBehavior, NSWindowSharingType, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, NSTimer};

use crate::i18n::{is_en, tr};

type Disconnect = Arc<dyn Fn() + Send + Sync>;
static NEXT: AtomicU64 = AtomicU64::new(1);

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

fn geometry(area: NSRect) -> NSRect {
    let w = (area.size.width - 12.0).clamp(1.0, 420.0);
    let h = area.size.height.clamp(1.0, 54.0);
    let x = area.origin.x + (area.size.width - w).max(0.0) / 2.0;
    let y = area.origin.y + (area.size.height - h - 8.0).max(0.0);
    frame(x, y, w, h)
}

fn frame(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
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
                    if let Some(panel) = p.borrow().get(&id) && live(id, &panel.gone) {
                        let text = detail(panel.start.elapsed().as_secs(), (panel.receiving)(), is_en());
                        panel.detail.setStringValue(&NSString::from_str(&text));
                    }
                });
            });
        }
    }
);

struct Panel {
    window: Retained<NSPanel>,
    button: Retained<NSButton>,
    detail: Retained<NSTextField>,
    timer: Retained<NSTimer>,
    _target: Retained<Target>,
    gone: Arc<AtomicBool>,
    start: Instant,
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
        let rect = geometry(area);
        let window = NSPanel::initWithContentRect_styleMask_backing_defer(NSPanel::alloc(mtm), rect,
            NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel, NSBackingStoreType::Buffered, false);
        unsafe { window.setReleasedWhenClosed(false) };
        window.setFloatingPanel(true);
        window.setBecomesKeyOnlyIfNeeded(true);
        window.setHidesOnDeactivate(false);
        window.setMovableByWindowBackground(true);
        window.setSharingType(NSWindowSharingType::None);
        window.setLevel(NSFloatingWindowLevel);
        window.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary
            | NSWindowCollectionBehavior::Stationary | NSWindowCollectionBehavior::IgnoresCycle);
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setHasShadow(true);
        let view = window.contentView().expect("panel content");
        view.setWantsLayer(true);
        if let Some(layer) = view.layer() {
            layer.setCornerRadius(18.0);
            layer.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(0.12, 0.13, 0.16, 0.96).CGColor()));
        }
        let label = |s: &str, font: Retained<NSFont>, color: Retained<NSColor>, rect: NSRect| {
            let label = NSTextField::labelWithString(&NSString::from_str(s), mtm);
            label.setFont(Some(&font));
            label.setTextColor(Some(&color));
            label.setFrame(rect);
            view.addSubview(&label);
            label
        };
        let w = rect.size.width;
        let btn = 94.0_f64.min(w);
        let text_width = (w - btn - 48.0).max(0.0);
        label("●", NSFont::systemFontOfSize(13.0), NSColor::systemRedColor(), frame(13.0, 17.0, 20.0, 21.0));
        label(&caption(name, is_en()), NSFont::boldSystemFontOfSize(13.0), NSColor::whiteColor(),
            frame(34.0, 28.0, text_width, 18.0));
        let status = label(&detail(start.elapsed().as_secs(), receiving(), is_en()), NSFont::systemFontOfSize(12.0),
            NSColor::whiteColor(), frame(34.0, 8.0, text_width, 17.0));
        let target: Retained<Target> = unsafe { msg_send![super(Target::alloc(mtm).set_ivars(id)), init] };
        let button = unsafe { NSButton::buttonWithTitle_target_action(
            &NSString::from_str(tr("断开", "Disconnect")), Some(&target), Some(sel!(cut:)), mtm) };
        button.setFrame(frame((w - btn - 9.0).max(0.0), 11.0, btn, 30.0));
        view.addSubview(&button);
        let timer = unsafe { NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            1.0, &target, sel!(tick:), None, true) };
        Self { window, button, detail: status, timer, _target: target, gone, start, action, receiving }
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
    fn panel_fits_negative_origin_and_small_displays() {
        for area in [frame(-1920.0, -100.0, 1920.0, 1050.0), frame(80.0, 20.0, 190.0, 50.0)] {
            let r = geometry(area);
            assert!(r.origin.x >= area.origin.x && r.origin.y >= area.origin.y);
            assert!(r.origin.x + r.size.width <= area.origin.x + area.size.width);
            assert!(r.origin.y + r.size.height <= area.origin.y + area.size.height);
        }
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
