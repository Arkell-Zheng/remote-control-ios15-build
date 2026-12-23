import Foundation

struct EasyTierRoomPreferences {
    enum StorageError: Error { case invalidItem }

    let defaults: UserDefaults
    let readItem: () throws -> String?
    let writeItem: (String) throws -> Void
    let removeItem: () throws -> Void

    private static let legacyKey = "easytier_room_code"
    private static let enabledKey = "easytier_enabled"

    var enabled: Bool {
        get { defaults.bool(forKey: Self.enabledKey) }
        nonmutating set { defaults.set(newValue, forKey: Self.enabledKey) }
    }

    func load() throws -> EasyTierRoom? {
        if let code = try readItem() {
            guard let room = EasyTierRoomCodec.decode(code) else { throw StorageError.invalidItem }
            defaults.removeObject(forKey: Self.legacyKey)
            return room
        }
        guard let legacy = defaults.string(forKey: Self.legacyKey) else { return nil }
        guard let room = EasyTierRoomCodec.decode(legacy) else { throw StorageError.invalidItem }
        try save(legacy.trimmingCharacters(in: .whitespacesAndNewlines))
        return room
    }

    /// The caller supplies a code produced or validated by EasyTierRoomCodec.
    func save(_ code: String) throws {
        try writeItem(code)
        defaults.removeObject(forKey: Self.legacyKey)
    }

    func clear() throws {
        try removeItem()
        defaults.removeObject(forKey: Self.legacyKey)
        enabled = false
    }
}
