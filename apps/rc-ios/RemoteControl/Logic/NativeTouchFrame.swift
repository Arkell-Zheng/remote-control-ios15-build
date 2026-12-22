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
    var isEmpty: Bool { active.isEmpty }

    mutating func update(_ samples: [(ID, CGPoint)], phase: Phase) -> [Contact]? {
        var changed = false
        for (id, p) in samples {
            guard p.x.isFinite, p.y.isFinite else { continue }
            if phase == .down {
                guard active[id] == nil,
                      let slot = (UInt8(0)..<10).first(where: { slot in !active.values.contains { $0.slot == slot } }) else { continue }
                active[id] = Contact(slot: slot, phase: .down, point: p)
            } else {
                guard var contact = active[id] else { continue }
                contact.point = p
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
        active.removeAll(keepingCapacity: true)
        return true
    }
}

typealias FingerFrame = NativeTouchFrame<ObjectIdentifier>
