// Fullscreen ambient wash shader for the Linux lobby window.
// Ported from the Windows D3D11 HLSL ambient pass in src/lobby/host.rs.

struct BgUniforms {
    c1_alpha: vec4<f32>,    // rgb = c1, w = base_alpha
    c2_boost: vec4<f32>,    // rgb = c2, w = glow_boost
    c3_vivid: vec4<f32>,    // rgb = c3, w = vivid (0..1)
    base_solid: vec4<f32>,  // rgb = base, w = solid (0 or 1)
    motion_info: vec4<f32>, // x = angle_rad, y = time, z = drift (0 or 1), w = style (0, 1, 2)
    target_info: vec4<f32>,   // x = is_srgb (0 or 1), y = premultiplied (0 or 1), z = is_light (0 or 1), w = pixels_per_point
    rect_info: vec4<f32>,     // xy = window size in physical px, z = corner radius in physical px, w = maximized (0 or 1)
    backdrop_info: vec4<f32>, // x = backdrop_opaque (1.0 = pure Mica, 0.0 = Acrylic), yzw = padding
};

@group(0) @binding(0) var<uniform> u: BgUniforms;
@group(0) @binding(1) var mica_tex: texture_2d<f32>;
@group(0) @binding(2) var mica_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) id: u32) -> VsOut {
    let x = select(-1.0, 3.0, id == 1u);
    let y = select(1.0, -3.0, id == 2u);
    let p = vec2<f32>(x, y);
    var o: VsOut;
    o.pos = vec4<f32>(p, 0.0, 1.0);
    o.uv = vec2<f32>((p.x + 1.0) * 0.5, (1.0 - p.y) * 0.5);
    return o;
}

fn sq(x: f32) -> f32 {
    return x * x;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    let uv = i.uv;
    let base_a = u.c1_alpha.w;
    let glow_boost = u.c2_boost.w;
    let vivid = u.c3_vivid.w;
    let is_solid = u.base_solid.w;
    let is_light = u.target_info.z;
    let ang = u.motion_info.x;
    let t = u.motion_info.y;
    let drift = u.motion_info.z;
    let style = u.motion_info.w;
    let backdrop_opaque = u.backdrop_info.x;

    let mica = textureSample(mica_tex, mica_sampler, uv);

    var rgb = u.base_solid.rgb;
    var a = select(
        select(select(0.68, 0.62, is_light > 0.5), 1.0, backdrop_opaque > 0.5),
        base_a,
        is_solid > 0.5,
    );

    // Desktop Wallpaper Mica layer (beneath Glow/Aurora/Beam wash and top sheen).
    if is_solid <= 0.5 && mica.a > 0.01 {
        let raw = mica.rgb;
        let lum = dot(raw, vec3<f32>(0.2126, 0.7152, 0.0722));
        if is_light > 0.5 {
            let sat = clamp(mix(vec3<f32>(lum), raw, 1.28), vec3<f32>(0.0), vec3<f32>(1.0));
            let lifted = clamp(mix(sat, vec3<f32>(0.97, 0.98, 1.0), 0.35), vec3<f32>(0.0), vec3<f32>(1.0));
            let mica_w = select(0.16, 0.26, backdrop_opaque > 0.5);
            rgb = mix(rgb, lifted, mica_w * mica.a);
        } else {
            let sat = clamp(mix(vec3<f32>(lum), raw, 1.38), vec3<f32>(0.0), vec3<f32>(1.0));
            let target_lum = mix(0.14, 0.30, smoothstep(0.02, 0.85, lum));
            let scale = min(target_lum / max(lum, 0.04), 2.4);
            let toned = clamp(sat * scale, vec3<f32>(0.0), vec3<f32>(0.44));
            let mica_w = select(0.14, 0.22, backdrop_opaque > 0.5);
            rgb = mix(rgb, toned, mica_w * mica.a);
        }
    }

    if vivid > 0.001 {
        let ca = cos(ang);
        let sa = sin(ang);
        var w1 = 0.0;
        var w2 = 0.0;
        var w3 = 0.0;

        if style < 0.5 {
            let o1 = vec2<f32>(
                0.5 + 0.42 * ca + drift * 0.14 * sin(t * 0.65),
                0.5 + 0.42 * sa + drift * 0.12 * cos(t * 0.52),
            );
            let o2 = vec2<f32>(
                0.5 - 0.44 * ca + drift * 0.15 * cos(t * 0.48 + 1.4),
                0.5 - 0.44 * sa + drift * 0.13 * sin(t * 0.61 + 0.8),
            );
            let o3 = vec2<f32>(
                0.5 - 0.32 * sa + drift * 0.16 * sin(t * 0.41 + 2.6),
                0.5 + 0.32 * ca + drift * 0.14 * cos(t * 0.57 + 2.1),
            );
            let d1 = (uv - o1) * vec2<f32>(1.15, 0.95);
            let d2 = (uv - o2) * vec2<f32>(1.10, 0.95);
            let d3 = (uv - o3) * vec2<f32>(1.25, 1.05);
            w1 = exp(-dot(d1, d1) * 3.1);
            w2 = exp(-dot(d2, d2) * 3.4);
            w3 = exp(-dot(d3, d3) * 4.2) * 0.75;
        } else if style < 1.5 {
            let d = uv - vec2<f32>(0.5);
            let rx = d.x * ca + d.y * sa;
            let ry = -d.x * sa + d.y * ca;
            let wave1 = sin(rx * 3.2 + t * 0.85) * 0.16 + cos(rx * 5.1 - t * 0.55) * 0.07;
            let wave2 = cos(rx * 2.7 - t * 0.65 + 1.2) * 0.18;
            let b1 = exp(-sq((ry + 0.12 - wave1) * 3.1));
            let b2 = exp(-sq((ry - 0.18 - wave2) * 3.3));
            let along = saturate(rx + 0.55);
            w1 = b1 * (1.0 - along * 0.55);
            w2 = b2 * (0.45 + along * 0.55);
            w3 = (b1 * b2) * 1.2 + exp(-sq((ry - 0.02 + wave1 * 0.5) * 2.6)) * 0.45;
        } else {
            let d = uv - vec2<f32>(0.5);
            let rx = d.x * ca + d.y * sa + 0.5;
            let ry = -d.x * sa + d.y * ca;
            let sway = drift * sin(t * 0.55) * 0.08;
            let ray = saturate(rx + sway);
            w1 = pow(ray, 1.55) * 0.95;
            w2 = pow(1.0 - ray, 1.7) * 0.72;
            w3 = exp(-sq((ry - sway * 1.4) * 2.5)) * sin(ray * 3.14159265) * 0.55;
        }

        let w_sum = w1 + w2 + w3;
        if w_sum > 0.001 {
            let inv_w = 1.0 / max(1.0, w_sum);
            let g = (u.c1_alpha.rgb * w1 + u.c2_boost.rgb * w2 + u.c3_vivid.rgb * w3) * inv_w;
            let mix_a = min(0.82, min(1.0, w_sum) * glow_boost);
            if is_solid > 0.5 {
                rgb = mix(u.base_solid.rgb, g, mix_a);
                a = 1.0;
            } else {
                // Keep ambient Glow/Aurora/Beam color saturation rich over the
                // Mica/Acrylic sheet; Pure Mica stays opaque (1.0) inside the
                // rounded mask while Acrylic gently lifts opacity where luminous.
                rgb = mix(rgb, g, mix_a);
                if backdrop_opaque > 0.5 {
                    a = 1.0;
                } else {
                    let max_a = select(0.74, 0.68, is_light > 0.5);
                    a = min(max_a, a + mix_a * 0.05);
                }
            }
        }
    }

    // Subtle overhead ambient lighting gradient on frosted glass panels.
    if is_solid <= 0.5 {
        let top_sheen = (1.0 - smoothstep(0.0, 0.36, uv.y)) * select(0.018, 0.024, is_light > 0.5);
        rgb = clamp(rgb + vec3<f32>(top_sheen), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    // Interleaved gradient noise dithering (zero 8-bit banding + tactile frosted micro-grain).
    let noise = fract(52.9829189 * fract(0.06711056 * i.pos.x + 0.00583715 * i.pos.y));
    let grain_amp = select(0.475 / 255.0, 0.010, is_solid <= 0.5);
    let dither = (noise * 2.0 - 1.0) * grain_amp;
    var out_rgb: vec3<f32>;
    if u.target_info.y > 0.5 {
        out_rgb = clamp(rgb * a + dither * a, vec3<f32>(0.0), vec3<f32>(a));
    } else {
        out_rgb = clamp(rgb + dither, vec3<f32>(0.0), vec3<f32>(1.0));
    }

    if u.target_info.x > 0.5 {
        out_rgb = srgb_to_linear(out_rgb);
    }

    return vec4<f32>(out_rgb, a);
}

fn rounded_rect_sdf(pos: vec2<f32>, size: vec2<f32>, radius: f32) -> f32 {
    let half = size * 0.5;
    let r = min(max(radius, 0.0), min(half.x, half.y));
    let q = abs(pos - half) - (half - vec2<f32>(r));
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

@fragment
fn fs_window_rim(i: VsOut) -> @location(0) vec4<f32> {
    if u.rect_info.w > 0.5 {
        discard;
    }
    let sdf = rounded_rect_sdf(i.pos.xy, u.rect_info.xy, u.rect_info.z);
    let w = max(1.0, u.target_info.w * 0.75);
    if sdf > 0.75 || sdf < -(2.0 * w + 0.75) {
        discard;
    }

    let is_light = u.target_info.z > 0.5;

    // Outer 1px machined hairline framing the exact SDF contour.
    let outer_band = smoothstep(-w - 0.5, -w + 0.5, sdf) * smoothstep(0.5, -0.5, sdf);
    let outer_a = outer_band * select(0.55, 0.20, is_light);

    // Inner 1px Apple specular catchlight: brightest along top edge, tapering down sides/bottom.
    let inner_band = smoothstep(-2.0 * w - 0.5, -2.0 * w + 0.5, sdf) * smoothstep(-w + 0.5, -w - 0.5, sdf);
    let top_fade = mix(1.0, 0.48, smoothstep(0.0, 0.28, i.uv.y));
    let vert_fade = mix(top_fade, 0.26, smoothstep(0.72, 1.0, i.uv.y));
    let inner_a = inner_band * select(0.20, 0.85, is_light) * vert_fade;

    let out_a = clamp(outer_a + inner_a * (1.0 - outer_a), 0.0, 1.0);
    if out_a < 1e-4 {
        discard;
    }
    // Outer ring is black (0,0,0), inner ring is pure white (1,1,1).
    let straight_rgb = vec3<f32>((inner_a * (1.0 - outer_a)) / out_a);
    var out_rgb = straight_rgb;
    if u.target_info.x > 0.5 {
        out_rgb = srgb_to_linear(out_rgb);
    }
    if u.target_info.y > 0.5 {
        out_rgb = out_rgb * out_a;
    }
    return vec4<f32>(out_rgb, out_a);
}

@fragment
fn fs_corner_mask(i: VsOut) -> @location(0) vec4<f32> {
    if u.rect_info.z <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let sdf = rounded_rect_sdf(i.pos.xy, u.rect_info.xy, u.rect_info.z);
    let mask = smoothstep(0.5, -0.5, sdf);
    return vec4<f32>(0.0, 0.0, 0.0, mask);
}
