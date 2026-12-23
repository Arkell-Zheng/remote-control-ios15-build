/// Direct mode never owns a second draft. Only a committed UIKit buffer may go on the wire.
struct DirectIme: Hashable {
    let session: UInt64
    let epoch: UInt64

    enum Action: Equatable {
        case wait, discard, reject
        case send([DraftWireChunks.Segment])
    }

    func action(text: String, marked: Bool, current: DirectIme?) -> Action {
        guard self == current, session != 0 else { return .discard }
        guard !marked, !text.isEmpty else { return .wait }
        guard !text.utf8.contains(0), let segments = DraftWireChunks.segments(text) else { return .reject }
        return .send(segments)
    }
}
