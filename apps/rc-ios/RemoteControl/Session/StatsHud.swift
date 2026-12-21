import SwiftUI

/// Small live-stats chip under the toolbar: frame rate, round-trip time and connection path.
/// A dark fill rather than glass, since it is read-only status and never touched.
struct StatsHud: View {
    @ObservedObject var telemetry: SessionTelemetry
    let isEnglish: Bool
    private var stats: LiveStats { telemetry.stats }

    var body: some View {
        Text(summary)
            .font(.caption.monospacedDigit())
            .foregroundStyle(telemetry.isVpnDegraded ? .yellow : .white)
            .padding(.horizontal, Theme.Spacing.s)
            .padding(.vertical, Theme.Spacing.xxs)
            .background(Color.black.opacity(0.55), in: Capsule())
            .accessibilityLabel(spokenSummary)
    }

    private var summary: String {
        var parts = ["\(stats.fps) fps", "\(stats.rttMs) ms"]
        let path = stats.pathLabel(isEnglish: isEnglish)
        if !path.isEmpty { parts.append(path) }
        if telemetry.isVpnDegraded { parts.append("VPN") }
        return parts.joined(separator: " · ")
    }

    private var spokenSummary: String {
        var parts = isEnglish ? ["\(stats.fps) frames per second", "\(stats.rttMs) milliseconds"] : ["帧率 \(stats.fps)", "延迟 \(stats.rttMs) 毫秒"]
        let path = stats.pathLabel(isEnglish: isEnglish)
        if !path.isEmpty { parts.append(path) }
        if telemetry.isVpnDegraded { parts.append(isEnglish ? "VPN active" : "已开启 VPN") }
        return parts.joined(separator: isEnglish ? ", " : "，")
    }
}
