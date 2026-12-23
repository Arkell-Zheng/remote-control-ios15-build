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
