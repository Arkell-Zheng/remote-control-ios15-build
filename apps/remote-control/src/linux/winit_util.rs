//! Shared winit / wgpu / CJK font helpers for the Linux lobby and viewer windows.

use std::{path::PathBuf, sync::Arc};

use anyhow::{Context, Result, anyhow};
use egui_wgpu::wgpu;
use winit::{
    event_loop::OwnedDisplayHandle,
    keyboard::KeyCode,
    window::{ResizeDirection, Theme, Window},
};

use crate::theme;

const RESIZE_BORDER_PT: f64 = 6.0;
const TOUCH_RESIZE_BORDER_PT: f64 = 20.0;

pub(crate) fn winit_theme() -> Theme {
    if theme::light() { Theme::Light } else { Theme::Dark }
}

pub(crate) fn resize_edge(pos: (f64, f64), size: (u32, u32), scale: f64) -> Option<ResizeDirection> {
    resize_edge_with_border(pos, size, scale, RESIZE_BORDER_PT)
}

pub(crate) fn touch_resize_edge(pos: (f64, f64), size: (u32, u32), scale: f64) -> Option<ResizeDirection> {
    resize_edge_with_border(pos, size, scale, TOUCH_RESIZE_BORDER_PT)
}

fn resize_edge_with_border(
    pos: (f64, f64),
    size: (u32, u32),
    scale: f64,
    border_pt: f64,
) -> Option<ResizeDirection> {
    let border = border_pt * scale;
    let (w, h) = (size.0 as f64, size.1 as f64);
    let left = pos.0 < border;
    let right = pos.0 >= w - border;
    let top = pos.1 < border;
    let bottom = pos.1 >= h - border;
    Some(match (left, right, top, bottom) {
        (true, _, true, _) => ResizeDirection::NorthWest,
        (_, true, true, _) => ResizeDirection::NorthEast,
        (true, _, _, true) => ResizeDirection::SouthWest,
        (_, true, _, true) => ResizeDirection::SouthEast,
        (true, _, _, _) => ResizeDirection::West,
        (_, true, _, _) => ResizeDirection::East,
        (_, _, true, _) => ResizeDirection::North,
        (_, _, _, true) => ResizeDirection::South,
        _ => return None,
    })
}

pub(crate) fn resize_cursor(dir: ResizeDirection) -> egui::CursorIcon {
    match dir {
        ResizeDirection::North | ResizeDirection::South => egui::CursorIcon::ResizeVertical,
        ResizeDirection::East | ResizeDirection::West => egui::CursorIcon::ResizeHorizontal,
        ResizeDirection::NorthWest | ResizeDirection::SouthEast => egui::CursorIcon::ResizeNwSe,
        ResizeDirection::NorthEast | ResizeDirection::SouthWest => egui::CursorIcon::ResizeNeSw,
    }
}

/// Releases stale primary pointer button state in egui after a Wayland compositor
/// grab (`xdg_toplevel._move` / `resize`) or `TouchPhase::Cancelled`, because
/// `egui-winit` only emits `Event::PointerGone` on touch cancellation.
///
/// Emits an offscreen `PointerMoved` before `PointerButton(Primary, false)` so
/// egui marks `has_moved_too_much_for_a_click` and does not fire a spurious click.
pub(crate) fn release_stale_primary_pointer(egui_state: &mut egui_winit::State) {
    let offscreen = egui::pos2(-1.0e6, -1.0e6);
    let events = &mut egui_state.egui_input_mut().events;
    events.push(egui::Event::PointerMoved(offscreen));
    events.push(egui::Event::PointerButton {
        pos: offscreen,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    events.push(egui::Event::PointerGone);
}

pub(crate) fn keycode_to_vk(code: KeyCode) -> Option<u8> {
    Some(match code {
        KeyCode::KeyA => b'A', KeyCode::KeyB => b'B', KeyCode::KeyC => b'C', KeyCode::KeyD => b'D',
        KeyCode::KeyE => b'E', KeyCode::KeyF => b'F', KeyCode::KeyG => b'G', KeyCode::KeyH => b'H',
        KeyCode::KeyI => b'I', KeyCode::KeyJ => b'J', KeyCode::KeyK => b'K', KeyCode::KeyL => b'L',
        KeyCode::KeyM => b'M', KeyCode::KeyN => b'N', KeyCode::KeyO => b'O', KeyCode::KeyP => b'P',
        KeyCode::KeyQ => b'Q', KeyCode::KeyR => b'R', KeyCode::KeyS => b'S', KeyCode::KeyT => b'T',
        KeyCode::KeyU => b'U', KeyCode::KeyV => b'V', KeyCode::KeyW => b'W', KeyCode::KeyX => b'X',
        KeyCode::KeyY => b'Y', KeyCode::KeyZ => b'Z',
        KeyCode::Digit0 => b'0', KeyCode::Digit1 => b'1', KeyCode::Digit2 => b'2', KeyCode::Digit3 => b'3',
        KeyCode::Digit4 => b'4', KeyCode::Digit5 => b'5', KeyCode::Digit6 => b'6', KeyCode::Digit7 => b'7',
        KeyCode::Digit8 => b'8', KeyCode::Digit9 => b'9',
        KeyCode::F1 => 0x70, KeyCode::F2 => 0x71, KeyCode::F3 => 0x72, KeyCode::F4 => 0x73,
        KeyCode::F5 => 0x74, KeyCode::F6 => 0x75, KeyCode::F7 => 0x76, KeyCode::F8 => 0x77,
        KeyCode::F9 => 0x78, KeyCode::F10 => 0x79, KeyCode::F11 => 0x7A, KeyCode::F12 => 0x7B,
        KeyCode::F13 => 0x7C, KeyCode::F14 => 0x7D, KeyCode::F15 => 0x7E, KeyCode::F16 => 0x7F,
        KeyCode::F17 => 0x80, KeyCode::F18 => 0x81, KeyCode::F19 => 0x82, KeyCode::F20 => 0x83,
        KeyCode::F21 => 0x84, KeyCode::F22 => 0x85, KeyCode::F23 => 0x86, KeyCode::F24 => 0x87,
        KeyCode::Backspace => 0x08, KeyCode::Tab => 0x09, KeyCode::Enter | KeyCode::NumpadEnter => 0x0D,
        KeyCode::Pause => 0x13, KeyCode::Escape => 0x1B, KeyCode::Space => 0x20,
        KeyCode::PageUp => 0x21, KeyCode::PageDown => 0x22, KeyCode::End => 0x23, KeyCode::Home => 0x24,
        KeyCode::ArrowLeft => 0x25, KeyCode::ArrowUp => 0x26, KeyCode::ArrowRight => 0x27, KeyCode::ArrowDown => 0x28,
        KeyCode::Insert => 0x2D, KeyCode::Delete => 0x2E,
        KeyCode::Numpad0 => 0x60, KeyCode::Numpad1 => 0x61, KeyCode::Numpad2 => 0x62, KeyCode::Numpad3 => 0x63,
        KeyCode::Numpad4 => 0x64, KeyCode::Numpad5 => 0x65, KeyCode::Numpad6 => 0x66, KeyCode::Numpad7 => 0x67,
        KeyCode::Numpad8 => 0x68, KeyCode::Numpad9 => 0x69,
        KeyCode::NumpadMultiply => 0x6A, KeyCode::NumpadAdd => 0x6B, KeyCode::NumpadSubtract => 0x6D,
        KeyCode::NumpadDecimal => 0x6E, KeyCode::NumpadDivide => 0x6F,
        KeyCode::Semicolon => 0xBA, KeyCode::Equal => 0xBB, KeyCode::Comma => 0xBC, KeyCode::Minus => 0xBD,
        KeyCode::Period => 0xBE, KeyCode::Slash => 0xBF, KeyCode::Backquote => 0xC0,
        KeyCode::BracketLeft => 0xDB, KeyCode::Backslash => 0xDC, KeyCode::BracketRight => 0xDD, KeyCode::Quote => 0xDE,
        KeyCode::IntlBackslash => 0xE2,
        _ => return None,
    })
}

pub(crate) struct WgpuInit {
    pub surface: wgpu::Surface<'static>,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub format: wgpu::TextureFormat,
    pub caps: wgpu::SurfaceCapabilities,
    pub fallback: bool,
}

fn gpu_candidates() -> Vec<(wgpu::Backends, bool)> {
    use wgpu::Backends as B;
    match wgpu::Backends::from_env().filter(|b| !b.is_empty()) {
        Some(backends) => vec![(backends, false)],
        None => vec![
            (B::VULKAN, false),
            (B::GL, false),
            (B::VULKAN | B::GL, true),
        ],
    }
}

pub(crate) fn init_wgpu(
    display: OwnedDisplayHandle,
    window: &Arc<Window>,
    power: wgpu::PowerPreference,
    mut configure: impl FnMut(&WgpuInit) -> Result<wgpu::SurfaceConfiguration>,
) -> Result<(WgpuInit, wgpu::SurfaceConfiguration)> {
    let mut errs = Vec::new();
    for (backends, fallback) in gpu_candidates() {
        let attempt = (|| -> Result<(WgpuInit, wgpu::SurfaceConfiguration)> {
            let mut desc = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display.clone()));
            desc.backends = backends;
            let instance = wgpu::Instance::new(desc);
            let surface = instance.create_surface(window.clone()).context("create_surface")?;
            let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: power,
                force_fallback_adapter: fallback,
                compatible_surface: Some(&surface),
            }))
            .context("request_adapter")?;
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                    .context("request_device")?;
            let caps = surface.get_capabilities(&adapter);
            // Prefer standard 8-bit formats (no optional wgpu device features required;
            // Wayland compositors with wide-color/HDR can list Rgba16Unorm first, which
            // would require TEXTURE_FORMAT_16BIT_NORM).
            const PREFERRED: &[wgpu::TextureFormat] = &[
                wgpu::TextureFormat::Bgra8Unorm,
                wgpu::TextureFormat::Rgba8Unorm,
                wgpu::TextureFormat::Bgra8UnormSrgb,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureFormat::Rgb10a2Unorm,
            ];
            let format = PREFERRED
                .iter()
                .copied()
                .find(|f| caps.formats.contains(f))
                .or_else(|| caps.formats.first().copied())
                .context("surface has no supported formats")?;
            let init = WgpuInit { surface, adapter, device, queue, format, caps, fallback };
            let config = configure(&init)?;
            Ok((init, config))
        })();
        match attempt {
            Ok(pair) => return Ok(pair),
            Err(e) => errs.push(format!("{backends:?} fallback={fallback}: {e:#}")),
        }
    }
    Err(anyhow!("GPU initialization failed: {}", errs.join("; ")))
}

/// Whether the configured surface composites with alpha transparency.
///
/// `wgpu-hal`'s GLES backend currently hardcodes `CompositeAlphaMode::Opaque`
/// even though its EGL config requests 8-bit alpha and Wayland composites the
/// surface as premultiplied alpha when `with_transparent(true)` is set.
pub(crate) fn surface_transparent(
    backend: wgpu::Backend,
    alpha_mode: wgpu::CompositeAlphaMode,
) -> bool {
    matches!(
        alpha_mode,
        wgpu::CompositeAlphaMode::PreMultiplied
            | wgpu::CompositeAlphaMode::PostMultiplied
            | wgpu::CompositeAlphaMode::Inherit
    ) || backend == wgpu::Backend::Gl
}

fn read_font_file(path: PathBuf, index: u32) -> Option<egui::FontData> {
    let data = std::fs::read(path).ok()?;
    if data.len() < 12 || !matches!(data.get(..4), Some(b"\x00\x01\x00\x00" | b"OTTO" | b"true" | b"ttcf")) {
        return None;
    }
    let faces = if data.starts_with(b"ttcf") {
        u32::from_be_bytes(data[8..12].try_into().ok()?)
    } else {
        1
    };
    if index >= faces {
        return None;
    }
    let mut fd = egui::FontData::from_owned(data);
    fd.index = index;
    Some(fd)
}

pub(crate) fn match_font(pattern: &str) -> Option<egui::FontData> {
    let out = std::process::Command::new("fc-match")
        .args(["-f", "%{file}\t%{index}", pattern])
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let s = std::str::from_utf8(&out.stdout).ok()?.trim_end_matches(['\r', '\n']);
    let (file, idx) = s.split_once('\t')?;
    let path = PathBuf::from(file);
    if !path.is_absolute() {
        return None;
    }
    read_font_file(path, idx.parse::<u32>().ok()?)
}

pub(crate) fn load_cjk_font() -> Option<egui::FontData> {
    const FALLBACK: &[&str] = &[
        "/usr/share/fonts/opentype/source-han-sans/SourceHanSansCN-Regular.otf",
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
    ];
    match_font(":lang=zh-cn").or_else(|| {
        FALLBACK.iter().find_map(|p| read_font_file(PathBuf::from(p), 0))
    })
}
