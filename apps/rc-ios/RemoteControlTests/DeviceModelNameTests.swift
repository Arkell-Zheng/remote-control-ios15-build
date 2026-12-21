import XCTest

final class DeviceModelNameTests: XCTestCase {
    func testPrefersNonGenericSystemDeviceName() {
        let name = DeviceModelName.resolveDefaultName(
            systemDeviceName: "Studio iPad Pro",
            hardwareIdentifier: "iPad16,3",
            fallbackModel: "iPad"
        )
        XCTAssertEqual(name, "Studio iPad Pro")
    }

    func testIgnoresGenericSystemNameAndMapsHardwareModel() {
        let ipad = DeviceModelName.resolveDefaultName(
            systemDeviceName: "iPad",
            hardwareIdentifier: "iPad16,3",
            fallbackModel: "iPad"
        )
        XCTAssertEqual(ipad, "iPad Pro 11\" (M4)")

        let iphone = DeviceModelName.resolveDefaultName(
            systemDeviceName: "iPhone",
            hardwareIdentifier: "iPhone17,1",
            fallbackModel: "iPhone"
        )
        XCTAssertEqual(iphone, "iPhone 16 Pro")
    }

    func testSimulatorUsesSimulatorModelIdentifier() {
        let name = DeviceModelName.resolveDefaultName(
            systemDeviceName: "iPad",
            hardwareIdentifier: "arm64",
            simulatorModelIdentifier: "iPad14,8",
            fallbackModel: "iPad"
        )
        XCTAssertEqual(name, "iPad Air 11\" (M2)")
    }

    func testUnknownNewHardwareIdentifierFallsBackToRawIdentifier() {
        let name = DeviceModelName.resolveDefaultName(
            systemDeviceName: "iPhone",
            hardwareIdentifier: "iPhone19,9",
            fallbackModel: "iPhone"
        )
        XCTAssertEqual(name, "iPhone19,9")
    }

    func testSimulatorWithoutModelIdFallsBackToGenericModel() {
        let name = DeviceModelName.resolveDefaultName(
            systemDeviceName: "iPad",
            hardwareIdentifier: "arm64",
            simulatorModelIdentifier: nil,
            fallbackModel: "iPad"
        )
        XCTAssertEqual(name, "iPad")
    }

    func testSanitizesWhitespaceAndClampsLength() {
        let longName = "  My\tCustom\nDevice Name Exceeding Thirty Two Chars  "
        let name = DeviceModelName.resolveDefaultName(
            systemDeviceName: longName,
            hardwareIdentifier: "iPhone17,1",
            fallbackModel: "iPhone",
            maxLength: 32
        )
        XCTAssertEqual(name.count, 32)
        XCTAssertFalse(name.contains("\n"))
        XCTAssertFalse(name.contains("\t"))
    }
}
