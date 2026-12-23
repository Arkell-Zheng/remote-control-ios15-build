//! Cross-platform client/host wire schema and output formatting for the remote
//! GUI agent (`What::Gui` over `rc/term/1`).

use serde::{Deserialize, Serialize};

/// JSON request sent inside `term::Open::text` when `what == What::Gui`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum GuiReq {
    Windows {
        #[serde(default)]
        filter: String,
        /// Optional wait timeout in ms: polls every 100ms until a matching window appears.
        #[serde(default)]
        wait_ms: u32,
    },
    Shot {
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        monitor: Option<u8>,
        #[serde(default)]
        region: Option<[i32; 4]>,
        #[serde(default = "default_max_width")]
        max_width: u32,
        #[serde(default)]
        vdisplay: bool,
        /// Output image format: `"jpg"` (default, fast & small) or `"png"`.
        #[serde(default = "default_shot_format")]
        format: String,
        /// JPEG quality 1..=100 (default 82).
        #[serde(default = "default_jpg_quality")]
        quality: u8,
    },
    UiTree {
        hwnd: u64,
        #[serde(default = "default_max_depth")]
        max_depth: usize,
        #[serde(default = "default_max_nodes")]
        max_nodes: usize,
    },
    UiInvoke {
        hwnd: u64,
        #[serde(default)]
        name: String,
        #[serde(default)]
        auto_id: String,
        #[serde(default)]
        control_type: String,
    },
    UiSetValue {
        hwnd: u64,
        #[serde(default)]
        name: String,
        #[serde(default)]
        auto_id: String,
        value: String,
    },
    UiClick {
        x: i32,
        y: i32,
        #[serde(default)]
        button: u8,
        #[serde(default)]
        double: bool,
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        bg: bool,
        #[serde(default)]
        vdisplay: bool,
    },
    UiType {
        text: String,
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        enter: bool,
        #[serde(default)]
        vdisplay: bool,
        /// Force raw Unicode key events instead of fast clipboard paste for long text.
        #[serde(default)]
        raw_keys: bool,
    },
    UiKey {
        combo: String,
        #[serde(default)]
        hwnd: u64,
        #[serde(default)]
        vdisplay: bool,
    },
    UiScroll {
        x: i32,
        y: i32,
        delta: i16,
        #[serde(default)]
        horizontal: bool,
    },
    UiFocus {
        hwnd: u64,
        #[serde(default)]
        vdisplay: bool,
    },
}

fn default_max_width() -> u32 {
    1280
}
fn default_shot_format() -> String {
    "jpg".to_string()
}
fn default_jpg_quality() -> u8 {
    82
}
fn default_max_depth() -> usize {
    6
}
fn default_max_nodes() -> usize {
    120
}

#[cfg(feature = "desktop")]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub index: u8,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
    pub is_virtual: bool,
    pub slot: u8,
}

#[cfg(feature = "desktop")]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: u64,
    pub title: String,
    pub app_name: String,
    pub monitor: u8,
    pub minimized: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[cfg(feature = "desktop")]
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UiNodeInfo {
    pub id: String,
    pub control_type: String,
    pub name: String,
    pub auto_id: String,
    pub value: String,
    pub rect: [i32; 4],
    pub enabled: bool,
    pub patterns: Vec<String>,
    pub depth: usize,
}

/// Host execution result: JSON metadata + optional image binary payload (for `Shot`).
#[cfg(feature = "desktop")]
pub struct GuiResp {
    pub json: serde_json::Value,
    pub binary: Option<Vec<u8>>,
}

/// Formats `UiTree` JSON response into a compact, token-efficient text tree for CLI output.
pub fn format_ui_tree(val: &serde_json::Value) -> String {
    let Some(nodes) = val.get("nodes").and_then(|v| v.as_array()) else {
        return String::new();
    };
    let mut out = String::new();
    for n in nodes {
        let id = n["id"].as_str().unwrap_or("");
        let ct = n["control_type"].as_str().unwrap_or("");
        let name = n["name"].as_str().unwrap_or("");
        let auto_id = n["auto_id"].as_str().unwrap_or("");
        let value = n["value"].as_str().unwrap_or("");
        let depth = n["depth"].as_u64().unwrap_or(0) as usize;
        let rect = n["rect"].as_array();
        let (x, y, w, h) = rect
            .and_then(|a| {
                Some((
                    a.first()?.as_i64()?,
                    a.get(1)?.as_i64()?,
                    a.get(2)?.as_i64()?,
                    a.get(3)?.as_i64()?,
                ))
            })
            .unwrap_or((0, 0, 0, 0));
        let pats: Vec<&str> = n["patterns"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).collect())
            .unwrap_or_default();
        let indent = "  ".repeat(depth.min(8));
        out.push_str(&format!("{indent}[{id}] {ct}"));
        if !name.is_empty() {
            out.push_str(&format!(" \"{name}\""));
        }
        if !auto_id.is_empty() {
            out.push_str(&format!(" id={auto_id}"));
        }
        if !value.is_empty() {
            out.push_str(&format!(" val=\"{value}\""));
        }
        out.push_str(&format!(" ({x},{y} {w}x{h})"));
        if !pats.is_empty() {
            out.push_str(&format!(" [{}]", pats.join(",")));
        }
        out.push('\n');
    }
    out
}

/// Area-average downscale of BGRA pixels to at most `max_width` pixels wide.
/// Returns `Cow::Borrowed` without copying when no downscaling is needed.
#[cfg(all(feature = "desktop", any(windows, target_os = "linux")))]
pub fn downscale_bgra(bgra: &[u8], sw: u32, sh: u32, max_width: u32) -> (std::borrow::Cow<'_, [u8]>, u32, u32) {
    let (ow, oh) = if max_width > 0 && sw > max_width {
        let h = ((sh as u64 * max_width as u64) / sw as u64).max(1) as u32;
        (max_width, h)
    } else {
        (sw, sh)
    };
    if ow == sw && oh == sh {
        return (std::borrow::Cow::Borrowed(bgra), sw, sh);
    }
    let mut out = vec![0u8; (ow * oh * 4) as usize];
    for y in 0..oh {
        let sy0 = (y as u64 * sh as u64 / oh as u64) as u32;
        let sy1 = (((y + 1) as u64 * sh as u64).div_ceil(oh as u64) as u32).min(sh).max(sy0 + 1);
        for x in 0..ow {
            let sx0 = (x as u64 * sw as u64 / ow as u64) as u32;
            let sx1 = (((x + 1) as u64 * sw as u64).div_ceil(ow as u64) as u32).min(sw).max(sx0 + 1);
            let (mut b_sum, mut g_sum, mut r_sum, mut cnt) = (0u64, 0u64, 0u64, 0u64);
            for sy in sy0..sy1 {
                let row = (sy * sw) as usize;
                for sx in sx0..sx1 {
                    let idx = (row + sx as usize) * 4;
                    b_sum += bgra[idx] as u64;
                    g_sum += bgra[idx + 1] as u64;
                    r_sum += bgra[idx + 2] as u64;
                    cnt += 1;
                }
            }
            let dst = ((y * ow + x) * 4) as usize;
            out[dst] = (b_sum / cnt) as u8;
            out[dst + 1] = (g_sum / cnt) as u8;
            out[dst + 2] = (r_sum / cnt) as u8;
            out[dst + 3] = 255;
        }
    }
    (std::borrow::Cow::Owned(out), ow, oh)
}

/// Encodes BGRA pixels as fast RGB PNG, optionally downscaling to `max_width`.
#[cfg(all(feature = "desktop", any(windows, target_os = "linux")))]
pub fn encode_bgra_png(bgra: &[u8], sw: u32, sh: u32, max_width: u32) -> anyhow::Result<(Vec<u8>, u32, u32)> {
    use anyhow::Context as _;
    let (src, ow, oh) = downscale_bgra(bgra, sw, sh, max_width);
    let mut rgb = vec![0u8; (ow * oh * 3) as usize];
    for i in 0..(ow * oh) as usize {
        rgb[i * 3] = src[i * 4 + 2];
        rgb[i * 3 + 1] = src[i * 4 + 1];
        rgb[i * 3 + 2] = src[i * 4];
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, ow, oh);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut writer = enc.write_header().context("png header")?;
        writer.write_image_data(&rgb).context("png data")?;
    }
    Ok((out, ow, oh))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gui_req_json_round_trip() {
        let req = GuiReq::Shot {
            hwnd: 12345,
            monitor: Some(1),
            region: None,
            max_width: 1280,
            vdisplay: true,
            format: "jpg".into(),
            quality: 82,
        };
        let s = serde_json::to_string(&req).unwrap();
        let back: GuiReq = serde_json::from_str(&s).unwrap();
        assert!(matches!(back, GuiReq::Shot { hwnd: 12345, vdisplay: true, .. }));
    }
}
