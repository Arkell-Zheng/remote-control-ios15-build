import SwiftUI
import UIKit

/// Built-in EasyTier mesh room settings (compiled into the app; no plugin download/install UI).
struct EasyTierSettingsSection: View {
    @ObservedObject var model: AppModel
    @State private var roomName = ""
    @State private var roomSecret = ""
    @State private var showSecret = false
    @State private var peers: [String] = EasyTierPublicPeer.defaultURLs
    @State private var feedback: Feedback?
    @State private var showScanner = false
    @State private var showNodes = false
    @State private var loaded = false

    private var hasValidDraft: Bool {
        EasyTierRoomCodec.encode(draftRoom) != nil
    }

    private var draftRoom: EasyTierRoom {
        EasyTierRoom(name: roomName, secret: roomSecret, peers: peers)
    }

    private var enabledBinding: Binding<Bool> {
        Binding(
            get: { model.easyTierEnabled },
            set: { next in
                if next {
                    if model.saveEasyTierRoom(draftRoom, enable: true) {
                        feedback = Feedback(ok: true, message: model.tr("已启用 EasyTier 组网", "EasyTier mesh enabled"))
                    } else {
                        feedback = Feedback(
                            ok: false,
                            message: model.tr("请先填写房间名称、密码并至少保留一个有效节点", "Enter a room name, password, and at least one valid node")
                        )
                    }
                } else {
                    model.setEasyTierEnabled(false)
                    feedback = nil
                }
            }
        )
    }

    var body: some View {
        Section {
            Toggle(isOn: enabledBinding) {
                Label(model.tr("启用 EasyTier 组网", "Enable EasyTier Mesh"), systemImage: "point.3.connected.trianglepath.dotted")
            }

            LabeledContent {
                TextField(model.tr("房间名称", "Room name"), text: $roomName)
                    .multilineTextAlignment(.trailing)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)
            } label: {
                Label(model.tr("房间名称", "Room Name"), systemImage: "tag")
            }

            LabeledContent {
                HStack(spacing: Theme.Spacing.s) {
                    if showSecret {
                        TextField(model.tr("房间密码", "Password"), text: $roomSecret)
                            .multilineTextAlignment(.trailing)
                            .autocorrectionDisabled()
                            .textInputAutocapitalization(.never)
                    } else {
                        SecureField(model.tr("房间密码", "Password"), text: $roomSecret)
                            .multilineTextAlignment(.trailing)
                            .autocorrectionDisabled()
                            .textInputAutocapitalization(.never)
                    }
                    Button {
                        showSecret.toggle()
                    } label: {
                        Image(systemName: showSecret ? "eye.slash" : "eye")
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.borderless)
                    .accessibilityLabel(showSecret ? model.tr("隐藏密码", "Hide password") : model.tr("显示密码", "Show password"))
                }
            } label: {
                Label(model.tr("房间密码", "Room Password"), systemImage: "key")
            }

            Button {
                showNodes = true
            } label: {
                LabeledContent {
                    Text(model.tr("\(peers.count) 个节点", "\(peers.count) nodes"))
                        .foregroundStyle(.secondary)
                } label: {
                    Label(model.tr("公共与自定义节点", "Public & Custom Nodes"), systemImage: "server.rack")
                }
            }
            .foregroundStyle(.primary)

            HStack(spacing: Theme.Spacing.s) {
                Button {
                    showScanner = true
                } label: {
                    Label(model.tr("扫码导入", "Scan QR"), systemImage: "qrcode.viewfinder")
                }
                .buttonStyle(.bordered)
                .controlSize(.small)

                PasteButton(payloadType: String.self) { strings in
                    guard let first = strings.first else { return }
                    DispatchQueue.main.async {
                        importRoomCode(first)
                    }
                }
                .labelStyle(.titleAndIcon)
                .controlSize(.small)

                Spacer(minLength: 0)

                Button(model.tr("保存", "Save")) {
                    saveDraft()
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(!hasValidDraft)
            }

            if let feedback {
                Label(feedback.message, systemImage: feedback.ok ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                    .font(.footnote)
                    .foregroundStyle(feedback.ok ? Color.green : Color.orange)
            }
        } header: {
            Text(model.tr("EasyTier 组网（内置）", "EasyTier Mesh (Built-in)"))
        } footer: {
            Text(model.tr(
                "已内置 EasyTier 核心，无需下载插件。填好与电脑端相同的房间名称和密码，或扫描电脑端 EasyTier 房间二维码（rcet1:…）即可组网直连；关闭时不影响正常中转与直连。",
                "EasyTier is built in — no plugin download needed. Enter the same room name and password as your computer, or scan its rcet1:… room QR code. Turning it off leaves normal routes unaffected."
            ))
        }
        .onAppear {
            guard !loaded else { return }
            loaded = true
            syncFromModel()
        }
        .onChange(of: model.easyTierRoom) { _ in
            syncFromModel()
        }
        .sheet(isPresented: $showScanner) {
            PairingScannerSheet(uiHapticLevel: model.feedbackPrefs.uiHaptic, onCode: { scanned in
                showScanner = false
                importRoomCode(scanned)
            }, openSettings: model.openAppSettings)
        }
        .sheet(isPresented: $showNodes) {
            EasyTierNodesSheet(model: model, peers: $peers)
                .modifier(AppAppearanceModifier())
        }
    }

    private func syncFromModel() {
        roomName = model.easyTierRoom.name
        roomSecret = model.easyTierRoom.secret
        peers = model.easyTierRoom.peers.isEmpty ? EasyTierPublicPeer.defaultURLs : model.easyTierRoom.peers
    }

    private func saveDraft() {
        if model.saveEasyTierRoom(draftRoom) {
            feedback = Feedback(
                ok: true,
                message: model.easyTierEnabled
                    ? model.tr("已保存并应用到当前组网", "Saved and applied")
                    : model.tr("已保存，打开上方开关即可启用", "Saved; turn on the switch above to enable")
            )
        } else {
            feedback = Feedback(
                ok: false,
                message: model.tr("请填写房间名称、密码和至少一个有效节点（tcp/udp/ws/wss/wg/quic://host:port）", "Enter a room name, password, and at least one valid node (tcp/udp/ws/wss/wg/quic://host:port)")
            )
        }
    }

    private func importRoomCode(_ raw: String) {
        let result = model.applyEasyTierRoomCode(raw, enable: true)
        feedback = result
        if result.ok {
            syncFromModel()
        }
    }
}

/// Manages preset public EasyTier nodes and user-added custom nodes.
private struct EasyTierNodesSheet: View {
    @ObservedObject var model: AppModel
    @Binding var peers: [String]
    @Environment(\.dismiss) private var dismiss
    @State private var customURL = ""
    @State private var errorText: String?

    private var presetURLSet: Set<String> {
        Set(EasyTierPublicPeer.defaultURLs)
    }

    private var customPeers: [String] {
        peers.filter { !presetURLSet.contains($0) }
    }

    var body: some View {
        NavigationStack {
            Form {
                Section(model.tr("内置公共节点", "Built-in Public Nodes")) {
                    ForEach(EasyTierPublicPeer.presets) { preset in
                        Toggle(isOn: Binding(
                            get: { peers.contains(preset.url) },
                            set: { on in togglePreset(preset.url, enabled: on) }
                        )) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(preset.label(isEnglish: model.isEnglish))
                                Text(preset.url)
                                    .font(.system(.caption, design: .monospaced))
                                    .foregroundStyle(.secondary)
                            }
                        }
                    }
                }

                Section {
                    ForEach(customPeers, id: \.self) { url in
                        HStack {
                            Text(url)
                                .font(.system(.footnote, design: .monospaced))
                                .lineLimit(1)
                                .truncationMode(.middle)
                            Spacer()
                            Button(role: .destructive) {
                                peers.removeAll { $0 == url }
                            } label: {
                                Image(systemName: "trash")
                            }
                            .buttonStyle(.borderless)
                        }
                    }

                    HStack(spacing: Theme.Spacing.s) {
                        TextField("tcp://host:11010", text: $customURL)
                            .autocorrectionDisabled()
                            .textInputAutocapitalization(.never)
                            .font(.system(.body, design: .monospaced))
                            .onSubmit(addCustomPeer)
                        Button(model.tr("添加", "Add"), action: addCustomPeer)
                            .buttonStyle(.bordered)
                            .disabled(customURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                    }

                    if let errorText {
                        Text(errorText)
                            .font(.footnote)
                            .foregroundStyle(.orange)
                    }
                } header: {
                    Text(model.tr("自定义节点", "Custom Nodes"))
                } footer: {
                    Text(model.tr("仅支持 tcp://host:port 或 udp://host:port 格式。", "Supports tcp://host:port or udp://host:port."))
                }
            }
            .navigationTitle(model.tr("EasyTier 节点", "EasyTier Nodes"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(model.tr("完成", "Done")) { dismiss() }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func togglePreset(_ url: String, enabled: Bool) {
        if enabled {
            if !peers.contains(url) { peers.append(url) }
        } else {
            peers.removeAll { $0 == url }
        }
    }

    private func addCustomPeer() {
        let trimmed = customURL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard EasyTierRoomCodec.isValidPeerURL(trimmed) else {
            errorText = model.tr("节点地址格式无效，支持 tcp/udp/ws/wss/wg/quic://host:port", "Invalid node URL. Use tcp/udp/ws/wss/wg/quic://host:port.")
            return
        }
        if !peers.contains(trimmed) {
            peers.append(trimmed)
        }
        customURL = ""
        errorText = nil
    }
}
