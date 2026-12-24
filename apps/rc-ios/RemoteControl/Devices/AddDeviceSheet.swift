import SwiftUI
import UIKit

/// Scan or paste a connection code (rc1…) or a self-hosted relay code (rcr1…).
struct AddDeviceSheet: View {
    @ObservedObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var code = ""
    @State private var showScanner = false

    private var isCodeEmpty: Bool {
        code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        NavigationContainer {
            Form {
                Section {
                    Button { showScanner = true } label: {
                        Label("扫描二维码", systemImage: "qrcode.viewfinder")
                    }
                    .disabled(model.pasteBusy || model.pasteFeedback?.ok == true)
                    Group {
                        if #available(iOS 16.0, *) {
                            TextField("粘贴 rc1… 连接码、rcr1… 中转码或 rcet1:… 房间码", text: $code, axis: .vertical)
                                .lineLimit(3...6)
                        } else {
                            // iOS 15: single-line field; multi-line paste is split across the Group.
                            TextField("粘贴 rc1… 连接码、rcr1… 中转码或 rcet1:… 房间码", text: $code)
                        }
                    }
                        .autocorrectionDisabled()
                        .textInputAutocapitalization(.never)
                        .font(.system(.body, design: .monospaced))
                    if #available(iOS 16.0, *) {
                        PasteButton(payloadType: String.self) { strings in
                            guard let first = strings.first else { return }
                            DispatchQueue.main.async { code = first }
                        }
                        .labelStyle(.titleAndIcon)
                    } else {
                        // iOS 15: reading UIPasteboard directly needs no paste permission prompt.
                        Button {
                            if let text = UIPasteboard.general.string {
                                code = text
                            }
                        } label: {
                            Label("粘贴", systemImage: "doc.on.clipboard")
                        }
                    }
                } footer: {
                    Text(model.tr(
                        "扫描电脑二维码或粘贴连接码（rc1…）添加电脑；中转码（rcr1…）仅添加中转线路；房间码（rcet1:…）导入内置 EasyTier 组网房间。",
                        "Scan a computer's QR code or paste its connection code (rc1…) to add it. Relay codes (rcr1…) add a relay route, and room codes (rcet1:…) configure built-in EasyTier."
                    ))
                }
                if let feedback = model.pasteFeedback {
                    Section {
                        PasteFeedbackRow(feedback: feedback)
                    }
                }
            }
            .navigationTitle("添加电脑或中转")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("关闭", action: close)
                }
                ToolbarItem(placement: .confirmationAction) {
                    if model.pasteBusy {
                        ProgressView()
                            .accessibilityLabel("正在添加")
                    } else {
                        Button("添加", action: add)
                            .disabled(isCodeEmpty)
                    }
                }
            }
            .sheet(isPresented: $showScanner) {
                PairingScannerSheet(uiHapticLevel: model.feedbackPrefs.uiHaptic, onCode: { scanned in
                    code = scanned
                    model.beginPasteSession()
                    showScanner = false
                }, openSettings: model.openAppSettings)
            }
            // A late result from a paste made in an earlier sheet must not land here.
            .onAppear { model.beginPasteSession() }
            // One-parameter onChange: the iOS 17 variants are unavailable on the iOS 16 target.
            .onChange(of: model.pasteFeedback) { feedback in
                guard let feedback else { return }
                UIAccessibility.post(notification: .announcement, argument: feedback.message)
            }
            .task(id: model.pasteFeedback) {
                guard model.pasteFeedback?.ok == true else { return }
                // Cancel a pending auto-dismiss if the user adds another code or closes the sheet.
                do {
                    try await Task.sleep(nanoseconds: UIAccessibility.isVoiceOverRunning ? 3_000_000_000 : 800_000_000)
                } catch { return }
                guard !Task.isCancelled else { return }
                dismiss()
            }
        }
        .sheetDetents(.mediumLarge)
    }

    private func add() { model.pasteCode(code) }
    private func close() { dismiss() }
}
