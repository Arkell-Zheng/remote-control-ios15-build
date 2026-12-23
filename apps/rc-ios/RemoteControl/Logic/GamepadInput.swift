enum GamepadDriver: Int {
    case unknown = -1, missing, installing, installed, failed
    var canInstall: Bool { self == .missing || self == .failed }
}

struct GamepadSlots<ID: Hashable> {
    private(set) var assigned: [ID: UInt8] = [:]
    var mask: UInt8 { assigned.values.reduce(0) { $0 | (1 << $1) } }

    mutating func reconcile(_ ids: [ID]) {
        assigned = assigned.filter { ids.contains($0.key) }
        for id in ids where assigned[id] == nil {
            guard let slot = (UInt8(0)..<4).first(where: { !assigned.values.contains($0) }) else { break }
            assigned[id] = slot
        }
    }
}

struct GamepadInput: Equatable {
    var buttons: UInt16 = 0
    var lt: UInt8 = 0, rt: UInt8 = 0
    var lx: Int16 = 0, ly: Int16 = 0, rx: Int16 = 0, ry: Int16 = 0

    enum Button: UInt16 {
        case up = 1, down = 2, left = 4, right = 8, start = 16, back = 32
        case leftStick = 64, rightStick = 128, leftShoulder = 256, rightShoulder = 512, guide = 1024
        case a = 4096, b = 8192, x = 16384, y = 32768
    }

    mutating func press(_ button: Button, _ pressed: Bool) {
        if pressed { buttons |= button.rawValue }
    }

    // Apple and XInput both use positive Y for up. Do not apply Android's Y inversion.
    static func axis(_ value: Float) -> Int16 {
        guard value.isFinite, abs(value) > 0.05 else { return 0 }
        let magnitude = (min(abs(value), 1) - 0.05) / 0.95
        return Int16((magnitude * (value < 0 ? -32768 : 32767)).rounded())
    }

    static func trigger(_ value: Float) -> UInt8 {
        guard value.isFinite else { return 0 }
        return UInt8((min(max(value, 0), 1) * 255).rounded())
    }

    func needsImmediateSend(after previous: Self) -> Bool {
        buttons != previous.buttons || (lt == 0 && previous.lt != 0) || (rt == 0 && previous.rt != 0) ||
            (lx == 0 && previous.lx != 0) || (ly == 0 && previous.ly != 0) ||
            (rx == 0 && previous.rx != 0) || (ry == 0 && previous.ry != 0)
    }
}
