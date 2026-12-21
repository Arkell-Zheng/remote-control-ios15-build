import XCTest

final class EasyTierRoomTests: XCTestCase {
    func testDecodesCanonicalRustVector() {
        let code = "rcet1:eyJuIjoiYSIsInMiOiJiIiwicCI6WyJ0Y3A6Ly94OjEiXX0"
        let room = EasyTierRoomCodec.decode(code)
        XCTAssertEqual(room, EasyTierRoom(name: "a", secret: "b", peers: ["tcp://x:1"]))
        XCTAssertEqual(PairingQR.candidate("  \(code)\n"), code)
    }

    func testRoundTripEncodeAndDecode() {
        let room = EasyTierRoom(
            name: "home-room",
            secret: "s3cr3t!",
            peers: ["tcp://ros.scpsl.com.cn:11010", "udp://example.com:11010"]
        )
        guard let code = EasyTierRoomCodec.encode(room) else {
            return XCTFail("Expected valid room code")
        }
        XCTAssertTrue(code.hasPrefix("rcet1:"))
        XCTAssertFalse(code.contains("="))
        XCTAssertEqual(EasyTierRoomCodec.decode(code), room)
    }

    func testRejectsMalformedRoomCodes() {
        let valid = "rcet1:eyJuIjoiYSIsInMiOiJiIiwicCI6WyJ0Y3A6Ly94OjEiXX0"
        let invalid = [
            "",
            "rcet1:",
            valid + "=",
            valid + "A",
            "rc1:x",
            "rcet1:" + String(repeating: "x", count: 507),
        ]
        for value in invalid {
            XCTAssertNil(EasyTierRoomCodec.decode(value), "Should reject: \(value)")
        }
        XCTAssertNil(PairingQR.candidate("rcet1:"))
        XCTAssertNil(PairingQR.candidate(valid + "="))
        XCTAssertNil(PairingQR.candidate("rcet1:" + String(repeating: "a", count: 507)))
    }

    func testPeerURLValidation() {
        XCTAssertTrue(EasyTierRoomCodec.isValidPeerURL("tcp://ros.scpsl.com.cn:11010"))
        XCTAssertTrue(EasyTierRoomCodec.isValidPeerURL("udp://1.2.3.4:11010"))
        for bad in [
            "",
            "http://example.com:11010",
            "tcp://example.com",
            "tcp://example.com:0",
            "tcp://example.com:70000",
            "tcp://example.com:11010/path",
            "tcp://user@example.com:11010",
            "tcp://example.com:11010 ",
        ] {
            XCTAssertFalse(EasyTierRoomCodec.isValidPeerURL(bad), "Should reject peer: \(bad)")
        }
    }

    func testNormalizedPeersDeduplicatesAndTrims() {
        let out = EasyTierRoomCodec.normalizedPeers([
            "  tcp://a:1  ",
            "",
            "tcp://a:1",
            "udp://b:2",
        ])
        XCTAssertEqual(out, ["tcp://a:1", "udp://b:2"])
    }
}
