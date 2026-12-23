//! Linux lobby window host: `winit` + `egui-winit` + `egui-wgpu` (Vulkan -> GL
//! -> software fallback), matching the macOS/Windows `lobby/host.rs` contract.
//! Borderless CSD on Wayland and X11 with drag/resize edges and custom caption buttons.

use std::{
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, ensure};
use egui::ViewportId;
use egui_wgpu::wgpu;
use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy, OwnedDisplayHandle},
    keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey},
    platform::wayland::WindowAttributesExtWayland,
    window::{Icon, Window, WindowId},
};

#[path = "compositor_blur.rs"]
pub(super) mod compositor_blur;
#[path = "wallpaper_mica.rs"]
pub(super) mod wallpaper_mica;

use super::tray;
use crate::winit_util::{init_wgpu, keycode_to_vk, resize_cursor, resize_edge, winit_theme};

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
}

pub(super) fn recorded_hotkey() -> Option<(u8, u8)> {
    RECORDED.take()
}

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
    if !synthetic
        && key.state.is_pressed()
        && !key.repeat
        && RECORDED.get().is_none()
        && !matches!(
            key.physical_key,
            PhysicalKey::Code(
                KeyCode::ControlLeft
                    | KeyCode::ControlRight
                    | KeyCode::AltLeft
                    | KeyCode::AltRight
                    | KeyCode::SuperLeft
                    | KeyCode::SuperRight
                    | KeyCode::ShiftLeft
                    | KeyCode::ShiftRight
                    | KeyCode::Fn
                    | KeyCode::CapsLock
            )
        )
    {
        let vk = match key.physical_key {
            PhysicalKey::Code(code) => keycode_to_vk(code).unwrap_or(0),
            PhysicalKey::Unidentified(_) => 0,
        };
        let local = crate::keys::Mods {
            ctrl: mods.control_key(),
            alt: mods.alt_key(),
            shift: mods.shift_key(),
            win: mods.super_key(),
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

pub const CAPTION_H: f32 = 36.0;
pub const CAPTION_BTN_W: f32 = 46.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CaptionBtn {
    Min,
    Max,
    Close,
}

static MAXIMIZED: AtomicBool = AtomicBool::new(false);

pub fn maximized() -> bool {
    MAXIMIZED.load(Ordering::Relaxed)
}

enum UserEvent {
    RequestRepaint { when: Instant },
    Tray(tray::Cmd),
    Refresh,
}

static PROXY: OnceLock<std::sync::Mutex<EventLoopProxy<UserEvent>>> = OnceLock::new();

fn send(e: UserEvent) {
    if let Some(p) = PROXY.get() {
        let _ = p.lock().unwrap().send_event(e);
    }
}

pub fn refresh_frame() {
    send(UserEvent::Refresh);
}

const AMBIENT_WGSL: &str = include_str!("ambient.wgsl");
const BG_FRAME_INTERVAL: Duration = Duration::from_millis(42); // ~24 fps
const CORNER_RADIUS_PT: f32 = 12.0;

#[repr(C)]
#[derive(Clone, Copy)]
struct BgUniforms {
    c1_alpha: [f32; 4],
    c2_boost: [f32; 4],
    c3_vivid: [f32; 4],
    base_solid: [f32; 4],
    motion_info: [f32; 4],
    target_info: [f32; 4],
    rect_info: [f32; 4],
    backdrop_info: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<BgUniforms>() == 128);

impl BgUniforms {
    #[allow(clippy::too_many_arguments)]
    fn from_ambient(
        bg: &BgAmbient,
        bg_time: f32,
        srgb_target: bool,
        premultiplied: bool,
        light: bool,
        backdrop_opaque: bool,
        ppp: f32,
        maximized: bool,
        size_px: [f32; 2],
        corner_radius_px: f32,
    ) -> Self {
        let glass_alpha = || if backdrop_opaque { 1.0 } else { bg.base_alpha };
        let (base, base_alpha, glow_boost) = if bg.solid {
            (bg.base, bg.base_alpha, bg.glow_boost)
        } else if bg.vivid <= 0.001 {
            let alpha = glass_alpha();
            if light {
                (
                    [0xF4 as f32 / 255.0, 0xF6 as f32 / 255.0, 0xFA as f32 / 255.0],
                    alpha,
                    0.0,
                )
            } else {
                (
                    [0x14 as f32 / 255.0, 0x16 as f32 / 255.0, 0x1F as f32 / 255.0],
                    alpha,
                    0.0,
                )
            }
        } else {
            let alpha = glass_alpha();
            let boost = (bg.glow_boost * 1.22).min(0.48);
            (bg.base, alpha, boost)
        };
        Self {
            c1_alpha: [bg.c1[0], bg.c1[1], bg.c1[2], base_alpha],
            c2_boost: [bg.c2[0], bg.c2[1], bg.c2[2], glow_boost],
            c3_vivid: [bg.c3[0], bg.c3[1], bg.c3[2], bg.vivid],
            base_solid: [base[0], base[1], base[2], if bg.solid { 1.0 } else { 0.0 }],
            motion_info: [
                bg.angle_rad,
                bg_time,
                if bg.motion_speed > 0.0 { 1.0 } else { 0.0 },
                bg.style as f32,
            ],
            target_info: [
                if srgb_target { 1.0 } else { 0.0 },
                if premultiplied { 1.0 } else { 0.0 },
                if light { 1.0 } else { 0.0 },
                ppp,
            ],
            rect_info: [size_px[0], size_px[1], corner_radius_px, if maximized { 1.0 } else { 0.0 }],
            backdrop_info: [if backdrop_opaque { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
        }
    }

    fn as_bytes(&self) -> &[u8] {
        // SAFETY: `BgUniforms` is `#[repr(C)]` of `[f32; 4]` fields with no padding.
        unsafe { std::slice::from_raw_parts((self as *const Self).cast::<u8>(), std::mem::size_of::<Self>()) }
    }
}

struct Gpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: egui_wgpu::Renderer,
    bg_pipeline: wgpu::RenderPipeline,
    bg_bgl: wgpu::BindGroupLayout,
    bg_uniform_buf: wgpu::Buffer,
    bg_bind_group: wgpu::BindGroup,
    mica_sampler: wgpu::Sampler,
    mica_tex: wgpu::Texture,
    mica_loaded_light: Option<bool>,
    mica_path: Option<PathBuf>,
    has_mica: bool,
    window_rim_pipeline: wgpu::RenderPipeline,
    window_rim_bind_group: wgpu::BindGroup,
    corner_mask_pipeline: wgpu::RenderPipeline,
    corner_mask_bind_group: wgpu::BindGroup,
    srgb_target: bool,
    transparent: bool,
    premultiplied: bool,
}

fn create_mica_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    data: Option<(u32, u32, Vec<u8>)>,
) -> (wgpu::Texture, bool) {
    let (w, h, pixels, has_mica) = match data {
        Some((w, h, rgba)) if w > 0 && h > 0 && rgba.len() == (w as usize) * (h as usize) * 4 => {
            (w, h, rgba, true)
        }
        _ => (1, 1, vec![0, 0, 0, 0], false),
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("lobby mica wallpaper"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    queue.write_texture(
        tex.as_image_copy(),
        &pixels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: None },
        tex.size(),
    );
    (tex, has_mica)
}

fn make_bg_bind_group(
    device: &wgpu::Device,
    bgl: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    mica_tex: &wgpu::Texture,
    mica_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let mica_view = mica_tex.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("lobby ambient bind group"),
        layout: bgl,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&mica_view) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(mica_sampler) },
        ],
    })
}

impl Gpu {
    fn new(display: OwnedDisplayHandle, window: Arc<Window>) -> Result<Gpu> {
        let size = window.inner_size();
        let (init, config) = init_wgpu(display, &window, wgpu::PowerPreference::LowPower, |init| {
            let mut config = init
                .surface
                .get_default_config(&init.adapter, size.width.max(1), size.height.max(1))
                .ok_or_else(|| anyhow!("the window's surface is not supported"))?;
            config.format = init.format;
            config.alpha_mode = if init.caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) {
                wgpu::CompositeAlphaMode::PreMultiplied
            } else if init.caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::PostMultiplied) {
                wgpu::CompositeAlphaMode::PostMultiplied
            } else if init.caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Inherit) {
                wgpu::CompositeAlphaMode::Inherit
            } else {
                init.caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto)
            };
            config.present_mode = wgpu::PresentMode::AutoVsync;
            config.desired_maximum_frame_latency = 1;
            let oom = init.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
            let val = init.device.push_error_scope(wgpu::ErrorFilter::Validation);
            init.surface.configure(&init.device, &config);
            ensure!(pollster::block_on(val.pop()).is_none(), "surface validation failed");
            ensure!(pollster::block_on(oom.pop()).is_none(), "surface out of memory");
            Ok(config)
        })?;
        let adapter_info = init.adapter.get_info();
        let transparent = crate::winit_util::surface_transparent(adapter_info.backend, config.alpha_mode);
        let premultiplied = !matches!(config.alpha_mode, wgpu::CompositeAlphaMode::PostMultiplied);
        let backdrop_opaque = !compositor_blur::cached_compositor_blur_active();
        crate::theme::set_backdrop(transparent);
        crate::log!(
            "linux lobby gpu: {} ({:?}) format={:?} alpha_mode={:?} supported_alpha={:?} transparent={} backdrop_opaque={} blur_backend={}",
            adapter_info.name,
            adapter_info.backend,
            config.format,
            config.alpha_mode,
            init.caps.alpha_modes,
            transparent,
            backdrop_opaque,
            compositor_blur::detected_backend().label(),
        );
        let renderer = egui_wgpu::Renderer::new(&init.device, config.format, egui_wgpu::RendererOptions::default());
        let bg_shader = init.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("linux ambient.wgsl"),
            source: wgpu::ShaderSource::Wgsl(AMBIENT_WGSL.into()),
        });
        let bg_pipeline = init.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lobby ambient pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &bg_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &bg_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(config.format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let window_rim_blend = wgpu::BlendState {
            color: if premultiplied {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                }
            } else {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::SrcAlpha,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                }
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let window_rim_pipeline = init.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lobby window rim pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &bg_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &bg_shader,
                entry_point: Some("fs_window_rim"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(window_rim_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let corner_mask_blend = wgpu::BlendState {
            color: if premultiplied {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::SrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                }
            } else {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                }
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::SrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let corner_mask_pipeline = init.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("lobby corner mask pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &bg_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &bg_shader,
                entry_point: Some("fs_corner_mask"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(corner_mask_blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let bg_uniform_buf = init.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lobby ambient uniforms"),
            size: std::mem::size_of::<BgUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bg_bgl = bg_pipeline.get_bind_group_layout(0);
        let mica_sampler = init.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("lobby mica linear sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let (mica_tex, has_mica) = create_mica_texture(&init.device, &init.queue, None);
        let bg_bind_group =
            make_bg_bind_group(&init.device, &bg_bgl, &bg_uniform_buf, &mica_tex, &mica_sampler);
        let window_rim_bind_group = init.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lobby window rim bind group"),
            layout: &window_rim_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: bg_uniform_buf.as_entire_binding(),
            }],
        });
        let corner_mask_bind_group = init.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lobby corner mask bind group"),
            layout: &corner_mask_pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: bg_uniform_buf.as_entire_binding(),
            }],
        });
        let srgb_target = config.format.is_srgb();
        let mut gpu = Gpu {
            surface: init.surface,
            device: init.device,
            queue: init.queue,
            config,
            renderer,
            bg_pipeline,
            bg_bgl,
            bg_uniform_buf,
            bg_bind_group,
            mica_sampler,
            mica_tex,
            mica_loaded_light: None,
            mica_path: None,
            has_mica,
            window_rim_pipeline,
            window_rim_bind_group,
            corner_mask_pipeline,
            corner_mask_bind_group,
            srgb_target,
            transparent,
            premultiplied,
        };
        gpu.sync_mica(crate::theme::light());
        Ok(gpu)
    }

    fn sync_mica(&mut self, light: bool) {
        if self.mica_loaded_light == Some(light) {
            return;
        }
        self.mica_loaded_light = Some(light);
        let path = wallpaper_mica::resolve_path(light);
        if path.is_some() && path == self.mica_path && self.has_mica {
            return;
        }
        let loaded = path.as_deref().and_then(wallpaper_mica::load_path);
        let (tex, has_mica) = create_mica_texture(&self.device, &self.queue, loaded);
        self.bg_bind_group =
            make_bg_bind_group(&self.device, &self.bg_bgl, &self.bg_uniform_buf, &tex, &self.mica_sampler);
        self.mica_tex = tex;
        self.has_mica = has_mica;
        self.mica_path = if has_mica { path } else { None };
    }

    fn resize(&mut self, w: u32, h: u32) {
        if w == 0 || h == 0 || (self.config.width == w && self.config.height == h) {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
    }

    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        bg: &BgAmbient,
        bg_time: f32,
        light: bool,
        maximized: bool,
        ppp: f32,
        corner_radius_px: f32,
        textures: &egui::TexturesDelta,
        prims: &[egui::ClippedPrimitive],
    ) {
        for (id, delta) in &textures.set {
            self.renderer.update_texture(&self.device, &self.queue, *id, delta);
        }
        let (frame, suboptimal) = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => (f, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => (f, true),
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => return,
        };
        self.sync_mica(light);
        let backdrop_opaque = !compositor_blur::cached_compositor_blur_active();
        let uniforms = BgUniforms::from_ambient(
            bg,
            bg_time,
            self.srgb_target,
            self.premultiplied,
            light,
            backdrop_opaque,
            ppp,
            maximized,
            [self.config.width as f32, self.config.height as f32],
            corner_radius_px,
        );
        self.queue.write_buffer(&self.bg_uniform_buf, 0, uniforms.as_bytes());
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ppp,
        };
        let clear = if self.transparent {
            wgpu::Color::TRANSPARENT
        } else {
            wgpu::Color {
                r: bg.base[0] as f64,
                g: bg.base[1] as f64,
                b: bg.base[2] as f64,
                a: 1.0,
            }
        };
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let extra = self.renderer.update_buffers(&self.device, &self.queue, &mut enc, prims, &screen);
        {
            let pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("lobby"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass = pass.forget_lifetime();
            pass.set_pipeline(&self.bg_pipeline);
            pass.set_bind_group(0, &self.bg_bind_group, &[]);
            pass.draw(0..3, 0..1);
            self.renderer.render(&mut pass, prims, &screen);
            if !maximized {
                pass.set_pipeline(&self.window_rim_pipeline);
                pass.set_bind_group(0, &self.window_rim_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
            if self.transparent && corner_radius_px > 0.0 {
                pass.set_pipeline(&self.corner_mask_pipeline);
                pass.set_bind_group(0, &self.corner_mask_bind_group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        self.queue.submit(extra.into_iter().chain([enc.finish()]));
        frame.present();
        if suboptimal {
            self.surface.configure(&self.device, &self.config);
        }
        for id in &textures.free {
            self.renderer.free_texture(id);
        }
    }
}

struct ActiveHost<A: LobbyApp> {
    // Declared before `window` so `smithay_clipboard::Clipboard` drops while `wl_display` is still valid.
    _wayland_clipboard: Option<crate::clipboard::WaylandClipboardGuard>,
    window: Arc<Window>,
    _blur_guard: Option<compositor_blur::WindowBlurGuard>,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    viewport_info: egui::ViewportInfo,
    gpu: Gpu,
    app: A,
    next_repaint: Option<Instant>,
    bg_time: f32,
    bg_last_step: Instant,
    modifiers: ModifiersState,
    cursor_pos: (f64, f64),
    pending_touch_resize: Option<(u64, (f64, f64), winit::window::ResizeDirection)>,
    focused: bool,
    occluded: bool,
}

impl<A: LobbyApp> ActiveHost<A> {
    fn schedule_repaint(&mut self, when: Instant) {
        self.next_repaint = Some(match self.next_repaint {
            Some(prev) => prev.min(when),
            None => when,
        });
    }

    fn drawable(&self) -> bool {
        self.window.is_visible().unwrap_or(true) && !self.window.is_minimized().unwrap_or(false)
    }

    fn advance_bg_time(&mut self, bg: &BgAmbient) {
        let now = Instant::now();
        if bg.animate && self.focused && !self.occluded && self.drawable() {
            let dt = now.saturating_duration_since(self.bg_last_step).as_secs_f32().min(0.1);
            self.bg_time = (self.bg_time + dt * bg.motion_speed) % 10_000.0;
        }
        self.bg_last_step = now;
    }

    fn release_stale_primary_pointer(&mut self) {
        crate::winit_util::release_stale_primary_pointer(&mut self.egui_state);
        self.schedule_repaint(Instant::now());
    }

    fn paste_text(&mut self) {
        let contents = crate::clipboard::get_text();
        if let Some(contents) = contents.filter(|text| !text.is_empty()) {
            self.egui_state.egui_input_mut().events.push(egui::Event::Paste(contents.replace("\r\n", "\n")));
        }
    }

    fn paint(&mut self, event_loop: &ActiveEventLoop) {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }
        self.gpu.resize(size.width, size.height);
        let maximized = self.window.is_maximized();
        MAXIMIZED.store(maximized, Ordering::Relaxed);

        egui_winit::update_viewport_info(&mut self.viewport_info, &self.egui_ctx, &self.window, false);
        let mut raw_input = self.egui_state.take_egui_input(&self.window);
        raw_input.viewports.insert(ViewportId::ROOT, self.viewport_info.clone());

        let corner_radius_pt = if !maximized && self.gpu.transparent { CORNER_RADIUS_PT } else { 0.0 };
        let app = &mut self.app;
        let mut full_output = self.egui_ctx.run_ui(raw_input, |ui| {
            app.ui(ui);
        });

        full_output.platform_output.commands.retain_mut(|command| match command {
            egui::OutputCommand::CopyText(text) => {
                let text = std::mem::take(text);
                if let Err(err) = crate::clipboard::set_text(text.clone()) {
                    crate::log!("lobby clipboard copy: {err:#}");
                    // Fall back to egui-winit's native Wayland/X11 clipboard handler.
                    *command = egui::OutputCommand::CopyText(text);
                    return true;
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

        if !maximized
            && let Some(dir) = resize_edge(self.cursor_pos, (size.width, size.height), self.window.scale_factor())
        {
            full_output.platform_output.cursor_icon = resize_cursor(dir);
            full_output.platform_output.cursor_image = None;
        }

        self.egui_state
            .handle_platform_output_with_event_loop(&self.window, event_loop, full_output.platform_output);

        let mut actions = Vec::new();
        let mut repaint_delay = Duration::MAX;
        let mut close_requested = false;
        let mut started_drag = false;
        if let Some(root) = full_output.viewport_output.get(&ViewportId::ROOT) {
            repaint_delay = root.repaint_delay;
            close_requested = root.commands.iter().any(|c| matches!(c, egui::ViewportCommand::Close));
            started_drag = root.commands.iter().any(|c| matches!(c, egui::ViewportCommand::StartDrag));
            egui_winit::process_viewport_commands(
                &self.egui_ctx,
                &mut self.viewport_info,
                root.commands.iter().filter(|c| !matches!(c, egui::ViewportCommand::Close)).cloned(),
                &self.window,
                &mut actions,
            );
        }
        if started_drag {
            self.release_stale_primary_pointer();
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
        let bg = self.app.bg_ambient();
        self.advance_bg_time(&bg);
        self.gpu.paint(
            &bg,
            self.bg_time,
            crate::theme::light(),
            maximized,
            ppp,
            corner_radius_pt * ppp,
            &full_output.textures_delta,
            &prims,
        );

        if close_requested {
            self.app.on_close(&self.egui_ctx);
        }

        if repaint_delay == Duration::ZERO {
            self.schedule_repaint(Instant::now());
        } else if repaint_delay < Duration::from_secs(3600) {
            self.schedule_repaint(Instant::now() + repaint_delay);
        }
        if bg.animate && self.focused && !self.occluded && self.drawable() {
            self.schedule_repaint(Instant::now() + BG_FRAME_INTERVAL);
        }
    }

    fn show(&mut self) {
        self.bg_last_step = Instant::now();
        self.window.set_visible(true);
        self.window.set_minimized(false);
        self.window.focus_window();
        self.window.request_redraw();
    }
}

struct Runner<A: LobbyApp, F: FnOnce(&egui::Context, usize) -> A> {
    cfg: Config,
    proxy: EventLoopProxy<UserEvent>,
    init: Option<F>,
    host: Option<ActiveHost<A>>,
    init_err: Option<anyhow::Error>,
}

impl<A: LobbyApp, F: FnOnce(&egui::Context, usize) -> A> Runner<A, F> {
    fn create_host(&mut self, event_loop: &ActiveEventLoop) -> Result<ActiveHost<A>> {
        let window_icon = tray::app_icon_rgba(64)
            .and_then(|(w, h, rgba)| Icon::from_rgba(rgba, w, h).ok());
        let attrs = Window::default_attributes()
            .with_title(self.cfg.title)
            .with_name("remote-control", "remote-control")
            .with_inner_size(LogicalSize::new(self.cfg.inner_size[0], self.cfg.inner_size[1]))
            .with_min_inner_size(LogicalSize::new(self.cfg.min_inner_size[0], self.cfg.min_inner_size[1]))
            .with_theme(Some(winit_theme()))
            .with_window_icon(window_icon)
            .with_decorations(false)
            .with_transparent(true)
            .with_visible(false);
        let window = Arc::new(event_loop.create_window(attrs).context("create lobby window")?);
        let wayland_clipboard = window.display_handle().ok().and_then(|h| match h.as_raw() {
            RawDisplayHandle::Wayland(wl) => {
                // SAFETY: `_wayland_clipboard` is dropped before `window` in `ActiveHost`.
                Some(unsafe { crate::clipboard::attach_wayland(wl.display.as_ptr()) })
            }
            _ => None,
        });
        let blur_guard = compositor_blur::attach_window(&window);
        let gpu = Gpu::new(event_loop.owned_display_handle(), window.clone())?;

        let egui_ctx = egui::Context::default();
        let proxy = self.proxy.clone();
        egui_ctx.set_request_repaint_callback(move |info| {
            let when = Instant::now().checked_add(info.delay).unwrap_or_else(Instant::now);
            let _ = proxy.send_event(UserEvent::RequestRepaint { when });
        });
        let max_side = gpu.device.limits().max_texture_dimension_2d as usize;
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            ViewportId::ROOT,
            event_loop,
            Some(window.scale_factor() as f32),
            Some(winit_theme()),
            Some(max_side),
        );
        let mut viewport_info = egui::ViewportInfo::default();
        egui_winit::update_viewport_info(&mut viewport_info, &egui_ctx, &window, true);

        let init = self.init.take().expect("init called once");
        let app = init(&egui_ctx, 0);
        tray::install();

        let mut host = ActiveHost {
            _wayland_clipboard: wayland_clipboard,
            window,
            _blur_guard: blur_guard,
            egui_ctx,
            egui_state,
            viewport_info,
            gpu,
            app,
            next_repaint: None,
            bg_time: 0.0,
            bg_last_step: Instant::now(),
            modifiers: ModifiersState::empty(),
            cursor_pos: (0.0, 0.0),
            pending_touch_resize: None,
            focused: true,
            occluded: false,
        };
        host.paint(event_loop);
        if !self.cfg.hidden || tray::want_visible() || !tray::has_tray() {
            tray::show();
        }
        Ok(host)
    }
}

impl<A: LobbyApp, F: FnOnce(&egui::Context, usize) -> A> ApplicationHandler<UserEvent> for Runner<A, F> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.host.is_some() {
            return;
        }
        match self.create_host(event_loop) {
            Ok(host) => self.host = Some(host),
            Err(e) => {
                self.init_err = Some(e);
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: UserEvent) {
        let Some(host) = self.host.as_mut() else {
            return;
        };
        match event {
            UserEvent::RequestRepaint { when } => host.schedule_repaint(when),
            UserEvent::Tray(tray::Cmd::Show) => host.show(),
            UserEvent::Tray(tray::Cmd::Hide) => host.window.set_visible(false),
            UserEvent::Tray(tray::Cmd::WatcherLost) => tray::restore_if_hidden(),
            UserEvent::Refresh => {
                host.window.set_theme(Some(winit_theme()));
                host.schedule_repaint(Instant::now());
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(host) = self.host.as_mut() else {
            return;
        };
        match event {
            WindowEvent::ThemeChanged(theme) => {
                if crate::theme::set_system_light(theme == winit::window::Theme::Light) {
                    host.window.set_theme(Some(winit_theme()));
                }
                host.schedule_repaint(Instant::now());
            }
            WindowEvent::CloseRequested => host.app.on_close(&host.egui_ctx),
            WindowEvent::RedrawRequested => {
                host.next_repaint = None;
                host.paint(event_loop);
            }
            WindowEvent::CursorMoved { position, .. } => {
                host.cursor_pos = (position.x, position.y);
                if host.egui_state.on_window_event(&host.window, &event).repaint {
                    host.schedule_repaint(Instant::now());
                }
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. }
                if !host.window.is_maximized() =>
            {
                let size = host.window.inner_size();
                if let Some(dir) = resize_edge(host.cursor_pos, (size.width, size.height), host.window.scale_factor()) {
                    let _ = host.window.drag_resize_window(dir);
                    return;
                }
                if host.egui_state.on_window_event(&host.window, &event).repaint {
                    host.schedule_repaint(Instant::now());
                }
            }
            WindowEvent::Touch(ref touch) => {
                let scale = host.window.scale_factor();
                match touch.phase {
                    winit::event::TouchPhase::Started if !host.window.is_maximized() => {
                        let size = host.window.inner_size();
                        let pos = (touch.location.x, touch.location.y);
                        let on_caption_btns = pos.1 < f64::from(CAPTION_H) * scale
                            && pos.0 >= size.width as f64 - f64::from(CAPTION_BTN_W) * 3.0 * scale;
                        host.pending_touch_resize = if on_caption_btns {
                            None
                        } else {
                            crate::winit_util::touch_resize_edge(pos, (size.width, size.height), scale)
                                .filter(|dir| {
                                    !matches!(
                                        dir,
                                        winit::window::ResizeDirection::North
                                            | winit::window::ResizeDirection::NorthWest
                                            | winit::window::ResizeDirection::NorthEast
                                    )
                                })
                                .map(|dir| (touch.id, pos, dir))
                        };
                    }
                    winit::event::TouchPhase::Moved => {
                        if let Some((id, start, dir)) = host.pending_touch_resize
                            && id == touch.id
                            && (touch.location.x - start.0).hypot(touch.location.y - start.1) > 6.0 * scale
                        {
                            host.pending_touch_resize = None;
                            let _ = host.window.drag_resize_window(dir);
                            host.release_stale_primary_pointer();
                            return;
                        }
                    }
                    winit::event::TouchPhase::Ended | winit::event::TouchPhase::Cancelled => {
                        if host.pending_touch_resize.is_some_and(|(id, _, _)| id == touch.id) {
                            host.pending_touch_resize = None;
                        }
                    }
                    _ => {}
                }
                let cancelled = touch.phase == winit::event::TouchPhase::Cancelled;
                if host.egui_state.on_window_event(&host.window, &event).repaint {
                    host.schedule_repaint(Instant::now());
                }
                if cancelled {
                    host.release_stale_primary_pointer();
                }
            }
            WindowEvent::ModifiersChanged(m) => {
                host.modifiers = m.state();
                let _ = host.egui_state.on_window_event(&host.window, &event);
            }
            WindowEvent::Focused(focused) => {
                host.focused = focused;
                if !focused {
                    host.app.on_focus_lost();
                    host.modifiers = ModifiersState::empty();
                    host.pending_touch_resize = None;
                    CONSUMED.set(None);
                } else {
                    host.bg_last_step = Instant::now();
                }
                let _ = host.egui_state.on_window_event(&host.window, &event);
                host.schedule_repaint(Instant::now());
            }
            WindowEvent::Occluded(occluded) => {
                host.occluded = occluded;
                if !occluded {
                    host.bg_last_step = Instant::now();
                    host.schedule_repaint(Instant::now());
                }
            }
            WindowEvent::KeyboardInput { event: ref k, is_synthetic, .. }
                if record_event(k, host.modifiers, is_synthetic) =>
            {
                host.schedule_repaint(Instant::now());
            }
            other => {
                let events_before = host.egui_state.egui_input().events.len();
                let resp = host.egui_state.on_window_event(&host.window, &other);
                if let WindowEvent::KeyboardInput { event: key, is_synthetic: false, .. } = &other
                    && key.state == ElementState::Pressed
                {
                    let modifiers = host.egui_state.egui_input().modifiers;
                    let paste = match &key.logical_key {
                        Key::Named(NamedKey::Paste) => true,
                        logical => modifiers.command && match logical {
                            Key::Character(text) => egui::Key::from_name(text).map_or(
                                key.physical_key == PhysicalKey::Code(KeyCode::KeyV),
                                |k| k == egui::Key::V,
                            ),
                            Key::Unidentified(_) | Key::Dead(_) => key.physical_key == PhysicalKey::Code(KeyCode::KeyV),
                            _ => false,
                        },
                    };
                    if paste && !host.egui_state.egui_input().events[events_before..].iter()
                        .any(|event| matches!(event, egui::Event::Paste(_)))
                    {
                        host.paste_text();
                    }
                }
                if resp.repaint || matches!(other, WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) {
                    host.schedule_repaint(Instant::now());
                }
            }
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _id: DeviceId, event: DeviceEvent) {
        let Some(host) = self.host.as_mut() else {
            return;
        };
        if let DeviceEvent::MouseMotion { delta } = event
            && host.egui_state.on_mouse_motion(delta)
        {
            host.schedule_repaint(Instant::now());
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some(host) = self.host.as_mut() else {
            return;
        };
        tray::set_drawable(host.drawable());
        if let Some(when) = host.next_repaint
            && when <= Instant::now()
        {
            host.next_repaint = None;
            if host.drawable() {
                host.window.request_redraw();
            }
        }
        event_loop.set_control_flow(match host.next_repaint {
            Some(when) if host.drawable() => ControlFlow::WaitUntil(when),
            _ => ControlFlow::Wait,
        });
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(mut host) = self.host.take() {
            host.app.on_exit();
        }
    }
}

pub fn run<A, F>(cfg: Config, init: F) -> Result<()>
where
    A: LobbyApp + 'static,
    F: FnOnce(&egui::Context, usize) -> A,
{
    let event_loop = EventLoop::<UserEvent>::with_user_event().build().context("build event loop")?;
    let proxy = event_loop.create_proxy();
    let _ = PROXY.set(std::sync::Mutex::new(proxy.clone()));
    let tray_proxy = proxy.clone();
    tray::set_host(move |cmd| {
        let _ = tray_proxy.send_event(UserEvent::Tray(cmd));
    });
    let mut runner = Runner { cfg, proxy, init: Some(init), host: None, init_err: None };
    event_loop.run_app(&mut runner).context("run lobby event loop")?;
    if let Some(err) = runner.init_err {
        return Err(err);
    }
    Ok(())
}