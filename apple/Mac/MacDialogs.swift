import AppKit

@MainActor
final class MacDialogs: BridgeFeature {
    unowned let host: PageHost
    init(host: PageHost) { self.host = host }

    static func present(_ dialog: EditorDialog, in window: NSWindow) async -> Any? {
        let alert = NSAlert()
        alert.messageText = dialog.title
        alert.informativeText = dialog.body
        alert.alertStyle = dialog.danger ? .warning : .informational
        alert.window.setAccessibilityIdentifier("dialog.\(dialog.kind.rawValue)")
        let ok = alert.addButton(withTitle: dialog.confirmLabel)
        ok.setAccessibilityIdentifier("dialog.ok")
        let cancel = alert.addButton(withTitle: String(localized: "Cancel"))
        cancel.setAccessibilityIdentifier("dialog.cancel")
        cancel.keyEquivalent = "\u{1b}"

        var textView: NSTextView?
        var textField: NSTextField?
        switch dialog.kind {
        case .confirm:
            break
        case .source:
            let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 520, height: 260))
            scroll.hasVerticalScroller = true
            scroll.borderType = .bezelBorder
            let text = NSTextView(frame: scroll.contentView.bounds)
            text.setAccessibilityIdentifier("dialog.source.text")
            text.font = .monospacedSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
            // The dialog edits raw Markdown or HTML: typed quotes, dashes and text must reach the file unchanged.
            RawTextInput.configure(text)
            text.string = dialog.value
            text.isVerticallyResizable = true
            text.autoresizingMask = [.width]
            text.textContainer?.containerSize = NSSize(width: scroll.contentSize.width, height: .greatestFiniteMagnitude)
            text.textContainer?.widthTracksTextView = true
            scroll.documentView = text
            alert.accessoryView = scroll
            textView = text
        case .math, .emoji:
            // A formula or an emoji name is not prose: smart quotes and dashes would change what the page stores.
            let field = RawTextField(frame: NSRect(x: 0, y: 0, width: 420, height: 24))
            field.stringValue = dialog.value
            if dialog.kind == .math {
                field.font = .monospacedSystemFont(ofSize: NSFont.systemFontSize, weight: .regular)
            }
            alert.accessoryView = field
            textField = field
        }

        let response = await withCheckedContinuation { continuation in
            alert.beginSheetModal(for: window) { response in continuation.resume(returning: response) }
            if let input = (textView as NSResponder?) ?? textField { alert.window.makeFirstResponder(input) }
        }
        guard response == .alertFirstButtonReturn else { return nil }
        if dialog.kind == .confirm { return true }
        return textView?.string ?? textField?.stringValue
    }
}

/// The settings of a text input that holds source text, not prose: nothing the user types is replaced.
@MainActor
enum RawTextInput {
    static func configure(_ text: NSTextView) {
        text.isAutomaticQuoteSubstitutionEnabled = false
        text.isAutomaticDashSubstitutionEnabled = false
        text.isAutomaticTextReplacementEnabled = false
        text.isAutomaticSpellingCorrectionEnabled = false
        text.isAutomaticLinkDetectionEnabled = false
        text.isAutomaticDataDetectionEnabled = false
        text.isAutomaticTextCompletionEnabled = false
        text.isContinuousSpellCheckingEnabled = false
        text.isGrammarCheckingEnabled = false
    }
}

/// A single-line field whose editing is not corrected: the field editor that edits it (an `NSTextView` the window
/// shares between its fields) gets `RawTextInput`'s settings each time the field starts editing.
final class RawTextField: NSTextField {
    override class var cellClass: AnyClass? {
        get { RawTextFieldCell.self }
        set {}
    }
}

final class RawTextFieldCell: NSTextFieldCell {
    override func setUpFieldEditorAttributes(_ textObj: NSText) -> NSText {
        let editor = super.setUpFieldEditorAttributes(textObj)
        if let text = editor as? NSTextView { MainActor.assumeIsolated { RawTextInput.configure(text) } }
        return editor
    }
}
