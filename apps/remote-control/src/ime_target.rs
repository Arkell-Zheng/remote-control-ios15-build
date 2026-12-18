//! One read-only UIA sample after a confirmed, successfully injected tap.
//! No text is read and no window is activated. Provider failures mean no reply.
use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex, OnceLock, Weak, atomic::{AtomicBool, AtomicU64, Ordering}},
    thread,
    time::{Duration, Instant},
};

use iroh::endpoint::Connection;
use tokio::sync::mpsc::UnboundedSender;
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, POINT, RECT},
        System::{Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
            StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME},
            Threading::GetCurrentThreadId, Variant::{VARIANT, VT_BOOL}},
        UI::{Accessibility::*, WindowsAndMessaging::{GA_ROOT, GetAncestor, GetDesktopWindow,
            GetForegroundWindow, GetPhysicalCursorPos, GetShellWindow, GetWindowThreadProcessId, WindowFromPhysicalPoint}},
    },
    core::BOOL,
};

use crate::{desktop, pipeline::PipeShared, privacy::PrivacyController, proto::Msg};

type Sampled = UnboundedSender<(u64, Option<u64>, Msg)>;
const MAX_AGE: Duration = Duration::from_millis(650);

pub(super) struct Session {
    conn: Connection,
    closed: AtomicBool,
    input_epoch: AtomicU64,
    sh: Arc<PipeShared>,
    privacy: PrivacyController,
    out: Sampled,
}

impl Session {
    pub(super) fn new(conn: Connection, sh: Arc<PipeShared>, privacy: PrivacyController, out: Sampled) -> Self {
        Self { conn, sh, privacy, out, closed: AtomicBool::new(false), input_epoch: AtomicU64::new(0) }
    }

    pub(super) fn invalidate(&self) { self.input_epoch.fetch_add(1, Ordering::AcqRel); }
    pub(super) fn close(&self) { self.closed.store(true, Ordering::Release); }

    pub(super) fn screen(&self, generation: u64, rect: RECT) -> Option<Screen> {
        let s = &self.sh;
        let window = s.target_window.load(Ordering::Acquire);
        if self.closed.load(Ordering::Acquire) || s.read_only || s.stop.load(Ordering::Acquire) || !s.output.permits(generation)
            || s.viewer_away.load(Ordering::Acquire) || s.no_display.load(Ordering::Acquire)
            || *s.display.lock().unwrap() != rect || !s.monitors.touch_output_ready(rect, window != 0)
            || s.target_window_changed.load(Ordering::Acquire)
            || self.conn.close_reason().is_some() || self.privacy.is_active()
        {
            return None;
        }
        Some(Screen { generation, input_epoch: self.input_epoch.load(Ordering::Acquire), monitor: s.monitors.active_id()?, rect, window })
    }

    pub(super) fn matches(&self, screen: &Screen) -> bool {
        self.screen(screen.generation, screen.rect).as_ref() == Some(screen)
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Screen {
    generation: u64,
    input_epoch: u64,
    monitor: String,
    rect: RECT,
    window: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Hit { point: POINT, root: isize }

impl Screen {
    pub(super) fn point(&self) -> Option<Hit> {
        let mut p = POINT::default();
        unsafe { GetPhysicalCursorPos(&mut p) }.ok()?;
        let r = self.rect;
        if !(r.left..r.right).contains(&p.x) || !(r.top..r.bottom).contains(&p.y) { return None; }
        let root = root_at(p)?;
        (self.window == 0 || root as u64 == self.window).then_some(Hit { point: p, root })
    }
}

fn root_at(point: POINT) -> Option<isize> {
    let w = unsafe { GetAncestor(WindowFromPhysicalPoint(point), GA_ROOT) };
    (!w.is_invalid()).then_some(w.0 as isize)
}

pub(super) fn paired(down: &mut Option<Screen>, up: Option<Screen>, inserted: bool) -> Option<Screen> {
    let down = down.take()?;
    up.filter(|s| inserted && s == &down)
}

struct Job {
    session: Weak<Session>,
    screen: Screen,
    hit: Hit,
    seq: u32,
    at: Instant,
}

fn same_process(a: HWND, b: HWND) -> bool {
    if a.is_invalid() || b.is_invalid() { return false; }
    if a == b { return true; }
    let (mut pa, mut pb) = (0u32, 0u32);
    unsafe {
        GetWindowThreadProcessId(a, Some(&mut pa));
        GetWindowThreadProcessId(b, Some(&mut pb));
    }
    pa != 0 && pa == pb
}

impl Job {
    fn current(&self) -> bool {
        if self.at.elapsed() >= MAX_AGE
            || !self.session.upgrade().is_some_and(|s| s.matches(&self.screen))
            || !desktop::user_desktop_shown()
            || desktop::session_locked(desktop::enabled()) != Some(false)
        {
            return false;
        }
        let fg = unsafe { GetForegroundWindow() };
        if fg.is_invalid() { return false; }
        if self.screen.window != 0 && fg.0 as u64 != self.screen.window {
            return false;
        }
        let Some(at_point) = root_at(self.hit.point) else { return false; };
        let point_hwnd = HWND(at_point as *mut _);
        (at_point == fg.0 as isize || same_process(point_hwnd, fg))
            && self.at.elapsed() < MAX_AGE
    }
}

type Slot = (Mutex<Option<Job>>, Condvar);

pub(super) fn submit(session: Weak<Session>, screen: Screen, hit: Hit, seq: u32) {
    static SLOT: OnceLock<Option<Arc<Slot>>> = OnceLock::new();
    let at = Instant::now();
    if let Some(slot) = SLOT.get_or_init(|| {
        let slot = Arc::new(Slot::default());
        let worker = slot.clone();
        match thread::Builder::new().name("ime-target".into()).spawn(move || run(&worker)) {
            Ok(_) => Some(slot),
            Err(e) => { crate::log!("ime target worker unavailable: {e}"); None }
        }
    }) {
        *slot.0.lock().unwrap() = Some(Job { session, screen, hit, seq, at });
        slot.1.notify_one();
    }
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) { unsafe { CoUninitialize() } }
}

// The worker never changes desktop. Do not initialize UIA on a thread born on a secure desktop.
fn default_thread_desktop() -> bool {
    let Ok(d) = (unsafe { GetThreadDesktop(GetCurrentThreadId()) }) else { return false };
    let mut name = [0u16; 64];
    let mut bytes = 0;
    unsafe { GetUserObjectInformationW(HANDLE(d.0), UOI_NAME, Some(name.as_mut_ptr().cast()),
        std::mem::size_of_val(&name) as u32, Some(&mut bytes)) }.is_ok()
        && String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(name.len())])
            .eq_ignore_ascii_case("Default")
}

fn automation() -> windows::core::Result<(Apartment, IUIAutomation2)> {
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let apartment = Apartment;
        let uia: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        uia.SetConnectionTimeout(100)?;
        uia.SetTransactionTimeout(100)?;
        Ok((apartment, uia))
    }
}

fn run(slot: &Slot) {
    if !default_thread_desktop() { return; }
    let (_apartment, uia) = match automation() {
        Ok(setup) => setup,
        Err(e) => { crate::log!("ime target automation unavailable: {e}"); return; }
    };
    // Keys cannot be recycled while the entry holds a Weak. No COM interface crosses threads.
    let mut fields: HashMap<usize, (Weak<Session>, Option<(IUIAutomationElement, u32)>)> = HashMap::new();
    loop {
        let job = {
            let mut pending = slot.1.wait_while(slot.0.lock().unwrap(), |p| p.is_none()).unwrap();
            pending.take().unwrap()
        };
        fields.retain(|_, (session, _)| session.strong_count() != 0);
        let deadline = job.at + MAX_AGE;
        let mut result = None;
        for &ms in &[50u64, 120, 220, 350] {
            let target = job.at + Duration::from_millis(ms);
            if let Some(wait) = target.checked_duration_since(Instant::now()) {
                let pending = slot.0.lock().unwrap();
                let (pending, _) = slot.1.wait_timeout_while(pending, wait, |p| p.is_none()).unwrap();
                if pending.is_some() { break; }
            }
            if !job.current() { break; }
            if let Some(sampled) = sample(&uia, job.hit, deadline) {
                result = Some(sampled);
                break;
            }
        }
        let Some(result) = result else { continue };
        let last = &mut fields.entry(job.session.as_ptr() as usize)
            .or_insert_with(|| (job.session.clone(), None)).1;
        if Instant::now() >= deadline { continue; }
        let Some(field) = field_id(last.as_ref(), result.as_ref(), job.seq,
            |a, b| unsafe { uia.CompareElements(a, b) }.ok().map(|v| v.as_bool()))
        else { continue };
        if job.current() && let Some(session) = job.session.upgrade()
            && session.out.send((job.screen.generation, None, Msg::ImeTarget { seq: job.seq, field })).is_ok()
        {
            *last = result.map(|el| (el, field));
        }
    }
}

// None from the comparator is Unknown, not a new field. An explicit No alone clears the field.
fn field_id<T>(last: Option<&(T, u32)>, edit: Option<&T>, seq: u32,
    same: impl FnOnce(&T, &T) -> Option<bool>) -> Option<u32> {
    match (last, edit) {
        (_, None) => Some(0),
        (Some((old, id)), Some(el)) if same(old, el)? => Some(*id),
        _ => Some(seq),
    }
}

fn strict_bool(v: VARIANT) -> Option<bool> {
    if v.vt() != VT_BOOL { return None; } // UIA's NotSupported and Mixed values are COM sentinels.
    match unsafe { v.Anonymous.Anonymous.Anonymous.boolVal.0 } {
        0 => Some(false), -1 => Some(true), _ => None,
    }
}

// Stop initiating provider calls when the overall budget is gone. A late provider cannot publish.
macro_rules! query {
    ($end:expr, $e:expr) => {{
        if Instant::now() >= $end { return None; }
        unsafe { $e }.ok()?
    }};
}

fn property(el: &IUIAutomationElement, id: UIA_PROPERTY_ID, end: Instant) -> Option<bool> {
    strict_bool(query!(end, el.GetCurrentPropertyValue(id)))
}

fn within(uia: &IUIAutomation, leaf: &IUIAutomationElement, ancestor: &IUIAutomationElement, end: Instant) -> Option<bool> {
    if query!(end, uia.CompareElements(leaf, ancestor)).as_bool() { return Some(true); }
    let walker = query!(end, uia.ControlViewWalker());
    let mut node = leaf.clone();
    for _ in 0..8 {
        if Instant::now() >= end { return None; }
        let Ok(parent) = (unsafe { walker.GetParentElement(&node) }) else { return Some(false); };
        if query!(end, uia.CompareElements(&parent, ancestor)).as_bool() { return Some(true); }
        node = parent;
    }
    Some(false)
}

// The first actual HWND in the bounded chain must belong to the foreground window or a same-process popup.
// In particular, a common Document/browser root does not prove two fields are the same.
fn belongs(uia: &IUIAutomation, el: &IUIAutomationElement, fg: HWND, end: Instant) -> Option<bool> {
    let walker = query!(end, uia.ControlViewWalker());
    let mut node = el.clone();
    for _ in 0..12 {
        let hwnd = query!(end, node.CurrentNativeWindowHandle());
        if !hwnd.is_invalid() {
            let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
            return Some(root == fg || same_process(root, fg));
        }
        node = query!(end, walker.GetParentElement(&node));
    }
    None
}

fn point_in_element(el: &IUIAutomationElement, point: POINT, end: Instant) -> Option<bool> {
    let r = query!(end, el.CurrentBoundingRectangle());
    Some(r.right > r.left && r.bottom > r.top
        && (r.left..r.right).contains(&point.x)
        && (r.top..r.bottom).contains(&point.y))
}

fn is_editable_candidate(el: &IUIAutomationElement, kind: UIA_CONTROLTYPE_ID, end: Instant) -> Option<bool> {
    if kind == UIA_EditControlTypeId || kind == UIA_DocumentControlTypeId {
        return Some(true);
    }
    if kind == UIA_GroupControlTypeId || kind == UIA_CustomControlTypeId || kind == UIA_PaneControlTypeId {
        if property(el, UIA_IsTextEditPatternAvailablePropertyId, end)?
            || property(el, UIA_IsValuePatternAvailablePropertyId, end)?
            || property(el, UIA_IsTextPatternAvailablePropertyId, end)?
            || property(el, UIA_IsTextChildPatternAvailablePropertyId, end)?
        {
            return Some(true);
        }
    }
    Some(false)
}

fn readonly_at(text: &IUIAutomationTextPattern, point: POINT, end: Instant) -> Option<(IUIAutomationTextRange, bool)> {
    let range = query!(end, text.RangeFromPoint(point));
    let ro = strict_bool(query!(end, range.GetAttributeValue(UIA_IsReadOnlyAttributeId)))?;
    Some((range, ro))
}

// A mismatch is Unknown, never evidence that a user left the previous field.
fn editor_verdict(read_only: bool, focused: impl FnOnce() -> Option<bool>) -> Option<bool> {
    if read_only { Some(false) } else { focused()?.then_some(true) }
}

// Outer None = Unknown; inner None = definitely not an editable field.
fn sample(uia: &IUIAutomation, hit: Hit, end: Instant) -> Option<Option<IUIAutomationElement>> {
    let fg = unsafe { GetForegroundWindow() };
    if fg.is_invalid() { return None; }
    let hit_el = query!(end, uia.ElementFromPoint(hit.point));
    if !belongs(uia, &hit_el, fg, end)? || property(&hit_el, UIA_IsPasswordPropertyId, end)?
        || property(&hit_el, UIA_IsOffscreenPropertyId, end)? { return None; }
    let hit_kind = query!(end, hit_el.CurrentControlType());
    // A click inside a contenteditable/rich-text box may land on a child Text/Group leaf,
    // and a click on Chrome's Omnibox or Start Menu search may open a popup over the focused Edit.
    let mut el = hit_el.clone();
    let mut kind = hit_kind;
    let mut candidate = is_editable_candidate(&el, kind, end)?;
    if !candidate && kind != UIA_ButtonControlTypeId {
        if let Ok(focus) = unsafe { uia.GetFocusedElement() } {
            if Instant::now() >= end { return None; }
            if let Ok(fk) = unsafe { focus.CurrentControlType() }
                && belongs(uia, &focus, fg, end) == Some(true)
                && is_editable_candidate(&focus, fk, end) == Some(true)
                && (within(uia, &hit_el, &focus, end) == Some(true)
                    || point_in_element(&focus, hit.point, end) == Some(true))
            {
                if property(&focus, UIA_IsPasswordPropertyId, end)?
                    || property(&focus, UIA_IsOffscreenPropertyId, end)? { return None; }
                el = focus;
                kind = fk;
                candidate = true;
            }
        }
    }
    let result = if kind == UIA_ButtonControlTypeId {
        None
    } else if candidate {
        let value_ro = if property(&el, UIA_IsValuePatternAvailablePropertyId, end)? {
            let value = query!(end, el.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId));
            Some(query!(end, value.CurrentIsReadOnly()).as_bool())
        } else { None };
        let ro = if let Some(ro) = value_ro.filter(|ro| *ro || kind != UIA_DocumentControlTypeId) {
            ro
        } else if property(&el, UIA_IsTextPatternAvailablePropertyId, end)? {
            let text = query!(end, el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId));
            let (_point, ro) = readonly_at(&text, hit.point, end)?;
            if !ro && kind == UIA_DocumentControlTypeId {
                let text2 = query!(end, el.GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id));
                let mut active = BOOL::default();
                let caret = query!(end, text2.GetCaretRange(&mut active));
                if !active.as_bool() || strict_bool(query!(end, caret.GetAttributeValue(UIA_IsReadOnlyAttributeId)))? {
                    return None;
                }
            }
            ro
        } else if property(&el, UIA_IsTextChildPatternAvailablePropertyId, end)? {
            let child = query!(end, el.GetCurrentPatternAs::<IUIAutomationTextChildPattern>(UIA_TextChildPatternId));
            let range = query!(end, child.TextRange());
            strict_bool(query!(end, range.GetAttributeValue(UIA_IsReadOnlyAttributeId)))?
        } else if property(&hit_el, UIA_IsTextChildPatternAvailablePropertyId, end)? {
            let child = query!(end, hit_el.GetCurrentPatternAs::<IUIAutomationTextChildPattern>(UIA_TextChildPatternId));
            let range = query!(end, child.TextRange());
            strict_bool(query!(end, range.GetAttributeValue(UIA_IsReadOnlyAttributeId)))?
        } else {
            return None;
        };
        editor_verdict(ro, || {
            let focus = query!(end, uia.GetFocusedElement());
            Some(query!(end, uia.CompareElements(&el, &focus)).as_bool()
                && property(&el, UIA_IsEnabledPropertyId, end)?
                && property(&el, UIA_IsKeyboardFocusablePropertyId, end)?
                && property(&el, UIA_HasKeyboardFocusPropertyId, end)?)
        })?.then(|| el.clone())
    } else if kind == UIA_TextControlTypeId {
        // A label inside an editor is not automatically static text.
        let text = query!(end, el.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId));
        if !readonly_at(&text, hit.point, end)?.1 { return None; }
        None
    } else {
        let hwnd = query!(end, el.CurrentNativeWindowHandle());
        if hwnd.is_invalid() || (hwnd != unsafe { GetDesktopWindow() } && hwnd != unsafe { GetShellWindow() }) { return None; }
        None
    };
    if result.is_some() {
        let focused = query!(end, uia.GetFocusedElement());
        if !query!(end, uia.CompareElements(&el, &focused)).as_bool() { return None; }
    }
    let still_hit = query!(end, uia.ElementFromPoint(hit.point));
    query!(end, uia.CompareElements(&hit_el, &still_hit)).as_bool().then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ime_target_up_requires_successful_down_on_same_generation_and_screen() {
        let screen = |generation, id: &str| Screen { generation, input_epoch: 0, monitor: id.into(), rect: RECT::default(), window: 0 };
        assert!(paired(&mut None, Some(screen(2, "a")), true).is_none());
        for (gen_id, id, inserted) in [(4,"a",true), (2,"b",true), (2,"a",false)] {
            let mut held = Some(screen(2, "a"));
            assert!(paired(&mut held, Some(screen(gen_id,id)), inserted).is_none());
            assert!(held.is_none());
        }
        let mut held = Some(screen(2, "a"));
        let mut resumed = screen(2, "a");
        resumed.input_epoch += 1; // background and return with the very same monitor/output generation
        assert!(paired(&mut held, Some(resumed), true).is_none());
        let mut held = Some(screen(2, "a"));
        assert_eq!(paired(&mut held, Some(screen(2, "a")), true), Some(screen(2,"a")));
        assert!(held.is_none());
    }

    #[test]
    fn ime_target_readonly_no_focus_yes_or_unknown() {
        assert_eq!(editor_verdict(true, || panic!("read-only needs no focus query")), Some(false));
        assert_eq!(editor_verdict(false, || Some(true)), Some(true));
        assert_eq!(editor_verdict(false, || Some(false)), None);
        assert_eq!(editor_verdict(false, || None), None);
    }

    #[test]
    fn ime_target_native_uia8_installs_both_timeouts() {
        let (_apartment, uia) = automation().unwrap();
        unsafe {
            assert_eq!(uia.ConnectionTimeout().unwrap(), 100);
            assert_eq!(uia.TransactionTimeout().unwrap(), 100);
        }
    }

    #[test]
    fn ime_target_field_identity_reuse_clear_and_unknown() {
        let last = Some(&(42, 5));
        let compare = |a: &i32, b: &i32| Some(a == b);
        assert_eq!(field_id(None, Some(&42), 5, compare), Some(5));
        assert_eq!(field_id(last, Some(&42), 6, compare), Some(5));
        assert_eq!(field_id(last, Some(&43), 6, compare), Some(6));
        assert_eq!(field_id(last, None, 6, compare), Some(0));
        assert_eq!(field_id(last, Some(&42), 6, |_, _| None), None);
        assert_eq!(strict_bool(VARIANT::default()), None);
        assert_eq!(strict_bool(VARIANT::from(0i32)), None);
        assert_eq!(strict_bool(VARIANT::from(false)), Some(false));
        assert_eq!(strict_bool(VARIANT::from(true)), Some(true));
    }
}
