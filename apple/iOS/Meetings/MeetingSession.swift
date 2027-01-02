import AVFoundation
import Observation
import Speech
import UIKit

/// The one meeting being recorded, turned into text, summarized or reviewed. It outlives the screen, so the
/// person can use the rest of Basa meanwhile. Every step is written to disk first: losing the app never loses
/// a recording.
struct SavedNote: Equatable {
    let id: String
    var parent: String?
    var chosenGone: Bool
}

@MainActor @Observable
final class MeetingSession {
    /// `stuck` keeps the recording at hand with the reason it has no note yet.
    enum Phase: Equatable { case setup, recording, transcribing(Double), summarizing, review, stuck(String) }

    let models = MeetingModels()
    let history = MeetingHistory()
    private(set) var phase: Phase = .setup
    private(set) var language: Locale?
    private(set) var pending: [MeetingRecording] = []
    /// The recording being made or reviewed.
    var current: MeetingRecording?
    var notice: String?
    private(set) var microphoneDenied = false
    private(set) var summaryProblem: String?
    private(set) var seconds = 0.0
    private(set) var paused = false
    /// The system paused it, for example for a call.
    private(set) var interrupted = false
    private(set) var saving = false
    /// The note just saved, until its screen closes: where it went, and whether the chosen place was gone.
    var saved: SavedNote?
    /// The language chosen for transcribing again, while its model is missing.
    private(set) var wanted: Locale?
    private(set) var captionsOn = false
    /// Everyone in the room agrees. Asked for each recording, and can be withdrawn during one.
    private(set) var agreed = false
    private(set) var starting = false
    private(set) var alertsAllowed = false
    let captions = LiveCaptions()

    @ObservationIgnored private let store: MeetingStore
    @ObservationIgnored private var recorder: MeetingRecorder?
    @ObservationIgnored private var watcher: Task<Void, Never>?
    @ObservationIgnored private var work: Task<Void, Never>?
    @ObservationIgnored private var open = false
    @ObservationIgnored private let alert = MeetingAlert()
    private static let languageKey = "meeting.language"

    init(store: MeetingStore = .standard) {
        self.store = store
        let center = NotificationCenter.default
        center.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) {
            [weak self] _ in MainActor.assumeIsolated { self?.recorder?.resumeAfterInterruption() }
        }
        center.addObserver(forName: UIApplication.didEnterBackgroundNotification, object: nil, queue: .main) {
            [weak self] _ in MainActor.assumeIsolated { if self?.phase == .review { self?.persist() } }
        }
    }

    var isRecording: Bool { phase == .recording }
    /// Something is going on that the person can return to.
    var isActive: Bool { phase != .setup }
    /// What the microphone hears, for drawing.
    var meter: MeetingMeter? { phase == .recording ? recorder?.sink.meter : nil }
    /// Recordings without a saved note, except the one at hand.
    var waiting: [MeetingRecording] { isActive ? pending.filter { $0.id != current?.id } : pending }

    /// A recording is made only in a language this iPhone can turn into text.
    var canRecord: Bool {
        phase == .setup && agreed && !starting && recorder == nil && language != nil
    }

    // MARK: Setup

    /// The languages of this iPhone and the one to begin with.
    func prepare() async {
        await models.load()
        guard language == nil else { return }
        let saved = UserDefaults.standard.string(forKey: Self.languageKey).map(Locale.init(identifier:))
        let match = await MeetingSpeech.locale(matching: saved ?? .current)
        language = match.flatMap { models.supported($0.identifier) }
            ?? models.locales.first { $0.language.languageCode == .english } ?? models.locales.first
    }

    func choose(_ locale: Locale?) {
        guard let locale else { return }
        language = locale
        UserDefaults.standard.set(locale.identifier, forKey: Self.languageKey)
    }

    func screenOpened() async {
        open = true
        if captionsOn { startCaptions() }
        refreshPending()
        await prepare()
    }

    /// Recording and writing the note continue. Agreement given for a recording that never began does not.
    func screenClosed() {
        open = false
        captions.stop()
        if phase == .setup { agreed = false }
    }

    /// Saved at once, so the next attempt uses it.
    func setLanguage(_ locale: Locale, of recording: MeetingRecording) {
        var recording = recording
        recording.locale = locale.identifier
        do { try store.save(recording) } catch { notice = error.localizedDescription }
        if current?.id == recording.id { current = recording }
        refreshPending()
    }

    // MARK: Recording

    /// Withdrawing pauses at once. Agreeing again does not start the microphone; Resume does.
    func setAgreed(_ on: Bool) {
        agreed = on
        guard !on, let recorder else { return }
        recorder.pauseByPerson()
        paused = true
        interrupted = false
        alert.clear()
    }

    func record() async {
        guard canRecord else { return }
        starting = true
        defer { starting = false }
        let allowed = await AVAudioApplication.requestRecordPermission()
        microphoneDenied = !allowed
        alertsAllowed = await MeetingAlert.allowed()
        // The screen may have closed, or someone may have disagreed, while iOS was asking.
        guard allowed, open, phase == .setup, agreed, let language else { return }
        let recording = MeetingRecording(locale: language)
        do {
            try store.save(recording)
            let recorder = try MeetingRecorder(writingTo: store.audio(recording.id))
            self.recorder = recorder
            recorder.interruptionChanged = { [alert] interrupted in
                if interrupted { alert.paused() } else { alert.clear() }
            }
            alert.clear()
            try recorder.start()
            current = recording
            seconds = 0
            paused = false
            interrupted = false
            captionsOn = false
            phase = .recording
            Feedback.success()
            watch(recorder)
        } catch {
            recorder?.stop()
            recorder = nil
            notice = error.localizedDescription
            do { try store.delete(recording.id) } catch { notice = error.localizedDescription }
        }
    }

    func togglePause() {
        guard let recorder else { return }
        do {
            if !recorder.paused {
                recorder.pauseByPerson()
            } else if agreed {
                try recorder.resume()
                alert.clear()
            }
            paused = recorder.paused
            interrupted = recorder.interrupted
        } catch { notice = MeetingError.microphone.localizedDescription }
    }

    func setCaptions(_ on: Bool) {
        captionsOn = on
        if on { startCaptions() } else { captions.stop() }
    }

    private func startCaptions() {
        guard let recorder, let current else { return }
        captions.start(Locale(identifier: current.locale), from: recorder.sink)
    }

    /// Changes only what the screen shows differently. The waveform reads the sound by itself.
    private func watch(_ recorder: MeetingRecorder) {
        watcher = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                let reading = recorder.sink.reading
                let whole = reading.seconds.rounded(.down)
                if whole != seconds { seconds = whole }
                if paused != recorder.paused { paused = recorder.paused }
                if interrupted != recorder.interrupted { interrupted = recorder.interrupted }
                if let failure = reading.failure {
                    // Keep what was written; the person decides what to do with it.
                    finishRecording()
                    alert.stopped()
                    phase = .stuck(String(localized: "The recording stopped. \(failure.localizedDescription) What was recorded is kept."))
                    return
                }
                try? await Task.sleep(for: .milliseconds(100))
            }
        }
    }

    /// Closes the file and keeps the recording on this iPhone.
    private func finishRecording() {
        guard let recorder, var recording = current else { return }
        captions.stop()
        captionsOn = false
        watcher?.cancel()
        recorder.stop()
        alert.clear()
        self.recorder = nil
        agreed = false
        recording.seconds = recorder.sink.reading.seconds
        current = recording
        persist()
        refreshPending()
    }

    func stop() {
        finishRecording()
        guard let current else { return }
        guard current.seconds > 0 else {
            discard(current)
            phase = .setup
            notice = String(localized: "Nothing was recorded.")
            return
        }
        makeNote(current)
    }

    func stopAndKeep() {
        finishRecording()
        current = nil
        phase = .setup
    }

    /// Stops whatever is being done with the meeting at hand and deletes it.
    func deleteCurrent() {
        work?.cancel()
        finishRecording()
        if let current { discard(current) }
        wanted = nil
        phase = .setup
    }

    // MARK: Text and summary

    /// Continues from whatever is already done.
    func makeNote(_ recording: MeetingRecording) {
        switch phase {
        case .setup, .recording, .stuck: break
        default: return
        }
        current = recording
        summaryProblem = nil
        phase = recording.transcript == nil ? .transcribing(0) : .summarizing
        work = Task {
            // A locked phone pauses the models, so keep the screen on while they work.
            UIApplication.shared.isIdleTimerDisabled = true
            defer { UIApplication.shared.isIdleTimerDisabled = false }
            do {
                if recording.transcript == nil {
                    let lines = try await transcribe(recording, in: Locale(identifier: recording.locale))
                    try Task.checkCancellation()
                    current?.transcript = lines
                    persist()
                }
            } catch {
                guard !Task.isCancelled else { return }
                await models.load()
                guard !Task.isCancelled else { return }
                phase = .stuck(error.localizedDescription)
                return
            }
            if current?.digest == nil { await summarize() }
            if !Task.isCancelled { phase = .review }
        }
    }

    private func transcribe(_ recording: MeetingRecording, in locale: Locale) async throws -> [TranscriptLine] {
        try await MeetingSpeech.transcribe(store.audio(recording.id), locale: locale) { [weak self] fraction in
            if let self, case .transcribing = phase { phase = .transcribing(fraction) }
        }
    }

    private func summarize() async {
        guard let recording = current, let transcript = recording.transcript else { return }
        phase = .summarizing
        summaryProblem = nil
        do {
            let digest = try await MeetingSummary.summarize(transcript, locale: Locale(identifier: recording.locale))
            try Task.checkCancellation()
            current?.digest = digest
            current?.digestIsOlder = nil
            persist()
        } catch {
            if !Task.isCancelled { summaryProblem = error.localizedDescription }
        }
    }

    func summarizeAgain() {
        guard phase == .review else { return }
        persist()
        phase = .summarizing
        work = Task {
            UIApplication.shared.isIdleTimerDisabled = true
            defer { UIApplication.shared.isIdleTimerDisabled = false }
            await summarize()
            if !Task.isCancelled { phase = .review }
        }
    }

    /// The wrong language gives nonsense, and the audio goes away with the note, so it can be changed first.
    /// The note with the person's edits stays, on screen and on disk, until there is something to replace it.
    func transcribeAgain(in locale: Locale) {
        guard phase == .review, let recording = current else { return }
        persist()
        wanted = nil
        phase = .transcribing(0)
        work = Task {
            UIApplication.shared.isIdleTimerDisabled = true
            defer { UIApplication.shared.isIdleTimerDisabled = false }
            do {
                let lines = try await transcribe(recording, in: locale)
                try Task.checkCancellation()
                current?.locale = locale.identifier
                current?.transcript = lines
                if recording.digest != nil { current?.digestIsOlder = true }
            } catch {
                guard !Task.isCancelled else { return }
                if case MeetingSpeechError.notInstalled = error {
                    await models.load()
                    wanted = locale
                } else {
                    notice = String(localized: "\(error.localizedDescription) Your note is unchanged.")
                }
                if !Task.isCancelled { phase = .review }
                return
            }
            await summarize()
            guard !Task.isCancelled else { return }
            persist()
            phase = .review
        }
    }

    // MARK: Saving

    func save(in workspace: Workspace) async {
        guard phase == .review, !saving, let recording = current else { return }
        saving = true
        defer { saving = false }
        persist()
        let chosen = workspace.meetingNotesParent
        let parent: String?
        do {
            parent = try await workspace.perform { try $0.saveMeeting(recording, under: chosen) }
        } catch {
            workspace.report(error)
            notice = workspace.errorMessage
            workspace.errorMessage = nil
            return
        }
        discard(recording)
        wanted = nil
        saved = SavedNote(id: recording.id, parent: parent, chosenGone: chosen != nil && parent == nil)
        phase = .setup
        workspace.refresh()
        Feedback.success()
    }

    /// Stops working on the meeting at hand. It stays on this iPhone with everything done so far.
    @discardableResult
    func putAside() -> Bool {
        guard !isRecording, !saving else { return false }
        if phase == .review, !persist() { return false }
        work?.cancel()
        current = nil
        wanted = nil
        phase = .setup
        refreshPending()
        return true
    }

    func discard(_ recording: MeetingRecording) {
        do { try store.delete(recording.id) } catch { notice = error.localizedDescription }
        if current?.id == recording.id { current = nil }
        refreshPending()
    }

    @discardableResult
    private func persist() -> Bool {
        guard let current else { return true }
        do {
            try store.save(current)
            return true
        } catch {
            notice = error.localizedDescription
            return false
        }
    }

    func refreshPending() {
        do { pending = try store.pending() } catch { notice = error.localizedDescription }
    }
}
