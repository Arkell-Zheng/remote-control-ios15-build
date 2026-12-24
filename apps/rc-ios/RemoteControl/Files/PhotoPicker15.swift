import Photos
import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

/// iOS 15 fallback for SwiftUI `PhotosPicker` (iOS 16+): wraps `PHPickerViewController` and
/// returns temporary copies of the picked photos / videos, the same `PickedFile` payload the
/// old `Transferable` loading produced.
struct PhotoPicker15: UIViewControllerRepresentable {
    let filter: PHPickerFilter
    let selectionLimit: Int
    let onPicked: ([PickedFile]) -> Void
    let onError: (String) -> Void
    let onFinish: () -> Void

    init(
        filter: PHPickerFilter,
        selectionLimit: Int = 0,
        onPicked: @escaping ([PickedFile]) -> Void,
        onError: @escaping (String) -> Void,
        onFinish: @escaping () -> Void
    ) {
        self.filter = filter
        self.selectionLimit = selectionLimit
        self.onPicked = onPicked
        self.onError = onError
        self.onFinish = onFinish
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIViewController(context: Context) -> PHPickerViewController {
        var configuration = PHPickerConfiguration(photoLibrary: .shared())
        configuration.filter = filter
        configuration.selectionLimit = selectionLimit
        configuration.preferredAssetRepresentationMode = .current
        let picker = PHPickerViewController(configuration: configuration)
        picker.delegate = context.coordinator
        return picker
    }

    func updateUIViewController(_ controller: PHPickerViewController, context: Context) {}

    final class Coordinator: NSObject, PHPickerViewControllerDelegate {
        private let parent: PhotoPicker15

        init(_ parent: PhotoPicker15) {
            self.parent = parent
        }

        func picker(_ picker: PHPickerViewController, didFinishPicking results: [PHPickerResult]) {
            let parent = self.parent
            DispatchQueue.main.async {
                parent.onFinish()
            }
            guard !results.isEmpty else { return }
            let providers = results.map(\.itemProvider)
            DispatchQueue.global(qos: .userInitiated).async {
                var copies: [PickedFile] = []
                var failures = 0
                let lock = NSLock()
                let group = DispatchGroup()
                for provider in providers {
                    group.enter()
                    Self.copyFile(from: provider) { result in
                        lock.lock()
                        switch result {
                        case .success(let copy):
                            copies.append(copy)
                        case .failure:
                            failures += 1
                        }
                        lock.unlock()
                        group.leave()
                    }
                }
                group.notify(queue: .main) {
                    if !copies.isEmpty {
                        parent.onPicked(copies)
                    }
                    if failures > 0 {
                        parent.onError(copies.isEmpty
                            ? "无法读取所选内容，请重试。"
                            : "部分所选内容无法读取，已跳过。")
                    }
                }
            }
        }

        /// Copies one item provider's file into a `PickedFile` before the temporary URL expires.
        private static func copyFile(
            from provider: NSItemProvider,
            completion: @escaping (Result<PickedFile, Error>) -> Void
        ) {
            let identifiers = provider.registeredTypeIdentifiers
            let imageTypes = identifiers.filter { UTType($0)?.conforms(to: .image) == true }
            let movieTypes = identifiers.filter { UTType($0)?.conforms(to: .movie) == true }
            guard let type = imageTypes.first ?? movieTypes.first else {
                completion(.failure(CocoaError(.fileReadUnsupportedScheme)))
                return
            }
            provider.loadFileRepresentation(forTypeIdentifier: type) { url, error in
                if let error {
                    completion(.failure(error))
                    return
                }
                guard let url else {
                    completion(.failure(CocoaError(.fileReadUnknown)))
                    return
                }
                do {
                    completion(.success(try PickedFile(copying: url)))
                } catch {
                    completion(.failure(error))
                }
            }
        }
    }
}
