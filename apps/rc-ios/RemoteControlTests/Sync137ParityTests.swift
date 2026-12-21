import Foundation
import XCTest

final class Sync137ParityTests: XCTestCase {
    // MARK: - AutoImePolicy

    func testAutoImePolicyOpensAndClosesOnMatchingSequence() {
        var policy = AutoImePolicy()
        let seq1 = policy.nextSequence()
        XCTAssertEqual(seq1, 1)

        // Stale or mismatched sequence is ignored.
        XCTAssertEqual(policy.onTarget(seq: 99, field: 10, enabled: true), .none)
        XCTAssertEqual(policy.activeField, 0)

        // Matching nonzero field opens keyboard.
        XCTAssertEqual(policy.onTarget(seq: seq1, field: 42, enabled: true), .openKeyboard)
        XCTAssertEqual(policy.activeField, 42)

        // Disabled setting suppresses actions.
        let seq2 = policy.nextSequence()
        XCTAssertEqual(policy.onTarget(seq: seq2, field: 0, enabled: false), .none)
        XCTAssertEqual(policy.activeField, 42)

        // Matching zero field closes an active field once.
        XCTAssertEqual(policy.onTarget(seq: seq2, field: 0, enabled: true), .closeKeyboard)
        XCTAssertEqual(policy.activeField, 0)

        let seq3 = policy.nextSequence()
        XCTAssertEqual(policy.onTarget(seq: seq3, field: 0, enabled: true), .none)

        // (0, 0) clears tracked field without forcing UI open or close.
        let seq4 = policy.nextSequence()
        XCTAssertEqual(policy.onTarget(seq: seq4, field: 7, enabled: true), .openKeyboard)
        XCTAssertEqual(policy.onTarget(seq: 0, field: 0, enabled: true), .none)
        XCTAssertEqual(policy.activeField, 0)
    }

    // MARK: - AutoMouseLockPolicy

    func testAutoMouseLockPolicyLifecycleAndUserSuppression() {
        var policy = AutoMouseLockPolicy()

        // Host enters relative mouse mode -> auto-lock when available.
        XCTAssertEqual(policy.onHostRelativeMouse(active: true, canAutoLock: false), .none)
        XCTAssertEqual(policy.onHostRelativeMouse(active: true, canAutoLock: true), .startAutoLock)
        policy.didStartLock(automatic: true)
        XCTAssertTrue(policy.isLocked)
        XCTAssertTrue(policy.lockedAutomatically)

        // User unlocks via Esc / Unlock button -> suppresses re-lock until host releases.
        policy.didEndLock(userInitiated: true)
        XCTAssertFalse(policy.isLocked)
        XCTAssertTrue(policy.suppressedUntilHostReleases)
        XCTAssertEqual(policy.onHostRelativeMouse(active: true, canAutoLock: true), .none)

        // Host exits and re-enters relative mode -> clears suppression and auto-locks again.
        XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: true), .none)
        XCTAssertFalse(policy.suppressedUntilHostReleases)
        XCTAssertEqual(policy.onHostRelativeMouse(active: true, canAutoLock: true), .startAutoLock)
        policy.didStartLock(automatic: true)

        // Host exits relative mode -> auto-unlocks.
        XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: true), .stopAutoLock)
        policy.didEndLock(userInitiated: false)
        XCTAssertFalse(policy.isLocked)
    }

    func testAutoMouseLockPolicyDoesNotStopManualLock() {
        var policy = AutoMouseLockPolicy()
        policy.didStartLock(automatic: false)
        XCTAssertEqual(policy.onHostRelativeMouse(active: true, canAutoLock: true), .none)
        XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: true), .none)
        XCTAssertTrue(policy.isLocked)
    }

    func testManualLockPausesOnlyAfterHiddenCursorReturnsAndResumesOnHide() {
        var policy = AutoMouseLockPolicy()
        policy.didStartLock(automatic: false)
        XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: false), .none)
        XCTAssertEqual(policy.onHostRelativeMouse(active: true, canAutoLock: false, cursorVisible: false), .none)
        XCTAssertEqual(policy.onHostRelativeMouse(active: true, canAutoLock: false, cursorVisible: true), .none)
        XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: false, cursorVisible: true), .pauseManualLock)
        policy.didEndLock(userInitiated: false)
        XCTAssertTrue(policy.manualPaused)
        XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: true), .none)
        XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: false, cursorVisible: false), .none)
        XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: true, cursorVisible: false), .resumeManualLock)
        policy.didStartLock(automatic: false, cursorVisible: false)
        XCTAssertFalse(policy.manualPaused)
        XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: false), .pauseManualLock)
        policy.didEndLock(userInitiated: false)
        policy.didEndLock(userInitiated: true)
        XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: true, cursorVisible: false), .none)
    }

    func testEscapeHoldSurvivesMenuAppearingBeforeDeadline() {
        for automatic in [false, true] {
            var policy = AutoMouseLockPolicy()
            policy.didStartLock(automatic: automatic, cursorVisible: false)
            XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: false, cursorVisible: true, escapeHeld: true), .none)
            XCTAssertFalse(policy.manualPaused)
            var shortPress = policy
            XCTAssertEqual(shortPress.onHostRelativeMouse(active: false, canAutoLock: false), automatic ? .stopAutoLock : .pauseManualLock)
            policy.didEndLock(userInitiated: true)
            XCTAssertEqual(policy.onHostRelativeMouse(active: false, canAutoLock: true, cursorVisible: false), .none)
        }
    }

    func testCaptureCancellationDoesNotRearmUntilHostExits() {
        var policy = AutoMouseLockPolicy()
        XCTAssertEqual(Scan.forHIDUsage(0x29), Scan.esc)
        policy.didStartLock(automatic: false, cursorVisible: false)
        XCTAssertEqual(policy.onHostRelativeMouse(active: true, canAutoLock: false), .none)
        policy.didEndLock(userInitiated: true)
        XCTAssertFalse(policy.manualPaused)
        XCTAssertEqual(policy.onHostRelativeMouse(active: true, canAutoLock: true, cursorVisible: false), .none)
        policy.reset()
        XCTAssertEqual(policy, AutoMouseLockPolicy())
        XCTAssertEqual(policy.onHostRelativeMouse(active: true, canAutoLock: true), .startAutoLock)
    }

    // MARK: - AutoUnlockPolicy

    func testAutoUnlockPolicyTriggersOncePerLockCycle() {
        var policy = AutoUnlockPolicy()

        XCTAssertFalse(policy.onLockState(locked: true, canUnlock: false, hasAutoCredential: true))
        XCTAssertFalse(policy.onLockState(locked: true, canUnlock: true, hasAutoCredential: false))

        // First eligible lock event triggers auto-unlock.
        XCTAssertTrue(policy.onLockState(locked: true, canUnlock: true, hasAutoCredential: true))
        // Repeated lock state in the same cycle does not re-send.
        XCTAssertFalse(policy.onLockState(locked: true, canUnlock: true, hasAutoCredential: true))

        // Unlocking re-arms for the next lock cycle.
        XCTAssertFalse(policy.onLockState(locked: false, canUnlock: false, hasAutoCredential: true))
        XCTAssertTrue(policy.onLockState(locked: true, canUnlock: true, hasAutoCredential: true))
    }

    func testAutoUnlockFailureMessages() {
        XCTAssertTrue(AutoUnlockPolicy.failureMessage(reason: 2, isEnglish: false).contains("后台服务"))
        XCTAssertTrue(AutoUnlockPolicy.failureMessage(reason: 2, isEnglish: true).contains("background service"))
        XCTAssertTrue(AutoUnlockPolicy.failureMessage(reason: 3, isEnglish: true).contains("rate-limited"))
        XCTAssertTrue(AutoUnlockPolicy.failureMessage(reason: 4, isEnglish: true).contains("time"))
        XCTAssertTrue(AutoUnlockPolicy.failureMessage(reason: 5, isEnglish: true).contains("PIN"))
    }

    // MARK: - VpnRouteClassifier & DoctorReportAdapter

    func testVpnWarningOnlyWhileWaitingForDirectOrOnSlowRelay() {
        XCTAssertTrue(VpnRouteClassifier.shouldWarnInSession(vpnActive: true, defaultRoute: true, path: "public", rttMs: 0))
        XCTAssertTrue(VpnRouteClassifier.shouldWarnInSession(vpnActive: true, defaultRoute: true, path: "relay", rttMs: 150))
        XCTAssertFalse(VpnRouteClassifier.shouldWarnInSession(vpnActive: true, defaultRoute: true, path: "relay", rttMs: 149))
        XCTAssertFalse(VpnRouteClassifier.shouldWarnInSession(vpnActive: true, defaultRoute: true, path: "direct", rttMs: 250))
        XCTAssertFalse(VpnRouteClassifier.shouldWarnInSession(vpnActive: false, defaultRoute: nil, path: "public", rttMs: 200))
        XCTAssertFalse(VpnRouteClassifier.shouldWarnInSession(vpnActive: true, defaultRoute: false, path: "relay", rttMs: 200))
        XCTAssertFalse(VpnRouteClassifier.shouldWarnInSession(vpnActive: true, defaultRoute: nil, path: "public", rttMs: 200))
    }

    func testVpnRouteClassifierDetectsTunnelInterfacesAndDefaultRoute() {
        XCTAssertTrue(VpnRouteClassifier.isTunnelInterfaceName("utun3"))
        XCTAssertTrue(VpnRouteClassifier.isTunnelInterfaceName("ipsec0"))
        XCTAssertFalse(VpnRouteClassifier.isTunnelInterfaceName("en0"))

        XCTAssertNil(VpnRouteClassifier.inferDefaultRoute(hasVpn: false, usesOtherInterface: true, activeInterfaceNames: ["utun3"]))
        XCTAssertEqual(
            VpnRouteClassifier.inferDefaultRoute(hasVpn: true, usesOtherInterface: false, activeInterfaceNames: ["en0", "utun4"]),
            true
        )
        XCTAssertEqual(
            VpnRouteClassifier.inferDefaultRoute(hasVpn: true, usesOtherInterface: false, activeInterfaceNames: ["en0"]),
            false
        )
    }

    func testDoctorReportAdapterRewritesAndroidHintsAndExtractsAiContext() {
        let raw = NetworkCheckReport(
            ok: false,
            level: .warn,
            summary: "检测到系统代理 VPN（接管默认路由），最简单零规则解法：在 Clash / v2rayNG / NekoBox 的「分应用代理」里把本应用设为绕过代理",
            elapsedMs: 120,
            checks: [
                NetworkCheckItem(
                    id: "vpn",
                    level: .warn,
                    title: "这台手机网络",
                    value: "VPN",
                    detail: "将本应用加入分应用白名单后重试"
                )
            ],
            plainText: "app=Remote Control Android 1.3.7\n--- AI 诊断上下文 ---\nkey=val\n",
            aiContext: ""
        )

        let adapted = DoctorReportAdapter.adaptReport(raw, platform: "iPadOS", isPad: true)
        XCTAssertTrue(adapted.summary.contains("DIRECT"))
        XCTAssertFalse(adapted.summary.contains("分应用代理"))
        XCTAssertEqual(adapted.checks.first?.title, "这台设备网络")
        XCTAssertTrue(adapted.plainText.contains("app=Remote Control iPadOS 1.3.7"))

        let aiOnly = DoctorReportAdapter.aiContextOnly(adapted)
        XCTAssertEqual(aiOnly, "--- AI 诊断上下文 ---\nkey=val")

        let copyable = DoctorReportAdapter.copyableReport(adapted, localNetworkDenied: true, isEnglish: false)
        XCTAssertTrue(copyable.contains("本地网络权限"))
    }
}
