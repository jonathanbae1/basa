import SwiftUI

/// Every meeting in the vault, and the recordings on this iPhone that have no note yet.
struct MeetingsView: View {
    @Environment(Workspace.self) private var workspace
    @State private var query = ""
    @State private var hits: [String: FfiSnippet?]?
    @State private var opened: MeetingNote?
    @State private var deleting: MeetingRecording?

    private var session: MeetingSession { workspace.meetings }
    private var history: MeetingHistory { session.history }
    private var term: String { query.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var waiting: [MeetingRecording] {
        guard !term.isEmpty else { return session.waiting }
        return session.waiting.filter { recording in
            recording.title.localizedStandardContains(term)
                || recording.digest?.summary.localizedStandardContains(term) == true
                || recording.transcript?.contains { $0.text.localizedStandardContains(term) } == true
        }
    }

    private struct Period: Identifiable {
        let id: String
        var notes: [MeetingNote]
    }

    private var periods: [Period] {
        let notes = term.isEmpty ? history.notes : history.notes.filter { hits?[$0.id] != nil }
        let calendar = Calendar.current
        var result: [Period] = []
        for note in notes {
            let name = calendar.isDateInToday(note.date) ? "Today"
                : calendar.isDateInYesterday(note.date) ? "Yesterday"
                : note.date.formatted(.dateTime.month(.wide).year())
            if result.last?.id == name { result[result.count - 1].notes.append(note) }
            else { result.append(Period(id: name, notes: [note])) }
        }
        return result
    }

    var body: some View {
        let waiting = waiting
        let periods = periods
        // A list, for its swipe actions.
        List {
            Group {
                if !session.isActive { record }
                if !session.waiting.isEmpty || !history.notes.isEmpty { search }
                if !waiting.isEmpty { unsaved(waiting) }
                ForEach(periods) { period in
                    ShellHeading(period.id)
                    ForEach(period.notes) { note in
                        VStack(spacing: 0) {
                            MeetingRow(note: note, snippet: term.isEmpty ? nil : hits?[note.id] ?? nil) {
                                Feedback.selection()
                                opened = note
                            }
                            if note.id != period.notes.last?.id { Divider() }
                        }
                        .swipeActions(allowsFullSwipe: false) {
                            // Not the destructive role: the row stays until the move to the Trash is confirmed.
                            Button("Move to Trash", systemImage: "trash") { workspace.pagePrompt = .trash([note.id]) }
                                .tint(.red)
                            Button("Move to…", systemImage: "folder") { workspace.pageSheet = .move([note.id]) }
                        }
                    }
                }
                if waiting.isEmpty, periods.isEmpty { empty }
                if history.unreadable > 0 {
                    Text(history.unreadable == 1 ? "One page that may be a meeting couldn’t be read."
                        : "\(history.unreadable) pages that may be meetings couldn’t be read.")
                        .font(.footnote).foregroundStyle(.secondary).padding(.top, 20)
                }
            }
            .listRowInsets(EdgeInsets(top: 0, leading: 20, bottom: 0, trailing: 20))
            .listRowSeparator(.hidden)
            .listRowBackground(Color.clear)
        }
        .listStyle(.plain)
        .canvasBackground()
        .environment(\.defaultMinListRowHeight, 0)
        .contentMargins(.top, 8, for: .scrollContent)
        .contentMargins(.bottom, 28, for: .scrollContent)
        .scrollDismissesKeyboard(.interactively)
        .task {
            session.refreshPending()
            if !session.waiting.isEmpty { await session.prepare() }
        }
        .task(id: workspace.generation) { await history.refresh(in: workspace) }
        .task(id: Search(term: term, generation: workspace.generation)) { await find() }
        .sheet(item: $opened) { MeetingDetail(note: $0, find: term) }
        .confirmationDialog("Delete this recording?", isPresented: Binding(
            get: { deleting != nil }, set: { if !$0 { deleting = nil } }
        ), titleVisibility: .visible, presenting: deleting) { recording in
            Button("Delete recording", role: .destructive) { session.discard(recording) }
        } message: { _ in Text("It has no saved note and can’t be restored.") }
        .meetingNotice(session, when: !workspace.showMeeting)
    }

    private struct Search: Equatable { let term: String, generation: UInt64 }

    private func find() async {
        let term = term
        guard !term.isEmpty else {
            hits = nil
            return
        }
        do { try await Task.sleep(for: .milliseconds(120)) } catch { return }
        guard let found = try? await workspace.perform({ $0.search(query: term, limit: 5_000) }),
              !Task.isCancelled else { return }
        hits = Dictionary(found.map { ($0.pageId, $0.snippet) }, uniquingKeysWith: { first, _ in first })
    }

    private var record: some View {
        Button { workspace.showMeeting = true } label: {
            HStack(spacing: 14) {
                Image(systemName: "waveform").font(.title3.weight(.semibold))
                    .foregroundStyle(Color("AccentColor"))
                    .frame(width: 32)
                VStack(alignment: .leading, spacing: 2) {
                    Text("Record a meeting").font(.headline)
                    Text(session.models.loaded && session.models.locales.isEmpty
                         ? "On-device transcription unavailable" : "Audio stays on this iPhone")
                        .font(.subheadline).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.forward").font(.caption2.weight(.semibold)).foregroundStyle(.tertiary)
            }
            .padding(16).frame(maxWidth: .infinity, alignment: .leading)
            .background(Color(.card), in: .rect(cornerRadius: 16, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain).padding(.bottom, 12).accessibilityIdentifier("meetings.record")
    }

    private var search: some View {
        HStack(spacing: 10) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
            TextField("Search meetings and transcripts", text: $query)
                .submitLabel(.search).autocorrectionDisabled().accessibilityIdentifier("meetings.search")
            if !query.isEmpty {
                Button("Clear search", systemImage: "xmark.circle.fill") { query = "" }
                    .labelStyle(.iconOnly).buttonStyle(.plain).foregroundStyle(.secondary)
                    .frame(width: 44, height: 44)
            }
        }
        .padding(.leading, 14).frame(minHeight: 46)
        .background(Color(.card), in: .capsule)
    }

    @ViewBuilder private func unsaved(_ recordings: [MeetingRecording]) -> some View {
        ShellHeading("Not saved yet")
        ForEach(recordings) { recording in
            VStack(spacing: 0) {
                HStack(spacing: 8) {
                    Button {
                        session.makeNote(recording)
                        workspace.showMeeting = true
                    } label: {
                        VStack(alignment: .leading, spacing: 3) {
                            Text(recording.title).font(.body.weight(.medium)).lineLimit(2)
                            Text("\(meetingClock(recording.seconds)) · "
                                + (recording.transcript == nil ? "Only on this iPhone, no note yet"
                                    : recording.digest == nil ? "Transcript ready" : "Note ready to review"))
                                .font(.subheadline).foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, minHeight: 56, alignment: .leading).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain).disabled(session.isActive)
                    .accessibilityIdentifier("meeting.pending.\(recording.id)")
                    Menu {
                        if recording.transcript == nil, !session.models.locales.isEmpty {
                            Picker("Spoken language", selection: Binding(
                                get: { session.models.supported(recording.locale) },
                                set: { if let next = $0 { session.setLanguage(next, of: recording) } }
                            )) {
                                ForEach(session.models.locales, id: \.self) {
                                    Text(MeetingModels.name($0)).tag(Optional($0))
                                }
                            }
                            .pickerStyle(.menu)
                        }
                        Button("Delete recording", systemImage: "trash", role: .destructive) { deleting = recording }
                    } label: { ShellSymbol("ellipsis").foregroundStyle(Color.secondary) }
                    .accessibilityLabel("Actions for \(recording.title)")
                }
                .padding(.vertical, 6)
                if recording.id != recordings.last?.id { Divider() }
            }
        }
        if session.isActive {
            Text("Finish the current meeting first.").font(.footnote).foregroundStyle(.secondary)
        }
    }

    @ViewBuilder private var empty: some View {
        if !history.loaded || (!term.isEmpty && hits == nil) {
            ProgressView().frame(maxWidth: .infinity).padding(.top, 48)
        } else if !term.isEmpty {
            Text("No matching meetings").foregroundStyle(.secondary)
                .frame(maxWidth: .infinity).padding(.top, 48)
        } else {
            VStack(spacing: 6) {
                PixelField(around: "waveform").padding(.bottom, 10)
                Text("No meetings yet").font(.title3.weight(.semibold))
                Text("Saved meeting notes appear here with their summary and transcript, whether you record them "
                    + "on this iPhone or on your computer.")
                    .font(.subheadline).foregroundStyle(.secondary)
            }
            .multilineTextAlignment(.center).frame(maxWidth: .infinity)
            .padding(.top, 28)
        }
    }
}

private struct MeetingRow: View {
    let note: MeetingNote
    let snippet: FfiSnippet?
    let open: () -> Void

    private var facts: String {
        var facts: [String] = []
        if note.hasTime { facts.append(note.date.formatted(date: .omitted, time: .shortened)) }
        facts.append("About \(note.minutes) min")
        if note.openActions > 0 { facts.append(note.openActions == 1 ? "1 open action" : "\(note.openActions) open actions") }
        let calendar = Calendar.current
        if !calendar.isDateInToday(note.date), !calendar.isDateInYesterday(note.date) {
            facts.insert(note.date.formatted(.dateTime.month(.abbreviated).day()), at: 0)
        }
        return facts.joined(separator: " · ")
    }

    var body: some View {
        Button(action: open) {
            VStack(alignment: .leading, spacing: 4) {
                Text(note.title).font(.body.weight(.medium)).lineLimit(2)
                Group {
                    if let snippet {
                        Text("\(snippet.before)\(Text(snippet.matched).foregroundStyle(.primary).fontWeight(.semibold))\(snippet.after)")
                    } else { Text(note.preview) }
                }
                .font(.subheadline).foregroundStyle(.secondary).lineLimit(2)
                Text(facts).font(.footnote).foregroundStyle(.secondary)
            }
            .multilineTextAlignment(.leading)
            .padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .contextMenu { PageMenu(pageID: note.id) }
        .accessibilityIdentifier("meetings.note.\(note.id)")
    }
}

// MARK: One meeting

private struct MeetingDetail: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    let note: MeetingNote
    @State private var content: MeetingContent?
    @State private var failure: String?
    @State private var query: String
    @State private var tab: Tab

    private enum Tab: Hashable { case summary, transcript }

    init(note: MeetingNote, find: String) {
        self.note = note
        _query = State(initialValue: find)
        _tab = State(initialValue: find.isEmpty ? .summary : .transcript)
    }

    var body: some View {
        NavigationStack {
            Group {
                if let content { page(content) }
                else if let failure {
                    ContentUnavailableView("Can’t read this meeting", systemImage: "exclamationmark.triangle",
                                           description: Text(failure))
                } else { ProgressView() }
            }
            .navigationTitle("Meeting").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "xmark") { dismiss() }.accessibilityIdentifier("meetings.close")
                }
                ToolbarItem(placement: .primaryAction) {
                    Button("Open page") {
                        dismiss()
                        workspace.open(note.id)
                    }
                    .accessibilityIdentifier("meetings.open")
                }
            }
        }
        .presentationDragIndicator(.visible)
        .task(id: workspace.generation) { await load() }
    }

    private func load() async {
        do {
            let next = try await workspace.perform { [id = note.id] in
                try MeetingContent(docJSON: $0.readPage(pageId: id).docJson)
            }
            guard !Task.isCancelled else { return }
            guard let next else {
                content = nil
                failure = "Its transcript was removed. Open the page to see what is left."
                return
            }
            if content == nil {
                // The search may have matched the title or the summary instead.
                if !next.transcript.contains(where: { $0.text.localizedStandardContains(query) }) {
                    query = ""
                    tab = .summary
                }
                if next.sections.isEmpty { tab = .transcript }
            }
            content = next
        } catch {
            if content == nil { failure = Workspace.message(for: error) }
        }
    }

    private func page(_ content: MeetingContent) -> some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                Text(note.title).font(.title2.weight(.bold)).textSelection(.enabled)
                    .accessibilityAddTraits(.isHeader)
                Text(note.date.formatted(date: .long, time: note.hasTime ? .shortened : .omitted)
                    + " · About \(note.minutes) min")
                    .font(.subheadline).foregroundStyle(.secondary).padding(.top, 4)
                if !content.speakers.isEmpty {
                    Label(content.speakers.formatted(.list(type: .and)), systemImage: "person.2")
                        .font(.subheadline).foregroundStyle(.secondary).padding(.top, 4)
                }
                Picker("Show", selection: $tab) {
                    Text("Summary").tag(Tab.summary)
                    Text("Transcript").tag(Tab.transcript)
                }
                .pickerStyle(.segmented).padding(.vertical, 20)
                if tab == .summary { summary(content) } else { transcript(content) }
            }
            .padding(20)
        }
        .scrollDismissesKeyboard(.interactively)
    }

    @ViewBuilder private func summary(_ content: MeetingContent) -> some View {
        if content.sections.isEmpty {
            Text("This meeting has a transcript but no summary.").foregroundStyle(.secondary)
        }
        ForEach(Array(content.sections.enumerated()), id: \.offset) { index, section in
            Text(section.title).font(.headline).accessibilityAddTraits(.isHeader)
                .padding(.top, index == 0 ? 0 : 28).padding(.bottom, 8)
            ForEach(Array(section.items.enumerated()), id: \.offset) { _, item in
                HStack(alignment: .firstTextBaseline, spacing: 10) {
                    if let done = item.done {
                        Image(systemName: done ? "checkmark.square.fill" : "square").foregroundStyle(.secondary)
                            .accessibilityLabel(done ? "Done" : "Open")
                    }
                    Text(item.text).foregroundStyle(item.done == true ? .secondary : .primary).textSelection(.enabled)
                }
                .padding(.vertical, 4).frame(maxWidth: .infinity, alignment: .leading)
            }
        }
    }

    @ViewBuilder private func transcript(_ content: MeetingContent) -> some View {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        let lines = Array(content.transcript.enumerated()).filter { _, line in
            term.isEmpty || line.text.localizedStandardContains(term)
                || line.speaker?.localizedStandardContains(term) == true
        }
        HStack(spacing: 10) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
            TextField("Search this transcript", text: $query)
                .submitLabel(.search).autocorrectionDisabled().accessibilityIdentifier("meetings.transcript.search")
            if !query.isEmpty {
                Button("Clear search", systemImage: "xmark.circle.fill") { query = "" }
                    .labelStyle(.iconOnly).buttonStyle(.plain).foregroundStyle(.secondary)
                    .frame(width: 44, height: 44)
            }
        }
        .padding(.leading, 14).frame(minHeight: 46)
        .background(Color(.card), in: .capsule).padding(.bottom, 8)
        if lines.isEmpty {
            Text("Nothing in this transcript matches.").foregroundStyle(.secondary).padding(.vertical, 24)
        }
        ForEach(lines, id: \.offset) { index, line in
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 8) {
                    if let speaker = line.speaker { Text(speaker).font(.subheadline.weight(.semibold)) }
                    Text(line.clock).font(.footnote.monospacedDigit()).foregroundStyle(.secondary)
                }
                Text(line.text).textSelection(.enabled)
            }
            .padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
            if index != lines.last?.offset { Divider() }
        }
    }
}
