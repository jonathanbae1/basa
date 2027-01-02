import SwiftUI

/// The meeting at hand, over whatever the person was doing. Closing it leaves a recording or its note running;
/// `MeetingMiniBar` leads back.
struct MeetingView: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var deleting = false

    private var session: MeetingSession { workspace.meetings }

    /// A change of step moves the screen; progress within one does not.
    private var step: Int {
        switch session.phase {
        case .setup: session.saved == nil ? 0 : 5
        case .recording: 1
        case .transcribing, .summarizing: 2
        case .review: 3
        case .stuck: 4
        }
    }

    var body: some View {
        NavigationStack {
            ZStack {
                screen.id(step).transition(reduceMotion ? .opacity : AnyTransition(.blurReplace))
            }
            .animation(reduceMotion ? .easeOut(duration: 0.14) : .smooth(duration: 0.35), value: step)
            .canvasBackground()
            .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
            .toolbar { toolbar }
        }
        .interactiveDismissDisabled()
        .task { await session.screenOpened() }
        .onDisappear {
            session.saved = nil
            session.screenClosed()
        }
        .confirmationDialog("Delete this recording?", isPresented: $deleting, titleVisibility: .visible) {
            Button("Delete recording", role: .destructive) {
                session.deleteCurrent()
                dismiss()
            }
        } message: { Text("It has no saved note and can’t be restored.") }
        .meetingNotice(session, when: true)
    }

    @ViewBuilder private var screen: some View {
        switch session.phase {
        case .setup:
            if let saved = session.saved { MeetingSaved(note: saved) } else { MeetingSetup(session: session) }
        case .recording: MeetingRecordingView(session: session)
        case .transcribing, .summarizing: MeetingProgress(session: session)
        case .review: MeetingReview(session: session)
        case let .stuck(reason): MeetingStuck(session: session, reason: reason)
        }
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        ToolbarItem(placement: .cancellationAction) {
            Button(runs ? "Minimize" : "Close", systemImage: runs ? "chevron.down" : "xmark") {
                if !runs, !session.putAside() { return }
                dismiss()
            }
            .disabled(session.saving).accessibilityIdentifier("meeting.close")
        }
        if session.phase == .review {
            ToolbarItem(placement: .confirmationAction) {
                Button("Save") { Task { await session.save(in: workspace) } }
                .disabled(session.saving).accessibilityIdentifier("meeting.save")
            }
        } else if session.isActive {
            ToolbarItem(placement: .primaryAction) {
                Menu("More", systemImage: "ellipsis") {
                    if session.isRecording {
                        Button("Stop without making a note", systemImage: "tray.and.arrow.down") {
                            session.stopAndKeep()
                            dismiss()
                        }
                    } else if runs {
                        Button("Continue later", systemImage: "clock") {
                            if session.putAside() { dismiss() }
                        }
                    }
                    Button("Delete recording", systemImage: "trash", role: .destructive) { deleting = true }
                }
                .accessibilityIdentifier("meeting.more")
            }
        }
    }

    /// Work that goes on without this screen.
    private var runs: Bool { step == 1 || step == 2 }

    private var title: String {
        switch session.phase {
        case .setup: session.saved == nil ? String(localized: "Record a meeting") : String(localized: "Note saved")
        case .recording: session.paused ? String(localized: "Paused") : String(localized: "Recording")
        case .transcribing, .summarizing: String(localized: "Making the note")
        case .review: String(localized: "Review the note")
        case .stuck: String(localized: "No note yet")
        }
    }
}

extension View {
    /// Whatever went wrong, on the one screen that is in front.
    func meetingNotice(_ session: MeetingSession, when shown: Bool) -> some View {
        alert("Meeting", isPresented: Binding(
            get: { shown && session.notice != nil }, set: { if !$0 { session.notice = nil } }
        )) { Button("OK") {} } message: { Text(session.notice ?? "") }
        .alert("Speech model", isPresented: Binding(
            get: { shown && session.models.problem != nil }, set: { if !$0 { session.models.problem = nil } }
        )) { Button("OK") {} } message: { Text(session.models.problem ?? "") }
    }
}

// MARK: Setup

private struct MeetingSetup: View {
    let session: MeetingSession
    @Environment(Workspace.self) private var workspace
    @Environment(\.openURL) private var openURL
    @State private var choosing = false

    var body: some View {
        let chosen = workspace.meetingNotesParent
        let gone = chosen != nil && workspace.page(chosen)?.takesMovedPages != true
        let place = gone ? nil : chosen
        CanvasForm {
            Section {
                if let language = session.language {
                    Picker("Spoken language", selection: Binding(
                        get: { session.language }, set: { session.choose($0) }
                    )) {
                        ForEach(session.models.locales, id: \.self) {
                            Text(MeetingModels.name($0)).tag(Optional($0))
                        }
                    }
                    .pickerStyle(.navigationLink).accessibilityIdentifier("meeting.language")
                    MeetingModelRow(models: session.models, locale: language)
                    if session.models.state(language) == .available {
                        Text("Needed once for each language. You can record before downloading it and make the note later.")
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                } else if session.models.loaded, session.models.locales.isEmpty {
                    Text("This iPhone can’t turn speech into text on the device, so it can’t make meeting notes.")
                        .foregroundStyle(.secondary)
                } else {
                    HStack { ActivityMark(.checking); Text("Checking languages…") }
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
            } footer: {
                if session.language != nil {
                    Text("Audio stays on this iPhone and is deleted when you save. The note includes the transcript and syncs if workspace sync is on.")
                }
            }
            Section {
                Button { choosing = true } label: {
                    HStack {
                        Text("New notes go to \(workspace.placeName(place))").foregroundStyle(Color.primary)
                        Spacer()
                        Text("Change…")
                    }
                }
                .accessibilityIdentifier("meeting.place")
            } footer: {
                if gone { Text("The chosen place is gone, so new notes go to the top level.") }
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
        }
        .sheet(isPresented: $choosing) {
            MovePages(ids: [], title: String(localized: "Save new meeting notes to…"), current: .some(place)) {
                workspace.meetingNotesParent = $0
            }
        }
    }
}

// MARK: Saved

private struct MeetingSaved: View {
    let note: SavedNote
    @Environment(Workspace.self) private var workspace
    @State private var moving = false

    var body: some View {
        // The tree may not have the new page yet.
        let parent = if let page = workspace.page(note.id) { page.parentId } else { note.parent }
        CanvasForm {
            Section {
                Label("Saved in \(workspace.placeName(parent))", systemImage: "checkmark.circle.fill")
                    .accessibilityIdentifier("meeting.saved")
                Button("Move to…", systemImage: "folder") { moving = true }.accessibilityIdentifier("meeting.saved.move")
            } footer: {
                if note.chosenGone { Text("The chosen place is gone, so the note was saved at the top level.") }
            }
            Section {
                Button {
                    workspace.open(note.id)
                    workspace.showMeeting = false
                } label: {
                    Text("Open the note").font(.headline).frame(maxWidth: .infinity, minHeight: 44)
                }
                .accessibilityIdentifier("meeting.saved.open")
            }
        }
        .sheet(isPresented: $moving) {
            MovePages(ids: [note.id], current: .some(parent)) { place in
                workspace.move([note.id], to: place) {
                    workspace.meetingNotesParent = place
                    workspace.meetings.saved?.chosenGone = false
                    workspace.meetings.saved?.parent = place
                }
            }
        }
    }
}

extension Workspace {
    /// A place for a meeting note, by its name.
    func placeName(_ id: String?) -> String {
        guard let title = page(id)?.title else { return String(localized: "Top level") }
        return title.isEmpty ? String(localized: "Untitled") : title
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
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var status: String {
        if session.interrupted {
            return String(localized: "A call or another app took the microphone. Recording continues when it is free, or tap Resume.")
        }
        if session.paused { return String(localized: "Nothing is being recorded.") }
        return session.alertsAllowed
            ? String(localized: "Keeps recording when the screen is locked or you use the rest of Basa. A call can pause it: you get a notification if it stays paused.")
            : String(localized: "Keeps recording when the screen is locked or you use the rest of Basa. A call can pause it: notifications are off, so check here afterwards.")
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 24) {
                Text(meetingClock(session.seconds))
                    .font(.system(size: 56, weight: .semibold, design: .rounded).monospacedDigit())
                    .minimumScaleFactor(0.5).lineLimit(1)
                    .foregroundStyle(session.paused ? .secondary : .primary)
                    .contentTransition(reduceMotion ? .identity : .numericText())
                    .animation(reduceMotion ? nil : .snappy(duration: 0.2), value: session.seconds)
                    .accessibilityLabel("Recorded time").accessibilityValue(meetingClock(session.seconds))
                MeetingWave(meter: session.meter, paused: session.paused)
                    .frame(height: 168).padding(.horizontal, -20)
                Text(status)
                    .font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.center)
                    .fixedSize(horizontal: false, vertical: true)
                if session.captionsOn { captions }
            }
            .padding(.horizontal, 20).padding(.top, 36).padding(.bottom, 20)
            .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
        .defaultScrollAnchor(session.captionsOn ? .bottom : .top)
        .safeAreaInset(edge: .bottom) { controls }
    }

    private var captions: some View {
        Text(verbatim: session.captions.problem
            ?? (session.captions.text.isEmpty ? String(localized: "Listening…") : session.captions.text))
            .font(.title3)
            .foregroundStyle(session.captions.text.isEmpty ? .secondary : .primary)
            .frame(maxWidth: .infinity, alignment: .leading)
            .accessibilityIdentifier("meeting.captions.text")
    }

    private var controls: some View {
        VStack(spacing: 12) {
            VStack(spacing: 0) {
                MeetingConsent(session: session).frame(minHeight: 48)
                if let current = session.current, session.models.isInstalled(Locale(identifier: current.locale)) {
                    Divider()
                    Toggle("Live captions", isOn: Binding(get: { session.captionsOn }, set: session.setCaptions))
                        .frame(minHeight: 48).accessibilityIdentifier("meeting.captions")
                }
            }
            .padding(.horizontal, 16)
            .background(Color.basaCard, in: .rect(cornerRadius: 16, style: .continuous))
            HStack(spacing: 12) {
                Button { session.togglePause() } label: {
                    Label(session.paused ? "Resume" : "Pause", systemImage: session.paused ? "play.fill" : "pause.fill")
                        .contentTransition(reduceMotion ? .identity : .symbolEffect(.replace))
                        .frame(maxWidth: .infinity, minHeight: 44)
                }
                .buttonStyle(.glass).disabled(session.paused && !session.agreed)
                .accessibilityIdentifier("meeting.pause")
                Button { session.stop() } label: {
                    Label("Stop", systemImage: "stop.fill").frame(maxWidth: .infinity, minHeight: 44)
                        .foregroundStyle(.white)
                }
                .buttonStyle(.glassProminent).accessibilityIdentifier("meeting.stop")
            }
        }
        .padding(.horizontal, 20).padding(.vertical, 12)
        .background(Color.basaCanvas)
    }
}

// MARK: Making the note

private struct MeetingProgress: View {
    let session: MeetingSession

    private var fraction: Double? {
        if case let .transcribing(fraction) = session.phase { fraction } else { nil }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                Text(session.current?.title ?? "").font(.title2.weight(.semibold))
                Text(meetingClock(session.current?.seconds ?? 0))
                    .font(.subheadline.monospacedDigit()).foregroundStyle(.secondary).padding(.top, 4)
                VStack(spacing: 0) {
                    row(String(localized: "Recorded"), done: true)
                    Divider()
                    row(String(localized: "Turning speech into text"), done: fraction == nil, progress: fraction)
                    Divider()
                    row(String(localized: "Writing the summary"), done: false, waiting: fraction != nil)
                }
                .padding(.horizontal, 16)
                .background(Color.basaCard, in: .rect(cornerRadius: 16, style: .continuous))
                .padding(.vertical, 24)
                Text("Keep Basa open. You can close this screen and use the rest of Basa meanwhile. If Basa closes, the recording is kept and you can continue later.")
                    .font(.subheadline).foregroundStyle(.secondary)
            }
            .padding(20).frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func row(_ title: String, done: Bool, waiting: Bool = false, progress: Double? = nil) -> some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 8) {
                Text(title).foregroundStyle(waiting ? .secondary : .primary)
                if let progress { ProgressView(value: min(1, max(0, progress))) }
            }
            Spacer(minLength: 0)
            if done {
                Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(.tint).accessibilityLabel("Done")
            } else if !waiting {
                ActivityMark(progress == nil ? .writing : .listening)
            }
        }
        .frame(minHeight: 52).padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }
}

// MARK: No note yet

private struct MeetingStuck: View {
    let session: MeetingSession
    let reason: String

    var body: some View {
        CanvasForm {
            if let recording = session.current {
                let spoken = session.models.supported(recording.locale)
                Section {
                    LabeledContent(recording.title) { Text(meetingClock(recording.seconds)).monospacedDigit() }
                } footer: { Text(reason) }
                if recording.transcript == nil, session.models.loaded, !session.models.locales.isEmpty {
                    Section {
                        Picker("Spoken language", selection: Binding(
                            get: { spoken }, set: { if let next = $0 { session.setLanguage(next, of: recording) } }
                        )) {
                            if spoken == nil { Text("Choose").tag(Locale?.none) }
                            ForEach(session.models.locales, id: \.self) {
                                Text(MeetingModels.name($0)).tag(Optional($0))
                            }
                        }
                        .pickerStyle(.navigationLink)
                        if let spoken { MeetingModelRow(models: session.models, locale: spoken) }
                    } footer: { Text("If the meeting was in another language, choose it and try again.") }
                }
                Section {
                    Button { session.makeNote(recording) } label: {
                        Text("Make the note").font(.headline).frame(maxWidth: .infinity, minHeight: 44)
                    }
                    .disabled(recording.seconds == 0 || (recording.transcript == nil
                        && spoken.map(session.models.isInstalled) != true))
                    .accessibilityIdentifier("meeting.retry")
                } footer: { Text("The recording stays on this iPhone until you save its note or delete it.") }
            }
        }
    }
}

// MARK: Review

private struct MeetingReview: View {
    @Bindable var session: MeetingSession

    var body: some View {
        CanvasForm {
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
                list(String(localized: "Decisions"), digest(\.decisions))
                list(String(localized: "Actions"), digest(\.actions))
                list(String(localized: "Open questions"), digest(\.questions))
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
                    ForEach(session.models.locales, id: \.self) { locale in
                        Button(MeetingModels.name(locale)) { session.transcribeAgain(in: locale) }
                    }
                }
                if let wanted = session.wanted {
                    let name = MeetingModels.name(wanted)
                    if session.models.isInstalled(wanted) {
                        Button("Transcribe again in \(name)") { session.transcribeAgain(in: wanted) }
                    } else {
                        Text("The speech model for \(name) isn’t on this iPhone yet. Your note is unchanged.")
                            .font(.subheadline).foregroundStyle(.secondary)
                        MeetingModelRow(models: session.models, locale: wanted)
                    }
                }
            } footer: {
                Text("Saving adds a page with the summary and the transcript, then deletes the sound. If you close this without saving, the note waits in Meetings.")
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
