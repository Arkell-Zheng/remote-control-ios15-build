import SwiftUI

/// Monitor selection and lifecycle commands shared by fullscreen and the hub.
struct SessionMonitorSection: View {
    @ObservedObject var model: AppModel
    var onSelect: () -> Void = {}
    let onCreate: () -> Void

    @State private var pendingRemoval: MonitorInfo?

    var body: some View {
        if !model.hostMac || model.vdriverStatus == .installed || !model.monitors.isEmpty || model.vdisplayError != nil {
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
                        if monitor.isVirtual && !monitor.displayID.isEmpty {
                            Button(role: .destructive) { pendingRemoval = monitor } label: {
                                Label("关闭 \(monitor.title)", systemImage: "xmark.circle")
                                    .labelStyle(.iconOnly)
                                    .frame(minWidth: Theme.Size.hit, minHeight: Theme.Size.hit)
                            }
                            .buttonStyle(.borderless)
                        }
                    }
                }
                if !model.hostMac || model.vdriverStatus == .installed {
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
        } header: {
            Text(model.tr("隐私屏", "Privacy Screen"))
        } footer: {
            if model.hostMac {
                Text(model.tr(
                    "开启后遮住 Mac 的所有屏幕并停用它本机的键盘和鼠标，你仍可照常远程操作；断开连接后 Mac 会先锁屏，再撤下遮挡。",
                    "Covers all of the Mac's screens and blocks its own keyboard and mouse while you keep control. After you disconnect, the Mac locks before the cover is removed."
                ))
            } else {
                Text(
                    !model.privacyScreen && model.vdriverStatus != .installed
                        ? model.tr("启用隐私屏需要先在电脑上安装虚拟显示驱动（点击上方按钮可打开驱动安装页）。", "Requires the virtual display driver on the host computer.")
                        : model.tr("开启后将关闭电脑的物理显示器画面，仅在本设备显示，断开连接后自动恢复。", "Blanks the host's physical monitors while connected and restores them on disconnect.")
                )
            }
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
}
