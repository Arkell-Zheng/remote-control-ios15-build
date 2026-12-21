import SwiftUI

/// Monitor selection and lifecycle commands shared by fullscreen and the hub. A Mac host has
/// no virtual displays: it gets monitor switching and its privacy screen only.
struct SessionMonitorSection: View {
    @ObservedObject var model: AppModel
    var onSelect: () -> Void = {}
    let onCreate: () -> Void

    @State private var pendingRemoval: MonitorInfo?

    private var activeDpiMonitor: MonitorInfo? {
        model.monitors.first { $0.index == model.currentMonitor && $0.supportsDpiScaling }
    }

    var body: some View {
        if !model.hostMac || !model.monitors.isEmpty || model.vdisplayError != nil {
            Section("显示器") {
                ForEach(model.monitors) { monitor in
                    HStack {
                        Button {
                            model.selectMonitor(monitor.index)
                            onSelect()
                        } label: {
                            VStack(alignment: .leading) {
                                Label(monitor.title, systemImage: monitor.isVirtual ? "display.2" : "display")
                                Text(monitor.detail)
                                    .font(.footnote)
                                    .foregroundStyle(.secondary)
                            }
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.borderless)
                        .accessibilityAddTraits(monitor.index == model.currentMonitor ? .isSelected : [])
                        if monitor.index == model.currentMonitor {
                            Image(systemName: "checkmark").accessibilityHidden(true)
                        }
                        if !model.hostMac && monitor.isVirtual && !monitor.displayID.isEmpty {
                            Button(role: .destructive) { pendingRemoval = monitor } label: {
                                Label("关闭 \(monitor.title)", systemImage: "xmark.circle")
                                    .labelStyle(.iconOnly)
                                    .frame(minWidth: Theme.Size.hit, minHeight: Theme.Size.hit)
                            }
                            .buttonStyle(.borderless)
                        }
                    }
                }
                if !model.hostMac {
                    Button(action: onCreate) {
                        Label("新建虚拟屏", systemImage: "plus.rectangle")
                    }
                    .disabled(!model.canOpenVirtualDisplay)
                    if model.virtualDisplayCount >= AppModel.maxVirtualDisplays {
                        Text("已达到 \(AppModel.maxVirtualDisplays) 块虚拟屏的上限")
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }
                }
                if let error = model.vdisplayError {
                    Text(error).font(.footnote).foregroundStyle(.red)
                }
            }
        }
        if let dpiMonitor = activeDpiMonitor {
            dpiScalingSection(for: dpiMonitor)
        }
        Section {
            Button(action: model.togglePrivacyScreen) {
                HStack {
                    Label(
                        model.privacyScreen
                            ? model.tr("关闭隐私屏（恢复电脑物理屏幕）", "Turn Off Privacy Screen")
                            : model.tr("开启隐私屏（隐藏电脑物理屏幕）", "Turn On Privacy Screen"),
                        systemImage: model.privacyScreen ? "eye.slash.fill" : "eye.slash"
                    )
                    Spacer()
                    if model.pendingPrivacy != nil {
                        ProgressView()
                    } else if model.privacyScreen {
                        Text(model.tr("已开启", "On"))
                            .font(.footnote.weight(.semibold))
                            .foregroundStyle(Color.accentColor)
                    }
                }
            }
            .disabled(
                model.pendingPrivacy != nil
                    || (model.hostMac ? !model.canTogglePrivacy : (!model.canTogglePrivacy && model.vdriverStatus == .installed))
            )

            Toggle(
                isOn: Binding(
                    get: { model.vdisplayPreferences.autoPrivacy },
                    set: { model.setAutoPrivacy($0) }
                )
            ) {
                Label(model.tr("连接时自动开启隐私屏", "Auto-Enable Privacy Screen on Connect"), systemImage: "lock.display")
            }

            Toggle(
                isOn: Binding(
                    get: { model.privacyScreen || model.vdisplayPreferences.lockOnDisconnect },
                    set: { model.setLockOnDisconnect($0) }
                )
            ) {
                Label(model.tr("断开连接时自动锁屏", "Lock on Disconnect"), systemImage: "lock.fill")
            }
            .disabled(model.privacyScreen || model.phase != .connected)

            if model.remoteLocked && model.remoteCanUnlock {
                Button(action: model.triggerManualUnlock) {
                    HStack {
                        Label(model.tr("解锁电脑", "Unlock Computer"), systemImage: "lock.open.fill")
                        Spacer()
                        if !model.hasActiveUnlockCredential {
                            Text(model.tr("未配置凭据", "Not Set"))
                                .font(.footnote)
                                .foregroundStyle(.secondary)
                        }
                    }
                }
            }
        } header: {
            Text(model.tr("隐私与安全", "Privacy & Security"))
        } footer: {
            Text(privacyNotice)
        }
        .confirmationDialog("关闭虚拟屏", isPresented: Binding(get: { pendingRemoval != nil }, set: { if !$0 { pendingRemoval = nil } }), titleVisibility: .visible, presenting: pendingRemoval) { monitor in
            Button("关闭 \(monitor.title)", role: .destructive) {
                if let current = model.monitors.first(where: { $0.displayID == monitor.displayID && $0.kind == monitor.kind }) {
                    model.closeVirtualDisplay(current)
                }
            }
            Button("取消", role: .cancel) {}
        } message: { monitor in
            Text(monitor.kind == .persistent ? "关闭常驻虚拟屏会同时删除电脑上保存的显示器配置。" : "该虚拟屏将从电脑上移除。")
        }
    }

    private var privacyNotice: String {
        if model.hostMac {
            return model.tr(
                "开启后遮住 Mac 的所有屏幕并停用本机键鼠；断开后先锁屏再撤下遮挡。",
                "Covers all Mac screens and blocks local input; locks before uncovering on disconnect."
            )
        }
        if !model.privacyScreen && model.vdriverStatus != .installed {
            return model.tr(
                "启用隐私屏需要先在电脑上安装虚拟显示驱动。隐私屏开启时会自动启用断开锁屏。",
                "Privacy Screen requires the virtual display driver on the host. Lock on Disconnect is always active while Privacy Screen is on."
            )
        }
        return model.tr(
            "开启隐私屏后将隐藏电脑物理屏幕，并在断开连接时自动锁屏。",
            "Privacy Screen hides physical host displays and forces Lock on Disconnect while active."
        )
    }

    private func dpiScalingSection(for monitor: MonitorInfo) -> some View {
        Section {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: Theme.Spacing.xs) {
                    dpiChip(
                        title: model.tr("恢复默认", "Reset Default"),
                        selected: false
                    ) {
                        model.setMonitorDpi(monitorId: monitor.displayID, dpiPercent: 0)
                    }
                    ForEach(monitor.dpiSteps, id: \.self) { step in
                        dpiChip(
                            title: "\(step)%",
                            selected: monitor.dpiPercent == step
                        ) {
                            model.setMonitorDpi(monitorId: monitor.displayID, dpiPercent: step)
                        }
                    }
                }
                .padding(.vertical, 2)
            }
            Toggle(
                isOn: Binding(
                    get: { model.vdisplayPreferences.rememberMonitorDpi },
                    set: { model.setRememberMonitorDpi($0) }
                )
            ) {
                Label(model.tr("记住缩放比例", "Remember Scaling"), systemImage: "textformat.size")
            }
        } header: {
            HStack {
                Text(model.tr("显示缩放", "Display Scale"))
                if let label = monitor.scaleLabel {
                    Spacer()
                    Text(label)
                        .font(.footnote)
                        .foregroundStyle(.secondary)
                }
            }
        }
    }

    private func dpiChip(title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.caption.weight(.medium))
                .foregroundStyle(selected ? Color.white : Color.primary)
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(
                    Capsule()
                        .fill(selected ? Color.accentColor : Color.secondary.opacity(0.14))
                )
        }
        .buttonStyle(.plain)
        .disabled(model.phase != .connected)
    }
}
