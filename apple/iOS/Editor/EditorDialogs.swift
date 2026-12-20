import SwiftUI

struct EditorPresentation: Identifiable {
    enum Content {
        case document(URL), export(URL), dialog(EditorMessage)
    }
    let id = UUID()
    let content: Content
}

struct EditorToast {
    let message: String
    let action: String?
}

extension EditorHost {
    func dialog(_ body: EditorMessage) async -> Any? {
        guard let request = body["dialog"] as? EditorMessage, presentation == nil else { return NSNull() }
        return await withCheckedContinuation { continuation in
            dialogReply = { value in continuation.resume(returning: value ?? NSNull()) }
            presentation = EditorPresentation(content: .dialog(request))
        }
    }

    func finishDialog(_ value: Any?) {
        let reply = dialogReply
        dialogReply = nil
        presentation = nil
        reply?(value)
    }

    func dismissPresentation() {
        if dialogReply != nil { finishDialog(nil) }
        if let exportFolder {
            do { try FileManager.default.removeItem(at: exportFolder) }
            catch { workspace.report(error) }
            self.exportFolder = nil
        }
    }

    func displayToast(_ body: EditorMessage) async -> EditorMessage {
        guard let message = body["message"] as? String else { return ["action": false] }
        return await withCheckedContinuation { continuation in
            showNotice(message, action: body["actionLabel"] as? String)
            toastReply = { pressed in continuation.resume(returning: ["action": pressed]) }
        }
    }

    func showNotice(_ message: String, action: String? = nil) {
        finishToast(false)
        toast = EditorToast(message: message, action: action)
        UIAccessibility.post(notification: .announcement, argument: message)
        toastTimeout = Task { [weak self] in
            do { try await Task.sleep(for: .seconds(action == nil ? 4 : 8)) } catch { return }
            self?.finishToast(false)
        }
    }

    func finishToast(_ pressed: Bool) {
        toastTimeout?.cancel()
        toastTimeout = nil
        toast = nil
        toastReply?(pressed)
        toastReply = nil
    }
}

struct EditorDialogView: View {
    let dialog: EditorMessage
    let finish: (Any?) -> Void
    @State private var text: String
    @FocusState private var editing: Bool

    init(dialog: EditorMessage, finish: @escaping (Any?) -> Void) {
        self.dialog = dialog
        self.finish = finish
        _text = State(initialValue: dialog["value"] as? String ?? dialog["current"] as? String ?? "")
    }

    private var kind: String { dialog["kind"] as? String ?? "" }
    private var title: String { dialog["title"] as? String ?? String(localized: "Edit Math") }
    private var emoji: String? {
        guard let first = text.first, first.unicodeScalars.contains(where: { $0.properties.isEmojiPresentation || $0.value == 0xFE0F }) else { return nil }
        return String(first)
    }

    var body: some View {
        NavigationStack {
            Group {
                switch kind {
                case "confirm":
                    ScrollView {
                        Text(dialog["body"] as? String ?? "").frame(maxWidth: .infinity, alignment: .leading).padding()
                        Button(role: dialog["danger"] as? Bool == true ? .destructive : nil) { finish(true) } label: {
                            Text(dialog["confirmLabel"] as? String ?? String(localized: "Confirm")).frame(maxWidth: .infinity)
                        }.buttonStyle(.borderedProminent).controlSize(.large).padding(.horizontal)
                    }
                case "emoji":
                    ScrollView {
                        VStack(spacing: 16) {
                            TextField("Emoji", text: $text).font(.largeTitle).multilineTextAlignment(.center)
                                .focused($editing).textFieldStyle(.roundedBorder)
                                .autocorrectionDisabled()
                                .onSubmit { if let emoji { finish(emoji) } }
                            if dialog["current"] is String {
                                Button("Remove Icon", role: .destructive) { finish(nil) }.frame(minHeight: 44)
                            }
                        }.padding()
                    }
                    .scrollBounceBehavior(.basedOnSize)
                default:
                    TextEditor(text: $text).focused($editing).font(.system(.body, design: .monospaced))
                        .textInputAutocapitalization(.never).autocorrectionDisabled().padding().accessibilityLabel(title)
                }
            }
            .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { finish(kind == "emoji" ? dialog["current"] : nil) }
                }
                if kind != "confirm" {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Save") { finish(kind == "emoji" ? emoji : text) }.disabled(kind == "emoji" && emoji == nil)
                    }
                }
            }
        }
        .presentationDetents(kind == "confirm" ? [.medium, .large] : [.large])
        .interactiveDismissDisabled(kind != "confirm")
        .onAppear { editing = kind != "confirm" }
    }
}

struct EditorShare: UIViewControllerRepresentable {
    let url: URL
    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: [url], applicationActivities: nil)
    }
    func updateUIViewController(_ uiViewController: UIActivityViewController, context: Context) {}
}
