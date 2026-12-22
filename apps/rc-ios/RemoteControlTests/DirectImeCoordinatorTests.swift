import SwiftUI
import UIKit
import XCTest

final class DirectImeCoordinatorTests: XCTestCase {
    /// Exercise the actual UIKit delegate without requiring a keyboard extension or a host app.
    private final class Field: UITextField {
        var composing = false
        override var isFirstResponder: Bool { true }
        override var markedTextRange: UITextRange? {
            composing ? textRange(from: beginningOfDocument, to: endOfDocument) : nil
        }
    }

    @MainActor
    func testCandidateIsConsumedOnceAndRetiredFieldCannotForwardKeys() throws {
        let identity = DirectIme(session: 2, epoch: 1)
        var current: DirectIme? = identity
        var composing = false
        var actions: [DirectIme.Action] = []
        var keys: [Int] = []
        let editor = DraftTextField(
            placeholder: "", direct: identity, currentDirect: { current }, onDirectCommit: { actions.append($0) },
            text: .constant(""), isFocused: .constant(true),
            isComposing: Binding(get: { composing }, set: { composing = $0 }),
            modifierActive: { false }, onModifierText: { _ in XCTFail() },
            onEmptyBackspace: { keys.append(Scan.backspace) }, onSubmit: { keys.append(Scan.enter) }
        )
        let delegate = editor.makeCoordinator()
        let field = Field()
        field.text = "pin"
        field.composing = true
        XCTAssertNotNil(field.markedTextRange)
        delegate.editingChanged(field)
        delegate.handleEmptyBackspace()
        XCTAssertFalse(delegate.textFieldShouldReturn(field))
        XCTAssertTrue(composing)
        XCTAssertTrue(actions.isEmpty && keys.isEmpty)
        field.text = "拼"
        field.composing = false
        delegate.textFieldDidChangeSelection(field)
        delegate.editingChanged(field)
        XCTAssertEqual(actions, [.send([.text("拼")])])
        XCTAssertEqual(field.text, "")
        XCTAssertFalse(composing)
        delegate.handleEmptyBackspace()
        XCTAssertFalse(delegate.textFieldShouldReturn(field))
        current = DirectIme(session: 2, epoch: 2)
        field.text = "stale"
        delegate.editingChanged(field)
        delegate.handleEmptyBackspace()
        XCTAssertFalse(delegate.textFieldShouldReturn(field))
        XCTAssertEqual(actions.count, 1)
        XCTAssertEqual(keys, [Scan.backspace, Scan.enter])
    }

    @MainActor
    func testDraftNeverUsesDirectCommit() {
        var draft = "unsent"
        let editor = DraftTextField(
            placeholder: "", direct: nil, currentDirect: { nil }, onDirectCommit: { _ in XCTFail() },
            text: Binding(get: { draft }, set: { draft = $0 }), isFocused: .constant(true),
            isComposing: .constant(false), modifierActive: { false }, onModifierText: { _ in XCTFail() },
            onEmptyBackspace: { XCTFail() }, onSubmit: { XCTFail() }
        )
        let delegate = editor.makeCoordinator()
        let field = Field()
        delegate.syncText(to: field)
        XCTAssertEqual(field.text, "unsent")
        field.text = "unsent draft"
        delegate.editingChanged(field)
        XCTAssertEqual(draft, "unsent draft")
        delegate.handleEmptyBackspace()
    }
}
