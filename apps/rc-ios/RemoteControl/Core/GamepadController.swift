import GameController
import UIKit
import Combine

/// One owner across fullscreen transitions. Device presence stays visible in the options sheet,
/// but only a live, foreground session can own the event handlers or receive rumble.
@MainActor
final class GamepadController: NSObject, ObservableObject {
    @Published private(set) var names: [String] = []
    private weak var model: AppModel?
    private var owner: UUID?
    private var token: UInt64?
    private var slots = GamepadSlots<ObjectIdentifier>()
    private var devices: [UInt8: GCController] = [:]
    private var motors: [UInt8: GamepadRumble] = [:]
    private var last: [UInt8: GamepadInput] = [:]
    private var pending: [UInt8: GamepadInput] = [:]
    private var flush: DispatchWorkItem?
    private var generation: UInt64 = 0

    override init() {
        super.init()
        let center = NotificationCenter.default
        for name in [Notification.Name.GCControllerDidConnect, .GCControllerDidDisconnect, UIApplication.didBecomeActiveNotification] {
            center.addObserver(self, selector: #selector(refresh), name: name, object: nil)
        }
        center.addObserver(self, selector: #selector(suspendInput), name: UIApplication.willResignActiveNotification, object: nil)
    }

    func attach(_ model: AppModel, owner: UUID) {
        self.owner = owner
        self.model = model
        refresh()
    }

    func detach(owner: UUID) {
        // A fading SessionView can disappear after its replacement already attached.
        guard owner == self.owner else { return }
        suspendInput()
        self.owner = nil
        model = nil
    }

    @objc func refresh() {
        guard let model else { return }
        let connected = GCController.controllers().filter { $0.extendedGamepad != nil }
        slots.reconcile(connected.map { ObjectIdentifier($0) })
        var next: [UInt8: GCController] = [:]
        for pad in connected {
            if let slot = slots.assigned[ObjectIdentifier(pad)] { next[slot] = pad }
        }
        let labels = next.keys.sorted().map { slot in "P\(slot + 1) · \(next[slot]?.vendorName ?? "Gamepad")" }
        if labels != names { names = labels }
        guard let current = model.gamepadSessionToken, UIApplication.shared.applicationState == .active else {
            suspendInput()
            return
        }
        if token != current { suspendInput() }
        guard token == nil || devices.count != next.count || next.contains(where: { devices[$0.key] !== $0.value }) else { return }
        // Only detach changed slots. A disconnect must not renumber the remaining players.
        clearPending()
        for (slot, old) in devices where next[slot] !== old {
            old.extendedGamepad?.valueChangedHandler = nil
            motors.removeValue(forKey: slot)?.stop()
        }
        let previous = devices
        devices = next
        token = current
        last.removeAll()
        if next.isEmpty && !previous.isEmpty { unplug(current) }
        let epoch = generation
        for (slot, controller) in next {
            guard let pad = controller.extendedGamepad else { continue }
            controller.handlerQueue = .main
            pad.valueChangedHandler = { [weak self] pad, _ in
                guard let self, self.generation == epoch, self.devices[slot]?.extendedGamepad === pad else { return }
                self.changed(Self.snapshot(pad), slot: slot)
            }
            send(Self.snapshot(pad), slot: slot)
        }
    }

    private var accepting: Bool {
        guard let token else { return false }
        return model?.gamepadSessionToken == token && UIApplication.shared.applicationState == .active
    }

    private func changed(_ state: GamepadInput, slot: UInt8) {
        guard accepting else { return }
        let old = last[slot] ?? GamepadInput()
        if state == old { pending[slot] = nil; return }
        if state.needsImmediateSend(after: old) {
            pending[slot] = nil
            send(state, slot: slot)
            return
        }
        // Coalesce analog motion only. Button edges and returns to neutral are never deferred.
        pending[slot] = state
        guard flush == nil else { return }
        let epoch = generation
        let work = DispatchWorkItem { [weak self] in
            guard let self, self.generation == epoch else { return }
            self.flush = nil
            let batch = self.pending
            self.pending.removeAll(keepingCapacity: true)
            for (slot, value) in batch { self.send(value, slot: slot) }
        }
        flush = work
        DispatchQueue.main.asyncAfter(deadline: .now() + .milliseconds(8), execute: work)
    }

    private func send(_ state: GamepadInput, slot: UInt8) {
        guard accepting, let token, devices[slot] != nil else { return }
        model?.bridge.gamepad(state, slot: slot, mask: slots.mask, sessionToken: token)
        last[slot] = state
    }

    func rumble(_ session: UInt64, slot: Int, large: UInt8, small: UInt8) {
        guard accepting, token == session, model?.gamepadRumbleEnabled == true,
              let id = UInt8(exactly: slot), let haptics = devices[id]?.haptics else { return }
        if motors[id] == nil { motors[id] = GamepadRumble(haptics) }
        motors[id]?.play(large: large, small: small)
    }

    func stopRumble() {
        for motor in motors.values { motor.stop() }
        motors.removeAll()
    }

    private func clearPending() {
        generation &+= 1
        flush?.cancel()
        flush = nil
        pending.removeAll()
    }

    private func unplug(_ token: UInt64) {
        model?.bridge.gamepad(GamepadInput(), slot: 0, mask: 0, sessionToken: token)
    }

    @objc func suspendInput() {
        clearPending()
        stopRumble()
        for pad in devices.values { pad.extendedGamepad?.valueChangedHandler = nil }
        if let token, !devices.isEmpty { unplug(token) }
        devices.removeAll()
        last.removeAll()
        token = nil
    }

    private static func snapshot(_ pad: GCExtendedGamepad) -> GamepadInput {
        var state = GamepadInput()
        state.press(.up, pad.dpad.up.isPressed)
        state.press(.down, pad.dpad.down.isPressed)
        state.press(.left, pad.dpad.left.isPressed)
        state.press(.right, pad.dpad.right.isPressed)
        state.press(.a, pad.buttonA.isPressed)
        state.press(.b, pad.buttonB.isPressed)
        state.press(.x, pad.buttonX.isPressed)
        state.press(.y, pad.buttonY.isPressed)
        state.press(.start, pad.buttonMenu.isPressed)
        state.press(.back, pad.buttonOptions?.isPressed == true)
        state.press(.guide, pad.buttonHome?.isPressed == true)
        state.press(.leftStick, pad.leftThumbstickButton?.isPressed == true)
        state.press(.rightStick, pad.rightThumbstickButton?.isPressed == true)
        state.press(.leftShoulder, pad.leftShoulder.isPressed)
        state.press(.rightShoulder, pad.rightShoulder.isPressed)
        state.lt = GamepadInput.trigger(pad.leftTrigger.value)
        state.rt = GamepadInput.trigger(pad.rightTrigger.value)
        state.lx = GamepadInput.axis(pad.leftThumbstick.xAxis.value)
        state.ly = GamepadInput.axis(pad.leftThumbstick.yAxis.value)
        state.rx = GamepadInput.axis(pad.rightThumbstick.xAxis.value)
        state.ry = GamepadInput.axis(pad.rightThumbstick.yAxis.value)
        return state
    }
}
