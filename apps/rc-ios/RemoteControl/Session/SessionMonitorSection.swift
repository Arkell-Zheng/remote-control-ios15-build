import SwiftUI

/// Monitor selection and lifecycle commands shared by fullscreen and the hub. A Mac host has
/// no virtual displays: it gets monitor switching and its privacy screen only.
struct SessionMonitorSection: View {
    @ObservedObject var model: AppModel
    var onSelect: () -> Void = {}
    let onCreate: () -> Void

    @State private var pendingRemoval: MonitorInfo?
    @State private var showPrivacyDriverHint = false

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
        if let record = model.shortcutCatalog.computers.first(where: { $0.host == model.activeDevice?.id }) {
            shortcutSection(for: record)
        }
        Section {
            Button(action: model.togglePrivacyScreen) {
                HStack(spacing: Theme.Spacing.m) {
                    Image(systemName: model.privacyScreen ? (model.privacyPhysical ? "power" : "eye.slash.fill") : "eye.slash")
                        .font(.body.weight(.semibold))
                        .foregroundStyle(model.privacyScreen ? Color.accentColor : .secondary)
                        .frame(width: 30, height: 30)
                        .background(
                            (model.privacyScreen ? Color.accentColor.opacity(0.14) : Color.primary.opacity(0.06)),
                            in: RoundedRectangle(cornerRadius: 8, style: .continuous)
                        )
                    VStack(alignment: .leading, spacing: 2) {
                        Text(
                            model.privacyScreen
                                ? model.tr("关闭隐私屏", "Turn Off Privacy Screen")
                                : model.tr("开启隐私屏", "Turn On Privacy Screen")
                        )
                        .foregroundStyle(.primary)
                        Text(privacyToggleSubtitle)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: Theme.Spacing.xs)
                    if model.pendingPrivacy != nil {
                        ProgressView()
                    } else if model.privacyScreen {
                        Text(
                            model.privacyPhysical
                                ? model.tr("物理熄屏中", "Physical Off")
                                : model.tr("黑屏遮罩中", "Overlay On")
                        )
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(Color.accentColor)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(Color.accentColor.opacity(0.14), in: Capsule())
                    }
                }
            }
            .disabled(model.pendingPrivacy != nil || !model.canTogglePrivacy)

            if !model.hostMac {
                VStack(alignment: .leading, spacing: Theme.Spacing.s) {
                    HStack(spacing: Theme.Spacing.xs) {
                        Text(model.tr("隐私方式", "Privacy Mode"))
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(.primary)
                        Spacer(minLength: Theme.Spacing.xs)
                        if model.privacyScreen {
                            Label(model.tr("关闭隐私屏后可切换", "Turn off to switch"), systemImage: "lock.fill")
                                .font(.caption2.weight(.medium))
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(Color.primary.opacity(0.07), in: Capsule())
                        }
                    }

                    PrivacyModeSegmentedControl(
                        isOverlay: displayedPrivacyOverlay,
                        disabled: !model.privacyAllowed || model.privacyScreen || model.pendingPrivacy != nil,
                        overlayTitle: model.tr("黑屏遮罩", "Black Overlay"),
                        physicalTitle: model.tr("物理熄屏", "Physical Off"),
                        onSelect: { overlay in
                            if !overlay && !model.vdisplayPreferences.canSelectPhysicalPrivacy(driver: model.vdriverStatus) {
                                showPrivacyDriverHint = true
                                return
                            }
                            playFeedbackHaptic(level: model.feedbackPrefs.uiHaptic, style: .light)
                            model.setPrivacyOverlay(overlay)
                        }
                    )

                    Text(privacyModeExplanation)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
                .padding(.vertical, 4)
            }

            Toggle(
                isOn: Binding(
                    get: { model.vdisplayPreferences.autoPrivacy },
                    set: { model.setAutoPrivacy($0) }
                )
            ) {
                Label(model.tr("连接时自动开启隐私屏", "Auto-Enable Privacy Screen on Connect"), systemImage: "lock.display")
            }
            .disabled(!model.privacyAllowed || (!model.vdisplayPreferences.autoPrivacy &&
                !model.vdisplayPreferences.canEnableAutoPrivacy(hostMac: model.hostMac, driver: model.vdriverStatus)))

            Toggle(
                isOn: Binding(
                    get: { model.privacyScreen || model.vdisplayPreferences.lockOnDisconnect },
                    set: { model.setLockOnDisconnect($0) }
                )
            ) {
                Label(model.tr("断开连接时自动锁屏", "Lock on Disconnect"), systemImage: "lock.fill")
            }
            .disabled(!model.privacyAllowed || model.privacyScreen || model.phase != .connected)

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
            Text(privacySectionFooter)
        }
        .alert(model.tr("物理熄屏需要虚拟显示驱动", "Physical Screen-Off Requires a Driver"), isPresented: $showPrivacyDriverHint) {
            Button(model.tr("好", "OK"), role: .cancel) {}
        } message: {
            Text(model.tr("请先在电脑上安装虚拟显示驱动，或继续使用黑屏遮罩。已保留自动隐私设置。",
                          "Install the virtual display driver on the computer or keep using Black Overlay. Auto-privacy has not changed."))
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

    private func shortcutSection(for record: ShortcutComputerRecord) -> some View {
        let available = model.monitors.filter { ShortcutWorkspace.monitor($0.displayID, in: model.monitors) != nil }
        return Section {
            Picker(model.tr("快捷入口默认显示器", "Shortcut Display"), selection: Binding(
                get: { record.defaultDisplay ?? "" },
                set: { model.setShortcutDefault($0.isEmpty ? nil : $0) }
            )) {
                Text(model.tr("跟随电脑主屏", "Host Primary Display")).tag("")
                if let id = record.defaultDisplay, !available.contains(where: { $0.displayID == id }) {
                    Text(model.tr("上次选择的显示器（不可用）", "Previous Display (Unavailable)")).tag(id)
                }
                ForEach(available) { monitor in
                    Text(monitor.title).tag(monitor.displayID)
                }
            }
        } footer: {
            Text(model.tr("供 Siri、聚焦搜索与快捷指令打开电脑时使用，不会切换当前画面。",
                          "Used when opening this computer from Siri, Spotlight or Shortcuts. This does not switch the current display."))
        }
    }

    private var displayedPrivacyOverlay: Bool {
        model.privacyScreen ? !model.privacyPhysical : model.vdisplayPreferences.privacyOverlay
    }

    private var needsVirtualDriverForPrivacy: Bool {
        !model.hostMac && !model.privacyScreen && !model.vdisplayPreferences.privacyOverlay && model.vdriverStatus != .installed
    }

    private var privacyToggleSubtitle: String {
        if !model.privacyAllowed && !model.privacyScreen {
            return model.tr("当前会话没有隐私控制权限", "Privacy controls are unavailable for this session")
        }
        if model.privacyScreen {
            return model.privacyPhysical
                ? model.tr("点击恢复电脑物理屏幕", "Tap to restore host physical displays")
                : model.tr("点击撤下电脑黑屏遮罩", "Tap to remove host black overlay")
        }
        if model.hostMac {
            return model.tr("隐藏 Mac 屏幕并停用本机键鼠", "Hide Mac displays and block local input")
        }
        return model.vdisplayPreferences.privacyOverlay
            ? model.tr("以黑屏遮罩隐藏电脑屏幕", "Hide host screen with a black overlay")
            : model.tr("以物理熄屏关闭电脑显示器", "Power off host physical monitors")
    }

    private var privacyModeExplanation: String {
        if model.privacyScreen {
            return model.privacyPhysical
                ? model.tr("当前生效：物理熄屏，已关闭电脑物理显示器信号。", "Active: Physical screen off (host physical monitors powered off).")
                : model.tr("当前生效：黑屏遮罩，全屏遮盖且保留原显示器布局。", "Active: Black overlay (covers screens while keeping display layout).")
        }
        if displayedPrivacyOverlay {
            return model.tr("全屏黑色遮罩覆盖，不改变显示器排列，切换更快。", "Full-screen black overlay; faster and keeps your monitor layout.")
        }
        return model.tr("关闭电脑物理显示器信号，彻底熄屏且更隐蔽（需虚拟显示驱动）。", "Powers off physical monitor output for deeper privacy (requires virtual display driver).")
    }

    private var privacySectionFooter: String {
        if model.hostMac {
            return model.tr(
                "开启后隐藏 Mac 屏幕并停用本机键盘和鼠标，你仍可照常远程操作；断开连接后 Mac 会先锁屏，再恢复显示。",
                "Hides the Mac's displays and blocks local input while you keep control. On disconnect, the Mac locks before restoring displays."
            )
        }
        if needsVirtualDriverForPrivacy {
            return model.tr(
                "物理熄屏需要先在电脑上安装虚拟显示驱动（点击上方开关可打开驱动安装页），或切换为「黑屏遮罩」直接使用。",
                "Physical screen-off requires the virtual display driver on the host (tap above to install), or switch to Black Overlay."
            )
        }
        return model.tr(
            "开启隐私屏后，断开连接时电脑会自动锁屏，再恢复显示。",
            "While Privacy Screen is on, the computer locks before restoring its displays on disconnect."
        )
    }
}

private struct PrivacyModeSegmentedControl: View {
    let isOverlay: Bool
    let disabled: Bool
    let overlayTitle: String
    let physicalTitle: String
    let onSelect: (Bool) -> Void

    @Namespace private var thumbNamespace
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        HStack(spacing: 3) {
            segment(title: overlayTitle, systemImage: "eye.slash", selected: isOverlay) {
                if !isOverlay { onSelect(true) }
            }
            segment(title: physicalTitle, systemImage: "power", selected: !isOverlay) {
                if isOverlay { onSelect(false) }
            }
        }
        .padding(3)
        .background(Color.primary.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .opacity(disabled ? 0.58 : 1)
        .disabled(disabled)
        .animation(reduceMotion ? nil : Theme.Motion.quick, value: isOverlay)
    }

    private func segment(title: String, systemImage: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(title, systemImage: systemImage)
                .font(.subheadline.weight(selected ? .semibold : .medium))
                .lineLimit(1)
                .minimumScaleFactor(0.85)
                .foregroundStyle(selected ? Color.accentColor : .secondary)
                .frame(maxWidth: .infinity, minHeight: Theme.Size.hit)
                .background {
                    if selected {
                        RoundedRectangle(cornerRadius: 9, style: .continuous)
                            .fill(Theme.Colors.surface)
                            .overlay {
                                RoundedRectangle(cornerRadius: 9, style: .continuous)
                                    .strokeBorder(Color.accentColor.opacity(0.32), lineWidth: 0.75)
                            }
                            .shadow(color: .black.opacity(0.08), radius: 2, y: 1)
                            .matchedGeometryEffect(id: "privacyModeThumb", in: thumbNamespace)
                    }
                }
                .contentShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
