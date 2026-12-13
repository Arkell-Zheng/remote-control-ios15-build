use std::{
    ffi::OsString,
    io::{self, Write as _},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow, bail};
use clap::Args;
use rc_ident::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use crate::release::{APP_VERSION, GITHUB_URL, manifest_urls};
const UPDATE_PUBLIC_KEY_HEX: &str = "9690e91c5328bd0ab4199ade23d4db93a66d37c9fc83a8baeb5efee017841686";

const CHECK_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub version: String,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
    pub urls: Vec<String>,
    pub sig: String,
}

#[derive(Clone, Debug)]
pub enum CheckResult {
    UpToDate { current: String },
    Available(Manifest),
}

#[derive(Args)]
pub struct UpdateArgs {
    /// Only check for a new version without downloading or installing.
    #[arg(long)]
    pub check: bool,
    /// Download and install without asking for confirmation.
    #[arg(short = 'y', long)]
    pub yes: bool,
}

#[derive(Args)]
pub struct ApplyUpdateArgs {
    #[arg(long)]
    pub target: PathBuf,
    #[arg(long, default_value_t = 0)]
    pub pid: u32,
    #[arg(long)]
    pub service: bool,
    #[arg(long)]
    pub open_lobby: bool,
    #[arg(long)]
    pub elevated: bool,
    #[arg(long)]
    pub expected_version: Option<String>,
    #[arg(long)]
    pub state_dir: Option<PathBuf>,
    #[arg(long)]
    pub attempt_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct UpdateResult {
    pub target_version: String,
    pub status: String,
    #[serde(default)]
    pub attempt_id: Option<String>,
    #[serde(default)]
    pub error: String,
    pub ts_unix: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct UpdateState {
    old_sha256: String,
    new_sha256: String,
    old_version: String,
    expected_version: String,
    attempt_id: Option<String>,
    service: bool,
}

fn canonical_payload(version: &str, sha256: &str) -> Vec<u8> {
    let v = version.trim().trim_start_matches('v');
    let h = sha256.trim().to_ascii_lowercase();
    format!("remote-control-update-v1\n{v}\n{h}\n").into_bytes()
}

fn decode_hex(s: &str, out: &mut [u8]) -> Result<()> {
    let s = s.trim();
    if s.len() != out.len() * 2 {
        bail!("unexpected hex length: expected {}, got {}", out.len() * 2, s.len());
    }
    for (i, slot) in out.iter_mut().enumerate() {
        let pair = &s[i * 2..i * 2 + 2];
        *slot = u8::from_str_radix(pair, 16).with_context(|| format!("invalid hex at byte {i}"))?;
    }
    Ok(())
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: bool,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.major, self.minor, self.patch, !self.prerelease)
            .cmp(&(other.major, other.minor, other.patch, !other.prerelease))
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let s = raw.trim().trim_start_matches('v');
    let s = s.split('+').next()?;
    let (core, prerelease) = match s.split_once('-') {
        Some((c, _)) => (c, true),
        None => (s, false),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some(SemVer { major, minor, patch, prerelease })
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    match (parse_semver(remote), parse_semver(current)) {
        (Some(r), Some(c)) => r > c,
        _ => false,
    }
}

pub fn verify_manifest(manifest: &Manifest) -> Result<()> {
    verify_manifest_with_key(manifest, UPDATE_PUBLIC_KEY_HEX)
}

fn verify_manifest_with_key(manifest: &Manifest, pubkey_hex: &str) -> Result<()> {
    if parse_semver(&manifest.version).is_none() {
        bail!("invalid version in manifest: {}", manifest.version);
    }
    let mut sha = [0u8; 32];
    decode_hex(&manifest.sha256, &mut sha).context("invalid sha256 in manifest")?;

    if !manifest.urls.iter().any(|u| u.starts_with("https://")) {
        bail!("manifest has no https download url");
    }

    let mut pk_bytes = [0u8; 32];
    decode_hex(pubkey_hex, &mut pk_bytes).context("invalid update public key")?;
    let pk = PublicKey::from_bytes(&pk_bytes).map_err(|e| anyhow!("invalid public key: {e}"))?;

    let mut sig_bytes = [0u8; 64];
    decode_hex(&manifest.sig, &mut sig_bytes).context("invalid manifest signature format")?;
    let sig = Signature::from_bytes(&sig_bytes);

    let msg = canonical_payload(&manifest.version, &manifest.sha256);
    pk.verify(&msg, &sig).map_err(|_| anyhow!("manifest signature verification failed"))?;
    Ok(())
}

fn http_client(timeout: Duration) -> Result<reqwest::Client> {
    let tls = rc_relay::tls::ca()
        .client_config(iroh_relay::tls::default_provider())
        .context("TLS setup")?;
    reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .user_agent(format!("remote-control/{APP_VERSION}"))
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout)
        .build()
        .context("HTTP client")
}

async fn fetch_manifest(client: &reqwest::Client, url: &str) -> Result<Manifest> {
    let resp = client.get(url).send().await?.error_for_status()?;
    let bytes = resp.bytes().await?;
    let manifest: Manifest = serde_json::from_slice(&bytes).context("parse manifest json")?;
    verify_manifest(&manifest)?;
    Ok(manifest)
}

fn select_newest_manifest(manifests: Vec<Manifest>) -> Option<Manifest> {
    manifests.into_iter().max_by(|a, b| {
        let va = parse_semver(&a.version);
        let vb = parse_semver(&b.version);
        va.cmp(&vb)
    })
}

pub async fn check() -> Result<CheckResult> {
    let manifest = latest_manifest(manifest_urls()).await?;
    if is_newer(&manifest.version, APP_VERSION) {
        Ok(CheckResult::Available(manifest))
    } else {
        Ok(CheckResult::UpToDate { current: APP_VERSION.to_string() })
    }
}

// Remote updates target Windows even when the controller is a Mac.
pub async fn ensure_controller_current() -> Result<()> {
    let latest = latest_manifest(crate::release::manifest_urls_for("latest.json")).await
        .context(crate::i18n::tr("无法核对线上签名版本，未发起远程升级", "Cannot verify the latest signed release; remote update cancelled"))?;
    check_controller_version(APP_VERSION, &latest.version)
}

pub fn check_controller_version(controller: &str, latest: &str) -> Result<()> {
    let current = parse_semver(controller).context("invalid controller version")?;
    let required = parse_semver(latest).context("invalid target version")?;
    if current < required {
        bail!("{} ({controller} < {latest})", crate::i18n::tr("请先升级本机，再发起远程升级", "Update this computer before updating remote devices"));
    }
    Ok(())
}

async fn latest_manifest(urls: Vec<String>) -> Result<Manifest> {
    let client = http_client(CHECK_TIMEOUT)?;
    let mut set = tokio::task::JoinSet::new();
    for url in urls {
        let c = client.clone();
        set.spawn(async move {
            let r = fetch_manifest(&c, &url).await;
            (url, r)
        });
    }

    // Collect valid manifests from all reachable mirrors so a fast but stale
    // mirror never hides a newer release on another mirror. Once the first
    // valid manifest arrives, allow a brief grace window for remaining mirrors.
    let mut valid = Vec::new();
    let mut errors = Vec::new();
    let mut grace_deadline: Option<tokio::time::Instant> = None;
    loop {
        let next = match grace_deadline {
            Some(deadline) => match tokio::time::timeout_at(deadline, set.join_next()).await {
                Ok(joined) => joined,
                Err(_) => {
                    set.abort_all();
                    break;
                }
            },
            None => set.join_next().await,
        };
        let Some(joined) = next else { break };
        match joined {
            Ok((_url, Ok(manifest))) => {
                valid.push(manifest);
                if grace_deadline.is_none() {
                    grace_deadline = Some(tokio::time::Instant::now() + Duration::from_secs(3));
                }
            }
            Ok((url, Err(e))) => errors.push(format!("{url}: {e:#}")),
            Err(e) => errors.push(format!("task failed: {e}")),
        }
    }

    select_newest_manifest(valid).ok_or_else(|| anyhow!("all update sources failed: {}", errors.join("; ")))
}

#[cfg(windows)]
struct UpdateLock {
    release: Option<std::sync::mpsc::Sender<()>>,
    holder: Option<std::thread::JoinHandle<()>>,
}

#[cfg(windows)]
impl Drop for UpdateLock {
    fn drop(&mut self) {
        self.release.take();
        if let Some(h) = self.holder.take() {
            let _ = h.join();
        }
    }
}

#[cfg(not(windows))]
struct UpdateLock {
    _file: std::fs::File,
}

#[cfg(windows)]
fn is_user_admin() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool()
}

#[cfg(not(windows))]
fn is_user_admin() -> bool {
    unsafe { libc::geteuid() == 0 }
}

#[cfg(windows)]
fn acquire_update_lock() -> Result<UpdateLock> {
    use std::sync::mpsc;
    use windows::{
        Win32::{
            Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0},
            System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
        },
        core::w,
    };

    let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);
    let (rel_tx, rel_rx) = mpsc::channel::<()>();
    let holder = std::thread::Builder::new()
        .name("rc-update-lock".into())
        .spawn(move || {
            let h = unsafe { CreateMutexW(None, false, w!("Global\\remote-control-update-lock")) }
                .context("create update mutex");
            let h = match h {
                Ok(h) => h,
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                    return;
                }
            };
            let wait = unsafe { WaitForSingleObject(h, 0) };
            if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
                unsafe {
                    let _ = CloseHandle(h);
                }
                let _ = ready_tx.send(Err(anyhow!(
                    "{}",
                    crate::i18n::tr("已有另一个更新任务正在进行，请稍后重试", "Another update is already in progress")
                )));
                return;
            }
            let _ = ready_tx.send(Ok(()));
            let _ = rel_rx.recv();
            unsafe {
                let _ = ReleaseMutex(h);
                let _ = CloseHandle(h);
            }
        })
        .context("spawn update lock thread")?;

    match ready_rx.recv() {
        Ok(Ok(())) => Ok(UpdateLock { release: Some(rel_tx), holder: Some(holder) }),
        Ok(Err(e)) => {
            let _ = holder.join();
            Err(e)
        }
        Err(_) => {
            let _ = holder.join();
            bail!("update lock thread exited unexpectedly")
        }
    }
}

#[cfg(not(windows))]
fn acquire_update_lock() -> Result<UpdateLock> {
    use std::os::fd::AsRawFd;
    let lock_path = std::env::temp_dir().join("remote-control-update.lock");
    let file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(&lock_path)
        .with_context(|| format!("open update lock {}", lock_path.display()))?;
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::WouldBlock {
            bail!(
                "{}",
                crate::i18n::tr("已有另一个更新任务正在进行，请稍后重试", "Another update is already in progress")
            );
        }
        return Err(err).with_context(|| format!("lock {}", lock_path.display()));
    }
    Ok(UpdateLock { _file: file })
}

#[cfg(windows)]
fn protected_staging_dir() -> PathBuf {
    crate::service::old_install_dir().join("update-staging")
}

#[cfg(not(windows))]
fn protected_staging_dir() -> PathBuf {
    if is_user_admin() {
        PathBuf::from("/Library/Caches/remote-control/update-staging")
    } else {
        crate::service::old_install_dir().join("update-staging")
    }
}

/// Ensures `dir` exists and restricts its DACL to SYSTEM and Administrators so
/// an unprivileged local process cannot tamper with a SYSTEM-staged update.
#[cfg(windows)]
fn ensure_protected_staging_dir() -> Result<PathBuf> {
    use windows::{
        Win32::{
            Foundation::{HLOCAL, LocalFree},
            Security::{
                ACL, Authorization::{
                    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
                    SetNamedSecurityInfoW,
                },
                DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PSECURITY_DESCRIPTOR,
                PROTECTED_DACL_SECURITY_INFORMATION,
            },
        },
        core::{BOOL, HSTRING},
    };
    let dir = protected_staging_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let sddl = HSTRING::from("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)");
    let mut sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(&sddl, SDDL_REVISION_1, &mut sd, None)
            .context("parse staging SDDL")?;
    }
    let mut present = BOOL::default();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut defaulted = BOOL::default();
    let acl_res = unsafe { GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted) };
    let set_res = if acl_res.is_ok() && present.as_bool() && !dacl.is_null() {
        let path_w = HSTRING::from(dir.as_os_str());
        let err = unsafe {
            SetNamedSecurityInfoW(
                &path_w,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(dacl),
                None,
            )
        };
        if err.0 == 0 {
            Ok(())
        } else {
            Err(anyhow!("SetNamedSecurityInfoW failed with error {}", err.0))
        }
    } else {
        Err(anyhow!("extract staging DACL failed"))
    };
    unsafe {
        let _ = LocalFree(Some(HLOCAL(sd.0)));
    }
    set_res?;
    Ok(dir)
}

#[cfg(not(windows))]
fn ensure_protected_staging_dir() -> Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    let dir = protected_staging_dir();
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .with_context(|| format!("create {}", dir.display()))?;
    let meta = std::fs::symlink_metadata(&dir)
        .with_context(|| format!("stat {}", dir.display()))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        bail!("refusing to use non-directory staging path {}", dir.display());
    }
    let euid = unsafe { libc::geteuid() };
    if meta.uid() != euid {
        bail!("staging dir {} is owned by uid {}, expected {euid}", dir.display(), meta.uid());
    }
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
        .with_context(|| format!("chmod 0700 {}", dir.display()))?;
    let meta = std::fs::symlink_metadata(&dir)
        .with_context(|| format!("re-stat {}", dir.display()))?;
    if meta.mode() & 0o022 != 0 {
        bail!("staging dir {} has unsafe permissions {:o}", dir.display(), meta.mode() & 0o777);
    }
    Ok(dir)
}

fn staging_path_for(sha256: &str) -> Result<PathBuf> {
    if crate::install::current_process_is_system() || is_user_admin() {
        let dir = ensure_protected_staging_dir()?;
        return Ok(dir.join(format!("remote-control-{sha256}.new.exe")));
    }
    let dir = std::env::temp_dir().join("remote-control-updates");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("remote-control-{sha256}.new.exe")))
}

pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = OsString::from(path.as_os_str());
    s.push(suffix);
    PathBuf::from(s)
}

pub async fn download_and_stage(
    manifest: &Manifest,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> Result<PathBuf> {
    verify_manifest(manifest)?;
    let _lock = acquire_update_lock()?;
    let stage = staging_path_for(&manifest.sha256)?;
    if stage.is_file() && file_sha256(&stage)?.eq_ignore_ascii_case(&manifest.sha256) {
        return ready_stage(stage);
    }
    let client = http_client(DOWNLOAD_TIMEOUT)?;
    let part = with_suffix(&stage, ".part");
    let mut errors = Vec::new();
    for url in manifest.urls.iter().filter(|u| u.starts_with("https://")) {
        match download_one(&client, url, &part, &manifest.sha256, &mut on_progress).await {
            Ok(()) => {
                std::fs::rename(&part, &stage)?;
                return ready_stage(stage);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                errors.push(format!("{url}: {e:#}"));
            }
        }
    }

    bail!("download failed from all sources: {}", errors.join("; "))
}

fn ready_stage(stage: PathBuf) -> Result<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
        let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(&stage)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.nlink() != 1 {
            bail!("invalid staged file: {}", stage.display());
        }
        file.set_permissions(std::fs::Permissions::from_mode(0o755))
            .with_context(|| format!("make {} executable", stage.display()))?;
    }
    Ok(stage)
}

async fn download_one(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_sha256: &str,
    on_progress: &mut impl FnMut(u64, Option<u64>),
) -> Result<()> {
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let total = resp.content_length();
    let mut file = std::fs::File::create(dest).with_context(|| format!("create {}", dest.display()))?;
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    on_progress(0, total);

    while let Some(chunk) = resp.chunk().await? {
        file.write_all(&chunk)?;
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;
        on_progress(downloaded, total);
    }
    file.flush()?;
    drop(file);

    let actual = encode_hex(&hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256.trim()) {
        bail!("sha256 mismatch: expected {}, got {}", expected_sha256.trim(), actual);
    }
    Ok(())
}

pub fn service_uses_current_exe() -> bool {
    let Some(svc_exe) = crate::install::service_exe() else {
        return false;
    };
    let Ok(me) = crate::install::live_exe() else {
        return false;
    };
    crate::install::same_file(&me, &svc_exe)
}

pub fn spawn_apply_for_attempt(
    stage: &Path,
    service: bool,
    open_lobby: bool,
    expected_version: Option<&str>,
    state_dir: Option<&Path>,
    attempt_id: Option<&str>,
) -> Result<()> {
    let target = if service {
        crate::install::service_exe().context("read configured service executable")?
    } else {
        crate::install::live_exe()?
    };
    let pid = std::process::id();
    let mut cmd = Command::new(stage);
    cmd.arg("apply-update").arg("--target").arg(&target).arg("--pid").arg(pid.to_string());
    if service {
        cmd.arg("--service");
    }
    if open_lobby {
        cmd.arg("--open-lobby");
    }
    if let Some(ver) = expected_version.map(|v| v.trim().trim_start_matches('v')).filter(|v| !v.is_empty()) {
        cmd.arg("--expected-version").arg(ver);
    }
    if let Some(dir) = state_dir {
        cmd.arg("--state-dir").arg(dir);
    }
    if let Some(id) = attempt_id {
        cmd.arg("--attempt-id").arg(id);
    }
    cmd.spawn().with_context(|| format!("launch {}", stage.display()))?;
    Ok(())
}

#[cfg(not(windows))]
fn wait_pid_exit(pid: u32, timeout_ms: u32) -> Result<()> {
    if pid == 0 {
        return Ok(());
    }
    let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
    while unsafe { libc::kill(pid as i32, 0) } == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    if unsafe { libc::kill(pid as i32, 0) } == 0 {
        bail!("old updater process {pid} did not exit");
    }
    Ok(())
}

#[cfg(windows)]
fn wait_pid_exit(pid: u32, timeout_ms: u32) -> Result<()> {
    use windows::Win32::{
        Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    if pid != 0 {
        unsafe {
            let h = match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                Ok(h) => h,
                Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => return Ok(()),
                Err(e) => return Err(e.into()),
            };
            let result = WaitForSingleObject(h, timeout_ms);
            let _ = CloseHandle(h);
            if result != WAIT_OBJECT_0 {
                bail!("old updater process {pid} did not exit");
            }
        }
    }
    Ok(())
}

pub fn can_apply_unattended(service_mode: bool) -> Result<()> {
    let exe = if service_mode {
        crate::install::service_exe()
            .or_else(|| crate::install::live_exe().ok())
            .context("locate service executable")?
    } else {
        crate::install::live_exe().context("locate current executable")?
    };
    let probe = with_suffix(&exe, &format!(".probe.{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(f) => {
            drop(f);
            let _ = std::fs::remove_file(&probe);
        }
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
            bail!(
                "{}",
                crate::i18n::tr(
                    "当前安装目录需要管理员权限（会弹出 UAC），远控中无法无人值守更新，请在本机手动更新",
                    "Current install directory requires administrator permission (UAC); unattended remote update is unavailable",
                )
            );
        }
        Err(e) => return Err(e).with_context(|| format!("check write access to {}", exe.display())),
    }
    if service_mode && !crate::install::can_control_service() {
        bail!(
            "{}",
            crate::i18n::tr(
                "当前用户无法免 UAC 控制后台服务，远控中无法无人值守更新，请在本机手动更新或重新安装后台服务",
                "Current user cannot control the background service without UAC; update locally or reinstall the service",
            )
        );
    }
    Ok(())
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn result_dir(state_dir: Option<&Path>, target: &Path, service: bool) -> PathBuf {
    if let Some(d) = state_dir {
        return d.to_path_buf();
    }
    if service {
        return crate::service::data_dir();
    }
    target.parent().map(Path::to_path_buf).unwrap_or_else(crate::service::data_dir)
}

pub fn read_update_result(dir: &Path) -> Option<UpdateResult> {
    let dir = if crate::install::current_process_is_system() { protected_staging_dir() } else { dir.to_path_buf() };
    let text = std::fs::read_to_string(dir.join("update-result.json")).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let tmp = with_suffix(path, ".tmp");
    let mut f = std::fs::File::create(&tmp)?;
    serde_json::to_writer(&mut f, value)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(tmp, path)?;
    Ok(())
}

fn write_update_result(dir: &Path, target_version: &str, attempt_id: Option<&str>, status: &str, error: &str) -> Result<()> {
    let res = UpdateResult {
        target_version: target_version.trim().trim_start_matches('v').to_string(),
        status: status.to_string(),
        attempt_id: attempt_id.map(str::to_owned),
        error: error.replace(['\r', '\n', '\t'], " ").trim().to_string(),
        ts_unix: now_unix(),
    };
    write_json_atomic(&dir.join("update-result.json"), &res)
}

fn file_sha256(path: &Path) -> io::Result<String> {
    let mut sum = Sha256::new();
    let mut f = std::fs::File::open(path)?;
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = io::Read::read(&mut f, &mut buf)?;
        if n == 0 { break; }
        sum.update(&buf[..n]);
    }
    Ok(encode_hex(&sum.finalize()))
}

#[cfg(windows)]
fn replace_file_atomic(target: &Path, replacement: &Path, backup: Option<&Path>) -> io::Result<()> {
    use windows::{
        Win32::Storage::FileSystem::{REPLACE_FILE_FLAGS, ReplaceFileW},
        core::{HSTRING, PCWSTR},
    };
    let backup = backup.map(|b| HSTRING::from(b.as_os_str()));
    unsafe {
        ReplaceFileW(
            &HSTRING::from(target.as_os_str()), &HSTRING::from(replacement.as_os_str()),
            backup.as_ref().map_or(PCWSTR::null(), |b| PCWSTR(b.as_ptr())), REPLACE_FILE_FLAGS(0), None, None,
        ).map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xffff))
    }
}

#[cfg(not(windows))]
fn replace_file_atomic(target: &Path, replacement: &Path, backup: Option<&Path>) -> io::Result<()> {
    if let Some(backup) = backup
        && target.exists()
    {
        std::fs::copy(target, backup)?;
    }
    std::fs::rename(replacement, target)
}

pub(crate) fn replace_installed(target: &Path, tmp: &Path, backup: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match replace_file_atomic(target, tmp, Some(backup)) {
            Ok(()) => return Ok(()),
            Err(e) if matches!(e.raw_os_error(), Some(32 | 33)) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => return Err(e).context("replace installed executable"),
        }
    }
}

// ReplaceFileW error 1177 can leave the original under the backup name and no target.
fn restore_original(target: &Path, backup: &Path, old_sha: &str) -> Result<()> {
    if file_sha256(target).is_ok_and(|s| s == old_sha) {
        return Ok(());
    }
    if file_sha256(backup)? != old_sha {
        bail!("backup is not the original executable; left it intact");
    }
    let restore = with_suffix(target, ".restore.tmp");
    std::fs::copy(backup, &restore)?;
    if target.try_exists()? {
        replace_file_atomic(target, &restore, None)?;
    } else {
        std::fs::rename(&restore, target)?;
    }
    if file_sha256(target)? != old_sha {
        bail!("restored executable does not match original backup");
    }
    Ok(())
}

#[cfg(not(windows))]
fn run_elevated_update(target: &Path) -> Result<()> {
    bail!("no permission to replace {}; install the new version by hand", target.display())
}

#[cfg(windows)]
fn run_elevated_update(target: &Path) -> Result<()> {
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
            UI::{
                Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_HIDE,
            },
        },
        core::{HSTRING, w},
    };
    // Elevate the installed copy, not a download in a user-writable directory.
    // The elevated updater obtains and verifies its own artifact.
    let file = HSTRING::from(target.as_os_str());
    let params = HSTRING::from("update --yes");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        lpParameters: windows::core::PCWSTR(params.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let code = unsafe {
        ShellExecuteExW(&mut info).map_err(|e| anyhow!("UAC elevation failed: {e}"))?;
        WaitForSingleObject(info.hProcess, INFINITE);
        let mut code = 1u32;
        let _ = GetExitCodeProcess(info.hProcess, &mut code);
        let _ = CloseHandle(info.hProcess);
        code
    };
    if code != 0 {
        bail!("elevated update exited with code {code}");
    }
    Ok(())
}

fn parse_version_output(stdout: &str) -> Option<String> {
    stdout
        .split_whitespace()
        .rev()
        .find(|tok| parse_semver(tok).is_some())
        .map(|tok| tok.trim().trim_start_matches('v').to_string())
}

fn verify_binary_runnable(exe: &Path, expected_version: Option<&str>) -> Result<Option<String>> {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    #[cfg(windows)]
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut cmd = Command::new(exe);
    cmd.arg("--version").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let mut child = cmd
        .spawn()
        .with_context(|| format!("launch {} --version", exe.display()))?;

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait().context("poll update sanity check")? {
            Some(status) if status.success() => {
                let output = child.wait_with_output().context("read --version output")?;
                let stdout = String::from_utf8_lossy(&output.stdout);
                let actual = parse_version_output(&stdout);
                if let Some(exp) = expected_version.map(|v| v.trim().trim_start_matches('v')).filter(|v| !v.is_empty()) {
                    if actual.as_deref() != Some(exp) {
                        bail!(
                            "new binary reported version {:?}, expected {exp}",
                            actual.as_deref().unwrap_or(stdout.trim())
                        );
                    }
                }
                return Ok(actual);
            }
            Some(status) => bail!("new binary sanity check exited with {status}"),
            None if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                bail!("new binary sanity check timed out");
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn parse_pipe_version(reply: &str) -> Option<String> {
    let mut lines = reply.lines();
    if lines.next()?.trim() != "ok" {
        return None;
    }
    let ver = lines.next()?.trim().trim_start_matches('v');
    (!ver.is_empty()).then(|| ver.to_string())
}

fn parse_pipe_peek_service(reply: &str) -> bool {
    let Some(rest) = reply.strip_prefix("ok\t") else {
        return false;
    };
    let Some(line) = rest.lines().next() else {
        return false;
    };
    let mut fields = line.split('\t');
    fields.next() == Some("me") && fields.nth(1) == Some("1")
}

fn wait_helper_ready(expected_version: Option<&str>, timeout: Duration) -> Result<String> {
    let deadline = Instant::now() + timeout;
    let mut last_err = String::from("helper pipe did not respond");
    let exp = expected_version.map(|v| v.trim().trim_start_matches('v')).filter(|v| !v.is_empty());
    while Instant::now() < deadline {
        match crate::pipe::call(crate::node::PIPE, "version", Duration::from_secs(2)) {
            Ok(reply) => {
                if let Some(ver) = parse_pipe_version(&reply) {
                    if exp.is_none_or(|e| e == ver) {
                        return Ok(ver);
                    }
                    last_err = format!("helper reported version {ver}, expected {}", exp.unwrap_or(""));
                } else {
                    last_err = format!("unexpected helper version reply: {}", reply.trim());
                }
            }
            Err(e) => {
                last_err = format!("{e:#}");
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    bail!("helper failed post-update readiness check: {last_err}")
}

fn verify_service_image(pid: u32, target: &Path) -> Result<()> {
    if let Some(img) = crate::install::process_image_path(pid) {
        if !crate::install::same_file(&img, target) {
            bail!("service PID {pid} is running {}, expected {}", img.display(), target.display());
        }
        return Ok(());
    }
    let privileged = crate::install::current_process_is_system()
        || is_user_admin();
    if privileged {
        bail!("cannot verify running service image for PID {pid}");
    }
    let cfg = crate::install::service_exe().context("read configured service executable")?;
    if !crate::install::same_file(&cfg, target) {
        bail!("service is configured for {}, expected {}", cfg.display(), target.display());
    }
    Ok(())
}

fn verify_service_healthy(target: &Path, pid: u32, version: &str, legacy_rollback: bool) -> Result<()> {
    verify_service_image(pid, target)?;
    // Earlier helpers have no "version" operation. Verify the restored on-disk hash,
    // running service image and a real, side-effect-free service-mode peek instead.
    if legacy_rollback {
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            let r = crate::pipe::call(crate::node::PIPE, "peek", Duration::from_secs(1));
            if r.is_ok_and(|body| parse_pipe_peek_service(&body)) { break; }
            if Instant::now() >= deadline { bail!("restored service helper is not ready"); }
            std::thread::sleep(Duration::from_millis(250));
        }
    } else {
        wait_helper_ready(Some(version), Duration::from_secs(12))?;
    }
    let stable_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < stable_deadline {
        std::thread::sleep(Duration::from_millis(250));
        if crate::install::service_running() != Some(true) || crate::install::service_pid() != Some(pid) {
            bail!("service exited unexpectedly during post-update health check");
        }
    }
    Ok(())
}

fn spawn_lobby_for_current_context(exe: &Path) -> Result<()> {
    if crate::install::current_process_is_system() {
        #[cfg(windows)]
        crate::install::spawn_in_active_console_user(exe, false)?;
        #[cfg(not(windows))]
        crate::install::spawn_in_active_console_user(exe)?;
        return Ok(());
    }
    Command::new(exe)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("relaunch lobby")?;
    Ok(())
}

fn spawn_lobby_checked(exe: &Path) -> Result<()> {
    let mut child = Command::new(exe)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("relaunch lobby")?;
    let deadline = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(150));
        if let Some(status) = child.try_wait().context("poll relaunched lobby")? {
            if !status.success() {
                bail!("relaunched lobby exited immediately with {status}");
            }
            return Ok(());
        }
    }
    Ok(())
}

fn journal_path(target: &Path) -> PathBuf {
    if crate::install::current_process_is_system() {
        protected_staging_dir().join("update-state.json")
    } else {
        with_suffix(target, ".update-state.json")
    }
}

/// Remove the completed update backup, or retire it to `.old*` if another
/// running process (such as an already-open lobby window) still holds the old
/// executable mapped. `cleanup_stale_files` removes `.old*` once that process exits.
fn retire_completed_backup(target: &Path, backup: &Path) -> Result<()> {
    match std::fs::remove_file(backup) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(first_err) => {
            for suffix in [".old", ".old.1", ".old.2", ".old.3", ".old.4"] {
                let slot = with_suffix(target, suffix);
                let _ = std::fs::remove_file(&slot);
                if std::fs::rename(backup, &slot).is_ok() {
                    crate::log!(
                        "completed update backup is still in use; retired to {} for deferred cleanup",
                        slot.display()
                    );
                    return Ok(());
                }
            }
            Err(first_err).with_context(|| format!("remove completed update backup {}", backup.display()))
        }
    }
}

fn finish_attempt(target: &Path, res_dir: &Path, state: &UpdateState, status: &str, error: &str) -> Result<()> {
    write_update_result(res_dir, &state.expected_version, state.attempt_id.as_deref(), status, error)?;
    let backup = with_suffix(target, ".update-backup");
    retire_completed_backup(target, &backup)?;
    std::fs::remove_file(journal_path(target))?;
    Ok(())
}

fn restore_attempt(target: &Path, state: &UpdateState, open_lobby: bool) -> Result<()> {
    if state.service {
        crate::install::stop_service_and_wait_exit()?;
    }
    restore_original(target, &with_suffix(target, ".update-backup"), &state.old_sha256)?;
    if state.service {
        let pid = crate::install::start_service_fresh()?;
        verify_service_healthy(target, pid, &state.old_version, true)?;
    } else if open_lobby {
        spawn_lobby_checked(target)?;
    }
    Ok(())
}

fn load_pending(target: &Path) -> Result<Option<UpdateState>> {
    match std::fs::read(journal_path(target)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes).context("invalid update journal; backup preserved")?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

// A restarted process confirms its own installed image; no paths from the journal are executed.
fn confirm_interrupted_start(target: &Path, state: &UpdateState, result: &Path) -> Result<bool> {
    let sha = match file_sha256(target) {
        Ok(sha) => sha,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let status = if sha == state.new_sha256 {
        "ok"
    } else if sha == state.old_sha256 {
        "rolled_back"
    } else {
        return Ok(false);
    };
    if state.attempt_id.is_some() && let Some(receipt) = read_update_result(result)
        && receipt.attempt_id == state.attempt_id && receipt.target_version == state.expected_version
        && (receipt.status == status || (status == "ok" && receipt.status == "lobby_pending"))
    {
        finish_attempt(target, result, state, &receipt.status, &receipt.error)?;
        return Ok(true);
    }
    if state.service {
        let Some(pid) = crate::install::service_pid() else { return Ok(false) };
        if !crate::install::service_exe().is_some_and(|p| crate::install::same_file(&p, target)) { return Ok(false); }
        if let Err(e) = verify_service_healthy(target, pid, &state.expected_version, status == "rolled_back") {
            crate::log!("interrupted update: service not ready: {e:#}");
            return Ok(false);
        }
    } else if verify_binary_runnable(target, Some(if status == "ok" { &state.expected_version } else { &state.old_version })).is_err() {
        return Ok(false);
    }
    if cfg!(windows) && state.service && state.attempt_id.is_some() && status == "ok" {
        finish_attempt(target, result, state, "lobby_pending", "service recovered; lobby handoff unconfirmed")?;
    } else {
        finish_attempt(target, result, state, status, if status == "rolled_back" { "original version recovered" } else { "" })?;
    }
    Ok(true)
}

pub fn apply_update(args: ApplyUpdateArgs) -> Result<()> {
    let target = if args.service {
        let target = crate::install::service_exe().context("read configured service executable")?;
        if !target.is_absolute() || !target.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe")) {
            bail!("invalid configured service executable: {}", target.display());
        }
        target
    } else {
        args.target.clone()
    };
    let system = crate::install::current_process_is_system();
    let res_dir = if system { ensure_protected_staging_dir()? } else { result_dir(args.state_dir.as_deref(), &target, args.service) };
    let _lock = acquire_update_lock()?;
    wait_pid_exit(args.pid, 15_000)?;
    let self_exe = crate::install::live_exe()?;
    let tmp = with_suffix(&target, ".update.tmp");
    let backup = with_suffix(&target, ".update-backup");
    if let Some(state) = load_pending(&target)? {
        if state.service != args.service { bail!("unfinished update belongs to a different mode"); }
        if !confirm_interrupted_start(&target, &state, &res_dir)? {
            restore_attempt(&target, &state, false).context("recover interrupted update; backup preserved")?;
            finish_attempt(&target, &res_dir, &state, "rolled_back", "recovered interrupted update")?;
        }
    }
    if backup.try_exists()? {
        bail!("unclaimed update backup {}; not overwriting it", backup.display());
    }
    // Finish elevation, flushing and version checks before changing the running service.
    let stage = (|| -> Result<()> {
        let _ = std::fs::remove_file(&tmp);
        std::fs::copy(&self_exe, &tmp)?;
        std::fs::OpenOptions::new().write(true).open(&tmp)?.sync_all()?;
        Ok(())
    })();
    if let Err(e) = stage {
        let _ = std::fs::remove_file(&tmp);
        if !system && !args.elevated && !is_user_admin() && e.downcast_ref::<io::Error>().is_some_and(|e| e.kind() == io::ErrorKind::PermissionDenied) {
            drop(_lock);
            run_elevated_update(&target)?;
            let actual = verify_binary_runnable(&target, None)?.context("updated version unknown")?;
            if let Some(exp) = args.expected_version.as_deref().map(|v| v.trim().trim_start_matches('v')).filter(|v| !v.is_empty())
                && actual != exp
                && !is_newer(&actual, exp)
            {
                bail!("elevated update installed version {actual}, expected at least {exp}");
            }
            if args.open_lobby { spawn_lobby_for_current_context(&target)?; }
            return Ok(());
        }
        return Err(e);
    }
    let prepared = (|| -> Result<UpdateState> {
        let expected_version = verify_binary_runnable(&self_exe, args.expected_version.as_deref())?.context("staged version unknown")?;
        let old_version = verify_binary_runnable(&target, None)?.context("installed version unknown")?;
        let new_sha256 = file_sha256(&self_exe)?;
        if file_sha256(&tmp)? != new_sha256 { bail!("staged executable changed"); }
        let state = UpdateState {
            old_sha256: file_sha256(&target)?, old_version, new_sha256, expected_version,
            attempt_id: args.attempt_id.clone(), service: args.service,
        };
        write_json_atomic(&journal_path(&target), &state).context("persist update journal before stopping service")?;
        Ok(state)
    })();
    let state = match prepared {
        Ok(state) => state,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            write_update_result(&res_dir, args.expected_version.as_deref().unwrap_or(""), args.attempt_id.as_deref(), "failed", &format!("{e:#}"))?;
            return Err(e);
        }
    };
    #[cfg(windows)]
    let old_lobby = (args.service && system && !args.elevated)
        .then(|| crate::lobby::handoff::capture(&target));
    let install = (|| -> Result<()> {
        let old_pid = if args.service {
            crate::install::stop_service_and_wait_exit()?
        } else {
            None
        };
        replace_installed(&target, &tmp, &backup)?;
        if file_sha256(&target)? != state.new_sha256 { bail!("installed executable differs from staged update"); }
        if args.service {
            let pid = crate::install::start_service_fresh()?;
            if Some(pid) == old_pid {
                bail!("service PID did not change after restart (still {pid})");
            }
            verify_service_healthy(&target, pid, &state.expected_version, false)?;
        } else if args.open_lobby && !args.elevated {
            spawn_lobby_checked(&target)?;
        }
        Ok(())
    })();
    if let Err(e) = install {
        let _ = std::fs::remove_file(&tmp);
        if let Err(restore) = restore_attempt(&target, &state, args.open_lobby && !system && !args.elevated) {
            let msg = format!("{e:#}; rollback failed: {restore:#}");
            write_update_result(&res_dir, &state.expected_version, state.attempt_id.as_deref(), "failed", &msg)?;
            bail!("{msg}; backup and journal retained");
        }
        finish_attempt(&target, &res_dir, &state, "rolled_back", &format!("{e:#}"))?;
        return Err(e);
    }
    // The installed service is healthy. A UI failure must never roll it back,
    // but must not publish a full-success receipt either.
    #[cfg(windows)]
    if let Some(previous) = old_lobby {
        let result = previous.and_then(|old| {
            crate::lobby::handoff::handoff(old, args.open_lobby, &target, &backup, |hidden| {
                crate::install::spawn_in_active_console_user(&target, hidden)
            })
        });
        return match result {
            Ok(()) => finish_attempt(&target, &res_dir, &state, "ok", ""),
            Err(e) => {
                crate::log!("service updated; lobby handoff pending: {e:#}");
                finish_attempt(&target, &res_dir, &state, "lobby_pending", &format!("{e:#}"))
            }
        };
    }
    finish_attempt(&target, &res_dir, &state, "ok", "")?;
    if args.service && args.open_lobby && !args.elevated {
        if let Err(e) = spawn_lobby_for_current_context(&target) { crate::log!("update succeeded; lobby not reopened: {e:#}"); }
    }
    Ok(())
}

/// Schedules stale update artifact cleanup after a short boot-health grace
/// window so `.old` backups stay intact while `apply-update` verifies startup.
pub fn schedule_stale_cleanup() {
    let _ = std::thread::Builder::new().name("rc-update-cleanup".into()).spawn(|| {
        std::thread::sleep(Duration::from_secs(10));
        cleanup_stale_files();
    });
}

pub fn cleanup_stale_files() {
    let Ok(exe) = crate::install::live_exe() else {
        return;
    };
    let name = exe.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if name.ends_with(".new") {
        return;
    }
    // Re-read the journal under the same lock that commits the update.
    let Ok(_lock) = acquire_update_lock() else { return; };
    if let Ok(Some(pending)) = load_pending(&exe) {
        let result = if crate::install::current_process_is_system() { protected_staging_dir() } else { result_dir(None, &exe, pending.service) };
        if let Err(e) = confirm_interrupted_start(&exe, &pending, &result) {
            crate::log!("interrupted update not confirmed, retained backup: {e:#}");
        }
    }
    let now = std::time::SystemTime::now();
    for suffix in [".new", ".tmp"] {
        let candidate = with_suffix(&exe, suffix);
        if let Ok(meta) = std::fs::metadata(&candidate) {
            let recent = meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .is_some_and(|age| age < Duration::from_secs(600));
            if !recent {
                let _ = std::fs::remove_file(candidate);
            }
        }
    }
    for suffix in [".old", ".old.1", ".old.2", ".old.3", ".old.4"] {
        let candidate = with_suffix(&exe, suffix);
        if candidate.exists() {
            let _ = std::fs::remove_file(candidate);
        }
    }
    let staging = if crate::install::current_process_is_system() || is_user_admin() {
        protected_staging_dir()
    } else {
        std::env::temp_dir().join("remote-control-updates")
    };
    if let Ok(entries) = std::fs::read_dir(staging) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.file_name().and_then(|s| s.to_str()).is_some_and(|s| s.starts_with("remote-control-") && (s.ends_with(".new.exe") || s.ends_with(".new.exe.part")))
                && p.is_file()
                && p.metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|m| now.duration_since(m).ok())
                    .is_none_or(|age| age >= Duration::from_secs(600))
            {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

pub fn run_cli(args: UpdateArgs) -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
    println!("Current version: v{APP_VERSION}");
    println!("Checking for updates...");

    match rt.block_on(check())? {
        CheckResult::UpToDate { current } => {
            println!("Already up to date (v{current}).");
            Ok(())
        }
        CheckResult::Available(manifest) => {
            let next = manifest.version.trim().trim_start_matches('v');
            println!("New version available: v{next}");
            if !manifest.notes.trim().is_empty() {
                println!("{}", manifest.notes.trim());
            }
            if args.check {
                return Ok(());
            }
            if !args.yes {
                print!("Download and install v{next}? [y/N]: ");
                io::stdout().flush()?;
                let mut line = String::new();
                io::stdin().read_line(&mut line)?;
                let ok = matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes");
                if !ok {
                    println!("Cancelled.");
                    return Ok(());
                }
            }

            let mut last_pct = 200u64;
            let stage = rt.block_on(download_and_stage(&manifest, |done, total| {
                if let Some(t) = total.filter(|&v| v > 0) {
                    let pct = done.saturating_mul(100) / t;
                    if pct >= last_pct.wrapping_add(10) || last_pct == 200 || done == t {
                        last_pct = pct;
                        println!("Downloading... {pct}% ({:.1} / {:.1} MB)", done as f64 / 1e6, t as f64 / 1e6);
                    }
                }
            }))?;

            let service = service_uses_current_exe();
            let target = crate::install::live_exe()?;
            println!("Applying update...");
            let mut cmd = Command::new(&stage);
            cmd.arg("apply-update")
                .arg("--target")
                .arg(&target)
                .arg("--pid")
                .arg("0")
                .arg("--expected-version")
                .arg(next);
            if service {
                cmd.arg("--service");
            }
            let status = cmd.status().with_context(|| format!("run {}", stage.display()))?;
            if !status.success() {
                bail!("update helper exited with {status}");
            }
            println!("Updated to v{next}.");
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_update_requires_controller_at_least_as_new_as_target() {
        assert!(check_controller_version("1.2.9", "v1.2.10").is_err());
        assert!(check_controller_version("1.2.10-rc", "v1.2.10").is_err());
        assert!(check_controller_version("", "1.2.10").is_err());
        assert!(check_controller_version("1.2.10", "bad").is_err());
        assert!(check_controller_version("1.2.10", "v1.2.10").is_ok());
        assert!(check_controller_version("1.3.0", "v1.2.10").is_ok());
    }

    #[test]
    fn semver_ordering() {
        assert!(is_newer("0.3.1", "0.3.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(is_newer("0.3.1", "0.3.1-rc1"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.2.9", "0.3.0"));
        assert!(!is_newer("0.3.1-rc1", "0.3.1"));
    }

    #[test]
    fn verifies_node_ed25519_signature() {
        let m = Manifest {
            version: "0.3.1".into(),
            sha256: "0".repeat(64),
            notes: "test".into(),
            urls: vec!["https://github.com/Peteroooooooo/remote-control/releases/download/v0.3.1/remote-control.exe".into()],
            sig: "fc107aa84f23e17d30fa3bdf4088801a508d40269e7465e2eb3ce6aa70f24c5319a42156cd07255f733fe97c20832466d13a9c8feb9381510362f2076f27ae0c".into(),
        };
        verify_manifest_with_key(&m, UPDATE_PUBLIC_KEY_HEX).expect("valid signature");

        let mut bad = m.clone();
        bad.version = "0.3.2".into();
        assert!(verify_manifest_with_key(&bad, UPDATE_PUBLIC_KEY_HEX).is_err());

        let mut http_only = m.clone();
        http_only.urls = vec!["http://example.com/rc.exe".into()];
        assert!(verify_manifest_with_key(&http_only, UPDATE_PUBLIC_KEY_HEX).is_err());
    }

    #[test]
    fn select_newest_manifest_prefers_higher_semver() {
        let mk = |v: &str| Manifest {
            version: v.into(),
            sha256: "0".repeat(64),
            notes: String::new(),
            urls: vec!["https://example.com/rc.exe".into()],
            sig: "0".repeat(128),
        };
        let picked = select_newest_manifest(vec![mk("1.2.10"), mk("1.2.12"), mk("1.2.11")]).unwrap();
        assert_eq!(picked.version, "1.2.12");
    }

    #[test]
    fn atomic_replace_and_rollback_restores_original_binary() {
        let dir = std::env::temp_dir().join(format!("rc-update-rollback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("remote-control.exe");
        let tmp = with_suffix(&target, ".tmp");
        let backup = with_suffix(&target, ".update-backup");
        std::fs::write(&target, b"old-binary-v057").unwrap();
        std::fs::write(&tmp, b"broken-new").unwrap();

        replace_file_atomic(&target, &tmp, Some(&backup)).expect("atomic replace");
        assert!(!tmp.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"broken-new");
        assert_eq!(std::fs::read(&backup).unwrap(), b"old-binary-v057");

        let old_hash = file_sha256(&backup).unwrap();
        restore_original(&target, &backup, &old_hash).unwrap();
        // An interrupted replacement (ERROR_UNABLE_TO_MOVE_REPLACEMENT_2) leaves only its backup and staged file.
        std::fs::remove_file(&target).unwrap();
        std::fs::write(&tmp, b"staged").unwrap();
        restore_original(&target, &backup, &old_hash).unwrap();
        assert_eq!(std::fs::read(&tmp).unwrap(), b"staged");
        std::fs::remove_file(&tmp).unwrap();

        assert!(!tmp.exists());
        assert!(backup.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"old-binary-v057");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_binary_runnable_rejects_corrupt_file() {
        let dir = std::env::temp_dir().join(format!("rc-update-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("broken.exe");
        std::fs::write(&bad, b"not-a-valid-pe-binary").unwrap();
        assert!(verify_binary_runnable(&bad, None).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(bad.metadata().unwrap().permissions().mode() & 0o111, 0);
            let stage = dir.join("staged");
            std::fs::hard_link(&bad, &stage).unwrap();
            assert!(ready_stage(stage.clone()).is_err());
            std::fs::remove_file(&stage).unwrap();
            std::fs::copy(&bad, &stage).unwrap();
            ready_stage(stage.clone()).unwrap();
            assert_ne!(stage.metadata().unwrap().permissions().mode() & 0o100, 0);
            assert_eq!(bad.metadata().unwrap().permissions().mode() & 0o111, 0);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_version_and_pipe_replies() {
        assert_eq!(parse_version_output("remote-control 1.2.12\n"), Some("1.2.12".into()));
        assert_eq!(parse_version_output("v1.2.13"), Some("1.2.13".into()));
        assert_eq!(parse_pipe_version("ok\n1.2.12\n"), Some("1.2.12".into()));
        assert_eq!(parse_pipe_version("err\tboom\n"), None);
        assert!(parse_pipe_peek_service("ok\tme\tabc123\t1\tdesktop\nsettings\tfoo\n"));
        assert!(!parse_pipe_peek_service("ok\tme\tabc123\t0\tdesktop\nsettings\tfoo\n"));
        assert!(!parse_pipe_peek_service("err\tboom\n"));
    }

    #[test]
    fn update_result_round_trip() {
        let dir = std::env::temp_dir().join(format!("rc-update-res-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        write_update_result(&dir, "v1.2.13", Some("retry-2"), "rolled_back", "service failed\nline2").unwrap();
        let got = read_update_result(&dir).expect("read result");
        assert_eq!(got.target_version, "1.2.13");
        assert_eq!(got.status, "rolled_back");
        assert_eq!(got.attempt_id.as_deref(), Some("retry-2"));
        assert_eq!(got.error, "service failed line2");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
