import SwiftUI

/// Moves the toggle cluster to a second row without rebuilding the draft field, so a width
/// change cannot interrupt marked text or first-responder focus.
@available(iOS 16.0, *)
struct KeyBarTopRowLayout: Layout {
    let spacing: CGFloat
    let primaryMinWidth: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let toggles = subviews[1].sizeThatFits(.unspecified)
        let idealWidth = max(primaryMinWidth, subviews[0].sizeThatFits(.unspecified).width) + spacing + toggles.width
        let width = proposal.width.flatMap { $0.isFinite ? $0 : nil } ?? idealWidth
        let rows = geometry(width: width, toggles: toggles, primary: subviews[0])
        let height = rows.stacked ? rows.primaryHeight + spacing + toggles.height : max(rows.primaryHeight, toggles.height)
        return CGSize(width: width, height: height)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let toggles = subviews[1].sizeThatFits(.unspecified)
        let rows = geometry(width: bounds.width, toggles: toggles, primary: subviews[0])
        let primaryY = rows.stacked ? bounds.minY + rows.primaryHeight * 0.5 : bounds.midY
        let toggleY = rows.stacked ? bounds.minY + rows.primaryHeight + spacing + toggles.height * 0.5 : bounds.midY
        subviews[0].place(at: CGPoint(x: bounds.minX + rows.primaryWidth * 0.5, y: primaryY), anchor: .center, proposal: rows.proposal)
        subviews[1].place(at: CGPoint(x: bounds.maxX - toggles.width * 0.5, y: toggleY), anchor: .center, proposal: .unspecified)
    }

    private func geometry(width: CGFloat, toggles: CGSize, primary: LayoutSubview)
        -> (stacked: Bool, primaryWidth: CGFloat, primaryHeight: CGFloat, proposal: ProposedViewSize) {
        let stacked = width < primaryMinWidth + spacing + toggles.width
        let primaryWidth = stacked ? width : width - spacing - toggles.width
        let proposal = ProposedViewSize(width: primaryWidth, height: nil)
        return (stacked, primaryWidth, primary.sizeThatFits(proposal).height, proposal)
    }
}

/// iOS 15 fallback for `KeyBarTopRowLayout` (the `Layout` protocol is iOS 16+): measures the
/// available width and the toggle cluster width, then lays out either one row or two. The
/// draft field stays mounted in the same view identity, so width changes do not drop focus.
private struct KeyBarRowWidthKey: PreferenceKey {
    static var defaultValue: CGFloat { 0 }
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

private struct KeyBarTogglesWidthKey: PreferenceKey {
    static var defaultValue: CGFloat { 0 }
    static func reduce(value: inout CGFloat, nextValue: () -> CGFloat) { value = max(value, nextValue()) }
}

struct KeyBarTopRowFallback<Primary: View, Toggles: View>: View {
    let spacing: CGFloat
    let primaryMinWidth: CGFloat
    private let primary: Primary
    private let toggles: Toggles
    @State private var width: CGFloat = 0
    @State private var togglesWidth: CGFloat = 0

    init(
        spacing: CGFloat,
        primaryMinWidth: CGFloat,
        @ViewBuilder primary: () -> Primary,
        @ViewBuilder toggles: () -> Toggles
    ) {
        self.spacing = spacing
        self.primaryMinWidth = primaryMinWidth
        self.primary = primary()
        self.toggles = toggles()
    }

    private var stacked: Bool {
        width > 0 && width < primaryMinWidth + spacing + togglesWidth
    }

    private var primaryWidth: CGFloat {
        stacked ? width : max(0, width - spacing - togglesWidth)
    }

    var body: some View {
        Group {
            if width <= 0 || togglesWidth <= 0 {
                HStack(alignment: .center, spacing: spacing) {
                    primary
                    toggles
                }
            } else if stacked {
                VStack(alignment: .leading, spacing: spacing) {
                    primary
                        .frame(width: primaryWidth, alignment: .leading)
                    toggles
                        .frame(width: width, alignment: .trailing)
                }
            } else {
                HStack(alignment: .center, spacing: spacing) {
                    primary
                        .frame(width: primaryWidth, alignment: .leading)
                    toggles
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            GeometryReader { geo in
                Color.clear.preference(key: KeyBarRowWidthKey.self, value: geo.size.width)
            }
        )
        .overlay(alignment: .topLeading) {
            // Invisible ideal-size copy only used to measure the toggle cluster.
            toggles
                .fixedSize()
                .hidden()
                .background(
                    GeometryReader { geo in
                        Color.clear.preference(key: KeyBarTogglesWidthKey.self, value: geo.size.width)
                    }
                )
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
        .onPreferenceChange(KeyBarRowWidthKey.self) { value in
            if abs(value - width) > 0.5 { width = value }
        }
        .onPreferenceChange(KeyBarTogglesWidthKey.self) { value in
            if abs(value - togglesWidth) > 0.5 { togglesWidth = value }
        }
    }
}
