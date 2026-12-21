/// Host-driven capture and explicit iPad capture share a single UIKit pointer lock.
struct AutoMouseLockPolicy: Equatable {
    enum Action: Equatable {
        case none, startAutoLock, stopAutoLock, pauseManualLock, resumeManualLock
    }

    private(set) var hostRequested = false
    private(set) var isLocked = false
    private(set) var lockedAutomatically = false
    private(set) var suppressedUntilHostReleases = false
    private(set) var manualPaused = false
    private var manualSawHidden = false

    mutating func onHostRelativeMouse(active: Bool, canAutoLock: Bool, cursorVisible: Bool = true, escapeHeld: Bool = false) -> Action {
        hostRequested = active
        if !active { suppressedUntilHostReleases = false }
        if isLocked {
            if !lockedAutomatically && !cursorVisible { manualSawHidden = true }
            // A game can open its menu on Esc-down, before the user's one-second hold ends.
            if escapeHeld { return .none }
            if lockedAutomatically { return active ? .none : .stopAutoLock }
            // Starting on an ordinary desktop must not immediately release a manual lock.
            if !active && manualSawHidden && cursorVisible {
                manualPaused = true
                return .pauseManualLock
            }
            return .none
        }
        guard canAutoLock, !suppressedUntilHostReleases else { return .none }
        if manualPaused && (active || !cursorVisible) { return .resumeManualLock }
        return active ? .startAutoLock : .none
    }

    mutating func didStartLock(automatic: Bool, cursorVisible: Bool = true) {
        isLocked = true
        lockedAutomatically = automatic
        manualPaused = false
        manualSawHidden = !automatic && !cursorVisible
        if !automatic { suppressedUntilHostReleases = false }
    }

    mutating func didEndLock(userInitiated: Bool) {
        isLocked = false
        lockedAutomatically = false
        manualSawHidden = false
        if userInitiated {
            manualPaused = false
            suppressedUntilHostReleases = hostRequested
        }
    }

    mutating func reset() { self = Self() }
}
