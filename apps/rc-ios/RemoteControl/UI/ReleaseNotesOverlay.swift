import SwiftUI

/// Restrained release notes card shown after an upgrade, from Settings → About, or when
/// inspecting a newly detected GitHub release. Tap outside or the top-right × button to dismiss.
struct ReleaseNotesOverlay: View {
    let payload: ReleaseNotesPayload?
    let isEnglish: Bool
    let onDismiss: () -> Void

    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.openURL) private var openURL

    var body: some View {
        ZStack {
            if let current = payload {
                Color.black
                    .opacity(colorScheme == .dark ? 0.52 : 0.30)
                    .ignoresSafeArea()
                    .contentShape(Rectangle())
                    .onTapGesture(perform: onDismiss)
                    .transition(.opacity)

                card(for: current)
                    .padding(.horizontal, Theme.Spacing.xl)
                    .padding(.vertical, Theme.Spacing.xl)
                    .accessibilityAddTraits(.isModal)
                    .transition(
                        reduceMotion
                            ? .opacity
                            : .opacity.combined(with: .scale(scale: 0.95))
                    )
            }
        }
        .animation(reduceMotion ? nil : Theme.Motion.quick, value: payload)
    }

    private func card(for current: ReleaseNotesPayload) -> some View {
        let shape = RoundedRectangle(cornerRadius: Theme.Radius.card, style: .continuous)
        let borderColor = Color.primary.opacity(colorScheme == .dark ? 0.16 : 0.10)

        return VStack(alignment: .leading, spacing: 0) {
            HStack(alignment: .center, spacing: Theme.Spacing.m) {
                Text(title(for: current))
                    .font(.headline)
                    .foregroundStyle(.primary)
                    .lineLimit(2)
                Spacer(minLength: 0)
                Button(action: onDismiss) {
                    Image(systemName: "xmark")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(.secondary)
                        .frame(width: 28, height: 28)
                        .background(Color.primary.opacity(colorScheme == .dark ? 0.12 : 0.08), in: Circle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(isEnglish ? "Close" : "关闭")
            }
            .padding(.leading, Theme.Spacing.l)
            .padding(.trailing, Theme.Spacing.m)
            .padding(.top, Theme.Spacing.m)
            .padding(.bottom, Theme.Spacing.m)

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: Theme.Spacing.m) {
                    ForEach(Array(current.items.enumerated()), id: \.offset) { _, line in
                        HStack(alignment: .top, spacing: Theme.Spacing.s) {
                            Circle()
                                .fill(Color.secondary.opacity(0.65))
                                .frame(width: 5, height: 5)
                                .padding(.top, 7)
                            Text(line)
                                .font(.subheadline)
                                .foregroundStyle(.primary)
                                .fixedSize(horizontal: false, vertical: true)
                                .frame(maxWidth: .infinity, alignment: .leading)
                        }
                    }
                }
                .padding(.horizontal, Theme.Spacing.l)
                .padding(.vertical, Theme.Spacing.m)
            }
            .frame(maxHeight: 300)

            if case .availableUpdate(let url) = current.mode {
                Divider()
                HStack(spacing: Theme.Spacing.s) {
                    Spacer(minLength: 0)
                    Button(isEnglish ? "Later" : "稍后", action: onDismiss)
                        .buttonStyle(.bordered)
                    Button(isEnglish ? "Download" : "前往下载") {
                        openURL(url)
                        onDismiss()
                    }
                    .buttonStyle(.borderedProminent)
                }
                .padding(.horizontal, Theme.Spacing.l)
                .padding(.vertical, Theme.Spacing.m)
            }
        }
        .frame(maxWidth: 380)
        .background(.regularMaterial, in: shape)
        .overlay(shape.strokeBorder(borderColor, lineWidth: 0.75))
        .shadow(color: .black.opacity(colorScheme == .dark ? 0.45 : 0.16), radius: 20, y: 10)
    }

    private func title(for current: ReleaseNotesPayload) -> String {
        switch current.mode {
        case .postUpdate:
            return isEnglish ? "Updated to v\(current.version)" : "已更新至 v\(current.version)"
        case .current:
            return isEnglish ? "What’s in v\(current.version)" : "v\(current.version) 更新日志"
        case .availableUpdate:
            return isEnglish ? "New Version v\(current.version)" : "新版本 v\(current.version)"
        }
    }
}
