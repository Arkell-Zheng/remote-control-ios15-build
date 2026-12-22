//! macOS lobby window host: `winit` + `egui-winit` + `egui-wgpu` (Metal), with
//! the same API as the Windows host (`lobby/host.rs`, D3D11). The window keeps
//! its traffic lights over a transparent title bar; the lobby draws the rest.

use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use egui::{Color32, ViewportId, epaint};
use egui_wgpu::wgpu;
use objc2::{
    MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSAutoresizingMaskOptions, NSColor, NSEventModifierFlags, NSMenu,
    NSMenuItem, NSToolbar, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWindow, NSWindowOcclusionState, NSWindowOrderingMode,
    NSWindowToolbarStyle, NSWorkspace,
};
use objc2_foundation::{NSDistributedNotificationCenter, NSNotification, NSNotificationCenter, NSString};
use objc2_quartz_core::CALayer;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key, KeyCode, ModifiersState, PhysicalKey},
    platform::macos::WindowAttributesExtMacOS,
    window::{Theme, Window, WindowId},
};

use super::tray;
use crate::{i18n::tr, theme};

/// The lobby's background wash (drawn on Windows by a shader under egui;
/// here as a soft gradient mesh).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BgAmbient {
    pub c1: [f32; 3],
    pub c2: [f32; 3],
    pub c3: [f32; 3],
    pub base: [f32; 3],
    pub base_alpha: f32,
    pub glow_boost: f32,
    pub angle_rad: f32,
    pub vivid: f32,
    /// `0` = Glow, `1` = Aurora, `2` = Beam.
    pub style: u32,
    pub solid: bool,
    pub motion_speed: f32,
    pub animate: bool,
}

pub trait LobbyApp {
    fn clear_color(&self) -> [f32; 4];
    fn bg_ambient(&self) -> BgAmbient;
    fn ui(&mut self, ui: &mut egui::Ui);
    fn on_close(&mut self, ctx: &egui::Context);
    fn on_exit(&mut self);
    fn on_focus_lost(&mut self);
}

thread_local! {
    static RECORDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static RECORDED: std::cell::Cell<Option<(u8, u8)>> = const { std::cell::Cell::new(None) };
    static CONSUMED: std::cell::Cell<Option<PhysicalKey>> = const { std::cell::Cell::new(None) };
}

pub(super) fn record_hotkey(active: bool) {
    RECORDING.set(active);
    RECORDED.set(None);
    set_edit_shortcuts_enabled(!active);
}

pub(super) fn recorded_hotkey() -> Option<(u8, u8)> {
    RECORDED.take()
}

// Consult only the current focused key-down when winit loses the ISO distinction.
fn current_key_down() -> Option<u16> {
    use objc2_app_kit::{NSApplication, NSEventType};
    let mtm = objc2::MainThreadMarker::new()?;
    let event = NSApplication::sharedApplication(mtm).currentEvent()?;
    if event.r#type() != NSEventType::KeyDown || event.isARepeat() || !event.window(mtm)?.isKeyWindow() {
        return None;
    }
    Some(event.keyCode())
}

// Handle only events in the focused settings window, ahead of egui, paste and ⌘W.
fn record_event(key: &winit::event::KeyEvent, mods: ModifiersState, synthetic: bool) -> bool {
    if CONSUMED.get() == Some(key.physical_key) {
        if key.state.is_pressed() && key.repeat {
            return true;
        }
        CONSUMED.set(None);
        if !key.state.is_pressed() {
            return true;
        }
    }
    if !RECORDING.get() {
        return false;
    }
    if !synthetic && key.state.is_pressed() && !key.repeat && RECORDED.get().is_none()
        && !matches!(key.physical_key, PhysicalKey::Code(KeyCode::ControlLeft | KeyCode::ControlRight
            | KeyCode::AltLeft | KeyCode::AltRight | KeyCode::SuperLeft | KeyCode::SuperRight
            | KeyCode::ShiftLeft | KeyCode::ShiftRight | KeyCode::Fn | KeyCode::CapsLock))
    {
        // Zero goes through the shared unsupported-key error, never a silent alias.
        let vk = crate::hotkeys::mac::recorded_vk(key.physical_key, current_key_down).unwrap_or(0);
        let local = crate::keys::Mods {
            ctrl: mods.control_key(), alt: mods.alt_key(), shift: mods.shift_key(), win: mods.super_key(),
        };
        RECORDED.set(Some((vk, local.bits())));
        CONSUMED.set(Some(key.physical_key));
    }
    true
}

pub struct Config {
    pub title: &'static str,
    pub inner_size: [f64; 2],
    pub min_inner_size: [f64; 2],
    pub hidden: bool,
}

/// The title bar's height (matching `NSWindowToolbarStyle::UnifiedCompact`),
/// and each caption button's width, in points.
pub const CAPTION_H: f32 = 38.0;
pub const CAPTION_BTN_W: f32 = 46.0;

static OPEN_SETTINGS: AtomicBool = AtomicBool::new(false);

pub fn take_open_settings() -> bool {
    OPEN_SETTINGS.swap(false, Ordering::AcqRel)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CaptionBtn {
    Min,
    Max,
    Close,
}

/// The window's own traffic lights are the caption buttons on a Mac.
pub fn caption_hot() -> Option<CaptionBtn> {
    None
}

static MAXIMIZED: AtomicBool = AtomicBool::new(false);

pub fn maximized() -> bool {
    MAXIMIZED.load(Ordering::Relaxed)
}

#[derive(Clone, Copy)]
enum EditAction {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

enum UserEvent {
    RequestRepaint { when: Instant },
    Tray(tray::Cmd),
    LobbyRestored,
    ScreenStateChanged,
    AppearanceChanged,
    Edit(EditAction),
    Refresh,
}

static PROXY: OnceLock<std::sync::Mutex<EventLoopProxy<UserEvent>>> = OnceLock::new();

fn send(e: UserEvent) {
    if let Some(p) = PROXY.get() {
        let _ = p.lock().unwrap().send_event(e);
    }
}

/// The theme changed: repaint, and give the window the new appearance.
pub fn refresh_frame() {
    send(UserEvent::Refresh);
}

fn winit_theme() -> Option<Theme> {
    match theme::pref() {
        theme::ThemePref::Auto => None,
        theme::ThemePref::Light => Some(Theme::Light),
        theme::ThemePref::Dark => Some(Theme::Dark),
    }
}

struct Gpu {
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: egui_wgpu::Renderer,
}

impl Gpu {
    fn new(window: Arc<Window>) -> Result<Gpu> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::METAL;
        let instance = wgpu::Instance::new(desc);
        let surface = instance.create_surface(window.clone()).context("create_surface")?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
        }))
        .context("no Metal adapter")?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).context("request_device")?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or_else(|| anyhow!("the window's surface is not supported"))?;
        // egui blends in gamma space: draw to a plain (non-sRGB) target.
        let caps = surface.get_capabilities(&adapter);
        if let Some(f) = caps.formats.iter().copied().find(|f| !f.is_srgb()) {
            config.format = f;
        }
        // egui_wgpu outputs premultiplied alpha onto a transparent clear color,
        // matching CAMetalLayer's native premultiplied compositing.
        config.alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
            wgpu::CompositeAlphaMode::PreMultiplied
        } else if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PostMultiplied) {
            wgpu::CompositeAlphaMode::PostMultiplied
        } else {
            wgpu::CompositeAlphaMode::Opaque
        };
        theme::set_lobby_swap_alpha(config.alpha_mode != wgpu::CompositeAlphaMode::Opaque);
        crate::log!(
            "lobby gpu: format={:?} alpha_modes={:?} chosen={:?}",
            config.format,
            caps.alpha_modes,
            config.alpha_mode,
        );
        config.present_mode = wgpu::PresentMode::AutoVsync;
        config.desired_maximum_frame_latency = 1;
        surface.configure(&device, &config);
        let renderer = egui_wgpu::Renderer::new(&device, config.format, egui_wgpu::RendererOptions::default());
        Ok(Gpu { instance, surface, device, queue, config, renderer })
    }

    fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 || (w == self.config.width && h == self.config.height) {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
    }

    /// Returns true only if a transient surface failure needs another frame.
    fn paint(&mut self, window: &Arc<Window>, clear: [f32; 4], ppp: f32, textures: &egui::TexturesDelta, prims: &[epaint::ClippedPrimitive]) -> bool {
        // Textures first, also when no frame can be drawn now (hidden,
        // occluded): egui sends each full upload only once.
        for (id, delta) in &textures.set {
            self.renderer.update_texture(&self.device, &self.queue, *id, delta);
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => Ok(t),
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                Err(true)
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                // Reconfiguring a lost surface is not sufficient; keep the device and its textures.
                if let Ok(surface) = self.instance.create_surface(window.clone()) {
                    surface.configure(&self.device, &self.config);
                    self.surface = surface;
                }
                Err(true)
            }
            wgpu::CurrentSurfaceTexture::Timeout => Err(true),
            _ => Err(false), // Occlusion waits for a window event; validation is not transient.
        };
        let frame = match frame {
            Ok(t) => t,
            Err(retry) => {
                for id in &textures.free {
                    self.renderer.free_texture(id);
                }
                return retry;
            }
        };
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [self.config.width, self.config.height], pixels_per_point: ppp };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("lobby") });
        let extra = self.renderer.update_buffers(&self.device, &self.queue, &mut enc, prims, &screen);
        {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lobby"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear[0] as f64,
                            g: clear[1] as f64,
                            b: clear[2] as f64,
                            a: clear[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            self.renderer.render(&mut pass, prims, &screen);
        }
        self.queue.submit(extra.into_iter().chain([enc.finish()]));
        frame.present();
        for id in &textures.free {
            self.renderer.free_texture(id);
        }
        false
    }
}

fn mix_translucent(a: [f32; 3], b: [f32; 3], t: f32, alpha: u8) -> Color32 {
    let c = |i: usize| ((a[i] + (b[i] - a[i]) * t).clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(c(0), c(1), c(2), alpha)
}

/// The translucent wash over the macOS `NSVisualEffectView` backdrop:
/// tinted towards the theme's glow colours at the corners while keeping
/// low alpha so the live frosted glass shows through.
fn paint_ambient(ctx: &egui::Context, bg: &BgAmbient) {
    if bg.solid || bg.vivid <= 0.001 { return; }
    let rect = ctx.content_rect();
    let alpha = ((0.08 + 0.10 * bg.vivid).clamp(0.08, 0.18) * 255.0).round() as u8;
    let k = (0.16 * bg.glow_boost.max(0.5) * bg.vivid.max(0.5)).clamp(0.0, 0.35);
    let mut mesh = epaint::Mesh::default();
    let corners = [
        (rect.left_top(), mix_translucent(bg.base, bg.c1, k, alpha)),
        (rect.right_top(), mix_translucent(bg.base, bg.c2, k * 0.6, alpha)),
        (rect.right_bottom(), mix_translucent(bg.base, bg.c3, k, alpha)),
        (rect.left_bottom(), mix_translucent(bg.base, bg.base, 0.0, alpha)),
    ];
    for (p, c) in corners {
        mesh.colored_vertex(p, c);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ctx.layer_painter(egui::LayerId::background()).add(egui::Shape::mesh(mesh));
}

fn native_window(window: &Window) -> Result<Retained<NSWindow>> {
    let RawWindowHandle::AppKit(handle) = window.window_handle()?.as_raw() else {
        return Err(anyhow!("expected an AppKit lobby window"));
    };
    // winit owns this content view; only borrow it on its window's main thread.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    view.window().context("lobby content view has no window")
}

fn repaint_deadline(now: Instant, delay: Duration) -> Option<Instant> {
    now.checked_add(delay)
}

fn repaint_wait(drawable: bool, next: &mut Option<Instant>, now: Instant) -> (ControlFlow, bool) {
    match *next {
        Some(at) if drawable && at > now => (ControlFlow::WaitUntil(at), false),
        _ => (ControlFlow::Wait, next.take().is_some() && drawable),
    }
}

fn surface_retry_delay(failures: &mut u8, retry: bool) -> Option<Duration> {
    if !retry {
        *failures = 0;
        return None;
    }
    // A transient failure must recover even when egui has no pending deadline.
    let delay = Duration::from_millis(50 << *failures);
    *failures = (*failures + 1).min(5);
    Some(delay)
}

struct ActiveHost<A: LobbyApp> {
    _observers: Vec<Observer>,
    backdrop: Option<Retained<NSVisualEffectView>>,
    native: Retained<NSWindow>,
    window: Arc<Window>,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    viewport_info: egui::ViewportInfo,
    gpu: Gpu,
    surface_failures: u8,
    app: A,
    next_repaint: Option<Instant>,
    modifiers: ModifiersState,
    restore_lobby: bool,
}

impl<A: LobbyApp> ActiveHost<A> {
    fn schedule_repaint(&mut self, when: Instant) {
        self.next_repaint = Some(match self.next_repaint {
            Some(prev) => prev.min(when),
            None => when,
        });
    }

    fn shown(&self) -> bool {
        self.window.is_visible().unwrap_or(true) && !self.window.is_minimized().unwrap_or(false)
    }

    fn drawable(&self) -> bool {
        self.shown() && self.native.occlusionState().contains(NSWindowOcclusionState::Visible)
            && !crate::desktop::screen_locked()
    }

    fn sync_backdrop(&self) {
        let glass = theme::glass();
        if let Some(vev) = &self.backdrop {
            vev.setState(if glass {
                NSVisualEffectState::Active
            } else {
                NSVisualEffectState::Inactive
            });
            vev.setHidden(!glass);
        }
    }

    fn paste_text(&mut self) {
        let contents = crate::clipboard::get_text();
        if let Some(contents) = contents.filter(|text| !text.is_empty()) {
            self.egui_state.egui_input_mut().events.push(egui::Event::Paste(contents.replace("\r\n", "\n")));
        }
    }

    fn handle_edit(&mut self, action: EditAction) {
        let input = self.egui_state.egui_input_mut();
        match action {
            EditAction::Undo => input.events.push(egui::Event::Key {
                key: egui::Key::Z,
                physical_key: Some(egui::Key::Z),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }),
            EditAction::Redo => input.events.push(egui::Event::Key {
                key: egui::Key::Z,
                physical_key: Some(egui::Key::Z),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers { shift: true, ..egui::Modifiers::COMMAND },
            }),
            EditAction::Cut => input.events.push(egui::Event::Cut),
            EditAction::Copy => input.events.push(egui::Event::Copy),
            EditAction::Paste => self.paste_text(),
            EditAction::SelectAll => input.events.push(egui::Event::Key {
                key: egui::Key::A,
                physical_key: Some(egui::Key::A),
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }),
        }
        self.schedule_repaint(Instant::now());
    }

    fn paint(&mut self, event_loop: &ActiveEventLoop) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.gpu.resize(size.width, size.height);
        MAXIMIZED.store(self.window.is_maximized(), Ordering::Relaxed);

        egui_winit::update_viewport_info(&mut self.viewport_info, &self.egui_ctx, &self.window, false);
        let mut raw_input = self.egui_state.take_egui_input(&self.window);
        raw_input.viewports.insert(ViewportId::ROOT, self.viewport_info.clone());

        let bg = self.app.bg_ambient();
        let app = &mut self.app;
        let mut full_output = self.egui_ctx.run_ui(raw_input, |ui| {
            paint_ambient(ui.ctx(), &bg);
            app.ui(ui);
        });

        full_output.platform_output.commands.retain_mut(|command| match command {
            egui::OutputCommand::CopyText(text) => {
                if let Err(err) = crate::clipboard::set_text(std::mem::take(text)) {
                    crate::log!("lobby clipboard copy: {err:#}");
                }
                false
            }
            egui::OutputCommand::OpenUrl(open) => {
                if (open.url.starts_with("http://") || open.url.starts_with("https://"))
                    && let Err(err) = crate::doctor::open_shell_target(&open.url)
                {
                    crate::log!("lobby open link: {err:#}");
                }
                false
            }
            egui::OutputCommand::CopyImage(_) => true,
        });

        self.egui_state.handle_platform_output_with_event_loop(&self.window, event_loop, full_output.platform_output);

        let mut actions = Vec::new();
        let mut repaint_delay = Duration::MAX;
        if let Some(root) = full_output.viewport_output.get(&ViewportId::ROOT) {
            repaint_delay = root.repaint_delay;
            egui_winit::process_viewport_commands(&self.egui_ctx, &mut self.viewport_info, root.commands.iter().cloned(), &self.window, &mut actions);
        }
        for action in actions {
            match action {
                egui_winit::ActionRequested::Cut => self.egui_state.egui_input_mut().events.push(egui::Event::Cut),
                egui_winit::ActionRequested::Copy => self.egui_state.egui_input_mut().events.push(egui::Event::Copy),
                egui_winit::ActionRequested::Paste => self.paste_text(),
                egui_winit::ActionRequested::Screenshot(_) => {}
            }
        }

        let ppp = full_output.pixels_per_point;
        let prims = self.egui_ctx.tessellate(full_output.shapes, ppp);
        let clear = if bg.solid {
            [bg.base[0], bg.base[1], bg.base[2], 1.0]
        } else {
            self.app.clear_color()
        };
        let retry = self.gpu.paint(&self.window, clear, ppp, &full_output.textures_delta, &prims);
        if let Some(delay) = surface_retry_delay(&mut self.surface_failures, retry) {
            repaint_delay = repaint_delay.min(delay);
        }

        if let Some(when) = repaint_deadline(Instant::now(), repaint_delay) {
            self.schedule_repaint(when);
        }
    }

    fn set_group_minimized(&mut self, minimize: bool) {
        tray::set_group_minimized(minimize);
        if minimize {
            // A manual Dock restore in one viewer doesn't restore its peers.
            if self.shown() {
                self.restore_lobby = true;
                self.app.on_focus_lost();
                self.window.set_minimized(true);
            }
        } else if std::mem::take(&mut self.restore_lobby) {
            self.window.set_minimized(false);
            self.window.request_redraw();
        }
    }

    fn show(&mut self) {
        if tray::group_minimized() || self.restore_lobby {
            self.set_group_minimized(false);
        }
        self.window.set_visible(true);
        self.window.set_minimized(false);
        self.window.focus_window();
        activate_app();
        self.window.request_redraw();
    }
}

/// Brings this app to the front (a menu bar item click does not).
fn activate_app() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).activate();
    }
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RcLobbyMenuTarget"]
    #[ivars = ()]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(openSettings:))]
        fn open_settings(&self, _sender: Option<&AnyObject>) {
            OPEN_SETTINGS.store(true, Ordering::Relaxed);
            tray::show();
            send(UserEvent::Refresh);
        }

        #[unsafe(method(editUndo:))]
        fn edit_undo(&self, _sender: Option<&AnyObject>) {
            send(UserEvent::Edit(EditAction::Undo));
        }

        #[unsafe(method(editRedo:))]
        fn edit_redo(&self, _sender: Option<&AnyObject>) {
            send(UserEvent::Edit(EditAction::Redo));
        }

        #[unsafe(method(editCut:))]
        fn edit_cut(&self, _sender: Option<&AnyObject>) {
            send(UserEvent::Edit(EditAction::Cut));
        }

        #[unsafe(method(editCopy:))]
        fn edit_copy(&self, _sender: Option<&AnyObject>) {
            send(UserEvent::Edit(EditAction::Copy));
        }

        #[unsafe(method(editPaste:))]
        fn edit_paste(&self, _sender: Option<&AnyObject>) {
            send(UserEvent::Edit(EditAction::Paste));
        }

        #[unsafe(method(editSelectAll:))]
        fn edit_select_all(&self, _sender: Option<&AnyObject>) {
            send(UserEvent::Edit(EditAction::SelectAll));
        }

        #[unsafe(method(handleReopen:withReplyEvent:))]
        fn handle_reopen(&self, _event: Option<&AnyObject>, _reply: Option<&AnyObject>) {
            if let Some(mtm) = MainThreadMarker::new() {
                let has_visible = NSApplication::sharedApplication(mtm)
                    .windows()
                    .iter()
                    .any(|w| w.isVisible() && w.canBecomeMainWindow());
                if !has_visible {
                    tray::show();
                }
            }
        }
    }
);

impl MenuTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc().set_ivars(());
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    static EDIT_MENU_ITEMS: std::cell::RefCell<Vec<(Retained<NSMenuItem>, &'static str)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn set_edit_shortcuts_enabled(enabled: bool) {
    EDIT_MENU_ITEMS.with(|items| {
        for (item, key) in items.borrow().iter() {
            item.setKeyEquivalent(&NSString::from_str(if enabled { key } else { "" }));
        }
    });
}

fn add_menu_item(
    menu: &NSMenu,
    mtm: MainThreadMarker,
    title: &str,
    action: Sel,
    key: &str,
    mods: Option<NSEventModifierFlags>,
    target: Option<&AnyObject>,
) -> Retained<NSMenuItem> {
    let item = unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            NSMenuItem::alloc(mtm),
            &NSString::from_str(title),
            Some(action),
            &NSString::from_str(key),
        )
    };
    if let Some(m) = mods {
        item.setKeyEquivalentModifierMask(m);
    }
    if let Some(t) = target {
        unsafe { item.setTarget(Some(t)) };
    }
    menu.addItem(&item);
    item
}

fn install_menu_bar(mtm: MainThreadMarker, target: &MenuTarget) {
    let target_obj: &AnyObject = target;
    let app = NSApplication::sharedApplication(mtm);
    let menubar = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(""));

    // App menu
    let app_item = NSMenuItem::new(mtm);
    let app_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str("Remote Control"));
    add_menu_item(&app_menu, mtm, tr("关于 Remote Control", "About Remote Control"), sel!(orderFrontStandardAboutPanel:), "", None, None);
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_menu_item(&app_menu, mtm, tr("设置…", "Settings…"), sel!(openSettings:), ",", None, Some(target_obj));
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    let services_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("服务", "Services")));
    let svc_item = NSMenuItem::new(mtm);
    svc_item.setTitle(&NSString::from_str(tr("服务", "Services")));
    svc_item.setSubmenu(Some(&services_menu));
    app_menu.addItem(&svc_item);
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_menu_item(&app_menu, mtm, tr("隐藏 Remote Control", "Hide Remote Control"), sel!(hide:), "h", None, None);
    add_menu_item(
        &app_menu,
        mtm,
        tr("隐藏其他", "Hide Others"),
        sel!(hideOtherApplications:),
        "h",
        Some(NSEventModifierFlags::Command | NSEventModifierFlags::Option),
        None,
    );
    add_menu_item(&app_menu, mtm, tr("全部显示", "Show All"), sel!(unhideAllApplications:), "", None, None);
    app_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_menu_item(&app_menu, mtm, tr("退出 Remote Control", "Quit Remote Control"), sel!(terminate:), "q", None, None);
    app_item.setSubmenu(Some(&app_menu));
    menubar.addItem(&app_item);

    // Edit menu (key equivalents are suppressed while recording hotkeys)
    let edit_item = NSMenuItem::new(mtm);
    let edit_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("编辑", "Edit")));
    let recording = RECORDING.get();
    let k = |s: &'static str| if recording { "" } else { s };
    let mut tracked = Vec::with_capacity(6);
    tracked.push((add_menu_item(&edit_menu, mtm, tr("撤销", "Undo"), sel!(editUndo:), k("z"), None, Some(target_obj)), "z"));
    tracked.push((
        add_menu_item(
            &edit_menu,
            mtm,
            tr("重做", "Redo"),
            sel!(editRedo:),
            k("z"),
            Some(NSEventModifierFlags::Command | NSEventModifierFlags::Shift),
            Some(target_obj),
        ),
        "z",
    ));
    edit_menu.addItem(&NSMenuItem::separatorItem(mtm));
    tracked.push((add_menu_item(&edit_menu, mtm, tr("剪切", "Cut"), sel!(editCut:), k("x"), None, Some(target_obj)), "x"));
    tracked.push((add_menu_item(&edit_menu, mtm, tr("拷贝", "Copy"), sel!(editCopy:), k("c"), None, Some(target_obj)), "c"));
    tracked.push((add_menu_item(&edit_menu, mtm, tr("粘贴", "Paste"), sel!(editPaste:), k("v"), None, Some(target_obj)), "v"));
    tracked.push((add_menu_item(&edit_menu, mtm, tr("全选", "Select All"), sel!(editSelectAll:), k("a"), None, Some(target_obj)), "a"));
    EDIT_MENU_ITEMS.with(|items| *items.borrow_mut() = tracked);
    edit_item.setSubmenu(Some(&edit_menu));
    menubar.addItem(&edit_item);

    // Window menu
    let win_item = NSMenuItem::new(mtm);
    let win_menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(tr("窗口", "Window")));
    add_menu_item(&win_menu, mtm, tr("最小化", "Minimize"), sel!(performMiniaturize:), "m", None, None);
    add_menu_item(&win_menu, mtm, tr("缩放", "Zoom"), sel!(performZoom:), "", None, None);
    add_menu_item(&win_menu, mtm, tr("关闭", "Close"), sel!(performClose:), "w", None, None);
    win_menu.addItem(&NSMenuItem::separatorItem(mtm));
    add_menu_item(&win_menu, mtm, tr("前置全部窗口", "Bring All to Front"), sel!(arrangeInFront:), "", None, None);
    win_item.setSubmenu(Some(&win_menu));
    menubar.addItem(&win_item);

    app.setMainMenu(Some(&menubar));
    app.setServicesMenu(Some(&services_menu));
    app.setWindowsMenu(Some(&win_menu));
}

/// Registers an Apple Event handler for Dock reopen (`kAEReopenApplication`)
/// without replacing winit's `NSApplicationDelegate`.
fn install_reopen_handler(target: &MenuTarget) {
    unsafe {
        let mgr: *mut AnyObject = msg_send![objc2::class!(NSAppleEventManager), sharedAppleEventManager];
        if !mgr.is_null() {
            let target_ptr: *const AnyObject = (target as *const MenuTarget).cast();
            let _: () = msg_send![
                mgr,
                setEventHandler: target_ptr,
                andSelector: sel!(handleReopen:withReplyEvent:),
                forEventClass: u32::from_be_bytes(*b"aevt"),
                andEventID: u32::from_be_bytes(*b"rapp"),
            ];
        }
    }
}

fn make_layers_transparent(layer: &CALayer) {
    layer.setOpaque(false);
    if let Some(sublayers) = unsafe { layer.sublayers() } {
        for sub in sublayers {
            make_layers_transparent(&sub);
        }
    }
}

/// Configures the lobby window for native macOS Tahoe vibrancy, unified compact
/// toolbar geometry, and a behind-window `NSVisualEffectView`.
fn configure_native_window(native: &NSWindow, mtm: MainThreadMarker) -> Option<Retained<NSVisualEffectView>> {
    native.setOpaque(false);
    native.setBackgroundColor(Some(&NSColor::clearColor()));

    let toolbar = NSToolbar::initWithIdentifier(NSToolbar::alloc(mtm), &NSString::from_str("RcLobbyToolbar"));
    native.setToolbar(Some(&toolbar));
    native.setToolbarStyle(NSWindowToolbarStyle::UnifiedCompact);

    let content = native.contentView()?;
    content.setWantsLayer(true);
    if let Some(layer) = content.layer() {
        make_layers_transparent(&layer);
    }
    let parent = unsafe { content.superview() }?;
    let vev = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), content.frame());
    vev.setMaterial(NSVisualEffectMaterial::Sidebar);
    vev.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    vev.setState(NSVisualEffectState::Active);
    vev.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    parent.addSubview_positioned_relativeTo(&vev, NSWindowOrderingMode::Below, Some(&content));
    Some(vev)
}

struct Observer {
    center: Retained<NSNotificationCenter>,
    token: Retained<AnyObject>,
}

impl Drop for Observer {
    fn drop(&mut self) {
        unsafe { self.center.removeObserver(&self.token) };
    }
}

/// Observes Dock deminiaturize (clears boss-key group state), screen lock/unlock,
/// and macOS Reduce Transparency changes on `NSWorkspace.notificationCenter`.
fn watch_activation(native: &NSWindow, proxy: EventLoopProxy<UserEvent>) -> Vec<Observer> {
    let restore_proxy = proxy.clone();
    let restore_block = block2::RcBlock::new(move |_n: std::ptr::NonNull<NSNotification>| {
        let _ = restore_proxy.send_event(UserEvent::LobbyRestored);
    });
    let center = NSNotificationCenter::defaultCenter();
    let restore_token = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(&NSString::from_str("NSWindowDidDeminiaturizeNotification")),
            Some(native),
            None,
            &restore_block,
        )
    };
    let mut observers = vec![Observer { center, token: restore_token.into() }];

    // Reduce Transparency changes arrive on NSWorkspace's notification center.
    let ws_center = NSWorkspace::sharedWorkspace().notificationCenter();
    let appearance_proxy = proxy.clone();
    let appearance_block = block2::RcBlock::new(move |_n: std::ptr::NonNull<NSNotification>| {
        let _ = appearance_proxy.send_event(UserEvent::AppearanceChanged);
    });
    let appearance_token = unsafe {
        ws_center.addObserverForName_object_queue_usingBlock(
            Some(&NSString::from_str("NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification")),
            None,
            None,
            &appearance_block,
        )
    };
    observers.push(Observer { center: ws_center, token: appearance_token.into() });

    // Window occlusion notifications arrive via winit's WindowEvent::Occluded.
    // An unlock need not change occlusion or application focus.
    let distributed = NSDistributedNotificationCenter::defaultCenter().into_super();
    let screen_block = block2::RcBlock::new(move |_n: std::ptr::NonNull<NSNotification>| {
        let _ = proxy.send_event(UserEvent::ScreenStateChanged);
    });
    for name in ["com.apple.screenIsLocked", "com.apple.screenIsUnlocked"] {
        let token = unsafe {
            distributed.addObserverForName_object_queue_usingBlock(
                Some(&NSString::from_str(name)), None, None, &screen_block,
            )
        };
        observers.push(Observer { center: distributed.clone(), token: token.into() });
    }
    observers
}

struct Runner<A: LobbyApp, F: FnOnce(&egui::Context, usize) -> A> {
    cfg: Config,
    proxy: EventLoopProxy<UserEvent>,
    init: Option<F>,
    host: Option<ActiveHost<A>>,
    menu_target: Option<Retained<MenuTarget>>,
    menu_lang: Option<crate::i18n::Lang>,
    init_err: Option<anyhow::Error>,
}

impl<A: LobbyApp, F: FnOnce(&egui::Context, usize) -> A> Runner<A, F> {
    fn ensure_shell(&mut self) {
        if self.menu_target.is_some() {
            return;
        }
        let mtm = MainThreadMarker::new().expect("macOS lobby runs on the main thread");
        tray::install(mtm);
        let menu_target = MenuTarget::new(mtm);
        install_menu_bar(mtm, &menu_target);
        install_reopen_handler(&menu_target);
        self.menu_lang = Some(crate::i18n::lang());
        self.menu_target = Some(menu_target);
    }

    fn sync_menu_lang(&mut self) {
        let lang = crate::i18n::lang();
        if self.menu_lang != Some(lang)
            && let Some(target) = self.menu_target.as_ref()
        {
            let mtm = MainThreadMarker::new().expect("macOS lobby runs on the main thread");
            install_menu_bar(mtm, target);
            self.menu_lang = Some(lang);
        }
    }

    fn create_host(&mut self, event_loop: &ActiveEventLoop) -> Result<ActiveHost<A>> {
        let attrs = Window::default_attributes()
            .with_title(self.cfg.title)
            .with_inner_size(LogicalSize::new(self.cfg.inner_size[0], self.cfg.inner_size[1]))
            .with_min_inner_size(LogicalSize::new(self.cfg.min_inner_size[0], self.cfg.min_inner_size[1]))
            .with_theme(winit_theme())
            .with_visible(false)
            .with_transparent(true)
            .with_titlebar_transparent(true)
            .with_title_hidden(true)
            .with_fullsize_content_view(true);
        let window = Arc::new(event_loop.create_window(attrs).context("create lobby window")?);
        let gpu = Gpu::new(window.clone())?;

        let egui_ctx = egui::Context::default();
        let proxy = self.proxy.clone();
        egui_ctx.set_request_repaint_callback(move |info| {
            if let Some(when) = repaint_deadline(Instant::now(), info.delay) {
                let _ = proxy.send_event(UserEvent::RequestRepaint { when });
            }
        });
        let max_side = gpu.device.limits().max_texture_dimension_2d as usize;
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            Some(if theme::light() { Theme::Light } else { Theme::Dark }),
            Some(max_side),
        );
        let mut viewport_info = egui::ViewportInfo::default();
        egui_winit::update_viewport_info(&mut viewport_info, &egui_ctx, &window, true);

        let init = self.init.take().expect("init called once");
        let app = init(&egui_ctx, 0);

        let native = native_window(&window)?;
        let mtm = MainThreadMarker::new().expect("macOS lobby runs on the main thread");
        let backdrop = configure_native_window(&native, mtm);
        theme::set_backdrop(backdrop.is_some());
        crate::log!(
            "lobby backdrop: vev={} transparency={} glass={}",
            backdrop.is_some(),
            theme::transparency_enabled(),
            theme::glass(),
        );
        let host = ActiveHost {
            _observers: watch_activation(&native, self.proxy.clone()),
            backdrop,
            native,
            window,
            egui_ctx,
            egui_state,
            viewport_info,
            gpu,
            surface_failures: 0,
            app,
            next_repaint: None,
            modifiers: ModifiersState::empty(),
            restore_lobby: false,
        };
        host.sync_backdrop();
        Ok(host)
    }
}

impl<A: LobbyApp, F: FnOnce(&egui::Context, usize) -> A> ApplicationHandler<UserEvent> for Runner<A, F> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.ensure_shell();
        if self.host.is_some() || self.init_err.is_some() {
            return;
        }
        if !self.cfg.hidden || tray::want_visible() {
            match self.create_host(event_loop) {
                Ok(mut host) => {
                    host.show();
                    self.host = Some(host);
                }
                Err(e) => {
                    self.init_err = Some(e);
                    event_loop.exit();
                }
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        let Some(host) = self.host.as_mut() else {
            match event {
                UserEvent::Tray(tray::Cmd::Show) => {
                    if self.init_err.is_some() {
                        return;
                    }
                    match self.create_host(event_loop) {
                        Ok(mut host) => {
                            host.show();
                            self.host = Some(host);
                        }
                        Err(e) => {
                            self.init_err = Some(e);
                            event_loop.exit();
                        }
                    }
                }
                UserEvent::Tray(tray::Cmd::Restore) => tray::set_group_minimized(false),
                UserEvent::Tray(tray::Cmd::ToggleGroup) => {
                    tray::set_group_minimized(!tray::group_minimized());
                }
                UserEvent::Tray(tray::Cmd::ViewerRestored) => tray::viewer_restored(),
                UserEvent::Refresh => self.sync_menu_lang(),
                UserEvent::Tray(tray::Cmd::Hide)
                | UserEvent::LobbyRestored
                | UserEvent::RequestRepaint { .. }
                | UserEvent::ScreenStateChanged
                | UserEvent::AppearanceChanged
                | UserEvent::Edit(_) => {}
            }
            return;
        };
        match event {
            UserEvent::RequestRepaint { when } => host.schedule_repaint(when),
            UserEvent::Tray(tray::Cmd::Show) => host.show(),
            UserEvent::Tray(tray::Cmd::Hide) => {
                host.restore_lobby = false;
                host.window.set_visible(false);
            }
            UserEvent::Tray(tray::Cmd::ToggleGroup) => host.set_group_minimized(!tray::group_minimized()),
            // Only the Dock-selected window should reappear. Reset the toggle
            // without broadcasting a restore to other minimized viewers.
            UserEvent::Tray(tray::Cmd::ViewerRestored) => tray::viewer_restored(),
            UserEvent::LobbyRestored => {
                host.restore_lobby = false;
                tray::viewer_restored();
                host.window.request_redraw();
            }
            UserEvent::ScreenStateChanged => host.schedule_repaint(Instant::now()),
            UserEvent::AppearanceChanged => {
                theme::refresh_light();
                theme::refresh_transparency();
                host.sync_backdrop();
                host.window.set_theme(winit_theme());
                host.schedule_repaint(Instant::now());
            }
            UserEvent::Edit(action) => host.handle_edit(action),
            UserEvent::Tray(tray::Cmd::Restore) => host.set_group_minimized(false),
            UserEvent::Refresh => {
                host.sync_backdrop();
                host.window.set_theme(winit_theme());
                host.schedule_repaint(Instant::now());
                self.sync_menu_lang();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(host) = self.host.as_mut() else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => host.app.on_close(&host.egui_ctx),
            WindowEvent::RedrawRequested => {
                host.next_repaint = None;
                if host.drawable() {
                    host.paint(event_loop);
                }
            }
            // winit forwards windowDidChangeOcclusionState: from this window's delegate.
            WindowEvent::Occluded(occluded) => {
                let _ = host.egui_state.on_window_event(&host.window, &event);
                host.next_repaint = (!occluded).then(Instant::now);
            }
            WindowEvent::ModifiersChanged(m) => {
                host.modifiers = m.state();
                let _ = host.egui_state.on_window_event(&host.window, &event);
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    host.app.on_focus_lost();
                    host.modifiers = ModifiersState::empty();
                    CONSUMED.set(None);
                }
                let _ = host.egui_state.on_window_event(&host.window, &event);
                host.schedule_repaint(Instant::now());
            }
            WindowEvent::KeyboardInput { event: ref k, is_synthetic, .. }
                if record_event(k, host.modifiers, is_synthetic) =>
            {
                host.schedule_repaint(Instant::now());
            }
            WindowEvent::ThemeChanged(_) => {
                theme::refresh_light();
                theme::refresh_transparency();
                host.sync_backdrop();
                host.schedule_repaint(Instant::now());
            }
            // ⌘W closes the window (to the menu bar), as everywhere on a Mac.
            WindowEvent::KeyboardInput { event: ref k, .. }
                if k.state == ElementState::Pressed
                    && host.modifiers.super_key()
                    && !host.modifiers.shift_key()
                    && !host.modifiers.control_key()
                    && !host.modifiers.alt_key()
                    && matches!(&k.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("w")) =>
            {
                host.app.on_close(&host.egui_ctx);
            }
            other => {
                let resp = host.egui_state.on_window_event(&host.window, &other);
                if resp.repaint || matches!(other, WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) {
                    host.schedule_repaint(Instant::now());
                }
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(host) = self.host.as_mut() else {
            tray::set_drawable(false);
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        let drawable = host.drawable();
        tray::set_drawable(drawable);
        let (flow, redraw) = repaint_wait(drawable, &mut host.next_repaint, Instant::now());
        if redraw {
            host.window.request_redraw();
        }
        event_loop.set_control_flow(flow);
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(host) = self.host.as_mut() {
            host.app.on_exit();
            host.set_group_minimized(false);
        }
        let _ = tray::set_boss_key(None);
        // ⌘Q (the app menu's Quit): end the sessions with a reason first.
        tray::quit();
    }
}

#[cfg(test)]
mod lobby_repaint_tests {
    use super::*;

    #[test]
    fn overflow_does_not_schedule_a_frame() {
        let now = Instant::now();
        assert_eq!(repaint_deadline(now, Duration::MAX), None);
        assert_eq!(repaint_deadline(now, Duration::ZERO), Some(now));
    }

    #[test]
    fn transient_surface_failure_provides_its_own_deadline() {
        let mut failures = 0;
        for ms in [50, 100, 200, 400, 800, 1600, 1600] {
            assert_eq!(surface_retry_delay(&mut failures, true), Some(Duration::from_millis(ms)));
        }
        assert_eq!(surface_retry_delay(&mut failures, false), None);
        assert_eq!(surface_retry_delay(&mut failures, true), Some(Duration::from_millis(50)));
    }

    #[test]
    fn hidden_discards_deadlines_and_restore_can_redraw_immediately() {
        let now = Instant::now();
        let later = now + Duration::from_secs(3);
        let mut next = Some(later);
        assert_eq!(repaint_wait(true, &mut next, now), (ControlFlow::WaitUntil(later), false));
        assert_eq!(repaint_wait(false, &mut next, now), (ControlFlow::Wait, false));
        assert!(next.is_none());
        assert_eq!(repaint_wait(true, &mut next, now), (ControlFlow::Wait, false));
        next = Some(now);
        assert_eq!(repaint_wait(true, &mut next, now), (ControlFlow::Wait, true));
        assert!(next.is_none());
    }
}

pub fn run<A, F>(cfg: Config, init: F) -> Result<()>
where
    A: LobbyApp,
    F: FnOnce(&egui::Context, usize) -> A,
{
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().context("EventLoop::build")?;
    let proxy = event_loop.create_proxy();
    let _ = PROXY.set(std::sync::Mutex::new(proxy.clone()));
    tray::set_host(|c| send(UserEvent::Tray(c)));
    let mut runner = Runner {
        cfg,
        proxy,
        init: Some(init),
        host: None,
        menu_target: None,
        menu_lang: None,
        init_err: None,
    };
    event_loop.run_app(&mut runner).context("EventLoop::run_app")?;
    if let Some(err) = runner.init_err {
        return Err(err);
    }
    Ok(())
}
