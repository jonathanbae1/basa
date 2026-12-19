import SwiftUI

struct CaptureComposer: View {
    @State private var text: String
    @State private var task = false
    @State private var saving = false
    @State private var confirmDiscard = false
    @State private var errorMessage: String?
    @FocusState private var focused: Bool
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.verticalSizeClass) private var height

    private let original: String
    private let cancel: () -> Void
    private let save: @MainActor (CaptureReceipt) async throws -> Void

    init(text: String, cancel: @escaping () -> Void,
         save: @escaping @MainActor (CaptureReceipt) async throws -> Void) {
        self.original = text
        self._text = State(initialValue: text)
        self.cancel = cancel
        self.save = save
    }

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
                    } else {
                        Button("Save", action: submit)
                            .accessibilityIdentifier("capture.save")
                            .keyboardShortcut(.return, modifiers: .command)
                            .disabled(!text.contains { !$0.isWhitespace })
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
                try await save(CaptureReceipt(text: text, task: task))
            } catch {
                saving = false
                errorMessage = error.localizedDescription
            }
        }
    }
}
