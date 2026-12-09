import AppKit
import XCTest
@testable import Basa

/// The math and emoji dialogs edit source text, so their field editor must not replace what is typed.
@MainActor
final class MacDialogsTests: XCTestCase {
    func testFieldEditorOfTheDialogFieldIsNotAutoCorrected() throws {
        let field = RawTextField(frame: NSRect(x: 0, y: 0, width: 420, height: 24))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 440, height: 60), styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView?.addSubview(field)
        field.stringValue = "x = 'a' -- \"b\""
        XCTAssertTrue(window.makeFirstResponder(field), "the field did not take the focus")
        let editor = try XCTUnwrap(window.fieldEditor(false, for: field) as? NSTextView, "the field has no field editor")
        XCTAssertFalse(editor.isAutomaticQuoteSubstitutionEnabled, "smart quotes are on")
        XCTAssertFalse(editor.isAutomaticDashSubstitutionEnabled, "smart dashes are on")
        XCTAssertFalse(editor.isAutomaticTextReplacementEnabled)
        XCTAssertFalse(editor.isAutomaticSpellingCorrectionEnabled)
        XCTAssertFalse(editor.isAutomaticLinkDetectionEnabled)
        XCTAssertFalse(editor.isContinuousSpellCheckingEnabled)
    }

    func testAPlainTextFieldKeepsTheSystemDefaultsSoTheTestSeesTheDifference() throws {
        // negative control of the test above: an ordinary NSTextField's editor starts with the system's settings
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 420, height: 24))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 440, height: 60), styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView?.addSubview(field)
        XCTAssertTrue(window.makeFirstResponder(field))
        let editor = try XCTUnwrap(window.fieldEditor(false, for: field) as? NSTextView)
        XCTAssertTrue(editor.isAutomaticQuoteSubstitutionEnabled || editor.isAutomaticDashSubstitutionEnabled || editor.isAutomaticSpellingCorrectionEnabled,
                      "an ordinary field's editor has every substitution off already, so the test above proves nothing")
    }
}
