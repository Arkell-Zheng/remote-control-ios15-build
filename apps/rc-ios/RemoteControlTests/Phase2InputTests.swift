import CoreGraphics
import XCTest

final class Phase2InputTests: XCTestCase {
    func testTouchFrameIncludesStationaryFingersAndKeepsIDsAcrossPartialLift() throws {
        var fingers = NativeTouchFrame<Int>()
        let origin = CGPoint.zero, edge = CGPoint(x: 1, y: 1)
        let first = try XCTUnwrap(fingers.update([(3, origin), (2, edge)], phase: .down))
        XCTAssertEqual(first.map(\.slot), [0, 1])
        XCTAssertEqual(first.map(\.phase), [.down, .down])
        let moved = try XCTUnwrap(fingers.update([(2, origin)], phase: .move))
        XCTAssertEqual(moved.map(\.phase), [.move, .move])
        XCTAssertEqual(moved.map(\.point), [origin, origin])
        let lift = try XCTUnwrap(fingers.update([(3, edge)], phase: .up))
        XCTAssertEqual(lift.map(\.phase), [.up, .move])
        let replacement = try XCTUnwrap(fingers.update([(7, edge)], phase: .down))
        XCTAssertEqual(replacement.map(\.slot), [0, 1])
        XCTAssertEqual(replacement.map(\.phase), [.down, .move])
        let cancelled = try XCTUnwrap(fingers.update([(2, origin), (7, edge)], phase: .cancel))
        XCTAssertEqual(cancelled.map(\.phase), [.cancel, .cancel])
        XCTAssertTrue(fingers.isEmpty)
    }

    func testFinalMovementPrecedesSimultaneousLiftsAndPreservesOtherContacts() throws {
        var fingers = NativeTouchFrame<Int>()
        let p = CGPoint.zero, end = CGPoint(x: 0.6, y: 0.8)
        _ = fingers.update([(1, p), (3, p), (5, p)], phase: .down)
        let ends = [(5, end), (1, end)]
        let preflight = try XCTUnwrap(fingers.finalMove(ends))
        XCTAssertEqual(preflight.map(\.phase), [.move, .move, .move])
        XCTAssertEqual(preflight.map(\.point), [end, p, end])
        XCTAssertNil(fingers.finalMove(ends))
        let lifted = try XCTUnwrap(fingers.update(ends, phase: .up))
        XCTAssertEqual(lifted.map(\.phase), [.up, .move, .up])
        XCTAssertNil(fingers.finalMove([(1, p)]))
    }

    func testNativeHoldRejectsJitterUntilMovementOrSecondFinger() throws {
        var fingers = NativeTouchFrame<Int>()
        let start = CGPoint(x: 0.4, y: 0.5)
        _ = fingers.update([(1, start)], phase: .down)
        let jitter = [(1, CGPoint(x: 0.402, y: 0.5))]
        XCTAssertEqual(fingers.update(jitter, phase: .move)?.first?.point, start)
        XCTAssertTrue(fingers.holding)
        XCTAssertNil(fingers.finalMove(jitter))
        XCTAssertNotNil(fingers.finalMove([(1, CGPoint(x: 0.41, y: 0.5))]))
        XCTAssertFalse(fingers.holding)
        _ = fingers.cancelAll()
        _ = fingers.update([(2, start)], phase: .down)
        _ = fingers.update([(3, start)], phase: .down)
        XCTAssertFalse(fingers.holding)
    }

    func testNativeTouchLimitsAndStaleEvents() throws {
        var fingers = NativeTouchFrame<Int>()
        let p = CGPoint.zero
        XCTAssertNil(fingers.update([(0, CGPoint(x: CGFloat.nan, y: 0))], phase: .down))
        let all = try XCTUnwrap(fingers.update((0...11).map { ($0, p) }, phase: .down))
        XCTAssertEqual(all.map(\.slot), Array(UInt8(0)..<10))
        XCTAssertNil(fingers.update([(0, p), (15, p)], phase: .down))
        XCTAssertNil(fingers.update([(11, p)], phase: .move))
        XCTAssertTrue(fingers.cancelAll())
        XCTAssertFalse(fingers.cancelAll())
        XCTAssertNil(fingers.update([(1, p)], phase: .up))
        XCTAssertNil(fingers.update([(1, p)], phase: .move))
    }

    func testZoomedTouchMapsToRenderedFrameAndClampsOutside() throws {
        let size = CGSize(width: 100, height: 100), stream = CGSize(width: 200, height: 100)
        let pan = CGPoint(x: 10, y: 0)
        let frame = try XCTUnwrap(ViewMapping.videoFrame(container: size, stream: stream, scale: 1, pan: .zero))
        XCTAssertFalse(frame.contains(CGPoint.zero))
        XCTAssertEqual(ViewMapping.screenToStream(CGPoint(x: 60, y: 50), container: size, stream: stream, scale: 2, pan: pan), CGPoint(x: 0.5, y: 0.5))
        XCTAssertEqual(ViewMapping.screenToStream(CGPoint(x: 200, y: -20), container: size, stream: stream, scale: 2, pan: pan), CGPoint(x: 1, y: 0))
    }

    func testGamepadSlotsSurviveReorderingAndHotSwap() {
        var slots = GamepadSlots<Int>()
        slots.reconcile([8, 7, 6, 5, 4, 4])
        XCTAssertEqual(slots.mask, 15)
        XCTAssertNil(slots.assigned[4])
        slots.reconcile([4, 8, 5, 6])
        XCTAssertEqual(slots.assigned, [8: 0, 4: 1, 6: 2, 5: 3])
        slots.reconcile([5, 4])
        XCTAssertEqual(slots.mask, 0b1010)
        slots.reconcile([])
        XCTAssertEqual(slots.mask, 0)
    }

    func testXInputAxisDeadzoneTriggerAndButtons() {
        XCTAssertEqual(GamepadInput.axis(-1), Int16.min)
        XCTAssertEqual(GamepadInput.axis(2), Int16.max)
        XCTAssertEqual(GamepadInput.axis(-0.05), 0)
        XCTAssertEqual(GamepadInput.axis(.nan), 0)
        XCTAssertGreaterThan(GamepadInput.axis(0.6), 0)
        XCTAssertEqual(GamepadInput.trigger(-1), 0)
        XCTAssertEqual(GamepadInput.trigger(0.5), 128)
        XCTAssertEqual(GamepadInput.trigger(2), 255)
        var input = GamepadInput()
        input.press(.a, true)
        input.press(.rightShoulder, true)
        input.press(.up, true)
        input.press(.y, false)
        XCTAssertEqual(input.buttons, 0x1201)
        XCTAssertTrue(input.needsImmediateSend(after: GamepadInput()))
        XCTAssertTrue(GamepadInput().needsImmediateSend(after: input))
    }

    func testGamepadAnalogReleaseAndDriverGate() {
        var input = GamepadInput()
        input.ly = 25_000
        input.rt = 200
        XCTAssertFalse(input.needsImmediateSend(after: GamepadInput()))
        var release = input
        release.rt = 0
        XCTAssertTrue(release.needsImmediateSend(after: input))
        XCTAssertTrue(GamepadInput().needsImmediateSend(after: release))
        XCTAssertTrue(GamepadDriver.missing.canInstall)
        XCTAssertTrue(GamepadDriver.failed.canInstall)
        XCTAssertFalse(GamepadDriver.installing.canInstall)
        XCTAssertFalse(GamepadDriver.installed.canInstall)
        XCTAssertFalse(GamepadDriver.unknown.canInstall)
    }

    func testDirectIMEOnlySendsCommittedTextAndDoesNotReplayEmptyBuffer() {
        let ime = DirectIme(session: 1, epoch: 1)
        XCTAssertEqual(ime.action(text: "nihao", marked: true, current: ime), .wait)
        XCTAssertEqual(ime.action(text: "你好", marked: false, current: ime), .send([.text("你好")]))
        XCTAssertEqual(ime.action(text: "", marked: false, current: ime), .wait)
        XCTAssertEqual(ime.action(text: "👋🏽\r\n\tB", marked: false, current: ime), .send([.text("👋🏽"), .key(Scan.enter), .key(Scan.tab), .text("B")]))
    }

    func testDirectIMERejectsRetiredClickAndSessionCallbacks() {
        let ime = DirectIme(session: 1, epoch: 3)
        XCTAssertEqual(ime.action(text: "old", marked: false, current: nil), .discard)
        XCTAssertEqual(ime.action(text: "old", marked: false, current: DirectIme(session: 2, epoch: 3)), .discard)
        XCTAssertEqual(ime.action(text: "old", marked: false, current: DirectIme(session: 1, epoch: 4)), .discard)
        XCTAssertEqual(ime.action(text: "a\0b", marked: false, current: ime), .reject)
        let long = String(repeating: "界", count: 22_000)
        guard case .send(let segments) = ime.action(text: long, marked: false, current: ime) else { return XCTFail() }
        XCTAssertEqual(segments.count, 2)
    }
}
