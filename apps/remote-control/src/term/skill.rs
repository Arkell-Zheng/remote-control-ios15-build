//! Desktop integration with the locally installed CLI skill.
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use crate::i18n::tr;

/// The skill that teaches Claude Code and Codex the commands; `{exe}` is this program.
const SKILL: &str = r#"---
name: remote-control
description: Run commands on, inspect, fix, and copy files to or from the user's authorized Windows, macOS, and Linux computers. Use when the user asks to do anything on another computer.
---

# Control Another Computer (remote-control)

Executable: `{exe}` (written below as `remote-control`; keep quotes when the path contains spaces). It reuses the running lobby's persistent connection pool and permissions.

## 1. Discover Devices

```
remote-control devices
```

`devices --json` is available only on Windows and macOS desktop clients. On Linux, `devices` prints tab-separated device ID, status, and name.
Pass the device name (case-insensitive, unique partial match) or device ID as `<device>`.

## 2. Run Commands (`exec`)

```
remote-control exec <device> 'git status'
remote-control exec <device> --cwd 'D:\proj' --shell cmd 'dir /b'
remote-control exec <device> --shell sh 'uname -a'
remote-control exec <device> --shell wsl 'uname -a'
remote-control exec <device> --timeout 60 --max-output 32768 'cargo test'
remote-control exec <device> --detach 'cargo build --release'
remote-control exec <device> --stdin << 'EOF'
ls -la
EOF
```

- **Zero-escaping scripts**: Whenever a command is multiline, contains `$`, quotes, or exceeds a few lines, ALWAYS use `--stdin` with a single-quoted heredoc (`<< 'EOF'`) or `--file <script>` to avoid shell quoting bugs and command-line length limits.
- **Shells**: On Windows hosts, default is PowerShell (`pwsh` / 5.1, UTF-8); use `--shell cmd` for fast simple commands (skips PowerShell startup) or `--shell wsl` to run directly inside remote WSL2. On macOS/Unix hosts, default is the user's login shell (typically `zsh` on macOS, with Homebrew and user `PATH`); use `--shell sh` for fast POSIX `/bin/sh` or `--shell bash` for login `bash`.
- **Timeouts & Exit Codes**: Default timeout is 120s (`--timeout 0` for unlimited). Exit `124` = timed out (partial output preserved); `255` = local/connection error; otherwise matches the remote command's exit code.
- **Background Jobs**: Use `--detach` for builds, servers, or long-running tasks. It returns `pid=<PID>` and `log=<path>` immediately without killing the process on disconnect; inspect logs later with a normal `exec`.
- **Token Saving**: Pass `--max-output <bytes>` (e.g. `32768`) on noisy commands to keep head + tail cleanly truncated. Pass `--json` for structured `{exit_code, timed_out, duration_ms, stdout, stderr, truncated}`.
- **Permissions**: Commands run as the logged-in user by default (safe); pass `--admin` only when elevation is genuinely required (My PC device + Windows service mode + host allows `ai-admin`; not supported on macOS/Unix hosts). My PC devices run immediately even when locked; trusted and temporary devices prompt once on the host (10-minute idle grace, non-admin only, revoked on lock or disconnect).

## 3. Copy Files (`cp`)

```
remote-control cp ./report.pdf <device>:Desktop
remote-control cp --exclude .git --exclude target --exclude node_modules ./proj <device>:proj
remote-control cp --exclude '*.log' --max-size 200 '<device>:logs' ./logs
```

Specify the remote side as `device:path` (relative paths start from the remote user's home; absolute paths like `/tmp/a` or `D:\proj` also work). Always pass `--exclude` when copying repositories or project folders to avoid transferring build artifacts.

## 4. GUI & Screen Control (`windows`, `ui`, `shot`)

When interacting with GUI apps (no CLI available) or inspecting visual errors:

```
remote-control windows <device> [--filter Chrome] [--wait 5] [--json]
remote-control ui tree <device> --hwnd <HWND> [--max-depth 6] [--json]
remote-control ui invoke <device> --hwnd <HWND> --name 'Save'
remote-control ui set-value <device> --hwnd <HWND> --auto-id 'txtPath' 'D:\out.txt'
remote-control shot <device> [out.jpg] [--hwnd <HWND> | --monitor 0 | --region x,y,w,h] [--format jpg|png --quality 82] [--vdisplay]
remote-control ui click <device> <x> <y> [--hwnd <HWND>] [--bg] [--double] [--vdisplay]
remote-control ui type <device> 'hello 你好' [--hwnd <HWND>] [--enter] [--raw-keys]
remote-control ui key <device> 'ctrl+s' [--hwnd <HWND>]
remote-control ui scroll <device> <x> <y> -360
remote-control ui focus <device> --hwnd <HWND> [--vdisplay]
```

- **Platform support**: Windows, macOS, and Linux clients (desktop or headless) can send `windows`, `shot`, and `ui` requests. Windows, macOS, and Linux desktop hosts (Wayland GNOME/KDE and native X11) handle GUI requests; headless Linux hosts support `exec`, `cp`, and `shell` only. `ui click --bg` is Windows-only; `--vdisplay` is Windows and macOS only; macOS hosts require Screen Recording and Accessibility permissions; Wayland hosts require one-time RemoteDesktop portal consent.
- **UI tree first, screenshot as fallback**: Always run `windows` (with `--wait` after launching an app instead of sleeping) -> `ui tree` first (fast, low-token, exact coordinates & zero-focus `ui invoke` / `ui set-value`). Use `shot` (JPEG by default, ~4× smaller than PNG) only when the accessibility tree lacks labels (Electron/Canvas/popups) or to visually verify results, then inspect the saved image with your local image reader. `ui type` automatically uses clipboard paste + restore for long or multiline text (restores prior plain text only; `--raw-keys` forces per-key input).
- **Virtual displays (`--vdisplay`)**: Virtual displays are supported on both Windows (SudoVDA) and macOS (native virtual display). Pass `--vdisplay` on `shot` / `ui` when a virtual display exists to move and capture the target window on the virtual display (on Windows this avoids disturbing the physical screen; on macOS foreground input still shares focus and pointer).
- **Headless / locked hosts**: `exec` and `cp` work even when locked or headless; on GUI-capable hosts, `windows` reports `env: locked|headless`.

## 5. Efficiency & Safety Rules

- **Batch read-only checks**: Combine related read-only inspections (e.g., git status + branch + last log, or service status + port check) into a single `exec` call to minimize turns.
- **Confirm destructive actions**: Ask the user before deleting data, rebooting, modifying network/proxy settings, or passing `--admin` for system changes.
- **Interactive terminal**: For human interactive use, users can click **Terminal** in the lobby or viewer title bar.
"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillState {
    NotInstalled,
    Installed,
    Outdated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillTarget {
    Claude,
    Agents,
}

impl SkillTarget {
    pub const ALL: [Self; 2] = [Self::Claude, Self::Agents];

    pub const fn dir_name(self) -> &'static str {
        match self {
            Self::Claude => ".claude",
            Self::Agents => ".agents",
        }
    }

    pub const fn display_path(self) -> &'static str {
        match self {
            Self::Claude => "~/.claude/skills",
            Self::Agents => "~/.agents/skills",
        }
    }

    fn path_in(self, home: &Path) -> PathBuf {
        home.join(self.dir_name()).join("skills").join("remote-control")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillStates {
    pub claude: SkillState,
    pub agents: SkillState,
}

impl SkillStates {
    pub const NOT_INSTALLED: Self = Self {
        claude: SkillState::NotInstalled,
        agents: SkillState::NotInstalled,
    };

    pub const fn get(self, target: SkillTarget) -> SkillState {
        match target {
            SkillTarget::Claude => self.claude,
            SkillTarget::Agents => self.agents,
        }
    }

    /// Aggregate status across targets: installing only one target counts as `Installed`;
    /// `Outdated` only when at least one installed target no longer matches the current exe/template.
    pub const fn aggregate(self) -> SkillState {
        match (self.claude, self.agents) {
            (SkillState::NotInstalled, SkillState::NotInstalled) => SkillState::NotInstalled,
            (SkillState::Outdated, _) | (_, SkillState::Outdated) => SkillState::Outdated,
            _ => SkillState::Installed,
        }
    }
}

#[cfg(all(unix, feature = "desktop"))]
fn passwd_home() -> Option<PathBuf> {
    use std::ffi::{CStr, OsStr};
    use std::os::unix::ffi::OsStrExt;
    const MIN_BUF_SIZE: usize = 4096;
    const MAX_BUF_SIZE: usize = 65536;
    unsafe {
        let uid = libc::geteuid();
        let mut buf_size = match libc::sysconf(libc::_SC_GETPW_R_SIZE_MAX) {
            n if n > 0 => (n as usize).clamp(MIN_BUF_SIZE, MAX_BUF_SIZE),
            _ => MIN_BUF_SIZE,
        };
        loop {
            let mut pwd = std::mem::zeroed::<libc::passwd>();
            let mut buf = vec![0u8; buf_size];
            let mut result: *mut libc::passwd = std::ptr::null_mut();
            let rc = libc::getpwuid_r(
                uid,
                &mut pwd,
                buf.as_mut_ptr() as *mut libc::c_char,
                buf.len(),
                &mut result,
            );
            if rc == libc::ERANGE {
                if buf_size >= MAX_BUF_SIZE {
                    return None;
                }
                buf_size = buf_size.saturating_mul(2).min(MAX_BUF_SIZE);
                continue;
            }
            if rc == 0 && !result.is_null() && !pwd.pw_dir.is_null() {
                let bytes = CStr::from_ptr(pwd.pw_dir).to_bytes();
                if !bytes.is_empty() {
                    let p = PathBuf::from(OsStr::from_bytes(bytes));
                    if p.is_absolute() {
                        return Some(p);
                    }
                }
            }
            return None;
        }
    }
}

#[cfg(feature = "desktop")]
fn skill_home() -> Result<PathBuf> {
    let env_path = |key: &str| {
        std::env::var_os(key)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    #[cfg(windows)]
    let home = env_path("USERPROFILE")
        .or_else(|| {
            let drive = std::env::var_os("HOMEDRIVE").filter(|v| !v.is_empty())?;
            let path = std::env::var_os("HOMEPATH").filter(|v| !v.is_empty())?;
            let mut full = drive;
            full.push(path);
            let p = PathBuf::from(full);
            p.is_absolute().then_some(p)
        })
        .or_else(|| env_path("HOME"));
    #[cfg(all(unix, not(windows)))]
    let home = env_path("HOME").or_else(passwd_home);
    #[cfg(all(not(unix), not(windows)))]
    let home = env_path("HOME");
    home.ok_or_else(|| anyhow!("{}", tr("找不到用户文件夹", "User home folder not found")))
}

/// Formats `exe` for display and shell invocation in `SKILL.md`, quoting paths that
/// contain spaces or shell metacharacters (e.g. `/Applications/Remote Control.app/...`).
fn format_exe(exe: &Path) -> String {
    let raw = exe.display().to_string();
    let bytes = raw.as_bytes();
    let looks_windows = cfg!(windows)
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || raw.starts_with(r"\\");
    let needs_quote = raw.chars().any(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '\'' | '"'
                    | '('
                    | ')'
                    | '&'
                    | ';'
                    | '|'
                    | '<'
                    | '>'
                    | '$'
                    | '`'
                    | '*'
                    | '?'
                    | '['
                    | ']'
                    | '{'
                    | '}'
                    | '#'
                    | '~'
                    | '!'
            )
            || (!looks_windows && c == '\\')
    });
    if !needs_quote {
        return raw;
    }
    if looks_windows {
        format!("\"{}\"", raw.replace('"', "\\\""))
    } else if raw.contains(['"', '$', '`', '\\']) {
        format!("'{}'", raw.replace('\'', "'\\''"))
    } else {
        format!("\"{raw}\"")
    }
}

fn rendered_skill(exe: &Path) -> String {
    SKILL.replace("{exe}", &format_exe(exe))
}

/// Renders the `SKILL.md` content with this executable's live path filled in.
#[cfg(feature = "desktop")]
pub fn render_skill() -> Result<String> {
    let exe = crate::install::live_exe()?;
    Ok(rendered_skill(&exe))
}

pub(super) fn install_skill_target_in(home: &Path, exe: &Path, target: SkillTarget) -> Result<&'static str> {
    let text = rendered_skill(exe);
    let d = target.path_in(home);
    crate::store::write_atomic(&d.join("SKILL.md"), text.as_bytes())
        .map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
    Ok(target.display_path())
}

#[cfg(feature = "desktop")]
pub fn install_skill_target(target: SkillTarget) -> Result<&'static str> {
    let home = skill_home()?;
    let exe = crate::install::live_exe()?;
    install_skill_target_in(&home, &exe, target)
}

pub(super) fn install_skill_in(home: &Path, exe: &Path) -> Result<String> {
    let mut done = Vec::new();
    for target in SkillTarget::ALL {
        done.push(install_skill_target_in(home, exe, target)?);
    }
    Ok(done.join(tr(" 和 ", " and ")))
}

/// Writes the skill for Claude Code (`~/.claude/skills`) and Codex (`~/.agents/skills`); where it went.
#[cfg(feature = "desktop")]
pub fn install_skill() -> Result<String> {
    let home = skill_home()?;
    let exe = crate::install::live_exe()?;
    install_skill_in(&home, &exe)
}

pub(super) fn skill_target_state_in(home: &Path, exe: &Path, target: SkillTarget) -> SkillState {
    let expected = rendered_skill(exe);
    let file = target.path_in(home).join("SKILL.md");
    match std::fs::read_to_string(&file) {
        Ok(content) if content == expected => SkillState::Installed,
        Ok(_) => SkillState::Outdated,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => SkillState::NotInstalled,
        Err(_) => {
            if file.exists() {
                SkillState::Outdated
            } else {
                SkillState::NotInstalled
            }
        }
    }
}

pub(super) fn skill_states_in(home: &Path, exe: &Path) -> SkillStates {
    SkillStates {
        claude: skill_target_state_in(home, exe, SkillTarget::Claude),
        agents: skill_target_state_in(home, exe, SkillTarget::Agents),
    }
}

/// Checks each target's remote-control skill installation state independently.
#[cfg(feature = "desktop")]
pub fn skill_states() -> SkillStates {
    let Ok(home) = skill_home() else { return SkillStates::NOT_INSTALLED };
    let Ok(exe) = crate::install::live_exe() else { return SkillStates::NOT_INSTALLED };
    skill_states_in(&home, &exe)
}

pub(super) fn update_installed_skills_in(home: &Path, exe: &Path) -> Result<String> {
    let states = skill_states_in(home, exe);
    let mut done = Vec::new();
    for target in SkillTarget::ALL {
        if states.get(target) == SkillState::Outdated {
            done.push(install_skill_target_in(home, exe, target)?);
        }
    }
    Ok(done.join(tr(" 和 ", " and ")))
}

/// Updates only targets that are currently installed and outdated, leaving uninstalled targets untouched.
#[cfg(feature = "desktop")]
pub fn update_installed_skills() -> Result<String> {
    let home = skill_home()?;
    let exe = crate::install::live_exe()?;
    update_installed_skills_in(&home, &exe)
}

pub(super) fn uninstall_skill_target_in(home: &Path, target: SkillTarget) -> Result<()> {
    let d = target.path_in(home);
    match std::fs::remove_file(d.join("SKILL.md")) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(anyhow!("{}{}{e}", d.display(), tr("：", ": "))),
    }
    let _ = std::fs::remove_dir(&d);
    Ok(())
}

#[cfg(feature = "desktop")]
pub fn uninstall_skill_target(target: SkillTarget) -> Result<()> {
    let home = skill_home()?;
    uninstall_skill_target_in(&home, target)
}

#[cfg(test)]
pub(super) fn uninstall_skill_in(home: &Path) -> Result<()> {
    for target in SkillTarget::ALL {
        uninstall_skill_target_in(home, target)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_home(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rc-skill-{tag}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn install_creates_both_skill_files_and_uninstall_removes_them() {
        let home = temp_home("install");
        let exe = Path::new("/Applications/Remote Control.app/Contents/MacOS/remote-control");

        let msg = install_skill_in(&home, exe).unwrap();
        let claude_file = home.join(".claude").join("skills").join("remote-control").join("SKILL.md");
        let agents_file = home.join(".agents").join("skills").join("remote-control").join("SKILL.md");
        assert!(claude_file.is_file(), "expected {}", claude_file.display());
        assert!(agents_file.is_file(), "expected {}", agents_file.display());

        let expected = rendered_skill(exe);
        assert_eq!(std::fs::read_to_string(&claude_file).unwrap(), expected);
        assert_eq!(std::fs::read_to_string(&agents_file).unwrap(), expected);

        assert_eq!(msg, format!("~/.claude/skills{}~/.agents/skills", tr(" 和 ", " and ")));

        uninstall_skill_in(&home).unwrap();
        assert!(!claude_file.exists());
        assert!(!agents_file.exists());

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn skill_state_transitions_cover_exe_change_edit_missing_and_uninstall() {
        let home = temp_home("transitions");
        let exe_a = Path::new("/Applications/Remote Control.app/Contents/MacOS/remote-control");
        let exe_b = Path::new("/Users/test/Applications/Remote Control.app/Contents/MacOS/remote-control");

        assert_eq!(skill_states_in(&home, exe_a).aggregate(), SkillState::NotInstalled);

        install_skill_in(&home, exe_a).unwrap();
        assert_eq!(skill_states_in(&home, exe_a).aggregate(), SkillState::Installed);

        // Changed executable path marks the installed skill as Outdated.
        assert_eq!(skill_states_in(&home, exe_b).aggregate(), SkillState::Outdated);

        // Editing one installed file marks it as Outdated.
        let claude_file = home.join(".claude").join("skills").join("remote-control").join("SKILL.md");
        let agents_file = home.join(".agents").join("skills").join("remote-control").join("SKILL.md");
        std::fs::write(&claude_file, "modified content").unwrap();
        assert_eq!(skill_states_in(&home, exe_a).aggregate(), SkillState::Outdated);

        // Re-installing restores Installed state.
        install_skill_in(&home, exe_a).unwrap();
        assert_eq!(skill_states_in(&home, exe_a).aggregate(), SkillState::Installed);

        // Removing one target file leaves that target NotInstalled while aggregate stays Installed.
        std::fs::remove_file(&agents_file).unwrap();
        let partial = skill_states_in(&home, exe_a);
        assert_eq!(partial.claude, SkillState::Installed);
        assert_eq!(partial.agents, SkillState::NotInstalled);
        assert_eq!(partial.aggregate(), SkillState::Installed);

        // Uninstalling cleans up the remaining target and transitions to NotInstalled.
        uninstall_skill_in(&home).unwrap();
        assert_eq!(skill_states_in(&home, exe_a).aggregate(), SkillState::NotInstalled);
        // Idempotent second uninstall succeeds.
        uninstall_skill_in(&home).unwrap();

        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn executable_path_with_spaces_is_safely_quoted() {
        let mac_app = Path::new("/Applications/Remote Control.app/Contents/MacOS/remote-control");
        assert_eq!(
            format_exe(mac_app),
            "\"/Applications/Remote Control.app/Contents/MacOS/remote-control\""
        );
        let rendered = rendered_skill(mac_app);
        assert!(rendered.contains("Executable: `\"/Applications/Remote Control.app/Contents/MacOS/remote-control\"`"));
        assert!(!rendered.contains("{exe}"));

        let win_spaces = Path::new(r"C:\Program Files\Remote Control\remote-control.exe");
        assert_eq!(
            format_exe(win_spaces),
            r#""C:\Program Files\Remote Control\remote-control.exe""#
        );

        let simple_unix = Path::new("/usr/local/bin/remote-control");
        assert_eq!(format_exe(simple_unix), "/usr/local/bin/remote-control");

        let simple_win = Path::new(r"C:\tools\remote-control.exe");
        assert_eq!(format_exe(simple_win), r"C:\tools\remote-control.exe");

        #[cfg(not(windows))]
        {
            let dollar_path = Path::new("/Users/me/My $App/remote-control");
            assert_eq!(format_exe(dollar_path), "'/Users/me/My $App/remote-control'");

            let bracket_path = Path::new("/Users/me/builds[1]/remote-control");
            assert_eq!(format_exe(bracket_path), "\"/Users/me/builds[1]/remote-control\"");

            let glob_path = Path::new("/Users/me/a*b/remote-control");
            assert_eq!(format_exe(glob_path), "\"/Users/me/a*b/remote-control\"");

            let backslash_path = Path::new(r"/Users/me/a\b/remote-control");
            assert_eq!(format_exe(backslash_path), r"'/Users/me/a\b/remote-control'");

            let quote_and_dollar = Path::new("/Users/o'neil/$dir/remote-control");
            assert_eq!(
                format_exe(quote_and_dollar),
                r"'/Users/o'\''neil/$dir/remote-control'"
            );
        }
    }

    #[test]
    fn platform_path_formatting_and_template_content() {
        assert_eq!(SkillTarget::Claude.display_path(), "~/.claude/skills");
        assert_eq!(SkillTarget::Agents.display_path(), "~/.agents/skills");

        let rendered = rendered_skill(Path::new("/usr/local/bin/remote-control"));
        assert!(rendered.contains("Windows, macOS, and Linux clients (desktop or headless) can send `windows`, `shot`, and `ui`"));
        assert!(rendered.contains("Windows, macOS, and Linux desktop hosts"));
        assert!(rendered.contains("headless Linux hosts support `exec`, `cp`, and `shell` only"));
        assert!(rendered.contains("`devices --json` is available only on Windows and macOS desktop clients"));
        assert!(rendered.contains("On Linux, `devices` prints tab-separated device ID, status, and name"));
        assert!(rendered.contains("zsh"));
        assert!(rendered.contains("--shell sh"));
        assert!(rendered.contains("PowerShell"));
        assert!(rendered.contains("macOS (native virtual display)"));
        assert!(rendered.contains("Windows (SudoVDA)"));
    }

    #[cfg(feature = "desktop")]
    #[test]
    fn skill_home_resolves_non_empty_path() {
        let home = skill_home().expect("skill_home should resolve on this host");
        assert!(!home.as_os_str().is_empty());
    }

    #[cfg(all(unix, feature = "desktop"))]
    #[test]
    fn passwd_home_resolves_absolute_path() {
        let home = passwd_home().expect("passwd_home should resolve on unix");
        assert!(!home.as_os_str().is_empty());
        assert!(home.is_absolute(), "expected absolute path, got {}", home.display());
    }
}
