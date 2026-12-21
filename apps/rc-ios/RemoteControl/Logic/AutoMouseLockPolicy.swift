/// Pure state machine governing host-driven automatic relative mouse lock on iPad.
/// Mirrors Android's AutoGameMousePolicy semantics:
/// - Auto-locks when the host enters relative mouse mode and pointer lock is available.
/// - Auto-unlocks when the host exits relative mouse mode, without disturbing a manual lock.
/// - Suppresses re-locking after a user-initiated unlock (Esc / Unlock button) until the
///   host exits and re-enters relative mode, the user manually locks, or the session resets.
struct AutoMouseLockPolicy: Equatable {
    enum Action: Equatable {
        case none
        case startAutoLock
        case stopAutoLock
    }

    private(set) var hostRequested = false
    private(set) var isLocked = false
    private(set) var lockedAutomatically = false
    private(set) var suppressedUntilHostReleases = false

    mutating func onHostRelativeMouse(active: Bool, canAutoLock: Bool) -> Action {
        if active {
            hostRequested = true
            if !isLocked && !suppressedUntilHostReleases && canAutoLock {
                return .startAutoLock
            }
            return .none
        }

        hostRequested = false
        suppressedUntilHostReleases = false
        if isLocked && lockedAutomatically {
            return .stopAutoLock
        }
        return .none
    }

    mutating func didStartLock(automatic: Bool) {
        isLocked = true
        lockedAutomatically = automatic
        if !automatic {
            suppressedUntilHostReleases = false
        }
    }

    mutating func didEndLock(userInitiated: Bool) {
        isLocked = false
        lockedAutomatically = false
        if userInitiated {
            if hostRequested {
                suppressedUntilHostReleases = true
            }
        } else {
            hostRequested = false
            suppressedUntilHostReleases = false
        }
    }

    mutating func reset() {
        hostRequested = false
        isLocked = false
        lockedAutomatically = false
        suppressedUntilHostReleases = false
    }
}
