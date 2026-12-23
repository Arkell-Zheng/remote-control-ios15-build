import CoreGraphics

/// Each sample includes stationary fingers. A released slot is reusable only in the next sample.
struct NativeTouchFrame<ID: Hashable> {
    enum Phase: UInt8 { case down = 1, move, up, cancel }
    struct Contact: Equatable {
        let slot: UInt8
        var phase: Phase
        var point: CGPoint
    }

    private var active: [ID: Contact] = [:]
    private var holdAnchor: CGPoint?
    var holding: Bool { holdAnchor != nil }
    var isEmpty: Bool { active.isEmpty }

    // Windows injects UP at the last MOVE, not the coordinates in UP. UIKit can deliver
    // the last movement only in touchesEnded, including for multiple simultaneous lifts.
    mutating func finalMove(_ samples: [(ID, CGPoint)]) -> [Contact]? {
        let moved = samples.contains { id, point in
            guard let old = active[id], point.x.isFinite, point.y.isFinite else { return false }
            return old.point != stabilized(point)
        }
        return moved ? update(samples, phase: .move) : nil
    }

    private func stabilized(_ point: CGPoint) -> CGPoint {
        // Match Android's press-and-hold tolerance in 16-bit stream coordinates.
        guard let anchor = holdAnchor, abs(point.x - anchor.x) * 65535 <= 180,
              abs(point.y - anchor.y) * 65535 <= 180 else { return point }
        return anchor
    }

    mutating func update(_ samples: [(ID, CGPoint)], phase: Phase) -> [Contact]? {
        var changed = false
        for (id, p) in samples {
            guard p.x.isFinite, p.y.isFinite else { continue }
            if phase == .down {
                guard active[id] == nil,
                      let slot = (UInt8(0)..<10).first(where: { slot in !active.values.contains { $0.slot == slot } }) else { continue }
                active[id] = Contact(slot: slot, phase: .down, point: p)
                holdAnchor = active.count == 1 ? p : nil
            } else {
                guard var contact = active[id] else { continue }
                contact.point = stabilized(p)
                if phase != .move || contact.point != holdAnchor { holdAnchor = nil }
                contact.phase = phase
                active[id] = contact
            }
            changed = true
        }
        guard changed else { return nil }
        let frame = active.values.sorted { $0.slot < $1.slot }
        for (id, contact) in active {
            switch contact.phase {
            case .up, .cancel: active.removeValue(forKey: id)
            case .down: active[id]?.phase = .move
            case .move: break
            }
        }
        return frame
    }

    mutating func cancelAll() -> Bool {
        guard !active.isEmpty else { return false }
        holdAnchor = nil
        active.removeAll(keepingCapacity: true)
        return true
    }
}

typealias FingerFrame = NativeTouchFrame<ObjectIdentifier>
