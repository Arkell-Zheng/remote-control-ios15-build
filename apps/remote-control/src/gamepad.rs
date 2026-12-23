//! Virtual XInput gamepad host (ViGEmBus) and physical gamepad viewer (`gilrs`).
//!
//! Host side (`GamepadHost`): lazily connects to ViGEmBus on first active
//! `GamepadState`, reconciles up to 4 virtual `Xbox360Wired` controllers against
//! `active_mask`, forwards rumble notifications back over the control channel
//! (throttled to ~30 Hz, with `(0, 0)` sent immediately), and unplugs all
//! controllers on `release_all()` / `Drop`.
//!
//! Viewer side (`GamepadViewer`): polls local physical gamepads via `gilrs` at
//! ~125 Hz only while the viewer window is focused, normalizes axes/triggers
//! with a ±5% stick deadzone, sends change-triggered `Msg::GamepadState`
//! snapshots (0 traffic when idle), and plays incoming `Msg::GamepadRumble`
//! feedback via force-feedback effects.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use tokio::sync::mpsc;
use vigem_client::{Client, TargetId, XButtons, XGamepad, Xbox360Wired};

use crate::log;
use crate::proto::{GDRIVER_NOT_INSTALLED, GamepadState, MAX_GAMEPAD_SLOTS, Msg};

pub use crate::gamepad_viewer::GamepadViewer;

/// Official ViGEmBus GitHub repository.
pub const VIGEMBUS_REPO_URL: &str = "https://github.com/nefarius/ViGEmBus";

/// Official ViGEmBus v1.22.0 installer from Nefarius GitHub releases.
pub const VIGEMBUS_INSTALLER_URL: &str =
    "https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe";

/// Minimum interval for strength changes while the motors are running (~30 Hz).
const RUMBLE_THROTTLE: Duration = Duration::from_millis(33);

/// Windows `CREATE_NO_WINDOW` process creation flag.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Guards against concurrent ViGEmBus driver install/uninstall operations.
static DRIVER_INSTALLING: AtomicBool = AtomicBool::new(false);

/// Last error reported by `install_driver()` or `uninstall_driver()`.
static LAST_DRIVER_ERROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Returns `true` if a ViGEmBus installation or uninstallation is currently running.
pub fn is_driver_installing() -> bool {
    DRIVER_INSTALLING.load(Ordering::Acquire)
}

/// Returns the last driver install/uninstall error, if any.
pub fn last_driver_error() -> Option<String> {
    LAST_DRIVER_ERROR.lock().ok().and_then(|g| g.clone())
}

fn set_last_driver_error(err: Option<String>) {
    if let Ok(mut g) = LAST_DRIVER_ERROR.lock() {
        *g = err;
    }
}

/// Probes whether the ViGEmBus kernel driver is installed and reachable.
pub fn driver_installed() -> bool {
    Client::connect().is_ok()
}

struct InstallGuard;

impl Drop for InstallGuard {
    fn drop(&mut self) {
        DRIVER_INSTALLING.store(false, Ordering::Release);
    }
}

/// Downloads and silently installs the official ViGEmBus driver.
///
/// Idempotent: returns `Ok(())` immediately if ViGEmBus is already installed.
/// When running elevated (e.g. as a Windows service or Administrator), runs the
/// installer silently with `/qn /norestart`. Otherwise invokes `ShellExecuteW`
/// with the `runas` verb to prompt UAC and waits for the driver to appear.
pub async fn install_driver() -> Result<()> {
    if driver_installed() {
        set_last_driver_error(None);
        log!("gamepad: ViGEmBus driver is already installed");
        return Ok(());
    }
    if DRIVER_INSTALLING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        bail!("ViGEmBus driver operation is already in progress");
    }
    let _guard = InstallGuard;
    set_last_driver_error(None);
    let res = install_driver_inner().await;
    if let Err(ref e) = res {
        set_last_driver_error(Some(format!("{e:#}")));
    }
    res
}

fn build_installer_http_client(no_proxy: bool) -> Result<reqwest::Client> {
    let tls = rc_relay::tls::ca()
        .client_config(iroh_relay::tls::default_provider())
        .context("TLS setup for ViGEmBus download")?;
    let mut builder = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .user_agent(format!("remote-control/{}", crate::update::APP_VERSION))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(120));
    if no_proxy {
        builder = builder.no_proxy();
    }
    builder.build().context("build HTTP client")
}

async fn download_installer(client: &reqwest::Client) -> Result<bytes::Bytes> {
    let resp = client
        .get(VIGEMBUS_INSTALLER_URL)
        .send()
        .await
        .context("download ViGEmBus installer")?
        .error_for_status()
        .context("ViGEmBus download HTTP error")?;
    let bytes = resp.bytes().await.context("read ViGEmBus installer body")?;
    if bytes.is_empty() {
        bail!("downloaded ViGEmBus installer is empty");
    }
    Ok(bytes)
}

async fn install_driver_inner() -> Result<()> {
    let http = build_installer_http_client(false)?;
    log!("gamepad: downloading ViGEmBus installer from {VIGEMBUS_INSTALLER_URL}");
    let bytes = match download_installer(&http).await {
        Ok(b) => b,
        Err(err) => {
            log!("gamepad: ViGEmBus download via system proxy failed ({err:#}), retrying direct");
            let direct = build_installer_http_client(true)?;
            download_installer(&direct).await?
        }
    };

    let exe_path: PathBuf = std::env::temp_dir().join(format!(
        "ViGEmBus_1.22.0_x64_x86_arm64_{}.exe",
        std::process::id()
    ));
    tokio::task::spawn_blocking({
        let exe_path = exe_path.clone();
        move || std::fs::write(&exe_path, &bytes).context("write ViGEmBus installer to temp dir")
    })
    .await
    .context("write installer task panicked")??;

    let elevated = crate::vdisplay_driver::is_elevated();
    let run_res = tokio::task::spawn_blocking({
        let exe_path = exe_path.clone();
        move || -> Result<()> {
            if elevated {
                log!("gamepad: running ViGEmBus installer silently (/qn /norestart)");
                let status = std::process::Command::new(&exe_path)
                    .args(["/qn", "/norestart"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .status()
                    .context("launch ViGEmBus installer")?;
                let code = status.code().unwrap_or(-1);
                // 0 = success, 3010 = success (reboot recommended)
                if code != 0 && code != 3010 {
                    bail!("ViGEmBus installer exited with code {code}");
                }
            } else {
                log!("gamepad: launching ViGEmBus installer via ShellExecuteW (runas)");
                launch_elevated_cmd(&exe_path.to_string_lossy(), "/qn /norestart")?;
            }

            let wait_secs = if elevated { 10 } else { 30 };
            let deadline = Instant::now() + Duration::from_secs(wait_secs);
            while Instant::now() < deadline {
                if driver_installed() {
                    log!("gamepad: ViGEmBus driver installed and ready");
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(250));
            }
            bail!("ViGEmBus installer finished but driver is not responding yet")
        }
    })
    .await
    .context("ViGEmBus install task panicked")?;

    let _ = std::fs::remove_file(&exe_path);
    run_res
}

/// Uninstalls the ViGEmBus driver using its registered Windows Uninstall entry.
///
/// Idempotent: returns `Ok(())` immediately if ViGEmBus is not installed.
pub async fn uninstall_driver() -> Result<()> {
    if !driver_installed() {
        set_last_driver_error(None);
        log!("gamepad: ViGEmBus driver is not installed");
        return Ok(());
    }
    if DRIVER_INSTALLING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        bail!("ViGEmBus driver operation is already in progress");
    }
    let _guard = InstallGuard;
    set_last_driver_error(None);

    let elevated = crate::vdisplay_driver::is_elevated();
    let res = tokio::task::spawn_blocking(move || -> Result<()> {
        let (raw, quiet) = find_vigembus_uninstall_string().ok_or_else(|| {
            anyhow!(
                "{}",
                crate::i18n::tr(
                    "未在系统卸载列表中找到 ViGEmBus，请通过「系统设置 → 应用」手动卸载",
                    "ViGEmBus uninstall entry was not found; please uninstall it from Windows Settings → Apps",
                )
            )
        })?;
        let (exe, args) = parse_uninstall_command(&raw, quiet)
            .ok_or_else(|| anyhow!("unrecognized ViGEmBus uninstall command: {raw}"))?;

        if elevated {
            log!("gamepad: uninstalling ViGEmBus silently ({exe} {args})");
            let status = std::process::Command::new(&exe)
                .raw_arg(&args)
                .creation_flags(CREATE_NO_WINDOW)
                .status()
                .context("launch ViGEmBus uninstaller")?;
            let code = status.code().unwrap_or(-1);
            if code != 0 && code != 3010 {
                bail!("ViGEmBus uninstaller exited with code {code}");
            }
        } else {
            log!("gamepad: launching ViGEmBus uninstaller via ShellExecuteW (runas)");
            launch_elevated_cmd(&exe, &args)?;
        }

        let wait_secs = if elevated { 15 } else { 30 };
        let deadline = Instant::now() + Duration::from_secs(wait_secs);
        while Instant::now() < deadline {
            if !driver_installed() {
                log!("gamepad: ViGEmBus driver uninstalled");
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        bail!(
            "{}",
            crate::i18n::tr(
                "ViGEmBus 卸载程序已结束，但驱动仍在运行（可能需要重启电脑）",
                "ViGEmBus uninstaller finished, but the driver is still active (a reboot may be required)",
            )
        )
    })
    .await
    .context("ViGEmBus uninstall task panicked")?;

    if let Err(ref e) = res {
        set_last_driver_error(Some(format!("{e:#}")));
    }
    res
}

fn find_vigembus_uninstall_string() -> Option<(String, bool)> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
        RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
    };
    use windows::core::PCWSTR;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn read_reg_string(hkey: HKEY, name: &str) -> Option<String> {
        let wname = wide(name);
        let mut kind = REG_VALUE_TYPE::default();
        let mut len: u32 = 0;
        let status = unsafe {
            RegQueryValueExW(hkey, PCWSTR(wname.as_ptr()), None, Some(&mut kind), None, Some(&mut len))
        };
        if status.is_err() || len == 0 || (kind != REG_SZ && kind != REG_EXPAND_SZ) {
            return None;
        }
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        let mut out_len = (buf.len() * 2) as u32;
        let status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(wname.as_ptr()),
                None,
                Some(&mut kind),
                Some(buf.as_mut_ptr() as *mut u8),
                Some(&mut out_len),
            )
        };
        if status.is_err() {
            return None;
        }
        let n = (out_len as usize) / 2;
        let slice = &buf[..n.min(buf.len())];
        let trimmed = slice.iter().position(|&c| c == 0).map_or(slice, |i| &slice[..i]);
        let s = String::from_utf16_lossy(trimmed).trim().to_string();
        (!s.is_empty()).then_some(s)
    }

    const ROOTS: [&str; 2] = [
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ];
    for root_path in ROOTS {
        let wroot = wide(root_path);
        let mut root_key = HKEY::default();
        if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, PCWSTR(wroot.as_ptr()), Some(0), KEY_READ, &mut root_key) }.is_err() {
            continue;
        }
        let mut idx = 0u32;
        let mut name_buf = [0u16; 256];
        loop {
            let mut name_len = name_buf.len() as u32;
            let enum_res = unsafe {
                RegEnumKeyExW(
                    root_key,
                    idx,
                    Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                )
            };
            if enum_res.is_err() {
                break;
            }
            idx += 1;
            let mut sub_key = HKEY::default();
            let sub_open = unsafe {
                RegOpenKeyExW(root_key, PCWSTR(name_buf.as_ptr()), Some(0), KEY_READ, &mut sub_key)
            };
            if sub_open.is_err() {
                continue;
            }
            let matched = read_reg_string(sub_key, "DisplayName")
                .is_some_and(|dn| dn.to_ascii_lowercase().contains("vigembus"));
            let found = if matched {
                read_reg_string(sub_key, "QuietUninstallString")
                    .map(|s| (s, true))
                    .or_else(|| read_reg_string(sub_key, "UninstallString").map(|s| (s, false)))
            } else {
                None
            };
            unsafe {
                let _ = RegCloseKey(sub_key);
            }
            if found.is_some() {
                unsafe {
                    let _ = RegCloseKey(root_key);
                }
                return found;
            }
        }
        unsafe {
            let _ = RegCloseKey(root_key);
        }
    }
    None
}

/// Parses a Windows registry `UninstallString` / `QuietUninstallString` into `(exe, args)`
/// suitable for silent unattended uninstallation.
fn parse_uninstall_command(raw: &str, quiet: bool) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("msiexec") {
        let start = trimmed.find('{')?;
        let end = trimmed[start..].find('}')? + start + 1;
        let guid = &trimmed[start..end];
        return Some(("msiexec.exe".into(), format!("/x {guid} /qn /norestart")));
    }

    let (exe, rest) = if let Some(after_quote) = trimmed.strip_prefix('"') {
        let end_quote = after_quote.find('"')?;
        (&after_quote[..end_quote], after_quote[end_quote + 1..].trim())
    } else if let Some(pos) = lower.find(".exe") {
        let end = pos + 4;
        (&trimmed[..end], trimmed[end..].trim())
    } else {
        match trimmed.split_once(char::is_whitespace) {
            Some((e, r)) => (e, r.trim()),
            None => (trimmed, ""),
        }
    };
    if exe.is_empty() {
        return None;
    }

    let rest_lower = rest.to_ascii_lowercase();
    let already_quiet = quiet
        || rest_lower.contains("/qn")
        || rest_lower.contains("/quiet")
        || rest_lower.contains("/silent")
        || rest_lower.split_whitespace().any(|t| t == "/s");
    let args = if already_quiet {
        rest.to_string()
    } else if rest.is_empty() {
        "/uninstall /qn /norestart".to_string()
    } else {
        format!("{rest} /qn /norestart")
    };
    Some((exe.to_string(), args))
}

fn launch_elevated_cmd(exe: &str, params: &str) -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_HIDE};
    use windows::core::PCWSTR;

    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    let verb = wide(OsStr::new("runas"));
    let file = wide(OsStr::new(exe));
    let wparams = wide(OsStr::new(params));
    let r = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(wparams.as_ptr()),
            PCWSTR::null(),
            SW_HIDE,
        )
    };
    if (r.0 as isize) <= 32 {
        return Err(anyhow!(
            "ShellExecuteW(runas) failed ({})",
            r.0 as isize
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Host-side virtual gamepad manager (ViGEmBus)
// ---------------------------------------------------------------------------

#[derive(Default)]
struct RumbleGate {
    last_sent: Option<((u8, u8), Instant)>,
}

impl RumbleGate {
    fn should_send(&mut self, motors: (u8, u8), now: Instant) -> bool {
        if let Some((last, sent_at)) = self.last_sent {
            if last == motors {
                return false;
            }
            // Preserve both edges of a pulse. XInput may send the start only once.
            if last != (0, 0) && motors != (0, 0) && now.duration_since(sent_at) < RUMBLE_THROTTLE {
                return false;
            }
        }
        self.last_sent = Some((motors, now));
        true
    }
}

struct VirtualSlot {
    target: Xbox360Wired<Arc<Client>>,
    notif_thread: Option<std::thread::JoinHandle<()>>,
}

impl VirtualSlot {
    fn unplug_and_join(mut self) {
        let _ = self.target.update(&XGamepad::default());
        let _ = self.target.unplug();
        drop(self.target);
        if let Some(handle) = self.notif_thread.take() {
            let _ = handle.join();
        }
    }
}

/// Manages up to 4 virtual Xbox 360 controllers via ViGEmBus on the host.
pub struct GamepadHost {
    client: Option<Arc<Client>>,
    slots: [Option<VirtualSlot>; MAX_GAMEPAD_SLOTS],
    rumble_tx: mpsc::UnboundedSender<Msg>,
    driver_missing_notified: bool,
}

impl GamepadHost {
    /// Creates a new idle `GamepadHost`. Does NOT connect to ViGEmBus until the
    /// first active `GamepadState` arrives.
    pub fn new(rumble_tx: mpsc::UnboundedSender<Msg>) -> Self {
        Self {
            client: None,
            slots: [None, None, None, None],
            rumble_tx,
            driver_missing_notified: false,
        }
    }

    /// Resets the one-shot missing-driver notification flag (e.g. after a
    /// driver installation completes).
    pub fn reset_driver_notice(&mut self) {
        self.driver_missing_notified = false;
    }

    /// Returns how many virtual controller slots are currently plugged in.
    #[cfg(test)]
    pub fn active_slot_count(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    /// Reconciles active slots and applies a `GamepadState` snapshot.
    pub fn apply(&mut self, state: GamepadState) {
        let active_mask = state.active_mask & 0x0F;

        // If no slots are active, never lazily connect to ViGEmBus; just unplug
        // any previously active slots.
        if active_mask == 0 {
            self.reconcile_unplug_only(0);
            return;
        }

        if self.client.is_none() {
            match Client::connect() {
                Ok(c) => {
                    log!("gamepad: connected to ViGEmBus driver");
                    self.client = Some(Arc::new(c));
                    self.driver_missing_notified = false;
                }
                Err(e) => {
                    if !self.driver_missing_notified {
                        self.driver_missing_notified = true;
                        log!("gamepad: ViGEmBus driver unavailable: {e:?}");
                        let _ = self.rumble_tx.send(Msg::GamepadDriverStatus {
                            status: GDRIVER_NOT_INSTALLED,
                            error: format!("ViGEmBus driver not installed ({e:?})"),
                        });
                    }
                    return;
                }
            }
        }

        // First unplug any slots cleared in `active_mask`.
        self.reconcile_unplug_only(active_mask);

        // Plug in any newly active slots.
        let Some(client) = self.client.clone() else {
            return;
        };
        for slot_idx in 0..MAX_GAMEPAD_SLOTS {
            let want = (active_mask & (1u8 << slot_idx)) != 0;
            if want && self.slots[slot_idx].is_none() {
                match Self::plug_slot(&client, slot_idx as u8, self.rumble_tx.clone()) {
                    Ok(vslot) => {
                        log!("gamepad: plugged in virtual Xbox 360 controller slot {slot_idx}");
                        self.slots[slot_idx] = Some(vslot);
                    }
                    Err(e) => {
                        log!("gamepad: failed to plug in slot {slot_idx}: {e:#}");
                    }
                }
            }
        }

        // Update the target slot state.
        let idx = state.slot as usize;
        if idx < MAX_GAMEPAD_SLOTS
            && let Some(vslot) = self.slots[idx].as_mut()
        {
            let report = XGamepad {
                buttons: XButtons(state.buttons),
                left_trigger: state.lt,
                right_trigger: state.rt,
                thumb_lx: state.lx,
                thumb_ly: state.ly,
                thumb_rx: state.rx,
                thumb_ry: state.ry,
            };
            if let Err(e) = vslot.target.update(&report) {
                log!("gamepad: slot {idx} update failed: {e:?}");
            }
        }
    }

    fn reconcile_unplug_only(&mut self, active_mask: u8) {
        for slot_idx in 0..MAX_GAMEPAD_SLOTS {
            let want = (active_mask & (1u8 << slot_idx)) != 0;
            if !want && let Some(vslot) = self.slots[slot_idx].take() {
                log!("gamepad: unplugging virtual Xbox 360 controller slot {slot_idx}");
                vslot.unplug_and_join();
            }
        }
    }

    fn plug_slot(
        client: &Arc<Client>,
        slot: u8,
        rumble_tx: mpsc::UnboundedSender<Msg>,
    ) -> Result<VirtualSlot> {
        let mut target = Xbox360Wired::new(client.clone(), TargetId::XBOX360_WIRED);
        target
            .plugin()
            .map_err(|e| anyhow!("ViGEm plugin failed: {e:?}"))?;
        target
            .wait_ready()
            .map_err(|e| anyhow!("ViGEm wait_ready failed: {e:?}"))?;

        let notif_thread = match target.request_notification() {
            Ok(req) => {
                let mut gate = RumbleGate::default();
                Some(req.spawn_thread(move |_reqn, notif| {
                    let motors = (notif.large_motor, notif.small_motor);
                    if !gate.should_send(motors, Instant::now()) {
                        return;
                    }
                    let _ = rumble_tx.send(Msg::GamepadRumble {
                        slot,
                        large_motor: notif.large_motor,
                        small_motor: notif.small_motor,
                    });
                }))
            }
            Err(e) => {
                log!("gamepad: slot {slot} rumble notification unavailable: {e:?}");
                None
            }
        };

        Ok(VirtualSlot {
            target,
            notif_thread,
        })
    }

    /// Zeroes out and unplugs all virtual controllers.
    pub fn release_all(&mut self) {
        for slot_idx in 0..MAX_GAMEPAD_SLOTS {
            if let Some(vslot) = self.slots[slot_idx].take() {
                log!("gamepad: releasing virtual Xbox 360 controller slot {slot_idx}");
                vslot.unplug_and_join();
            }
        }
    }
}

impl Drop for GamepadHost {
    fn drop(&mut self) {
        self.release_all();
    }
}

// ---------------------------------------------------------------------------
// Unit & live host smoke tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::{GP_A, GP_DPAD_UP, GP_RB, GP_X};
    use crate::view::CtrlTx;

    #[test]
    fn rumble_gate_preserves_start_and_stop_but_throttles_strength_changes() {
        let mut gate = RumbleGate::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(gate.should_send((0, 0), at(0))); // Initial ViGEm notification.
        assert!(gate.should_send((195, 97), at(1)));
        assert!(!gate.should_send((195, 97), at(2)));
        assert!(!gate.should_send((110, 45), at(3)));
        assert!(gate.should_send((0, 0), at(4)));
        assert!(!gate.should_send((0, 0), at(5)));
        assert!(gate.should_send((195, 97), at(6)));
        assert!(!gate.should_send((110, 45), at(38)));
        assert!(gate.should_send((110, 45), at(39)));
    }

    #[test]
    fn parse_uninstall_command_handles_msi_and_exe_variants() {
        assert_eq!(
            parse_uninstall_command("MsiExec.exe /I{12345678-1234-1234-1234-123456789ABC}", false),
            Some((
                "msiexec.exe".into(),
                "/x {12345678-1234-1234-1234-123456789ABC} /qn /norestart".into()
            ))
        );
        assert_eq!(
            parse_uninstall_command("MsiExec.exe /X{ABCD-1234}", true),
            Some(("msiexec.exe".into(), "/x {ABCD-1234} /qn /norestart".into()))
        );
        assert_eq!(
            parse_uninstall_command(r#""C:\ProgramData\Package Cache\ViGEmBus.exe" /uninstall"#, false),
            Some((
                r"C:\ProgramData\Package Cache\ViGEmBus.exe".into(),
                "/uninstall /qn /norestart".into()
            ))
        );
        assert_eq!(
            parse_uninstall_command(r#""C:\ProgramData\Package Cache\ViGEmBus.exe" /uninstall /quiet"#, true),
            Some((
                r"C:\ProgramData\Package Cache\ViGEmBus.exe".into(),
                "/uninstall /quiet".into()
            ))
        );
        assert_eq!(
            parse_uninstall_command(r"C:\Tools\ViGEmBus.exe", false),
            Some((r"C:\Tools\ViGEmBus.exe".into(), "/uninstall /qn /norestart".into()))
        );
        assert_eq!(parse_uninstall_command("   ", false), None);
    }

    #[test]
    fn gamepad_host_live_vigem_smoke() {
        if !driver_installed() {
            eprintln!("ViGEmBus driver not installed on this machine; skipping live plug-in smoke test");
            return;
        }
        let (tx, _rx) = mpsc::unbounded_channel();
        let mut host = GamepadHost::new(tx);
        assert_eq!(host.active_slot_count(), 0);

        // Sending active_mask == 0 must stay lazy and plug in nothing.
        host.apply(GamepadState::default());
        assert_eq!(host.active_slot_count(), 0);

        // Plug in slot 0 and push button + stick state.
        host.apply(GamepadState {
            slot: 0,
            active_mask: 0b0001,
            buttons: GP_A | GP_RB,
            lt: 128,
            rt: 255,
            lx: 16384,
            ly: -16384,
            rx: 0,
            ry: 32767,
        });
        assert_eq!(host.active_slot_count(), 1);

        // Unplug via active_mask == 0.
        host.apply(GamepadState {
            slot: 0,
            active_mask: 0,
            ..Default::default()
        });
        assert_eq!(host.active_slot_count(), 0);

        // Plug in again and verify release_all() cleans up cleanly.
        host.apply(GamepadState {
            slot: 0,
            active_mask: 0b0001,
            buttons: GP_X,
            ..Default::default()
        });
        assert_eq!(host.active_slot_count(), 1);
        host.release_all();
        assert_eq!(host.active_slot_count(), 0);
    }

    #[test]
    fn gamepad_host_xinput_readback_and_rumble_e2e() {
        if !driver_installed() {
            eprintln!("ViGEmBus driver not installed; skipping XInput E2E readback test");
            return;
        }
        #[repr(C)]
        #[derive(Default, Copy, Clone)]
        struct XInputGamepad {
            buttons: u16,
            left_trigger: u8,
            right_trigger: u8,
            thumb_lx: i16,
            thumb_ly: i16,
            thumb_rx: i16,
            thumb_ry: i16,
        }
        #[repr(C)]
        #[derive(Default, Copy, Clone)]
        struct XInputState {
            packet_number: u32,
            gamepad: XInputGamepad,
        }
        #[repr(C)]
        #[derive(Default, Copy, Clone)]
        struct XInputVibration {
            left_motor_speed: u16,
            right_motor_speed: u16,
        }
        type GetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
        type SetStateFn = unsafe extern "system" fn(u32, *mut XInputVibration) -> u32;

        let lib = unsafe {
            windows::Win32::System::LibraryLoader::LoadLibraryW(windows::core::w!("xinput1_4.dll"))
        }
        .expect("load xinput1_4.dll");
        let get_state: GetStateFn = unsafe {
            let p = windows::Win32::System::LibraryLoader::GetProcAddress(
                lib,
                windows::core::s!("XInputGetState"),
            )
            .expect("XInputGetState");
            std::mem::transmute(p)
        };
        let set_state: SetStateFn = unsafe {
            let p = windows::Win32::System::LibraryLoader::GetProcAddress(
                lib,
                windows::core::s!("XInputSetState"),
            )
            .expect("XInputSetState");
            std::mem::transmute(p)
        };

        // Record which XInput user indices are already occupied before we plug in.
        let mut before = [false; 4];
        for i in 0..4u32 {
            let mut st = XInputState::default();
            before[i as usize] = unsafe { get_state(i, &mut st) } == 0;
        }

        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut host = GamepadHost::new(tx);
        let expected = GamepadState {
            slot: 0,
            active_mask: 0b0001,
            buttons: GP_A | GP_RB | GP_DPAD_UP,
            lt: 200,
            rt: 100,
            lx: 16000,
            ly: -12000,
            rx: -8000,
            ry: 24000,
        };
        host.apply(expected);

        // Wait up to 1.5s for Windows PnP / XInput to enumerate our virtual controller and reflect state.
        let deadline = Instant::now() + Duration::from_millis(1500);
        let mut matched_idx = None;
        while Instant::now() < deadline {
            host.apply(expected);
            for i in 0..4u32 {
                if before[i as usize] {
                    continue;
                }
                let mut st = XInputState::default();
                if unsafe { get_state(i, &mut st) } == 0
                    && st.gamepad.buttons == expected.buttons
                    && st.gamepad.left_trigger == expected.lt
                    && st.gamepad.right_trigger == expected.rt
                    && st.gamepad.thumb_lx == expected.lx
                    && st.gamepad.thumb_ly == expected.ly
                    && st.gamepad.thumb_rx == expected.rx
                    && st.gamepad.thumb_ry == expected.ry
                {
                    matched_idx = Some(i);
                    break;
                }
            }
            if matched_idx.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let user_idx = matched_idx.expect("Windows XInputGetState did not observe injected virtual controller state");
        eprintln!("[E2E] Windows XInput user_index={user_idx} read back exact buttons/triggers/sticks!");

        // Trigger real XInputSetState vibration and verify ViGEmBus notification round-trips as Msg::GamepadRumble.
        let mut vib = XInputVibration {
            left_motor_speed: 50000,  // ~195/255
            right_motor_speed: 25000, // ~97/255
        };
        assert_eq!(unsafe { set_state(user_idx, &mut vib) }, 0);
        let rumble_deadline = Instant::now() + Duration::from_millis(1000);
        let mut got_rumble = None;
        while Instant::now() < rumble_deadline {
            if let Ok(Msg::GamepadRumble { slot, large_motor, small_motor }) = rx.try_recv() {
                if slot == 0 && large_motor > 150 && small_motor > 70 {
                    got_rumble = Some((large_motor, small_motor));
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        let (lm, sm) = got_rumble.expect("Did not receive Msg::GamepadRumble from XInputSetState");
        eprintln!("[E2E] Received Msg::GamepadRumble slot=0 large={lm} small={sm}!");

        // Stop vibration & unplug; verify XInput reports device disconnected (no ghost controller).
        let mut zero_vib = XInputVibration::default();
        let _ = unsafe { set_state(user_idx, &mut zero_vib) };
        host.release_all();

        let unplug_deadline = Instant::now() + Duration::from_millis(1000);
        let mut disconnected = false;
        while Instant::now() < unplug_deadline {
            let mut st = XInputState::default();
            if unsafe { get_state(user_idx, &mut st) } != 0 {
                disconnected = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        assert!(disconnected, "Virtual XInput controller remained connected after release_all()");
        eprintln!("[E2E] Confirmed XInput user_index={user_idx} cleanly unplugged!");
    }

    // Exercise the same query moved into poll_loop without needing a physical controller.
    #[test]
    fn two_window_poll_queries_isolate_detached_focus_release_and_close() {
        use crate::{audio::config::AudioSession, quality::QualitySession, window};
        use std::process::{Command, Stdio};
        use windows::Win32::{Foundation::{HWND, LPARAM, WPARAM},
            UI::WindowsAndMessaging::{SendMessageW, SetForegroundWindow, WM_CAPTURECHANGED}};
        const NAME: &str = "gamepad::tests::two_window_poll_queries_isolate_detached_focus_release_and_close";
        const CHILD: &str = "RC_TEST_GAMEPAD_PARENT_HWND";
        let state = |input| {
            let (tx, rx) = mpsc::unbounded_channel();
            (window::WindowState::new(CtrlTx::new(tx, Instant::now()), (160, 100), input, false), rx)
        };
        if let Ok(root) = std::env::var(CHILD) {
            window::set_parent(root.parse().unwrap());
            window::set_detached("secondary");
            window::create(state(false).0, "Gamepad test child", (160, 100)).unwrap();
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(12));
                window::close();
            });
            window::run_loop();
            return;
        }
        struct Owned(window::ViewerWindowHandle, GamepadViewer);
        impl Drop for Owned {
            fn drop(&mut self) {
                self.1.stop_inner();
                self.0.with(|| window::close_all_detached(Duration::from_millis(500)));
                self.0.close();
            }
        }
        let open = |name| {
            let (s, rx) = state(true);
            let dir = std::env::temp_dir().join(format!("rc-gamepad-test-{}", std::process::id()));
            let w = window::create_instance(s.clone(),
                QualitySession::at(dir.join("q"), name, None, None),
                AudioSession::at(dir.join("a"), name), name, (160, 100), true, || {}).unwrap();
            w.ready().unwrap();
            let poll = GamepadViewer::start_with_window(s.ctrl.clone(), s.focused.clone(),
                Arc::new(AtomicBool::new(true)), w.clone());
            (Owned(w, poll), s, rx)
        };
        let (b, bs, mut br) = open("Gamepad test B");
        let (a, a_state, mut ar) = open("Gamepad test A");
        let fh_a = a.0.with(window::this_window);
        let fh_b = b.0.with(window::this_window);
        let mut child = Command::new(std::env::current_exe().unwrap()).args(["--exact", NAME])
            .env(CHILD, fh_a.to_string()).stdin(Stdio::piped()).spawn().unwrap();
        let pid = child.id();
        let hub = crate::popout_link::ParentHub::default();
        let pipe = hub.writer(child.stdin.take().unwrap()).unwrap();
        a.0.with(|| window::track_detached("secondary".into(), child, pipe));

        let qa = GamepadViewer::window_focus(a.0.clone(), a_state.focused.clone());
        let qb = GamepadViewer::window_focus(b.0.clone(), bs.focused.clone());
        std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                a.0.with(|| window::focus_tracked_child(pid, "secondary"));
                if !a_state.focused.load(Ordering::Acquire) && qa().0 && !qb().0 { break; }
                assert!(Instant::now() < deadline, "A's detached child did not obtain group focus");
                std::thread::sleep(Duration::from_millis(10));
            }
            let ((_, siblings, epoch), before_b) = (qa(), qb());
            assert!(siblings && !before_b.1);
            while ar.try_recv().is_ok() {}
            // Dispatch the real capture-loss handler on A's UI thread.
            unsafe { SendMessageW(a.0.picture(), WM_CAPTURECHANGED, Some(WPARAM(0)), Some(LPARAM(0))); }
            assert!(std::iter::from_fn(|| ar.try_recv().ok()).any(|m| matches!(m.msg, Msg::ReleaseAll)));
            assert_eq!(qa(), (true, true, epoch + 1));
            assert_eq!(qb(), before_b);

            let deadline = Instant::now() + Duration::from_secs(3);
            while !qb().0 {
                let _ = unsafe { SetForegroundWindow(HWND(fh_b as _)) };
                assert!(Instant::now() < deadline, "B did not obtain focus");
                std::thread::sleep(Duration::from_millis(10));
            }
            let active_b = qb();
            while br.try_recv().is_ok() {}
            drop(a);
            let deadline = Instant::now() + Duration::from_secs(3);
            while !a_state.closed.load(Ordering::Acquire) {
                assert!(Instant::now() < deadline, "A did not close");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(!bs.closed.load(Ordering::Acquire));
            assert_eq!(qb(), active_b);
            assert!(!std::iter::from_fn(|| br.try_recv().ok()).any(|m| matches!(m.msg, Msg::ReleaseAll)));
            assert!(b.0.with(|| window::try_send_ctrl(Msg::Key { scan: 0x1d, down: false })));
            assert!(std::iter::from_fn(|| br.try_recv().ok())
                .any(|m| matches!(m.msg, Msg::Key { scan: 0x1d, down: false })));
            drop(b);
        }).join().unwrap();
    }
}
