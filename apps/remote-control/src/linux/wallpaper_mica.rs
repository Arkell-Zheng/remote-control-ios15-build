//! Zero-dependency desktop wallpaper sampler for Linux lobby Mica tinting.
//! Reads the active GNOME or KDE wallpaper path, decodes and downscales it to a
//! small RGBA8 texture (via `libgdk_pixbuf-2.0.so.0` when available, with a
//! built-in `png` crate fallback), and applies a 3-pass separable box blur so
//! the shader blends silky wallpaper color clouds without sharp edges.

use std::{
    ffi::{CString, OsString, c_char, c_int, c_void},
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

const MICA_W: u32 = 192;
const MICA_H: u32 = 108;
const BLUR_RADIUS: usize = 22;
const BLUR_PASSES: usize = 3;

/// Resolve the active desktop wallpaper file path for the requested theme mode.
pub(super) fn resolve_path(light: bool) -> Option<PathBuf> {
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    for name in desktop.split(':') {
        if name.eq_ignore_ascii_case("kde") || name.eq_ignore_ascii_case("plasma") {
            return kde_wallpaper().or_else(|| gnome_wallpaper(light));
        }
        if name.eq_ignore_ascii_case("gnome") {
            break;
        }
    }
    gnome_wallpaper(light).or_else(kde_wallpaper)
}

/// Load, downscale, and Mica-blur a resolved wallpaper file into RGBA8 pixels.
pub(super) fn load_path(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let (w, h, mut rgba) = decode_gdk_pixbuf(path, MICA_W, MICA_H)
        .or_else(|| decode_png_downscaled(path, MICA_W, MICA_H))?;
    if w == 0 || h == 0 || rgba.len() != (w as usize) * (h as usize) * 4 {
        return None;
    }
    box_blur_3pass(&mut rgba, w as usize, h as usize, BLUR_RADIUS);
    Some((w, h, rgba))
}

fn gnome_wallpaper(light: bool) -> Option<PathBuf> {
    let keys = if light {
        ["picture-uri", "picture-uri-dark"]
    } else {
        ["picture-uri-dark", "picture-uri"]
    };
    for key in keys {
        let Ok(out) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.background", key])
            .output()
        else {
            return None;
        };
        if !out.status.success() {
            continue;
        }
        if let Ok(raw) = std::str::from_utf8(&out.stdout)
            && let Some(path) = parse_wallpaper_uri(raw)
            && path.is_file()
        {
            return Some(path);
        }
    }
    None
}

fn kde_wallpaper() -> Option<PathBuf> {
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    let text = std::fs::read_to_string(config_dir.join("plasma-org.kde.plasma.desktop-appletsrc")).ok()?;
    for line in text.lines() {
        if let Some(val) = line.trim().strip_prefix("Image=")
            && let Some(path) = parse_wallpaper_uri(val)
            && path.is_file()
        {
            return Some(path);
        }
    }
    None
}

fn parse_wallpaper_uri(raw: &str) -> Option<PathBuf> {
    let s = raw.trim().trim_matches(|c| c == '\'' || c == '"').trim();
    if s.is_empty() {
        return None;
    }
    let decoded = if let Some(rest) = s.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        percent_decode(rest)
    } else {
        s.as_bytes().to_vec()
    };
    if decoded.is_empty() {
        return None;
    }
    Some(PathBuf::from(OsString::from_vec(decoded)))
}

fn percent_decode(s: &str) -> Vec<u8> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

struct GdkPixbufApi {
    new_from_file_at_scale: unsafe extern "C" fn(
        filename: *const c_char,
        width: c_int,
        height: c_int,
        preserve_aspect_ratio: c_int,
        error: *mut *mut c_void,
    ) -> *mut c_void,
    get_width: unsafe extern "C" fn(*const c_void) -> c_int,
    get_height: unsafe extern "C" fn(*const c_void) -> c_int,
    get_rowstride: unsafe extern "C" fn(*const c_void) -> c_int,
    get_n_channels: unsafe extern "C" fn(*const c_void) -> c_int,
    get_bits_per_sample: unsafe extern "C" fn(*const c_void) -> c_int,
    get_pixels: unsafe extern "C" fn(*const c_void) -> *const u8,
    unref: unsafe extern "C" fn(*mut c_void),
}

fn gdk_pixbuf_api() -> Option<&'static GdkPixbufApi> {
    static API: OnceLock<Option<GdkPixbufApi>> = OnceLock::new();
    API.get_or_init(|| unsafe {
        let handle = libc::dlopen(
            c"libgdk_pixbuf-2.0.so.0".as_ptr(),
            libc::RTLD_LAZY | libc::RTLD_LOCAL,
        );
        if handle.is_null() {
            return None;
        }
        macro_rules! sym {
            ($name:literal) => {{
                let ptr = libc::dlsym(handle, $name.as_ptr());
                if ptr.is_null() {
                    return None;
                }
                std::mem::transmute(ptr)
            }};
        }
        Some(GdkPixbufApi {
            new_from_file_at_scale: sym!(c"gdk_pixbuf_new_from_file_at_scale"),
            get_width: sym!(c"gdk_pixbuf_get_width"),
            get_height: sym!(c"gdk_pixbuf_get_height"),
            get_rowstride: sym!(c"gdk_pixbuf_get_rowstride"),
            get_n_channels: sym!(c"gdk_pixbuf_get_n_channels"),
            get_bits_per_sample: sym!(c"gdk_pixbuf_get_bits_per_sample"),
            get_pixels: sym!(c"gdk_pixbuf_get_pixels"),
            unref: sym!(c"g_object_unref"),
        })
    })
    .as_ref()
}

fn decode_gdk_pixbuf(path: &Path, dst_w: u32, dst_h: u32) -> Option<(u32, u32, Vec<u8>)> {
    let api = gdk_pixbuf_api()?;
    let cpath = CString::new(path.as_os_str().as_bytes()).ok()?;
    unsafe {
        let pb = (api.new_from_file_at_scale)(
            cpath.as_ptr(),
            dst_w as c_int,
            dst_h as c_int,
            0,
            std::ptr::null_mut(),
        );
        if pb.is_null() {
            return None;
        }
        let w = (api.get_width)(pb);
        let h = (api.get_height)(pb);
        let rowstride = (api.get_rowstride)(pb);
        let n_ch = (api.get_n_channels)(pb);
        let bps = (api.get_bits_per_sample)(pb);
        let pixels = (api.get_pixels)(pb);
        let result = if w > 0
            && h > 0
            && bps == 8
            && (n_ch == 3 || n_ch == 4)
            && !pixels.is_null()
            && rowstride >= w * n_ch
        {
            let (wu, hu, rs, ch) = (w as usize, h as usize, rowstride as usize, n_ch as usize);
            let mut rgba = Vec::with_capacity(wu * hu * 4);
            for y in 0..hu {
                let row = std::slice::from_raw_parts(pixels.add(y * rs), wu * ch);
                for px in row.chunks_exact(ch) {
                    rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
                }
            }
            Some((w as u32, h as u32, rgba))
        } else {
            None
        };
        (api.unref)(pb);
        result
    }
}

fn decode_png_downscaled(path: &Path, dst_w: u32, dst_h: u32) -> Option<(u32, u32, Vec<u8>)> {
    let file = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let mut dec = png::Decoder::new(file);
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().ok()?;
    let info = reader.info();
    let (sw, sh) = info.frame_control.map_or(info.size(), |f| (f.width, f.height));
    // next_row returns one pass row (not a deinterlaced scanline) for Adam7 PNGs.
    // Each tuple is the first x/y and x/y stride of one pass.
    let passes: &[(u32, u32, u32, u32)] = if info.interlaced {
        &[(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4),
          (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)]
    } else {
        &[(0, 0, 1, 1)]
    };
    let channels = reader.output_color_type().0.samples();
    let mut out = vec![255; dst_w as usize * dst_h as usize * 4];
    for &(x0, y0, x_step, y_step) in passes {
        if x0 >= sw {
            continue;
        }
        for sy in (y0..sh).step_by(y_step as usize) {
            let row = reader.next_row().ok()??;
            // Destination rows whose nearest-neighbour source row is sy.
            let first_dy = |y: u32| (u64::from(y) * u64::from(dst_h)).div_ceil(u64::from(sh)) as usize;
            for dy in first_dy(sy)..first_dy(sy + 1) {
                for dx in 0..dst_w {
                    let sx = (u64::from(dx) * u64::from(sw) / u64::from(dst_w)) as u32;
                    if sx < x0 || !(sx - x0).is_multiple_of(x_step) {
                        continue;
                    }
                    let i = ((sx - x0) / x_step) as usize * channels;
                    let o = (dy * dst_w as usize + dx as usize) * 4;
                    if channels < 3 {
                        out[o..o + 3].fill(row.data()[i]);
                    } else {
                        out[o..o + 3].copy_from_slice(&row.data()[i..i + 3]);
                    }
                }
            }
        }
    }
    reader.next_row().ok()?; // Finish this frame, including its final compressed data.
    Some((dst_w, dst_h, out))
}

fn box_blur_3pass(rgba: &mut [u8], w: usize, h: usize, radius: usize) {
    if w == 0 || h == 0 || radius == 0 {
        return;
    }
    let mut tmp = vec![0u8; rgba.len()];
    let win = (radius * 2 + 1) as u32;
    let half = win / 2;

    for _ in 0..BLUR_PASSES {
        // Horizontal pass: rgba -> tmp
        for y in 0..h {
            let row = y * w;
            let mut sr = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            for i in -(radius as isize)..=(radius as isize) {
                let sx = i.clamp(0, (w - 1) as isize) as usize;
                let p = (row + sx) * 4;
                sr += rgba[p] as u32;
                sg += rgba[p + 1] as u32;
                sb += rgba[p + 2] as u32;
            }
            for x in 0..w {
                let dst = (row + x) * 4;
                tmp[dst] = ((sr + half) / win) as u8;
                tmp[dst + 1] = ((sg + half) / win) as u8;
                tmp[dst + 2] = ((sb + half) / win) as u8;
                tmp[dst + 3] = 255;
                let add_p = (row + (x + radius + 1).min(w - 1)) * 4;
                let sub_p = (row + x.saturating_sub(radius)) * 4;
                sr = sr + rgba[add_p] as u32 - rgba[sub_p] as u32;
                sg = sg + rgba[add_p + 1] as u32 - rgba[sub_p + 1] as u32;
                sb = sb + rgba[add_p + 2] as u32 - rgba[sub_p + 2] as u32;
            }
        }
        // Vertical pass: tmp -> rgba
        for x in 0..w {
            let mut sr = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            for i in -(radius as isize)..=(radius as isize) {
                let sy = i.clamp(0, (h - 1) as isize) as usize;
                let p = (sy * w + x) * 4;
                sr += tmp[p] as u32;
                sg += tmp[p + 1] as u32;
                sb += tmp[p + 2] as u32;
            }
            for y in 0..h {
                let dst = (y * w + x) * 4;
                rgba[dst] = ((sr + half) / win) as u8;
                rgba[dst + 1] = ((sg + half) / win) as u8;
                rgba[dst + 2] = ((sb + half) / win) as u8;
                rgba[dst + 3] = 255;
                let add_p = ((y + radius + 1).min(h - 1) * w + x) * 4;
                let sub_p = (y.saturating_sub(radius) * w + x) * 4;
                sr = sr + tmp[add_p] as u32 - tmp[sub_p] as u32;
                sg = sg + tmp[add_p + 1] as u32 - tmp[sub_p + 1] as u32;
                sb = sb + tmp[add_p + 2] as u32 - tmp[sub_p + 2] as u32;
            }
        }
    }
}
