import Foundation

/// Pure state tracker for remote Auto-IME tap probes (`Msg::ImeTapUp` / `Msg::ImeProbe`
/// paired with `on_ime_target`). Zero is reserved for resetting state on takeover.
struct AutoImePolicy: Equatable {
    enum Action: Equatable {
        case none
        case openKeyboard
        case closeKeyboard
    }

    private(set) var lastSentSeq: UInt32 = 0
    private(set) var activeField: UInt32 = 0

    mutating func nextSequence() -> UInt32 {
        lastSentSeq = lastSentSeq == UInt32.max ? 1 : lastSentSeq + 1
        return lastSentSeq
    }

    mutating func reset() {
        activeField = 0
    }

    /// Evaluates an `on_ime_target(seq, field)` reply from the host.
    /// - `(0, 0)` clears tracked field state without forcing UI open.
    /// - Stale replies (`seq != lastSentSeq`) are ignored.
    /// - Nonzero `field` requests opening the system keyboard; `0` requests closing an auto-opened one.
    mutating func onTarget(seq: UInt32, field: UInt32, enabled: Bool) -> Action {
        if seq == 0 && field == 0 {
            activeField = 0
            return .none
        }
        guard enabled, seq != 0, seq == lastSentSeq else { return .none }
        let wasActive = activeField != 0
        activeField = field
        if field != 0 {
            return .openKeyboard
        }
        return wasActive ? .closeKeyboard : .none
    }
}
