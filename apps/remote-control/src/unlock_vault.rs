//! Controller-side encrypted unlock credential store (Windows DPAPI + macOS Keychain).
//!
//! - Windows: stores per-host PIN or password DPAPI ciphertext under
//!   `%LOCALAPPDATA%\RemoteControl\unlock-vault.json`.
//! - macOS: stores per-host secret in the login Keychain (`Security.framework`,
//!   `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, non-synchronizable) and
//!   non-secret metadata (`is_pin`, `auto`) in
//!   `~/Library/Application Support/remote-control/unlock-vault.json` with mode `0600`.
//!
//! Plaintext secrets are never written to disk or logged, and are wiped from memory
//! immediately after use.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    ptr,
    sync::atomic::{Ordering, compiler_fence},
};

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

#[cfg(windows)]
use windows::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
};

#[cfg(windows)]
const ENTROPY: &[u8] = b"remote-control:unlock-vault:v1";
const MAX_SECRET_BYTES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct VaultMeta {
    pub is_pin: bool,
    pub auto: bool,
}

#[derive(Clone, Serialize, Deserialize)]
struct Entry {
    is_pin: bool,
    auto: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    ct: String,
}

#[derive(Default, Serialize, Deserialize)]
struct VaultFile {
    #[serde(default)]
    entries: BTreeMap<String, Entry>,
}

/// Wipes a byte buffer in place using volatile writes before clearing.
fn wipe_bytes(buf: &mut Vec<u8>) {
    for b in buf.iter_mut() {
        unsafe { ptr::write_volatile(b, 0) };
    }
    compiler_fence(Ordering::SeqCst);
    buf.clear();
}

/// Wipes a String's heap bytes in place using volatile writes before clearing.
pub(crate) fn wipe_string(s: &mut String) {
    // SAFETY: writing zeros to every byte keeps UTF-8 validity and prevents dead-store elimination.
    unsafe {
        let bytes = s.as_bytes_mut();
        for b in bytes.iter_mut() {
            ptr::write_volatile(b, 0);
        }
    }
    compiler_fence(Ordering::SeqCst);
    s.clear();
}

#[cfg(windows)]
fn vault_path() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .context("LOCALAPPDATA is not set")?;
    Ok(base.join("RemoteControl").join("unlock-vault.json"))
}

#[cfg(target_os = "macos")]
fn vault_path() -> Result<PathBuf> {
    Ok(crate::service::user_data_dir().join("unlock-vault.json"))
}

#[cfg(windows)]
fn b64_encode(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(A[((n >> 18) & 63) as usize] as char);
        out.push(A[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { A[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { A[(n & 63) as usize] as char } else { '=' });
    }
    out
}

#[cfg(windows)]
fn b64_decode(s: &str) -> Result<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let raw = s.as_bytes();
    ensure!(raw.len() % 4 == 0, "invalid base64 length");
    let mut out = Vec::with_capacity(raw.len() / 4 * 3);
    for chunk in raw.chunks_exact(4) {
        let a = val(chunk[0]).context("invalid base64")? as u32;
        let b = val(chunk[1]).context("invalid base64")? as u32;
        let c = if chunk[2] == b'=' { 0 } else { val(chunk[2]).context("invalid base64")? as u32 };
        let d = if chunk[3] == b'=' { 0 } else { val(chunk[3]).context("invalid base64")? as u32 };
        let n = (a << 18) | (b << 12) | (c << 6) | d;
        out.push(((n >> 16) & 0xFF) as u8);
        if chunk[2] != b'=' {
            out.push(((n >> 8) & 0xFF) as u8);
        }
        if chunk[3] != b'=' {
            out.push((n & 0xFF) as u8);
        }
    }
    Ok(out)
}

#[cfg(windows)]
fn dpapi_protect(plain: &[u8]) -> Result<Vec<u8>> {
    dpapi_protect_with(plain, ENTROPY)
}

#[cfg(windows)]
pub(crate) fn dpapi_protect_with(plain: &[u8], entropy_bytes: &[u8]) -> Result<Vec<u8>> {
    let mut input = plain.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len()).context("secret too large")?,
        pbData: input.as_mut_ptr(),
    };
    let mut entropy = entropy_bytes.to_vec();
    let ent_blob = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    let res = unsafe {
        CryptProtectData(
            &in_blob,
            None,
            Some(&ent_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
    };
    wipe_bytes(&mut input);
    res.context("CryptProtectData failed")?;
    let cipher = unsafe {
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let v = slice.to_vec();
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(out_blob.pbData.cast())));
        v
    };
    Ok(cipher)
}

#[cfg(windows)]
fn dpapi_unprotect(cipher: &[u8]) -> Result<Vec<u8>> {
    dpapi_unprotect_with(cipher, ENTROPY)
}

#[cfg(windows)]
pub(crate) fn dpapi_unprotect_with(cipher: &[u8], entropy_bytes: &[u8]) -> Result<Vec<u8>> {
    let mut input = cipher.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len()).context("ciphertext too large")?,
        pbData: input.as_mut_ptr(),
    };
    let mut entropy = entropy_bytes.to_vec();
    let ent_blob = CRYPT_INTEGER_BLOB {
        cbData: entropy.len() as u32,
        pbData: entropy.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            Some(&ent_blob),
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .context("CryptUnprotectData failed")?;
        let slice = std::slice::from_raw_parts_mut(out_blob.pbData, out_blob.cbData as usize);
        let plain = slice.to_vec();
        for b in slice.iter_mut() {
            ptr::write_volatile(b, 0);
        }
        compiler_fence(Ordering::SeqCst);
        let _ = LocalFree(Some(windows::Win32::Foundation::HLOCAL(out_blob.pbData.cast())));
        Ok(plain)
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod mac_keychain {
    use super::*;
    use std::ffi::c_void;

    const SERVICE: &str = "com.remote-control.unlock-vault";
    const ERR_SEC_SUCCESS: i32 = 0;
    const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
    const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFAllocatorDefault: *const c_void;
        static kCFBooleanTrue: *const c_void;
        static kCFBooleanFalse: *const c_void;
        static kCFTypeDictionaryKeyCallBacks: c_void;
        static kCFTypeDictionaryValueCallBacks: c_void;

        fn CFDictionaryCreate(
            allocator: *const c_void,
            keys: *const *const c_void,
            values: *const *const c_void,
            num_values: isize,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> *const c_void;
        fn CFStringCreateWithBytes(
            alloc: *const c_void,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external_representation: bool,
        ) -> *const c_void;
        fn CFDataCreate(allocator: *const c_void, bytes: *const u8, length: isize) -> *const c_void;
        fn CFDataGetLength(the_data: *const c_void) -> isize;
        fn CFDataGetBytePtr(the_data: *const c_void) -> *const u8;
        fn CFGetTypeID(cf: *const c_void) -> usize;
        fn CFDataGetTypeID() -> usize;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        static kSecClass: *const c_void;
        static kSecClassGenericPassword: *const c_void;
        static kSecAttrService: *const c_void;
        static kSecAttrAccount: *const c_void;
        static kSecAttrAccessible: *const c_void;
        static kSecAttrAccessibleWhenUnlockedThisDeviceOnly: *const c_void;
        static kSecAttrSynchronizable: *const c_void;
        static kSecValueData: *const c_void;
        static kSecReturnData: *const c_void;
        static kSecMatchLimit: *const c_void;
        static kSecMatchLimitOne: *const c_void;

        fn SecItemAdd(attributes: *const c_void, result: *mut *const c_void) -> i32;
        fn SecItemUpdate(query: *const c_void, attributes_to_update: *const c_void) -> i32;
        fn SecItemCopyMatching(query: *const c_void, result: *mut *const c_void) -> i32;
        fn SecItemDelete(query: *const c_void) -> i32;
    }

    struct CfOwned(*const c_void);

    impl CfOwned {
        fn new(ptr: *const c_void) -> Result<Self> {
            ensure!(!ptr.is_null(), "CoreFoundation allocation failed");
            Ok(Self(ptr))
        }

        fn as_ptr(&self) -> *const c_void {
            self.0
        }
    }

    impl Drop for CfOwned {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn cf_string(s: &str) -> Result<CfOwned> {
        let len = isize::try_from(s.len()).context("string too large")?;
        CfOwned::new(unsafe {
            CFStringCreateWithBytes(
                kCFAllocatorDefault,
                s.as_ptr(),
                len,
                K_CF_STRING_ENCODING_UTF8,
                false,
            )
        })
    }

    fn cf_data(bytes: &[u8]) -> Result<CfOwned> {
        let len = isize::try_from(bytes.len()).context("secret too large")?;
        CfOwned::new(unsafe { CFDataCreate(kCFAllocatorDefault, bytes.as_ptr(), len) })
    }

    fn cf_dict(keys: &[*const c_void], values: &[*const c_void]) -> Result<CfOwned> {
        debug_assert_eq!(keys.len(), values.len());
        CfOwned::new(unsafe {
            CFDictionaryCreate(
                kCFAllocatorDefault,
                keys.as_ptr(),
                values.as_ptr(),
                keys.len() as isize,
                &kCFTypeDictionaryKeyCallBacks as *const c_void,
                &kCFTypeDictionaryValueCallBacks as *const c_void,
            )
        })
    }

    pub(super) fn set(host_id: &str, secret: &[u8]) -> Result<()> {
        set_for_service(SERVICE, host_id, secret)
    }

    pub(crate) fn set_for_service(service: &str, account: &str, secret: &[u8]) -> Result<()> {
        let service_cf = cf_string(service)?;
        let account_cf = cf_string(account)?;
        let data_cf = cf_data(secret)?;

        // Bind to this Mac only when unlocked and disable iCloud Keychain sync.
        let add_keys = unsafe {
            [
                kSecClass,
                kSecAttrService,
                kSecAttrAccount,
                kSecAttrAccessible,
                kSecAttrSynchronizable,
                kSecValueData,
            ]
        };
        let add_vals = unsafe {
            [
                kSecClassGenericPassword,
                service_cf.as_ptr(),
                account_cf.as_ptr(),
                kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
                kCFBooleanFalse,
                data_cf.as_ptr(),
            ]
        };
        let add_dict = cf_dict(&add_keys, &add_vals)?;
        let mut status = unsafe { SecItemAdd(add_dict.as_ptr(), std::ptr::null_mut()) };
        if status == ERR_SEC_DUPLICATE_ITEM {
            let query_keys = unsafe {
                [kSecClass, kSecAttrService, kSecAttrAccount, kSecAttrSynchronizable]
            };
            let query_vals = unsafe {
                [kSecClassGenericPassword, service_cf.as_ptr(), account_cf.as_ptr(), kCFBooleanFalse]
            };
            let update_keys = unsafe { [kSecValueData, kSecAttrAccessible] };
            let update_vals = unsafe { [data_cf.as_ptr(), kSecAttrAccessibleWhenUnlockedThisDeviceOnly] };
            let query_dict = cf_dict(&query_keys, &query_vals)?;
            let update_dict = cf_dict(&update_keys, &update_vals)?;
            status = unsafe { SecItemUpdate(query_dict.as_ptr(), update_dict.as_ptr()) };
        }
        ensure!(status == ERR_SEC_SUCCESS, "macOS Keychain write failed: OSStatus {status}");
        Ok(())
    }

    pub(super) fn get(host_id: &str) -> Result<Option<Vec<u8>>> {
        get_for_service(SERVICE, host_id)
    }

    pub(crate) fn get_for_service(service: &str, account: &str) -> Result<Option<Vec<u8>>> {
        let service_cf = cf_string(service)?;
        let account_cf = cf_string(account)?;
        let query_keys = unsafe {
            [
                kSecClass,
                kSecAttrService,
                kSecAttrAccount,
                kSecAttrSynchronizable,
                kSecReturnData,
                kSecMatchLimit,
            ]
        };
        let query_vals = unsafe {
            [
                kSecClassGenericPassword,
                service_cf.as_ptr(),
                account_cf.as_ptr(),
                kCFBooleanFalse,
                kCFBooleanTrue,
                kSecMatchLimitOne,
            ]
        };
        let query_dict = cf_dict(&query_keys, &query_vals)?;
        let mut out: *const c_void = std::ptr::null();
        let status = unsafe { SecItemCopyMatching(query_dict.as_ptr(), &mut out) };
        if status == ERR_SEC_ITEM_NOT_FOUND {
            return Ok(None);
        }
        ensure!(status == ERR_SEC_SUCCESS, "macOS Keychain read failed: OSStatus {status}");
        let owned = CfOwned::new(out)?;
        unsafe {
            ensure!(CFGetTypeID(owned.as_ptr()) == CFDataGetTypeID(), "unexpected Keychain value type");
            let len = CFDataGetLength(owned.as_ptr());
            ensure!(len >= 0, "invalid Keychain data length");
            let ptr = CFDataGetBytePtr(owned.as_ptr());
            if len == 0 || ptr.is_null() {
                return Ok(Some(Vec::new()));
            }
            let slice = std::slice::from_raw_parts(ptr, len as usize);
            Ok(Some(slice.to_vec()))
        }
    }

    pub(super) fn delete(host_id: &str) -> Result<()> {
        let service_cf = cf_string(SERVICE)?;
        let account_cf = cf_string(host_id)?;
        let query_keys = unsafe {
            [kSecClass, kSecAttrService, kSecAttrAccount, kSecAttrSynchronizable]
        };
        let query_vals = unsafe {
            [kSecClassGenericPassword, service_cf.as_ptr(), account_cf.as_ptr(), kCFBooleanFalse]
        };
        let query_dict = cf_dict(&query_keys, &query_vals)?;
        let status = unsafe { SecItemDelete(query_dict.as_ptr()) };
        ensure!(
            status == ERR_SEC_SUCCESS || status == ERR_SEC_ITEM_NOT_FOUND,
            "macOS Keychain delete failed: OSStatus {status}"
        );
        Ok(())
    }
}

fn read_file(path: &Path) -> VaultFile {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn write_file(path: &Path, vault: &VaultFile) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let data = serde_json::to_vec_pretty(vault)?;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    crate::store::write_atomic_with(path, &data, &opts)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn validate_inputs(host_id: &str, secret: &str) -> Result<()> {
    ensure!(!host_id.trim().is_empty(), "empty host id");
    ensure!(!secret.is_empty() && secret.len() <= MAX_SECRET_BYTES, "invalid secret length");
    Ok(())
}

fn list_meta_at(path: &Path) -> BTreeMap<String, VaultMeta> {
    read_file(path)
        .entries
        .into_iter()
        .map(|(k, v)| (k, VaultMeta { is_pin: v.is_pin, auto: v.auto }))
        .collect()
}

pub(crate) fn list_meta() -> BTreeMap<String, VaultMeta> {
    let Ok(path) = vault_path() else { return BTreeMap::new() };
    list_meta_at(&path)
}

pub(crate) fn save(host_id: &str, secret: &str, is_pin: bool, auto: bool) -> Result<()> {
    let path = vault_path()?;
    save_at(&path, host_id, secret, is_pin, auto)
}

#[cfg(windows)]
fn save_at(path: &Path, host_id: &str, secret: &str, is_pin: bool, auto: bool) -> Result<()> {
    validate_inputs(host_id, secret)?;
    let ct = b64_encode(&dpapi_protect(secret.as_bytes())?);
    let mut vault = read_file(path);
    vault.entries.insert(host_id.to_owned(), Entry { is_pin, auto, ct });
    write_file(path, &vault)
}

#[cfg(target_os = "macos")]
fn save_at(path: &Path, host_id: &str, secret: &str, is_pin: bool, auto: bool) -> Result<()> {
    save_with(path, host_id, secret, is_pin, auto, mac_keychain::set)
}

#[cfg(any(target_os = "macos", test))]
fn save_with<F>(
    path: &Path,
    host_id: &str,
    secret: &str,
    is_pin: bool,
    auto: bool,
    store_secret: F,
) -> Result<()>
where
    F: FnOnce(&str, &[u8]) -> Result<()>,
{
    validate_inputs(host_id, secret)?;
    store_secret(host_id, secret.as_bytes())?;
    let mut vault = read_file(path);
    vault.entries.insert(host_id.to_owned(), Entry { is_pin, auto, ct: String::new() });
    write_file(path, &vault)
}

pub(crate) fn decrypt(host_id: &str) -> Option<(String, VaultMeta)> {
    let path = vault_path().ok()?;
    decrypt_at(&path, host_id)
}

#[cfg(windows)]
fn decrypt_at(path: &Path, host_id: &str) -> Option<(String, VaultMeta)> {
    let vault = read_file(path);
    let entry = vault.entries.get(host_id)?;
    let cipher = b64_decode(&entry.ct).ok()?;
    let mut plain = dpapi_unprotect(&cipher).ok()?;
    let secret = String::from_utf8(plain.clone()).ok()?;
    wipe_bytes(&mut plain);
    Some((secret, VaultMeta { is_pin: entry.is_pin, auto: entry.auto }))
}

#[cfg(target_os = "macos")]
fn decrypt_at(path: &Path, host_id: &str) -> Option<(String, VaultMeta)> {
    decrypt_with(path, host_id, mac_keychain::get)
}

#[cfg(any(target_os = "macos", test))]
fn decrypt_with<F>(path: &Path, host_id: &str, load_secret: F) -> Option<(String, VaultMeta)>
where
    F: FnOnce(&str) -> Result<Option<Vec<u8>>>,
{
    let vault = read_file(path);
    let entry = vault.entries.get(host_id)?;
    let plain = load_secret(host_id).ok()??;
    let secret = match String::from_utf8(plain) {
        Ok(s) => s,
        Err(e) => {
            let mut bytes = e.into_bytes();
            wipe_bytes(&mut bytes);
            return None;
        }
    };
    Some((secret, VaultMeta { is_pin: entry.is_pin, auto: entry.auto }))
}

fn set_auto_at(path: &Path, host_id: &str, auto: bool) -> Result<()> {
    let mut vault = read_file(path);
    if let Some(entry) = vault.entries.get_mut(host_id) {
        entry.auto = auto;
        write_file(path, &vault)?;
    }
    Ok(())
}

pub(crate) fn set_auto(host_id: &str, auto: bool) -> Result<()> {
    let path = vault_path()?;
    set_auto_at(&path, host_id, auto)
}

#[cfg(any(target_os = "macos", test))]
fn remove_with<F>(path: &Path, host_id: &str, delete_secret: F) -> Result<()>
where
    F: FnOnce(&str) -> Result<()>,
{
    delete_secret(host_id)?;
    let mut vault = read_file(path);
    if vault.entries.remove(host_id).is_some() {
        write_file(path, &vault)?;
    }
    Ok(())
}

pub(crate) fn remove(host_id: &str) -> Result<()> {
    let path = vault_path()?;
    #[cfg(target_os = "macos")]
    {
        remove_with(&path, host_id, mac_keychain::delete)
    }
    #[cfg(windows)]
    {
        let mut vault = read_file(&path);
        if vault.entries.remove(host_id).is_some() {
            write_file(&path, &vault)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[cfg(windows)]
    #[test]
    fn dpapi_vault_roundtrip_and_wipe() {
        let dir = std::env::temp_dir().join(format!("rc-vault-{}", std::process::id()));
        let path = dir.join("unlock-vault.json");
        save_at(&path, "host-abc", "246810", true, true).unwrap();
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("246810"), "plaintext must never appear on disk");

        let (mut secret, meta) = decrypt_at(&path, "host-abc").unwrap();
        assert_eq!(secret, "246810");
        assert_eq!(meta, VaultMeta { is_pin: true, auto: true });
        wipe_string(&mut secret);
        assert!(secret.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn keychain_vault_metadata_roundtrip_permissions_and_wipe() {
        let dir = std::env::temp_dir().join(format!("rc-vault-mac-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("unlock-vault.json");
        let mock_keychain: RefCell<BTreeMap<String, Vec<u8>>> = RefCell::new(BTreeMap::new());

        save_with(&path, "host-mac-1", "S3cr3t!Pass", false, true, |id, bytes| {
            mock_keychain.borrow_mut().insert(id.to_owned(), bytes.to_vec());
            Ok(())
        })
        .unwrap();

        // Metadata JSON must not contain the plaintext secret.
        let raw = fs::read_to_string(&path).unwrap();
        assert!(!raw.contains("S3cr3t!Pass"), "plaintext must never appear on disk");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "vault metadata file must have 0600 permissions");
        }

        let meta_map = list_meta_at(&path);
        assert_eq!(meta_map.get("host-mac-1"), Some(&VaultMeta { is_pin: false, auto: true }));

        let (mut secret, meta) = decrypt_with(&path, "host-mac-1", |id| {
            Ok(mock_keychain.borrow().get(id).cloned())
        })
        .unwrap();
        assert_eq!(secret, "S3cr3t!Pass");
        assert_eq!(meta, VaultMeta { is_pin: false, auto: true });
        wipe_string(&mut secret);
        assert!(secret.is_empty());

        // Toggle auto flag without touching stored secret.
        set_auto_at(&path, "host-mac-1", false).unwrap();
        assert_eq!(
            list_meta_at(&path).get("host-mac-1"),
            Some(&VaultMeta { is_pin: false, auto: false })
        );

        // Remove entry and verify both metadata and keychain entry are cleared.
        remove_with(&path, "host-mac-1", |id| {
            mock_keychain.borrow_mut().remove(id);
            Ok(())
        })
        .unwrap();
        assert!(list_meta_at(&path).is_empty());
        assert!(mock_keychain.borrow().is_empty());
        assert!(
            decrypt_with(&path, "host-mac-1", |id| Ok(mock_keychain.borrow().get(id).cloned()))
                .is_none()
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn vault_rejects_empty_and_overlong_inputs() {
        let dir = std::env::temp_dir().join(format!("rc-vault-invalid-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("unlock-vault.json");
        let noop = |_: &str, _: &[u8]| Ok(());

        assert!(save_with(&path, "", "pass", false, true, noop).is_err());
        assert!(save_with(&path, "   ", "pass", false, true, noop).is_err());
        assert!(save_with(&path, "host-1", "", false, true, noop).is_err());
        assert!(save_with(&path, "host-1", &"a".repeat(MAX_SECRET_BYTES + 1), false, true, noop).is_err());
        assert!(save_with(&path, "host-1", &"a".repeat(MAX_SECRET_BYTES), false, true, noop).is_ok());

        let _ = fs::remove_dir_all(&dir);
    }
}