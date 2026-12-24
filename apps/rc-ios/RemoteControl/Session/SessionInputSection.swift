import SwiftUI

struct SessionInputSection: View {
    @ObservedObject var model: AppModel
    @ObservedObject var gamepads: GamepadController
    @State private var installToken: UInt64?

    var body: some View {
        Section {
            Toggle(isOn: Binding(
                get: { model.touchMode == .native },
                set: { model.setTouchMode($0 ? .native : model.defaultTouchMode) }
            )) {
                Label(model.tr("原生多点触控", "Native Multi-Touch"), systemImage: "hand.draw")
            }
            .disabled(!model.touchCapable || !model.canSendSessionInput)
        } footer: {
            Text(model.touchCapable
                ? model.tr("最多直传 10 个触点。缩放和多指手势交给电脑处理，请用工具栏打开键盘。", "Forward up to 10 fingers. Pinch and multi-finger gestures go to the computer. Open the keyboard from the toolbar.")
                : model.tr("当前主机或会话不支持原生触控，仍可使用直触和触控板。", "Native touch is unavailable in this session. Direct touch and trackpad still work."))
        }
        if !model.hostMac {
            Section {
                Toggle(isOn: $model.gamepadEnabled) {
                    Label(model.tr("转发外接手柄", "Forward Controllers"), systemImage: "gamecontroller")
                }
                ForEach(gamepads.names, id: \.self) { name in Text(name) }
                Toggle(model.tr("手柄震动", "Controller Rumble"), isOn: $model.gamepadRumbleEnabled)
                    .disabled(!model.gamepadEnabled)
                LabeledContentCompat {
                    Text(status).foregroundStyle(.secondary)
                } label: {
                    Text("ViGEmBus")
                }
                if model.gamepadDriver == .installing { ProgressView() }
                if !model.gamepadDriverError.isEmpty {
                    Text(model.gamepadDriverError).font(.footnote).foregroundStyle(.secondary)
                }
                if model.gamepadDriver.canInstall {
                    Button(model.tr("在电脑上安装手柄驱动…", "Install Controller Driver on PC…")) {
                        installToken = model.sessionGeneration
                    }
                    .confirmationDialog(model.tr("在当前电脑上安装 ViGEmBus？", "Install ViGEmBus on this PC?"),
                        isPresented: Binding(get: { installToken != nil }, set: { if !$0 { installToken = nil } }),
                        titleVisibility: .visible, presenting: installToken) { token in
                        Button(model.tr("安装", "Install")) { model.installGamepadDriver(for: token) }
                        Button(model.tr("取消", "Cancel"), role: .cancel) {}
                    } message: { _ in
                        Text(model.tr("Windows 可能请求管理员确认。此操作不会在本机安装驱动。", "Windows may request administrator approval. No driver will be installed on this device."))
                    }
                }
            } header: {
                Text(model.tr("外接手柄", "Game Controllers"))
            } footer: {
                Text(model.tr("最多支持 4 个蓝牙或 USB 手柄。关闭此面板后开始转发，震动取决于手柄支持。", "Up to four Bluetooth or USB controllers. Forwarding resumes when this sheet closes. Rumble requires compatible hardware."))
            }
        }
    }

    private var status: String {
        switch model.gamepadDriver {
        case .unknown: return model.tr("主机未报告", "Not reported")
        case .missing: return model.tr("未安装", "Not installed")
        case .installing: return model.tr("安装中", "Installing")
        case .installed: return model.tr("已安装", "Installed")
        case .failed: return model.tr("安装失败", "Install failed")
        }
    }
}
