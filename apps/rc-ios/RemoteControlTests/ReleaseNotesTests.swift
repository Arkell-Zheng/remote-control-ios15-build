import XCTest

final class ReleaseNotesTests: XCTestCase {
    private func makeDefaults() -> UserDefaults {
        let suite = "com.rc.ios.tests.releasenotes.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        addTeardownBlock {
            defaults.removePersistentDomain(forName: suite)
        }
        return defaults
    }

    func testFreshInstallDoesNotShowPopupAndBaselinesVersion() {
        let defaults = makeDefaults()
        let payload = ReleaseNotesStore.pendingOnLaunch(
            defaults: defaults,
            currentVersion: "1.3.7",
            isEnglish: false
        )
        XCTAssertNil(payload)
        XCTAssertEqual(defaults.string(forKey: ReleaseNotesStore.lastSeenVersionKey), "1.3.7")
    }

    func testUpgradeFromOlderSeenVersionShowsOnceAndMarkSeenSuppressesNextLaunch() {
        let defaults = makeDefaults()
        defaults.set("1.3.6", forKey: ReleaseNotesStore.lastSeenVersionKey)

        let first = ReleaseNotesStore.pendingOnLaunch(
            defaults: defaults,
            currentVersion: "1.3.7",
            isEnglish: false
        )
        XCTAssertEqual(first?.version, "1.3.7")
        XCTAssertEqual(first?.mode, .postUpdate)
        XCTAssertFalse(first?.items.isEmpty ?? true)

        ReleaseNotesStore.markSeen(defaults: defaults, currentVersion: "1.3.7")
        let second = ReleaseNotesStore.pendingOnLaunch(
            defaults: defaults,
            currentVersion: "1.3.7",
            isEnglish: false
        )
        XCTAssertNil(second)
    }

    func testUpgradeFromLegacyInstallWithoutSeenKeyShowsPopup() {
        let defaults = makeDefaults()
        defaults.set("My iPad", forKey: "device_name")

        let payload = ReleaseNotesStore.pendingOnLaunch(
            defaults: defaults,
            currentVersion: "1.3.7",
            isEnglish: true
        )
        XCTAssertEqual(payload?.version, "1.3.7")
        XCTAssertEqual(payload?.mode, .postUpdate)
    }

    func testDowngradeOrSameVersionDoesNotShowPopup() {
        XCTAssertFalse(ReleaseNotesStore.shouldShowAfterUpgrade(
            lastSeenVersion: "1.3.7",
            currentVersion: "1.3.7",
            hasExistingUserData: true
        ))
        XCTAssertFalse(ReleaseNotesStore.shouldShowAfterUpgrade(
            lastSeenVersion: "1.3.8",
            currentVersion: "1.3.7",
            hasExistingUserData: true
        ))
        XCTAssertTrue(ReleaseNotesStore.shouldShowAfterUpgrade(
            lastSeenVersion: "1.3.7-rc.1",
            currentVersion: "1.3.7",
            hasExistingUserData: false
        ))
    }

    func testParseLinesStripsMarkdownAndCapsCount() {
        let raw = """
        # v1.3.7
        ---
        - **内置 EasyTier** 组网核心
        * 支持 HEVC 自动回退
        1. 新增更新日志弹窗
        2) 修复偶发断连
        ```
        ignored fence
        """
        let lines = ReleaseNotesStore.parseLines(raw, limit: 3)
        XCTAssertEqual(lines, [
            "内置 EasyTier 组网核心",
            "支持 HEVC 自动回退",
            "新增更新日志弹窗",
        ])
    }

    func testCachedReleaseNotesTakePrecedenceOverCuratedFallback() {
        let defaults = makeDefaults()
        ReleaseNotesStore.cacheNotes(defaults: defaults, version: "ios-v1.3.7", notes: "- 来自 GitHub Release 的说明")
        let current = ReleaseNotesStore.currentNotes(defaults: defaults, currentVersion: "1.3.7", isEnglish: false)
        XCTAssertEqual(current.mode, .current)
        XCTAssertEqual(current.items, ["来自 GitHub Release 的说明"])
    }

    func testAvailableReleasePayloadIncludesDownloadURL() {
        let url = URL(string: "https://github.com/Peteroooooooo/remote-control/releases/tag/ios-v1.3.8")!
        let info = AppReleaseInfo(tag: "ios-v1.3.8", version: "1.3.8", notes: "- 新特性 A\n- 修复 B", htmlURL: url)
        let payload = ReleaseNotesStore.availableNotes(for: info, isEnglish: false)
        XCTAssertEqual(payload.version, "1.3.8")
        XCTAssertEqual(payload.mode, .availableUpdate(url))
        XCTAssertEqual(payload.items, ["新特性 A", "修复 B"])
    }
}
