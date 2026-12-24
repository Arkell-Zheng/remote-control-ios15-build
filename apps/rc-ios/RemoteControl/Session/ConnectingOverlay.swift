import SwiftUI

/// Status card shown until the first frame arrives: connecting, waiting for consent, paused,
/// disconnected or failed. When the stream already had a frame, the video behind is dimmed.
struct ConnectingOverlay: View {
    @ObservedObject var model: AppModel
    @Environment(\.dynamicTypeSize) private var dynamicTypeSize

    /// Diameter of the state icon's circle.
    private static let iconSize: CGFloat = 56
    /// Widest the card gets.
    private static let cardMaxWidth: CGFloat = 380

    var body: some View {
        ZStack {
            // Keep the last frame visible while paused, but block touches to the changed desktop.
            Color.black.opacity(model.hasFirstFrame ? 0.35 : 0.001)
                .ignoresSafeArea()
                .contentShape(Rectangle())
                .accessibilityHidden(true)

            // Scroll only when the card does not fit (landscape iPhone, large Dynamic Type).
            if #available(iOS 16.0, *) {
                ViewThatFits(in: .vertical) {
                    card
                        .padding(Theme.Spacing.xxl)
                    ScrollView {
                        card
                            .padding(Theme.Spacing.xxl)
                    }
                    .scrollIndicators(.hidden)
                }
            } else {
                GeometryReader { geo in
                    ScrollView(showsIndicators: false) {
                        card
                            .padding(Theme.Spacing.xxl)
                            .frame(minWidth: geo.size.width, minHeight: geo.size.height, alignment: .center)
                    }
                }
            }
        }
    }

    private var card: some View {
        VStack(spacing: Theme.Spacing.l) {
            statusIcon

            VStack(spacing: Theme.Spacing.xs) {
                Text(title)
                    .font(.title3.bold())
                    .multilineTextAlignment(.center)

                if let device = model.activeDevice {
                    Label(device.displayName, systemImage: device.symbolName)
                        .font(.subheadline)
                        .lineLimit(1)
                }

                if !detail.isEmpty {
                    Text(detail)
                        .font(.subheadline)
                        .multilineTextAlignment(.center)
                }
            }
            .foregroundStyle(.primary)

            actions
        }
        .padding(Theme.Spacing.xl)
        .frame(maxWidth: Self.cardMaxWidth)
        .floatingGlass(in: RoundedRectangle(cornerRadius: Theme.Radius.panel, style: .continuous))
        .glassMaterializeTransition()
        .accessibilityElement(children: .contain)
    }

    @ViewBuilder
    private var statusIcon: some View {
        switch model.phase {
        case .error, .disconnected:
            stateSymbol("exclamationmark.triangle.fill", color: .orange)
        case .waitingConsent:
            stateSymbol("hand.raised.fill", color: .yellow)
        case .connected where model.hasBlockingHint:
            switch model.hintCode {
            case AppModel.rdpHintCode:
                stateSymbol("display.trianglebadge.exclamationmark", color: .orange)
            case AppModel.lockedHintCode:
                stateSymbol("lock.fill", color: .orange)
            case AppModel.uacHintCode:
                stateSymbol("shield.lefthalf.filled", color: .orange)
            default:
                stateSymbol("exclamationmark.triangle.fill", color: .orange)
            }
        default:
            ProgressView()
                .controlSize(.large)
                .tint(.primary)
                .frame(width: Self.iconSize, height: Self.iconSize)
                .background(Theme.Colors.onGlassFill, in: Circle())
        }
    }

    /// A state symbol in a circle filled with a faint wash of the same colour.
    private func stateSymbol(_ name: String, color: Color) -> some View {
        Image(systemName: name)
            .font(.title2)
            .foregroundStyle(color)
            .frame(width: Self.iconSize, height: Self.iconSize)
            .background(color.opacity(0.2), in: Circle())
            .accessibilityHidden(true)
    }

    /// Filled buttons, not glass, because they sit on the glass card.
    /// Side by side when they fit, stacked at large text sizes.
    @ViewBuilder private var actions: some View {
        if #available(iOS 16.0, *) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Theme.Spacing.m) { actionButtons }
                VStack(spacing: Theme.Spacing.s) { actionButtons }
            }
            .controlSize(.large)
            .padding(.top, Theme.Spacing.xxs)
        } else {
            Group {
                if dynamicTypeSize.isAccessibilitySize {
                    VStack(spacing: Theme.Spacing.s) { actionButtons }
                } else {
                    HStack(spacing: Theme.Spacing.m) { actionButtons }
                }
            }
            .controlSize(.large)
            .padding(.top, Theme.Spacing.xxs)
        }
    }

    @ViewBuilder
    private var actionButtons: some View {
        if isFailure {
            // Bold label: white on the accent fill needs the weight to stay readable.
            Button(action: reconnect) {
                Text(model.tr("重新连接", "Reconnect")).bold()
            }
            .buttonStyle(.borderedProminent)
        }
        switch model.phase {
        case .connecting, .waitingConsent:
            Button(model.tr("取消连接", "Cancel"), action: disconnect)
                .buttonStyle(.bordered)
                .tint(.primary)
        case .error, .disconnected:
            Button(model.tr("返回电脑列表", "Back to Computers"), action: disconnect)
                .buttonStyle(.bordered)
                .tint(.primary)
        case .paused, .connected:
            if model.canCancelDisplaySwitch {
                Button(model.tr("取消切换显示器", "Cancel Display Switch"), action: disconnect)
                    .buttonStyle(.bordered)
                    .tint(.primary)
            } else if model.phase == .connected && model.hintCode == AppModel.lockedHintCode {
                if model.remoteLocked && model.remoteCanUnlock {
                    if model.hasActiveUnlockCredential {
                        Button(action: model.triggerManualUnlock) {
                            Text(model.tr("解锁电脑", "Unlock Computer")).bold()
                        }
                        .buttonStyle(.borderedProminent)
                    } else {
                        Button(action: model.triggerManualUnlock) {
                            Text(model.tr("解锁电脑（未配置）", "Unlock (Not Set)"))
                        }
                        .buttonStyle(.bordered)
                        .tint(.orange)
                    }
                }
                Button(model.tr("返回桌面预览", "Back to Preview"), action: returnToHub)
                    .buttonStyle(.bordered)
                    .tint(.primary)
            } else {
                Button(model.tr("返回桌面预览", "Back to Preview"), action: returnToHub)
                    .buttonStyle(.bordered)
                    .tint(.primary)
            }
        case .idle:
            EmptyView()
        }
    }

    // MARK: - State

    private var isFailure: Bool {
        model.phase == .error || model.phase == .disconnected
    }

    private var title: String {
        switch model.phase {
        case .waitingConsent: return model.tr("等待电脑允许…", "Waiting for approval…")
        case .connected:
            switch model.hintCode {
            case AppModel.rdpHintCode: return model.tr("远程桌面 (RDP) 占用中", "Remote Desktop (RDP) active")
            case AppModel.lockedHintCode: return model.tr("已锁屏或正在屏保", "Locked or screensaver")
            case AppModel.uacHintCode: return model.tr("等待电脑端权限确认", "Waiting for UAC confirmation")
            case 0, AppModel.elevatedHintCode: return model.tr("正在接收画面…", "Receiving video…")
            default: return model.tr("画面暂时不可用", "Screen temporarily unavailable")
            }
        case .paused: return model.tr("画面已暂停", "Video paused")
        case .disconnected: return model.tr("连接已断开", "Disconnected")
        case .error: return model.tr("连接失败", "Connection failed")
        default: return model.sessionMessage.isEmpty ? model.tr("正在连接…", "Connecting…") : model.sessionMessage
        }
    }

    private var detail: String {
        switch model.phase {
        case .waitingConsent: return model.tr("请在电脑上点「允许」", "Click Allow on the computer")
        case .connecting: return model.hasBlockingHint ? model.hintMessage : ""
        case .idle: return ""
        default:
            if model.hasBlockingHint && !model.hintMessage.isEmpty && model.phase == .connected { return model.hintMessage }
            return model.phase == .connected ? "" : model.sessionMessage
        }
    }

    // MARK: - Actions

    private func reconnect() {
        model.reconnect()
    }

    private func disconnect() {
        model.disconnect()
    }

    private func returnToHub() {
        model.returnToHub()
    }
}
