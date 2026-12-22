import AVFoundation
import Observation
import Speech
import UIKit

/// One visit to the meeting screen: record, turn into text, summarize, review, save.
/// Every step is written to disk first, so closing the screen or losing the app never loses a recording.
@MainActor @Observable
final class MeetingSession {
    enum Phase: Equatable { case setup, recording, transcribing(Double), summarizing, review }
    enum Model: Equatable { case checking, unsupported, missing, downloading(Double), ready }

    private(set) var phase: Phase = .setup
    private(set) var locales: [Locale] = []
    private(set) var language: Locale?
    private(set) var model: Model = .checking
    private(set) var pending: [MeetingRecording] = []
    /// The recording being made or reviewed.
    var current: MeetingRecording?
    var notice: String?
    private(set) var microphoneDenied = false
    private(set) var summaryProblem: String?
    private(set) var seconds = 0.0
    private(set) var level = 0.0
    private(set) var paused = false
    private(set) var captionsOn = false
    /// Everyone in the room agrees. Asked for each recording, and can be withdrawn during one.
    private(set) var agreed = false
    private(set) var starting = false
    private(set) var alertsAllowed = false
    let captions = LiveCaptions()

    @ObservationIgnored private let store = MeetingStore.standard
    @ObservationIgnored private var recorder: MeetingRecorder?
    @ObservationIgnored private var meter: Task<Void, Never>?
    @ObservationIgnored private var work: Task<Void, Never>?
    @ObservationIgnored private var download: Task<Void, Never>?
    @ObservationIgnored private var open = false
    @ObservationIgnored private let alert = MeetingAlert()
    private static let languageKey = "meeting.language"

    /// A recording is made only in a language this iPhone can turn into text.
    var canRecord: Bool {
        guard phase == .setup, agreed, !starting, recorder == nil, language != nil else { return false }
        return model != .checking && model != .unsupported
    }

    // MARK: Setup

    func load() async {
        open = true
        refreshPending()
        guard locales.isEmpty else { return }
        locales = await MeetingSpeech.locales().sorted { Self.name($0) < Self.name($1) }
        let saved = UserDefaults.standard.string(forKey: Self.languageKey).map(Locale.init(identifier:))
        await choose(MeetingSpeech.locale(matching: saved ?? .current)
            ?? locales.first { $0.language.languageCode == .english } ?? locales.first)
    }

    func choose(_ locale: Locale?) async {
        download?.cancel()
        // The picker compares with its own list, where the same language may be spelled another way.
        let locale = locale.flatMap { supported($0.identifier) }
        language = locale
        guard let locale else {
            model = .unsupported
            return
        }
        UserDefaults.standard.set(locale.identifier, forKey: Self.languageKey)
        model = .checking
        let status = await MeetingSpeech.status(locale)
        guard language == locale else { return }
        switch status {
        case .installed: model = .ready
        case .unsupported: model = .unsupported
        default: model = .missing
        }
    }

    func downloadModel() {
        guard let locale = language else { return }
        model = .downloading(0)
        download = Task {
            do {
                try await MeetingSpeech.install(locale) { fraction in
                    guard self.language == locale, case .downloading = self.model else { return }
                    self.model = .downloading(fraction)
                }
                if language == locale { model = .ready }
            } catch {
                guard language == locale, !Task.isCancelled else { return }
                model = .missing
                notice = "The speech model couldn’t be downloaded. Check the internet connection and try again. "
                    + "You can still record now and make the note later."
            }
        }
    }

    static func name(_ locale: Locale) -> String {
        Locale.current.localizedString(forIdentifier: locale.identifier) ?? locale.identifier
    }

    func supported(_ identifier: String) -> Locale? {
        let wanted = Locale(identifier: identifier).identifier(.bcp47)
        return locales.first { $0.identifier(.bcp47) == wanted }
    }

    /// Saved at once, so the next attempt uses it.
    func setLanguage(_ locale: Locale, of recording: MeetingRecording) {
        var recording = recording
        recording.locale = locale.identifier
        do { try store.save(recording) } catch { notice = error.localizedDescription }
        refreshPending()
    }

    // MARK: Recording

    /// Withdrawing pauses at once. Agreeing again does not start the microphone; Resume does.
    func setAgreed(_ on: Bool) {
        agreed = on
        guard !on, let recorder else { return }
        recorder.pauseByPerson()
        paused = true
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
        } catch { notice = MeetingError.microphone.localizedDescription }
    }

    func returnedToForeground() { recorder?.resumeAfterInterruption() }

    func setCaptions(_ on: Bool) {
        guard let recorder, let language else { return }
        captionsOn = on
        if on { captions.start(language, from: recorder.sink) } else { captions.stop() }
    }

    private func watch(_ recorder: MeetingRecorder) {
        meter = Task { [weak self] in
            while !Task.isCancelled {
                guard let self else { return }
                let reading = recorder.sink.reading
                seconds = reading.seconds
                paused = recorder.paused
                level = paused ? 0 : reading.level
                if let failure = reading.failure {
                    // Keep what was written; the person decides what to do with it.
                    finishRecording()
                    alert.stopped()
                    phase = .setup
                    notice = "The recording stopped. \(failure.localizedDescription) What was recorded is kept."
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
        meter?.cancel()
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
            notice = "Nothing was recorded."
            return
        }
        makeNote(current)
    }

    func stopAndKeep() {
        finishRecording()
        phase = .setup
    }

    func stopAndDelete() {
        finishRecording()
        if let current { discard(current) }
        phase = .setup
    }

    // MARK: Text and summary

    /// Continues from whatever is already done.
    func makeNote(_ recording: MeetingRecording) {
        guard phase == .setup || phase == .recording else { return }
        current = recording
        summaryProblem = nil
        phase = recording.transcript == nil ? .transcribing(0) : .summarizing
        work = Task {
            // A locked phone pauses the models, so keep the screen on while they work.
            UIApplication.shared.isIdleTimerDisabled = true
            defer { UIApplication.shared.isIdleTimerDisabled = false }
            do {
                if recording.transcript == nil {
                    current?.transcript = try await transcribe(recording, in: Locale(identifier: recording.locale))
                    persist()
                }
            } catch {
                guard !Task.isCancelled else { return }
                // Shows the download button when that language's model is what is missing.
                if let locale = supported(recording.locale) { await choose(locale) }
                current = nil
                refreshPending()
                phase = .setup
                notice = "\(error.localizedDescription) The recording is kept on this iPhone. If the meeting was "
                    + "in another language, change it under “Not saved yet” and try again."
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
        phase = .transcribing(0)
        work = Task {
            UIApplication.shared.isIdleTimerDisabled = true
            defer { UIApplication.shared.isIdleTimerDisabled = false }
            do {
                let lines = try await transcribe(recording, in: locale)
                current?.locale = locale.identifier
                current?.transcript = lines
                if recording.digest != nil { current?.digestIsOlder = true }
            } catch {
                guard !Task.isCancelled else { return }
                notice = "\(error.localizedDescription) Your note is unchanged."
                if case MeetingSpeechError.notInstalled = error {
                    await choose(locale)
                    notice = "The speech model for \(Self.name(locale)) isn’t on this iPhone yet. Your note is "
                        + "unchanged. Tap Save later to go back and download it."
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

    func save(in workspace: Workspace) async -> String? {
        guard let recording = current else { return nil }
        persist()
        do {
            try await workspace.perform { try $0.saveMeeting(recording) }
        } catch {
            workspace.report(error)
            notice = workspace.errorMessage
            workspace.errorMessage = nil
            return nil
        }
        discard(recording)
        workspace.refresh()
        Feedback.success()
        return recording.id
    }

    /// The screen is closing.
    func leave() {
        open = false
        settle()
    }

    /// Edits so far are kept with the recording.
    private func settle() {
        work?.cancel()
        download?.cancel()
        if phase == .recording { finishRecording() }
        if phase == .review { persist() }
    }

    func backToSetup() {
        settle()
        phase = .setup
        current = nil
        refreshPending()
    }

    func discard(_ recording: MeetingRecording) {
        do { try store.delete(recording.id) } catch { notice = error.localizedDescription }
        if current?.id == recording.id { current = nil }
        refreshPending()
    }

    private func persist() {
        guard let current else { return }
        do { try store.save(current) } catch { notice = error.localizedDescription }
    }

    private func refreshPending() {
        do { pending = try store.pending() } catch { notice = error.localizedDescription }
    }
}
