import Foundation

/// Content shown in the release notes popup (post-update, manual review, or available update).
struct ReleaseNotesPayload: Equatable, Identifiable {
    enum Mode: Equatable {
        case postUpdate
        case current
        case availableUpdate(URL)
    }

    var version: String
    var items: [String]
    var mode: Mode

    var id: String {
        switch mode {
        case .postUpdate: return "post-\(version)"
        case .current: return "cur-\(version)"
        case .availableUpdate(let url): return "avail-\(version)-\(url.absoluteString)"
        }
    }
}

/// Tracks post-update "What's New" state in UserDefaults and resolves localized changelog items.
///
/// Rules:
/// - Fresh installs never show a popup; they silently record the installed version.
/// - Upgrades (higher version than last seen, or first run on an existing install) show once.
/// - Re-signing the same version does not re-trigger the popup.
/// - Dismissing records the current version immediately so it does not reappear.
enum ReleaseNotesStore {
    static let lastSeenVersionKey = "release_notes_last_seen_version"
    static let cachedVersionKey = "release_notes_cached_version"
    static let cachedNotesKey = "release_notes_cached_notes"

    private static let existingInstallKeys = [
        "device_name",
        "relay_only",
        "audio_enabled",
        "touch_mode",
        "app_language",
        "quality_res",
        "clipboard_sync_enabled",
    ]

    static func normalizeVersion(_ raw: String) -> String {
        var trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.hasPrefix("ios-v") {
            trimmed = String(trimmed.dropFirst(5))
        } else if trimmed.hasPrefix("v") {
            trimmed = String(trimmed.dropFirst())
        }
        return trimmed
    }

    static func baseVersion(_ raw: String) -> String {
        let normalized = normalizeVersion(raw)
        if let idx = normalized.firstIndex(where: { $0 == "-" || $0 == "+" }) {
            return String(normalized[..<idx])
        }
        return normalized
    }

    static func shouldShowAfterUpgrade(
        lastSeenVersion: String?,
        currentVersion: String,
        hasExistingUserData: Bool
    ) -> Bool {
        let current = normalizeVersion(currentVersion)
        guard !current.isEmpty, current != "?" else { return false }
        if let seen = lastSeenVersion.map(normalizeVersion), !seen.isEmpty, seen != "?" {
            return AppUpdateParser.compareVersions(current, seen) > 0
        }
        return hasExistingUserData
    }

    static func parseLines(_ raw: String, limit: Int = 12) -> [String] {
        guard !raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return [] }
        var out: [String] = []
        for rawLine in raw.split(whereSeparator: \.isNewline) {
            let trimmed = rawLine.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty else { continue }
            if trimmed.hasPrefix("#") || trimmed.hasPrefix("---") || trimmed.hasPrefix("```") {
                continue
            }
            let stripped = stripListPrefix(trimmed)
                .replacingOccurrences(of: "**", with: "")
                .trimmingCharacters(in: .whitespacesAndNewlines)
            guard !stripped.isEmpty else { continue }
            out.append(stripped)
            if out.count >= limit { break }
        }
        return out
    }

    static func resolveItems(version: String, rawNotes: String, isEnglish: Bool) -> [String] {
        let parsed = parseLines(rawNotes)
        if !parsed.isEmpty { return parsed }
        let clean = baseVersion(version)
        if let curated = (isEnglish ? curatedEn : curatedZh)[clean], !curated.isEmpty {
            return curated
        }
        return [
            isEnglish
                ? "Includes stability and experience improvements."
                : "包含稳定性与使用体验优化。"
        ]
    }

    static func cacheNotes(defaults: UserDefaults, version: String, notes: String) {
        let cleanVersion = normalizeVersion(version)
        let cleanNotes = notes.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !cleanVersion.isEmpty, !cleanNotes.isEmpty else { return }
        defaults.set(cleanVersion, forKey: cachedVersionKey)
        defaults.set(cleanNotes, forKey: cachedNotesKey)
    }

    static func pendingOnLaunch(
        defaults: UserDefaults,
        currentVersion: String,
        isEnglish: Bool
    ) -> ReleaseNotesPayload? {
        let current = normalizeVersion(currentVersion)
        guard !current.isEmpty, current != "?" else { return nil }
        let lastSeen = defaults.string(forKey: lastSeenVersionKey)
        let hasExisting = existingInstallKeys.contains { defaults.object(forKey: $0) != nil }
        guard shouldShowAfterUpgrade(
            lastSeenVersion: lastSeen,
            currentVersion: current,
            hasExistingUserData: hasExisting
        ) else {
            if lastSeen == nil {
                defaults.set(current, forKey: lastSeenVersionKey)
            }
            return nil
        }
        let cached = cachedNotesIfMatching(defaults: defaults, version: current)
        let items = resolveItems(version: current, rawNotes: cached, isEnglish: isEnglish)
        return ReleaseNotesPayload(version: current, items: items, mode: .postUpdate)
    }

    static func currentNotes(
        defaults: UserDefaults,
        currentVersion: String,
        isEnglish: Bool
    ) -> ReleaseNotesPayload {
        let current = normalizeVersion(currentVersion)
        let cached = cachedNotesIfMatching(defaults: defaults, version: current)
        let items = resolveItems(version: current, rawNotes: cached, isEnglish: isEnglish)
        return ReleaseNotesPayload(version: current, items: items, mode: .current)
    }

    static func availableNotes(
        for release: AppReleaseInfo,
        isEnglish: Bool
    ) -> ReleaseNotesPayload {
        let version = normalizeVersion(release.version)
        let items = resolveItems(version: version, rawNotes: release.notes, isEnglish: isEnglish)
        return ReleaseNotesPayload(version: version, items: items, mode: .availableUpdate(release.htmlURL))
    }

    static func markSeen(defaults: UserDefaults, currentVersion: String) {
        let current = normalizeVersion(currentVersion)
        guard !current.isEmpty, current != "?" else { return }
        defaults.set(current, forKey: lastSeenVersionKey)
    }

    private static func cachedNotesIfMatching(defaults: UserDefaults, version: String) -> String {
        guard let cachedVersion = defaults.string(forKey: cachedVersionKey),
              normalizeVersion(cachedVersion) == version else { return "" }
        return defaults.string(forKey: cachedNotesKey) ?? ""
    }

    private static func stripListPrefix(_ line: String) -> String {
        if let first = line.first, first == "-" || first == "*" || first == "•" {
            let rest = line.dropFirst()
            if rest.first?.isWhitespace == true {
                return String(rest.drop(while: \.isWhitespace))
            }
        }
        var idx = line.startIndex
        while idx < line.endIndex, line[idx].isASCII, line[idx].isNumber {
            idx = line.index(after: idx)
        }
        if idx > line.startIndex, idx < line.endIndex, line[idx] == "." || line[idx] == ")" {
            let afterPunct = line.index(after: idx)
            if afterPunct < line.endIndex, line[afterPunct].isWhitespace {
                return String(line[afterPunct...].drop(while: \.isWhitespace))
            }
        }
        return line
    }

    private static let curatedZh: [String: [String]] = [
        "1.3.7": [
            "内置 EasyTier 组网核心，无需下载插件即可扫码或输入房间信息直连组网",
            "新增更新日志弹窗，版本升级后自动提示一次，设置 → 关于中可随时查看",
            "支持连接前 HEVC 硬解探测与解码失败自动回退 H.264",
            "新增 Auto-Unlock 自动解锁保险库与全屏一键解锁",
            "优化虚拟屏、隐私屏切换与底层网络直连/中转稳定性",
        ],
        "1.3.6": [
            "优先物理局域网直连并支持活跃会话热迁移，缩短首帧出图延迟",
            "统一 iOS 与 Android 触控反馈震动体验",
            "优化拥塞后码率与分辨率恢复速度",
        ],
        "1.3.5": [
            "补齐中英文语言切换与运行时报错本地化",
            "优化跨平台滚轮与键鼠输入事件合并，修复多项网络连接稳定性问题",
        ],
    ]

    private static let curatedEn: [String: [String]] = [
        "1.3.7": [
            "Built-in EasyTier mesh core — scan a room QR code or enter room details without external plugins",
            "Added a quiet release notes popup after upgrades, also viewable anytime in Settings → About",
            "Added pre-connect HEVC hardware probe with automatic fallback to H.264 on decode errors",
            "Added Auto-Unlock vault and one-tap fullscreen unlock",
            "Improved virtual display, privacy screen switching, and direct/relay transport stability",
        ],
        "1.3.6": [
            "Prioritizes physical LAN direct paths with live session migration and faster first-frame startup",
            "Unified haptic touch feedback across iOS and Android",
            "Faster bitrate and resolution recovery after network congestion",
        ],
        "1.3.5": [
            "Added bilingual language switching and localized runtime messages",
            "Improved scroll/pointer coalescing and fixed multiple connection stability issues",
        ],
    ]
}
