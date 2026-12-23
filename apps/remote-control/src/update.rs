#[cfg(windows)]
use std::io::IsTerminal as _;
use std::{
    ffi::OsString,
    io::{self, Read as _, Write as _},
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
// Keep total mirror download budget strictly under the controller's 190 s reply wait.
const TOTAL_DOWNLOAD_BUDGET: Duration = Duration::from_secs(150);
const HELPER_READY_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Manifest {
    pub version: String,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
    pub urls: Vec<String>,
    pub sig: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_arch: Option<String>,
}

#[derive(Deserialize)]
struct MacosManifest {
    version: String,
    #[serde(default)]
    notes: String,
    platforms: std::collections::BTreeMap<String, MacosPlatformAsset>,
}

#[derive(Deserialize)]
struct MacosPlatformAsset {
    sha256: String,
    #[serde(rename = "size")]
    _size: u64,
    urls: Vec<String>,
    sig: String,
}

fn mac_arch(cpu: &str) -> Result<&'static str> {
    match cpu {
        "aarch64" => Ok("arm64"),
        "x86_64" => Ok("x86_64"),
        _ => bail!("unsupported macOS architecture: {cpu}"),
    }
}

#[derive(Clone, Copy)]
enum ManifestKind {
    Legacy,
    Macos(&'static str),
}

impl ManifestKind {
    fn parse(self, bytes: &[u8]) -> Result<Manifest> {
        match self {
            Self::Legacy => {
                let m: Manifest = serde_json::from_slice(bytes).context("parse manifest json")?;
                if m.target_arch.is_some() {
                    bail!("unexpected macOS architecture in legacy update manifest");
                }
                Ok(m)
            }
            Self::Macos(arch) => {
                let mut mac: MacosManifest = serde_json::from_slice(bytes).context("parse macOS manifest json")?;
                let asset = mac.platforms.remove(arch).with_context(|| format!("missing macOS asset for {arch}"))?;
                Ok(Manifest { version: mac.version, notes: mac.notes, sha256: asset.sha256,
                    urls: asset.urls, sig: asset.sig, target_arch: Some(arch.to_owned()) })
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum CheckResult {
    UpToDate { current: String },
    Available(Manifest),
    ManualUpdate { version: String, notes: String, release_url: String },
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
    #[arg(long)]
    pub staged: Option<PathBuf>,
    #[arg(long)]
    pub expected_sha256: Option<String>,
    #[arg(long, default_value_t = 0)]
    pub pid: u32,
    #[arg(long)]
    pub service: bool,
    #[arg(long)]
    pub open_lobby: bool,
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
    if !s.is_ascii() || s.len() != out.len() * 2 {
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

#[derive(Clone, Debug, PartialEq, Eq)]
enum PreIdent {
    Num(u64),
    Text(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (self, other) {
            (PreIdent::Num(a), PreIdent::Num(b)) => a.cmp(b),
            (PreIdent::Num(_), PreIdent::Text(_)) => Ordering::Less,
            (PreIdent::Text(_), PreIdent::Num(_)) => Ordering::Greater,
            (PreIdent::Text(a), PreIdent::Text(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    prerelease: Vec<PreIdent>,
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.prerelease.is_empty(), other.prerelease.is_empty()) {
                (true, true) => Ordering::Equal,
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.prerelease.cmp(&other.prerelease),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let s = raw.trim().trim_start_matches('v').split('+').next()?;
    let (core, pre_raw) = match s.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (s, None),
    };
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let mut prerelease = Vec::new();
    if let Some(pre) = pre_raw {
        if pre.is_empty() {
            return None;
        }
        for id in pre.split('.') {
            if id.is_empty() {
                return None;
            }
            prerelease.push(match id.parse::<u64>() {
                Ok(n) => PreIdent::Num(n),
                Err(_) => PreIdent::Text(id.to_string()),
            });
        }
    }
    Some(SemVer { major, minor, patch, prerelease })
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    matches!((parse_semver(remote), parse_semver(current)), (Some(r), Some(c)) if r > c)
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
    let payload = match manifest.target_arch.as_deref() {
        None => canonical_payload(&manifest.version, &manifest.sha256),
        Some(arch @ ("arm64" | "x86_64")) => {
            let version = &manifest.version;
            let hash = &manifest.sha256;
            // Also used as one filename component. Never normalize a path or sign a different string.
            if version.starts_with('v') || version.contains("..") || version.len() > 128 ||
                !version.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)) ||
                !hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()) || hash.len() != 64
            {
                bail!("invalid canonical macOS version or sha256");
            }
            format!("remote-control-update-macos-v1\n{arch}\n{version}\n{hash}\n").into_bytes()
        }
        Some(arch) => bail!("unsupported macOS update architecture: {arch}"),
    };
    pk.verify(&payload, &sig)
        .map_err(|_| anyhow!("manifest signature verification failed"))
}

fn is_direct_mirror(url: &str) -> bool {
    url.starts_with("https://cnb.cool/")
}

fn http_client(timeout: Duration, no_proxy: bool) -> Result<reqwest::Client> {
    let tls = rc_relay::tls::ca()
        .client_config(iroh_relay::tls::default_provider())
        .context("TLS setup")?;
    let mut builder = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .user_agent(format!("remote-control/{APP_VERSION}"))
        .connect_timeout(Duration::from_secs(8))
        .timeout(timeout);
    if no_proxy {
        builder = builder.no_proxy();
    }
    builder.build().context("HTTP client")
}

async fn fetch_manifest(client: &reqwest::Client, url: &str, kind: ManifestKind) -> Result<Manifest> {
    let resp = client.get(url).send().await?.error_for_status()?;
    let bytes = resp.bytes().await?;
    let manifest = kind.parse(&bytes)?;
    verify_manifest(&manifest)?;
    Ok(manifest)
}

fn select_newest_manifest(manifests: Vec<Manifest>) -> Option<Manifest> {
    manifests.into_iter().max_by(|a, b| parse_semver(&a.version).cmp(&parse_semver(&b.version)))
}

pub async fn check() -> Result<CheckResult> {
    if cfg!(target_os = "macos") {
        return mac_check(
            latest_manifest(manifest_urls(), ManifestKind::Macos(mac_arch(std::env::consts::ARCH)?)).await,
            latest_manifest(crate::release::manifest_urls_for("latest.json"), ManifestKind::Legacy),
            APP_VERSION,
        ).await;
    }
    let manifest = latest_manifest(manifest_urls(), ManifestKind::Legacy).await?;
    if is_newer(&manifest.version, APP_VERSION) {
        Ok(CheckResult::Available(manifest))
    } else {
        Ok(CheckResult::UpToDate { current: APP_VERSION.to_string() })
    }
}

#[derive(Debug)]
struct AllNotFound;
impl std::fmt::Display for AllNotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("all update manifest sources returned HTTP 404")
    }
}
impl std::error::Error for AllNotFound {}

fn mac_release_url() -> String { format!("{GITHUB_URL}/releases/latest") }

async fn mac_check(
    primary: Result<Manifest>,
    fallback: impl std::future::Future<Output = Result<Manifest>>,
    current: &str,
) -> Result<CheckResult> {
    let current_result = || CheckResult::UpToDate { current: current.to_owned() };
    match primary {
        Ok(m) if is_newer(&m.version, current) => Ok(CheckResult::Available(m)),
        Ok(_) => Ok(current_result()),
        Err(e) if e.is::<AllNotFound>() => match fallback.await {
            Ok(m) if is_newer(&m.version, current) => Ok(CheckResult::ManualUpdate {
                version: m.version, notes: m.notes, release_url: mac_release_url(),
            }),
            Ok(_) => Ok(current_result()),
            Err(_) => bail!("{}: {}", crate::i18n::tr(
                "当前发布尚未提供 macOS 更新清单，也无法确认最新版本。请前往发布页手动查看",
                "This release has no macOS update manifest and the latest version could not be verified. Check Releases manually",
            ), mac_release_url()),
        },
        Err(e) => Err(e),
    }
}

pub async fn ensure_controller_current() -> Result<()> {
    let (urls, kind) = if cfg!(target_os = "macos") {
        (
            crate::release::manifest_urls_for("latest-macos.json"),
            ManifestKind::Macos(mac_arch(std::env::consts::ARCH)?),
        )
    } else {
        (crate::release::manifest_urls_for("latest.json"), ManifestKind::Legacy)
    };
    let latest = latest_manifest(urls, kind)
        .await
        .context(crate::i18n::tr(
            "无法核对线上签名版本，未发起远程升级",
            "Cannot verify the latest signed release; remote update cancelled",
        ))?;
    check_controller_version(APP_VERSION, &latest.version)
}

pub fn check_controller_version(controller: &str, latest: &str) -> Result<()> {
    let current = parse_semver(controller).context("invalid controller version")?;
    let required = parse_semver(latest).context("invalid target version")?;
    if current < required {
        bail!(
            "{} ({controller} < {latest})",
            crate::i18n::tr("请先升级本机，再发起远程升级", "Update this computer before updating remote devices")
        );
    }
    Ok(())
}

async fn latest_manifest(urls: Vec<String>, kind: ManifestKind) -> Result<Manifest> {
    let source_count = urls.len();
    let mut not_found = 0;
    let direct = http_client(CHECK_TIMEOUT, true)?;
    let proxied = http_client(CHECK_TIMEOUT, false)?;
    let mut set = tokio::task::JoinSet::new();
    for url in urls {
        let d = direct.clone();
        let p = proxied.clone();
        set.spawn(async move {
            let res = if is_direct_mirror(&url) {
                fetch_manifest(&d, &url, kind).await
            } else {
                match fetch_manifest(&p, &url, kind).await {
                    Ok(m) => Ok(m),
                    Err(_) => fetch_manifest(&d, &url, kind).await,
                }
            };
            (url, res)
        });
    }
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
            Ok((url, Err(e))) => {
                if e.downcast_ref::<reqwest::Error>().and_then(|e| e.status()) == Some(reqwest::StatusCode::NOT_FOUND) {
                    not_found += 1;
                }
                errors.push(format!("{url}: {e:#}"));
            }
            Err(e) => errors.push(format!("task failed: {e}")),
        }
    }
    if matches!(kind, ManifestKind::Macos(_)) && source_count > 0 && not_found == source_count {
        return Err(AllNotFound.into());
    }
    select_newest_manifest(valid).ok_or_else(|| anyhow!("all update sources failed: {}", errors.join("; ")))
}

struct UpdateLock {
    _file: std::fs::File,
}

fn acquire_update_lock(state_dir: &Path) -> Result<UpdateLock> {
    std::fs::create_dir_all(state_dir).with_context(|| format!("create {}", state_dir.display()))?;
    let lock_path = state_dir.join("update.lock");
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        match std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&lock_path)
        {
            Ok(file) => Ok(UpdateLock { _file: file }),
            Err(e) if e.raw_os_error() == Some(32) => bail!(
                "{}",
                crate::i18n::tr("已有另一个更新任务正在进行，请稍后重试", "Another update is already in progress")
            ),
            Err(e) => Err(e).with_context(|| format!("lock {}", lock_path.display())),
        }
    }
    #[cfg(not(windows))]
    {
        use std::os::fd::AsRawFd;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&lock_path)
            .with_context(|| format!("open update lock {}", lock_path.display()))?;
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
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
}

#[cfg(windows)]
fn is_user_admin() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool()
}

#[cfg(not(windows))]
fn is_user_admin() -> bool {
    unsafe { libc::geteuid() == 0 }
}

pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut s = OsString::from(path.as_os_str());
    s.push(suffix);
    PathBuf::from(s)
}

#[cfg(any(test, not(target_os = "macos")))]
fn verify_pe_header(path: &Path) -> Result<()> {
    let mut buf = [0u8; 4096];
    let n = std::fs::File::open(path)
        .with_context(|| format!("open {}", path.display()))?
        .read(&mut buf)?;
    if n == 0 {
        bail!("staged update file is empty");
    }
    #[cfg(windows)]
    {
        if n < 64 || &buf[0..2] != b"MZ" {
            bail!("staged update is not a valid Windows executable (missing MZ header)");
        }
        let pe_off = u32::from_le_bytes([buf[60], buf[61], buf[62], buf[63]]) as usize;
        if pe_off + 6 > n || &buf[pe_off..pe_off + 4] != b"PE\0\0" {
            bail!("staged update is not a valid Windows executable (missing PE header)");
        }
        let machine = u16::from_le_bytes([buf[pe_off + 4], buf[pe_off + 5]]);
        if !matches!(machine, 0x8664 | 0xAA64) {
            bail!("staged update has unsupported PE machine type 0x{machine:04x}");
        }
    }
    Ok(())
}

/// Downloads and verifies the release payload directly to `<target>.new` on the
/// same volume. Never writes a temporary `.exe` or executes downloaded bytes.
pub async fn download_and_stage(
    manifest: &Manifest,
    on_progress: impl FnMut(u64, Option<u64>),
) -> Result<PathBuf> {
    verify_manifest(manifest)?;
    #[cfg(target_os = "macos")]
    { return download_macos_package(manifest, on_progress).await; }
    #[cfg(not(target_os = "macos"))]
    { download_executable(manifest, on_progress).await }
}

#[cfg(not(target_os = "macos"))]
async fn download_executable(manifest: &Manifest, mut on_progress: impl FnMut(u64, Option<u64>)) -> Result<PathBuf> {
    if manifest.target_arch.is_some() { bail!("expected an executable update manifest, not a macOS package"); }
    let target = crate::install::live_exe()?;
    let state_dir = canonical_state_dir(None, &target, service_uses_current_exe());
    let _lock = acquire_update_lock(&state_dir)?;
    let staged = with_suffix(&target, ".new");
    if staged.is_file()
        && file_sha256(&staged).is_ok_and(|h| h.eq_ignore_ascii_case(manifest.sha256.trim()))
        && verify_pe_header(&staged).is_ok()
    {
        return Ok(staged);
    }

    let part = with_suffix(&target, ".new.part");
    let deadline = Instant::now() + TOTAL_DOWNLOAD_BUDGET;
    let mut errors = Vec::new();
    for url in manifest.urls.iter().filter(|u| u.starts_with("https://")) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining < Duration::from_secs(5) {
            errors.push("download time budget exceeded".into());
            break;
        }
        let direct_only = is_direct_mirror(url);
        let client = http_client(remaining, direct_only)?;
        let res = match download_one(&client, url, &part, &manifest.sha256, &mut on_progress).await {
            Ok(()) => Ok(()),
            Err(e) if !direct_only => {
                let _ = std::fs::remove_file(&part);
                let retry_remaining = deadline.saturating_duration_since(Instant::now());
                if retry_remaining >= Duration::from_secs(5) {
                    let direct_client = http_client(retry_remaining, true)?;
                    download_one(&direct_client, url, &part, &manifest.sha256, &mut on_progress).await
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        };
        match res {
            Ok(()) => {
                verify_pe_header(&part)?;
                move_file_replace(&part, &staged)
                    .with_context(|| format!("finalize {}", staged.display()))?;
                return Ok(staged);
            }
            Err(e) => {
                let _ = std::fs::remove_file(&part);
                errors.push(format!("{url}: {e:#}"));
            }
        }
    }

    bail!("download failed from all sources: {}", errors.join("; "))
}

#[cfg(not(target_os = "macos"))]
async fn download_one(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    expected_sha256: &str,
    on_progress: &mut impl FnMut(u64, Option<u64>),
) -> Result<()> {
    let resp = client.get(url).send().await?.error_for_status()?;
    let mut file = std::fs::File::create(dest).with_context(|| format!("create {}", dest.display()))?;
    write_download(resp, &mut file, expected_sha256, on_progress).await
}

async fn write_download(
    mut resp: reqwest::Response, file: &mut std::fs::File, expected_sha256: &str,
    on_progress: &mut impl FnMut(u64, Option<u64>),
) -> Result<()> {
    let total = resp.content_length();
    let mut hasher = Sha256::new();
    let mut downloaded = 0u64;
    on_progress(0, total);

    while let Some(chunk) = resp.chunk().await? {
        file.write_all(&chunk)?;
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;
        on_progress(downloaded, total);
    }
    file.sync_all()?;

    let actual = encode_hex(&hasher.finalize());
    if !actual.eq_ignore_ascii_case(expected_sha256.trim()) {
        bail!("sha256 mismatch: expected {}, got {}", expected_sha256.trim(), actual);
    }
    Ok(())
}

#[cfg(any(test, target_os = "macos"))]
fn verify_zip_header(reader: &mut impl io::Read) -> Result<()> {
    let mut header = [0; 4];
    reader.read_exact(&mut header).context("incomplete ZIP header")?;
    if &header != b"PK\x03\x04" { bail!("invalid ZIP local file header"); }
    Ok(())
}

#[cfg(target_os = "macos")]
struct PackagePart {
    path: PathBuf,
    file: std::fs::File,
    private_temp_dir: Option<PathBuf>,
}

#[cfg(target_os = "macos")]
impl Drop for PackagePart {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        // Only the directory we created is disposable. remove_dir preserves a completed package.
        if let Some(parent) = &self.private_temp_dir { let _ = std::fs::remove_dir(parent); }
    }
}

#[cfg(target_os = "macos")]
fn package_nonce() -> Result<String> {
    let mut nonce = [0; 16];
    getrandom::fill(&mut nonce).map_err(|e| anyhow!("create temporary package name: {e}"))?;
    Ok(encode_hex(&nonce))
}

#[cfg(target_os = "macos")]
fn package_destination(name: &str) -> Result<(PathBuf, PackagePart)> {
    use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
    let make_part = |dir: &Path| -> Result<(PathBuf, PackagePart)> {
        let path = dir.join(format!(".remote-control-{}.part", package_nonce()?));
        let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(&path)?;
        Ok((dir.join(name), PackagePart { path, file, private_temp_dir: None }))
    };
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute()) {
        let cache = (home.join("Library/Caches/Remote Control/Updates"), true);
        let downloads = (home.join("Downloads"), false);
        let candidates = if can_apply_in_place() { [cache, downloads] } else { [downloads, cache] };
        for (dir, create) in candidates {
            if (!create || std::fs::create_dir_all(&dir).is_ok()) && let Ok(dest) = make_part(&dir) {
                return Ok(dest);
            }
        }
    }
    // Never put a predictable final filename directly in a shared temp directory.
    let tmp = std::env::temp_dir();
    let base = if tmp.is_absolute() { tmp } else { PathBuf::from("/tmp") };
    let dir = base.join(format!("remote-control-update-{}", package_nonce()?));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    match make_part(&dir) {
        Ok((dest, mut part)) => {
            part.private_temp_dir = Some(dir);
            Ok((dest, part))
        }
        Err(e) => {
            let _ = std::fs::remove_dir(&dir);
            Err(e)
        }
    }
}

#[cfg(target_os = "macos")]
fn cached_package_matches(dest: &Path, expected_sha256: &str) -> Result<bool> {
    use std::io::Seek as _;
    use std::os::unix::fs::OpenOptionsExt as _;

    let mut file = std::fs::OpenOptions::new().read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(dest)?;
    if !file.metadata()?.is_file() { return Ok(false); }
    verify_zip_header(&mut file)?;
    file.rewind()?;
    Ok(reader_sha256(&mut file)? == expected_sha256)
}

#[cfg(target_os = "macos")]
async fn download_macos_package(manifest: &Manifest, mut on_progress: impl FnMut(u64, Option<u64>)) -> Result<PathBuf> {
    use std::io::Seek as _;
    let arch = mac_arch(std::env::consts::ARCH)?;
    if manifest.target_arch.as_deref() != Some(arch) {
        bail!("expected a verified macOS package for {arch}");
    }
    let _lock = acquire_update_lock(&crate::service::data_dir())?;
    let name = format!("remote-control-macos-{arch}-v{}.zip", manifest.version);
    let (dest, mut part) = package_destination(&name)?;
    if cached_package_matches(&dest, &manifest.sha256).unwrap_or(false) {
        return Ok(dest);
    }

    let deadline = Instant::now() + TOTAL_DOWNLOAD_BUDGET;
    let mut errors = Vec::new();
    for url in manifest.urls.iter().filter(|u| u.starts_with("https://")) {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining < Duration::from_secs(5) { errors.push("download time budget exceeded".into()); break; }
        part.file.set_len(0)?;
        part.file.rewind()?;
        let direct_only = is_direct_mirror(url);
        let client = http_client(remaining, direct_only)?;
        let attempt: Result<()> = async {
            let resp = client.get(url).send().await?.error_for_status()?;
            write_download(resp, &mut part.file, &manifest.sha256, &mut on_progress).await?;
            part.file.rewind()?;
            verify_zip_header(&mut part.file)?;
            Ok(())
        }.await;
        let attempt = match attempt {
            Ok(()) => Ok(()),
            Err(e) if !direct_only => {
                let retry_remaining = deadline.saturating_duration_since(Instant::now());
                if retry_remaining >= Duration::from_secs(5) {
                    part.file.set_len(0)?;
                    part.file.rewind()?;
                    let direct_client = http_client(retry_remaining, true)?;
                    async {
                        let resp = direct_client.get(url).send().await?.error_for_status()?;
                        write_download(resp, &mut part.file, &manifest.sha256, &mut on_progress).await?;
                        part.file.rewind()?;
                        verify_zip_header(&mut part.file)?;
                        Ok(())
                    }.await
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        };
        match attempt {
            Ok(()) => {
                std::fs::rename(&part.path, &dest).with_context(|| format!("finalize {}", dest.display()))?;
                return Ok(dest);
            }
            Err(e) => errors.push(format!("{url}: {e:#}")),
        }
    }
    bail!("download failed from all sources: {}", errors.join("; "))
}

pub fn service_uses_current_exe() -> bool {
    let Some(svc_exe) = crate::install::service_exe() else { return false };
    let Ok(me) = crate::install::live_exe() else { return false };
    crate::install::same_file(&me, &svc_exe)
}

/// Spawns the ALREADY-INSTALLED `target` (never the downloaded staged file) to
/// perform the swap after the caller exits.
pub fn spawn_apply_for_attempt(
    staged: &Path,
    service: bool,
    open_lobby: bool,
    expected_version: Option<&str>,
    expected_sha256: Option<&str>,
    state_dir: Option<&Path>,
    attempt_id: Option<&str>,
) -> Result<()> {
    let target = if service {
        crate::install::service_exe().context("read configured service executable")?
    } else {
        crate::install::live_exe()?
    };
    let mut cmd = Command::new(&target);
    cmd.arg("apply-update")
        .arg("--target")
        .arg(&target)
        .arg("--staged")
        .arg(staged)
        .arg("--pid")
        .arg(std::process::id().to_string());
    if service {
        cmd.arg("--service");
    }
    if open_lobby {
        cmd.arg("--open-lobby");
    }
    if let Some(ver) = expected_version.map(|v| v.trim().trim_start_matches('v')).filter(|v| !v.is_empty()) {
        cmd.arg("--expected-version").arg(ver);
    }
    if let Some(sha) = expected_sha256.map(str::trim).filter(|s| !s.is_empty()) {
        cmd.arg("--expected-sha256").arg(sha);
    }
    let dir = canonical_state_dir(state_dir, &target, service);
    cmd.arg("--state-dir").arg(&dir);
    if let Some(id) = attempt_id {
        cmd.arg("--attempt-id").arg(id);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::process::CommandExt as _;
        use std::process::Stdio;
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    cmd.spawn().with_context(|| format!("launch {}", target.display()))?;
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

#[cfg(any(test, target_os = "macos"))]
fn mac_app_bundle(exe: &Path) -> Option<PathBuf> {
    exe.file_name()?;
    let macos_dir = exe.parent()?;
    if macos_dir.file_name().and_then(|n| n.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|n| n.to_str()) != Some("Contents") {
        return None;
    }
    let app_bundle = contents_dir.parent()?;
    let has_app_ext = app_bundle.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("app"));
    let has_stem = app_bundle.file_stem().is_some_and(|s| !s.is_empty());
    (has_app_ext && has_stem).then(|| app_bundle.to_path_buf())
}

#[cfg(any(test, target_os = "macos"))]
fn is_translocated(path: &Path) -> bool {
    path.components().any(|c| matches!(c, std::path::Component::Normal(s) if s == "AppTranslocation"))
}

#[cfg(target_os = "macos")]
fn probe_writable_dir(dir: &Path) -> io::Result<()> {
    let probe = dir.join(format!(".remote-control-probe.{}", std::process::id()));
    let f = std::fs::File::create(&probe)?;
    drop(f);
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

#[cfg(target_os = "macos")]
fn mac_in_place_target(exe: &Path) -> Result<PathBuf> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt as _;

    let bundle = mac_app_bundle(exe).with_context(|| {
        crate::i18n::tr(
            "当前程序未在 .app 应用包中运行，不支持原地更新",
            "Not running from a .app bundle; in-place update is unavailable",
        )
    })?;
    if is_translocated(exe) {
        bail!(
            "{}",
            crate::i18n::tr(
                "应用正处于 macOS App Translocation 只读隔离路径，请先移入「应用程序」再更新",
                "App is running under macOS App Translocation; move it to Applications before updating",
            )
        );
    }
    let parent = bundle.parent().filter(|p| !p.as_os_str().is_empty()).context("resolve .app parent directory")?;
    probe_writable_dir(parent).with_context(|| {
        format!(
            "{} ({})",
            crate::i18n::tr("无权写入应用所在目录，请手动替换或调整权限", "No write permission to application directory"),
            parent.display()
        )
    })?;
    let c_bundle = CString::new(bundle.as_os_str().as_bytes())
        .context("application bundle path contains interior NUL byte")?;
    if unsafe { libc::access(c_bundle.as_ptr(), libc::W_OK) } != 0 {
        let err = io::Error::last_os_error();
        return Err(err).with_context(|| {
            format!(
                "{} ({})",
                crate::i18n::tr("无权修改当前应用包，请手动替换或调整权限", "No write permission to current app bundle"),
                bundle.display()
            )
        });
    }
    Ok(bundle)
}

pub fn can_apply_in_place() -> bool {
    #[cfg(target_os = "macos")]
    {
        crate::install::live_exe().ok().and_then(|e| mac_in_place_target(&e).ok()).is_some()
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

pub fn can_apply_in_place_cached() -> bool {
    #[cfg(target_os = "macos")]
    {
        static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *CACHED.get_or_init(can_apply_in_place)
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

#[cfg(not(target_os = "macos"))]
fn probe_writable(exe: &Path) -> io::Result<()> {
    let probe = with_suffix(exe, &format!(".probe.{}", std::process::id()));
    let f = std::fs::File::create(&probe)?;
    drop(f);
    let _ = std::fs::remove_file(&probe);
    Ok(())
}

pub fn can_apply_unattended(service_mode: bool) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = service_mode;
        let exe = crate::install::live_exe().context("locate current executable")?;
        mac_in_place_target(&exe)?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let exe = if service_mode {
            crate::install::service_exe()
                .or_else(|| crate::install::live_exe().ok())
                .context("locate service executable")?
        } else {
            crate::install::live_exe().context("locate current executable")?
        };
        match probe_writable(&exe) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => bail!(
                "{}",
                crate::i18n::tr(
                    "当前安装目录需要管理员权限（会弹出 UAC），远控中无法无人值守更新，请在本机手动更新",
                    "Current install directory requires administrator permission (UAC); unattended remote update is unavailable",
                )
            ),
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
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Single canonical state directory shared across SYSTEM, Admin CLI, and Lobby.
fn canonical_state_dir(explicit: Option<&Path>, target: &Path, service: bool) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        let _ = (target, service);
        explicit.map(Path::to_path_buf).unwrap_or_else(crate::service::data_dir)
    }
    #[cfg(not(target_os = "macos"))]
    {
        if service {
            if let Some(dir) = crate::install::service_data_dir() {
                return dir;
            }
        }
        if let Some(dir) = explicit {
            return dir.to_path_buf();
        }
        target.parent().map(Path::to_path_buf).unwrap_or_else(crate::service::data_dir)
    }
}

pub fn read_update_result(dir: &Path) -> Option<UpdateResult> {
    let text = std::fs::read_to_string(dir.join("update-result.json")).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let tmp = with_suffix(path, ".tmp");
    let mut f = std::fs::File::create(&tmp).with_context(|| format!("create {}", tmp.display()))?;
    serde_json::to_writer(&mut f, value)?;
    f.sync_all()?;
    drop(f);
    move_file_replace(&tmp, path).with_context(|| format!("commit {}", path.display()))?;
    Ok(())
}

fn write_update_result(
    dir: &Path,
    target_version: &str,
    attempt_id: Option<&str>,
    status: &str,
    error: &str,
) -> Result<()> {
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
    reader_sha256(&mut std::fs::File::open(path)?)
}

fn reader_sha256(f: &mut impl io::Read) -> io::Result<String> {
    let mut sum = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
    }
    Ok(encode_hex(&sum.finalize()))
}

#[cfg(windows)]
fn move_file_replace(from: &Path, to: &Path) -> io::Result<()> {
    use windows::{
        Win32::Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MoveFileExW},
        core::HSTRING,
    };
    unsafe {
        MoveFileExW(&HSTRING::from(from.as_os_str()), &HSTRING::from(to.as_os_str()), MOVEFILE_REPLACE_EXISTING)
            .map_err(|e| io::Error::from_raw_os_error(e.code().0 & 0xffff))
    }
}

#[cfg(not(windows))]
fn move_file_replace(from: &Path, to: &Path) -> io::Result<()> {
    std::fs::rename(from, to)
}

/// Remove a completed or stale backup, or rename it to `.old*` if a running
/// process (such as this process or an open lobby) still maps the image.
fn retire_completed_backup(target: &Path, backup: &Path) -> Result<()> {
    match std::fs::remove_file(backup) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(first_err) => {
            for suffix in [".old", ".old.1", ".old.2", ".old.3", ".old.4"] {
                let slot = with_suffix(target, suffix);
                let _ = std::fs::remove_file(&slot);
                if move_file_replace(backup, &slot).is_ok() {
                    crate::log!(
                        "update backup is still mapped; retired to {} for deferred cleanup",
                        slot.display()
                    );
                    return Ok(());
                }
            }
            Err(first_err).with_context(|| format!("retire backup {}", backup.display()))
        }
    }
}

/// Two-step same-volume MoveFileExW swap. Works even while `target` is mapped
/// by the calling process or an open lobby window.
#[cfg(any(test, not(target_os = "macos")))]
pub(crate) fn replace_installed(target: &Path, staged: &Path, backup: &Path) -> Result<()> {
    retire_completed_backup(target, backup)?;
    move_file_replace(target, backup).context("move current executable to backup")?;
    if let Err(e) = move_file_replace(staged, target) {
        let _ = move_file_replace(backup, target);
        return Err(e).context("move new executable into place");
    }
    Ok(())
}

#[cfg(any(test, not(target_os = "macos")))]
fn restore_original(target: &Path, backup: &Path, old_sha: &str) -> Result<()> {
    if file_sha256(target).is_ok_and(|s| s == old_sha) {
        return Ok(());
    }
    if file_sha256(backup)? != old_sha {
        bail!("backup is not the original executable; left it intact");
    }
    if target.try_exists()? {
        let failed = with_suffix(target, ".failed");
        let _ = std::fs::remove_file(&failed);
        let _ = move_file_replace(target, &failed);
    }
    move_file_replace(backup, target).context("restore backup executable")?;
    if file_sha256(target)? != old_sha {
        bail!("restored executable does not match original backup");
    }
    Ok(())
}

#[cfg(windows)]
fn is_interactive_console() -> bool {
    use std::io::IsTerminal as _;
    use windows::Win32::System::{
        RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId},
    };
    if !io::stdin().is_terminal() {
        return false;
    }
    let mut session = 0u32;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut session) }.is_err() {
        return false;
    }
    session != 0 && session == unsafe { WTSGetActiveConsoleSessionId() }
}

#[cfg(windows)]
fn run_elevated_update(target: &Path) -> Result<()> {
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject},
            UI::{
                Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_NORMAL,
            },
        },
        core::{HSTRING, w},
    };
    let file = HSTRING::from(target.as_os_str());
    let params = HSTRING::from("update --yes");
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: windows::core::PCWSTR(file.as_ptr()),
        lpParameters: windows::core::PCWSTR(params.as_ptr()),
        nShow: SW_NORMAL.0,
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

/// Post-swap smoke check on the canonical installed `target` (never called on a staged file).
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
    let mut child = cmd.spawn().with_context(|| format!("launch {} --version", exe.display()))?;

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
            Err(e) => last_err = format!("{e:#}"),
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
    if crate::install::current_process_is_system() || is_user_admin() {
        bail!("cannot verify running service image for PID {pid}");
    }
    let cfg = crate::install::service_exe().context("read configured service executable")?;
    if !crate::install::same_file(&cfg, target) {
        bail!("service is configured for {}, expected {}", cfg.display(), target.display());
    }
    Ok(())
}

fn verify_service_healthy(target: &Path, pid: u32, expected_version: Option<&str>) -> Result<()> {
    verify_service_image(pid, target)?;
    wait_helper_ready(expected_version, HELPER_READY_TIMEOUT)?;
    let stable_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < stable_deadline {
        std::thread::sleep(Duration::from_millis(250));
        if crate::install::service_running() != Some(true) || crate::install::service_pid() != Some(pid) {
            bail!("service exited unexpectedly during post-update health check");
        }
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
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

#[cfg(not(target_os = "macos"))]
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

fn journal_path(state_dir: &Path) -> PathBuf {
    state_dir.join("update-state.json")
}

fn finish_attempt(target: &Path, state_dir: &Path, state: &UpdateState, status: &str, error: &str) -> Result<()> {
    write_update_result(state_dir, &state.expected_version, state.attempt_id.as_deref(), status, error)?;
    let backup = with_suffix(target, ".update-backup");
    retire_completed_backup(target, &backup)?;
    let _ = std::fs::remove_file(journal_path(state_dir));
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn restore_attempt(target: &Path, state: &UpdateState, open_lobby: bool) -> Result<()> {
    if state.service {
        crate::install::stop_service_and_wait_exit()?;
    }
    restore_original(target, &with_suffix(target, ".update-backup"), &state.old_sha256)?;
    if state.service {
        let pid = crate::install::start_service_fresh()?;
        verify_service_healthy(target, pid, Some(&state.old_version))?;
    } else if open_lobby {
        spawn_lobby_checked(target)?;
    }
    Ok(())
}

fn load_pending(state_dir: &Path) -> Result<Option<UpdateState>> {
    match std::fs::read(journal_path(state_dir)) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes).context("invalid update journal; backup preserved")?)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn confirm_interrupted_start(target: &Path, state: &UpdateState, state_dir: &Path) -> Result<bool> {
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
    if state.attempt_id.is_some()
        && let Some(receipt) = read_update_result(state_dir)
        && receipt.attempt_id == state.attempt_id
        && receipt.target_version == state.expected_version
        && (receipt.status == status || (status == "ok" && receipt.status == "lobby_pending"))
    {
        finish_attempt(target, state_dir, state, &receipt.status, &receipt.error)?;
        return Ok(true);
    }
    let want_ver = if status == "ok" { &state.expected_version } else { &state.old_version };
    if state.service {
        let Some(pid) = crate::install::service_pid() else { return Ok(false) };
        if !crate::install::service_exe().is_some_and(|p| crate::install::same_file(&p, target)) {
            return Ok(false);
        }
        if let Err(e) = verify_service_healthy(target, pid, Some(want_ver)) {
            crate::log!("interrupted update: service not ready: {e:#}");
            return Ok(false);
        }
    } else if verify_binary_runnable(target, Some(want_ver)).is_err() {
        return Ok(false);
    }
    if cfg!(windows) && state.service && state.attempt_id.is_some() && status == "ok" {
        finish_attempt(target, state_dir, state, "lobby_pending", "service recovered; lobby handoff unconfirmed")?;
    } else {
        finish_attempt(
            target,
            state_dir,
            state,
            status,
            if status == "rolled_back" { "original version recovered" } else { "" },
        )?;
    }
    Ok(true)
}

#[cfg(target_os = "macos")]
struct TempDirGuard(PathBuf);

#[cfg(target_os = "macos")]
impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(target_os = "macos")]
fn atomic_swap_paths(a: &Path, b: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt as _;
    let ca = CString::new(a.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains interior NUL byte"))?;
    let cb = CString::new(b.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains interior NUL byte"))?;
    if unsafe { libc::renamex_np(ca.as_ptr(), cb.as_ptr(), libc::RENAME_SWAP) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn find_extracted_app(staging_dir: &Path) -> Result<PathBuf> {
    let preferred = staging_dir.join("Remote Control.app");
    if preferred.is_dir() {
        return Ok(preferred);
    }
    let mut apps = Vec::new();
    for entry in std::fs::read_dir(staging_dir).with_context(|| format!("read {}", staging_dir.display()))? {
        let path = entry?.path();
        if path.is_dir() && path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("app")) {
            apps.push(path);
        }
    }
    if apps.len() == 1 {
        Ok(apps.remove(0))
    } else {
        bail!("expected one .app bundle in update archive, found {}", apps.len())
    }
}

#[cfg(any(target_os = "macos", test))]
#[derive(Debug, PartialEq, Eq)]
enum MacSigningIdentity {
    AdHoc,
    Team(String),
}

#[cfg(any(target_os = "macos", test))]
fn parse_codesign_identity(stderr: &str) -> Option<MacSigningIdentity> {
    let mut adhoc = false;
    for line in stderr.lines().map(str::trim) {
        if let Some(team) = line.strip_prefix("TeamIdentifier=") {
            let team = team.trim();
            if !team.is_empty() && team != "not set" {
                return Some(MacSigningIdentity::Team(team.to_string()));
            }
        } else if line == "Signature=adhoc" {
            adhoc = true;
        }
    }
    adhoc.then_some(MacSigningIdentity::AdHoc)
}

#[cfg(any(target_os = "macos", test))]
fn verify_signing_continuity(current: Option<&MacSigningIdentity>, candidate: Option<&MacSigningIdentity>) -> Result<()> {
    if let Some(MacSigningIdentity::Team(cur_team)) = current {
        match candidate {
            Some(MacSigningIdentity::Team(new_team)) if new_team == cur_team => {}
            Some(MacSigningIdentity::Team(new_team)) => {
                bail!("update bundle TeamIdentifier mismatch: current {cur_team}, candidate {new_team}");
            }
            _ => {
                bail!("refusing to replace signed bundle (TeamIdentifier={cur_team}) with ad-hoc/unsigned update");
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn read_bundle_signing_identity(app_bundle: &Path) -> Option<MacSigningIdentity> {
    let out = Command::new("/usr/bin/codesign").args(["-dv"]).arg(app_bundle).output().ok()?;
    if !out.status.success() {
        return None;
    }
    parse_codesign_identity(&String::from_utf8_lossy(&out.stderr))
}

#[cfg(target_os = "macos")]
fn verify_macos_bundle_signature(current_app: &Path, new_app: &Path) -> Result<()> {
    let out = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(new_app)
        .output()
        .context("run /usr/bin/codesign --verify")?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        bail!("staged app failed codesign verification ({}): {}", out.status, stderr.trim());
    }
    let current_id = read_bundle_signing_identity(current_app);
    let candidate_id = read_bundle_signing_identity(new_app);
    verify_signing_continuity(current_id.as_ref(), candidate_id.as_ref())
}

#[cfg(target_os = "macos")]
fn wait_for_macos_lobby_lock(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if crate::lobby::is_running_instance_locked() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    crate::lobby::is_running_instance_locked()
}

#[cfg(target_os = "macos")]
fn launch_macos_app(app_bundle: &Path, open_lobby: bool) -> Result<()> {
    let exe = app_bundle.join("Contents/MacOS/remote-control");
    let kickstarted = match crate::install::kickstart_if_managed(&exe) {
        Ok(v) => v,
        Err(e) => {
            crate::log!("update: launchctl kickstart failed, falling back to open: {e:#}");
            false
        }
    };
    if !kickstarted {
        let mut cmd = Command::new("/usr/bin/open");
        cmd.arg("-n").arg(app_bundle);
        if !open_lobby {
            cmd.args(["--args", "lobby", "--hidden"]);
        }
        let status = cmd.status().with_context(|| format!("launch {}", app_bundle.display()))?;
        if !status.success() {
            bail!("/usr/bin/open exited with {status}");
        }
    }
    if !wait_for_macos_lobby_lock(Duration::from_secs(8)) {
        bail!("updated app did not acquire lobby.lock within 8s");
    }
    if kickstarted && open_lobby {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !crate::lobby::open_running_window() {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn is_disposable_staged_package(staged: &Path) -> bool {
    let in_cache = std::env::var_os("HOME")
        .map(PathBuf::from)
        .is_some_and(|h| staged.starts_with(h.join("Library/Caches/Remote Control/Updates")));
    let in_tmp = staged.starts_with(std::env::temp_dir()) || staged.starts_with("/tmp");
    in_cache || in_tmp
}

#[cfg(target_os = "macos")]
fn apply_macos_update(args: ApplyUpdateArgs, state_dir: PathBuf, launch_after: bool) -> Result<()> {
    use std::io::Seek as _;
    use std::os::unix::fs::DirBuilderExt as _;

    let expected_ver = args.expected_version.as_deref().unwrap_or("");
    let record_fail = |e: &anyhow::Error| {
        let _ = write_update_result(&state_dir, expected_ver, args.attempt_id.as_deref(), "failed", &format!("{e:#}"));
    };

    let _lock = match acquire_update_lock_with_retry(&state_dir, Duration::from_secs(3)) {
        Ok(lock) => lock,
        Err(e) => {
            record_fail(&e);
            return Err(e);
        }
    };

    if let Err(e) = wait_pid_exit(args.pid, 15_000) {
        record_fail(&e);
        return Err(e);
    }

    let app_bundle = match mac_in_place_target(&args.target) {
        Ok(b) => b,
        Err(e) => {
            record_fail(&e);
            if launch_after && let Some(bundle) = mac_app_bundle(&args.target) {
                let _ = launch_macos_app(&bundle, args.open_lobby);
            }
            return Err(e);
        }
    };

    let prepared = (|| -> Result<(TempDirGuard, PathBuf, PathBuf)> {
        let staged = args.staged.as_deref().context("staged update package path missing")?;
        {
            let mut f = std::fs::File::open(staged).with_context(|| format!("open staged {}", staged.display()))?;
            verify_zip_header(&mut f)?;
            f.rewind()?;
            let actual = reader_sha256(&mut f)?;
            if let Some(exp) = args.expected_sha256.as_deref().map(str::trim).filter(|s| !s.is_empty())
                && !actual.eq_ignore_ascii_case(exp)
            {
                bail!("staged package sha256 mismatch: expected {exp}, got {actual}");
            }
        }
        let parent = app_bundle.parent().context("resolve .app parent directory")?;
        let staging_dir = parent.join(format!(".remote-control-update-{}", package_nonce()?));
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(&staging_dir)
            .with_context(|| format!("create staging dir {}", staging_dir.display()))?;
        let staging_guard = TempDirGuard(staging_dir.clone());

        let ditto = Command::new("/usr/bin/ditto")
            .args(["-x", "-k"])
            .arg(staged)
            .arg(&staging_dir)
            .status()
            .context("run /usr/bin/ditto")?;
        if !ditto.success() {
            bail!("/usr/bin/ditto exited with {ditto}");
        }
        let new_app = find_extracted_app(&staging_dir)?;
        let new_exe = new_app.join("Contents/MacOS/remote-control");
        if !new_exe.is_file() {
            bail!("extracted app missing {}", new_exe.display());
        }
        verify_macos_bundle_signature(&app_bundle, &new_app)?;
        verify_binary_runnable(&new_exe, args.expected_version.as_deref())?;
        atomic_swap_paths(&new_app, &app_bundle)
            .with_context(|| format!("atomic swap {} <-> {}", new_app.display(), app_bundle.display()))?;
        Ok((staging_guard, new_app, staged.to_path_buf()))
    })();

    let (staging_guard, swapped_old_app, staged) = match prepared {
        Ok(v) => v,
        Err(e) => {
            record_fail(&e);
            if launch_after {
                let _ = launch_macos_app(&app_bundle, args.open_lobby);
            }
            return Err(e);
        }
    };

    if launch_after
        && let Err(e) = launch_macos_app(&app_bundle, args.open_lobby)
    {
        if let Err(rb) = atomic_swap_paths(&swapped_old_app, &app_bundle) {
            std::mem::forget(staging_guard);
            let msg = format!("{e:#}; rollback swap failed: {rb:#}");
            let _ = write_update_result(&state_dir, expected_ver, args.attempt_id.as_deref(), "failed", &msg);
            bail!("{msg}");
        }
        let _ = write_update_result(&state_dir, expected_ver, args.attempt_id.as_deref(), "rolled_back", &format!("{e:#}"));
        let _ = launch_macos_app(&app_bundle, args.open_lobby);
        return Err(e);
    }

    write_update_result(&state_dir, expected_ver, args.attempt_id.as_deref(), "ok", "")?;
    drop(staging_guard);
    if is_disposable_staged_package(&staged) {
        let _ = std::fs::remove_file(&staged);
        if let Some(parent) = staged.parent()
            && parent.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("remote-control-update-"))
        {
            let _ = std::fs::remove_dir(parent);
        }
    }
    Ok(())
}

pub fn apply_update(args: ApplyUpdateArgs) -> Result<()> {
    #[cfg(not(target_os = "macos"))]
    let target = resolve_apply_target(&args)?;
    #[cfg(not(target_os = "macos"))]
    let state_dir = canonical_state_dir(args.state_dir.as_deref(), &target, args.service);
    #[cfg(target_os = "macos")]
    let state_dir = canonical_state_dir(args.state_dir.as_deref(), &args.target, args.service);

    let _ = std::fs::create_dir_all(&state_dir);
    let _ = crate::service::redirect_to(&state_dir.join("update.log"));

    #[cfg(target_os = "macos")]
    let r = apply_macos_update(args, state_dir, true);
    #[cfg(not(target_os = "macos"))]
    let r = apply_update_inner(args, target, state_dir, false);

    if let Err(e) = &r {
        crate::log!("apply-update failed: {e:#}");
    }
    r
}

#[cfg(not(target_os = "macos"))]
fn resolve_apply_target(args: &ApplyUpdateArgs) -> Result<PathBuf> {
    if args.service {
        let target = crate::install::service_exe().context("read configured service executable")?;
        if cfg!(windows) && (!target.is_absolute() || !target.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"))) {
            bail!("invalid configured service executable: {}", target.display());
        }
        Ok(target)
    } else {
        Ok(args.target.clone())
    }
}

fn acquire_update_lock_with_retry(state_dir: &Path, timeout: Duration) -> Result<UpdateLock> {
    let deadline = Instant::now() + timeout;
    loop {
        match acquire_update_lock(state_dir) {
            Ok(lock) => return Ok(lock),
            Err(e) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(150));
                let _ = e;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Resolve the staged binary path. When invoked by <= v1.3.3 without `--staged`,
/// the old updater executes the downloaded `*.new.exe` directly; bridge it onto
/// `<target>.new` on the target volume so the same two-step swap path applies.
#[cfg(any(test, not(target_os = "macos")))]
fn resolve_staged_path(explicit: Option<&Path>, target: &Path, current_exe: Option<&Path>) -> Result<PathBuf> {
    if let Some(p) = explicit {
        return Ok(p.to_path_buf());
    }
    let default_staged = with_suffix(target, ".new");
    if default_staged.is_file() {
        return Ok(default_staged);
    }
    if let Some(me) = current_exe
        && me.is_file()
        && !crate::install::same_file(me, target)
        && me.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
            let lower = n.to_ascii_lowercase();
            lower.ends_with(".new.exe") || lower.ends_with(".new")
        })
    {
        let part = with_suffix(target, ".new.part");
        std::fs::copy(me, &part)
            .with_context(|| format!("copy legacy staged {} to {}", me.display(), part.display()))?;
        move_file_replace(&part, &default_staged)
            .with_context(|| format!("stage legacy update to {}", default_staged.display()))?;
    }
    Ok(default_staged)
}

#[cfg(not(target_os = "macos"))]
fn apply_update_inner(
    args: ApplyUpdateArgs,
    target: PathBuf,
    state_dir: PathBuf,
    interactive_cli: bool,
) -> Result<()> {
    let system = crate::install::current_process_is_system();
    let _lock = match acquire_update_lock_with_retry(&state_dir, Duration::from_secs(3)) {
        Ok(lock) => lock,
        Err(e) => {
            let _ = write_update_result(
                &state_dir,
                args.expected_version.as_deref().unwrap_or(""),
                args.attempt_id.as_deref(),
                "failed",
                &format!("{e:#}"),
            );
            return Err(e);
        }
    };
    if let Err(e) = wait_pid_exit(args.pid, 15_000) {
        let _ = write_update_result(
            &state_dir,
            args.expected_version.as_deref().unwrap_or(""),
            args.attempt_id.as_deref(),
            "failed",
            &format!("{e:#}"),
        );
        return Err(e);
    }

    let current_exe = std::env::current_exe().ok();
    let staged = match resolve_staged_path(args.staged.as_deref(), &target, current_exe.as_deref()) {
        Ok(p) => p,
        Err(e) => {
            let _ = write_update_result(
                &state_dir,
                args.expected_version.as_deref().unwrap_or(""),
                args.attempt_id.as_deref(),
                "failed",
                &format!("{e:#}"),
            );
            return Err(e);
        }
    };
    let backup = with_suffix(&target, ".update-backup");

    if let Some(state) = load_pending(&state_dir)? {
        if state.service != args.service {
            bail!("unfinished update belongs to a different mode");
        }
        if !confirm_interrupted_start(&target, &state, &state_dir)? {
            restore_attempt(&target, &state, false).context("recover interrupted update; backup preserved")?;
            finish_attempt(&target, &state_dir, &state, "rolled_back", "recovered interrupted update")?;
        }
    }

    // Self-heal orphan `.update-backup` left behind by older versions once current target is verified healthy.
    if backup.try_exists()? {
        if args.service {
            if let Some(pid) = crate::install::service_pid() {
                verify_service_image(pid, &target)?;
            }
        }
        retire_completed_backup(&target, &backup)?;
    }

    let prepared = (|| -> Result<UpdateState> {
        verify_pe_header(&staged)?;
        let new_sha256 = file_sha256(&staged).with_context(|| format!("read staged {}", staged.display()))?;
        if let Some(exp) = args.expected_sha256.as_deref().map(str::trim).filter(|s| !s.is_empty())
            && !new_sha256.eq_ignore_ascii_case(exp)
        {
            bail!("staged file sha256 mismatch: expected {exp}, got {new_sha256}");
        }
        let expected_version = args
            .expected_version
            .as_deref()
            .map(|v| v.trim().trim_start_matches('v'))
            .filter(|v| !v.is_empty())
            .context("expected version missing")?
            .to_string();
        let state = UpdateState {
            old_sha256: file_sha256(&target).with_context(|| format!("hash {}", target.display()))?,
            new_sha256,
            old_version: APP_VERSION.to_string(),
            expected_version,
            attempt_id: args.attempt_id.clone(),
            service: args.service,
        };
        write_json_atomic(&journal_path(&state_dir), &state).context("persist update journal")?;
        Ok(state)
    })();

    let state = match prepared {
        Ok(state) => state,
        Err(e) => {
            let _ = write_update_result(
                &state_dir,
                args.expected_version.as_deref().unwrap_or(""),
                args.attempt_id.as_deref(),
                "failed",
                &format!("{e:#}"),
            );
            return Err(e);
        }
    };

    #[cfg(windows)]
    let old_lobby = (args.service && system).then(|| crate::lobby::handoff::capture(&target));

    let install = (|| -> Result<()> {
        let old_pid = if args.service {
            crate::install::stop_service_and_wait_exit()?
        } else {
            None
        };
        replace_installed(&target, &staged, &backup)?;
        if file_sha256(&target)? != state.new_sha256 {
            bail!("installed executable differs from staged update");
        }
        if args.service {
            let pid = crate::install::start_service_fresh()?;
            if Some(pid) == old_pid {
                bail!("service PID did not change after restart (still {pid})");
            }
            verify_service_healthy(&target, pid, Some(&state.expected_version))?;
        } else if args.open_lobby {
            spawn_lobby_checked(&target)?;
        } else if interactive_cli {
            verify_binary_runnable(&target, Some(&state.expected_version))?;
        }
        Ok(())
    })();

    if let Err(e) = install {
        if let Err(restore) = restore_attempt(&target, &state, args.open_lobby && !system) {
            let msg = format!("{e:#}; rollback failed: {restore:#}");
            let _ = write_update_result(&state_dir, &state.expected_version, state.attempt_id.as_deref(), "failed", &msg);
            bail!("{msg}; backup and journal retained");
        }
        finish_attempt(&target, &state_dir, &state, "rolled_back", &format!("{e:#}"))?;
        return Err(e);
    }

    #[cfg(windows)]
    if let Some(previous) = old_lobby {
        let result = previous.and_then(|old| {
            crate::lobby::handoff::handoff(old, args.open_lobby, &target, &backup, |hidden| {
                crate::install::spawn_in_active_console_user(&target, hidden)
            })
        });
        return match result {
            Ok(()) => finish_attempt(&target, &state_dir, &state, "ok", ""),
            Err(e) => {
                crate::log!("service updated; lobby handoff pending: {e:#}");
                finish_attempt(&target, &state_dir, &state, "lobby_pending", &format!("{e:#}"))
            }
        };
    }

    finish_attempt(&target, &state_dir, &state, "ok", "")?;
    if args.service && args.open_lobby {
        if let Err(e) = spawn_lobby_for_current_context(&target) {
            crate::log!("update succeeded; lobby not reopened: {e:#}");
        }
    }
    Ok(())
}

pub fn schedule_stale_cleanup() {
    if cfg!(target_os = "macos") {
        return;
    }
    let _ = std::thread::Builder::new().name("rc-update-cleanup".into()).spawn(|| {
        std::thread::sleep(Duration::from_secs(10));
        cleanup_stale_files();
    });
}

fn is_retired_exe_path(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    [".update-backup", ".old", ".old.1", ".old.2", ".old.3", ".old.4", ".failed", ".new", ".new.part"]
        .iter()
        .any(|s| lower.ends_with(s))
}

pub fn cleanup_stale_files() {
    if cfg!(target_os = "macos") {
        return;
    }
    let Ok(exe) = crate::install::live_exe() else { return };
    if is_retired_exe_path(&exe) {
        return;
    }
    let service = service_uses_current_exe();
    let state_dir = canonical_state_dir(None, &exe, service);
    let Ok(_lock) = acquire_update_lock(&state_dir) else { return };
    if let Ok(Some(pending)) = load_pending(&state_dir) {
        if let Err(e) = confirm_interrupted_start(&exe, &pending, &state_dir) {
            crate::log!("interrupted update not confirmed, retained backup: {e:#}");
        }
    }
    let now = std::time::SystemTime::now();
    for suffix in [".new.part", ".failed", ".tmp"] {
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
    for suffix in [".old", ".old.1", ".old.2", ".old.3", ".old.4", ".update.lock", ".update-backup.update.lock"] {
        let candidate = with_suffix(&exe, suffix);
        if candidate.exists() {
            let _ = std::fs::remove_file(candidate);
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
        CheckResult::ManualUpdate { version, notes, release_url } => {
            println!("v{version}: {} {release_url}", crate::i18n::tr(
                "暂无 macOS 更新清单，请前往发布页手动下载。", "No macOS update manifest yet. Download manually from Releases."));
            if !notes.trim().is_empty() { println!("{}", notes.trim()); }
            Ok(())
        }
        CheckResult::Available(manifest) => {
            let next = manifest.version.trim().trim_start_matches('v').to_string();
            println!("New version available: v{next}");
            if !manifest.notes.trim().is_empty() {
                println!("{}", manifest.notes.trim());
            }
            if args.check {
                return Ok(());
            }
            #[cfg(target_os = "macos")]
            let in_place = can_apply_in_place();
            #[cfg(target_os = "macos")]
            if in_place && crate::lobby::is_running_instance_locked() {
                bail!(
                    "{}",
                    crate::i18n::tr(
                        "大厅正在运行，请先退出运行中的大厅，或直接在大厅设置页中更新",
                        "Lobby is currently running; quit it first or update from the Lobby UI",
                    )
                );
            }
            if !args.yes {
                #[cfg(target_os = "macos")]
                if !in_place {
                    print!("{} v{next}? [y/N]: ", crate::i18n::tr("下载并校验安装包", "Download and verify package"));
                } else {
                    print!("Download and install v{next}? [y/N]: ");
                }
                #[cfg(not(target_os = "macos"))]
                print!("Download and install v{next}? [y/N]: ");
                io::stdout().flush()?;
                let mut line = String::new();
                io::stdin().read_line(&mut line)?;
                if !matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
                    println!("Cancelled.");
                    return Ok(());
                }
            }

            let mut last_pct: Option<u64> = None;
            let on_progress = |done: u64, total: Option<u64>| {
                if let Some(t) = total.filter(|&v| v > 0) {
                    let pct = done.saturating_mul(100) / t;
                    if last_pct.is_none_or(|prev| pct >= prev.saturating_add(10) || (done == t && prev != pct)) {
                        last_pct = Some(pct);
                        println!("Downloading... {pct}% ({:.1} / {:.1} MB)", done as f64 / 1e6, t as f64 / 1e6);
                    }
                }
            };
            #[cfg(target_os = "macos")]
            {
                if !in_place {
                    let path = rt.block_on(download_and_stage(&manifest, on_progress))?;
                    println!("{}: {}", crate::i18n::tr("安装包已下载并校验", "Downloaded and verified"), path.display());
                    println!("{}", crate::i18n::tr("请解压 .zip，将 Remote Control.app 拖入「应用程序」替换旧版。", "Unzip the package and drag Remote Control.app into Applications to replace the old version."));
                    return Ok(());
                }
                let target = crate::install::live_exe()?;
                let staged = rt.block_on(download_and_stage(&manifest, on_progress))?;
                println!("Applying update...");
                let state_dir = canonical_state_dir(None, &target, false);
                apply_macos_update(
                    ApplyUpdateArgs {
                        target,
                        staged: Some(staged),
                        expected_sha256: Some(manifest.sha256.clone()),
                        pid: 0,
                        service: false,
                        open_lobby: false,
                        expected_version: Some(next.clone()),
                        state_dir: Some(state_dir.clone()),
                        attempt_id: None,
                    },
                    state_dir,
                    false,
                )?;
                println!("Updated to v{next}.");
                return Ok(());
            }
            #[cfg(not(target_os = "macos"))]
            {
                let service = service_uses_current_exe();
                let target = if service {
                    crate::install::service_exe().context("read configured service executable")?
                } else {
                    crate::install::live_exe()?
                };

                if let Err(e) = probe_writable(&target) {
                    if e.kind() == io::ErrorKind::PermissionDenied && !is_user_admin() {
                        #[cfg(windows)]
                        if is_interactive_console() {
                            run_elevated_update(&target)?;
                            println!("Updated to v{next}.");
                            return Ok(());
                        }
                        bail!(
                            "Permission denied writing to {}. Re-run in an administrator terminal.",
                            target.display()
                        );
                    }
                    return Err(e).with_context(|| format!("check write access to {}", target.display()));
                }

                let staged = rt.block_on(download_and_stage(&manifest, on_progress))?;

                println!("Applying update...");
                let state_dir = canonical_state_dir(None, &target, service);
                apply_update_inner(
                    ApplyUpdateArgs {
                        target: target.clone(),
                        staged: Some(staged),
                        expected_sha256: Some(manifest.sha256.clone()),
                        pid: 0,
                        service,
                        open_lobby: false,
                        expected_version: Some(next.clone()),
                        state_dir: Some(state_dir.clone()),
                        attempt_id: None,
                    },
                    target,
                    state_dir,
                    true,
                )?;
                println!("Updated to v{next}.");
                Ok(())
            }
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
        assert!(is_newer("1.3.7-rc.1", "1.3.6"));
        assert!(is_newer("1.3.7-rc.2", "1.3.7-rc.1"));
        assert!(is_newer("1.3.7-rc.10", "1.3.7-rc.2"));
        assert!(is_newer("1.3.7", "1.3.7-rc.10"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.2.9", "0.3.0"));
        assert!(!is_newer("0.3.1-rc1", "0.3.1"));
        assert!(!is_newer("1.3.7-rc.1", "1.3.7-rc.2"));
        assert!(check_controller_version("1.3.7-rc.1", "1.3.7-rc.2").is_err());
        assert!(check_controller_version("1.3.7-rc.2", "1.3.7-rc.1").is_ok());
    }

    #[test]
    fn verifies_node_ed25519_signature() {
        let m = Manifest {
            target_arch: None,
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

    fn mac_fixture() -> Vec<u8> {
        let asset = |h: &str| serde_json::json!({
            "sha256": h.repeat(64), "size": 12, "urls": ["https://example.invalid/package.zip"], "sig": "00".repeat(64)
        });
        serde_json::to_vec(&serde_json::json!({
            "version": "1.3.7", "notes": "release notes",
            "platforms": {"arm64": asset("1"), "x86_64": asset("2")}
        })).unwrap()
    }

    #[test]
    fn mac_manifest_selects_only_requested_architecture() {
        let bytes = mac_fixture();
        for (cpu, arch, h) in [("aarch64", "arm64", "1"), ("x86_64", "x86_64", "2")] {
            let selected = ManifestKind::Macos(mac_arch(cpu).unwrap()).parse(&bytes).unwrap();
            assert_eq!(selected.target_arch.as_deref(), Some(arch));
            assert_eq!(selected.sha256, h.repeat(64));
            assert_eq!(selected.version, "1.3.7");
            assert_eq!(selected.notes, "release notes");
            assert!(ManifestKind::Legacy.parse(&serde_json::to_vec(&selected).unwrap()).is_err());
        }
        let mut one: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        one["platforms"].as_object_mut().unwrap().remove("arm64");
        assert!(ManifestKind::Macos("arm64").parse(&serde_json::to_vec(&one).unwrap()).is_err());
        assert!(ManifestKind::Legacy.parse(&bytes).is_err());
        assert!(mac_arch("powerpc").is_err());
    }

    #[test]
    fn mac_signature_binds_domain_arch_version_and_sha() {
        let key = rc_ident::SecretKey::from_bytes(&[42; 32]); // synthetic fixture, never a release key
        let pk = encode_hex(key.public().as_bytes());
        let mut m = ManifestKind::Macos("arm64").parse(&mac_fixture()).unwrap();
        let msg = format!("remote-control-update-macos-v1\narm64\n1.3.7\n{}\n", m.sha256);
        m.sig = encode_hex(&key.sign(msg.as_bytes()).to_bytes());
        verify_manifest_with_key(&m, &pk).unwrap();
        let mut changed = m.clone();
        changed.version = "1.3.8".into();
        assert!(verify_manifest_with_key(&changed, &pk).is_err());
        let mut changed = m.clone();
        changed.sha256 = "2".repeat(64);
        assert!(verify_manifest_with_key(&changed, &pk).is_err());
        let mut changed = m.clone();
        changed.target_arch = Some("x86_64".into());
        assert!(verify_manifest_with_key(&changed, &pk).is_err());
        m.sig = encode_hex(&key.sign(&canonical_payload(&m.version, &m.sha256)).to_bytes());
        assert!(verify_manifest_with_key(&m, &pk).is_err());
        m.target_arch = None;
        verify_manifest_with_key(&m, &pk).unwrap();
        let legacy = serde_json::to_value(&m).unwrap();
        assert!(legacy.get("target_arch").is_none());
    }

    #[test]
    fn mac_manifest_rejects_noncanonical_fields() {
        let base = ManifestKind::Macos("arm64").parse(&mac_fixture()).unwrap();
        let canonical_hash = "ab".repeat(32);
        let uppercase_hash = canonical_hash.to_ascii_uppercase();
        for (version, hash, expected) in [
            ("v1.3.7", canonical_hash.as_str(), "invalid canonical macOS version or sha256"),
            ("1.3.7", uppercase_hash.as_str(), "invalid canonical macOS version or sha256"),
            ("1.3.7-dev/test", canonical_hash.as_str(), "invalid canonical macOS version or sha256"),
            ("1.3.7-dev..test", canonical_hash.as_str(), "invalid version in manifest: 1.3.7-dev..test"),
        ] {
            let m = Manifest { version: version.into(), sha256: hash.into(), ..base.clone() };
            let err = verify_manifest_with_key(&m, UPDATE_PUBLIC_KEY_HEX).unwrap_err();
            // Assert the format/semver check itself failed, not merely the fixture's dummy signature.
            assert_eq!(err.to_string(), expected, "{version}: {hash}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_cache_hashes_whole_zip_and_discards_failed_private_part() {
        let dir = std::env::temp_dir().join(format!("rc-cache-test-{}", package_nonce().unwrap()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("fixture.part");
        let mut part = PackagePart {
            file: std::fs::File::create_new(&path).unwrap(),
            path: path.clone(), private_temp_dir: Some(dir.clone()),
        };
        let bytes = b"PK\x03\x04offline fixture";
        part.file.write_all(bytes).unwrap();
        let expected = encode_hex(&Sha256::digest(bytes));
        assert!(cached_package_matches(&path, &expected).unwrap());
        assert!(!cached_package_matches(&path, &"0".repeat(64)).unwrap());
        drop(part);
        assert!(!dir.exists());
    }

    #[test]
    fn mac_app_bundle_and_translocation_helpers() {
        assert_eq!(
            mac_app_bundle(Path::new("/Applications/Remote Control.app/Contents/MacOS/remote-control")),
            Some(PathBuf::from("/Applications/Remote Control.app"))
        );
        assert_eq!(
            mac_app_bundle(Path::new("/Users/me/Applications/Custom.app/Contents/MacOS/remote-control")),
            Some(PathBuf::from("/Users/me/Applications/Custom.app"))
        );
        assert_eq!(mac_app_bundle(Path::new("/usr/local/bin/remote-control")), None);
        assert_eq!(mac_app_bundle(Path::new("/Applications/Remote Control.app/Contents/Resources/remote-control")), None);
        assert_eq!(mac_app_bundle(Path::new("/Applications/NotABundle/Contents/MacOS/remote-control")), None);
        assert_eq!(mac_app_bundle(Path::new("/Applications/.app/Contents/MacOS/remote-control")), None);

        assert!(is_translocated(Path::new(
            "/private/var/folders/xx/yy/T/AppTranslocation/ABCD/d/Remote Control.app/Contents/MacOS/remote-control"
        )));
        assert!(!is_translocated(Path::new("/Applications/Remote Control.app/Contents/MacOS/remote-control")));
    }

    #[test]
    fn mac_codesign_identity_and_continuity() {
        let dev_id = "Executable=/Applications/Remote Control.app/Contents/MacOS/remote-control\n\
                      Identifier=com.remote-control\n\
                      TeamIdentifier=ABC1234567\n";
        let other_id = "TeamIdentifier=XYZ9876543\n";
        let adhoc = "Signature=adhoc\nTeamIdentifier=not set\n";

        assert_eq!(parse_codesign_identity(dev_id), Some(MacSigningIdentity::Team("ABC1234567".into())));
        assert_eq!(parse_codesign_identity(adhoc), Some(MacSigningIdentity::AdHoc));
        assert_eq!(parse_codesign_identity("TeamIdentifier=not set\n"), None);

        let cur = parse_codesign_identity(dev_id);
        let same = parse_codesign_identity(dev_id);
        let other = parse_codesign_identity(other_id);
        let ah = parse_codesign_identity(adhoc);
        assert!(verify_signing_continuity(cur.as_ref(), same.as_ref()).is_ok());
        assert!(verify_signing_continuity(cur.as_ref(), other.as_ref()).is_err());
        assert!(verify_signing_continuity(cur.as_ref(), ah.as_ref()).is_err());
        assert!(verify_signing_continuity(cur.as_ref(), None).is_err());
        assert!(verify_signing_continuity(ah.as_ref(), ah.as_ref()).is_ok());
        assert!(verify_signing_continuity(ah.as_ref(), same.as_ref()).is_ok());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_apply_update_rejects_non_app_target() {
        let dir = std::env::temp_dir().join(format!("rc-apply-nonapp-{}", package_nonce().unwrap()));
        assert!(mac_in_place_target(&dir.join("remote-control")).is_err());
        assert!(mac_in_place_target(Path::new(
            "/private/var/folders/xx/yy/T/AppTranslocation/ABCD/d/Remote Control.app/Contents/MacOS/remote-control"
        )).is_err());
        let args = ApplyUpdateArgs {
            target: dir.join("remote-control"), staged: Some(dir.join("staged.zip")), expected_sha256: None,
            pid: 0, service: false, open_lobby: false, expected_version: Some("1.4.0".into()),
            state_dir: Some(dir.clone()), attempt_id: Some("t1".into()),
        };
        let err = apply_macos_update(args, dir.clone(), false).unwrap_err().to_string();
        assert!(err.contains(".app"), "{err}");
        let res = read_update_result(&dir).expect("failed update-result.json recorded");
        assert_eq!(res.status, "failed");
        assert_eq!(res.attempt_id.as_deref(), Some("t1"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_stale_cleanup_does_not_write_update_lock() {
        let exe = crate::install::live_exe().unwrap();
        let lock_path = exe.parent().unwrap().join("update.lock");
        let _ = std::fs::remove_file(&lock_path);
        schedule_stale_cleanup();
        cleanup_stale_files();
        assert!(!lock_path.exists(), "macOS must not write update.lock next to executable");
    }

    #[tokio::test]
    async fn mac_fallback_only_after_all_not_found() {
        let mut m = ManifestKind::Macos("arm64").parse(&mac_fixture()).unwrap();
        let mut legacy = m.clone();
        legacy.target_arch = None;
        let fallback = || async { Ok(legacy.clone()) };
        let same = mac_check(Err(AllNotFound.into()), fallback(), "1.3.7").await.unwrap();
        assert!(matches!(same, CheckResult::UpToDate { current } if current == "1.3.7"));
        let newer = mac_check(Err(AllNotFound.into()), fallback(), "1.3.6").await.unwrap();
        assert!(matches!(newer, CheckResult::ManualUpdate { version, notes, release_url }
            if version == "1.3.7" && notes == "release notes" && release_url == mac_release_url()));
        let missed = mac_check(Err(AllNotFound.into()), async { Err(anyhow!("raw URLs")) }, "1.3.6").await.unwrap_err();
        assert!(missed.to_string().contains(&mac_release_url()));
        assert!(!missed.to_string().contains("raw URLs"));
        let never = || async { panic!("fallback must not be polled") };
        let invalid = mac_check(Err(anyhow!("invalid signature")), never(), "1.3.6").await.unwrap_err();
        assert_eq!(invalid.to_string(), "invalid signature");
        assert!(matches!(mac_check(Ok(m.clone()), never(), "1.3.6").await.unwrap(), CheckResult::Available(_)));
        m.version = "1.3.5".into();
        assert!(matches!(mac_check(Ok(m), never(), "1.3.6").await.unwrap(), CheckResult::UpToDate { .. }));
    }

    #[test]
    fn mac_zip_magic_rejects_invalid_or_empty_header() {
        assert!(verify_zip_header(&mut &b"PK\x03\x04payload"[..]).is_ok());
        for bad in [&b""[..], &b"PK\x03"[..], &b"MZfile"[..], &b"PK\x05\x06"[..]] {
            assert!(verify_zip_header(&mut &*bad).is_err());
        }
    }

    #[test]
    fn select_newest_manifest_prefers_higher_semver() {
        let mk = |v: &str| Manifest {
            target_arch: None,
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
    fn two_step_swap_and_rollback_restores_original_binary() {
        let dir = std::env::temp_dir().join(format!("rc-update-rollback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("remote-control.exe");
        let staged = with_suffix(&target, ".new");
        let backup = with_suffix(&target, ".update-backup");
        std::fs::write(&target, b"old-binary-v133").unwrap();
        std::fs::write(&staged, b"broken-new").unwrap();
        // Pre-existing stale backup must be retired before swap.
        std::fs::write(&backup, b"stale-backup").unwrap();

        replace_installed(&target, &staged, &backup).expect("two-step swap");
        assert!(!staged.exists());
        assert_eq!(std::fs::read(&target).unwrap(), b"broken-new");
        assert_eq!(std::fs::read(&backup).unwrap(), b"old-binary-v133");

        let old_hash = file_sha256(&backup).unwrap();
        restore_original(&target, &backup, &old_hash).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"old-binary-v133");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pe_header_validation_rejects_corrupt_file() {
        let dir = std::env::temp_dir().join(format!("rc-update-pe-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("broken.new");
        std::fs::write(&bad, b"not-a-valid-pe-binary").unwrap();
        #[cfg(windows)]
        assert!(verify_pe_header(&bad).is_err());

        let mut pe = vec![0u8; 256];
        pe[0] = b'M';
        pe[1] = b'Z';
        pe[60..64].copy_from_slice(&128u32.to_le_bytes());
        pe[128..132].copy_from_slice(b"PE\0\0");
        pe[132..134].copy_from_slice(&0x8664u16.to_le_bytes());
        std::fs::write(&bad, &pe).unwrap();
        assert!(verify_pe_header(&bad).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exclusive_lock_file_blocks_second_holder_until_drop() {
        let dir = std::env::temp_dir().join(format!("rc-update-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let lock1 = acquire_update_lock(&dir).expect("first lock");
        assert!(acquire_update_lock(&dir).is_err());
        assert!(dir.join("update.lock").is_file());
        drop(lock1);
        let _lock2 = acquire_update_lock(&dir).expect("lock after release");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retired_exe_path_detection() {
        assert!(!is_retired_exe_path(Path::new(r"D:\Desktop\remote-control.exe")));
        assert!(is_retired_exe_path(Path::new(r"D:\Desktop\remote-control.exe.update-backup")));
        assert!(is_retired_exe_path(Path::new(r"D:\Desktop\remote-control.exe.old")));
        assert!(is_retired_exe_path(Path::new(r"D:\Desktop\remote-control.exe.old.2")));
        assert!(is_retired_exe_path(Path::new(r"D:\Desktop\remote-control.exe.failed")));
    }

    #[test]
    fn resolve_staged_path_bridges_legacy_v133_new_exe() {
        let dir = std::env::temp_dir().join(format!("rc-update-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("remote-control.exe");
        let legacy_me = dir.join("remote-control.abcd1234.new.exe");
        std::fs::write(&target, b"old-bin").unwrap();
        std::fs::write(&legacy_me, b"new-bin-from-v133").unwrap();

        let staged = resolve_staged_path(None, &target, Some(&legacy_me)).expect("bridge legacy staged");
        assert_eq!(staged, with_suffix(&target, ".new"));
        assert_eq!(std::fs::read(&staged).unwrap(), b"new-bin-from-v133");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_version_and_pipe_replies() {
        assert_eq!(parse_version_output("remote-control 1.2.12\n"), Some("1.2.12".into()));
        assert_eq!(parse_version_output("v1.2.13"), Some("1.2.13".into()));
        assert_eq!(parse_pipe_version("ok\n1.2.12\n"), Some("1.2.12".into()));
        assert_eq!(parse_pipe_version("err\tboom\n"), None);
    }

    #[test]
    fn update_result_round_trip_creates_missing_dir() {
        let dir = std::env::temp_dir().join(format!("rc-update-res-{}", std::process::id())).join("nested");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        write_update_result(&dir, "v1.2.13", Some("retry-2"), "rolled_back", "service failed\nline2").unwrap();
        let got = read_update_result(&dir).expect("read result");
        assert_eq!(got.target_version, "1.2.13");
        assert_eq!(got.status, "rolled_back");
        assert_eq!(got.attempt_id.as_deref(), Some("retry-2"));
        assert_eq!(got.error, "service failed line2");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }
}
