// Linux viewer video presentation shader (ported from Windows src/torgb.rs).
//
// Supports NV12 (Y R8Unorm + interleaved UV Rg8Unorm) and I420 (Y/U/V R8Unorm)
// with BT.709 limited/full range, left-sited 4:2:0 chroma, 3-tier scaling
// (1:1 exact, 5-tap Catmull-Rom, 2x2 / 4x4 box supersampling), and single-pass
// premultiplied RGBA hardware cursor overlay compositing.

const FLAG_NV12: u32 = 1u;
const FLAG_FULL_RANGE: u32 = 2u;
const FLAG_CURSOR: u32 = 4u;
const FLAG_SRGB_TARGET: u32 = 8u;

struct VideoUniforms {
    src_px: vec2<f32>,         // visible picture size in source pixels
    inv_tex: vec2<f32>,        // 1.0 / luma texture size
    inv_chroma_tex: vec2<f32>, // 0.5 / chroma texture size (maps luma coords to chroma UV)
    dst_off: vec2<f32>,        // letterboxed video top-left in target pixels
    scale: vec2<f32>,          // source pixels per target pixel (src_px / dst_size)
    dst_size: vec2<f32>,       // letterboxed video size in target pixels
    cursor_rect: vec4<f32>,    // [dst_x, dst_y, dst_w, dst_h] in target pixels
    mode: u32,                 // 0 exact, 1 Catmull-Rom, 2 box 2x2, 3 box 4x4
    flags: u32,                // FLAG_NV12 | FLAG_FULL_RANGE | FLAG_CURSOR | FLAG_SRGB_TARGET
    _pad: vec2<u32>,
};

@group(0) @binding(0) var<uniform> u: VideoUniforms;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var t_y: texture_2d<f32>;
@group(0) @binding(3) var t_u_or_uv: texture_2d<f32>;
@group(0) @binding(4) var t_v: texture_2d<f32>;
@group(0) @binding(5) var t_cursor: texture_2d<f32>;
@group(0) @binding(6) var smp_cursor: sampler;

@vertex
fn vs_main(@builtin(vertex_index) id: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((id << 1u) & 2u), f32(id & 2u));
    return vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

fn to_rgb(yuv: vec3<f32>) -> vec3<f32> {
    var y: f32;
    var cb: f32;
    var cr: f32;
    if (u.flags & FLAG_FULL_RANGE) != 0u {
        y = yuv.x;
        cb = yuv.y - 128.0 / 255.0;
        cr = yuv.z - 128.0 / 255.0;
    } else {
        y = (yuv.x - 16.0 / 255.0) * (255.0 / 219.0);
        cb = (yuv.y - 128.0 / 255.0) * (255.0 / 224.0);
        cr = (yuv.z - 128.0 / 255.0) * (255.0 / 224.0);
    }
    return saturate(vec3<f32>(
        y + 1.5748 * cr,
        y - 0.1873 * cb - 0.4681 * cr,
        y + 1.8556 * cb,
    ));
}

// Keep pixel-center coordinates inside the visible picture so texture padding never bleeds in.
fn inside(p: vec2<f32>, lo: f32) -> vec2<f32> {
    let hi = max(u.src_px - vec2<f32>(lo), vec2<f32>(lo));
    return clamp(p, vec2<f32>(lo), hi);
}

fn luma(p: vec2<f32>) -> f32 {
    return textureSampleLevel(t_y, smp, inside(p, 0.5) * u.inv_tex, 0.0).r;
}

// 4:2:0 left-sited chroma: sample j sits at luma pixel 2j, half a luma pixel left
// of the chroma texel center; shift x by +0.5 before scaling into chroma UV.
fn chroma(p: vec2<f32>) -> vec2<f32> {
    let uv = inside(p + vec2<f32>(0.5, 0.0), 1.0) * u.inv_chroma_tex;
    if (u.flags & FLAG_NV12) != 0u {
        return textureSampleLevel(t_u_or_uv, smp, uv, 0.0).rg;
    }
    let cb = textureSampleLevel(t_u_or_uv, smp, uv, 0.0).r;
    let cr = textureSampleLevel(t_v, smp, uv, 0.0).r;
    return vec2<f32>(cb, cr);
}

fn sample_yuv(p: vec2<f32>) -> vec3<f32> {
    return vec3<f32>(luma(p), chroma(p));
}

// 5-tap Catmull-Rom via hardware bilinear taps (corners omitted).
fn luma_cr(p: vec2<f32>) -> f32 {
    let t1 = floor(p - 0.5) + 0.5;
    let f = p - t1;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let t0 = t1 - 1.0;
    let t12 = t1 + w2 / w12;
    let t3 = t1 + 2.0;

    let wt = w12.x * w0.y;
    let wl = w0.x * w12.y;
    let wm = w12.x * w12.y;
    let wr = w3.x * w12.y;
    let wb = w12.x * w3.y;
    let s = luma(vec2<f32>(t12.x, t0.y)) * wt
          + luma(vec2<f32>(t0.x, t12.y)) * wl
          + luma(t12) * wm
          + luma(vec2<f32>(t3.x, t12.y)) * wr
          + luma(vec2<f32>(t12.x, t3.y)) * wb;
    return s / (wt + wl + wm + wr + wb);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let in_video = pos.x >= u.dst_off.x
        && pos.y >= u.dst_off.y
        && pos.x < u.dst_off.x + u.dst_size.x
        && pos.y < u.dst_off.y + u.dst_size.y;
    if !in_video {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }

    let p = (pos.xy - u.dst_off) * u.scale;
    var yuv: vec3<f32>;
    if u.mode == 0u {
        yuv = sample_yuv(p);
    } else if u.mode == 1u {
        yuv = vec3<f32>(luma_cr(p), chroma(p));
    } else {
        let n = select(4, 2, u.mode == 2u);
        let nf = f32(n);
        var acc = vec3<f32>(0.0);
        for (var j: i32 = 0; j < n; j = j + 1) {
            for (var i: i32 = 0; i < n; i = i + 1) {
                let off = (vec2<f32>(f32(i), f32(j)) + 0.5 - nf * 0.5) / nf * u.scale;
                acc = acc + sample_yuv(p + off);
            }
        }
        yuv = acc / (nf * nf);
    }

    var rgb = to_rgb(yuv);

    if (u.flags & FLAG_CURSOR) != 0u {
        let rel = pos.xy - u.cursor_rect.xy;
        if rel.x >= 0.0 && rel.y >= 0.0 && rel.x < u.cursor_rect.z && rel.y < u.cursor_rect.w {
            let cuv = rel / u.cursor_rect.zw;
            let cur = textureSampleLevel(t_cursor, smp_cursor, cuv, 0.0);
            // Premultiplied RGBA cursor over opaque video RGB.
            rgb = saturate(cur.rgb + rgb * (1.0 - cur.a));
        }
    }

    if (u.flags & FLAG_SRGB_TARGET) != 0u {
        rgb = srgb_to_linear(rgb);
    }

    return vec4<f32>(rgb, 1.0);
}
