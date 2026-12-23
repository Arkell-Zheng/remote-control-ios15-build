//! Linux desktop host `agent_gui` implementation (`What::Gui` over `rc/term/1`).
//!
//! Supports Wayland (GNOME/KDE via pooled RemoteDesktop + ScreenCast portal + EIS + AT-SPI2)
//! and native X11 (RandR + EWMH + GetImage + XTEST + AT-SPI2) with full Windows/macOS
//! wire-protocol parity.

#[path = "atspi.rs"]
mod atspi;

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use x11rb::{
    connection::Connection as _,
    protocol::{
        randr::ConnectionExt as _,
        xproto::{
            AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, ImageFormat, InputFocus,
        },
    },
    rust_connection::RustConnection,
};

use crate::host::Display;
pub use crate::term::{GuiReq, GuiResp, MonitorInfo, WindowInfo};

fn reject_unsupported_flags(vdisplay: bool, bg: bool) -> Result<()> {
    ensure!(!vdisplay, "--vdisplay is not supported on Linux desktop hosts");
    ensure!(!bg, "--bg background click is not supported on Linux desktop hosts");
    Ok(())
}

fn button_to_evdev(button: u8) -> Result<u32> {
    match button {
        0 => Ok(0x110), // BTN_LEFT
        1 => Ok(0x111), // BTN_RIGHT
        2 => Ok(0x112), // BTN_MIDDLE
        other => bail!("unsupported mouse button {other} (expected 0=left, 1=right, 2=middle)"),
    }
}

fn is_printable_ascii(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

fn parse_linux_combo(combo: &str) -> Result<Vec<u32>> {
    let scans = crate::keys::parse_key_combo(combo, false)?;
    let mut codes = Vec::with_capacity(scans.len());
    for scan in scans {
        let code = crate::linux_keys::evdev(scan)
            .with_context(|| format!("unsupported key scan {scan:#06x} in combo `{combo}`"))?;
        codes.push(code);
    }
    Ok(codes)
}

async fn require_unlocked_and_no_prompt() -> Result<()> {
    ensure!(
        !crate::host::is_prompt_active(),
        "a local consent prompt is active; GUI automation is blocked until the user responds"
    );
    let unlocked = crate::wayland::unlocked()
        .await
        .context("cannot verify local desktop lock state")?;
    ensure!(
        unlocked,
        "desktop is locked or inactive; unlock the session before running GUI automation"
    );
    Ok(())
}

fn encode_bgra_image(
    bgra: &[u8],
    sw: u32,
    sh: u32,
    max_width: u32,
    want_jpg: bool,
    quality: u8,
) -> Result<(Vec<u8>, &'static str, u32, u32)> {
    if want_jpg {
        let (src, ow, oh) = crate::term::downscale_bgra(bgra, sw, sh, max_width);
        let mut out = Vec::new();
        let enc = jpeg_encoder::Encoder::new(&mut out, quality.clamp(10, 100));
        enc.encode(
            &src,
            u16::try_from(ow).context("screenshot width exceeds JPEG limit")?,
            u16::try_from(oh).context("screenshot height exceeds JPEG limit")?,
            jpeg_encoder::ColorType::Bgra,
        )
        .context("JPEG encode failed")?;
        Ok((out, "jpg", ow, oh))
    } else {
        let (bytes, ow, oh) = crate::term::encode_bgra_png(bgra, sw, sh, max_width)?;
        Ok((bytes, "png", ow, oh))
    }
}

fn crop_bgra(
    bgra: &[u8],
    stride: usize,
    sw: u32,
    sh: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
) -> Result<Vec<u8>> {
    ensure!(w > 0 && h > 0 && x + w <= sw && y + h <= sh, "crop rect out of bounds");
    let row_bytes = w as usize * 4;
    let mut out = vec![0u8; row_bytes * h as usize];
    for row in 0..h as usize {
        let src_off = (y as usize + row) * stride + x as usize * 4;
        let dst_off = row * row_bytes;
        out[dst_off..dst_off + row_bytes].copy_from_slice(&bgra[src_off..src_off + row_bytes]);
    }
    Ok(out)
}

fn monitor_for_rect(mons: &[MonitorInfo], x: i32, y: i32, w: i32, h: i32) -> u8 {
    let cx = x.saturating_add(w / 2);
    let cy = y.saturating_add(h / 2);
    mons.iter()
        .find(|m| {
            cx >= m.x
                && cy >= m.y
                && cx < m.x.saturating_add(m.width as i32)
                && cy < m.y.saturating_add(m.height as i32)
        })
        .map(|m| m.index)
        .unwrap_or(0)
}

/// Queries GNOME Mutter logical monitors (`x, y, logical_w, logical_h, primary`).
async fn query_mutter_monitors() -> Vec<MonitorInfo> {
    type ModeRow = (
        String,
        i32,
        i32,
        f64,
        f64,
        Vec<f64>,
        HashMap<String, zbus::OwnedVariant>,
    );
    type MonitorRow = (
        (String, String, String, String),
        Vec<ModeRow>,
        HashMap<String, zbus::OwnedVariant>,
    );
    type LogicalRow = (
        i32,
        i32,
        f64,
        u32,
        bool,
        Vec<(String, String, String, String)>,
        HashMap<String, zbus::OwnedVariant>,
    );
    type StateReply = (
        u32,
        Vec<MonitorRow>,
        Vec<LogicalRow>,
        HashMap<String, zbus::OwnedVariant>,
    );

    let res = tokio::time::timeout(Duration::from_secs(1), async {
        let bus = zbus::Connection::session().await?;
        let proxy = zbus::Proxy::new(
            &bus,
            "org.gnome.Mutter.DisplayConfig",
            "/org/gnome/Mutter/DisplayConfig",
            "org.gnome.Mutter.DisplayConfig",
        )
        .await?;
        let (_, monitors, logicals, _): StateReply = proxy.call("GetCurrentState", &()).await?;
        let mut phys_by_conn: HashMap<String, (u32, u32)> = HashMap::new();
        for ((conn, _, _, _), modes, _) in monitors {
            if let Some((_, w, h, _, _, _, _)) = modes.iter().find(|(_, _, _, _, _, _, props)| {
                props
                    .get("is-current")
                    .and_then(|v| bool::try_from(v).ok())
                    .unwrap_or(false)
            }) && *w > 0
                && *h > 0
            {
                phys_by_conn.insert(conn, (*w as u32, *h as u32));
            }
        }
        let mut out = Vec::new();
        for (i, (lx, ly, scale, transform, primary, attached, _)) in logicals.into_iter().enumerate() {
            let conn = attached
                .first()
                .map(|(c, _, _, _)| c.clone())
                .unwrap_or_else(|| format!("Display-{i}"));
            let (pw, ph) = phys_by_conn.get(&conn).copied().unwrap_or((1920, 1080));
            let (rw, rh) = if transform % 2 == 1 { (ph, pw) } else { (pw, ph) };
            let s = if scale > 0.1 { scale } else { 1.0 };
            let lw = ((f64::from(rw) / s).round() as u32).max(1);
            let lh = ((f64::from(rh) / s).round() as u32).max(1);
            out.push(MonitorInfo {
                index: i as u8,
                name: conn,
                x: lx,
                y: ly,
                width: lw,
                height: lh,
                primary,
                is_virtual: false,
                slot: 0,
            });
        }
        Ok::<_, anyhow::Error>(out)
    })
    .await;

    match res {
        Ok(Ok(mons)) => mons,
        _ => Vec::new(),
    }
}

/// Executes one `GuiReq` asynchronously on the Linux desktop host.
pub async fn execute(req: GuiReq) -> Result<GuiResp> {
    match req {
        GuiReq::Windows { filter, wait_ms } => exec_windows(filter, wait_ms).await,
        GuiReq::Shot { hwnd, monitor, region, max_width, vdisplay, format, quality } => {
            reject_unsupported_flags(vdisplay, false)?;
            exec_shot(hwnd, monitor, region, max_width, format, quality).await
        }
        GuiReq::UiTree { hwnd, max_depth, max_nodes } => {
            ensure!(hwnd != 0, "UiTree requires a non-zero --hwnd");
            exec_ui_tree(hwnd, max_depth.clamp(1, 16), max_nodes.clamp(1, 400)).await
        }
        GuiReq::UiInvoke { hwnd, name, auto_id, control_type } => {
            ensure!(hwnd != 0, "UiInvoke requires a non-zero --hwnd");
            exec_ui_invoke(hwnd, name, auto_id, control_type).await
        }
        GuiReq::UiSetValue { hwnd, name, auto_id, value } => {
            ensure!(hwnd != 0, "UiSetValue requires a non-zero --hwnd");
            exec_ui_set_value(hwnd, name, auto_id, value).await
        }
        GuiReq::UiClick { x, y, button, double, hwnd, bg, vdisplay } => {
            reject_unsupported_flags(vdisplay, bg)?;
            let button_code = button_to_evdev(button)?;
            exec_ui_click(x, y, button_code, double, hwnd).await
        }
        GuiReq::UiType { text, hwnd, enter, vdisplay, raw_keys } => {
            reject_unsupported_flags(vdisplay, false)?;
            if raw_keys {
                ensure!(
                    is_printable_ascii(&text),
                    "--raw-keys requires non-empty printable ASCII on Linux (omit --raw-keys to paste UTF-8/multiline text)"
                );
            }
            exec_ui_type(text, hwnd, enter, raw_keys).await
        }
        GuiReq::UiKey { combo, hwnd, vdisplay } => {
            reject_unsupported_flags(vdisplay, false)?;
            let codes = parse_linux_combo(&combo)?;
            exec_ui_key(combo, codes, hwnd).await
        }
        GuiReq::UiScroll { x, y, delta, horizontal } => {
            exec_ui_scroll(x, y, delta, horizontal).await
        }
        GuiReq::UiFocus { hwnd, vdisplay } => {
            reject_unsupported_flags(vdisplay, false)?;
            ensure!(hwnd != 0, "UiFocus requires a non-zero --hwnd");
            exec_ui_focus(hwnd).await
        }
    }
}

async fn exec_windows(filter: String, wait_ms: u32) -> Result<GuiResp> {
    let Ok(backend) = Display::current() else {
        return Ok(GuiResp {
            json: serde_json::json!({ "env": "headless", "monitors": [], "windows": [] }),
            binary: None,
        });
    };
    if !crate::wayland::unlocked().await.unwrap_or(false) {
        return Ok(GuiResp {
            json: serde_json::json!({ "env": "locked", "monitors": [], "windows": [] }),
            binary: None,
        });
    }

    let q = filter.trim().to_ascii_lowercase();
    let deadline = Instant::now() + Duration::from_millis(u64::from(wait_ms.min(30_000)));
    let (mons, wins) = loop {
        let (mons, raw_wins) = match backend {
            Display::Wayland => {
                let mons = query_mutter_monitors().await;
                let wins = match atspi::Client::connect().await {
                    Ok(mut c) => c
                        .list_windows()
                        .await
                        .unwrap_or_default()
                        .into_iter()
                        .map(|w| WindowInfo {
                            hwnd: w.hwnd,
                            title: w.title,
                            app_name: w.app_name,
                            monitor: monitor_for_rect(&mons, w.x, w.y, w.width, w.height),
                            minimized: w.minimized,
                            x: w.x,
                            y: w.y,
                            width: w.width,
                            height: w.height,
                        })
                        .collect(),
                    Err(_) => Vec::new(),
                };
                (mons, wins)
            }
            Display::X11 => {
                tokio::task::spawn_blocking(x11_list_monitors_and_windows).await??
            }
        };
        let filtered: Vec<WindowInfo> = raw_wins
            .into_iter()
            .filter(|w| {
                q.is_empty()
                    || w.title.to_ascii_lowercase().contains(&q)
                    || w.app_name.to_ascii_lowercase().contains(&q)
            })
            .collect();
        if !filtered.is_empty() || Instant::now() >= deadline {
            break (mons, filtered);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    };

    Ok(GuiResp {
        json: serde_json::json!({
            "env": "desktop",
            "monitors": mons,
            "windows": wins,
        }),
        binary: None,
    })
}

async fn exec_shot(
    hwnd: u64,
    monitor: Option<u8>,
    region: Option<[i32; 4]>,
    max_width: u32,
    format: String,
    quality: u8,
) -> Result<GuiResp> {
    let backend = Display::current()?;
    require_unlocked_and_no_prompt().await?;
    let want_jpg = matches!(format.trim().to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "");
    let quality = quality.clamp(10, 100);

    match backend {
        Display::Wayland => {
            #[cfg(not(feature = "wayland-host"))]
            {
                let _ = (hwnd, monitor, region, max_width, want_jpg, quality);
                bail!("Wayland hosting is unavailable in this build");
            }
            #[cfg(feature = "wayland-host")]
            {
                let captured = crate::wayland::portal::agent_grab_frame().await?;
                let (lx, ly, lw, lh) = captured.logical_rect;
                ensure!(lw > 0 && lh > 0, "invalid Wayland logical stream size");

                let target_logical = if hwnd != 0 {
                    let mut client = atspi::Client::connect().await?;
                    let (bus, path) = client.resolve_window(hwnd, None).await?;
                    let [wx, wy, ww, wh] = client.window_rect(&bus, &path).await?;
                    ensure!(ww > 0 && wh > 0, "window 0x{hwnd:x} has empty geometry");
                    (wx, wy, ww, wh)
                } else if let Some([rx, ry, rw, rh]) = region {
                    ensure!(rw > 0 && rh > 0, "invalid region width/height: {rw}x{rh}");
                    (rx, ry, rw, rh)
                } else if let Some(idx) = monitor {
                    let mons = query_mutter_monitors().await;
                    if !mons.is_empty() {
                        let m = mons
                            .get(idx as usize)
                            .with_context(|| format!("monitor index {idx} out of range (0..{})", mons.len()))?;
                        (m.x, m.y, m.width as i32, m.height as i32)
                    } else {
                        ensure!(idx == 0, "monitor index {idx} out of range (0..1)");
                        (lx, ly, lw as i32, lh as i32)
                    }
                } else {
                    (lx, ly, lw as i32, lh as i32)
                };

                // Clamp desired logical rect to the captured stream's logical bounds.
                let x0 = target_logical.0.max(lx);
                let y0 = target_logical.1.max(ly);
                let x1 = target_logical.0.saturating_add(target_logical.2).min(lx.saturating_add(lw as i32));
                let y1 = target_logical.1.saturating_add(target_logical.3).min(ly.saturating_add(lh as i32));
                let clw = (x1 - x0).max(0) as u32;
                let clh = (y1 - y0).max(0) as u32;
                ensure!(clw > 0 && clh > 0, "requested capture rect lies outside the granted Wayland monitor");

                let frame = captured.frame;
                let sx_ratio = f64::from(frame.width) / f64::from(lw);
                let sy_ratio = f64::from(frame.height) / f64::from(lh);
                let px0 = (((x0 - lx) as f64) * sx_ratio).floor().clamp(0.0, f64::from(frame.width - 1)) as u32;
                let py0 = (((y0 - ly) as f64) * sy_ratio).floor().clamp(0.0, f64::from(frame.height - 1)) as u32;
                let pw = ((f64::from(clw) * sx_ratio).round() as u32).clamp(1, frame.width - px0);
                let ph = ((f64::from(clh) * sy_ratio).round() as u32).clamp(1, frame.height - py0);

                let cropped = crop_bgra(&frame.bgra, frame.stride, frame.width, frame.height, px0, py0, pw, ph)?;
                let (img_bytes, actual_fmt, ow, oh) =
                    encode_bgra_image(&cropped, pw, ph, max_width, want_jpg, quality)?;
                let scale_x = if ow > 0 { f64::from(clw) / f64::from(ow) } else { 1.0 };
                let scale_y = if oh > 0 { f64::from(clh) / f64::from(oh) } else { 1.0 };

                Ok(GuiResp {
                    json: serde_json::json!({
                        "format": actual_fmt,
                        "width": ow,
                        "height": oh,
                        "src_width": clw,
                        "src_height": clh,
                        "origin_x": x0,
                        "origin_y": y0,
                        "scale_x": scale_x,
                        "scale_y": scale_y,
                        "bytes": img_bytes.len(),
                    }),
                    binary: Some(img_bytes),
                })
            }
        }
        Display::X11 => {
            tokio::task::spawn_blocking(move || x11_shot(hwnd, monitor, region, max_width, want_jpg, quality))
                .await?
        }
    }
}

async fn connect_atspi_window(hwnd: u64, require_wayland_auth: bool) -> Result<(atspi::Client, String, String)> {
    let backend = Display::current()?;
    require_unlocked_and_no_prompt().await?;
    if require_wayland_auth && backend == Display::Wayland {
        #[cfg(not(feature = "wayland-host"))]
        bail!("Wayland hosting is unavailable in this build");
        #[cfg(feature = "wayland-host")]
        crate::wayland::portal::ensure_authorized().await?;
    }
    let hint = x11_window_hint_if_x11(backend, hwnd).await;
    let mut client = atspi::Client::connect().await?;
    let (bus, path) = client
        .resolve_window(
            hwnd,
            hint.as_ref().map(|(pid, cls, title)| (*pid, cls.as_str(), title.as_str())),
        )
        .await?;
    Ok((client, bus, path))
}

#[cfg(feature = "wayland-host")]
async fn wayland_focus_window(hwnd: u64, settle_ms: u64) -> Result<[i32; 4]> {
    crate::wayland::portal::ensure_authorized().await?;
    let mut client = atspi::Client::connect().await?;
    let (bus, path) = client.resolve_window(hwnd, None).await?;
    let _ = client.focus_window(&bus, &path).await;
    tokio::time::sleep(Duration::from_millis(settle_ms)).await;
    Ok(client.window_rect(&bus, &path).await.unwrap_or([0, 0, 0, 0]))
}

async fn exec_ui_tree(hwnd: u64, max_depth: usize, max_nodes: usize) -> Result<GuiResp> {
    let (mut client, bus, path) = connect_atspi_window(hwnd, false).await?;
    let nodes = client.ui_tree(&bus, &path, max_depth, max_nodes).await?;
    Ok(GuiResp {
        json: serde_json::json!({
            "hwnd": hwnd,
            "count": nodes.len(),
            "nodes": nodes,
        }),
        binary: None,
    })
}

async fn exec_ui_invoke(hwnd: u64, name: String, auto_id: String, control_type: String) -> Result<GuiResp> {
    let (mut client, bus, path) = connect_atspi_window(hwnd, true).await?;
    let method = client.ui_invoke(&bus, &path, &name, &auto_id, &control_type).await?;
    Ok(GuiResp {
        json: serde_json::json!({ "ok": true, "method": method }),
        binary: None,
    })
}

async fn exec_ui_set_value(hwnd: u64, name: String, auto_id: String, value: String) -> Result<GuiResp> {
    let (mut client, bus, path) = connect_atspi_window(hwnd, true).await?;
    client.ui_set_value(&bus, &path, &name, &auto_id, &value).await?;
    Ok(GuiResp {
        json: serde_json::json!({ "ok": true }),
        binary: None,
    })
}

async fn exec_ui_focus(hwnd: u64) -> Result<GuiResp> {
    let backend = Display::current()?;
    require_unlocked_and_no_prompt().await?;
    match backend {
        Display::Wayland => {
            #[cfg(not(feature = "wayland-host"))]
            bail!("Wayland hosting is unavailable in this build");
            #[cfg(feature = "wayland-host")]
            {
                crate::wayland::portal::ensure_authorized().await?;
                let mut client = atspi::Client::connect().await?;
                let (bus, path) = client.resolve_window(hwnd, None).await?;
                let ok = client.focus_window(&bus, &path).await?;
                Ok(GuiResp {
                    json: serde_json::json!({ "ok": ok, "hwnd": hwnd }),
                    binary: None,
                })
            }
        }
        Display::X11 => {
            tokio::task::spawn_blocking(move || x11_focus_window(hwnd)).await??;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true, "hwnd": hwnd }),
                binary: None,
            })
        }
    }
}

async fn exec_ui_click(x: i32, y: i32, button_code: u32, double: bool, hwnd: u64) -> Result<GuiResp> {
    let backend = Display::current()?;
    require_unlocked_and_no_prompt().await?;
    match backend {
        Display::Wayland => {
            #[cfg(not(feature = "wayland-host"))]
            {
                let _ = (x, y, button_code, double, hwnd);
                bail!("Wayland hosting is unavailable in this build");
            }
            #[cfg(feature = "wayland-host")]
            {
                let (abs_x, abs_y) = if hwnd != 0 {
                    let [wx, wy, _, _] = wayland_focus_window(hwnd, 60).await?;
                    (wx.saturating_add(x), wy.saturating_add(y))
                } else {
                    (x, y)
                };
                crate::wayland::portal::agent_click(f64::from(abs_x), f64::from(abs_y), button_code, double).await?;
                Ok(GuiResp {
                    json: serde_json::json!({ "ok": true, "x": abs_x, "y": abs_y, "mode": "inject" }),
                    binary: None,
                })
            }
        }
        Display::X11 => {
            let (abs_x, abs_y) =
                tokio::task::spawn_blocking(move || x11_click(x, y, button_code, double, hwnd)).await??;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true, "x": abs_x, "y": abs_y, "mode": "inject" }),
                binary: None,
            })
        }
    }
}

async fn exec_ui_type(text: String, hwnd: u64, enter: bool, raw_keys: bool) -> Result<GuiResp> {
    let backend = Display::current()?;
    require_unlocked_and_no_prompt().await?;
    let char_count = text.chars().count();
    let use_paste = !raw_keys && !text.is_empty() && (!is_printable_ascii(&text) || char_count > 16);

    match backend {
        Display::Wayland => {
            #[cfg(not(feature = "wayland-host"))]
            {
                let _ = (text, hwnd, enter, use_paste);
                bail!("Wayland hosting is unavailable in this build");
            }
            #[cfg(feature = "wayland-host")]
            {
                if hwnd != 0 {
                    let _ = wayland_focus_window(hwnd, 50).await?;
                }
                if use_paste {
                    crate::wayland::portal::agent_paste_text(text, enter).await?;
                } else {
                    crate::wayland::portal::agent_type_ascii(text, enter).await?;
                }
                Ok(GuiResp {
                    json: serde_json::json!({
                        "ok": true,
                        "chars": char_count,
                        "mode": if use_paste { "clipboard_paste" } else { "unicode_keys" },
                    }),
                    binary: None,
                })
            }
        }
        Display::X11 => {
            tokio::task::spawn_blocking(move || x11_type(&text, hwnd, enter, use_paste)).await??;
            Ok(GuiResp {
                json: serde_json::json!({
                    "ok": true,
                    "chars": char_count,
                    "mode": if use_paste { "clipboard_paste" } else { "unicode_keys" },
                }),
                binary: None,
            })
        }
    }
}

async fn exec_ui_key(combo: String, codes: Vec<u32>, hwnd: u64) -> Result<GuiResp> {
    let backend = Display::current()?;
    require_unlocked_and_no_prompt().await?;
    match backend {
        Display::Wayland => {
            #[cfg(not(feature = "wayland-host"))]
            {
                let _ = (codes, hwnd);
                bail!("Wayland hosting is unavailable in this build");
            }
            #[cfg(feature = "wayland-host")]
            {
                if hwnd != 0 {
                    let _ = wayland_focus_window(hwnd, 60).await?;
                }
                crate::wayland::portal::agent_key_combo(codes).await?;
                Ok(GuiResp {
                    json: serde_json::json!({ "ok": true, "combo": combo }),
                    binary: None,
                })
            }
        }
        Display::X11 => {
            tokio::task::spawn_blocking(move || x11_key_combo(&codes, hwnd)).await??;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true, "combo": combo }),
                binary: None,
            })
        }
    }
}

async fn exec_ui_scroll(x: i32, y: i32, delta: i16, horizontal: bool) -> Result<GuiResp> {
    let backend = Display::current()?;
    require_unlocked_and_no_prompt().await?;
    match backend {
        Display::Wayland => {
            #[cfg(not(feature = "wayland-host"))]
            {
                let _ = (x, y, delta, horizontal);
                bail!("Wayland hosting is unavailable in this build");
            }
            #[cfg(feature = "wayland-host")]
            {
                crate::wayland::portal::agent_scroll(f64::from(x), f64::from(y), delta, horizontal).await?;
                Ok(GuiResp {
                    json: serde_json::json!({ "ok": true }),
                    binary: None,
                })
            }
        }
        Display::X11 => {
            tokio::task::spawn_blocking(move || x11_scroll(x, y, delta, horizontal)).await??;
            Ok(GuiResp {
                json: serde_json::json!({ "ok": true }),
                binary: None,
            })
        }
    }
}

// ---------------------------------------------------------------------------
// Native X11 backend helpers (never runs on XWayland)
// ---------------------------------------------------------------------------

fn open_native_x11() -> Result<(RustConnection, usize, u32)> {
    let (conn, screen_num) = RustConnection::connect(None).context("connect X11 display")?;
    ensure!(
        !conn.query_extension(b"XWAYLAND")?.reply()?.present,
        "XWayland is not a supported desktop automation backend"
    );
    let root = conn.setup().roots[screen_num].root;
    crate::x11::screen_active(&conn, root)?;
    Ok((conn, screen_num, root))
}

fn x11_monitors(conn: &RustConnection, screen_num: usize, root: u32) -> Vec<MonitorInfo> {
    if let Ok(cookie) = conn.randr_get_monitors(root, true)
        && let Ok(reply) = cookie.reply()
        && !reply.monitors.is_empty()
    {
        return reply
            .monitors
            .into_iter()
            .enumerate()
            .map(|(i, m)| {
                let name = conn
                    .get_atom_name(m.name)
                    .ok()
                    .and_then(|c| c.reply().ok())
                    .and_then(|r| String::from_utf8(r.name).ok())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Display-{i}"));
                MonitorInfo {
                    index: i as u8,
                    name,
                    x: i32::from(m.x),
                    y: i32::from(m.y),
                    width: u32::from(m.width),
                    height: u32::from(m.height),
                    primary: m.primary,
                    is_virtual: false,
                    slot: 0,
                }
            })
            .collect();
    }
    let scr = &conn.setup().roots[screen_num];
    vec![MonitorInfo {
        index: 0,
        name: "Display-0".into(),
        x: 0,
        y: 0,
        width: u32::from(scr.width_in_pixels),
        height: u32::from(scr.height_in_pixels),
        primary: true,
        is_virtual: false,
        slot: 0,
    }]
}

fn x11_atom(conn: &RustConnection, name: &[u8]) -> Result<u32> {
    Ok(conn.intern_atom(false, name)?.reply()?.atom)
}

fn x11_string_prop(conn: &RustConnection, win: u32, prop: u32) -> Option<String> {
    let reply = conn.get_property(false, win, prop, AtomEnum::ANY, 0, 1024).ok()?.reply().ok()?;
    if reply.value.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(&reply.value).trim_end_matches('\0').to_string())
}

fn x11_window_geometry(conn: &RustConnection, root: u32, win: u32) -> Result<(i32, i32, i32, i32)> {
    let geo = conn.get_geometry(win)?.reply()?;
    let tr = conn.translate_coordinates(win, root, 0, 0)?.reply()?;
    Ok((i32::from(tr.dst_x), i32::from(tr.dst_y), i32::from(geo.width), i32::from(geo.height)))
}

fn x11_window_title_and_class(conn: &RustConnection, win: u32, atom_net_name: u32) -> (String, String) {
    let title = x11_string_prop(conn, win, atom_net_name)
        .or_else(|| x11_string_prop(conn, win, u32::from(AtomEnum::WM_NAME)))
        .unwrap_or_default();
    let wm_class = x11_string_prop(conn, win, u32::from(AtomEnum::WM_CLASS))
        .map(|s| s.split('\0').last().unwrap_or("").to_string())
        .unwrap_or_default();
    (title, wm_class)
}

async fn x11_window_hint_if_x11(backend: Display, hwnd: u64) -> Option<(Option<u32>, String, String)> {
    if backend != Display::X11 {
        return None;
    }
    tokio::task::spawn_blocking(move || -> Result<(Option<u32>, String, String)> {
        let (conn, _, _) = open_native_x11()?;
        let win = u32::try_from(hwnd).context("X11 window ID overflow")?;
        let atom_net_name = x11_atom(&conn, b"_NET_WM_NAME")?;
        let atom_net_pid = x11_atom(&conn, b"_NET_WM_PID")?;
        let (title, wm_class) = x11_window_title_and_class(&conn, win, atom_net_name);
        let pid = conn
            .get_property(false, win, atom_net_pid, AtomEnum::CARDINAL, 0, 1)?
            .reply()
            .ok()
            .and_then(|r| r.value32().and_then(|mut it| it.next()));
        Ok((pid, wm_class, title))
    })
    .await
    .ok()
    .and_then(|r| r.ok())
}

fn x11_list_monitors_and_windows() -> Result<(Vec<MonitorInfo>, Vec<WindowInfo>)> {
    let (conn, screen_num, root) = open_native_x11()?;
    let mons = x11_monitors(&conn, screen_num, root);
    let atom_client_list = x11_atom(&conn, b"_NET_CLIENT_LIST")?;
    let atom_net_name = x11_atom(&conn, b"_NET_WM_NAME")?;
    let atom_wm_type = x11_atom(&conn, b"_NET_WM_WINDOW_TYPE")?;
    let atom_type_desktop = x11_atom(&conn, b"_NET_WM_WINDOW_TYPE_DESKTOP")?;
    let atom_type_dock = x11_atom(&conn, b"_NET_WM_WINDOW_TYPE_DOCK")?;
    let atom_wm_state = x11_atom(&conn, b"_NET_WM_STATE")?;
    let atom_state_hidden = x11_atom(&conn, b"_NET_WM_STATE_HIDDEN")?;

    let list_reply = conn
        .get_property(false, root, atom_client_list, AtomEnum::WINDOW, 0, 4096)?
        .reply()?;
    let mut wins = Vec::new();
    if let Some(iter) = list_reply.value32() {
        for win in iter {
            if let Ok(type_reply) = conn.get_property(false, win, atom_wm_type, AtomEnum::ATOM, 0, 16)?.reply()
                && let Some(mut types) = type_reply.value32()
                && types.any(|t| t == atom_type_desktop || t == atom_type_dock)
            {
                continue;
            }
            let minimized = conn
                .get_property(false, win, atom_wm_state, AtomEnum::ATOM, 0, 16)
                .ok()
                .and_then(|c| c.reply().ok())
                .and_then(|r| r.value32().map(|mut it| it.any(|s| s == atom_state_hidden)))
                .unwrap_or(false);
            let (title, app_name) = x11_window_title_and_class(&conn, win, atom_net_name);
            let (x, y, width, height) = x11_window_geometry(&conn, root, win).unwrap_or((0, 0, 0, 0));
            wins.push(WindowInfo {
                hwnd: u64::from(win),
                title,
                app_name,
                monitor: monitor_for_rect(&mons, x, y, width, height),
                minimized,
                x,
                y,
                width,
                height,
            });
        }
    }
    Ok((mons, wins))
}

fn x11_shot(
    hwnd: u64,
    monitor: Option<u8>,
    region: Option<[i32; 4]>,
    max_width: u32,
    want_jpg: bool,
    quality: u8,
) -> Result<GuiResp> {
    let (conn, screen_num, root) = open_native_x11()?;
    let root_geo = conn.get_geometry(root)?.reply()?;
    let root_w = i32::from(root_geo.width);
    let root_h = i32::from(root_geo.height);

    let (rx, ry, rw, rh) = if hwnd != 0 {
        let win = u32::try_from(hwnd).context("X11 window ID overflow")?;
        x11_window_geometry(&conn, root, win)?
    } else if let Some([x, y, w, h]) = region {
        ensure!(w > 0 && h > 0, "invalid region width/height: {w}x{h}");
        (x, y, w, h)
    } else {
        let mons = x11_monitors(&conn, screen_num, root);
        if let Some(idx) = monitor {
            let m = mons
                .get(idx as usize)
                .with_context(|| format!("monitor index {idx} out of range (0..{})", mons.len()))?;
            (m.x, m.y, m.width as i32, m.height as i32)
        } else if let Some(m) = mons.iter().find(|m| m.primary).or_else(|| mons.first()) {
            (m.x, m.y, m.width as i32, m.height as i32)
        } else {
            (0, 0, root_w, root_h)
        }
    };

    let x0 = rx.clamp(0, root_w.saturating_sub(1));
    let y0 = ry.clamp(0, root_h.saturating_sub(1));
    let x1 = rx.saturating_add(rw).clamp(x0, root_w);
    let y1 = ry.saturating_add(rh).clamp(y0, root_h);
    let cw = (x1 - x0) as u16;
    let ch = (y1 - y0) as u16;
    ensure!(cw > 0 && ch > 0, "capture rect is empty after clamping to X11 root");

    let img = conn
        .get_image(ImageFormat::Z_PIXMAP, root, x0 as i16, y0 as i16, cw, ch, u32::MAX)?
        .reply()?;
    ensure!(img.data.len() == usize::from(cw) * usize::from(ch) * 4, "unexpected X11 GetImage pixel format");

    let (img_bytes, actual_fmt, ow, oh) =
        encode_bgra_image(&img.data, u32::from(cw), u32::from(ch), max_width, want_jpg, quality)?;
    let scale_x = if ow > 0 { f64::from(cw) / f64::from(ow) } else { 1.0 };
    let scale_y = if oh > 0 { f64::from(ch) / f64::from(oh) } else { 1.0 };
    Ok(GuiResp {
        json: serde_json::json!({
            "format": actual_fmt,
            "width": ow,
            "height": oh,
            "src_width": cw,
            "src_height": ch,
            "origin_x": x0,
            "origin_y": y0,
            "scale_x": scale_x,
            "scale_y": scale_y,
            "bytes": img_bytes.len(),
        }),
        binary: Some(img_bytes),
    })
}

fn x11_focus_window_on(conn: &RustConnection, root: u32, hwnd: u64) -> Result<()> {
    let win = u32::try_from(hwnd).context("X11 window ID overflow")?;
    let active_atom = x11_atom(conn, b"_NET_ACTIVE_WINDOW")?;
    let ev = ClientMessageEvent::new(32, win, active_atom, [2u32, x11rb::CURRENT_TIME, 0, 0, 0]);
    conn.send_event(
        false,
        root,
        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
        ev,
    )?
    .check()?;
    let _ = conn.set_input_focus(InputFocus::POINTER_ROOT, win, x11rb::CURRENT_TIME);
    conn.flush()?;
    Ok(())
}

fn x11_focus_window(hwnd: u64) -> Result<()> {
    let (conn, _, root) = open_native_x11()?;
    x11_focus_window_on(&conn, root, hwnd)
}

fn x11_dispatch(
    conn: &RustConnection,
    root: u32,
    controls: &mut crate::x11::controls::Controls<'_>,
    events: &[crate::input::Event],
) -> Result<()> {
    let mut guard = || {
        ensure!(!crate::host::is_prompt_active(), "local consent prompt became active");
        crate::x11::screen_active(conn, root)
    };
    match controls.dispatch(events, &mut guard)? {
        crate::x11::controls::Delivery::Applied => Ok(()),
        crate::x11::controls::Delivery::Rejected(reason) => bail!("{reason}"),
    }
}

fn x11_click(x: i32, y: i32, button_code: u32, double: bool, hwnd: u64) -> Result<(i32, i32)> {
    let (conn, _, root) = open_native_x11()?;
    let (abs_x, abs_y) = if hwnd != 0 {
        x11_focus_window_on(&conn, root, hwnd)?;
        std::thread::sleep(Duration::from_millis(60));
        let win = u32::try_from(hwnd).context("X11 window ID overflow")?;
        let (wx, wy, _, _) = x11_window_geometry(&conn, root, win).unwrap_or((0, 0, 0, 0));
        (wx.saturating_add(x), wy.saturating_add(y))
    } else {
        (x, y)
    };
    let mut controls = crate::x11::controls::Controls::new(&conn, root)?;
    x11_dispatch(&conn, root, &mut controls, &[crate::input::Event::Move { x: f64::from(abs_x), y: f64::from(abs_y) }])?;
    std::thread::sleep(Duration::from_millis(15));
    let count = if double { 2 } else { 1 };
    for i in 0..count {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(40));
        }
        x11_dispatch(&conn, root, &mut controls, &[crate::input::Event::Button { code: button_code, down: true }])?;
        std::thread::sleep(Duration::from_millis(15));
        x11_dispatch(&conn, root, &mut controls, &[crate::input::Event::Button { code: button_code, down: false }])?;
    }
    Ok((abs_x, abs_y))
}

fn x11_key_combo_on(
    conn: &RustConnection,
    root: u32,
    controls: &mut crate::x11::controls::Controls<'_>,
    codes: &[u32],
) -> Result<()> {
    let mut down_events = Vec::with_capacity(codes.len());
    for &code in codes {
        down_events.push(crate::input::Event::Key { code, down: true });
    }
    x11_dispatch(conn, root, controls, &down_events)?;
    std::thread::sleep(Duration::from_millis(15));
    let mut up_events = Vec::with_capacity(codes.len());
    for &code in codes.iter().rev() {
        up_events.push(crate::input::Event::Key { code, down: false });
    }
    x11_dispatch(conn, root, controls, &up_events)?;
    Ok(())
}

fn x11_key_combo(codes: &[u32], hwnd: u64) -> Result<()> {
    let (conn, _, root) = open_native_x11()?;
    if hwnd != 0 {
        x11_focus_window_on(&conn, root, hwnd)?;
        std::thread::sleep(Duration::from_millis(60));
    }
    let mut controls = crate::x11::controls::Controls::new(&conn, root)?;
    x11_key_combo_on(&conn, root, &mut controls, codes)
}

fn x11_type(text: &str, hwnd: u64, enter: bool, use_paste: bool) -> Result<()> {
    let (conn, _, root) = open_native_x11()?;
    if hwnd != 0 {
        x11_focus_window_on(&conn, root, hwnd)?;
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut controls = crate::x11::controls::Controls::new(&conn, root)?;
    if use_paste {
        let prev = crate::clipboard::get_text();
        crate::clipboard::set_text(text.to_string()).context("set X11 clipboard for paste")?;
        std::thread::sleep(Duration::from_millis(20));
        let res = x11_key_combo_on(&conn, root, &mut controls, &[29, 47]); // Ctrl+V
        std::thread::sleep(Duration::from_millis(150));
        if let Some(old) = prev {
            let _ = crate::clipboard::set_text(old);
        }
        res?;
    } else if !text.is_empty() {
        let events: Vec<_> = text
            .bytes()
            .map(|b| crate::input::Event::Text { keysym: u32::from(b) })
            .collect();
        x11_dispatch(&conn, root, &mut controls, &events)?;
    }
    if enter {
        std::thread::sleep(Duration::from_millis(25));
        x11_key_combo_on(&conn, root, &mut controls, &[28])?;
    }
    Ok(())
}

fn x11_scroll(x: i32, y: i32, delta: i16, horizontal: bool) -> Result<()> {
    let (conn, _, root) = open_native_x11()?;
    let mut controls = crate::x11::controls::Controls::new(&conn, root)?;
    x11_dispatch(&conn, root, &mut controls, &[crate::input::Event::Move { x: f64::from(x), y: f64::from(y) }])?;
    std::thread::sleep(Duration::from_millis(15));
    let notches = f64::from(delta) / 120.0;
    let axis = if horizontal {
        crate::input::Event::Axis { x: notches, y: 0.0 }
    } else {
        crate::input::Event::Axis { x: 0.0, y: -notches }
    };
    x11_dispatch(&conn, root, &mut controls, &[axis])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_and_flag_validation() {
        assert_eq!(button_to_evdev(0).unwrap(), 0x110);
        assert_eq!(button_to_evdev(1).unwrap(), 0x111);
        assert_eq!(button_to_evdev(2).unwrap(), 0x112);
        assert!(button_to_evdev(3).is_err());
        assert!(button_to_evdev(9).is_err());
        assert!(reject_unsupported_flags(true, false).is_err());
        assert!(reject_unsupported_flags(false, true).is_err());
        assert!(reject_unsupported_flags(false, false).is_ok());
    }

    #[test]
    fn raw_keys_printable_ascii_validation() {
        assert!(is_printable_ascii("hello 123 !~"));
        assert!(!is_printable_ascii(""));
        assert!(!is_printable_ascii("A中"));
        assert!(!is_printable_ascii("line1\nline2"));
    }

    #[test]
    fn combo_translates_to_linux_evdev() {
        assert_eq!(parse_linux_combo("ctrl+v").unwrap(), vec![29, 47]);
        assert_eq!(parse_linux_combo("alt+f4").unwrap(), vec![56, 62]);
        assert_eq!(parse_linux_combo("enter").unwrap(), vec![28]);
        assert!(parse_linux_combo("not_a_key").is_err());
    }

    #[test]
    fn jpeg_and_png_encoding_roundtrip() {
        let mut bgra = vec![0u8; 4 * 4 * 4];
        for px in bgra.chunks_exact_mut(4) {
            px.copy_from_slice(&[20, 120, 220, 255]);
        }
        let (jpg, fmt, w, h) = encode_bgra_image(&bgra, 4, 4, 1280, true, 82).unwrap();
        assert_eq!((fmt, w, h), ("jpg", 4, 4));
        assert_eq!(&jpg[..2], &[0xFF, 0xD8]);

        let (png, fmt, w, h) = encode_bgra_image(&bgra, 4, 4, 2, false, 82).unwrap();
        assert_eq!((fmt, w, h), ("png", 2, 2));
        assert_eq!(&png[..4], b"\x89PNG");
    }
}