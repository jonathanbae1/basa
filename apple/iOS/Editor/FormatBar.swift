import SwiftUI
import UIKit

// New in Basa: the formatting bar above the iPhone's keyboard. It is the page web view's input
// accessory (`EditorWKWebView.keyboardBar`), so it rises and falls with the keyboard. The editor reports what the caret
// is in with `formatState` and runs each button's `format` (spec/BRIDGE.md, `editor/src/touch/formatBar.ts`); the host
// turns the reports on with `formatBar` after every load of the editor. While the page's title or another field has the
// keyboard, only the button that hides it shows.

/// What the caret is in, as the editor last reported it.
@MainActor
final class FormatBarModel: ObservableObject {
    @Published private(set) var focused = false
    @Published private(set) var marks: Set<String> = []
    @Published private(set) var href: String?
    @Published private(set) var block = "other"
    @Published private(set) var canIndent = false
    @Published private(set) var canOutdent = false
    @Published private(set) var canUndo = false
    @Published private(set) var canRedo = false

    func update(_ body: [String: Any]) {
        focused = body["focused"] as? Bool ?? false
        marks = Set((body["marks"] as? [String: Bool] ?? [:]).filter(\.value).keys)
        href = body["href"] as? String
        block = body["block"] as? String ?? "other"
        canIndent = body["canIndent"] as? Bool ?? false
        canOutdent = body["canOutdent"] as? Bool ?? false
        canUndo = body["canUndo"] as? Bool ?? false
        canRedo = body["canRedo"] as? Bool ?? false
    }

}

@MainActor
final class FormatBarFeature {
    unowned let host: EditorHost
    let model = FormatBarModel()
    private(set) lazy var bar: UIHostingController<FormatBarView> = {
        let bar = UIHostingController(rootView: FormatBarView(
            model: model,
            run: { [weak self] action, fields in self?.send(action, fields) },
            editLink: { [weak self] in self?.editLink() },
            ask: { [weak self] in self?.askAgent() }
        ))
        // UIKit already moves the accessory with the keyboard. Respect landscape side insets
        // without letting a second keyboard safe area compress this row.
        bar.safeAreaRegions = .container
        bar.view.backgroundColor = .clear
        bar.view.frame = CGRect(x: 0, y: 0, width: 0, height: FormatBarView.height)
        bar.view.autoresizingMask = [.flexibleWidth]
        return bar
    }()

    init(host: EditorHost) { self.host = host }

    /// Sends `format`; the task's value is the editor's `ok`.
    @discardableResult
    private func send(_ action: String, _ fields: [String: Any] = [:]) -> Task<Bool, Never> {
        let message = fields.merging(["type": "format", "action": action]) { $1 }
        let page = host.pageID
        return Task { [host] in
            guard let page, page == host.pageID, !host.loading, host.failure == nil else { return false }
            do {
                let reply = try await host.send(message) as? [String: Any]
                return reply?["ok"] as? Bool ?? false
            } catch {
                host.workspace.report(error)
                return false
            }
        }
    }

    /// The editor answers with its `askAgent` for the picked words, and refuses when nothing is picked: then the
    /// question is about the page.
    private func askAgent() {
        guard let page = host.pageID else { return }
        Task {
            guard await send("askAgent").value == false, host.pageID == page, !host.loading, host.failure == nil else { return }
            host.workspace.askAssistant(about: page)
        }
    }

    /// The link of the picked words, or of the link at the caret: an address to apply, or nothing to remove it. With
    /// nothing picked and no link at the caret, the address goes in as its own text.
    private func editLink() {
        guard let presenter = topController() else { return }
        let current = model.href
        let page = host.pageID
        let alert = UIAlertController(title: current == nil ? String(localized: "Add Link") : String(localized: "Edit Link"), message: nil, preferredStyle: .alert)
        alert.addTextField { field in
            field.text = current
            field.placeholder = String(localized: "Address or path")
            field.keyboardType = .URL
            field.autocapitalizationType = .none
            field.autocorrectionType = .no
            field.clearButtonMode = .whileEditing
            field.accessibilityIdentifier = "format.link.field"
        }
        alert.addAction(UIAlertAction(title: String(localized: "Cancel"), style: .cancel))
        if current != nil {
            alert.addAction(UIAlertAction(title: String(localized: "Remove Link"), style: .destructive) { [weak self] _ in
                guard let self, self.host.pageID == page else { return }
                self.send("link", ["href": ""])
            })
        }
        alert.addAction(UIAlertAction(title: current == nil ? String(localized: "Add") : String(localized: "Save"), style: .default) { [weak self, weak alert] _ in
            let text = alert?.textFields?.first?.text ?? ""
            guard let self, self.host.pageID == page, !text.trimmingCharacters(in: .whitespaces).isEmpty else { return }
            Task {
                guard self.host.pageID == page, await self.send("link", ["href": text]).value == false,
                      self.host.pageID == page, let presenter = self.topController() else { return }
                let refused = UIAlertController(
                    title: String(localized: "Not a Link"), message: String(localized: "“\(text)” is not a web address, an email address or a path."),
                    preferredStyle: .alert
                )
                refused.addAction(UIAlertAction(title: String(localized: "OK"), style: .default))
                presenter.present(refused, animated: true)
            }
        })
        presenter.present(alert, animated: true)
    }

    private func topController() -> UIViewController? {
        var top = host.webView?.window?.rootViewController
        while let presented = top?.presentedViewController { top = presented }
        return top
    }
}

/// The bar itself: one row that scrolls sideways, and the button that hides the keyboard at its end.
struct FormatBarView: View {
    static let height: CGFloat = 60
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Namespace private var glass
    @ObservedObject var model: FormatBarModel
    /// Sends `format` with an action and its fields.
    let run: (_ action: String, _ fields: [String: Any]) -> Void
    let editLink: () -> Void
    let ask: () -> Void

    var body: some View {
        // One glass container for the tool capsule and the hide button: they draw as one piece of glass, and the
        // capsule morphs into the button's place when the caret leaves the page body.
        GlassEffectContainer(spacing: 8) {
            HStack(spacing: 8) {
                if model.focused {
                    ScrollView(.horizontal) {
                        HStack(spacing: 0) {
                            tool("Insert Block", "plus", action: "insert", enabled: model.block != "codeBlock")
                            button("To-do", "checklist", active: model.block == "taskList", enabled: model.block != "other") {
                                run("turnInto", ["target": ["kind": model.block == "taskList" ? "paragraph" : "taskList"]])
                            }
                            blockMenu
                            button("Ask assistant", "sparkles", action: ask)
                            tool("Bold", "bold", action: "bold", active: model.marks.contains("bold"))
                            tool("Italic", "italic", action: "italic", active: model.marks.contains("italic"))
                            tool("Undo", "arrow.uturn.backward", action: "undo", enabled: model.canUndo)
                            tool("Redo", "arrow.uturn.forward", action: "redo", enabled: model.canRedo)
                            tool("Strikethrough", "strikethrough", action: "strike", active: model.marks.contains("strike"))
                            tool("Code", "chevron.left.forwardslash.chevron.right", action: "code", active: model.marks.contains("code"))
                            button("Link", "link", active: model.marks.contains("link"), action: editLink)
                            tool("Link to Page", "doc.text", action: "pageLink", enabled: model.block != "codeBlock")
                            tool("Outdent", "decrease.indent", action: "outdent", enabled: model.canOutdent)
                            tool("Indent", "increase.indent", action: "indent", enabled: model.canIndent)
                        }
                        .padding(.horizontal, 6)
                    }
                    .scrollIndicators(.hidden)
                    .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
                    .frame(height: 48)
                    .glassEffect(.regular.interactive(), in: .capsule)
                    .glassEffectID("tools", in: glass)
                    .overlay {
                        if colorScheme == .light {
                            Capsule().strokeBorder(.separator, lineWidth: 0.5).allowsHitTesting(false)
                        }
                    }
                } else {
                    Spacer()
                }
                // the one control that stands alone on the glass: it gives under the finger like system glass does
                button("Hide Keyboard", "keyboard.chevron.compact.down") { run("blur", [:]) }
                    .frame(width: 48, height: 48)
                    .glassEffect(.regular.interactive(), in: .circle)
                    .glassEffectID("hide", in: glass)
                    .overlay {
                        if colorScheme == .light {
                            Circle().strokeBorder(.separator, lineWidth: 0.5).allowsHitTesting(false)
                        }
                    }
            }
        }
        .animation(reduceMotion ? nil : .snappy(duration: 0.24), value: model.focused)
        .font(.body)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .padding(.horizontal, 12)
        .frame(height: Self.height)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("format.bar")
    }

    private var blockMenu: some View {
        Menu {
            Section("Turn Into") {
                turnItem("Text", "text.alignleft", ["kind": "paragraph"], is: "paragraph")
                turnItem("Heading 1", "1.square", ["kind": "heading", "level": 1], is: "heading1")
                turnItem("Heading 2", "2.square", ["kind": "heading", "level": 2], is: "heading2")
                turnItem("Heading 3", "3.square", ["kind": "heading", "level": 3], is: "heading3")
                turnItem("Bulleted List", "list.bullet", ["kind": "bulletList"], is: "bulletList")
                turnItem("Numbered List", "list.number", ["kind": "orderedList"], is: "orderedList")
                turnItem("To-do List", "checklist", ["kind": "taskList"], is: "taskList")
                turnItem("Checklist", "checklist.unchecked", ["kind": "checklist"], is: "checklist")
                turnItem("Toggle List", "chevron.right.square", ["kind": "toggle"], is: "toggle")
                turnItem("Quote", "text.quote", ["kind": "blockquote"], is: "blockquote")
                turnItem("Code", "curlybraces", ["kind": "codeBlock"], is: "codeBlock")
            }
            .disabled(model.block == "other")
            Section("Style") {
                Toggle(isOn: Binding(get: { model.marks.contains("underline") }, set: { _ in
                    Feedback.selection()
                    run("underline", [:])
                })) {
                    Label("Underline", systemImage: "underline")
                }
                Toggle(isOn: Binding(get: { model.marks.contains("highlight") }, set: { _ in
                    Feedback.selection()
                    run("highlight", [:])
                })) {
                    Label("Highlight", systemImage: "highlighter")
                }
            }
        } label: {
            Image(systemName: "textformat")
                .foregroundStyle(.primary)
                .frame(width: 44, height: 44)
                .contentShape(.rect)
        }
        .buttonStyle(GlassKeyStyle())
        .accessibilityLabel("Block Type")
        .accessibilityIdentifier("format.Block Type")
    }

    private func turnItem(_ title: LocalizedStringKey, _ symbol: String, _ target: [String: Any], is kind: String) -> some View {
        Button {
            Feedback.selection()
            run("turnInto", ["target": target])
        } label: {
            Label(title, systemImage: model.block == kind ? "checkmark" : symbol)
        }
    }

    private func tool(_ label: LocalizedStringResource, _ symbol: String, action: String, active: Bool = false, enabled: Bool = true) -> some View {
        button(label, symbol, active: active, enabled: enabled) { run(action, [:]) }
    }

    private func button(
        _ label: LocalizedStringResource, _ symbol: String, active: Bool = false, enabled: Bool = true, action: @escaping () -> Void
    ) -> some View {
        Button {
            Feedback.selection()
            action()
        } label: {
            Image(systemName: symbol)
                .fontWeight(active ? .bold : .regular)
                .frame(width: 44, height: 44)
                .background {
                    if active { Circle().fill(.tint.opacity(0.16)).padding(3) }
                }
                .contentShape(.rect)
        }
        .buttonStyle(GlassKeyStyle())
        .foregroundStyle(active ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
        .disabled(!enabled)
        .accessibilityLabel(Text(label))
        .accessibilityAddTraits(active ? .isSelected : [])
        // named by the English text, so a test finds the button in any language
        .accessibilityIdentifier("format.\(label.key)")
    }
}

/// The bar's keys: a soft disc comes up under the finger and the key sinks a little, as on system glass. Reduce Motion
/// keeps the disc and drops the movement.
private struct GlassKeyStyle: ButtonStyle {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .background {
                if configuration.isPressed { Circle().fill(.primary.opacity(0.14)).padding(3) }
            }
            .scaleEffect(configuration.isPressed && !reduceMotion ? 0.88 : 1)
            .animation(reduceMotion ? nil : .snappy(duration: 0.16), value: configuration.isPressed)
    }
}
