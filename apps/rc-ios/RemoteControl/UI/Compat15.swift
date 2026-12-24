import QuickLook
import SwiftUI
import UIKit

/// Deployment target is iOS 15: every wrapper here keeps the original iOS 16+ SwiftUI API
/// where it exists and provides a UIKit / iOS 15 fallback otherwise.

/// `NavigationStack` on iOS 16+, stack-style `NavigationView` before.
struct NavigationContainer<Content: View>: View {
    private let content: () -> Content

    init(@ViewBuilder content: @escaping () -> Content) {
        self.content = content
    }

    var body: some View {
        if #available(iOS 16.0, *) {
            NavigationStack {
                content()
            }
        } else {
            NavigationView {
                content()
            }
            .navigationViewStyle(.stack)
        }
    }
}

/// `presentationDetents` on iOS 16+; before iOS 16 sheets keep the system default (full page).
struct SheetDetentsModifier: ViewModifier {
    enum Style {
        case mediumLarge
        case large
    }

    let style: Style

    @ViewBuilder
    func body(content: Content) -> some View {
        if #available(iOS 16.0, *) {
            switch style {
            case .mediumLarge:
                content.presentationDetents([.medium, .large])
            case .large:
                content.presentationDetents([.large])
            }
        } else {
            content
        }
    }
}

/// `defersSystemGestures(on:)` on iOS 16+; earlier systems keep edge-swipe behavior.
struct DefersSystemGesturesModifier: ViewModifier {
    @ViewBuilder
    func body(content: Content) -> some View {
        if #available(iOS 16.0, *) {
            content.defersSystemGestures(on: .all)
        } else {
            content
        }
    }
}

/// `persistentSystemOverlays(.hidden)` on iOS 16+.
struct HideSystemOverlaysModifier: ViewModifier {
    @ViewBuilder
    func body(content: Content) -> some View {
        if #available(iOS 16.0, *) {
            content.persistentSystemOverlays(.hidden)
        } else {
            content
        }
    }
}

/// In-app Quick Look preview: SwiftUI `quickLookPreview` on iOS 16+, `QLPreviewController` before.
struct QuickLookPreview15: UIViewControllerRepresentable {
    let url: URL

    func makeCoordinator() -> Coordinator { Coordinator(url: url) }

    func makeUIViewController(context: Context) -> QLPreviewController {
        let controller = QLPreviewController()
        controller.dataSource = context.coordinator
        return controller
    }

    func updateUIViewController(_ controller: QLPreviewController, context: Context) {
        context.coordinator.url = url
        controller.reloadData()
    }

    final class Coordinator: NSObject, QLPreviewControllerDataSource {
        var url: URL

        init(url: URL) {
            self.url = url
        }

        func numberOfPreviewItems(in controller: QLPreviewController) -> Int { 1 }

        func previewController(_ controller: QLPreviewController, previewItemAt index: Int) -> QLPreviewItem {
            url as NSURL
        }
    }
}

struct FilePreviewModifier: ViewModifier {
    @Binding var url: URL?

    @ViewBuilder
    func body(content: Content) -> some View {
        if #available(iOS 16.0, *) {
            content.quickLookPreview($url)
        } else {
            content.sheet(
                isPresented: Binding(
                    get: { url != nil },
                    set: { if !$0 { url = nil } }
                )
            ) {
                if let url {
                    QuickLookPreview15(url: url)
                }
            }
        }
    }
}

/// UIKit share sheet used before `ShareLink` (iOS 16).
struct ActivityShareSheet: UIViewControllerRepresentable {
    let items: [Any]

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }

    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}

/// `ShareLink(items:)` on iOS 16+, a button presenting `UIActivityViewController` before.
struct FileShareButton<Label: View>: View {
    let urls: [URL]
    private let label: () -> Label
    @State private var presenting = false

    init(urls: [URL], @ViewBuilder label: @escaping () -> Label) {
        self.urls = urls
        self.label = label
    }

    var body: some View {
        if #available(iOS 16.0, *) {
            ShareLink(items: urls) {
                label()
            }
        } else {
            Button {
                presenting = true
            } label: {
                label()
            }
            .sheet(isPresented: $presenting) {
                ActivityShareSheet(items: urls)
            }
        }
    }
}

/// `LabeledContent` on iOS 16+, an equivalent row before.
struct LabeledContentCompat<Label: View, Content: View>: View {
    private let label: Label
    private let content: Content

    init(@ViewBuilder content: () -> Content, @ViewBuilder label: () -> Label) {
        self.content = content()
        self.label = label()
    }

    var body: some View {
        if #available(iOS 16.0, *) {
            LabeledContent { content } label: { label }
        } else {
            HStack(alignment: .firstTextBaseline, spacing: Theme.Spacing.s) {
                label
                Spacer(minLength: 0)
                content
            }
        }
    }
}

extension LabeledContentCompat where Label == Text, Content == Text {
    init(_ title: String, value: String) {
        self.init(content: { Text(value).foregroundStyle(.secondary) }, label: { Text(title) })
    }
}

/// Multi-line text entry for iOS 15 (`TextField(axis: .vertical)` is iOS 16+).
struct MultilineTextInput: View {
    let placeholder: String
    @Binding var text: String
    var focused: FocusState<Bool>.Binding
    var minHeight: CGFloat = 88

    var body: some View {
        ZStack(alignment: .topLeading) {
            if text.isEmpty {
                Text(placeholder)
                    .foregroundStyle(.secondary)
                    .padding(.top, 8)
                    .padding(.leading, 5)
                    .allowsHitTesting(false)
            }
            TextEditor(text: $text)
                .focused(focused)
                .frame(minHeight: minHeight)
        }
        .padding(4)
        .overlay {
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .strokeBorder(Color.secondary.opacity(0.35), lineWidth: 1)
        }
    }
}

extension View {
    /// `presentationDetents` on iOS 16+; default sheet presentation before.
    func sheetDetents(_ style: SheetDetentsModifier.Style) -> some View {
        modifier(SheetDetentsModifier(style: style))
    }

    /// `persistentSystemOverlays(.hidden)` on iOS 16+.
    func hideSystemOverlays() -> some View {
        modifier(HideSystemOverlaysModifier())
    }

    /// `defersSystemGestures(on:)` on iOS 16+.
    func defersSystemGesturesIfSupported() -> some View {
        modifier(DefersSystemGesturesModifier())
    }

    /// In-app Quick Look preview for an optional file URL.
    func filePreview(_ url: Binding<URL?>) -> some View {
        modifier(FilePreviewModifier(url: url))
    }
}
