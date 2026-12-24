import AppIntents
import Combine
import CoreSpotlight
import Foundation
import UniformTypeIdentifiers

/// Can be queried by Shortcuts without constructing the app model or starting the network engine.
@available(iOS 16.0, *)
struct RememberedComputerEntity: AppEntity {
    static let typeDisplayRepresentation = TypeDisplayRepresentation(name: "已记住的电脑")
    static let defaultQuery = RememberedComputerQuery()
    let id: UUID
    let name: String
    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(name)") }
}

@available(iOS 16.0, *)
struct RememberedComputerQuery: EntityStringQuery {
    private var computers: [RememberedComputerEntity] {
        ShortcutCatalog.load().computers.map { RememberedComputerEntity(id: $0.link, name: $0.name) }
    }

    func entities(for identifiers: [UUID]) async throws -> [RememberedComputerEntity] {
        computers.filter { identifiers.contains($0.id) }
    }

    func suggestedEntities() async throws -> [RememberedComputerEntity] { computers }

    func entities(matching string: String) async throws -> [RememberedComputerEntity] {
        computers.filter { $0.name.localizedStandardContains(string) }
    }
}

@MainActor
final class ShortcutInbox: ObservableObject {
    static let shared = ShortcutInbox()
    // A cold launch may deliver the intent before WindowGroup appears. Never persist pending work.
    @Published var request: ShortcutLaunchRequest?
}

@available(iOS 16.0, *)
struct OpenRememberedComputerIntent: AppIntent {
    static let title: LocalizedStringResource = "打开已记住的电脑"
    static let openAppWhenRun = true
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication
    @Parameter(title: "电脑") var computer: RememberedComputerEntity

    @MainActor func perform() async throws -> some IntentResult {
        ShortcutInbox.shared.request = .init(link: computer.id, restore: false)
        return .result()
    }
}

@available(iOS 16.0, *)
struct RestoreRecentWorkspaceIntent: AppIntent {
    static let title: LocalizedStringResource = "恢复最近工作区"
    static let openAppWhenRun = true
    static let authenticationPolicy: IntentAuthenticationPolicy = .requiresAuthentication
    @Parameter(title: "电脑（留空使用最近的电脑）") var computer: RememberedComputerEntity?

    @MainActor func perform() async throws -> some IntentResult & ProvidesDialog {
        guard let link = computer?.id ?? ShortcutCatalog.load().recent else {
            return .result(dialog: "还没有最近工作区。请先在 App 中连接已记住的电脑。")
        }
        ShortcutInbox.shared.request = .init(link: link, restore: true)
        return .result(dialog: "请在 Remote Control 中继续。")
    }
}

@available(iOS 16.0, *)
struct RemoteControlShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: OpenRememberedComputerIntent(),
            phrases: ["用\(.applicationName)连接\(\.$computer)", "用\(.applicationName)打开已记住的电脑"],
            shortTitle: "打开已记住的电脑",
            systemImageName: "desktopcomputer"
        )
        AppShortcut(
            intent: RestoreRecentWorkspaceIntent(),
            phrases: ["用\(.applicationName)恢复最近工作区"],
            shortTitle: "恢复最近工作区",
            systemImageName: "rectangle.3.group"
        )
    }
}

enum RemoteControlSpotlight {
    static let domain = "com.rc.ios.remembered-computers"

    // A batch is serialized with the next one. A forget during an initial rebuild must win.
    private static var running = false
    private static var latest: [ShortcutComputerRecord]?
    private static var retryCount = 0
    private static var retryWork: DispatchWorkItem?

    static func update(_ computers: [ShortcutComputerRecord]) {
        latest = computers
        retryCount = 0
        retryWork?.cancel()
        retryWork = nil
        guard !running else { return }
        drain()
    }

    static func retryIfNeeded() {
        guard !running, let latest else { return }
        update(latest)
    }

    private static func finish(_ computers: [ShortcutComputerRecord], failed: Bool) {
        running = false
        // A newer snapshot (especially a forget) always supersedes the failed batch.
        if latest != nil { drain(); return }
        guard failed else { return }
        latest = computers
        guard retryCount < 3 else { return }
        let delay = 1 << retryCount
        retryCount += 1
        let work = DispatchWorkItem { drain() }
        retryWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + .seconds(delay), execute: work)
    }

    private static func drain() {
        guard let computers = latest else { running = false; return }
        running = true
        latest = nil
        let index = CSSearchableIndex.default()
        let items = computers.flatMap { record in
            [false, true].map { restore -> CSSearchableItem in
                let id = ShortcutLaunchRequest(link: record.link, restore: restore).identifier
                let attributes = CSSearchableItemAttributeSet(contentType: .item)
                attributes.title = restore ? "恢复 \(record.name) 的工作区" : "打开 \(record.name)"
                attributes.keywords = [record.name, "电脑", restore ? "工作区" : "默认显示器"]
                return CSSearchableItem(uniqueIdentifier: id, domainIdentifier: domain, attributeSet: attributes)
            }
        }
        index.deleteSearchableItems(withDomainIdentifiers: [domain]) { error in
            guard error == nil, !items.isEmpty else {
                DispatchQueue.main.async { finish(computers, failed: error != nil) }
                return
            }
            index.indexSearchableItems(items) { error in
                DispatchQueue.main.async { finish(computers, failed: error != nil) }
            }
        }
    }
}
