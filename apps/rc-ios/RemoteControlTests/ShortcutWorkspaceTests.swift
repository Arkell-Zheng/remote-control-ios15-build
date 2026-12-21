import XCTest

final class ShortcutWorkspaceTests: XCTestCase {
    private func makeDevice(_ id: String, remembered: Bool = true, name: String = "PC") throws -> DeviceItem {
        let object: [String: Any] = ["id": id, "name": name, "remembered": remembered]
        return try JSONDecoder().decode(DeviceItem.self, from: JSONSerialization.data(withJSONObject: object))
    }

    private func monitor(_ id: String, _ index: Int) throws -> MonitorInfo {
        let object: [String: Any] = ["id": id, "index": index]
        return try JSONDecoder().decode(MonitorInfo.self, from: JSONSerialization.data(withJSONObject: object))
    }

    func testMembershipSurvivesRenameButNotForgetAndRemember() throws {
        var catalog = ShortcutCatalog()
        try catalog.reconcile([makeDevice("a"), makeDevice("b", remembered: false)])
        XCTAssertEqual(catalog.computers.map(\.host), ["a"])
        let original = catalog.computers[0].link
        catalog.recent = original
        try catalog.reconcile([makeDevice("a", name: "Desk")])
        XCTAssertEqual(catalog.computers[0].name, "Desk")
        XCTAssertEqual(catalog.computers[0].link, original)
        try catalog.reconcile([makeDevice("a", remembered: false)])
        XCTAssertNil(catalog.recent)
        try catalog.reconcile([makeDevice("a")])
        XCTAssertNotEqual(catalog.computers[0].link, original)
    }

    func testSuccessfulPreviewRestoreUpdatesRecentComputerWithoutInventingMembership() throws {
        var catalog = ShortcutCatalog()
        try catalog.reconcile([makeDevice("a"), makeDevice("b")])
        let a = catalog.computers[0].link, b = catalog.computers[1].link
        let preview = ShortcutWorkspace(display: "A", fullscreen: false, windowFingerprint: "window")
        catalog.remember(preview, for: a)
        catalog.remember(ShortcutWorkspace(display: "B", fullscreen: true, windowFingerprint: nil), for: b)
        XCTAssertEqual(catalog.recent, b)
        catalog.remember(preview, for: a)
        XCTAssertEqual(catalog.recent, a)
        catalog.remember(preview, for: UUID())
        XCTAssertEqual(catalog.recent, a)
        XCTAssertEqual(catalog.computers.count, 2)
    }

    func testShortcutCannotReconnectBeforePrivacyConfirmationOrWhileProtected() {
        XCTAssertFalse(ShortcutWorkspace.canReconnect(privacyReported: false, privacyActive: false, pendingPrivacy: nil))
        XCTAssertFalse(ShortcutWorkspace.canReconnect(privacyReported: true, privacyActive: true, pendingPrivacy: nil))
        for pending in [true, false] {
            XCTAssertFalse(ShortcutWorkspace.canReconnect(privacyReported: true, privacyActive: false, pendingPrivacy: pending))
        }
        XCTAssertTrue(ShortcutWorkspace.canReconnect(privacyReported: true, privacyActive: false, pendingPrivacy: nil))
    }

    func testSpotlightRoutesAreOpaqueAndStrict() {
        let link = UUID()
        for restore in [true, false] {
            let route = ShortcutLaunchRequest(link: link, restore: restore)
            XCTAssertEqual(ShortcutLaunchRequest(identifier: route.identifier), route)
            XCTAssertNil(ShortcutLaunchRequest(identifier: route.identifier + ".extra"))
        }
        XCTAssertNil(ShortcutLaunchRequest(identifier: "rc.computer.shell.\(link)"))
        XCTAssertNil(ShortcutLaunchRequest(identifier: "rc.computer.display.123"))
    }

    func testWrongMissingAndDuplicateMonitorsDoNotMatch() throws {
        let a = try monitor("A", 0), b = try monitor("B", 1)
        XCTAssertEqual(ShortcutWorkspace.monitor("B", in: [b, a])?.index, 1)
        XCTAssertNil(ShortcutWorkspace.monitor("", in: [a, b]))
        XCTAssertNil(ShortcutWorkspace.monitor("B", in: [a]))
        XCTAssertNil(ShortcutWorkspace.monitor("A", in: [a, a]))
        XCTAssertNil(ShortcutWorkspace.monitor("B", in: [a, try monitor("B", 0)]))
    }

    func testWindowUsesLiveHandleRejectsAmbiguityAndNeverStoresTitle() throws {
        let link = UUID()
        let old = RunningWindowItem(hwnd: 12345678, appKey: "code", appName: "Code", title: "private-document.txt")
        var fresh = old; fresh.hwnd = 99
        var recycled = old; recycled.title = "different document"
        let signature = try XCTUnwrap(ShortcutWorkspace.fingerprint(old, link: link))
        let workspace = ShortcutWorkspace(display: "A", fullscreen: true, windowFingerprint: signature)
        XCTAssertEqual(workspace.match(in: [recycled, fresh], link: link, monitor: 0)?.hwnd, 99)
        XCTAssertNil(workspace.match(in: [recycled], link: link, monitor: 0))
        XCTAssertNil(workspace.match(in: [fresh, old], link: link, monitor: 0))
        XCTAssertNil(workspace.match(in: [fresh], link: link, monitor: 1))
        XCTAssertNil(workspace.match(in: [fresh], link: UUID(), monitor: 0))
        let stored = String(decoding: try JSONEncoder().encode(workspace), as: UTF8.self)
        for forbidden in [old.title, "hwnd", "12345678", "appKey"] { XCTAssertFalse(stored.contains(forbidden)) }
    }
}
