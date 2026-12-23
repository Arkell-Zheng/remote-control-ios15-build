//! Linux: executable path helpers and XDG desktop autostart (no Windows service).

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

pub fn live_exe() -> std::io::Result<PathBuf> {
    std::env::current_exe()
}

pub fn service_exe() -> Option<PathBuf> {
    None
}

pub fn service_data_dir() -> Option<PathBuf> {
    None
}

pub fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

pub fn service_running() -> Option<bool> {
    None
}

pub fn can_control_service() -> bool {
    false
}

pub fn start_service() -> Result<()> {
    bail!("the background service is Windows only")
}

pub fn stop_service_now() -> Result<()> {
    Ok(())
}

pub fn restart_service() -> Result<()> {
    bail!("the background service is Windows only")
}

fn autostart_desktop() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("autostart").join("remote-control.desktop"))
}

pub fn set_auto_start(auto: bool) -> Result<()> {
    set_autostart(&live_exe()?, auto)
}

pub fn set_autostart(exe: &Path, on: bool) -> Result<()> {
    let Some(path) = autostart_desktop() else {
        bail!("cannot determine XDG autostart directory");
    };
    if !on {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e).with_context(|| format!("remove {}", path.display())),
        };
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    let body = format!(
        "[Desktop Entry]\nType=Application\nName=Remote Control\nExec=\"{}\" lobby --hidden\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        exe.display()
    );
    std::fs::write(&path, body).with_context(|| format!("write {}", path.display()))
}

pub fn auto_start_enabled() -> bool {
    autostart_desktop().is_some_and(|p| p.exists())
}

pub fn current_process_is_system() -> bool {
    false
}

pub fn process_image_path(_pid: u32) -> Option<PathBuf> {
    None
}

pub fn service_pid() -> Option<u32> {
    None
}

pub fn spawn_in_active_console_user(_exe: &Path) -> Result<u32> {
    bail!("the background service is Windows only")
}

pub fn stop_service_and_wait_exit() -> Result<Option<u32>> {
    Ok(None)
}

pub fn start_service_fresh() -> Result<u32> {
    bail!("the background service is Windows only")
}