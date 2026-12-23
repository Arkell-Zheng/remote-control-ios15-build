//! Optional EasyTier mesh transport (per-user in normal mode, ACL-hardened ProgramData in Windows service/elevated mode, mode-0700 user data dir on Linux).
//! No secrets, executable paths or download URLs in node IPC status.
use anyhow::{Context, Result, anyhow, bail, ensure};
use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};
#[cfg(windows)]
use std::os::windows::{
    fs::{MetadataExt, OpenOptionsExt},
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, Command},
    sync::{mpsc, watch},
    time::timeout,
};
#[cfg(windows)]
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, HANDLE, HLOCAL, LocalFree},
        Security::{
            ACL,
            Authorization::{
                ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW,
                SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
            },
            DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
            IsWellKnownSid, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
            PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_QUERY,
            TOKEN_USER, TokenElevation, TokenUser, WinBuiltinAdministratorsSid, WinLocalSystemSid,
        },
        Storage::FileSystem::{CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT},
        System::{
            JobObjects::*,
            Threading::{GetCurrentProcess, OpenProcessToken},
        },
    },
    core::{BOOL, HSTRING},
};

const MANIFESTS: &[&str] = &[
    "https://cnb.cool/peteroooooooo/rc-easytier-plugin/-/releases/download/latest/manifest.json",
    "https://github.com/Peteroooooooo/rc-easytier-plugin/releases/latest/download/manifest.json",
];
#[cfg(windows)]
const EXE: &str = "rc-easytier.exe";
#[cfg(unix)]
const EXE: &str = "rc-easytier";
const PIN: &str = "verified.json";
// Protected DACL: SYSTEM and Administrators full control, Built-in Users read-only.
#[cfg(windows)]
const PRIVILEGED_DIR_SDDL: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FRFX;;;BU)";
// Protected DACL for the leaf secrets directory: SYSTEM and Administrators only.
#[cfg(windows)]
const SECRET_DIR_SDDL: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";
#[cfg(windows)]
const DPAPI_ENTROPY: &[u8] = b"remote-control:easytier-room:v1";
#[cfg(target_os = "macos")]
const KEYCHAIN_SERVICE: &str = "com.remote-control.easytier";

fn wipe_bytes(buf: &mut Vec<u8>) {
    for b in buf.iter_mut() {
        unsafe { std::ptr::write_volatile(b, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    buf.clear();
}

pub(crate) fn wipe_string(s: &mut String) {
    unsafe {
        for b in s.as_bytes_mut().iter_mut() {
            std::ptr::write_volatile(b, 0);
        }
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    s.clear();
}

#[cfg(windows)]
struct LocalSd(PSECURITY_DESCRIPTOR);
#[cfg(windows)]
impl Drop for LocalSd {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(self.0.0)));
            }
        }
    }
}

#[cfg(windows)]
fn is_privileged() -> Result<bool> {
    // A failed token query is not evidence that we aren't SYSTEM or elevated.
    unsafe {
        let mut tok = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok)?;
        let _token = OwnedHandle::from_raw_handle(tok.0);
        let mut user = [0usize; 64]; // pointer-aligned TOKEN_USER plus SID
        let mut len = 0;
        GetTokenInformation(
            tok,
            TokenUser,
            Some(user.as_mut_ptr().cast()),
            size_of_val(&user) as u32,
            &mut len,
        )?;
        if IsWellKnownSid(
            (*(user.as_ptr().cast::<TOKEN_USER>())).User.Sid,
            WinLocalSystemSid,
        )
        .as_bool()
        {
            return Ok(true);
        }
        let mut e = TOKEN_ELEVATION::default();
        GetTokenInformation(
            tok,
            TokenElevation,
            Some((&mut e as *mut TOKEN_ELEVATION).cast()),
            size_of_val(&e) as u32,
            &mut len,
        )?;
        Ok(e.TokenIsElevated != 0)
    }
}

#[cfg(target_os = "linux")]
fn is_privileged() -> Result<bool> {
    Ok(unsafe { libc::geteuid() == 0 })
}

#[cfg(windows)]
fn user_local_dir() -> Result<PathBuf> {
    let dir = PathBuf::from(std::env::var_os("LOCALAPPDATA").context("缺少 LOCALAPPDATA")?);
    ensure!(dir.is_absolute(), "无效的用户目录");
    Ok(dir.join("RemoteControl").join("plugins").join("easytier"))
}

#[cfg(unix)]
fn user_local_dir() -> Result<PathBuf> {
    let dir = crate::service::user_data_dir();
    ensure!(dir.is_absolute(), "无效的用户目录");
    Ok(dir.join("plugins").join("easytier"))
}
#[cfg(windows)]
fn program_data_base() -> Result<PathBuf> {
    let base = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    ensure!(base.is_absolute(), "无效的系统数据目录");
    Ok(base)
}

#[cfg(windows)]
fn program_data_dir() -> Result<PathBuf> {
    Ok(program_data_base()?
        .join("RemoteControl")
        .join("plugins")
        .join("easytier"))
}

#[cfg(windows)]
fn plugin_dir() -> Result<(PathBuf, bool)> {
    if is_privileged()? {
        Ok((program_data_dir()?, true))
    } else {
        Ok((user_local_dir()?, false))
    }
}

#[cfg(target_os = "macos")]
fn plugin_dir() -> Result<(PathBuf, bool)> {
    Ok((user_local_dir()?, false))
}

#[cfg(target_os = "linux")]
fn plugin_dir() -> Result<(PathBuf, bool)> {
    Ok((user_local_dir()?, is_privileged()?))
}

#[cfg(windows)]
fn check_not_reparse(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
        "插件路径不能是符号链接或挂载点"
    );
    Ok(())
}

#[cfg(unix)]
fn check_not_reparse(path: &Path) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(!meta.file_type().is_symlink(), "插件路径不能是符号链接");
    Ok(())
}
#[cfg(windows)]
fn check_privileged_owner(path: &Path) -> Result<()> {
    let wpath = HSTRING::from(path.as_os_str());
    let mut owner = PSID::default();
    let mut raw_sd = PSECURITY_DESCRIPTOR::default();
    unsafe {
        let err = GetNamedSecurityInfoW(
            &wpath,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            Some(&mut owner),
            None,
            None,
            None,
            &mut raw_sd,
        );
        let _guard = LocalSd(raw_sd);
        ensure!(err.is_ok(), "读取插件路径所有者失败");
        let trusted = !owner.is_invalid()
            && (IsWellKnownSid(owner, WinLocalSystemSid).as_bool()
                || IsWellKnownSid(owner, WinBuiltinAdministratorsSid).as_bool());
        ensure!(trusted, "插件目录所有者不是 SYSTEM 或管理员");
    }
    Ok(())
}

#[cfg(windows)]
fn ensure_acl_dirs(mut cur: PathBuf, parts: &[&str], sddl: &str, create: bool) -> Result<PathBuf> {
    let mut raw_sd = PSECURITY_DESCRIPTOR::default();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let _sd_guard = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            &HSTRING::from(sddl),
            SDDL_REVISION_1,
            &mut raw_sd,
            None,
        )
        .context("构造目录安全描述符失败")?;
        let guard = LocalSd(raw_sd);
        let (mut present, mut defaulted) = (BOOL(0), BOOL(0));
        GetSecurityDescriptorDacl(raw_sd, &mut present, &mut dacl, &mut defaulted)
            .context("读取目录 DACL 失败")?;
        ensure!(present.as_bool() && !dacl.is_null(), "目录 DACL 无效");
        guard
    };
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: raw_sd.0,
        bInheritHandle: false.into(),
    };
    for part in parts {
        cur.push(part);
        let wcur = HSTRING::from(cur.as_os_str());
        if cur.symlink_metadata().is_ok() {
            check_not_reparse(&cur)?;
            ensure!(fs::symlink_metadata(&cur)?.is_dir(), "插件目录路径不是文件夹");
            check_privileged_owner(&cur)?;
            if create {
                let err = unsafe {
                    SetNamedSecurityInfoW(
                        &wcur,
                        SE_FILE_OBJECT,
                        DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                        None,
                        None,
                        Some(dacl),
                        None,
                    )
                };
                ensure!(err.is_ok(), "锁定目录权限失败");
            }
        } else if create {
            if let Err(e) = unsafe { CreateDirectoryW(&wcur, Some(&sa)) } {
                if e.code() == ERROR_ALREADY_EXISTS.to_hresult() {
                    check_not_reparse(&cur)?;
                    ensure!(fs::symlink_metadata(&cur)?.is_dir(), "插件目录路径不是文件夹");
                    check_privileged_owner(&cur)?;
                } else {
                    return Err(e).context("创建受保护目录失败");
                }
            }
        }
    }
    Ok(cur)
}

#[cfg(windows)]
fn ensure_privileged_dir(create: bool) -> Result<PathBuf> {
    ensure_acl_dirs(
        program_data_base()?,
        &["RemoteControl", "plugins", "easytier"],
        PRIVILEGED_DIR_SDDL,
        create,
    )
}

#[cfg(windows)]
fn ensure_dir(dir: &Path, privileged: bool) -> Result<()> {
    if privileged {
        let hardened = ensure_privileged_dir(true)?;
        ensure!(hardened == dir, "插件目录不匹配");
    } else {
        fs::create_dir_all(dir)?;
    }
    Ok(())
}

#[cfg(windows)]
fn ensure_secret_dir(dir: &Path, privileged: bool) -> Result<PathBuf> {
    if privileged {
        ensure_acl_dirs(dir.to_path_buf(), &["secrets"], SECRET_DIR_SDDL, true)
    } else {
        let sdir = dir.join("secrets");
        fs::create_dir_all(&sdir)?;
        Ok(sdir)
    }
}

#[cfg(windows)]
fn secret_path(dir: &Path, me: EndpointId) -> PathBuf {
    dir.join("secrets").join(format!("room-{me}.bin"))
}

#[cfg(unix)]
fn check_owner_and_mode(path: &Path, require_dir: bool) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(!meta.file_type().is_symlink(), "插件路径不能是符号链接");
    if require_dir {
        ensure!(meta.is_dir(), "插件目录路径不是文件夹");
    }
    let euid = unsafe { libc::geteuid() };
    ensure!(meta.uid() == euid, "插件路径所有者与当前用户不匹配");
    ensure!(meta.mode() & 0o077 == 0, "插件路径权限过于宽松");
    Ok(())
}

#[cfg(unix)]
fn ensure_dir(dir: &Path, _privileged: bool) -> Result<()> {
    if fs::symlink_metadata(dir).is_err() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true).mode(0o700);
        builder.create(dir)?;
    }
    check_not_reparse(dir)?;
    ensure!(fs::symlink_metadata(dir)?.is_dir(), "插件目录路径不是文件夹");
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    check_owner_and_mode(dir, true)?;
    Ok(())
}

fn write_private_atomic(path: &Path, content: &[u8]) -> Result<()> {
    #[cfg(unix)]
    {
        let mut opts = fs::OpenOptions::new();
        opts.write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW);
        crate::store::write_atomic_with(path, content, &opts)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        crate::store::write_atomic(path, content)
    }
}

pub(crate) fn is_valid_peer_url(peer: &str) -> bool {
    if peer.chars().any(char::is_whitespace) {
        return false;
    }
    let Some((scheme, rest)) = peer.split_once("://") else {
        return false;
    };
    let allow_path = match scheme {
        "tcp" | "udp" | "wg" | "quic" => false,
        "ws" | "wss" => true,
        _ => return false,
    };
    if rest.contains(['?', '#', '@']) {
        return false;
    }
    let authority = if allow_path {
        rest.split_once('/').map_or(rest, |(auth, _)| auth)
    } else {
        if rest.contains('/') {
            return false;
        }
        rest
    };
    let Some((host, port)) = authority.rsplit_once(':') else {
        return false;
    };
    if host.is_empty()
        || !port.bytes().all(|b| b.is_ascii_digit())
        || !port.parse::<u16>().is_ok_and(|p| p != 0)
    {
        return false;
    }
    if host.starts_with('[') {
        let Some(inner) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
            return false;
        };
        inner.parse::<std::net::Ipv6Addr>().is_ok()
    } else {
        !host.contains([':', '[', ']'])
    }
}

pub(crate) fn parse_custom_peers(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for tok in raw.split(|c: char| c.is_whitespace() || matches!(c, ',' | '，' | ';' | '；')) {
        let tok = tok.trim();
        if tok.is_empty() {
            continue;
        }
        let normalized = match tok.split_once("://") {
            Some((scheme, rest)) => format!("{}://{rest}", scheme.to_ascii_lowercase()),
            None => tok.to_owned(),
        };
        if !out.iter().any(|existing| existing == &normalized) {
            out.push(normalized);
        }
    }
    out
}

pub(crate) fn first_invalid_peer<'a>(peers: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    peers.into_iter().find(|p| !is_valid_peer_url(p))
}
pub(crate) const PUBLIC_PEERS: &[(&str, &str, &str)] = &[
    ("浙江电信", "ZJ Telecom", "tcp://ros.scpsl.com.cn:11010"),
    ("张家口", "Zhangjiakou", "tcp://boi.de5.net:11010"),
    ("厦门唯爱", "Xiamen", "tcp://easytier.weiai.org.cn:11010"),
    ("海波", "Haibo", "tcp://225284.xyz:11010"),
];

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Room {
    pub enabled: bool,
    pub room_name: String,
    pub room_secret: String,
    pub peers: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RoomSummary {
    pub enabled: bool,
    pub room_name: String,
    pub peers: Vec<String>,
    pub has_secret: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RoomSave {
    pub enabled: bool,
    pub room_name: String,
    pub peers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_secret: Option<String>,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            enabled: false,
            room_name: String::new(),
            room_secret: String::new(),
            peers: PUBLIC_PEERS.iter().map(|(_, _, u)| (*u).into()).collect(),
        }
    }
}

#[cfg(target_os = "linux")]
mod linux_secret_service {
    use super::*;
    use std::collections::HashMap;
    use zbus::wire::{OwnedObjectPath, OwnedVariant, Variant};

    const BUS_NAME: &str = "org.freedesktop.secrets";
    const SERVICE_PATH: &str = "/org/freedesktop/secrets";
    const DEFAULT_COLLECTION: &str = "/org/freedesktop/secrets/aliases/default";

    fn attrs(me: EndpointId) -> HashMap<String, String> {
        HashMap::from([
            ("application".to_string(), "remote-control".to_string()),
            ("kind".to_string(), "easytier-room".to_string()),
            ("device_id".to_string(), me.to_string()),
        ])
    }

    async fn open_session(bus: &zbus::Connection) -> Result<OwnedObjectPath> {
        let svc = zbus::Proxy::new(bus, BUS_NAME, SERVICE_PATH, "org.freedesktop.Secret.Service")
            .await
            .context("系统密钥环服务不可用")?;
        let (_out, session): (OwnedVariant, OwnedObjectPath) = svc
            .call("OpenSession", &("plain", Variant::from("")))
            .await
            .context("无法打开系统密钥环会话")?;
        Ok(session)
    }

    async fn close_session(bus: &zbus::Connection, session: &OwnedObjectPath) {
        if let Ok(p) = zbus::Proxy::new(bus, BUS_NAME, session.as_str(), "org.freedesktop.Secret.Session").await {
            let _: std::result::Result<(), _> = p.call("Close", &()).await;
        }
    }

    pub(super) async fn get(me: EndpointId) -> Result<Option<Vec<u8>>> {
        let bus = zbus::Connection::session().await.context("系统密钥环不可用（无会话总线）")?;
        let svc = zbus::Proxy::new(&bus, BUS_NAME, SERVICE_PATH, "org.freedesktop.Secret.Service")
            .await
            .context("系统密钥环服务不可用")?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = svc
            .call("SearchItems", &(attrs(me),))
            .await
            .context("查询系统密钥环失败")?;
        let Some(item_path) = unlocked.into_iter().next() else {
            ensure!(locked.is_empty(), "系统密钥环已锁定，请解锁后重试");
            return Ok(None);
        };
        let session = open_session(&bus).await?;
        let item = zbus::Proxy::new(&bus, BUS_NAME, item_path.as_str(), "org.freedesktop.Secret.Item").await;
        let res = match item {
            Ok(p) => {
                let secret: std::result::Result<(OwnedObjectPath, Vec<u8>, Vec<u8>, String), _> =
                    p.call("GetSecret", &(&session,)).await;
                secret.map(|(_, _, val, _)| Some(val)).context("读取系统密钥环凭据失败")
            }
            Err(e) => Err(e).context("打开系统密钥环条目失败"),
        };
        close_session(&bus, &session).await;
        res
    }

    pub(super) async fn set(me: EndpointId, plain: &[u8]) -> Result<()> {
        let bus = zbus::Connection::session().await.context("系统密钥环不可用（无会话总线）")?;
        let col = zbus::Proxy::new(&bus, BUS_NAME, DEFAULT_COLLECTION, "org.freedesktop.Secret.Collection")
            .await
            .context("系统密钥环默认集合不可用")?;
        let locked: bool = col.get_property("Locked").await.context("检查系统密钥环锁定状态失败")?;
        ensure!(!locked, "系统密钥环已锁定，请解锁后重试");
        let session = open_session(&bus).await?;
        let mut props: HashMap<&str, Variant<'_>> = HashMap::new();
        props.insert("org.freedesktop.Secret.Item.Label", Variant::from("Remote Control EasyTier Room"));
        props.insert("org.freedesktop.Secret.Item.Attributes", Variant::from(attrs(me)));
        let secret = (&session, Vec::<u8>::new(), plain.to_vec(), "application/json");
        let res: std::result::Result<(OwnedObjectPath, OwnedObjectPath), _> =
            col.call("CreateItem", &(props, secret, true)).await;
        close_session(&bus, &session).await;
        let (item, prompt) = res.context("写入系统密钥环失败")?;
        ensure!(item.as_str() != "/" && prompt.as_str() == "/", "系统密钥环拒绝写入或需要交互解锁");
        Ok(())
    }
}

impl Room {
    fn legacy_path(dir: &Path, me: EndpointId) -> PathBuf {
        dir.join(format!("room-{me}.json"))
    }
    fn parse_plain(mut bytes: Vec<u8>) -> Result<Self> {
        let len_ok = bytes.len() <= 8192;
        let parsed = if len_ok {
            serde_json::from_slice::<Self>(&bytes).map_err(|_| anyhow!("房间设置无效"))
        } else {
            Err(anyhow!("房间设置无效"))
        };
        wipe_bytes(&mut bytes);
        parsed
    }
    fn read_legacy(dir: &Path, me: EndpointId) -> Result<Option<Self>> {
        match fs::File::open(Self::legacy_path(dir, me)) {
            Ok(file) => {
                use std::io::Read;
                let mut bytes = Vec::new();
                file.take(8193).read_to_end(&mut bytes)?;
                Self::parse_plain(bytes).map(Some)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn remove_legacy(dir: &Path, me: EndpointId) {
        let _ = fs::remove_file(Self::legacy_path(dir, me));
    }
    fn read_protected(
        #[allow(unused_variables)] rt: &tokio::runtime::Handle,
        #[allow(unused_variables)] dir: &Path,
        #[allow(unused_variables)] privileged: bool,
        me: EndpointId,
    ) -> Result<Option<Vec<u8>>> {
        #[cfg(windows)]
        {
            let path = secret_path(dir, me);
            let cipher = match fs::read(&path) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e.into()),
            };
            let plain = crate::unlock_vault::dpapi_unprotect_with(&cipher, DPAPI_ENTROPY)
                .context("无法解密 EasyTier 房间配置")?;
            Ok(Some(plain))
        }
        #[cfg(target_os = "macos")]
        {
            crate::unlock_vault::mac_keychain::get_for_service(KEYCHAIN_SERVICE, &me.to_string())
        }
        #[cfg(target_os = "linux")]
        {
            rt.block_on(linux_secret_service::get(me))
        }
    }
    fn write_protected(
        #[allow(unused_variables)] rt: &tokio::runtime::Handle,
        #[allow(unused_variables)] dir: &Path,
        #[allow(unused_variables)] privileged: bool,
        me: EndpointId,
        plain: &[u8],
    ) -> Result<()> {
        #[cfg(windows)]
        {
            ensure_dir(dir, privileged)?;
            let sdir = ensure_secret_dir(dir, privileged)?;
            let cipher = crate::unlock_vault::dpapi_protect_with(plain, DPAPI_ENTROPY)
                .context("无法加密 EasyTier 房间配置")?;
            crate::store::write_atomic(&sdir.join(format!("room-{me}.bin")), &cipher)
        }
        #[cfg(target_os = "macos")]
        {
            crate::unlock_vault::mac_keychain::set_for_service(
                KEYCHAIN_SERVICE,
                &me.to_string(),
                plain,
            )
        }
        #[cfg(target_os = "linux")]
        {
            rt.block_on(linux_secret_service::set(me, plain))
        }
    }
    fn write_secure_no_cleanup(
        &self,
        rt: &tokio::runtime::Handle,
        dir: &Path,
        privileged: bool,
        me: EndpointId,
    ) -> Result<()> {
        let mut data = serde_json::to_vec(self)?;
        let too_large = data.len() > 8192;
        if too_large {
            wipe_bytes(&mut data);
            bail!("房间设置过大");
        }
        let res = Self::write_protected(rt, dir, privileged, me, &data);
        wipe_bytes(&mut data);
        res
    }
    fn write_secure(
        &self,
        rt: &tokio::runtime::Handle,
        dir: &Path,
        privileged: bool,
        me: EndpointId,
    ) -> Result<()> {
        self.write_secure_no_cleanup(rt, dir, privileged, me)?;
        Self::remove_legacy(dir, me);
        Ok(())
    }
    fn read_secure(
        rt: &tokio::runtime::Handle,
        dir: &Path,
        privileged: bool,
        me: EndpointId,
    ) -> Result<Self> {
        if let Some(plain) = Self::read_protected(rt, dir, privileged, me)? {
            let room = Self::parse_plain(plain)?;
            Self::remove_legacy(dir, me);
            return Ok(room);
        }
        let Some(mut legacy) = Self::read_legacy(dir, me)? else {
            return Ok(Self::default());
        };
        let mig_res = (|| -> Result<Self> {
            legacy.write_secure_no_cleanup(rt, dir, privileged, me)?;
            let verify = Self::read_protected(rt, dir, privileged, me)?
                .context("迁移后未能读取已加密的房间配置")?;
            let room = Self::parse_plain(verify)?;
            Self::remove_legacy(dir, me);
            Ok(room)
        })();
        legacy.wipe();
        mig_res
    }
    fn summary(&self) -> RoomSummary {
        RoomSummary {
            enabled: self.enabled,
            room_name: self.room_name.clone(),
            peers: self.peers.clone(),
            has_secret: !self.room_secret.is_empty(),
        }
    }
    fn wipe(&mut self) {
        wipe_string(&mut self.room_secret);
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            !self.room_name.trim().is_empty() && !self.room_secret.is_empty(),
            "请填写房间名和密码"
        );
        ensure!(
            !self.peers.is_empty() && self.peers.iter().all(|p| is_valid_peer_url(p)),
            "节点须为 tcp/udp/ws/wss/wg/quic 地址并带端口"
        );
        Ok(())
    }
    pub fn code(&self) -> Result<String> {
        self.validate()?;
        let bytes = serde_json::to_vec(
            &json!({"n":self.room_name.trim(),"s":self.room_secret,"p":self.peers}),
        )?;
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut s = String::from("rcet1:");
        for c in bytes.chunks(3) {
            let x = u32::from_be_bytes([0, c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)]);
            for i in 0..=c.len() {
                s.push(A[((x >> (18 - i * 6)) & 63) as usize] as char);
            }
        }
        ensure!(s.len() <= 512, "房间码超过 512 字符");
        Ok(s)
    }
}

#[derive(Clone, Deserialize)]
struct Asset {
    #[serde(default)]
    url: String,
    #[serde(default)]
    urls: Vec<String>,
    size: usize,
    sha256: String,
}
impl Asset {
    fn candidate_urls(&self) -> Vec<String> {
        let mut out = Vec::new();
        for u in self.urls.iter().chain(std::iter::once(&self.url)) {
            let trimmed = u.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
                out.push(trimmed.to_string());
            }
        }
        out
    }
}
#[allow(dead_code)]
#[derive(Deserialize)]
struct Manifest {
    #[serde(default)]
    windows_x64: Option<Asset>,
    #[serde(default)]
    macos_arm64: Option<Asset>,
    #[serde(default)]
    macos_x64: Option<Asset>,
    #[serde(default)]
    linux_x64: Option<Asset>,
    #[serde(default)]
    linux_arm64: Option<Asset>,
}

fn select_asset(m: Manifest) -> Result<Asset> {
    use std::env::consts::{ARCH, OS};
    match (OS, ARCH) {
        ("windows", "x86_64") => m.windows_x64,
        ("macos", "aarch64") => m.macos_arm64,
        ("macos", "x86_64") => m.macos_x64,
        ("linux", "x86_64") => m.linux_x64,
        ("linux", "aarch64") => m.linux_arm64,
        _ => bail!("不支持的插件平台：{OS}/{ARCH}"),
    }
    .with_context(|| format!("清单缺少 {OS}/{ARCH} 插件"))
}

async fn fetch(client: &reqwest::Client, url: &str, limit: usize) -> Result<Vec<u8>> {
    let mut r = client.get(url).send().await?.error_for_status()?;
    ensure!(
        r.content_length().is_none_or(|n| n <= limit as u64),
        "下载过大"
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = r.chunk().await? {
        ensure!(chunk.len() <= limit - bytes.len(), "下载过大");
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
fn verify(a: &Asset, mut file: impl std::io::Read) -> Result<()> {
    let mut buf = [0u8; 65536];
    let mut count = 0;
    let mut hash = Sha256::new();
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ensure!(n <= a.size - count, "插件长度不匹配");
        count += n;
        hash.update(&buf[..n]);
    }
    let hex: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    ensure!(
        a.size == count && a.sha256.eq_ignore_ascii_case(&hex),
        "插件长度或 SHA-256 校验失败"
    );
    Ok(())
}
struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn is_direct_mirror(url: &str) -> bool {
    url.starts_with("https://cnb.cool/")
}

fn build_http_client(no_proxy: bool) -> Result<reqwest::Client> {
    let tls = iroh_relay::tls::CaTlsConfig::embedded()
        .client_config(iroh_relay::tls::default_provider())?;
    let mut builder = reqwest::Client::builder()
        .tls_backend_preconfigured(tls)
        .https_only(true)
        .user_agent("Remote-Control-EasyTier")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(120));
    if no_proxy {
        builder = builder.no_proxy();
    }
    Ok(builder.build()?)
}

async fn fetch_manifest(direct: &reqwest::Client, proxied: &reqwest::Client) -> Result<Asset> {
    let mut last_err = None;
    for url in MANIFESTS {
        let parse = |res: Result<Vec<u8>>| {
            res.and_then(|bytes| select_asset(serde_json::from_slice(&bytes)?))
        };
        let res = if is_direct_mirror(url) {
            parse(fetch(direct, url, 32768).await)
        } else {
            match parse(fetch(proxied, url, 32768).await) {
                Ok(asset) => Ok(asset),
                Err(_) => parse(fetch(direct, url, 32768).await),
            }
        };
        match res {
            Ok(asset) => return Ok(asset),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("清单下载失败")))
}
fn open_staging(path: &Path) -> std::io::Result<fs::File> {
    let mut opts = fs::OpenOptions::new();
    #[cfg(windows)]
    opts.share_mode(0);
    #[cfg(target_os = "macos")]
    opts.mode(0o600);
    #[cfg(target_os = "linux")]
    opts.mode(0o700).custom_flags(libc::O_NOFOLLOW);
    opts.create_new(true).read(true).write(true).open(path)
}

async fn download_and_commit(
    client: &reqwest::Client,
    dir: &Path,
    privileged: bool,
    a: &Asset,
    url: &str,
) -> Result<()> {
    use std::io::{Seek, Write};
    let mut response = client.get(url).send().await?.error_for_status()?;
    ensure!(
        response.content_length().is_none_or(|n| n == a.size as u64),
        "插件长度不匹配"
    );
    ensure_dir(dir, privileged)?;
    let nonce = getrandom::u64().map_err(|_| anyhow!("随机数不可用"))?;
    let tmp = dir.join(format!(".download-{nonce:016x}.tmp"));
    let mut file = open_staging(&tmp)?;
    let staging = Staging(tmp);
    let mut size = 0;
    while let Some(chunk) = response.chunk().await? {
        ensure!(chunk.len() <= a.size - size, "插件下载过大");
        size += chunk.len();
        file.write_all(&chunk)?;
    }
    let dest = dir.join(EXE);
    let asset = a.clone();
    tokio::task::spawn_blocking(move || -> Result<()> {
        file.sync_all()?;
        file.rewind()?;
        verify(&asset, &mut file)?;
        #[cfg(unix)]
        file.set_permissions(fs::Permissions::from_mode(0o700))?;
        drop(file);
        fs::rename(&staging.0, &dest)?;
        // A crash before this commit leaves the new binary untrusted.
        let pin = serde_json::to_vec(&json!({"size":asset.size,"sha256":asset.sha256}))?;
        write_private_atomic(&dest.with_file_name(PIN), &pin)
    })
    .await??;
    Ok(())
}
async fn install(dir: &Path, privileged: bool) -> Result<()> {
    #[cfg(windows)]
    ensure!(cfg!(target_arch = "x86_64"), "此插件仅支持 Windows x64");
    #[cfg(target_os = "linux")]
    ensure!(
        cfg!(any(target_arch = "x86_64", target_arch = "aarch64")),
        "此插件仅支持 Linux x64 / ARM64"
    );
    let direct = build_http_client(true)?;
    let proxied = build_http_client(false)?;
    let a = fetch_manifest(&direct, &proxied).await?;
    ensure!(
        (1..=128 * 1024 * 1024).contains(&a.size)
            && a.sha256.len() == 64
            && a.sha256.bytes().all(|c| c.is_ascii_hexdigit()),
        "清单校验失败"
    );
    let urls = a.candidate_urls();
    ensure!(!urls.is_empty(), "清单缺少下载地址");
    let mut last_err = None;
    for url in &urls {
        let res = if is_direct_mirror(url) {
            download_and_commit(&direct, dir, privileged, &a, url).await
        } else {
            match download_and_commit(&proxied, dir, privileged, &a, url).await {
                Ok(()) => Ok(()),
                Err(_) => download_and_commit(&direct, dir, privileged, &a, url).await,
            }
        };
        match res {
            Ok(()) => return Ok(()),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.unwrap_or_else(|| anyhow!("插件下载失败")))
}

// Check the pinned bytes before launch. On Windows the read handle also denies
// writes and deletes through CreateProcess.
#[cfg(any(windows, target_os = "macos"))]
fn verified_image(dir: &Path, _privileged: bool) -> Result<fs::File> {
    use std::io::Read;
    let exe_path = dir.join(EXE);
    let pin_path = dir.join(PIN);
    #[cfg(windows)]
    if _privileged {
        let hardened = ensure_privileged_dir(false)?;
        ensure!(hardened == dir, "插件目录不匹配");
        check_not_reparse(&pin_path)?;
        check_privileged_owner(&pin_path)?;
        check_not_reparse(&exe_path)?;
        check_privileged_owner(&exe_path)?;
    }
    let record = fs::File::open(&pin_path).context("缺少校验记录，请重新下载插件")?;
    ensure!(record.metadata()?.len() <= 4096, "校验记录过大，请重新下载插件");
    let pin: Asset = serde_json::from_reader(record.take(4096))
        .map_err(|_| anyhow!("校验记录无效，请重新下载插件"))?;
    ensure!((1..=128 * 1024 * 1024).contains(&pin.size), "校验记录无效");
    let mut opts = fs::OpenOptions::new();
    #[cfg(windows)]
    opts.share_mode(1);
    #[cfg(target_os = "macos")]
    opts.custom_flags(libc::O_NOFOLLOW);
    let mut file = opts.read(true).open(&exe_path)?;
    #[cfg(target_os = "macos")]
    {
        let meta = file.metadata()?;
        ensure!(meta.is_file() && meta.uid() == unsafe { libc::geteuid() } && meta.mode() & 0o022 == 0,
            "插件必须是当前用户拥有且其他用户不可写的普通文件");
    }
    verify(&pin, &mut file)?;
    Ok(file)
}

#[cfg(target_os = "linux")]
fn verified_image(dir: &Path, privileged: bool) -> Result<fs::File> {
    use std::io::Read;
    let exe_path = dir.join(EXE);
    let pin_path = dir.join(PIN);
    check_not_reparse(dir)?;
    if privileged {
        check_owner_and_mode(dir, true)?;
        check_owner_and_mode(&pin_path, false)?;
        check_owner_and_mode(&exe_path, false)?;
    } else {
        check_not_reparse(&pin_path)?;
        check_not_reparse(&exe_path)?;
    }
    let record = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&pin_path)
        .context("缺少校验记录，请重新下载插件")?;
    let pin: Asset = serde_json::from_reader(record.take(4096))
        .map_err(|_| anyhow!("校验记录无效，请重新下载插件"))?;
    ensure!((1..=128 * 1024 * 1024).contains(&pin.size), "校验记录无效");
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&exe_path)?;
    verify(&pin, &mut file)?;
    Ok(file)
}

#[cfg(windows)]
struct ProcessGuard(#[allow(dead_code)] OwnedHandle);

#[cfg(windows)]
fn spawn_guarded(mut cmd: Command) -> Result<(Child, ProcessGuard)> {
    let job = unsafe {
        let handle = CreateJobObjectW(None, None)?;
        let job = OwnedHandle::from_raw_handle(handle.0);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of_val(&info) as u32,
        )?;
        job
    };
    let child = cmd.creation_flags(0x08000000).spawn()?;
    unsafe {
        AssignProcessToJobObject(
            HANDLE(job.as_raw_handle()),
            HANDLE(child.raw_handle().context("missing child handle")?),
        )?;
    }
    Ok((child, ProcessGuard(job)))
}

#[cfg(unix)]
struct ProcessGuard(libc::pid_t);

#[cfg(unix)]
impl Drop for ProcessGuard {
    fn drop(&mut self) {
        if self.0 > 0 {
            unsafe { libc::kill(-self.0, libc::SIGKILL); }
        }
    }
}

#[cfg(target_os = "macos")]
fn spawn_guarded(mut cmd: Command) -> Result<(Child, ProcessGuard)> {
    cmd.process_group(0);
    let child = cmd.spawn()?;
    let group = ProcessGuard(child.id().context("缺少插件进程 ID")? as libc::pid_t);
    Ok((child, group))
}

#[cfg(target_os = "linux")]
fn spawn_guarded(mut cmd: Command) -> Result<(Child, ProcessGuard)> {
    unsafe {
        cmd.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            if libc::setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = cmd.spawn()?;
    let pgid = child
        .id()
        .and_then(|id| libc::pid_t::try_from(id).ok())
        .context("missing child pid")?;
    Ok((child, ProcessGuard(pgid)))
}

struct Session {
    child: Child,
    input: tokio::process::ChildStdin,
    output: BufReader<tokio::process::ChildStdout>,
    seq: u64,
}
impl Session {
    fn spawn(dir: &Path) -> Result<(Self, ProcessGuard)> {
        let mut cmd = Command::new(dir.join(EXE));
        cmd.arg("--stdio")
            .current_dir(dir)
            .env_remove("HTTP_PROXY")
            .env_remove("HTTPS_PROXY")
            .env_remove("ALL_PROXY")
            .env_remove("http_proxy")
            .env_remove("https_proxy")
            .env_remove("all_proxy")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let (mut child, job) = spawn_guarded(cmd)?;
        Ok((
            Self {
                input: child.stdin.take().unwrap(),
                output: BufReader::new(child.stdout.take().unwrap()),
                child,
                seq: 0,
            },
            job,
        ))
    }
    async fn call(&mut self, mut req: Value) -> Result<Value> {
        self.seq += 1;
        req["id"] = self.seq.into();
        let mut buf = serde_json::to_vec(&req)?;
        buf.push(b'\n');
        let res = timeout(Duration::from_secs(4), async {
            self.input.write_all(&buf).await?;
            self.input.flush().await?;
            let mut line = Vec::new();
            (&mut self.output)
                .take(65537)
                .read_until(b'\n', &mut line)
                .await?;
            ensure!(
                line.len() <= 65536 && line.last() == Some(&b'\n'),
                "插件管道已断开或响应过长"
            );
            let res: Value = serde_json::from_slice(&line).map_err(|_| anyhow!("插件响应无效"))?;
            ensure!(
                res["id"].as_u64() == Some(self.seq) && res["ok"].is_boolean(),
                "插件响应不同步"
            );
            Ok::<_, anyhow::Error>(res)
        })
        .await
        .context("插件响应超时")??;
        Ok(res)
    }
}

type Forward = (EndpointId, Option<std::sync::mpsc::Sender<()>>);
struct State {
    generation: u64,
    port: Option<u16>,
    relay: bool,
    closed: bool,
    busy: bool,
    job: Option<ProcessGuard>,
    done: Option<tokio::sync::oneshot::Receiver<()>>,
    tx: Option<mpsc::Sender<Forward>>,
    ports: HashMap<EndpointId, u16>,
    peers: BTreeSet<EndpointId>,
    status: String,
}
pub(super) struct Plugin {
    dir: Option<PathBuf>,
    privileged: bool,
    me: EndpointId,
    rt: tokio::runtime::Handle,
    state: Arc<Mutex<State>>,
    peers_tx: watch::Sender<Vec<EndpointId>>,
}
impl Plugin {
    pub fn new(me: EndpointId) -> Self {
        let resolved = plugin_dir();
        let status = resolved
            .as_ref()
            .err()
            .map_or_else(|| "已停用".into(), |e| e.to_string());
        let (dir, privileged) = match resolved {
            Ok((d, p)) => (Some(d), p),
            Err(_) => (None, false),
        };
        Self {
            me,
            dir,
            privileged,
            rt: tokio::runtime::Handle::current(),
            state: Arc::new(Mutex::new(State {
                generation: 0,
                port: None,
                relay: false,
                closed: false,
                busy: false,
                job: None,
                done: None,
                tx: None,
                ports: HashMap::new(),
                peers: BTreeSet::new(),
                status,
            })),
            peers_tx: watch::channel(Vec::new()).0,
        }
    }
    pub fn available(&self) -> bool {
        self.dir.is_some()
    }
    pub fn status(&self) -> String {
        self.state.lock().unwrap().status.clone()
    }
    pub fn subscribe_peers(&self) -> watch::Receiver<Vec<EndpointId>> {
        self.peers_tx.subscribe()
    }
    pub fn has_peer(&self, id: EndpointId) -> bool {
        self.state.lock().unwrap().peers.contains(&id)
    }
    fn retire(s: &mut State, peers_tx: &watch::Sender<Vec<EndpointId>>) {
        s.generation += 1;
        s.tx.take();
        s.job.take();
        s.done.take();
        s.ports.clear();
        if !s.peers.is_empty() {
            s.peers.clear();
            let _ = peers_tx.send(Vec::new());
        }
    }
    pub async fn stop(&self) {
        let (job, done) = {
            let mut s = self.state.lock().unwrap();
            s.closed = true;
            let guard = (s.job.take(), s.done.take());
            Self::retire(&mut s, &self.peers_tx);
            guard
        };
        // Closing tx requests a graceful NDJSON stop. Never let a wedged child
        // delay handoff indefinitely; closing the last job handle kills its tree.
        if let Some(done) = done {
            let _ = timeout(Duration::from_millis(300), done).await;
        }
        drop(job);
    }
    pub fn sync(&self, port: Option<u16>, relay: bool, renewed: bool) {
        let mut s = self.state.lock().unwrap();
        if s.closed || (!renewed && s.generation != 0 && s.port == port && s.relay == relay) {
            return;
        }
        s.port = port;
        s.relay = relay;
        self.restart(&mut s);
    }
    fn restart(&self, s: &mut State) {
        let Some(dir) = self.dir.clone() else {
            return;
        };
        Self::retire(s, &self.peers_tx);
        if s.closed || s.busy {
            return;
        }
        let Some(port) = s.port else {
            s.status = "无 IPv4 监听端口".into();
            return;
        };
        let epoch = s.generation;
        let relay = s.relay;
        let me = self.me;
        let privileged = self.privileged;
        let shared = self.state.clone();
        let peers_tx = self.peers_tx.clone();
        let (tx, rx) = mpsc::channel(64);
        let (done, finished) = tokio::sync::oneshot::channel();
        s.done = Some(finished);
        s.tx = Some(tx);
        s.status = "正在检查插件".into();
        self.rt.spawn(async move {
            let result = run(&shared, &peers_tx, epoch, &dir, privileged, me, port, relay, rx).await;
            let mut s = shared.lock().unwrap();
            if s.generation == epoch {
                Self::retire(&mut s, &peers_tx);
                s.status = match result {
                    Ok(msg) => msg.into(),
                    Err(e) => format!("插件不可用：{e}"),
                };
            }
            let _ = done.send(());
        });
    }
    pub fn candidate(&self, id: EndpointId) -> Option<SocketAddr> {
        let s = self.state.lock().unwrap();
        if let Some(&p) = s.ports.get(&id) {
            return Some(([127, 0, 0, 1], p).into());
        }
        if let Some(tx) = &s.tx {
            let _ = tx.try_send((id, None));
        } // bounded; normal candidates always proceed
        None
    }
    // The local pipe has a 1 s deadline. Only the first uncached viewer request
    // waits briefly; never hold the node's peer-book lock during stdio.
    pub fn viewer_candidate(&self, id: EndpointId) -> Option<SocketAddr> {
        let (ready, wait) = std::sync::mpsc::channel();
        {
            let s = self.state.lock().unwrap();
            if let Some(&p) = s.ports.get(&id) {
                return Some(([127, 0, 0, 1], p).into());
            }
            s.tx.as_ref()?.try_send((id, Some(ready))).ok()?;
        }
        wait.recv_timeout(Duration::from_millis(180)).ok()?;
        self.state
            .lock()
            .unwrap()
            .ports
            .get(&id)
            .map(|p| ([127, 0, 0, 1], *p).into())
    }
    pub fn room_summary(&self) -> Result<RoomSummary> {
        let dir = self.dir.clone().context("当前进程不能管理插件目录")?;
        let mut room = Room::read_secure(&self.rt, &dir, self.privileged, self.me)?;
        let summary = room.summary();
        room.wipe();
        Ok(summary)
    }
    pub fn room_qr_code(&self) -> Result<String> {
        let dir = self.dir.clone().context("当前进程不能管理插件目录")?;
        let mut room = Room::read_secure(&self.rt, &dir, self.privileged, self.me)?;
        let res = room.code();
        room.wipe();
        res
    }
    pub fn configure(self: &Arc<Self>, mut save: RoomSave) -> Result<()> {
        let dir = self.dir.clone().context("当前进程不能管理插件目录")?;
        if let Some(ref s) = save.new_secret {
            ensure!(!s.is_empty(), "房间密码不能为空");
        }
        {
            let s = self.state.lock().unwrap();
            ensure!(!s.closed && !s.busy, "插件正忙或节点已停止");
        }
        let room_secret = match save.new_secret.take() {
            Some(s) => s,
            None => {
                let mut existing = match Room::read_secure(&self.rt, &dir, self.privileged, self.me) {
                    Ok(r) => r,
                    Err(e) => {
                        if !save.enabled {
                            let mut s = self.state.lock().unwrap();
                            Self::retire(&mut s, &self.peers_tx);
                            s.status = "已停用".into();
                        }
                        return Err(e);
                    }
                };
                let secret = std::mem::take(&mut existing.room_secret);
                existing.wipe();
                secret
            }
        };
        let mut room = Room {
            enabled: save.enabled,
            room_name: save.room_name.trim().to_owned(),
            room_secret,
            peers: if save.peers.is_empty() {
                Room::default().peers
            } else {
                save.peers
            },
        };
        if room.enabled {
            if let Err(e) = room.validate() {
                room.wipe();
                return Err(e);
            }
        }
        let save_res = room.write_secure(&self.rt, &dir, self.privileged, self.me);
        let enabled = room.enabled;
        room.wipe();
        save_res?;

        let need_install = enabled && !dir.join(EXE).try_exists().unwrap_or(false);
        let mut s = self.state.lock().unwrap();
        ensure!(!s.closed && !s.busy, "插件正忙或节点已停止");
        if !need_install {
            self.restart(&mut s);
            return Ok(());
        }
        s.busy = true;
        Self::retire(&mut s, &self.peers_tx);
        s.status = "正在下载并校验".into();
        let privileged = self.privileged;
        let plugin = self.clone();
        self.rt.spawn(async move {
            if let Err(e) = install(&dir, privileged).await {
                crate::log!("easytier: install failed: {e:#}");
                let mut s = plugin.state.lock().unwrap();
                s.busy = false;
                s.status = format!("插件安装失败：{e}");
                return;
            }
            let mut s = plugin.state.lock().unwrap();
            s.busy = false;
            plugin.restart(&mut s);
        });
        Ok(())
    }
    pub fn manage(self: &Arc<Self>, download: bool) -> Result<()> {
        let dir = self.dir.clone().context("当前进程不能管理插件目录")?;
        let mut s = self.state.lock().unwrap();
        ensure!(!s.busy && !s.closed, "插件正忙或节点已停止");
        s.busy = true;
        Self::retire(&mut s, &self.peers_tx);
        s.status = if download {
            "正在下载并校验"
        } else {
            "正在删除"
        }
        .into();
        let privileged = self.privileged;
        let plugin = self.clone();
        self.rt.spawn(async move {
            let r = if download {
                install(&dir, privileged).await
            } else {
                [EXE, PIN]
                    .into_iter()
                    .try_for_each(|name| match fs::remove_file(dir.join(name)) {
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                        x => x.map_err(Into::into),
                    })
            };
            let mut s = plugin.state.lock().unwrap();
            s.busy = false;
            match r {
                Ok(()) => plugin.restart(&mut s),
                Err(e) => {
                    let action = if download { "install" } else { "remove" };
                    crate::log!("easytier: {action} failed: {e:#}");
                    s.status = if download {
                        format!("插件安装失败：{e}")
                    } else {
                        format!("插件删除失败：{e}")
                    };
                }
            }
        });
        Ok(())
    }
}
async fn run(
    shared: &Mutex<State>,
    peers_tx: &watch::Sender<Vec<EndpointId>>,
    epoch: u64,
    dir: &Path,
    privileged: bool,
    me: EndpointId,
    port: u16,
    relay: bool,
    mut rx: mpsc::Receiver<Forward>,
) -> Result<&'static str> {
    if !dir.join(EXE).try_exists()? {
        return Ok("未安装");
    }
    let rt = tokio::runtime::Handle::current();
    let dir_for_read = dir.to_owned();
    let mut room = tokio::task::spawn_blocking(move || {
        Room::read_secure(&rt, &dir_for_read, privileged, me)
    })
    .await??;
    if !room.enabled {
        room.wipe();
        return Ok("已安装，未启用");
    }
    if let Err(e) = room.validate() {
        room.wipe();
        return Err(e);
    }
    // CreateProcess can block (e.g. antivirus). Never hold the fast-path
    // mutex there. A superseded child gets no configuration, and its job dies.
    let path = dir.to_owned();
    let locked = tokio::task::spawn_blocking(move || verified_image(&path, privileged)).await??;
    let (mut session, job) = Session::spawn(dir)?;
    drop(locked);
    {
        let mut s = shared.lock().unwrap();
        if s.generation != epoch {
            room.wipe();
            return Ok("已停用");
        }
        s.job = Some(job);
    }
    let config = json!({"hostname":format!("rc-{me}"), "room_name":room.room_name, "room_secret":room.room_secret,
        "peers":room.peers, "host_udp_port":port,"allow_relay":relay});
    room.wipe();
    ensure!(
        session.call(json!({"cmd":"start","config":config})).await?["ok"] == true,
        "插件拒绝启动"
    );
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _=tick.tick()=> {
                let r=session.call(json!({"cmd":"status"})).await?;
                ensure!(r["ok"]==true && r["status"]["running"]==true, "插件未运行");
                let peers=r["status"]["peers"].as_array().context("插件状态无效")?;
                let direct=peers.iter().filter(|p|p["direct"].as_bool()==Some(true)).count();
                let mut found: BTreeSet<EndpointId> = BTreeSet::new();
                for peer in peers {
                    if let Some(id) = peer["hostname"]
                        .as_str()
                        .and_then(|h| h.strip_prefix("rc-"))
                        .and_then(|hex| hex.parse::<EndpointId>().ok())
                        && id != me
                    {
                        found.insert(id);
                    }
                }
                let need_forward: Vec<EndpointId> = {
                    let s = shared.lock().unwrap();
                    if s.generation != epoch { break; }
                    found.iter().copied().filter(|id| !s.ports.contains_key(id)).collect()
                };
                let mut mapped = Vec::new();
                for id in need_forward {
                    let fr = session.call(json!({"cmd":"ensure_forward","target_hostname":format!("rc-{id}")})).await?;
                    if fr["ok"] == true
                        && let Some(p) = fr["port"].as_u64().and_then(|n| u16::try_from(n).ok()).filter(|p| *p != 0)
                    {
                        mapped.push((id, p));
                    }
                }
                let mut s=shared.lock().unwrap(); if s.generation!=epoch {break;}
                let mut notify = s.peers != found;
                for (id, p) in mapped {
                    if s.ports.insert(id, p) != Some(p) {
                        notify = true;
                    }
                }
                s.peers = found;
                s.status=format!("运行中 · {} 个节点，其中 {direct} 个直连", peers.len());
                if notify {
                    let _ = peers_tx.send(s.peers.iter().copied().collect());
                }
            }
            req=rx.recv()=> {
                let Some((id,reply))=req else {break;};
                {
                    let s=shared.lock().unwrap();
                    if s.generation!=epoch {break;}
                    if s.ports.contains_key(&id) {if let Some(done)=reply { let _=done.send(()); } continue;}
                }
                let r=session.call(json!({"cmd":"ensure_forward","target_hostname":format!("rc-{id}")})).await?;
                if r["ok"]==false {continue;}
                let p=r["port"].as_u64().and_then(|n|u16::try_from(n).ok()).filter(|p|*p!=0).context("插件端口无效")?;
                let mut s=shared.lock().unwrap(); if s.generation!=epoch {break;}
                s.ports.insert(id,p);
                if let Some(done)=reply { let _=done.send(()); }
            }
            _=session.child.wait()=>bail!("插件进程已退出"),
        }
    }
    let _ = timeout(Duration::from_millis(250), async {
        let _ = session.call(json!({"cmd":"stop"})).await;
        drop(session.input);
        session.child.wait().await
    })
    .await;
    Ok("已停用")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn easytier_secret_only_in_room_code() {
        let room = Room {
            enabled: true,
            room_name: "n".into(),
            room_secret: "s".into(),
            peers: vec!["tcp://localhost:3".into()],
        };
        assert_eq!(
            room.code().unwrap(),
            "rcet1:eyJuIjoibiIsInAiOlsidGNwOi8vbG9jYWxob3N0OjMiXSwicyI6InMifQ"
        );
        assert!(
            Room {
                room_secret: "x".repeat(500),
                ..room
            }
            .code()
            .is_err()
        );
    }
    #[test]
    fn easytier_nonnumeric_or_credential_bearing_peer_is_rejected() {
        let base = Room {
            enabled: true,
            room_name: "test".into(),
            room_secret: "private".into(),
            ..Default::default()
        };
        for p in [
            "tcp://user:pwd@localhost:1234",
            "tcp://localhost:bad",
            "file:///tmp/a",
        ] {
            let room = Room {
                peers: vec![p.into()],
                ..base.clone()
            };
            let msg = room.code().unwrap_err().to_string();
            assert!(!msg.contains("private") && !msg.contains("pwd"));
        }
    }
    #[test]
    fn easytier_peer_validation_supports_six_schemes_and_rejects_malformed() {
        for ok in [
            "tcp://node.example:11010",
            "udp://node.example:11010",
            "ws://node.example:11011",
            "ws://node.example:80/ws",
            "wss://node.example:443/easytier/ws",
            "wg://node.example:11011",
            "quic://node.example:11012",
            "tcp://[::1]:11010",
            "wss://[2001:db8::1]:11012/path",
        ] {
            assert!(is_valid_peer_url(ok), "expected valid: {ok}");
        }
        for bad in [
            "",
            "node.example:11010",
            "http://node.example:80",
            "TCP://node.example:11010",
            "tcp://node.example:0",
            "tcp://node.example:65536",
            "tcp://node.example:+11010",
            "tcp://node.example",
            "tcp://:11010",
            "tcp://node.example:11010/path",
            "udp://node.example:11010/path",
            "wg://node.example:11011/path",
            "quic://node.example:11012/path",
            "ws://node.example:11011/ws?token=1",
            "wss://node.example:11012/ws#frag",
            "ws://user@node.example:11011/ws",
            "tcp://node.example:11010 extra",
            "tcp://[::1]",
            "tcp://[]:11010",
        ] {
            assert!(!is_valid_peer_url(bad), "expected invalid: {bad}");
        }
    }
    #[test]
    fn easytier_parse_custom_peers_splits_normalizes_and_deduplicates() {
        let parsed = parse_custom_peers(
            "  TCP://a.example:11010, udp://b.example:11010，ws://c.example:11011/ws;wss://d.example:443/et；wg://e.example:11011\nquic://f.example:11012\ttcp://a.example:11010  ",
        );
        assert_eq!(
            parsed,
            vec![
                "tcp://a.example:11010",
                "udp://b.example:11010",
                "ws://c.example:11011/ws",
                "wss://d.example:443/et",
                "wg://e.example:11011",
                "quic://f.example:11012",
            ]
        );
        assert_eq!(first_invalid_peer(parsed.iter().map(String::as_str)), None);
        let mixed = parse_custom_peers("tcp://ok:11010, bad://nope:11010, quic://ok2:11012");
        assert_eq!(
            first_invalid_peer(mixed.iter().map(String::as_str)),
            Some("bad://nope:11010")
        );
    }
    #[test]
    fn easytier_room_code_trims_room_name() {
        let room = Room {
            enabled: true,
            room_name: "  n  ".into(),
            room_secret: "s".into(),
            peers: vec!["wss://localhost:443/ws".into()],
        };
        let trimmed = Room {
            room_name: "n".into(),
            ..room.clone()
        };
        assert_eq!(room.code().unwrap(), trimmed.code().unwrap());
    }
    #[tokio::test]
    async fn easytier_missing_binary_does_not_publish_forward_on_start_or_renew() {
        let id = iroh::SecretKey::generate().public();
        let mut plugin = Plugin::new(id);
        plugin.dir = Some(std::env::temp_dir().join(format!("rc-et-test-{id}")));
        plugin.privileged = false;
        for (port, relay) in [(38100, true), (38101, false)] {
            plugin.sync(Some(port), relay, true);
            timeout(Duration::from_secs(5), async {
                while plugin.status() != "未安装" {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            let s = plugin.state.lock().unwrap();
            assert_eq!((s.port, s.relay), (Some(port), relay));
            assert!(s.tx.is_none() && s.ports.is_empty() && s.job.is_none());
        }
        plugin.stop().await;
        assert!(
            plugin
                .viewer_candidate(iroh::SecretKey::generate().public())
                .is_none()
        );
    }
    #[test]
    fn easytier_launch_requires_matching_staged_bytes_and_prevents_write_while_verifying() {
        let root = std::env::temp_dir().join(format!(
            "rc-et-verify-{}",
            iroh::SecretKey::generate().public()
        ));
        fs::create_dir(&root).unwrap();
        let exe = root.join(EXE);
        fs::write(&exe, b"abc").unwrap(); // inert bytes; never executed
        #[cfg(target_os = "macos")]
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(verified_image(&root, false).is_err(), "untracked binary");
        fs::write(root.join(PIN), br#"{"size":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}"#).unwrap();
        let guard = verified_image(&root, false).unwrap();
        #[cfg(windows)]
        assert!(fs::OpenOptions::new().write(true).open(&exe).is_err());
        drop(guard);
        fs::write(&exe, b"abd").unwrap();
        assert!(verified_image(&root, false).is_err(), "replaced bytes");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn easytier_manifest_selects_only_the_current_platform() {
        let asset = |size: usize| json!({"size": size, "sha256": ""});
        let m = serde_json::from_value(json!({
            "windows_x64": asset(1),
            "macos_arm64": asset(2),
            "macos_x64": asset(3),
            "linux_x64": asset(4),
            "linux_arm64": asset(5)
        })).unwrap();
        let expected = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("windows", "x86_64") => 1,
            ("macos", "aarch64") => 2,
            ("macos", "x86_64") => 3,
            ("linux", "x86_64") => 4,
            ("linux", "aarch64") => 5,
            _ => { assert!(select_asset(m).is_err()); return; }
        };
        assert_eq!(select_asset(m).unwrap().size, expected);
    }

    #[test]
    fn easytier_manifest_missing_platform_is_an_error() {
        let m = serde_json::from_str("{}").unwrap();
        let err = select_asset(m).err().expect("missing platform asset");
        assert!(err.to_string().contains(std::env::consts::ARCH));
    }

    #[test]
    fn easytier_manifest_checks_both_size_and_hash() {
        let data = b"abc";
        let mut a = Asset {
            url: "https://github.com/a/b".into(),
            urls: vec![
                "https://cnb.cool/a/b".into(),
                "https://github.com/a/b".into(),
            ],
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
        };
        assert_eq!(
            a.candidate_urls(),
            vec![
                "https://cnb.cool/a/b".to_string(),
                "https://github.com/a/b".to_string()
            ]
        );
        verify(&a, &data[..]).unwrap();
        assert!(verify(&a, &b"abd"[..]).is_err());
        a.size = 2;
        assert!(verify(&a, &data[..]).is_err());
    }
    #[test]
    fn easytier_default_public_peers_fit_room_code() {
        let room = Room {
            enabled: true,
            room_name: "my-home-mesh".into(),
            room_secret: "secret-passphrase-1234".into(),
            ..Default::default()
        };
        assert_eq!(room.peers.len(), 4);
        assert_eq!(room.peers.len(), PUBLIC_PEERS.len());
        let code = room.code().unwrap();
        assert!(code.starts_with("rcet1:"));
        assert!(code.len() <= 512, "code too long: {}", code.len());
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn easytier_linux_pin_file_has_private_mode_for_privileged_verification() {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let root = std::env::temp_dir().join(format!(
            "rc-et-linux-mode-{}",
            iroh::SecretKey::generate().public()
        ));
        ensure_dir(&root, true).unwrap();
        let exe = root.join(EXE);
        fs::write(&exe, b"abc").unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
        let pin = root.join(PIN);
        write_private_atomic(
            &pin,
            br#"{"size":3,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}"#,
        )
        .unwrap();
        assert_eq!(fs::symlink_metadata(&pin).unwrap().mode() & 0o777, 0o600);
        drop(verified_image(&root, true).unwrap());
        fs::set_permissions(&pin, fs::Permissions::from_mode(0o664)).unwrap();
        assert!(verified_image(&root, true).is_err());
        fs::remove_dir_all(root).unwrap();
    }
    #[cfg(windows)]
    #[tokio::test]
    async fn easytier_dpapi_migration_and_configure_preserve_or_recover_secret() {
        let id = iroh::SecretKey::generate().public();
        let root = std::env::temp_dir().join(format!("rc-et-sec-{id}"));
        fs::create_dir_all(&root).unwrap();

        // 1. Legacy plaintext room-{me}.json migrates to DPAPI bin and deletes plaintext.
        let legacy_path = Room::legacy_path(&root, id);
        let legacy = Room {
            enabled: true,
            room_name: "home-room".into(),
            room_secret: "super-secret-legacy-1".into(),
            peers: vec!["tcp://node.example:11010".into()],
        };
        fs::write(&legacy_path, serde_json::to_vec(&legacy).unwrap()).unwrap();

        let mut plugin = Plugin::new(id);
        plugin.dir = Some(root.clone());
        plugin.privileged = false;
        let plugin = Arc::new(plugin);

        let summary = plugin.room_summary().unwrap();
        assert!(summary.enabled);
        assert_eq!(summary.room_name, "home-room");
        assert!(summary.has_secret);
        assert!(!legacy_path.exists(), "legacy plaintext file must be removed after migration");
        let bin = fs::read(secret_path(&root, id)).unwrap();
        assert!(!bin.windows(b"super-secret-legacy-1".len()).any(|w| w == b"super-secret-legacy-1"));
        assert_eq!(plugin.room_qr_code().unwrap(), legacy.code().unwrap());

        // 2. Updating name/peers with new_secret: None preserves existing secret.
        plugin
            .configure(RoomSave {
                enabled: false,
                room_name: "renamed-room".into(),
                peers: vec!["quic://node.example:11012".into()],
                new_secret: None,
            })
            .unwrap();
        let expected_renamed = Room {
            enabled: false,
            room_name: "renamed-room".into(),
            room_secret: "super-secret-legacy-1".into(),
            peers: vec!["quic://node.example:11012".into()],
        };
        assert_eq!(plugin.room_qr_code().unwrap(), expected_renamed.code().unwrap());

        // 3. Empty new_secret is rejected without wiping existing secret.
        assert!(
            plugin
                .configure(RoomSave {
                    enabled: false,
                    room_name: "renamed-room".into(),
                    peers: vec!["quic://node.example:11012".into()],
                    new_secret: Some(String::new()),
                })
                .is_err()
        );

        // 4. Corrupt ciphertext can be recovered by supplying a fresh new_secret.
        fs::write(secret_path(&root, id), b"corrupt-bytes").unwrap();
        assert!(plugin.room_summary().is_err());
        plugin
            .configure(RoomSave {
                enabled: false,
                room_name: "recovered".into(),
                peers: vec!["tcp://node.example:11010".into()],
                new_secret: Some("x".repeat(500)),
            })
            .unwrap();
        assert!(plugin.room_summary().unwrap().has_secret);
        // Room > 512 chars for QR still saves (<= 8192 bytes), only QR export rejects.
        assert!(plugin.room_qr_code().is_err());

        plugin.stop().await;
        fs::remove_dir_all(&root).unwrap();
    }
}
