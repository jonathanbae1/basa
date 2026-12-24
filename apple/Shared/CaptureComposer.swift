import SwiftUI

/// `Destination` is the row between the kind picker and the text: the app's choice of where
/// the capture goes. It is told whether the text is still empty. The Share extension has none.
struct CaptureComposer<Destination: View>: View {
    @State private var text: String
    @State private var task = false
    @State private var saving = false
    @State private var confirmDiscard = false
    @State private var errorMessage: String?
    @FocusState private var focused: Bool
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.verticalSizeClass) private var height

    private let original: String
    private let parent: String?
    private let cancel: () -> Void
    private let save: @MainActor (CaptureReceipt) async throws -> Void
    private let destination: (Bool) -> Destination

    init(text: String, parent: String?, cancel: @escaping () -> Void,
         save: @escaping @MainActor (CaptureReceipt) async throws -> Void,
         @ViewBuilder destination: @escaping (_ empty: Bool) -> Destination) {
        self.original = text
        self._text = State(initialValue: text)
        self.parent = parent
        self.cancel = cancel
        self.save = save
        self.destination = destination
    }

    private var hasText: Bool { text.contains { !$0.isWhitespace } }

    private var picker: some View {
        Picker("Capture as", selection: $task) {
            Label("Note", systemImage: "note.text").tag(false)
            Label("Task", systemImage: "checkmark.circle").tag(true)
        }
    }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 8) {
                if height != .compact {
                    if typeSize.isAccessibilitySize {
                        picker.pickerStyle(.menu).frame(minHeight: 44)
                    } else {
                        picker.pickerStyle(.segmented).frame(minHeight: 44)
                    }
                }
                destination(!hasText)
                TextEditor(text: $text)
                    .focused($focused)
                    .scrollDismissesKeyboard(.interactively)
                    .privacySensitive()
                    .accessibilityLabel(task ? "Task text" : "Note text")
                    .accessibilityIdentifier("capture.text")
                    .overlay(alignment: .topLeading) {
                        if text.isEmpty {
                            Text(task ? "New task" : "New note")
                                .foregroundStyle(.secondary)
                                .padding(.horizontal, 5).padding(.top, 8)
                                .allowsHitTesting(false).accessibilityHidden(true)
                        }
                    }
                    .padding(.horizontal, -5)
            }
            .padding(.horizontal, 20)
            .disabled(saving)
            .navigationTitle("Quick Capture")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if height == .compact {
                    ToolbarItem(placement: .principal) {
                        picker.pickerStyle(.menu).disabled(saving)
                    }
                }
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel", role: .cancel) {
                        if text == original { cancel() } else { confirmDiscard = true }
                    }
                    .disabled(saving)
                    .confirmationDialog("Discard your changes?", isPresented: $confirmDiscard,
                                        titleVisibility: .visible) {
                        Button("Discard", role: .destructive, action: cancel)
                        Button("Keep Editing", role: .cancel) {}
                    }
                }
                ToolbarItem(placement: .confirmationAction) {
                    if saving {
                        ProgressView().accessibilityLabel("Saving")
                    } else if hasText {
                        Button("Save", action: submit)
                            .buttonStyle(.glassProminent)
                            .accessibilityIdentifier("capture.save")
                            .keyboardShortcut(.return, modifiers: .command)
                    } else {
                        Button("Save", action: submit)
                            .disabled(true)
                            .accessibilityIdentifier("capture.save")
                            .keyboardShortcut(.return, modifiers: .command)
                    }
                }
            }
            .alert("Couldn’t save capture", isPresented: Binding(
                get: { errorMessage != nil }, set: { if !$0 { errorMessage = nil } }
            )) {
                Button("Keep Editing") { focused = true }
            } message: { Text(errorMessage ?? "") }
        }
        .interactiveDismissDisabled(saving || text != original)
        .onAppear { focused = true }
    }

    private func submit() {
        guard !saving else { return }
        saving = true
        Task { @MainActor in
            do {
                try await save(CaptureReceipt(text: text, task: task, parent: parent))
            } catch {
                saving = false
                errorMessage = error.localizedDescription
            }
        }
    }
}

extension CaptureComposer where Destination == EmptyView {
    init(text: String, cancel: @escaping () -> Void,
         save: @escaping @MainActor (CaptureReceipt) async throws -> Void) {
        self.init(text: text, parent: nil, cancel: cancel, save: save) { _ in EmptyView() }
    }
}
