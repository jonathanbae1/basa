import AVFoundation
import Observation
import Speech

enum MeetingSpeechError: LocalizedError {
    case unsupported, notInstalled, noSpeech

    var errorDescription: String? {
        switch self {
        case .unsupported: String(localized: "This iPhone can’t turn this language into text.")
        case .notInstalled: String(localized: "The speech model for this language isn’t on this iPhone yet. Download it, then try again.")
        case .noSpeech: String(localized: "No speech was found in this recording.")
        }
    }
}

/// Apple's on-device speech model. The sound never leaves the iPhone; only the model itself is downloaded.
enum MeetingSpeech {
    static func locales() async -> [Locale] {
        guard SpeechTranscriber.isAvailable else { return [] }
        return await SpeechTranscriber.supportedLocales
    }

    static func installed() async -> [Locale] {
        guard SpeechTranscriber.isAvailable else { return [] }
        return await SpeechTranscriber.installedLocales
    }

    static func locale(matching locale: Locale) async -> Locale? {
        await SpeechTranscriber.supportedLocale(equivalentTo: locale)
    }

    static func status(_ locale: Locale) async -> AssetInventory.Status {
        guard SpeechTranscriber.isAvailable else { return .unsupported }
        // The inventory can report only “supported” until this app reserves a
        // language that is already on disk. Reserve it on use, not on browse.
        if await SpeechTranscriber.installedLocales.contains(where: {
            $0.identifier(.bcp47) == locale.identifier(.bcp47)
        }) { return .installed }
        return await AssetInventory.status(forModules: [SpeechTranscriber(locale: locale, preset: .transcription)])
    }

    /// Needs the internet once per language.
    static func install(_ locale: Locale, progress: @escaping @MainActor (Double) -> Void) async throws {
        try await reserve(locale)
        let modules = [SpeechTranscriber(locale: locale, preset: .transcription)]
        guard let request = try await AssetInventory.assetInstallationRequest(supporting: modules) else { return }
        let watcher = Task { @MainActor in
            while !Task.isCancelled {
                progress(request.progress.fractionCompleted)
                try await Task.sleep(for: .milliseconds(250))
            }
        }
        defer { watcher.cancel() }
        let download = request.progress
        try await withTaskCancellationHandler { try await request.downloadAndInstall() } onCancel: { download.cancel() }
    }

    /// Lets iOS delete the model once nothing else uses it.
    static func release(_ locale: Locale) async {
        guard let held = await AssetInventory.reservedLocales.first(where: {
            $0.identifier(.bcp47) == locale.identifier(.bcp47)
        }) else { return }
        _ = await AssetInventory.release(reservedLocale: held)
    }

    /// The system lets an app hold a few languages at a time; give up another one when the limit is reached.
    static func reserve(_ locale: Locale) async throws {
        let held = await AssetInventory.reservedLocales
        guard !held.contains(where: { $0.identifier(.bcp47) == locale.identifier(.bcp47) }) else { return }
        if held.count >= AssetInventory.maximumReservedLocales, let oldest = held.first {
            _ = await AssetInventory.release(reservedLocale: oldest)
        }
        _ = try await AssetInventory.reserve(locale: locale)
    }

    static func ready(_ locale: Locale) async throws {
        switch await status(locale) {
        case .installed: try await reserve(locale)
        case .unsupported: throw MeetingSpeechError.unsupported
        default: throw MeetingSpeechError.notInstalled
        }
    }

    static func transcribe(_ url: URL, locale: Locale,
                           progress: @escaping @MainActor (Double) -> Void) async throws -> [TranscriptLine] {
        try await ready(locale)
        let file = try AVAudioFile(forReading: url)
        let seconds = Double(file.length) / file.processingFormat.sampleRate
        guard seconds > 0 else { throw MeetingSpeechError.noSpeech }
        let transcriber = SpeechTranscriber(locale: locale, preset: .transcription)
        let analyzer = SpeechAnalyzer(modules: [transcriber])
        let reader = Task {
            var lines: [TranscriptLine] = []
            var end = 0.0
            for try await result in transcriber.results {
                append(String(result.text.characters), from: result.range.start.seconds, after: end, to: &lines)
                end = result.range.end.seconds
                await progress(min(1, end / seconds))
            }
            return lines
        }
        let lines = try await withTaskCancellationHandler {
            do {
                if let last = try await analyzer.analyzeSequence(from: file) {
                    try await analyzer.finalizeAndFinish(through: last)
                } else {
                    await analyzer.cancelAndFinishNow()
                }
                return try await reader.value
            } catch {
                reader.cancel()
                await analyzer.cancelAndFinishNow()
                throw error
            }
        } onCancel: {
            reader.cancel()
            Task { await analyzer.cancelAndFinishNow() }
        }
        try Task.checkCancellation()
        guard !lines.isEmpty else { throw MeetingSpeechError.noSpeech }
        return lines
    }

    /// Results are short phrases. Join them into paragraphs, broken at a pause or a comfortable length.
    static func append(_ text: String, from start: Double, after end: Double, to lines: inout [TranscriptLine]) {
        let phrase = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !phrase.isEmpty else { return }
        if let last = lines.indices.last, start - end < 2, lines[last].text.count < 400 {
            // Keep the model's own spacing: Chinese and Japanese phrases join without a space.
            let spaced = text.first?.isWhitespace == true || lines[last].text.last?.isASCII == true
                || phrase.unicodeScalars.first.map { (0xAC00...0xD7A3).contains($0.value) } == true
            lines[last].text += (spaced ? " " : "") + phrase
        } else {
            lines.append(TranscriptLine(start: start, text: phrase))
        }
    }
}

/// Captions shown while recording. They are thrown away: the note's transcript is made from the saved audio.
@MainActor @Observable
final class LiveCaptions {
    private(set) var text = ""
    private(set) var problem: String?
    @ObservationIgnored private var task: Task<Void, Never>?

    func start(_ locale: Locale, from sink: MeetingAudioSink) {
        let previous = task
        previous?.cancel()
        text = ""
        problem = nil
        task = Task {
            await previous?.value
            do { try await run(locale, from: sink) } catch {
                if !Task.isCancelled { problem = error.localizedDescription }
            }
        }
    }

    func stop() {
        task?.cancel()
        text = ""
        problem = nil
    }

    private func run(_ locale: Locale, from sink: MeetingAudioSink) async throws {
        try await MeetingSpeech.ready(locale)
        let transcriber = SpeechTranscriber(locale: locale, transcriptionOptions: [],
                                            reportingOptions: [.volatileResults, .fastResults], attributeOptions: [])
        guard let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcriber]) else {
            throw MeetingSpeechError.unsupported
        }
        let analyzer = SpeechAnalyzer(modules: [transcriber])
        // Bounded: if the model falls behind, captions skip rather than fill memory during a long meeting.
        let (inputs, feed) = AsyncStream.makeStream(of: AnalyzerInput.self, bufferingPolicy: .bufferingNewest(100))
        try await analyzer.start(inputSequence: inputs)
        try Task.checkCancellation()
        sink.setCaptions(feed, format: format)
        let outcome: Result<Void, Error>
        do {
            var settled = ""
            for try await result in transcriber.results {
                let latest = String(result.text.characters)
                if result.isFinal { settled = String((settled + latest).suffix(400)) }
                text = result.isFinal ? settled : settled + latest
            }
            outcome = .success(())
        } catch { outcome = .failure(error) }
        sink.setCaptions(nil)
        feed.finish()
        await analyzer.cancelAndFinishNow()
        try outcome.get()
    }
}
