//! Desktop integration with the locally installed CLI skill.
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow};
use crate::i18n::tr;

/// The skill that teaches Claude Code and Codex the commands; `{exe}` is this program.
const SKILL: &str = r#"---
name: remote-control
description: Run commands on, inspect, fix, and copy files to or from the user's other Windows and macOS computers (the devices in the remote-control lobby, e.g. a laptop, Mac, or desktop PC). Use when the user asks to do anything on another computer.
---

# Control Another Computer (remote-control)

Executable: `{exe}` (written below as `remote-control`; keep quotes when the path contains spaces). It reuses the running lobby's persistent connection pool and permissions.

## 1. Discover Devices

```
remote-control devices [--json]
```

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
- **Permissions**: Commands run as the logged-in user by default (safe); pass `--admin` only when elevation is genuinely required (Windows service mode + host allows `ai-admin`; not supported on macOS/Unix hosts). My PC devices run immediately even when locked; trusted devices prompt once (60s grace).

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

- **Platform support**: `windows` works on both Windows and macOS hosts (listing monitors, desktop/locked state, and visible windows). `ui` (UI Automation) and `shot` currently target Windows hosts and can be invoked from either a Windows or macOS client.
- **UIA first, screenshot as fallback**: On Windows hosts, always run `windows` (with `--wait` after launching an app instead of sleeping) -> `ui tree` first (fast, low-token, exact coordinates & zero-focus `ui invoke` / `ui set-value`). Use `shot` (JPEG by default, ~4× smaller than PNG) only when UIA lacks labels (Electron/Canvas/popups) or to visually verify results, then inspect the saved image with your local image reader. `ui type` automatically uses clipboard paste + restore for long or multiline text (`--raw-keys` forces per-key input).
- **Virtual displays (`--vdisplay`)**: Virtual displays are supported on both Windows (SudoVDA) and macOS (native virtual display). On Windows hosts, pass `--vdisplay` on `shot` / `ui` when a virtual display exists to move and operate the target window without disturbing the remote user's physical screen.
- **Headless / locked hosts**: `exec` and `cp` work even when locked or headless; `windows` reports `env: locked|headless` cleanly without hanging.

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

#[cfg(all(windows, any(test, win_mac_desktop)))]
fn skill_home() -> Result<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .or_else(|| {
            let drive = std::env::var_os("HOMEDRIVE").filter(|v| !v.is_empty())?;
            let path = std::env::var_os("HOMEPATH").filter(|v| !v.is_empty())?;
            let mut full = drive;
            full.push(path);
            Some(full)
        })
        .or_else(|| std::env::var_os("HOME").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("{}", tr("找不到用户文件夹", "User home folder not found")))
}

#[cfg(all(unix, any(test, win_mac_desktop)))]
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
                    return Some(PathBuf::from(OsStr::from_bytes(bytes)));
                }
            }
            return None;
        }
    }
}

#[cfg(all(unix, any(test, win_mac_desktop)))]
fn skill_home() -> Result<PathBuf> {
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(home));
    }
    if let Some(home) = passwd_home() {
        return Ok(home);
    }
    Err(anyhow!("{}", tr("找不到用户文件夹", "User home folder not found")))
}

fn skill_dirs(home: &Path) -> [(&'static str, PathBuf); 2] {
    [".claude", ".agents"].map(|dir| (dir, home.join(dir).join("skills").join("remote-control")))
}

pub(super) fn display_skill_dir(dir: &str) -> String {
    #[cfg(windows)]
    {
        format!(r"~\{dir}\skills")
    }
    #[cfg(not(windows))]
    {
        format!("~/{dir}/skills")
    }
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

pub(super) fn install_skill_in(home: &Path, exe: &Path) -> Result<String> {
    let text = rendered_skill(exe);
    let mut done = Vec::new();
    for (dir, d) in skill_dirs(home) {
        std::fs::create_dir_all(&d).map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
        std::fs::write(d.join("SKILL.md"), &text).map_err(|e| anyhow!("{}{}{e}", d.display(), tr("：", ": ")))?;
        done.push(display_skill_dir(dir));
    }
    Ok(done.join(tr(" 和 ", " and ")))
}

/// Writes the skill for Claude Code (`~/.claude/skills`) and Codex (`~/.agents/skills`); where it went.
#[cfg(win_mac_desktop)]
pub fn install_skill() -> Result<String> {
    let home = skill_home()?;
    let exe = crate::install::live_exe()?;
    install_skill_in(&home, &exe)
}

pub(super) fn skill_state_in(home: &Path, exe: &Path) -> SkillState {
    let expected = rendered_skill(exe);
    let mut any_exists = false;
    let mut all_match = true;
    for (_, d) in skill_dirs(home) {
        let file = d.join("SKILL.md");
        match std::fs::read_to_string(&file) {
            Ok(content) => {
                any_exists = true;
                if content != expected {
                    all_match = false;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                all_match = false;
            }
            Err(_) => {
                if file.exists() {
                    any_exists = true;
                }
                all_match = false;
            }
        }
    }
    if !any_exists {
        SkillState::NotInstalled
    } else if all_match {
        SkillState::Installed
    } else {
        SkillState::Outdated
    }
}

/// Checks whether the remote-control skill is installed for both Claude Code
/// and Codex and matches this executable's path and current template.
#[cfg(win_mac_desktop)]
pub fn skill_state() -> SkillState {
    let Ok(home) = skill_home() else { return SkillState::NotInstalled };
    let Ok(exe) = crate::install::live_exe() else { return SkillState::NotInstalled };
    skill_state_in(&home, &exe)
}

pub(super) fn uninstall_skill_in(home: &Path) -> Result<()> {
    for (_, d) in skill_dirs(home) {
        match std::fs::remove_file(d.join("SKILL.md")) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(anyhow!("{}{}{e}", d.display(), tr("：", ": "))),
        }
        let _ = std::fs::remove_dir(&d);
    }
    Ok(())
}

#[cfg(win_mac_desktop)]
/// Removes the installed remote-control skill from Claude Code and Codex.
pub fn uninstall_skill() -> Result<()> {
    let home = skill_home()?;
    uninstall_skill_in(&home)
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

        #[cfg(windows)]
        assert_eq!(msg, format!(r"~\.claude\skills{}~\.agents\skills", tr(" 和 ", " and ")));
        #[cfg(not(windows))]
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

        assert_eq!(skill_state_in(&home, exe_a), SkillState::NotInstalled);

        install_skill_in(&home, exe_a).unwrap();
        assert_eq!(skill_state_in(&home, exe_a), SkillState::Installed);

        // Changed executable path marks the installed skill as Outdated.
        assert_eq!(skill_state_in(&home, exe_b), SkillState::Outdated);

        // Editing one installed file marks it as Outdated.
        let claude_file = home.join(".claude").join("skills").join("remote-control").join("SKILL.md");
        let agents_file = home.join(".agents").join("skills").join("remote-control").join("SKILL.md");
        std::fs::write(&claude_file, "modified content").unwrap();
        assert_eq!(skill_state_in(&home, exe_a), SkillState::Outdated);

        // Re-installing restores Installed state.
        install_skill_in(&home, exe_a).unwrap();
        assert_eq!(skill_state_in(&home, exe_a), SkillState::Installed);

        // Removing one target file leaves it Outdated.
        std::fs::remove_file(&agents_file).unwrap();
        assert_eq!(skill_state_in(&home, exe_a), SkillState::Outdated);

        // Uninstalling cleans up the remaining target and transitions to NotInstalled.
        uninstall_skill_in(&home).unwrap();
        assert_eq!(skill_state_in(&home, exe_a), SkillState::NotInstalled);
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
        #[cfg(windows)]
        {
            assert_eq!(display_skill_dir(".claude"), r"~\.claude\skills");
            assert_eq!(display_skill_dir(".agents"), r"~\.agents\skills");
        }
        #[cfg(not(windows))]
        {
            assert_eq!(display_skill_dir(".claude"), "~/.claude/skills");
            assert_eq!(display_skill_dir(".agents"), "~/.agents/skills");
        }

        let rendered = rendered_skill(Path::new("/usr/local/bin/remote-control"));
        assert!(rendered.contains("Windows and macOS"));
        assert!(rendered.contains("zsh"));
        assert!(rendered.contains("--shell sh"));
        assert!(rendered.contains("PowerShell"));
        assert!(rendered.contains("macOS (native virtual display)"));
        assert!(rendered.contains("Windows (SudoVDA)"));
    }

    #[test]
    fn skill_home_resolves_non_empty_path() {
        let home = skill_home().expect("skill_home should resolve on this host");
        assert!(!home.as_os_str().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn passwd_home_resolves_absolute_path() {
        let home = passwd_home().expect("passwd_home should resolve on unix");
        assert!(!home.as_os_str().is_empty());
        assert!(home.is_absolute(), "expected absolute path, got {}", home.display());
    }
}
