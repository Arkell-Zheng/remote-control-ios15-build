import Foundation

/// Non-secret metadata stored per host for the Auto-Unlock vault.
struct UnlockCredentialMeta: Codable, Equatable {
    var isPin: Bool
    var auto: Bool
}

/// Pure Auto-Unlock state machine and protocol reason formatter.
/// Mirrors Android's `RcViewModel` lock-state / unlock-result handling.
struct AutoUnlockPolicy: Equatable {
    private(set) var remoteLocked = false
    private(set) var remoteCanUnlock = false
    private(set) var autoUnlockSent = false

    mutating func reset() {
        remoteLocked = false
        remoteCanUnlock = false
        autoUnlockSent = false
    }

    /// Updates lock state from `on_lock_state`. Returns `true` when the client should
    /// automatically send the stored unlock credential for this session.
    mutating func onLockState(locked: Bool, canUnlock: Bool, hasAutoCredential: Bool) -> Bool {
        remoteLocked = locked
        remoteCanUnlock = canUnlock
        if !locked {
            autoUnlockSent = false
            return false
        }
        if canUnlock && !autoUnlockSent && hasAutoCredential {
            autoUnlockSent = true
            return true
        }
        return false
    }

    /// Maps `UNLOCK_*` failure reason codes from `rc-proto` to user-facing messages.
    static func failureMessage(reason: UInt8, isEnglish: Bool) -> String {
        switch reason {
        case 2: // UNLOCK_DISABLED
            return isEnglish ? "Remote unlock unavailable. Check the Windows background service and session permissions." : "无法远程解锁，请检查 Windows 后台服务和会话权限。"
        case 3: // UNLOCK_RATE_LIMITED
            return isEnglish ? "Unlock rate-limited, try again shortly" : "解锁尝试过于频繁，请稍后重试"
        case 4: // UNLOCK_CURTAIN_TIMEOUT
            return isEnglish ? "Lock screen did not respond in time" : "等待锁屏输入框超时"
        case 5: // UNLOCK_STILL_LOCKED
            return isEnglish ? "Unlock failed — check your PIN or password" : "自动解锁未成功，请核对 PIN 或密码"
        default:
            return isEnglish ? "Unlock failed" : "远程解锁失败"
        }
    }
}
