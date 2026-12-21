import Foundation
import Security

/// Keychain-backed storage for per-host Windows Auto-Unlock PINs / passwords.
/// Secrets stay in the iOS Keychain (`kSecAttrAccessibleWhenUnlockedThisDeviceOnly`) and never
/// travel to iCloud or device backups; non-secret metadata (`isPin`, `auto`) is cached in
/// UserDefaults so the UI can list configured hosts without reading secrets.
final class UnlockVault {
    private static let service = "com.rc.ios.unlock-vault"
    private static let metaDefaultsKey = "unlock_vault_meta_v1"

    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
    }

    func listMeta() -> [String: UnlockCredentialMeta] {
        guard let data = defaults.data(forKey: Self.metaDefaultsKey),
              let decoded = try? JSONDecoder().decode([String: UnlockCredentialMeta].self, from: data) else {
            return [:]
        }
        return decoded
    }

    @discardableResult
    func save(hostId: String, secret: String, isPin: Bool, auto: Bool) -> Bool {
        guard !hostId.isEmpty, !secret.isEmpty, let secretData = secret.data(using: .utf8) else {
            return false
        }
        let query = baseQuery(for: hostId)
        SecItemDelete(query as CFDictionary)
        var addQuery = query
        addQuery[kSecValueData as String] = secretData
        addQuery[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let status = SecItemAdd(addQuery as CFDictionary, nil)
        guard status == errSecSuccess else { return false }

        var meta = listMeta()
        meta[hostId] = UnlockCredentialMeta(isPin: isPin, auto: auto)
        persistMeta(meta)
        return true
    }

    @discardableResult
    func setAuto(hostId: String, auto: Bool) -> Bool {
        var meta = listMeta()
        guard var entry = meta[hostId] else { return false }
        entry.auto = auto
        meta[hostId] = entry
        persistMeta(meta)
        return true
    }

    @discardableResult
    func remove(hostId: String) -> Bool {
        let status = SecItemDelete(baseQuery(for: hostId) as CFDictionary)
        var meta = listMeta()
        let existed = meta.removeValue(forKey: hostId) != nil
        if existed { persistMeta(meta) }
        return status == errSecSuccess || status == errSecItemNotFound || existed
    }

    func read(hostId: String) -> (secret: String, meta: UnlockCredentialMeta)? {
        guard !hostId.isEmpty, let meta = listMeta()[hostId] else { return nil }
        var query = baseQuery(for: hostId)
        query[kSecReturnData as String] = kCFBooleanTrue
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        guard status == errSecSuccess,
              let data = item as? Data,
              let secret = String(data: data, encoding: .utf8),
              !secret.isEmpty else {
            return nil
        }
        return (secret, meta)
    }

    private func baseQuery(for hostId: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: hostId,
        ]
    }

    private func persistMeta(_ meta: [String: UnlockCredentialMeta]) {
        if let encoded = try? JSONEncoder().encode(meta) {
            defaults.set(encoded, forKey: Self.metaDefaultsKey)
        }
    }
}
