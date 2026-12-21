import Foundation

/// Pure-logic VPN tunnel interface classification used by `NetworkMonitor` / `NetEnvCollector`
/// to distinguish default-route proxy VPNs from subnet-only virtual LAN VPNs (e.g. EasyTier / Tailscale).
enum VpnRouteClassifier {
    static let tunnelPrefixes = ["tap", "tun", "ppp", "ipsec", "utun"]

    static func shouldWarnInSession(vpnActive: Bool, defaultRoute: Bool?, path: String, rttMs: Int) -> Bool {
        vpnActive && defaultRoute == true && (path == "public" || (path == "relay" && rttMs >= 150))
    }

    static func isTunnelInterfaceName(_ name: String) -> Bool {
        let lower = name.lowercased()
        return tunnelPrefixes.contains { lower.hasPrefix($0) }
    }

    /// Infers whether an active VPN claims the default route from the default `NWPath`'s
    /// active interface names and whether `.other` (tunnel) is active on the default path.
    /// Returns `nil` when no VPN is active or no path snapshot is available.
    static func inferDefaultRoute(
        hasVpn: Bool,
        usesOtherInterface: Bool?,
        activeInterfaceNames: [String]
    ) -> Bool? {
        guard hasVpn, let usesOther = usesOtherInterface else { return nil }
        if activeInterfaceNames.contains(where: isTunnelInterfaceName) {
            return true
        }
        return usesOther
    }
}

/// Adapts shared Android doctor output (checks, summary, plain text, and AI Diagnostic Context)
/// for iOS / iPadOS devices without depending on UIKit.
enum DoctorReportAdapter {
    static let iosDirectRuleAdvice = "在代理 App 中为电脑地址和中转域名添加直连（DIRECT）规则，或暂时关闭 VPN 后重测"
    static let iosDirectRuleAdviceEn = "Add DIRECT rules for your computer and relay host in your proxy app, or temporarily turn off VPN and retest."

    static func adaptText(_ text: String, platform: String, isPad: Bool) -> String {
        guard !text.isEmpty else { return text }
        var out = text

        // Replace newer doctor.rs per-app VPN bypass hints (Clash / v2rayNG / NekoBox).
        let newerAndroidPhrases = [
            "最简单零规则解法：在 Clash / v2rayNG / NekoBox 的「分应用代理」里把本应用设为绕过代理",
            "最简单零规则解法：在代理 App 的「分应用代理」里把本应用加入绕过列表",
            "在代理 App 的「分应用代理」里绕过本应用后通常可恢复",
        ]
        for phrase in newerAndroidPhrases {
            out = out.replacingOccurrences(of: phrase, with: "最简单解法：\(iosDirectRuleAdvice)")
        }

        // Replace legacy Android per-app VPN whitelist hints.
        let legacyAndroidPhrases = [
            "将本应用加入分应用白名单后重试",
            "将本应用加入代理分应用白名单后通常可恢复 IPv4 直连",
            "将本应用加入分应用白名单（绕过代理）",
            "将本应用加入代理分应用白名单",
            "将本应用加入分应用白名单",
        ]
        for phrase in legacyAndroidPhrases {
            out = out.replacingOccurrences(of: phrase, with: iosDirectRuleAdvice)
        }

        let androidAdviceEn = [
            "Bypass this app in your proxy app's split-tunneling settings.",
            "Bypass this app in your proxy app's split-tunneling list.",
            "bypassing this app in split-tunneling usually restores IPv4.",
            "Bypass this app in split-tunneling.",
            "bypass this app in split-tunneling and retry.",
            "try bypassing this app in split-tunneling.",
        ]
        for phrase in androidAdviceEn {
            out = out.replacingOccurrences(of: phrase, with: iosDirectRuleAdviceEn)
        }

        out = out.replacingOccurrences(of: "检测到系统 VPN 正在运行", with: "检测到可能的系统 VPN 或隧道接口")
        out = out.replacingOccurrences(of: "System VPN is active", with: "Possible system VPN or tunnel interface is active")
        out = out.replacingOccurrences(of: "检测到系统代理 VPN（接管默认路由）", with: "检测到可能的系统代理 VPN（接管默认路由）")
        out = out.replacingOccurrences(of: "System proxy VPN active (default route)", with: "Possible system proxy VPN active (default route)")

        // Retitle AI Diagnostic Context `app=` line when Rust `retitle_report` only rewrites lines 0–1.
        let targetPlatform = platform.isEmpty ? "iOS" : platform
        out = out.replacingOccurrences(
            of: "app=Remote Control Android ",
            with: "app=Remote Control \(targetPlatform) "
        )

        if isPad {
            out = out
                .replacingOccurrences(of: "这台手机", with: "这台设备")
                .replacingOccurrences(of: "手机", with: "设备")
        }
        return out
    }

    static func adaptReport(_ report: NetworkCheckReport, platform: String, isPad: Bool) -> NetworkCheckReport {
        var r = report
        r.summary = adaptText(r.summary, platform: platform, isPad: isPad)
        r.plainText = adaptText(r.plainText, platform: platform, isPad: isPad)
        r.aiContext = adaptText(r.aiContext, platform: platform, isPad: isPad)
        r.checks = r.checks.map { item in
            var item = item
            item.title = adaptText(item.title, platform: platform, isPad: isPad)
            item.value = adaptText(item.value, platform: platform, isPad: isPad)
            item.detail = adaptText(item.detail, platform: platform, isPad: isPad)
            return item
        }
        return r
    }

    /// Builds the full copyable diagnostic report including the AI Diagnostic Context block
    /// and any iOS Local Network permission warning.
    static func copyableReport(_ report: NetworkCheckReport, localNetworkDenied: Bool, isEnglish: Bool = false) -> String {
        var text = report.copyableReportText
        if localNetworkDenied {
            text += isEnglish
                ? "\n[Warn] Local Network Permission: Off (enable Remote Control in Settings › Privacy & Security › Local Network)\n"
                : "\n[注意] 本地网络权限: 未开启（请在「设置 › 隐私与安全性 › 本地网络」中打开 Remote Control）\n"
        }
        return text
    }

    /// Extracts just the AI Diagnostic Context block (from `aiContext` if present, otherwise
    /// from the `--- AI 诊断上下文` / `--- AI Diagnostic Context` section inside `plainText`).
    static func aiContextOnly(_ report: NetworkCheckReport) -> String? {
        let trimmedAi = report.aiContext.trimmingCharacters(in: .whitespacesAndNewlines)
        if !trimmedAi.isEmpty { return trimmedAi }
        for marker in ["--- AI 诊断上下文", "--- AI Diagnostic Context"] {
            if let range = report.plainText.range(of: marker) {
                let tail = String(report.plainText[range.lowerBound...]).trimmingCharacters(in: .whitespacesAndNewlines)
                if !tail.isEmpty { return tail }
            }
        }
        return nil
    }
}
