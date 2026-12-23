//! WGSL Liquid Glass backdrop renderer for the Linux viewer's floating fullscreen
//! capsule and toolbar popups.
//!
//! Uses a true 2-pass separable Gaussian blur (horizontal 17-tap pass into a
//! half-res intermediate texture over expanded glass quads, followed by a
//! vertical 17-tap blur + SDF refraction + specular rim + frost micro-grain
//! composite pass).
//!
//! Zero-overhead when no glass rects are active: offscreen textures are lazily
//! allocated and no blur pass or copy runs when `glass_rects` is empty.

use egui_wgpu::wgpu;

use crate::toolbar::GlassRect;

const LIQUID_GLASS_WGSL: &str = include_str!("liquid_glass.wgsl");
pub(crate) const MAX_GLASS_RECTS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GlassRectGpu {
    rect: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GlassUniforms {
    screen_info: [f32; 4],
    flags: [f32; 4],
    rects: [GlassRectGpu; MAX_GLASS_RECTS],
}

const _: () = assert!(std::mem::size_of::<GlassUniforms>() == 160);

impl GlassUniforms {
    fn as_bytes(&self) -> &[u8] {
        // SAFETY: `GlassUniforms` is `#[repr(C)]` composed solely of `f32` arrays with no padding.
        unsafe {
            std::slice::from_raw_parts(
                (self as *const Self).cast::<u8>(),
                std::mem::size_of::<Self>(),
            )
        }
    }
}

struct BackdropTarget {
    size: (u32, u32),
    blur_size: (u32, u32),
    _tex: wgpu::Texture,
    view: wgpu::TextureView,
    _blur_h_tex: wgpu::Texture,
    blur_h_view: wgpu::TextureView,
    blit_bg: wgpu::BindGroup,
    blur_h_bg: wgpu::BindGroup,
    glass_bg: wgpu::BindGroup,
}

pub(crate) struct LiquidGlass {
    target_format: wgpu::TextureFormat,
    blit_pipeline: wgpu::RenderPipeline,
    blit_bgl: wgpu::BindGroupLayout,
    blur_h_pipeline: wgpu::RenderPipeline,
    blur_h_bgl: wgpu::BindGroupLayout,
    glass_pipeline: wgpu::RenderPipeline,
    glass_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buf: wgpu::Buffer,
    backdrop: Option<BackdropTarget>,
}

impl LiquidGlass {
    pub(crate) fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("linux liquid_glass.wgsl"),
            source: wgpu::ShaderSource::Wgsl(LIQUID_GLASS_WGSL.into()),
        });
        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("liquid glass blit pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_blit"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_blit"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let blit_bgl = blit_pipeline.get_bind_group_layout(0);
        let blur_h_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("liquid glass blur_h pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_blur_h"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_blur_h"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let blur_h_bgl = blur_h_pipeline.get_bind_group_layout(0);
        let glass_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("liquid glass pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_glass"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_glass"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let glass_bgl = glass_pipeline.get_bind_group_layout(0);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("liquid glass linear sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("liquid glass uniforms"),
            size: std::mem::size_of::<GlassUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            target_format,
            blit_pipeline,
            blit_bgl,
            blur_h_pipeline,
            blur_h_bgl,
            glass_pipeline,
            glass_bgl,
            sampler,
            uniform_buf,
            backdrop: None,
        }
    }

    /// Ensures the cached offscreen backdrop and half-res horizontal-blur textures
    /// match `(width, height)` and uploads the current frame's glass rects.
    /// Returns the number of rects queued.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        ppp: f32,
        is_light: bool,
        glass_rects: &[GlassRect],
    ) -> u32 {
        let blur_w = width.div_ceil(2).max(1);
        let blur_h = height.div_ceil(2).max(1);
        let need_alloc = self.backdrop.as_ref().is_none_or(|b| b.size != (width, height));
        if need_alloc {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("liquid glass backdrop"),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.target_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            let blur_h_tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("liquid glass blur_h"),
                size: wgpu::Extent3d { width: blur_w, height: blur_h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.target_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let blur_h_view = blur_h_tex.create_view(&wgpu::TextureViewDescriptor::default());
            let blit_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("liquid glass blit bind group"),
                layout: &self.blit_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                ],
            });
            let blur_h_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("liquid glass blur_h bind group"),
                layout: &self.blur_h_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                ],
            });
            let glass_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("liquid glass bind group"),
                layout: &self.glass_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&blur_h_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                ],
            });
            self.backdrop = Some(BackdropTarget {
                size: (width, height),
                blur_size: (blur_w, blur_h),
                _tex: tex,
                view,
                _blur_h_tex: blur_h_tex,
                blur_h_view,
                blit_bg,
                blur_h_bg,
                glass_bg,
            });
        }

        let count = glass_rects.len().min(MAX_GLASS_RECTS);
        let mut uniforms = GlassUniforms {
            screen_info: [
                width as f32,
                height as f32,
                ppp,
                if is_light { 1.0 } else { 0.0 },
            ],
            flags: [
                if self.target_format.is_srgb() { 1.0 } else { 0.0 },
                count as f32,
                blur_w as f32,
                blur_h as f32,
            ],
            rects: [GlassRectGpu::default(); MAX_GLASS_RECTS],
        };
        for (dst, src) in uniforms.rects.iter_mut().zip(glass_rects.iter().take(count)) {
            dst.rect = [
                src.rect.min.x * ppp,
                src.rect.min.y * ppp,
                src.rect.width() * ppp,
                src.rect.height() * ppp,
            ];
            dst.params = [src.corner_radius * ppp, src.alpha.clamp(0.0, 1.0), 0.0, 0.0];
        }
        queue.write_buffer(&self.uniform_buf, 0, uniforms.as_bytes());
        count as u32
    }

    pub(crate) fn backdrop_view(&self) -> Option<&wgpu::TextureView> {
        self.backdrop.as_ref().map(|b| &b.view)
    }

    /// Pass 1 of the 2-pass separable Gaussian blur: blurs the offscreen video
    /// backdrop horizontally into the half-res intermediate texture over the
    /// expanded bounding quads of active glass rects.
    pub(crate) fn blur_horizontal(&self, enc: &mut wgpu::CommandEncoder, rect_count: u32) {
        if rect_count == 0 {
            return;
        }
        let Some(b) = &self.backdrop else {
            return;
        };
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("liquid glass blur_h pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &b.blur_h_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_viewport(0.0, 0.0, b.blur_size.0 as f32, b.blur_size.1 as f32, 0.0, 1.0);
        pass.set_pipeline(&self.blur_h_pipeline);
        pass.set_bind_group(0, &b.blur_h_bg, &[]);
        pass.draw(0..6, 0..rect_count);
    }

    /// Blits the offscreen video backdrop to the swapchain, then composites the
    /// Liquid Glass effect (Pass 2 vertical Gaussian blur + refraction + rim +
    /// frost grain) over each active rect right before egui renders.
    pub(crate) fn render(
        &self,
        pass: &mut wgpu::RenderPass<'static>,
        width: u32,
        height: u32,
        rect_count: u32,
    ) {
        let Some(b) = &self.backdrop else {
            return;
        };
        pass.set_viewport(0.0, 0.0, width as f32, height as f32, 0.0, 1.0);
        pass.set_pipeline(&self.blit_pipeline);
        pass.set_bind_group(0, &b.blit_bg, &[]);
        pass.draw(0..3, 0..1);
        if rect_count > 0 {
            pass.set_pipeline(&self.glass_pipeline);
            pass.set_bind_group(0, &b.glass_bg, &[]);
            pass.draw(0..6, 0..rect_count);
        }
    }
}
