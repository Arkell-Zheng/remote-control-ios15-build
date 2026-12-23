//! macOS: the program's own path and start at login. There is no system
//! service: the lobby is the host, and "start with the computer" (the
//! settings' 开机自启) is a per-user LaunchAgent that starts it hidden in the
//! menu bar at login and starts it again if it ever crashes (not after 退出).
//! It keeps running while the screen is locked, so the Mac stays reachable;
//! before the first login (FileVault) nothing of the user's runs at all.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use iroh::EndpointId;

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

/// No service on the Mac.
pub fn service_running() -> Option<bool> {
    None
}

const AGENT_LABEL: &str = "com.remote-control.lobby";

fn agent_plist() -> PathBuf {
    crate::macsys::home_dir().join("Library/LaunchAgents").join(format!("{AGENT_LABEL}.plist"))
}

/// Start the lobby (hidden, in the menu bar) at login, or not.
pub fn set_auto_start(auto: bool) -> Result<()> {
    set_autostart(&live_exe()?, auto)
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

pub fn set_autostart(exe: &Path, on: bool) -> Result<()> {
    reconcile(exe, on)
}

fn render_plist(exe: &Path) -> Result<String> {
    let path = exe.to_str().context("login executable path is not UTF-8")?;
    anyhow::ensure!(exe.is_absolute() && path.chars().all(|c| {
        matches!(c, '\t' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
    }), "invalid login executable path");
    let escaped = path.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
        .replace('"', "&quot;").replace('\'', "&apos;");
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{AGENT_LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
        <string>lobby</string>
        <string>--hidden</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <dict>
        <key>SuccessfulExit</key>
        <false/>
    </dict>
    <key>ThrottleInterval</key>
    <integer>10</integer>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#,
        escaped
    ))
}

#[derive(Default, Debug, PartialEq, Eq)]
struct LoadedJob {
    pid: Option<u32>,
    program: Option<PathBuf>,
}

/// Ignore nested launch statistics and environment fields, which can also
/// contain 'pid' and 'program'. launchctl indents child dictionaries farther.
fn parse_print(text: &str) -> Result<LoadedJob> {
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    anyhow::ensure!(lines.next().is_some_and(|l| l.trim_end().ends_with(" = {")),
                    "unexpected launchctl print header");
    let mut job = LoadedJob::default();
    let mut indent = None;
    for line in lines {
        if line.trim() == "}" && !line.starts_with(char::is_whitespace) { return Ok(job); }
        let stripped = line.trim_start();
        let width = line.len() - stripped.len();
        if width == 0 || width != *indent.get_or_insert(width) { continue; }
        if let Some(s) = stripped.strip_prefix("pid = ") {
            job.pid = Some(s.trim().parse().context("invalid launchctl job pid")?);
        } else if let Some(path) = stripped.strip_prefix("program = ") {
            job.program = Some(PathBuf::from(path));
        }
    }
    bail!("incomplete launchctl print response")
}

#[derive(Debug, PartialEq, Eq)]
enum Action { Write, Remove, Enable, Disable, Bootout, Bootstrap, Defer }

fn plan(exe: &Path, on: bool, existing: Option<&[u8]>, desired: &[u8],
        job: Option<&LoadedJob>, self_managed: bool) -> Vec<Action> {
    use Action::*;
    let mut steps = vec![];
    if !on {
        if existing.is_some() { steps.push(Remove); }
        if job.is_some() { steps.push(if self_managed { Disable } else { Bootout }); }
        return steps;
    }
    let same = existing == Some(desired);
    let matching = job.is_some_and(|j| j.program.as_deref() == Some(exe));
    if same && matching { return steps; }
    if !same { steps.push(Write); }
    steps.push(Enable);
    if job.is_some() {
        if self_managed { steps.push(Defer); return steps; }
        steps.push(Bootout);
    }
    steps.push(Bootstrap);
    steps
}

fn launchctl_args<'a>(action: &Action, domain: &'a str, target: &'a str, plist: &'a Path) -> Option<(Vec<&'a std::ffi::OsStr>, bool)> {
    use std::ffi::OsStr;
    match action {
        Action::Enable => Some((vec![OsStr::new("enable"), OsStr::new(target)], false)),
        Action::Disable => Some((vec![OsStr::new("disable"), OsStr::new(target)], false)),
        Action::Bootout => Some((vec![OsStr::new("bootout"), OsStr::new(target)], true)),
        Action::Bootstrap => Some((vec![OsStr::new("bootstrap"), OsStr::new(domain), plist.as_os_str()], false)),
        Action::Write | Action::Remove | Action::Defer => None,
    }
}

fn atomic_plist(path: &Path, data: &[u8]) -> Result<()> {
    use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt,
              sync::atomic::{AtomicU64, Ordering}};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().context("login item has no parent")?;
    std::fs::create_dir_all(parent)?;
    for _ in 0..64 {
        let tmp = parent.join(format!(".{AGENT_LABEL}.{}-{}.tmp", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let mut f = match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        };
        let r = (|| -> std::io::Result<()> {
            f.write_all(data)?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, path)
        })();
        if r.is_err() { let _ = std::fs::remove_file(&tmp); }
        return r.with_context(|| format!("replace {}", path.display()));
    }
    bail!("no free temporary filename for {}", path.display())
}

fn missing_job(stderr: &str) -> bool {
    stderr.lines().any(|line| {
        let l = line.trim();
        l.starts_with(&format!("Could not find service \"{AGENT_LABEL}\" in domain "))
            || l == "Boot-out failed: 3: No such process"
    })
}

fn launchctl(args: &[&std::ffi::OsStr], allow_missing: bool) -> Result<Option<Vec<u8>>> {
    let op = args[0].to_string_lossy();
    let o = std::process::Command::new("/bin/launchctl").args(args).env("LC_ALL", "C").output()
        .with_context(|| format!("run launchctl {op}"))?;
    if o.status.success() { return Ok(Some(o.stdout)); }
    let stderr = String::from_utf8_lossy(&o.stderr);
    if allow_missing && missing_job(&stderr) { return Ok(None); }
    bail!("launchctl {op}: {}: {}", o.status, stderr.trim())
}

fn managed_here(service: Option<&std::ffi::OsStr>, job: Option<&LoadedJob>, pid: u32) -> bool {
    service == Some(AGENT_LABEL.as_ref()) || job.and_then(|j| j.pid) == Some(pid)
}

fn reconcile(exe: &Path, on: bool) -> Result<()> {
    use std::{ffi::OsStr, io::ErrorKind};
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = SERIAL.lock().map_err(|_| anyhow::anyhow!("login item lock is poisoned"))?;
    let plist = agent_plist();
    let existing = if on {
        match std::fs::read(&plist) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(e).with_context(|| format!("read {}", plist.display())),
        }
    } else {
        // Removal does not require a readable file or a responding launchd.
        match std::fs::remove_file(&plist) {
            Ok(()) => Some(Vec::new()),
            Err(e) if e.kind() == ErrorKind::NotFound => None,
            Err(e) => return Err(e).with_context(|| format!("remove {}", plist.display())),
        }
    };
    // Safety: getuid has no preconditions or side effects.
    let domain = format!("gui/{}", unsafe { libc::getuid() });
    let target = format!("{domain}/{AGENT_LABEL}");
    let printed = launchctl(&[OsStr::new("print"), target.as_ref()], true)?;
    let job = printed.as_deref().map(|b| parse_print(std::str::from_utf8(b).context("launchctl print is not UTF-8")?)).transpose()?;
    let self_managed = managed_here(std::env::var_os("XPC_SERVICE_NAME").as_deref(), job.as_ref(), std::process::id());
    let desired = if on { render_plist(exe)? } else { String::new() };
    for a in plan(exe, on, existing.as_deref(), desired.as_bytes(), job.as_ref(), self_managed) {
        match a {
            Action::Write => atomic_plist(&plist, desired.as_bytes())?,
            Action::Remove => {} // already removed before the launchctl query
            Action::Defer => { crate::log!("lobby: login item updated on disk; current managed lobby kept until next login"); }
            _ => if let Some((args, allow_missing)) = launchctl_args(&a, &domain, &target, &plist) {
                launchctl(&args, allow_missing)?;
            },
        }
    }
    Ok(())
}

/// Starts the LaunchAgent under launchd supervision when it is loaded for `exe`,
/// keeping `KeepAlive` active across in-place updates.
pub(crate) fn kickstart_if_managed(exe: &Path) -> Result<bool> {
    use std::ffi::OsStr;
    let domain = format!("gui/{}", unsafe { libc::getuid() });
    let target = format!("{domain}/{AGENT_LABEL}");
    let Some(printed) = launchctl(&[OsStr::new("print"), target.as_ref()], true)? else {
        return Ok(false);
    };
    let job = parse_print(std::str::from_utf8(&printed).context("launchctl print is not UTF-8")?)?;
    if !job.program.as_deref().is_some_and(|p| same_file(p, exe)) {
        return Ok(false);
    }
    launchctl(&[OsStr::new("kickstart"), target.as_ref()], false)?;
    Ok(true)
}

#[cfg(test)]
mod install_tests {
    use super::*;
    use Action::*;

    fn exe() -> &'static Path { Path::new("/Applications/Lobby.app/Contents/MacOS/lobby") }

    #[test]
    fn plist_escapes_path_and_restarts_only_after_failure() {
        let xml = render_plist(Path::new("/A&B/<C> \"'")).unwrap();
        assert!(xml.contains("<string>/A&amp;B/&lt;C&gt; &quot;&apos;</string>"));
        assert!(xml.contains("<key>SuccessfulExit</key>\n        <false/>"));
        assert!(xml.contains("<string>com.remote-control.lobby</string>"));
        assert!(render_plist(Path::new("/bad\npath")).is_err());
        assert!(render_plist(Path::new("/bad\rpath")).is_err());
        assert!(render_plist(Path::new("/bad\u{1}")).is_err());
        assert!(render_plist(Path::new("relative")).is_err());
    }

    #[test]
    fn print_reads_top_level_pid_and_program_only() {
        let job = parse_print("gui/501/test = {\n\tstate = running\n\tprogram = /A B/app\n\tenvironment = {\n\t\tpid = 3\n\t\tprogram = /wrong\n\t}\n\tpid = 41\n}\n").unwrap();
        assert_eq!(job, LoadedJob { pid: Some(41), program: Some("/A B/app".into()) });
        assert_eq!(parse_print("job = {\n\tstate = waiting\n}\n").unwrap().pid, None);
        assert!(parse_print("job = {\n\tpid = junk\n}").is_err());
        assert!(parse_print("job = {\n\tpid = 3").is_err());
        assert!(parse_print("unrelated error").is_err());
    }

    #[test]
    fn self_detection_accepts_service_name_or_top_level_pid() {
        let ours = LoadedJob { pid: Some(41), program: None };
        assert!(managed_here(None, Some(&ours), 41));
        assert!(managed_here(Some(AGENT_LABEL.as_ref()), None, 41));
        assert!(!managed_here(Some("unrelated".as_ref()), Some(&ours), 42));
        assert!(!managed_here(None, None, 41));
    }

    #[test]
    fn missing_job_does_not_mask_permission_or_domain_errors() {
        assert!(missing_job("Could not find service \"com.remote-control.lobby\" in domain for user gui: 501"));
        assert!(missing_job("Boot-out failed: 3: No such process"));
        assert!(!missing_job("Could not find domain for user gui: 501"));
        assert!(!missing_job("Boot-out failed: 5: Input/output error"));
    }

    #[test]
    fn matching_disk_and_job_skip_all_commands() {
        let job = LoadedJob { program: Some(exe().into()), pid: None };
        assert!(plan(exe(), true, Some(b"new"), b"new", Some(&job), false).is_empty());
        assert!(plan(exe(), true, Some(b"new"), b"new", Some(&job), true).is_empty());
    }

    #[test]
    fn enabling_refreshes_missing_or_changed_job_but_defers_current_process() {
        let old = LoadedJob { program: Some("/old/app".into()), pid: None };
        assert_eq!(plan(exe(), true, Some(b"old"), b"new", Some(&old), false), [Write, Enable, Bootout, Bootstrap]);
        assert_eq!(plan(exe(), true, Some(b"old"), b"new", Some(&old), true), [Write, Enable, Defer]);
        // Even when a previous attempt wrote the file, a stale loaded image is not a match.
        assert_eq!(plan(exe(), true, Some(b"new"), b"new", Some(&old), false), [Enable, Bootout, Bootstrap]);
        assert_eq!(plan(exe(), true, None, b"new", None, false), [Write, Enable, Bootstrap]);
        assert_eq!(plan(exe(), true, Some(b"new"), b"new", None, false), [Enable, Bootstrap]);
    }

    #[test]
    fn turning_off_removes_and_boots_out_another_job_but_disables_itself() {
        let job = LoadedJob::default();
        assert_eq!(plan(exe(), false, Some(b"old"), b"", Some(&job), false), [Remove, Bootout]);
        assert_eq!(plan(exe(), false, Some(b"old"), b"", Some(&job), true), [Remove, Disable]);
        assert_eq!(plan(exe(), false, None, b"", Some(&job), true), [Disable]);
        assert_eq!(plan(exe(), false, Some(b"old"), b"", None, true), [Remove]);
        assert!(plan(exe(), false, None, b"", None, false).is_empty());
    }

    #[test]
    fn launchctl_args_match_expected_subcommands_and_missing_tolerance() {
        use std::ffi::OsStr;
        let plist = Path::new("/Users/me/Library/LaunchAgents/com.remote-control.lobby.plist");
        let domain = "gui/501";
        let target = "gui/501/com.remote-control.lobby";
        assert_eq!(launchctl_args(&Enable, domain, target, plist), Some((vec![OsStr::new("enable"), OsStr::new(target)], false)));
        assert_eq!(launchctl_args(&Disable, domain, target, plist), Some((vec![OsStr::new("disable"), OsStr::new(target)], false)));
        assert_eq!(launchctl_args(&Bootout, domain, target, plist), Some((vec![OsStr::new("bootout"), OsStr::new(target)], true)));
        assert_eq!(launchctl_args(&Bootstrap, domain, target, plist), Some((vec![OsStr::new("bootstrap"), OsStr::new(domain), plist.as_os_str()], false)));
        assert_eq!(launchctl_args(&Write, domain, target, plist), None);
        assert_eq!(launchctl_args(&Remove, domain, target, plist), None);
        assert_eq!(launchctl_args(&Defer, domain, target, plist), None);
    }
}

/// Whether the lobby starts at login.
#[allow(dead_code)]
pub fn auto_start_enabled() -> bool {
    agent_plist().exists()
}

pub fn report_to_lobby(_user_key: Option<&Path>) -> Result<()> {
    Ok(())
}

pub fn install(_allow: &[EndpointId], _user_key: Option<&Path>, _lobby: Option<u32>) -> Result<()> {
    bail!(
        "the background service is Windows only; on a Mac, `remote-control set boot on` (or the lobby's settings) starts the lobby at login"
    )
}

pub fn uninstall(_user_key: Option<&Path>, _lobby: Option<u32>) -> Result<()> {
    Ok(())
}

pub fn status() -> Result<()> {
    println!("service: not available on macOS (the lobby hosts; start at login: {})", if auto_start_enabled() { "on" } else { "off" });
    Ok(())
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
