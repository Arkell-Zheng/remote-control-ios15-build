//! Unified Linux compositor backdrop blur manager.
//!
//! Capability detection is protocol-first rather than fragile distro guessing:
//! - Wayland: queries `wl_registry` for `org_kde_kwin_blur_manager` (KDE Plasma / KWin and
//!   compatible compositors) and attaches a live `org_kde_kwin_blur` surface object; falls
//!   back to native Hyprland blur detection, then GNOME's optional `Blur my Shell` extension.
//! - X11: sets `_KDE_NET_WM_BLUR_BEHIND_REGION` via `x11rb` when running under KWin/KDE;
//!   otherwise checks GNOME's `Blur my Shell` extension.
//! - Anything else stays on zero-dependency opaque pure Mica.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::Duration,
};

use anyhow::{Context, Result, bail};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use winit::window::Window;

const BMS_UUID: &str = "blur-my-shell@aunetx";
const BMS_ROOT_SCHEMA: &str = "org.gnome.shell.extensions.blur-my-shell";
const BMS_APPS_SCHEMA: &str = "org.gnome.shell.extensions.blur-my-shell.applications";
const BMS_RC_GLASS_PIPELINE: &str = "pipeline_rc_glass";
const BMS_RC_GLASS_PIPELINE_ENTRY: &str = "'pipeline_rc_glass': {'name': <'RC Glass'>, 'effects': <[<{'type': <'dual_kawase_blur'>, 'id': <'effect_rc_glass_blur'>, 'params': <{'unscaled_radius': <100>, 'brightness': <1>}>}>]>}";
const APP_WM_CLASS: &str = "remote-control";

static COMPOSITOR_BLUR_ACTIVE: AtomicBool = AtomicBool::new(false);
static DETECTED_BACKEND: AtomicU8 = AtomicU8::new(BlurBackend::Unknown as u8);

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurBackend {
    Unknown = 0,
    KwinWayland = 1,
    KwinX11 = 2,
    Hyprland = 3,
    GnomeBlurMyShell = 4,
    Unsupported = 5,
}

impl BlurBackend {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::KwinWayland,
            2 => Self::KwinX11,
            3 => Self::Hyprland,
            4 => Self::GnomeBlurMyShell,
            5 => Self::Unsupported,
            _ => Self::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::KwinWayland => "kwin-wayland",
            Self::KwinX11 => "kwin-x11",
            Self::Hyprland => "hyprland",
            Self::GnomeBlurMyShell => "gnome-blur-my-shell",
            Self::Unsupported => "none",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurMyShellStatus {
    NotInstalled,
    InstalledInactive,
    Active,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurInstallOutcome {
    Installed(BlurMyShellStatus),
    Cancelled,
}

/// Keeps compositor-side blur resources alive for the lifetime of the lobby window.
pub struct WindowBlurGuard {
    inner: GuardInner,
}

enum GuardInner {
    WaylandKwin {
        conn: wayland_client::Connection,
        blur: wayland_protocols_plasma::blur::client::org_kde_kwin_blur::OrgKdeKwinBlur,
        _manager: wayland_protocols_plasma::blur::client::org_kde_kwin_blur_manager::OrgKdeKwinBlurManager,
    },
    X11Kwin {
        window: u32,
    },
}

impl Drop for WindowBlurGuard {
    fn drop(&mut self) {
        match &self.inner {
            GuardInner::WaylandKwin { conn, blur, .. } => {
                blur.release();
                let _ = conn.flush();
            }
            GuardInner::X11Kwin { window } => {
                let _ = clear_x11_kwin_blur(*window);
            }
        }
    }
}

/// Returns the cached compositor-blur state for lock-free per-frame reads in `Gpu::paint`.
pub fn cached_compositor_blur_active() -> bool {
    COMPOSITOR_BLUR_ACTIVE.load(Ordering::Relaxed)
}

/// Updates the cached compositor-blur state directly.
pub fn set_compositor_blur_active(active: bool) {
    COMPOSITOR_BLUR_ACTIVE.store(active, Ordering::Relaxed);
}

/// Returns the detected compositor blur backend for the current session.
pub fn detected_backend() -> BlurBackend {
    BlurBackend::from_u8(DETECTED_BACKEND.load(Ordering::Relaxed))
}

fn set_detected_backend(backend: BlurBackend) {
    DETECTED_BACKEND.store(backend as u8, Ordering::Relaxed);
}

/// Returns true only when running on GNOME without a native compositor blur protocol,
/// so the optional `Blur my Shell` card and home banner should be shown.
pub fn needs_gnome_plugin_prompt() -> bool {
    match detected_backend() {
        BlurBackend::GnomeBlurMyShell => true,
        BlurBackend::KwinWayland | BlurBackend::KwinX11 | BlurBackend::Hyprland => false,
        BlurBackend::Unknown | BlurBackend::Unsupported => is_gnome_desktop(),
    }
}

/// Returns true when running inside a GNOME desktop session.
/// Checks `XDG_CURRENT_DESKTOP` / `DESKTOP_SESSION` first; if neither is set
/// (e.g. launched from a systemd user unit or SSH), falls back to checking
/// whether `org.gnome.Shell` is owned on the session D-Bus.
pub fn is_gnome_desktop() -> bool {
    if env_contains_ascii("XDG_CURRENT_DESKTOP", "gnome")
        || env_contains_ascii("DESKTOP_SESSION", "gnome")
    {
        return true;
    }
    let has_desktop_env = std::env::var_os("XDG_CURRENT_DESKTOP").is_some_and(|v| !v.is_empty())
        || std::env::var_os("DESKTOP_SESSION").is_some_and(|v| !v.is_empty());
    if has_desktop_env {
        return false;
    }
    static DBUS_GNOME_SHELL: OnceLock<bool> = OnceLock::new();
    *DBUS_GNOME_SHELL.get_or_init(|| {
        Command::new("gdbus")
            .args([
                "call",
                "--session",
                "--dest",
                "org.freedesktop.DBus",
                "--object-path",
                "/org/freedesktop/DBus",
                "--method",
                "org.freedesktop.DBus.NameHasOwner",
                "org.gnome.Shell",
            ])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .is_some_and(|o| String::from_utf8_lossy(&o.stdout).contains("true"))
    })
}

fn is_kde_desktop() -> bool {
    env_contains_ascii("XDG_CURRENT_DESKTOP", "kde")
        || env_contains_ascii("XDG_CURRENT_DESKTOP", "plasma")
        || env_contains_ascii("DESKTOP_SESSION", "plasma")
        || std::env::var_os("KDE_FULL_SESSION").is_some()
}

fn is_hyprland_desktop() -> bool {
    std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some_and(|v| !v.is_empty())
        || env_contains_ascii("XDG_CURRENT_DESKTOP", "hyprland")
}

fn env_contains_ascii(var: &str, needle: &str) -> bool {
    std::env::var(var)
        .ok()
        .is_some_and(|v| v.to_ascii_lowercase().contains(needle))
}

fn acrylic_env_override() -> Option<bool> {
    let val = std::env::var("RC_LINUX_ACRYLIC").ok()?;
    let v = val.trim();
    if v == "1" || v.eq_ignore_ascii_case("true") {
        Some(true)
    } else if v == "0" || v.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

/// Attaches native compositor blur when supported by the active Wayland/X11 compositor,
/// detects the active backend, and updates the live `COMPOSITOR_BLUR_ACTIVE` flag.
pub fn attach_window(window: &Window) -> Option<WindowBlurGuard> {
    let override_val = acrylic_env_override();

    let display = window.display_handle().ok().map(|h| h.as_raw());
    let win = window.window_handle().ok().map(|h| h.as_raw());

    match (display, win) {
        (Some(RawDisplayHandle::Wayland(d)), Some(RawWindowHandle::Wayland(w))) => {
            if let Some(guard) = try_attach_wayland_kwin_blur(d.display.as_ptr(), w.surface.as_ptr()) {
                set_detected_backend(BlurBackend::KwinWayland);
                set_compositor_blur_active(override_val.unwrap_or(true));
                return Some(guard);
            }
            if is_hyprland_desktop() {
                set_detected_backend(BlurBackend::Hyprland);
                let active = override_val.unwrap_or_else(hyprland_blur_enabled);
                set_compositor_blur_active(active);
                return None;
            }
        }
        (_, Some(RawWindowHandle::Xlib(x))) => {
            if let Some(guard) = try_attach_x11_kwin_blur(x.window as u32) {
                set_detected_backend(BlurBackend::KwinX11);
                set_compositor_blur_active(override_val.unwrap_or(true));
                return Some(guard);
            }
        }
        (_, Some(RawWindowHandle::Xcb(x))) => {
            if let Some(guard) = try_attach_x11_kwin_blur(x.window.get()) {
                set_detected_backend(BlurBackend::KwinX11);
                set_compositor_blur_active(override_val.unwrap_or(true));
                return Some(guard);
            }
        }
        _ => {}
    }

    if is_gnome_desktop() {
        set_detected_backend(BlurBackend::GnomeBlurMyShell);
        let active = override_val.unwrap_or_else(blur_my_shell_apps_blur_active);
        set_compositor_blur_active(active);
    } else {
        set_detected_backend(BlurBackend::Unsupported);
        set_compositor_blur_active(override_val.unwrap_or(false));
    }
    None
}

fn try_attach_wayland_kwin_blur(
    display_ptr: *mut std::ffi::c_void,
    surface_ptr: *mut std::ffi::c_void,
) -> Option<WindowBlurGuard> {
    use wayland_backend::sys::client::{Backend, ObjectId};
    use wayland_client::{
        Connection, Dispatch, Proxy, QueueHandle,
        protocol::{wl_registry, wl_surface::WlSurface},
    };
    use wayland_protocols_plasma::blur::client::{
        org_kde_kwin_blur::OrgKdeKwinBlur,
        org_kde_kwin_blur_manager::OrgKdeKwinBlurManager,
    };

    struct BlurRegistry {
        manager: Option<OrgKdeKwinBlurManager>,
    }

    impl Dispatch<wl_registry::WlRegistry, ()> for BlurRegistry {
        fn event(
            state: &mut Self,
            registry: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            qh: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global { name, interface, version } = event
                && interface == OrgKdeKwinBlurManager::interface().name
                && state.manager.is_none()
            {
                state.manager = Some(registry.bind::<OrgKdeKwinBlurManager, _, _>(name, version.min(1), qh, ()));
            }
        }
    }

    impl Dispatch<OrgKdeKwinBlurManager, ()> for BlurRegistry {
        fn event(
            _: &mut Self,
            _: &OrgKdeKwinBlurManager,
            _: <OrgKdeKwinBlurManager as Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    impl Dispatch<OrgKdeKwinBlur, ()> for BlurRegistry {
        fn event(
            _: &mut Self,
            _: &OrgKdeKwinBlur,
            _: <OrgKdeKwinBlur as Proxy>::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
        }
    }

    if display_ptr.is_null() || surface_ptr.is_null() {
        return None;
    }

    // SAFETY: `display_ptr` and `surface_ptr` come directly from `winit`'s live
    // `RawDisplayHandle::Wayland` / `RawWindowHandle::Wayland` for this window.
    let backend = unsafe { Backend::from_foreign_display(display_ptr.cast()) };
    let conn = Connection::from_backend(backend);
    let surface_id = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface_ptr.cast()).ok()? };
    let surface = WlSurface::from_id(&conn, surface_id).ok()?;

    let mut queue = conn.new_event_queue::<BlurRegistry>();
    let qh = queue.handle();
    let _registry = conn.display().get_registry(&qh, ());
    let mut state = BlurRegistry { manager: None };
    queue.roundtrip(&mut state).ok()?;

    let manager = state.manager?;
    let blur = manager.create(&surface, &qh, ());
    blur.commit();
    let _ = conn.flush();

    Some(WindowBlurGuard {
        inner: GuardInner::WaylandKwin {
            conn,
            blur,
            _manager: manager,
        },
    })
}

fn try_attach_x11_kwin_blur(window: u32) -> Option<WindowBlurGuard> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
    use x11rb::wrapper::ConnectionExt as _;

    let (conn, screen_num) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots.get(screen_num)?.root;
    if !is_kde_desktop() && !x11_wm_is_kwin(&conn, root) {
        return None;
    }
    let atom = conn
        .intern_atom(false, b"_KDE_NET_WM_BLUR_BEHIND_REGION")
        .ok()?
        .reply()
        .ok()?
        .atom;
    // Empty CARDINAL array instructs KWin to blur the entire window region.
    conn.change_property32(PropMode::REPLACE, window, atom, AtomEnum::CARDINAL, &[])
        .ok()?;
    conn.flush().ok()?;
    Some(WindowBlurGuard {
        inner: GuardInner::X11Kwin { window },
    })
}

fn clear_x11_kwin_blur(window: u32) -> Option<()> {
    use x11rb::connection::Connection as _;
    use x11rb::protocol::xproto::ConnectionExt as _;

    let (conn, _) = x11rb::connect(None).ok()?;
    let atom = conn
        .intern_atom(true, b"_KDE_NET_WM_BLUR_BEHIND_REGION")
        .ok()?
        .reply()
        .ok()?
        .atom;
    if atom != 0 {
        let _ = conn.delete_property(window, atom);
        let _ = conn.flush();
    }
    Some(())
}

fn x11_wm_is_kwin(conn: &impl x11rb::protocol::xproto::ConnectionExt, root: u32) -> bool {
    use x11rb::protocol::xproto::AtomEnum;

    let Ok(check_atom) = conn.intern_atom(true, b"_NET_SUPPORTING_WM_CHECK").and_then(|c| Ok(c.reply())) else {
        return false;
    };
    let Ok(check_atom) = check_atom else { return false };
    if check_atom.atom == 0 {
        return false;
    }
    let Ok(prop) = conn.get_property(false, root, check_atom.atom, AtomEnum::WINDOW, 0, 1) else {
        return false;
    };
    let Ok(reply) = prop.reply() else { return false };
    let Some(wm_win) = reply.value32().and_then(|mut it| it.next()) else {
        return false;
    };

    let Ok(name_atom) = conn.intern_atom(true, b"_NET_WM_NAME").and_then(|c| Ok(c.reply())) else {
        return false;
    };
    let Ok(name_atom) = name_atom else { return false };
    if name_atom.atom == 0 {
        return false;
    }
    let Ok(name_prop) = conn.get_property(false, wm_win, name_atom.atom, AtomEnum::ANY, 0, 64) else {
        return false;
    };
    let Ok(name_reply) = name_prop.reply() else { return false };
    let name = String::from_utf8_lossy(&name_reply.value);
    name.to_ascii_lowercase().contains("kwin")
}

fn hyprland_blur_enabled() -> bool {
    let Ok(out) = Command::new("hyprctl")
        .args(["getoption", "decoration:blur:enabled", "-j"])
        .output()
    else {
        return true;
    };
    if !out.status.success() {
        return true;
    }
    parse_hyprland_blur_enabled(&String::from_utf8_lossy(&out.stdout))
}

fn parse_hyprland_blur_enabled(json_text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(json_text)
        .ok()
        .and_then(|v| v.get("int").and_then(|n| n.as_i64()))
        .map_or(true, |n| n != 0)
}

fn blur_my_shell_apps_blur_active() -> bool {
    if gsettings_get(None, "org.gnome.shell", "disable-user-extensions")
        .is_some_and(|v| v.trim() == "true")
    {
        return false;
    }

    let Some(enabled) = gsettings_get(None, "org.gnome.shell", "enabled-extensions") else {
        return false;
    };
    if !enabled.contains(BMS_UUID) {
        return false;
    }

    let schema_dir = blur_my_shell_schema_dir();
    let Some(app_blur) = gsettings_get(schema_dir.as_deref(), BMS_APPS_SCHEMA, "blur") else {
        return false;
    };
    if app_blur.trim() != "true" {
        return false;
    }

    app_blur_list(schema_dir.as_deref()).is_ok_and(|(key, raw)| {
        parse_gsettings_str_list(&raw).is_ok_and(|entries| {
            entries.iter().any(|s| is_app_entry(s)) != (key == "blacklist")
        })
    })
}

fn blur_my_shell_extension_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::with_capacity(2);
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
    {
        dirs.push(data_home.join("gnome-shell/extensions").join(BMS_UUID));
    }
    dirs.push(PathBuf::from("/usr/share/gnome-shell/extensions").join(BMS_UUID));
    dirs
}

fn blur_my_shell_schema_dir() -> Option<PathBuf> {
    blur_my_shell_extension_dirs()
        .into_iter()
        .map(|dir| dir.join("schemas"))
        .find(|schemas| schemas.join("gschemas.compiled").is_file())
}

fn is_blur_my_shell_installed() -> bool {
    if let Ok(out) = Command::new("gnome-extensions").arg("list").output()
        && out.status.success()
        && let Ok(text) = std::str::from_utf8(&out.stdout)
    {
        return text.lines().any(|line| line.trim() == BMS_UUID);
    }
    blur_my_shell_extension_dirs().into_iter().any(|dir| dir.is_dir())
}

/// Probes GNOME's `Blur my Shell` extension state and returns `(status, compositor_blur_active)`
/// without mutating `COMPOSITOR_BLUR_ACTIVE`.
pub fn probe_blur_my_shell_readonly() -> (BlurMyShellStatus, bool) {
    let status = if !needs_gnome_plugin_prompt() || !is_blur_my_shell_installed() {
        BlurMyShellStatus::NotInstalled
    } else if blur_my_shell_apps_blur_active() {
        BlurMyShellStatus::Active
    } else {
        BlurMyShellStatus::InstalledInactive
    };
    let active = if needs_gnome_plugin_prompt() {
        acrylic_env_override().unwrap_or(status == BlurMyShellStatus::Active)
    } else {
        cached_compositor_blur_active()
    };
    (status, active)
}

/// Probes GNOME's `Blur my Shell` extension state and refreshes the live backdrop flag.
pub fn probe_blur_my_shell() -> BlurMyShellStatus {
    let (status, active) = probe_blur_my_shell_readonly();
    if needs_gnome_plugin_prompt() {
        set_compositor_blur_active(active);
    }
    status
}

/// Opens GNOME Shell's official extension installer, then updates this app's blur rule.
pub fn install_and_enable_blur_my_shell() -> Result<BlurInstallOutcome> {
    if is_blur_my_shell_installed() {
        let status = enable_blur_my_shell()?;
        return Ok(BlurInstallOutcome::Installed(status));
    }

    let out = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--timeout",
            "180",
            "--dest",
            "org.gnome.Shell.Extensions",
            "--object-path",
            "/org/gnome/Shell/Extensions",
            "--method",
            "org.gnome.Shell.Extensions.InstallRemoteExtension",
            BMS_UUID,
        ])
        .output()
        .context("failed to invoke gdbus for GNOME Shell Extensions")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("GNOME Shell extension install failed: {}", stderr.trim());
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    if stdout.contains("cancelled") {
        let _ = probe_blur_my_shell();
        return Ok(BlurInstallOutcome::Cancelled);
    }

    // Wait briefly for GNOME Shell to unpack the extension and its schema.
    for _ in 0..10 {
        if is_blur_my_shell_installed() && blur_my_shell_schema_dir().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    if !is_blur_my_shell_installed() {
        let status = probe_blur_my_shell();
        return Ok(BlurInstallOutcome::Installed(status));
    }

    let status = enable_blur_my_shell()?;
    Ok(BlurInstallOutcome::Installed(status))
}

pub fn enable_blur_my_shell() -> Result<BlurMyShellStatus> {
    set_app_blur(true)
}

pub fn disable_blur_my_shell_apps() -> Result<BlurMyShellStatus> {
    set_app_blur(false)
}

fn app_blur_list(schema_dir: Option<&Path>) -> Result<(&'static str, String)> {
    let key = match gsettings_get(schema_dir, BMS_APPS_SCHEMA, "enable-all").as_deref().map(str::trim) {
        Some("true") => "blacklist",
        Some("false") => "whitelist",
        _ => bail!("cannot read Blur my Shell enable-all setting"),
    };
    let raw = gsettings_get(schema_dir, BMS_APPS_SCHEMA, key)
        .with_context(|| format!("cannot read Blur my Shell {key}"))?;
    Ok((key, raw))
}

fn set_app_blur(enabled: bool) -> Result<BlurMyShellStatus> {
    let schema_dir = blur_my_shell_schema_dir();
    let (key, raw) = app_blur_list(schema_dir.as_deref())?;
    if let Some(value) = updated_app_list(&raw, enabled != (key == "blacklist"))? {
        gsettings_set(schema_dir.as_deref(), BMS_APPS_SCHEMA, key, &value)?;
    }
    if enabled {
        let has_rc_glass = gsettings_get(schema_dir.as_deref(), BMS_ROOT_SCHEMA, "pipelines")
            .is_some_and(|raw| match ensure_rc_glass_pipeline(&raw) {
                Ok(Some(updated)) => {
                    gsettings_set(schema_dir.as_deref(), BMS_ROOT_SCHEMA, "pipelines", &updated)
                        .is_ok()
                }
                Ok(None) => true,
                Err(_) => false,
            });
        if has_rc_glass {
            if matches!(
                gsettings_get(schema_dir.as_deref(), BMS_APPS_SCHEMA, "pipeline-light")
                    .as_deref()
                    .map(str::trim),
                Some("'pipeline_default_light'" | "'pipeline_backdrop'")
            ) {
                let _ = gsettings_set(
                    schema_dir.as_deref(),
                    BMS_APPS_SCHEMA,
                    "pipeline-light",
                    &format!("'{BMS_RC_GLASS_PIPELINE}'"),
                );
            }
            if gsettings_get(schema_dir.as_deref(), BMS_APPS_SCHEMA, "pipeline-dark")
                .as_deref()
                .map(str::trim)
                == Some("'pipeline_default'")
            {
                let _ = gsettings_set(
                    schema_dir.as_deref(),
                    BMS_APPS_SCHEMA,
                    "pipeline-dark",
                    &format!("'{BMS_RC_GLASS_PIPELINE}'"),
                );
            }
        }
    }
    Ok(probe_blur_my_shell())
}

/// Opens `Blur my Shell`'s native GNOME extension preferences window.
pub fn open_blur_my_shell_prefs() -> Result<()> {
    if Command::new("gnome-extensions")
        .args(["prefs", BMS_UUID])
        .status()
        .is_ok_and(|status| status.success())
    {
        return Ok(());
    }
    let out = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--dest",
            "org.gnome.Shell.Extensions",
            "--object-path",
            "/org/gnome/Shell/Extensions",
            "--method",
            "org.gnome.Shell.Extensions.OpenExtensionPrefs",
            BMS_UUID,
            "",
            "{}",
        ])
        .output()
        .context("failed to open Blur my Shell preferences")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("failed to open Blur my Shell preferences: {}", stderr.trim());
    }
    Ok(())
}

fn gsettings_get(schema_dir: Option<&Path>, schema: &str, key: &str) -> Option<String> {
    let mut cmd = Command::new("gsettings");
    if let Some(dir) = schema_dir {
        cmd.arg("--schemadir").arg(dir);
    }
    let out = cmd.args(["get", schema, key]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    std::str::from_utf8(&out.stdout).ok().map(str::to_owned)
}

fn gsettings_set(schema_dir: Option<&Path>, schema: &str, key: &str, value: &str) -> Result<()> {
    let mut cmd = Command::new("gsettings");
    if let Some(dir) = schema_dir {
        cmd.arg("--schemadir").arg(dir);
    }
    let out = cmd
        .args(["set", schema, key, value])
        .output()
        .context("failed to run gsettings set")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("gsettings set {schema} {key} failed: {}", stderr.trim());
    }
    Ok(())
}

fn is_app_entry(entry: &str) -> bool {
    let name = entry.strip_prefix('\'').and_then(|s| s.strip_suffix('\''))
        .or_else(|| entry.strip_prefix('"').and_then(|s| s.strip_suffix('"')));
    name.is_some_and(|s| s.eq_ignore_ascii_case(APP_WM_CLASS))
}

fn updated_app_list(raw: &str, listed: bool) -> Result<Option<String>> {
    let mut entries = parse_gsettings_str_list(raw)?;
    if entries.iter().any(|s| is_app_entry(s)) == listed {
        return Ok(None);
    }
    let app_entry = format!("'{APP_WM_CLASS}'");
    if listed {
        entries.push(&app_entry);
    } else {
        entries.retain(|s| !is_app_entry(s));
    }
    Ok(Some(format!("[{}]", entries.join(", "))))
}

fn ensure_rc_glass_pipeline(raw: &str) -> Result<Option<String>> {
    let trimmed = raw.trim();
    let trimmed = trimmed.strip_prefix("@a{sa{sv}} ").unwrap_or(trimmed);
    let inner = trimmed
        .strip_prefix('{')
        .and_then(|s| s.strip_suffix('}'))
        .context("expected a GSettings pipelines dict")?
        .trim();
    if has_gvariant_dict_key(inner, BMS_RC_GLASS_PIPELINE) {
        return Ok(None);
    }
    if inner.is_empty() {
        Ok(Some(format!("{{{BMS_RC_GLASS_PIPELINE_ENTRY}}}")))
    } else {
        Ok(Some(format!("{{{inner}, {BMS_RC_GLASS_PIPELINE_ENTRY}}}")))
    }
}

fn has_gvariant_dict_key(inner: &str, key: &str) -> bool {
    let mut depth = 0usize;
    let mut quote = None;
    let mut escaped = false;
    let mut key_start = Some(0usize);

    for (idx, ch) in inner.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if ch == '\\' {
                escaped = true;
            } else if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            '{' | '[' | '(' => depth += 1,
            '}' | ']' | ')' => depth = depth.saturating_sub(1),
            ':' if depth == 0 => {
                if let Some(start) = key_start.take() {
                    let candidate = inner[start..idx].trim();
                    let unquoted = candidate
                        .strip_prefix('\'')
                        .and_then(|s| s.strip_suffix('\''))
                        .or_else(|| candidate.strip_prefix('"').and_then(|s| s.strip_suffix('"')));
                    if unquoted == Some(key) {
                        return true;
                    }
                }
            }
            ',' if depth == 0 => key_start = Some(idx + ch.len_utf8()),
            _ => {}
        }
    }
    false
}

// Keep GVariant string literals intact: another app's class can contain a comma or a quote.
fn parse_gsettings_str_list(raw: &str) -> Result<Vec<&str>> {
    let raw = raw.trim().strip_prefix("@as ").unwrap_or(raw.trim());
    let values = raw.strip_prefix('[').and_then(|s| s.strip_suffix(']')).context("expected a GSettings string list")?;
    let mut quote = None;
    let mut escaped = false;
    Ok(values.split(|ch| {
        if escaped {
            escaped = false;
        } else if quote == Some(ch) {
            quote = None;
        } else if quote.is_some() {
            escaped = ch == '\\';
        } else if ch == '\'' || ch == '"' {
            quote = Some(ch);
        } else {
            return ch == ',';
        }
        false
    }).map(str::trim).filter(|s| !s.is_empty()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gsettings_str_list_roundtrip() {
        assert!(parse_gsettings_str_list("@as []").unwrap().is_empty());
        assert!(parse_gsettings_str_list("[]").unwrap().is_empty());
        let both = "['Plank', 'remote-control']";
        assert_eq!(parse_gsettings_str_list(both).unwrap(), ["'Plank'", "'remote-control'"]);
        assert_eq!(updated_app_list("['Plank']", true).unwrap().as_deref(), Some(both));
        assert_eq!(updated_app_list(both, false).unwrap().as_deref(), Some("['Plank']"));
        assert_eq!(updated_app_list("['REMOTE-CONTROL']", false).unwrap().as_deref(), Some("[]"));
        assert_eq!(updated_app_list(both, true).unwrap(), None);
        assert_eq!(updated_app_list("@as []", false).unwrap(), None);
        let others = r#"['A,B', "Sam's app", 'a\\b', "'remote-control'"]"#;
        let added = updated_app_list(others, true).unwrap().unwrap();
        assert_eq!(updated_app_list(&added, false).unwrap().as_deref(), Some(others));
    }

    #[test]
    fn ensure_rc_glass_pipeline_preserves_existing() {
        let expected_empty = format!("{{{BMS_RC_GLASS_PIPELINE_ENTRY}}}");
        assert_eq!(
            ensure_rc_glass_pipeline("@a{sa{sv}} {}").unwrap().as_deref(),
            Some(expected_empty.as_str())
        );
        assert_eq!(
            ensure_rc_glass_pipeline("{}").unwrap().as_deref(),
            Some(expected_empty.as_str())
        );

        let default = "{'pipeline_default': {'name': <'Default'>, 'effects': <[<{'type': <'dual_kawase_blur'>, 'id': <'effect_0'>, 'params': <{'unscaled_radius': <30>, 'brightness': <0.6>}>}>]>}}";
        let inserted = ensure_rc_glass_pipeline(default).unwrap().unwrap();
        assert!(inserted.starts_with("{'pipeline_default': "));
        assert!(inserted.contains(BMS_RC_GLASS_PIPELINE_ENTRY));
        assert_eq!(ensure_rc_glass_pipeline(&inserted).unwrap(), None);

        let custom = "{'pipeline_rc_glass': {'name': <'Custom'>, 'effects': <[<{'type': <'dual_kawase_blur'>, 'id': <'custom'>, 'params': <{'unscaled_radius': <60>, 'brightness': <1>}>}>]>}}";
        assert_eq!(ensure_rc_glass_pipeline(custom).unwrap(), None);

        let nested_name = "{'pipeline_other': {'name': <'pipeline_rc_glass'>, 'effects': <[]>}}";
        assert!(ensure_rc_glass_pipeline(nested_name).unwrap().is_some());
    }

    #[test]
    fn parse_hyprland_blur_option() {
        assert!(parse_hyprland_blur_enabled(r#"{"option":"decoration:blur:enabled","int":1}"#));
        assert!(!parse_hyprland_blur_enabled(r#"{"option":"decoration:blur:enabled","int":0}"#));
        assert!(parse_hyprland_blur_enabled("invalid"));
    }

    #[test]
    fn backend_roundtrip() {
        for b in [
            BlurBackend::Unknown,
            BlurBackend::KwinWayland,
            BlurBackend::KwinX11,
            BlurBackend::Hyprland,
            BlurBackend::GnomeBlurMyShell,
            BlurBackend::Unsupported,
        ] {
            assert_eq!(BlurBackend::from_u8(b as u8), b);
            assert!(!b.label().is_empty());
        }
    }
}
