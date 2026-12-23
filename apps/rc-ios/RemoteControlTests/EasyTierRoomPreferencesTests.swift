import XCTest

final class EasyTierRoomPreferencesTests: XCTestCase {
    private enum Failure: Error { case locked }
    private let domain = "EasyTierRoomTests." + UUID().uuidString
    private lazy var defaults = UserDefaults(suiteName: domain)!
    private let room = EasyTierRoom(name: "fixture", secret: "test-only", peers: ["tcp://test.invalid:1"])
    private let legacyKey = "easytier_room_code"
    private var item: String?
    private var writes = 0
    private var locked = false

    private var prefs: EasyTierRoomPreferences {
        EasyTierRoomPreferences(defaults: defaults, readItem: {
            if self.locked { throw Failure.locked }
            return self.item
        }, writeItem: { code in
            if self.locked { throw Failure.locked }
            self.writes += 1
            self.item = code
        }, removeItem: {
            if self.locked { throw Failure.locked }
            self.item = nil
        })
    }

    override func tearDown() {
        defaults.removePersistentDomain(forName: domain)
        super.tearDown()
    }

    func testMigratesFull512ByteCodeAndRemovesLegacyOnlyAfterReadback() throws {
        // 379 bytes of JSON produce 506 bytes of unpadded base64url, plus "rcet1:".
        var largeRoom = room
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.withoutEscapingSlashes]
        let size = try encoder.encode(largeRoom).count
        largeRoom.secret += String(repeating: "X", count: 379 - size)
        let code = try XCTUnwrap(EasyTierRoomCodec.encode(largeRoom))
        XCTAssertEqual(code.utf8.count, 512)
        defaults.set(code, forKey: legacyKey)
        defaults.set(true, forKey: "easytier_enabled")
        XCTAssertEqual(try prefs.load(), largeRoom)
        XCTAssertEqual(item, code)
        XCTAssertNil(defaults.object(forKey: legacyKey))
        XCTAssertTrue(prefs.enabled)
        XCTAssertEqual(try prefs.load(), largeRoom)
        XCTAssertEqual(writes, 1)
    }

    func testVerifiedKeychainItemWinsWithoutRewritingIt() throws {
        item = try XCTUnwrap(EasyTierRoomCodec.encode(room))
        defaults.set("old-fixture", forKey: legacyKey)
        XCTAssertEqual(try prefs.load(), room)
        XCTAssertNil(defaults.object(forKey: legacyKey))
        XCTAssertEqual(writes, 0)
    }

    func testLockedReadKeepsLegacyAndPreference() throws {
        let code = try XCTUnwrap(EasyTierRoomCodec.encode(room))
        defaults.set(code, forKey: legacyKey)
        prefs.enabled = true
        locked = true
        XCTAssertThrowsError(try prefs.load())
        XCTAssertEqual(writes, 0)
        XCTAssertEqual(defaults.string(forKey: legacyKey), code)
        XCTAssertTrue(prefs.enabled)
    }

    func testInvalidKeychainDoesNotDiscardLegacyOrGetOverwritten() throws {
        let code = try XCTUnwrap(EasyTierRoomCodec.encode(room))
        defaults.set(code, forKey: legacyKey)
        item = "invalid-fixture"
        XCTAssertThrowsError(try prefs.load())
        XCTAssertEqual(writes, 0)
        XCTAssertEqual(defaults.string(forKey: legacyKey), code)
    }

    func testDisableRetainsCodeAndClearCommitsOnlyOnSuccess() throws {
        let code = try XCTUnwrap(EasyTierRoomCodec.encode(room))
        try prefs.save(code)
        XCTAssertNil(defaults.object(forKey: legacyKey))
        prefs.enabled = true
        prefs.enabled = false
        XCTAssertEqual(try prefs.load(), room)
        prefs.enabled = true
        defaults.set(code, forKey: legacyKey)
        locked = true
        XCTAssertThrowsError(try prefs.clear())
        XCTAssertTrue(prefs.enabled)
        XCTAssertEqual(item, code)
        XCTAssertEqual(defaults.string(forKey: legacyKey), code)
        locked = false
        try prefs.clear()
        XCTAssertNil(try prefs.load())
        XCTAssertFalse(prefs.enabled)
        XCTAssertNil(defaults.object(forKey: legacyKey))
    }
}
