// Liquid Glass backdrop shader for the Linux viewer's floating fullscreen capsule
// and toolbar popups (Apple macOS 26 aesthetic: creamy frosted glass, crisp rim).
//
// Pass entry points:
// - vs_blit / fs_blit: full-screen passthrough from cached offscreen video texture.
// - vs_blur_h / fs_blur_h: 17-tap horizontal Gaussian blur into half-res intermediate
//   texture over expanded instanced glass quads.
// - vs_glass / fs_glass: per-rect instanced composite pass with 17-tap vertical
//   Gaussian blur (completing a 2-pass separable 24pt blur), SDF perimeter lens
//   dispersion, adaptive tint, a dual-ring rim, and subtle frost micro-grain.

const BLUR_RADIUS_PT: f32 = 24.0;
const BLUR_TAPS_HALF: f32 = 8.0;

struct GlassRectGpu {
    rect: vec4<f32>,   // [x, y, w, h] in physical pixels
    params: vec4<f32>, // x = corner_radius_px, y = animation alpha, zw = reserved
};

struct GlassUniforms {
    screen_info: vec4<f32>, // xy = screen_size_px, z = pixels_per_point, w = is_light (0 or 1)
    flags: vec4<f32>,       // x = is_srgb (0 or 1), y = rect_count, zw = blur_tex_size_px
    rects: array<GlassRectGpu, 4>,
};

@group(0) @binding(0) var<uniform> u: GlassUniforms;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var t_src: texture_2d<f32>;
@group(0) @binding(3) var t_sharp: texture_2d<f32>;

struct BlitVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blit(@builtin(vertex_index) id: u32) -> BlitVsOut {
    let uv = vec2<f32>(f32((id << 1u) & 2u), f32(id & 2u));
    var o: BlitVsOut;
    o.pos = vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    o.uv = uv;
    return o;
}

@fragment
fn fs_blit(i: BlitVsOut) -> @location(0) vec4<f32> {
    let rgb = textureSampleLevel(t_src, smp, i.uv, 0.0).rgb;
    return vec4<f32>(rgb, 1.0);
}

fn sample_clamped(uv: vec2<f32>, half_tex: vec2<f32>) -> vec3<f32> {
    let c = clamp(uv, half_tex, vec2<f32>(1.0) - half_tex);
    return textureSampleLevel(t_src, smp, c, 0.0).rgb;
}

// 17-tap separable Gaussian blur (center + 8 symmetric pairs, sigma = 0.40 * radius).
fn blur_1d(uv: vec2<f32>, step_uv: vec2<f32>, half_tex: vec2<f32>) -> vec3<f32> {
    var acc = sample_clamped(uv, half_tex) * 0.125632;
    acc = acc + (sample_clamped(uv + step_uv * 1.0, half_tex) + sample_clamped(uv - step_uv * 1.0, half_tex)) * 0.119644;
    acc = acc + (sample_clamped(uv + step_uv * 2.0, half_tex) + sample_clamped(uv - step_uv * 2.0, half_tex)) * 0.103341;
    acc = acc + (sample_clamped(uv + step_uv * 3.0, half_tex) + sample_clamped(uv - step_uv * 3.0, half_tex)) * 0.080955;
    acc = acc + (sample_clamped(uv + step_uv * 4.0, half_tex) + sample_clamped(uv - step_uv * 4.0, half_tex)) * 0.057518;
    acc = acc + (sample_clamped(uv + step_uv * 5.0, half_tex) + sample_clamped(uv - step_uv * 5.0, half_tex)) * 0.037064;
    acc = acc + (sample_clamped(uv + step_uv * 6.0, half_tex) + sample_clamped(uv - step_uv * 6.0, half_tex)) * 0.021660;
    acc = acc + (sample_clamped(uv + step_uv * 7.0, half_tex) + sample_clamped(uv - step_uv * 7.0, half_tex)) * 0.011482;
    acc = acc + (sample_clamped(uv + step_uv * 8.0, half_tex) + sample_clamped(uv - step_uv * 8.0, half_tex)) * 0.005520;
    return acc;
}

@vertex
fn vs_blur_h(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) iid: u32,
) -> BlitVsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let r = u.rects[iid].rect;
    let ppp = max(u.screen_info.z, 1.0);
    // Expand vertically by full blur radius + refraction margin, horizontally by refraction margin.
    let pad_x = 10.0 * ppp + 4.0;
    let pad_y = BLUR_RADIUS_PT * ppp + 10.0 * ppp + 4.0;
    let min_px = max(r.xy - vec2<f32>(pad_x, pad_y), vec2<f32>(0.0));
    let max_px = min(r.xy + r.zw + vec2<f32>(pad_x, pad_y), u.screen_info.xy);
    let px = mix(min_px, max_px, corners[vid]);
    let inv_screen = vec2<f32>(1.0) / max(u.screen_info.xy, vec2<f32>(1.0));
    let uv = px * inv_screen;
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    var o: BlitVsOut;
    o.pos = vec4<f32>(ndc, 0.0, 1.0);
    o.uv = uv;
    return o;
}

@fragment
fn fs_blur_h(i: BlitVsOut) -> @location(0) vec4<f32> {
    let ppp = max(u.screen_info.z, 1.0);
    let inv_screen = vec2<f32>(1.0) / max(u.screen_info.xy, vec2<f32>(1.0));
    let step_px = (BLUR_RADIUS_PT * ppp) / BLUR_TAPS_HALF;
    let rgb = blur_1d(i.uv, vec2<f32>(step_px * inv_screen.x, 0.0), 0.5 * inv_screen);
    return vec4<f32>(rgb, 1.0);
}

struct GlassVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) @interpolate(flat) rect_idx: u32,
};

@vertex
fn vs_glass(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) iid: u32,
) -> GlassVsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let r = u.rects[iid].rect;
    let pad = 1.5;
    let px = r.xy - vec2<f32>(pad) + corners[vid] * (r.zw + vec2<f32>(pad * 2.0));
    let inv_screen = vec2<f32>(1.0) / max(u.screen_info.xy, vec2<f32>(1.0));
    let ndc = vec2<f32>(px.x * inv_screen.x * 2.0 - 1.0, 1.0 - px.y * inv_screen.y * 2.0);
    var o: GlassVsOut;
    o.pos = vec4<f32>(ndc, 0.0, 1.0);
    o.rect_idx = iid;
    return o;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn rounded_rect_sdf(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> f32 {
    let r = min(max(radius, 0.0), min(half_size.x, half_size.y));
    let q = abs(p) - (half_size - vec2<f32>(r));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn rounded_rect_normal(p: vec2<f32>, half_size: vec2<f32>, radius: f32) -> vec2<f32> {
    let r = min(max(radius, 0.0), min(half_size.x, half_size.y));
    let q = abs(p) - (half_size - vec2<f32>(r));
    let s = sign(p);
    if q.x > 0.0 || q.y > 0.0 {
        let g = max(q, vec2<f32>(0.0));
        return s * (g / max(length(g), 1e-4));
    }
    if q.x > q.y {
        return vec2<f32>(s.x, 0.0);
    }
    return vec2<f32>(0.0, s.y);
}

@fragment
fn fs_glass(i: GlassVsOut) -> @location(0) vec4<f32> {
    let g = u.rects[i.rect_idx];
    let anim_a = clamp(g.params.y, 0.0, 1.0);
    if anim_a <= 1e-4 {
        discard;
    }
    let r = g.rect;
    let radius = g.params.x;
    let ppp = max(u.screen_info.z, 1.0);
    let is_light = u.screen_info.w > 0.5;
    let is_srgb = u.flags.x > 0.5;
    let inv_screen = vec2<f32>(1.0) / max(u.screen_info.xy, vec2<f32>(1.0));
    let inv_blur = vec2<f32>(1.0) / max(u.flags.zw, vec2<f32>(1.0));

    let half_size = r.zw * 0.5;
    let center = r.xy + half_size;
    let local = i.pos.xy - center;
    let sdf = rounded_rect_sdf(local, half_size, radius);
    let alpha_mask = 1.0 - smoothstep(-0.5, 0.5, sdf);
    if alpha_mask <= 1e-4 {
        discard;
    }

    // Subtle convex lens refraction along the rounded perimeter.
    let bezel_px = clamp(min(half_size.x, half_size.y) * 0.35, 6.0 * ppp, 14.0 * ppp);
    let edge_t = 1.0 - smoothstep(0.0, bezel_px, max(-sdf, 0.0));
    let normal = rounded_rect_normal(local, half_size, radius);
    let refract_px = edge_t * edge_t * (5.0 * ppp);
    let sample_uv = (i.pos.xy - normal * refract_px) * inv_screen;

    // Vertical 17-tap Gaussian blur on horizontally blurred half-res backdrop.
    let step_px = (BLUR_RADIUS_PT * ppp) / BLUR_TAPS_HALF;
    var rgb = blur_1d(sample_uv, vec2<f32>(0.0, step_px * inv_screen.y), 0.5 * inv_blur);
    // Only the convex perimeter resolves sharp detail. Split the sampling rays
    // along its outward normal; the interior stays purely frosted.
    if edge_t > 0.0 {
        let edge2 = edge_t * edge_t;
        let disp_px = edge2 * 1.1 * ppp;
        let disp_uv = normal * disp_px * inv_screen;
        let sharp = vec3<f32>(
            textureSampleLevel(t_sharp, smp, sample_uv + disp_uv, 0.0).r,
            textureSampleLevel(t_sharp, smp, sample_uv, 0.0).g,
            textureSampleLevel(t_sharp, smp, sample_uv - disp_uv, 0.0).b,
        );
        rgb = mix(rgb, sharp, edge2 * 0.52) + vec3<f32>(edge2 * edge_t * 0.08);
    }
    let luma = dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    rgb = saturate(mix(vec3<f32>(luma), rgb, 1.36));

    // Soft light/dark glass tint + gentle overhead sheen for crisp icon/text legibility.
    let norm_y = clamp((i.pos.y - r.y) / max(r.w, 1.0), 0.0, 1.0);
    var tint_rgb = select(vec3<f32>(0.09, 0.10, 0.14), vec3<f32>(0.96, 0.97, 0.99), is_light);
    if is_srgb {
        tint_rgb = srgb_to_linear(tint_rgb);
    }
    let bg_light = smoothstep(0.0, 1.0, luma);
    let tint_a = select(mix(0.36, 0.56, bg_light), mix(0.58, 0.42, bg_light), is_light);
    rgb = mix(rgb, tint_rgb, tint_a);

    let sheen = (1.0 - smoothstep(0.0, 0.45, norm_y)) * select(0.032, 0.055, is_light);
    rgb = saturate(rgb + vec3<f32>(sheen));

    // Two physical-pixel hairlines: dark contour, then the inner catchlight.
    // The final alpha mask already antialiases the outside edge.
    let outer = smoothstep(-1.5, -0.5, sdf);
    let inner = smoothstep(-2.5, -1.5, sdf) * (1.0 - outer);
    let top_spec = mix(1.0, 0.28, smoothstep(0.0, 0.45, norm_y));
    let bottom_bounce = smoothstep(0.75, 1.0, norm_y) * 0.18;
    rgb *= 1.0 - outer * select(0.48, 0.16, is_light);
    rgb = mix(rgb, vec3<f32>(1.0), inner * (top_spec + bottom_bounce) * select(0.36, 0.80, is_light));

    // Subtle frosted micro-grain (also eliminates 8-bit gradient banding).
    let grain = fract(52.9829189 * fract(0.06711056 * i.pos.x + 0.00583715 * i.pos.y)) - 0.5;
    let grain_amp = select(0.014, 0.006, is_srgb);
    rgb = saturate(rgb + vec3<f32>(grain * grain_amp));

    return vec4<f32>(rgb, alpha_mask * anim_a);
}
