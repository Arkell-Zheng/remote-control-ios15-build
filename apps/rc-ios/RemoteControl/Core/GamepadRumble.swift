import CoreHaptics
import GameController

/// One short, cancellable pulse per motor. A lost stop packet cannot leave a motor running.
@MainActor
final class GamepadRumble {
    private let device: GCDeviceHaptics
    private var engines: [GCHapticsLocality: CHHapticEngine] = [:]
    private var players: [GCHapticsLocality: CHHapticPatternPlayer] = [:]

    init(_ device: GCDeviceHaptics) { self.device = device }

    func play(large: UInt8, small: UInt8) {
        let supported = device.supportedLocalities
        if supported.contains(.leftHandle) && supported.contains(.rightHandle) {
            pulse(.leftHandle, strength: large, sharpness: 0.2)
            pulse(.rightHandle, strength: small, sharpness: 0.85)
        } else {
            pulse(.default, strength: max(large, small), sharpness: large >= small ? 0.2 : 0.85)
        }
    }

    private func pulse(_ locality: GCHapticsLocality, strength: UInt8, sharpness: Float) {
        try? players.removeValue(forKey: locality)?.stop(atTime: CHHapticTimeImmediate)
        guard strength != 0 else { return }
        do {
            guard let engine = engines[locality] ?? device.createEngine(withLocality: locality) else { return }
            engines[locality] = engine
            engine.isAutoShutdownEnabled = true
            try engine.start()
            let event = CHHapticEvent(eventType: .hapticContinuous, parameters: [
                CHHapticEventParameter(parameterID: .hapticIntensity, value: Float(strength) / 255),
                CHHapticEventParameter(parameterID: .hapticSharpness, value: sharpness)
            ], relativeTime: 0, duration: 0.18)
            let pattern = try CHHapticPattern(events: [event], parameters: [])
            let player = try engine.makePlayer(with: pattern)
            try player.start(atTime: CHHapticTimeImmediate)
            players[locality] = player
        } catch {
            engines.removeValue(forKey: locality)?.stop(completionHandler: nil)
        }
    }

    func stop() {
        for player in players.values { try? player.stop(atTime: CHHapticTimeImmediate) }
        for engine in engines.values { engine.stop(completionHandler: nil) }
        players.removeAll()
        engines.removeAll()
    }
}
