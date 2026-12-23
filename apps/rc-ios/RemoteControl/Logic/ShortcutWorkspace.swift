import CryptoKit
import Foundation

// System surfaces receive only the per-membership UUID and the computer's visible name.
// Forget + remember allocates a different UUID, even for the same engine identity.
struct ShortcutComputerRecord: Codable, Equatable {
    var link = UUID()
    let host: String
    var name: String
    var defaultDisplay: String?
    var workspace: ShortcutWorkspace?
}

struct ShortcutWorkspace: Codable, Equatable {
    let display: String
    let fullscreen: Bool
    let windowFingerprint: String?

    // A title may contain a document or URL; store neither it nor the executable path.
    // Include the membership UUID so fingerprints are not comparable across computers.
    static func fingerprint(_ window: RunningWindowItem, link: UUID) -> String? {
        guard !window.appKey.isEmpty, !window.title.isEmpty,
              let data = try? JSONEncoder().encode([link.uuidString, window.appKey, window.title]) else { return nil }
        return Data(SHA256.hash(data: data)).base64EncodedString()
    }

    func match(in windows: [RunningWindowItem], link: UUID, monitor: Int) -> RunningWindowItem? {
        guard let wanted = windowFingerprint else { return nil }
        let matches = windows.filter { $0.monitor == monitor && $0.hwnd != 0 && Self.fingerprint($0, link: link) == wanted }
        guard matches.count == 1 else { return nil }
        return matches.first
    }

    static func canReconnect(privacyReported: Bool, privacyActive: Bool, pendingPrivacy: Bool?) -> Bool {
        privacyReported && !privacyActive && pendingPrivacy == nil
    }

    static func monitor(_ id: String, in monitors: [MonitorInfo]) -> MonitorInfo? {
        guard !id.isEmpty else { return nil }
        let matches = monitors.filter { $0.displayID == id && !$0.displayID.isEmpty }
        guard matches.count == 1, let match = matches.first,
              monitors.filter({ $0.index == match.index }).count == 1 else { return nil }
        return match
    }
}

struct ShortcutCatalog: Codable, Equatable {
    var computers: [ShortcutComputerRecord] = []
    var recent: UUID?

    init(computers: [ShortcutComputerRecord] = [], recent: UUID? = nil) {
        self.computers = computers
        self.recent = recent
    }

    mutating func reconcile(_ devices: [DeviceItem]) {
        var next: [ShortcutComputerRecord] = []
        for device in devices where device.remembered && !device.id.isEmpty && !next.contains(where: { $0.host == device.id }) {
            var record = computers.first(where: { $0.host == device.id }) ?? ShortcutComputerRecord(host: device.id, name: device.displayName)
            record.name = device.displayName
            next.append(record)
        }
        computers = next.sorted { $0.host < $1.host }
        if !computers.contains(where: { $0.link == recent }) { recent = nil }
    }

    mutating func remember(_ workspace: ShortcutWorkspace, for link: UUID) {
        guard let index = computers.firstIndex(where: { $0.link == link }) else { return }
        computers[index].workspace = workspace
        recent = link
    }

    static let defaultsKey = "remembered-computer-shortcuts.v1"
    static func load() -> Self {
        guard let data = UserDefaults.standard.data(forKey: defaultsKey), let catalog = try? JSONDecoder().decode(Self.self, from: data) else { return Self() }
        return catalog
    }

    func save() {
        if let data = try? JSONEncoder().encode(self) { UserDefaults.standard.set(data, forKey: Self.defaultsKey) }
    }
}

struct ShortcutLaunchRequest: Equatable {
    let link: UUID
    let restore: Bool

    var identifier: String { "rc.computer.\(restore ? "workspace" : "display").\(link.uuidString)" }

    init(link: UUID, restore: Bool) { self.link = link; self.restore = restore }

    init?(identifier: String) {
        let parts = identifier.components(separatedBy: ".")
        guard parts.count == 4, parts[0] == "rc", parts[1] == "computer",
              ["workspace", "display"].contains(parts[2]), let link = UUID(uuidString: parts[3]) else { return nil }
        self.init(link: link, restore: parts[2] == "workspace")
    }
}
