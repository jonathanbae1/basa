import SwiftUI

struct TurnEditor: View {
    struct Draft: Identifiable {
        let id: Int
        let revision: String
        let content: MeetingContent
        var line: MeetingContent.Line { content.transcript[id] }
    }

    private enum Mode { case speaker, split, merge }
    @Environment(\.dismiss) private var dismiss
    let draft: Draft
    let save: (MeetingCorrection.Change) -> Void
    @State private var mode = Mode.speaker
    @State private var name: String
    @State private var all = false
    @State private var boundary: Int

    init(draft: Draft, save: @escaping (MeetingCorrection.Change) -> Void) {
        self.draft = draft
        self.save = save
        _name = State(initialValue: draft.line.speaker ?? "")
        _boundary = State(initialValue: max(1, draft.line.text.count / 2))
    }

    private var label: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        NavigationStack {
            CanvasForm {
                Picker("Edit", selection: $mode) {
                    Text("Speaker").tag(Mode.speaker)
                    if draft.line.text.count > 1 { Text("Split").tag(Mode.split) }
                    if draft.content.canMerge(draft.id) { Text("Merge").tag(Mode.merge) }
                }
                .pickerStyle(.segmented)
                switch mode {
                case .speaker:
                    Section(draft.line.clock) { Text(draft.line.text) }
                    Section {
                        TextField("Unknown", text: $name).autocorrectionDisabled()
                        Button("Unknown") { name = "" }
                        Button("Overlap") { name = "Overlap" }
                        let count = draft.content.transcript.count { $0.speaker == draft.line.speaker }
                        if count > 1 {
                            Toggle("All \(count) turns by \(draft.line.speaker ?? String(localized: "Unknown")) in this meeting", isOn: $all)
                        }
                    } footer: {
                        Text("Only speaker labels change. Notes and tasks stay as written.")
                    }
                case .split:
                    split
                case .merge:
                    let next = draft.content.transcript[draft.id + 1]
                    Section {
                        Text("\(draft.line.clock)  \(draft.line.text)")
                        Text("\(next.clock)  \(next.speaker ?? String(localized: "Unknown")): \(next.text)")
                    } footer: {
                        Text("Merge both turns under \(draft.line.speaker ?? String(localized: "Unknown")) and keep both times. Links to these turns will show Source unavailable.")
                    }
                }
            }
            .navigationTitle("Edit turn").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        switch mode {
                        case .speaker: save(.rename(label, all: all))
                        case .split: save(.split(after: boundary))
                        case .merge: save(.mergeNext)
                        }
                    }
                    .disabled(mode == .speaker && label == (draft.line.speaker ?? ""))
                }
            }
        }
    }

    private var split: some View {
        let text = draft.line.text
        let end = text.count - 1
        return Section {
            Text(String(text.prefix(boundary)))
            HStack {
                Button { boundary -= 1 } label: {
                    Image(systemName: "chevron.left").frame(width: 44, height: 44)
                }
                .disabled(boundary == 1).accessibilityLabel("Move split one character earlier")
                Spacer()
                Text("Split after character \(boundary)").font(.subheadline).monospacedDigit()
                Spacer()
                Button { boundary += 1 } label: {
                    Image(systemName: "chevron.right").frame(width: 44, height: 44)
                }
                .disabled(boundary == end).accessibilityLabel("Move split one character later")
            }
            .buttonStyle(.borderless)
            Text(String(text.dropFirst(boundary)))
        } footer: {
            Text("Both turns keep \(draft.line.clock). You can change either speaker after saving. Links to the original turn will show Source unavailable.")
        }
    }
}
