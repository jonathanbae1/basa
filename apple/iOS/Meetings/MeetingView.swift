import SwiftUI

struct MeetingView: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    @State private var session = MeetingSession()
    @State private var closing = false

    var body: some View {
        NavigationStack {
            Group {
                switch session.phase {
                case .setup: MeetingSetup(session: session)
                case .recording: MeetingRecordingView(session: session)
                case let .transcribing(fraction):
                    MeetingProgress(title: "Turning speech into text…", fraction: fraction)
                case .summarizing: MeetingProgress(title: "Writing the summary…", fraction: nil)
                case .review: MeetingReview(session: session)
                }
            }
            .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "xmark") {
                        if session.phase == .recording { closing = true } else { close() }
                    }
                    .accessibilityIdentifier("meeting.close")
                    .confirmationDialog("Stop recording?", isPresented: $closing, titleVisibility: .visible) {
                        Button("Stop and keep") { session.stopAndKeep() }
                        Button("Delete recording", role: .destructive) { session.stopAndDelete() }
                        Button("Continue recording", role: .cancel) {}
                    } message: {
                        Text("A kept recording stays on this iPhone until you make its note or delete it.")
                    }
                }
                if session.phase == .review {
                    ToolbarItem(placement: .confirmationAction) {
                        MeetingSaveButton(session: session) { id in
                            workspace.open(id)
                            dismiss()
                        }
                    }
                }
            }
        }
        .interactiveDismissDisabled()
        .task { await session.load() }
        .onDisappear { session.leave() }
        .onChange(of: scenePhase) { _, next in if next == .active { session.returnedToForeground() } }
        .alert("Meeting", isPresented: Binding(
            get: { session.notice != nil }, set: { if !$0 { session.notice = nil } }
        )) {
            Button("OK") {}
        } message: { Text(session.notice ?? "") }
    }

    private var title: String {
        switch session.phase {
        case .setup: "Record a meeting"
        case .recording: session.paused ? "Paused" : "Recording"
        case .transcribing, .summarizing: "Making the note"
        case .review: "Review the note"
        }
    }

    private func close() {
        session.leave()
        dismiss()
    }
}

private struct MeetingSaveButton: View {
    @Environment(Workspace.self) private var workspace
    let session: MeetingSession
    let saved: (String) -> Void
    @State private var saving = false

    var body: some View {
        Button("Save") {
            saving = true
            Task {
                if let id = await session.save(in: workspace) { saved(id) }
                saving = false
            }
        }
        .disabled(saving).accessibilityIdentifier("meeting.save")
    }
}

// MARK: Setup

private struct MeetingSetup: View {
    let session: MeetingSession
    @Environment(\.openURL) private var openURL
    @State private var deleting: MeetingRecording?

    var body: some View {
        Form {
            Section {
                if !session.locales.isEmpty {
                    Picker("Spoken language", selection: Binding(
                        get: { session.language }, set: { next in Task { await session.choose(next) } }
                    )) {
                        ForEach(session.locales, id: \.self) { Text(MeetingSession.name($0)).tag(Optional($0)) }
                    }
                    .pickerStyle(.navigationLink).accessibilityIdentifier("meeting.language")
                }
                speechModel
            } footer: {
                Text("This iPhone transcribes and summarizes the meeting locally. Saving deletes the audio. "
                    + "The note includes the transcript and syncs with your vault if sync is on.")
            }
            Section {
                MeetingConsent(session: session)
                Button { Task { await session.record() } } label: {
                    Label("Start recording", systemImage: "record.circle")
                        .font(.headline).frame(maxWidth: .infinity, minHeight: 44)
                }
                .disabled(!session.canRecord).accessibilityIdentifier("meeting.record")
                if session.microphoneDenied {
                    Text("Basa can’t use the microphone. Allow it in Settings to record.")
                        .foregroundStyle(.secondary)
                    Button("Open Settings") {
                        if let url = URL(string: UIApplication.openSettingsURLString) { openURL(url) }
                    }
                }
            } footer: {
                if let problem = session.language.flatMap(MeetingSummary.problem) {
                    Text("\(problem.localizedDescription) The note will have the transcript only.")
                }
            }
            if !session.pending.isEmpty {
                Section("Not saved yet") {
                    ForEach(session.pending) { recording in
                        Button { session.makeNote(recording) } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(recording.title).foregroundStyle(.primary)
                                Text("\(meetingClock(recording.seconds)) · "
                                    + (recording.transcript == nil ? "Make the note" : "Continue"))
                                    .font(.subheadline).foregroundStyle(.secondary)
                            }
                            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .swipeActions { Button("Delete", role: .destructive) { deleting = recording } }
                        .contextMenu { Button("Delete", systemImage: "trash", role: .destructive) { deleting = recording } }
                        .accessibilityIdentifier("meeting.pending.\(recording.id)")
                        if recording.transcript == nil, !session.locales.isEmpty {
                            let spoken = session.supported(recording.locale)
                            Picker("Language of this recording", selection: Binding(
                                get: { spoken }, set: { if let next = $0 { session.setLanguage(next, of: recording) } }
                            )) {
                                if spoken == nil { Text("Choose").tag(Locale?.none) }
                                ForEach(session.locales, id: \.self) {
                                    Text(MeetingSession.name($0)).tag(Optional($0))
                                }
                            }
                            .font(.subheadline)
                            .accessibilityIdentifier("meeting.pending.language.\(recording.id)")
                        }
                    }
                }
            }
        }
        .confirmationDialog("Delete this recording?", isPresented: Binding(
            get: { deleting != nil }, set: { if !$0 { deleting = nil } }
        ), titleVisibility: .visible, presenting: deleting) { recording in
            Button("Delete recording", role: .destructive) { session.discard(recording) }
        } message: { _ in Text("It has no note yet and can’t be restored.") }
    }

    @ViewBuilder private var speechModel: some View {
        switch session.model {
        case .checking:
            LabeledContent("Speech model") { ProgressView() }
        case .ready:
            LabeledContent("Speech model", value: "Ready, works offline")
        case let .downloading(fraction):
            ProgressView("Downloading speech model…", value: fraction)
        case .missing:
            Button("Download speech model", systemImage: "arrow.down.circle") { session.downloadModel() }
                .frame(minHeight: 44).accessibilityIdentifier("meeting.download")
            Text("Needed once for each language. You can record before downloading it and make the note later.")
                .font(.subheadline).foregroundStyle(.secondary)
        case .unsupported:
            Text("This iPhone can’t turn speech into text on the device, so it can’t make meeting notes.")
                .foregroundStyle(.secondary)
        }
    }
}

private struct MeetingConsent: View {
    let session: MeetingSession

    var body: some View {
        Toggle("Everyone here agrees to be recorded", isOn: Binding(get: { session.agreed }, set: session.setAgreed))
            .accessibilityIdentifier("meeting.consent")
    }
}

// MARK: Recording

private struct MeetingRecordingView: View {
    let session: MeetingSession

    private var status: String {
        if session.paused { return "Nothing is being recorded." }
        return "Keeps recording when the screen is locked. A call can pause it: "
            + (session.alertsAllowed ? "you get a notification if it stays paused."
                : "notifications are off, so check here afterwards.")
    }

    var body: some View {
        VStack(spacing: 20) {
            Spacer(minLength: 0)
            Text(meetingClock(session.seconds))
                .font(.largeTitle.monospacedDigit().weight(.semibold))
                .accessibilityLabel("Recorded time").accessibilityValue(meetingClock(session.seconds))
            ProgressView(value: session.level).tint(session.paused ? .secondary : .red)
                .frame(maxWidth: 240).accessibilityHidden(true)
            Text(status)
                .font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center)
            if session.captionsOn { captions }
            Spacer(minLength: 0)
            MeetingConsent(session: session).frame(minHeight: 44)
            if session.model == .ready {
                Toggle("Live captions", isOn: Binding(get: { session.captionsOn }, set: session.setCaptions))
                    .frame(minHeight: 44).accessibilityIdentifier("meeting.captions")
            }
            HStack(spacing: 12) {
                Button { session.togglePause() } label: {
                    Label(session.paused ? "Resume" : "Pause", systemImage: session.paused ? "play.fill" : "pause.fill")
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                .buttonStyle(.glass).disabled(session.paused && !session.agreed)
                .accessibilityIdentifier("meeting.pause")
                Button { session.stop() } label: {
                    Label("Stop", systemImage: "stop.fill").frame(maxWidth: .infinity, minHeight: 44)
                        .foregroundStyle(Color(uiColor: .systemBackground))
                }
                .buttonStyle(.glassProminent).accessibilityIdentifier("meeting.stop")
            }
        }
        .padding(20)
    }

    private var captions: some View {
        ScrollView {
            Text(session.captions.problem ?? (session.captions.text.isEmpty ? "Listening…" : session.captions.text))
                .font(.title3)
                .foregroundStyle(session.captions.text.isEmpty ? .secondary : .primary)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .defaultScrollAnchor(.bottom).frame(maxHeight: 260)
        .accessibilityIdentifier("meeting.captions.text")
    }
}

private struct MeetingProgress: View {
    let title: String
    let fraction: Double?

    var body: some View {
        VStack(spacing: 16) {
            if let fraction { ProgressView(value: fraction).frame(maxWidth: 240) } else { ProgressView() }
            Text(title).font(.headline)
            Text("Keep Basa open. If you close this, the recording is kept and you can continue later.")
                .font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center)
        }
        .padding(32).frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

// MARK: Review

private struct MeetingReview: View {
    @Bindable var session: MeetingSession

    var body: some View {
        Form {
            Section("Title") {
                TextField("Title", text: field(\.title)).accessibilityIdentifier("meeting.title")
            }
            if let problem = session.summaryProblem {
                Section {
                    Text(problem).foregroundStyle(.secondary)
                    Button("Try the summary again") { session.summarizeAgain() }
                } footer: { Text("You can save the note with the transcript only.") }
            }
            if session.current?.digest != nil {
                if session.current?.digestIsOlder == true {
                    Text("The summary below was made from the earlier transcript. Check it, or clear it before you save.")
                        .foregroundStyle(.secondary)
                }
                Section {
                    TextField("Summary", text: digest(\.summary), axis: .vertical)
                        .accessibilityIdentifier("meeting.summary")
                } header: { Text("Summary") } footer: {
                    Text("Written by a small model on this iPhone. Check it before you save.")
                }
                list("Decisions", digest(\.decisions))
                list("Actions", digest(\.actions))
                list("Open questions", digest(\.questions))
            }
            Section {
                DisclosureGroup("Transcript") {
                    ForEach(Array((session.current?.transcript ?? []).enumerated()), id: \.offset) { _, line in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(meetingClock(line.start)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                            Text(line.text).textSelection(.enabled)
                        }
                    }
                }
                Menu("Wrong language? Transcribe again") {
                    ForEach(session.locales, id: \.self) { locale in
                        Button(MeetingSession.name(locale)) { session.transcribeAgain(in: locale) }
                    }
                }
            } footer: {
                Text("Saving adds a page with the summary and the transcript, then deletes the sound.")
            }
            Section {
                Button("Save later") { session.backToSetup() }.accessibilityIdentifier("meeting.later")
            }
        }
        .scrollDismissesKeyboard(.interactively)
    }

    private func list(_ title: String, _ text: Binding<String>) -> some View {
        Section(title) { TextField("One on each line", text: text, axis: .vertical).accessibilityLabel(title) }
    }

    private func field(_ path: WritableKeyPath<MeetingRecording, String>) -> Binding<String> {
        Binding(get: { session.current?[keyPath: path] ?? "" }, set: { session.current?[keyPath: path] = $0 })
    }

    private func digest(_ path: WritableKeyPath<MeetingDigest, String>) -> Binding<String> {
        Binding(get: { session.current?.digest?[keyPath: path] ?? "" },
                set: { session.current?.digest?[keyPath: path] = $0 })
    }
}
