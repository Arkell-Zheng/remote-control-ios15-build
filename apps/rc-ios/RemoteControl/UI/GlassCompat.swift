import SwiftUI

// Liquid Glass on iOS 26 and later, the previous material look before that. The deployment
// target stays at iOS 16, so every glass API is gated here and screens call these helpers.
// Use them only for the functional layer: controls floating over the remote screen.

private struct FloatingGlassModifier<S: Shape>: ViewModifier {
    let shape: S
    let interactive: Bool
    let tint: Color?
    @AppStorage(GlassTranslucency.storageKey) private var translucency = GlassTranslucency.defaultValue

    func body(content: Content) -> some View {
        if #available(iOS 26.0, *) {
            let resolvedTint = GlassTranslucency.glassTint(base: tint, translucency: translucency)
            content.glassEffect(Glass.regular.tint(resolvedTint).interactive(interactive), in: shape)
        } else if translucency == GlassTranslucency.defaultValue {
            if let tint {
                content
                    .background(.ultraThinMaterial, in: shape)
                    .background(tint.opacity(0.55), in: shape)
            } else {
                content.background(.ultraThinMaterial, in: shape)
            }
        } else {
            let matOpacity = GlassTranslucency.materialOpacity(for: translucency)
            let boost = GlassTranslucency.opaqueBoost(for: translucency)
            content.background {
                shape
                    .fill(.ultraThinMaterial)
                    .opacity(matOpacity)
                    .overlay {
                        if boost > 0 {
                            shape.fill(Theme.Colors.surface.opacity(boost))
                        }
                    }
                    .overlay {
                        if let tint {
                            shape.fill(tint.opacity(GlassTranslucency.tintOpacity(for: translucency)))
                        }
                    }
            }
        }
    }
}

extension View {
    /// Regular Liquid Glass in `shape`, or an ultra-thin material before iOS 26.
    /// `interactive` is for custom views people touch; `tint` signals the primary control.
    func floatingGlass<S: Shape>(in shape: S, interactive: Bool = false, tint: Color? = nil) -> some View {
        modifier(FloatingGlassModifier(shape: shape, interactive: interactive, tint: tint))
    }

    /// `glassEffectID` on iOS 26 and later; no-op before.
    @ViewBuilder
    func glassID(_ id: String, in namespace: Namespace.ID) -> some View {
        if #available(iOS 26.0, *) {
            glassEffectID(id, in: namespace)
        } else {
            self
        }
    }

    /// Glass materializes in and out on iOS 26 and later; earlier systems use `fallback`.
    @ViewBuilder
    func glassMaterializeTransition(fallback: AnyTransition = .opacity) -> some View {
        if #available(iOS 26.0, *) {
            glassEffectTransition(.materialize)
        } else {
            transition(fallback)
        }
    }

    /// `.glass` / `.glassProminent` buttons on iOS 26 and later, bordered buttons before.
    @ViewBuilder
    func glassButtonStyle(prominent: Bool = false) -> some View {
        if #available(iOS 26.0, *) {
            if prominent {
                buttonStyle(.glassProminent)
            } else {
                buttonStyle(.glass)
            }
        } else if prominent {
            buttonStyle(.borderedProminent)
        } else {
            buttonStyle(.bordered)
        }
    }
}

/// `GlassEffectContainer` on iOS 26 and later, plain content before. Put nearby custom glass
/// in one group so the shapes sample the same region and can morph into each other.
struct GlassGroup<Content: View>: View {
    var spacing: CGFloat?
    @ViewBuilder var content: Content

    init(spacing: CGFloat? = nil, @ViewBuilder content: () -> Content) {
        self.spacing = spacing
        self.content = content()
    }

    var body: some View {
        if #available(iOS 26.0, *) {
            GlassEffectContainer(spacing: spacing) { content }
        } else {
            content
        }
    }
}

/// True when Liquid Glass is available, for the few layouts that differ (separate glass
/// buttons on 26+, one material capsule before).
var supportsLiquidGlass: Bool {
    if #available(iOS 26.0, *) { return true }
    return false
}
