import SwiftUI

/// Keep the IME's provisional range in UIKit. Only committed text enters the saved draft.
struct AssistantComposer: UIViewRepresentable {
    let session: AssistantSession
    @Binding var focused: Bool
    @Binding var marked: Bool
    let submit: () -> Void

    final class Field: UITextView {
        var submit: (() -> Void)?

        override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            if markedTextRange == nil, let key = presses.first?.key {
                if key.keyCode == .keyboardEscape { resignFirstResponder(); return }
                if key.keyCode == .keyboardReturnOrEnter {
                    if key.modifierFlags.contains(.shift) { insertText("\n") }
                    else { submit?() }
                    return
                }
            }
            super.pressesBegan(presses, with: event)
        }
    }

    @MainActor final class Coordinator: NSObject, UITextViewDelegate {
        var owner: AssistantComposer
        var updating = false
        let conversationID: String
        init(_ owner: AssistantComposer) {
            self.owner = owner
            conversationID = owner.session.current.id
        }

        func textViewDidChange(_ textView: UITextView) {
            guard !updating, owner.session.current.id == conversationID else { return }
            owner.marked = textView.markedTextRange != nil
            if !owner.marked { owner.session.current.compose(textView.text, range: textView.selectedRange) }
            textView.invalidateIntrinsicContentSize()
        }

        func textViewDidChangeSelection(_ textView: UITextView) {
            guard owner.session.current.id == conversationID, textView.isFirstResponder, !updating, textView.markedTextRange == nil,
                  textView.text == owner.session.current.draft else { return }
            owner.session.current.caret = textView.selectedRange
        }

        func textViewDidBeginEditing(_ textView: UITextView) { owner.focused = true }
        func textViewDidEndEditing(_ textView: UITextView) {
            guard owner.session.current.id == conversationID else { return }
            textViewDidChange(textView)
            owner.focused = false
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> Field {
        let field = Field()
        field.backgroundColor = .clear
        field.delegate = context.coordinator
        field.font = .preferredFont(forTextStyle: .body)
        field.adjustsFontForContentSizeCategory = true
        field.accessibilityLabel = String(localized: "Ask the assistant")
        field.accessibilityIdentifier = "assistant.message"
        return field
    }

    func updateUIView(_ field: Field, context: Context) {
        let coordinator = context.coordinator
        coordinator.owner = self
        coordinator.updating = true
        defer { coordinator.updating = false }
        field.submit = submit
        if field.markedTextRange == nil {
            if field.text != session.current.draft { field.text = session.current.draft }
            if field.selectedRange != session.current.caret { field.selectedRange = session.current.caret }
        }
        if focused != field.isFirstResponder {
            if focused { field.becomeFirstResponder() } else { field.resignFirstResponder() }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: Field, context: Context) -> CGSize? {
        guard let width = proposal.width, let font = uiView.font else { return nil }
        let height = uiView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        return CGSize(width: width, height: max(44, min(height, min(148, font.lineHeight * 5 + 16))))
    }
}
