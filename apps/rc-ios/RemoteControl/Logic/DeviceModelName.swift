import Foundation

/// Resolves the default display name reported to peer computers when the user
/// has not configured a custom device name in Settings.
///
/// Priority chain:
/// 1. `UIDevice.current.name` when it contains a real user-assigned name
///    (requires the `com.apple.developer.device-information.user-assigned-device-name`
///    entitlement on iOS 16+; otherwise iOS returns generic `"iPhone"` / `"iPad"`).
/// 2. Friendly marketing model mapped from the hardware identifier (`utsname.machine`,
///    or `SIMULATOR_MODEL_IDENTIFIER` on Simulator).
/// 3. Raw hardware identifier (for newly released models not yet in the table).
/// 4. Generic fallback model (`UIDevice.current.model`).
enum DeviceModelName {
    private static let genericSystemNames: Set<String> = [
        "iphone",
        "ipad",
        "ipod",
        "ipod touch",
        "apple vision",
    ]

    private static let simulatorArchs: Set<String> = [
        "x86_64",
        "arm64",
        "i386",
    ]

    /// Hardware identifier -> concise marketing name (kept <= 32 chars for `AppModel.maxNameLength`).
    private static let modelTable: [String: String] = [
        // iPhone (iOS 16+ supported and newer)
        "iPhone10,1": "iPhone 8",
        "iPhone10,4": "iPhone 8",
        "iPhone10,2": "iPhone 8 Plus",
        "iPhone10,5": "iPhone 8 Plus",
        "iPhone10,3": "iPhone X",
        "iPhone10,6": "iPhone X",
        "iPhone11,2": "iPhone XS",
        "iPhone11,4": "iPhone XS Max",
        "iPhone11,6": "iPhone XS Max",
        "iPhone11,8": "iPhone XR",
        "iPhone12,1": "iPhone 11",
        "iPhone12,3": "iPhone 11 Pro",
        "iPhone12,5": "iPhone 11 Pro Max",
        "iPhone12,8": "iPhone SE (2nd gen)",
        "iPhone13,1": "iPhone 12 mini",
        "iPhone13,2": "iPhone 12",
        "iPhone13,3": "iPhone 12 Pro",
        "iPhone13,4": "iPhone 12 Pro Max",
        "iPhone14,2": "iPhone 13 Pro",
        "iPhone14,3": "iPhone 13 Pro Max",
        "iPhone14,4": "iPhone 13 mini",
        "iPhone14,5": "iPhone 13",
        "iPhone14,6": "iPhone SE (3rd gen)",
        "iPhone14,7": "iPhone 14",
        "iPhone14,8": "iPhone 14 Plus",
        "iPhone15,2": "iPhone 14 Pro",
        "iPhone15,3": "iPhone 14 Pro Max",
        "iPhone15,4": "iPhone 15",
        "iPhone15,5": "iPhone 15 Plus",
        "iPhone16,1": "iPhone 15 Pro",
        "iPhone16,2": "iPhone 15 Pro Max",
        "iPhone17,1": "iPhone 16 Pro",
        "iPhone17,2": "iPhone 16 Pro Max",
        "iPhone17,3": "iPhone 16",
        "iPhone17,4": "iPhone 16 Plus",
        "iPhone17,5": "iPhone 16e",
        "iPhone18,1": "iPhone 17 Pro",
        "iPhone18,2": "iPhone 17 Pro Max",
        "iPhone18,3": "iPhone 17",
        "iPhone18,4": "iPhone Air",

        // iPad
        "iPad6,11": "iPad (5th gen)",
        "iPad6,12": "iPad (5th gen)",
        "iPad7,5": "iPad (6th gen)",
        "iPad7,6": "iPad (6th gen)",
        "iPad7,11": "iPad (7th gen)",
        "iPad7,12": "iPad (7th gen)",
        "iPad11,6": "iPad (8th gen)",
        "iPad11,7": "iPad (8th gen)",
        "iPad12,1": "iPad (9th gen)",
        "iPad12,2": "iPad (9th gen)",
        "iPad13,18": "iPad (10th gen)",
        "iPad13,19": "iPad (10th gen)",
        "iPad15,7": "iPad (A16)",
        "iPad15,8": "iPad (A16)",

        // iPad mini
        "iPad11,1": "iPad mini (5th gen)",
        "iPad11,2": "iPad mini (5th gen)",
        "iPad14,1": "iPad mini (6th gen)",
        "iPad14,2": "iPad mini (6th gen)",
        "iPad16,1": "iPad mini (A17 Pro)",
        "iPad16,2": "iPad mini (A17 Pro)",

        // iPad Air
        "iPad11,3": "iPad Air (3rd gen)",
        "iPad11,4": "iPad Air (3rd gen)",
        "iPad13,1": "iPad Air (4th gen)",
        "iPad13,2": "iPad Air (4th gen)",
        "iPad13,16": "iPad Air (5th gen)",
        "iPad13,17": "iPad Air (5th gen)",
        "iPad14,8": "iPad Air 11\" (M2)",
        "iPad14,9": "iPad Air 11\" (M2)",
        "iPad14,10": "iPad Air 13\" (M2)",
        "iPad14,11": "iPad Air 13\" (M2)",
        "iPad15,3": "iPad Air 11\" (M3)",
        "iPad15,4": "iPad Air 11\" (M3)",
        "iPad15,5": "iPad Air 13\" (M3)",
        "iPad15,6": "iPad Air 13\" (M3)",

        // iPad Pro
        "iPad6,3": "iPad Pro 9.7\"",
        "iPad6,4": "iPad Pro 9.7\"",
        "iPad6,7": "iPad Pro 12.9\" (1st gen)",
        "iPad6,8": "iPad Pro 12.9\" (1st gen)",
        "iPad7,1": "iPad Pro 12.9\" (2nd gen)",
        "iPad7,2": "iPad Pro 12.9\" (2nd gen)",
        "iPad7,3": "iPad Pro 10.5\"",
        "iPad7,4": "iPad Pro 10.5\"",
        "iPad8,1": "iPad Pro 11\" (1st gen)",
        "iPad8,2": "iPad Pro 11\" (1st gen)",
        "iPad8,3": "iPad Pro 11\" (1st gen)",
        "iPad8,4": "iPad Pro 11\" (1st gen)",
        "iPad8,5": "iPad Pro 12.9\" (3rd gen)",
        "iPad8,6": "iPad Pro 12.9\" (3rd gen)",
        "iPad8,7": "iPad Pro 12.9\" (3rd gen)",
        "iPad8,8": "iPad Pro 12.9\" (3rd gen)",
        "iPad8,9": "iPad Pro 11\" (2nd gen)",
        "iPad8,10": "iPad Pro 11\" (2nd gen)",
        "iPad8,11": "iPad Pro 12.9\" (4th gen)",
        "iPad8,12": "iPad Pro 12.9\" (4th gen)",
        "iPad13,4": "iPad Pro 11\" (M1)",
        "iPad13,5": "iPad Pro 11\" (M1)",
        "iPad13,6": "iPad Pro 11\" (M1)",
        "iPad13,7": "iPad Pro 11\" (M1)",
        "iPad13,8": "iPad Pro 12.9\" (M1)",
        "iPad13,9": "iPad Pro 12.9\" (M1)",
        "iPad13,10": "iPad Pro 12.9\" (M1)",
        "iPad13,11": "iPad Pro 12.9\" (M1)",
        "iPad14,3": "iPad Pro 11\" (M2)",
        "iPad14,4": "iPad Pro 11\" (M2)",
        "iPad14,5": "iPad Pro 12.9\" (M2)",
        "iPad14,6": "iPad Pro 12.9\" (M2)",
        "iPad16,3": "iPad Pro 11\" (M4)",
        "iPad16,4": "iPad Pro 11\" (M4)",
        "iPad16,5": "iPad Pro 13\" (M4)",
        "iPad16,6": "iPad Pro 13\" (M4)",
        "iPad17,1": "iPad Pro 11\" (M5)",
        "iPad17,2": "iPad Pro 11\" (M5)",
        "iPad17,3": "iPad Pro 13\" (M5)",
        "iPad17,4": "iPad Pro 13\" (M5)",
    ]

    static func friendlyModelName(for identifier: String) -> String? {
        modelTable[identifier.trimmingCharacters(in: .whitespacesAndNewlines)]
    }

    static func resolveDefaultName(
        systemDeviceName: String?,
        hardwareIdentifier: String?,
        simulatorModelIdentifier: String? = nil,
        fallbackModel: String,
        maxLength: Int = 32
    ) -> String {
        let cleanedFallback = clean(fallbackModel)

        if let sys = systemDeviceName.map(clean), !sys.isEmpty {
            let lower = sys.lowercased()
            if !genericSystemNames.contains(lower) && lower != cleanedFallback.lowercased() {
                return clamp(sys, maxLength: maxLength)
            }
        }

        var effectiveId = hardwareIdentifier.map(clean) ?? ""
        if simulatorArchs.contains(effectiveId.lowercased()) {
            let simId = simulatorModelIdentifier.map(clean) ?? ""
            effectiveId = simId
        }

        if !effectiveId.isEmpty {
            if let mapped = friendlyModelName(for: effectiveId) {
                return clamp(mapped, maxLength: maxLength)
            }
            return clamp(effectiveId, maxLength: maxLength)
        }

        return clamp(cleanedFallback.isEmpty ? "iOS" : cleanedFallback, maxLength: maxLength)
    }

    private static func clean(_ raw: String) -> String {
        raw.replacingOccurrences(of: "[\t\r\n]+", with: " ", options: .regularExpression)
            .trimmingCharacters(in: .whitespaces)
    }

    private static func clamp(_ text: String, maxLength: Int) -> String {
        guard maxLength > 0 else { return "" }
        return String(text.prefix(maxLength))
    }
}
