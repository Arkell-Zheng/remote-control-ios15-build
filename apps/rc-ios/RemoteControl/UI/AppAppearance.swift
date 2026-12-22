import SwiftUI
import UIKit

enum AppAppearance: String {
    case system, light, dark

    static let storageKey = "appAppearance"

    var colorScheme: ColorScheme? {
        switch self {
        case .system: return nil
        case .light: return .light
        case .dark: return .dark
        }
    }

    var interfaceStyle: UIUserInterfaceStyle {
        switch self {
        case .system: return .unspecified
        case .light: return .light
        case .dark: return .dark
        }
    }

    /// SwiftUI does not always reset a presented sheet when preferredColorScheme goes back to
    /// nil, so the windows carry the choice too; their presentations follow them.
    @MainActor
    func applyToWindows() {
        for scene in UIApplication.shared.connectedScenes {
            guard let windowScene = scene as? UIWindowScene else { continue }
            for window in windowScene.windows where window.overrideUserInterfaceStyle != interfaceStyle {
                window.overrideUserInterfaceStyle = interfaceStyle
            }
        }
    }
}

/// Global glass translucency (0 = richer/more opaque, 50 = default baseline, 100 = clearer).
enum GlassTranslucency {
    static let storageKey = "glassTranslucency"
    static let defaultValue: Double = 50

    static func clamped(_ value: Double) -> Double {
        min(max(value, 0), 100)
    }

    /// Extra surface tint opacity when translucency drops below the 50% baseline (0 at 50..100, up to 0.42 at 0).
    static func opaqueBoost(for translucency: Double) -> Double {
        let t = clamped(translucency)
        guard t < defaultValue else { return 0 }
        return ((defaultValue - t) / defaultValue) * 0.42
    }

    /// Material opacity for pre-iOS 26 fallback (1.0 at 0..50, down to 0.55 at 100 so text stays legible).
    static func materialOpacity(for translucency: Double) -> Double {
        let t = clamped(translucency)
        guard t > defaultValue else { return 1.0 }
        return 1.0 - ((t - defaultValue) / (100 - defaultValue)) * 0.45
    }

    /// Scales an explicit tint color opacity (0.55 baseline at 50, up to 0.78 at 0, down to 0.30 at 100).
    static func tintOpacity(for translucency: Double) -> Double {
        let t = clamped(translucency)
        if t == defaultValue { return 0.55 }
        if t < defaultValue {
            return 0.55 + ((defaultValue - t) / defaultValue) * 0.23
        }
        return 0.55 - ((t - defaultValue) / (100 - defaultValue)) * 0.25
    }

    /// Tint passed to iOS 26 `Glass.regular.tint(...)`: preserves `base` at 50%, deepens below 50%, lightens above 50%.
    static func glassTint(base: Color?, translucency: Double) -> Color? {
        let t = clamped(translucency)
        if t == defaultValue { return base }
        if let base {
            return base.opacity(tintOpacity(for: t) / 0.55)
        }
        let boost = opaqueBoost(for: t)
        return boost > 0 ? Theme.Colors.surface.opacity(boost) : nil
    }
}

/// Apply at a presentation boundary so its native controls and backdrop share the same style.
struct AppAppearanceModifier: ViewModifier {
    @AppStorage(AppAppearance.storageKey) private var appearance = AppAppearance.system

    func body(content: Content) -> some View {
        content
            .preferredColorScheme(appearance.colorScheme)
            .onAppear { appearance.applyToWindows() }
            // One-parameter onChange: the iOS 17 variants are unavailable on the iOS 16 target.
            .onChange(of: appearance) { value in value.applyToWindows() }
    }
}
