struct VirtualDisplayPreferences: Decodable, Equatable {
    var lastDisplayID = ""
    var hasAuto = false
    var autoMode = true
    var custom = VirtualDisplaySpec()
    var autoPrivacy = false
    var privacyOverlay = true
    var lockOnDisconnect = false
    var rememberMonitorDpi = false
    var monitorDpi: [String: Int] = [:]

    enum CodingKeys: String, CodingKey {
        case lastDisplayID = "last_display_id", hasAuto = "has_auto", autoMode = "auto_mode"
        case customW = "custom_w", customH = "custom_h", customHz = "custom_hz"
        case autoPrivacy = "auto_privacy", privacyOverlay = "privacy_overlay"
        case lockOnDisconnect = "lock_on_disconnect"
        case rememberMonitorDpi = "remember_monitor_dpi"
        case monitorDpi = "monitor_dpi"
    }

    init() {}

    var requiresPhysicalPrivacyOnConnect: Bool { autoPrivacy && !privacyOverlay }

    func canEnableAutoPrivacy(hostMac: Bool, driver: VirtualDisplayDriverStatus) -> Bool {
        hostMac || privacyOverlay || driver == .installed
    }

    func canSelectPhysicalPrivacy(driver: VirtualDisplayDriverStatus) -> Bool {
        !autoPrivacy || driver == .installed
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        lastDisplayID = try c.decodeIfPresent(String.self, forKey: .lastDisplayID) ?? ""
        hasAuto = try c.decodeIfPresent(Bool.self, forKey: .hasAuto) ?? false
        autoMode = try c.decodeIfPresent(Bool.self, forKey: .autoMode) ?? true
        custom = VirtualDisplaySpec(
            width: try c.decodeIfPresent(Int.self, forKey: .customW) ?? 1920,
            height: try c.decodeIfPresent(Int.self, forKey: .customH) ?? 1080,
            hz: try c.decodeIfPresent(Int.self, forKey: .customHz) ?? 60
        )
        autoPrivacy = try c.decodeIfPresent(Bool.self, forKey: .autoPrivacy) ?? false
        privacyOverlay = try c.decodeIfPresent(Bool.self, forKey: .privacyOverlay) ?? true
        lockOnDisconnect = try c.decodeIfPresent(Bool.self, forKey: .lockOnDisconnect) ?? false
        rememberMonitorDpi = try c.decodeIfPresent(Bool.self, forKey: .rememberMonitorDpi) ?? false
        monitorDpi = try c.decodeIfPresent([String: Int].self, forKey: .monitorDpi) ?? [:]
    }
}
