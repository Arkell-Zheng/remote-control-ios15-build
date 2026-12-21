import SwiftUI

/// A headless host is connected; give the user a way to install its driver (Windows) or create a virtual display.
struct NoDisplayHintContent: View {
    @ObservedObject var model: AppModel

    var body: some View {
        VStack(spacing: 8) {
            if model.hostMac && model.vdriverStatus != .installed {
                Text("对方的 Mac 没有可用显示器")
                if model.vdriverStatus == .failed && !model.vdriverError.isEmpty {
                    Text(model.vdriverError)
                        .foregroundStyle(.white.opacity(0.7))
                } else {
                    Text("打开 MacBook 的屏幕或接上显示器后，画面会自动恢复")
                        .foregroundStyle(.white.opacity(0.7))
                }
            } else {
                switch model.vdriverStatus {
                case .notInstalled:
                    Text("对方没有可用显示器，且未安装虚拟屏驱动")
                    driverButton("远程安装")
                case .installing:
                    ProgressView().tint(.white)
                    Text("正在对方电脑上安装虚拟屏驱动…")
                case .failed:
                    Text(model.vdriverError.isEmpty ? "虚拟屏驱动安装失败" : "安装失败：\(model.vdriverError)")
                    driverButton("重试安装")
                case .installed:
                    Text("对方没有可用显示器")
                    Button("新建虚拟屏", action: model.openCreateVirtualDisplay)
                        .glassButtonStyle(prominent: true)
                        .disabled(!model.canOpenVirtualDisplay)
                }
            }
            if let error = model.vdisplayError {
                Text(error).foregroundStyle(.orange)
            }
        }
        .font(.footnote)
        .foregroundStyle(.white)
        .multilineTextAlignment(.center)
        .environment(\.colorScheme, .dark)
    }

    private func driverButton(_ title: LocalizedStringKey) -> some View {
        Button(title, action: model.installVirtualDisplayDriver)
            .glassButtonStyle(prominent: true)
            .disabled(!model.canOpenVirtualDisplay)
    }
}
