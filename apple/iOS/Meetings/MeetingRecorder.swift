import AVFoundation
import Speech

enum MeetingError: LocalizedError {
    case microphone, conversion, storage

    var errorDescription: String? {
        switch self {
        case .microphone: "The microphone isn’t available. Another app may be using it."
        case .conversion: "The microphone’s sound couldn’t be recorded."
        case .storage: "The recording couldn’t be written. This iPhone may be out of space."
        }
    }
}

/// Only a pause the system caused may end by itself. One the person made, for example because someone no
/// longer agrees to be recorded, lasts until they resume it.
struct MeetingPause: Equatable {
    private(set) var isOn = false
    private(set) var endsItself = false

    mutating func byPerson() { (isOn, endsItself) = (true, false) }
    mutating func bySystem() { if !isOn { (isOn, endsItself) = (true, true) } }
    mutating func end() { (isOn, endsItself) = (false, false) }
}

/// Records the built-in microphone to a file. Uncompressed, so a file cut off by the app closing still opens.
@MainActor
final class MeetingRecorder {
    let sink: MeetingAudioSink
    var paused: Bool { pause.isOn }
    /// Called with true when the system paused the recording, and with false when it continues.
    var interruptionChanged: ((Bool) -> Void)?
    private var pause = MeetingPause()
    private let engine = AVAudioEngine()
    private var observers: [NSObjectProtocol] = []

    init(writingTo url: URL) throws {
        sink = try MeetingAudioSink(url: url)
    }

    func start() throws {
        // No Bluetooth option: a headset would record its wearer instead of the room.
        try AVAudioSession.sharedInstance().setCategory(.record, mode: .default)
        observe()
        try run()
    }

    func pauseByPerson() {
        engine.pause()
        pause.byPerson()
    }

    func resume() throws {
        try run()
        pause.end()
    }

    /// After an interruption, never after the person paused. Stays paused if the microphone is still taken.
    func resumeAfterInterruption() {
        guard pause.endsItself, AVAudioApplication.shared.recordPermission == .granted else { return }
        do { try resume() } catch { return }
        interruptionChanged?(false)
    }

    func stop() {
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        engine.inputNode.removeTap(onBus: 0)
        engine.stop()
        sink.close()
        // Other audio resumes when it can; a refusal here does not affect the closed file.
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    /// The tap is set again each time because the input's format may have changed while stopped.
    private func run() throws {
        try AVAudioSession.sharedInstance().setActive(true)
        let input = engine.inputNode
        input.removeTap(onBus: 0)
        let format = input.outputFormat(forBus: 0)
        guard format.sampleRate > 0, format.channelCount > 0 else { throw MeetingError.microphone }
        input.installTap(onBus: 0, bufferSize: 4096, format: format, block: sink.tap)
        engine.prepare()
        try engine.start()
    }

    private func observe() {
        let center = NotificationCenter.default
        let session = AVAudioSession.sharedInstance()
        observers = [
            center.addObserver(forName: AVAudioSession.interruptionNotification, object: session, queue: .main) {
                [weak self] note in
                let type = (note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt)
                    .flatMap(AVAudioSession.InterruptionType.init)
                let options = AVAudioSession.InterruptionOptions(
                    rawValue: note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt ?? 0)
                MainActor.assumeIsolated { self?.interrupted(type, resume: options.contains(.shouldResume)) }
            },
            center.addObserver(forName: .AVAudioEngineConfigurationChange, object: engine, queue: .main) {
                [weak self] _ in
                MainActor.assumeIsolated { self?.restart() }
            },
            center.addObserver(forName: AVAudioSession.mediaServicesWereResetNotification, object: nil, queue: .main) {
                [weak self] _ in
                MainActor.assumeIsolated { self?.sink.fail(MeetingError.microphone) }
            },
        ]
    }

    private func interrupted(_ type: AVAudioSession.InterruptionType?, resume: Bool) {
        switch type {
        case .began: pauseBySystem()
        case .ended where resume: resumeAfterInterruption()
        default: break
        }
    }

    private func restart() {
        guard !paused else { return }
        do { try run() } catch { pauseBySystem() }
    }

    private func pauseBySystem() {
        guard !paused else { return }
        engine.pause()
        pause.bySystem()
        interruptionChanged?(true)
    }
}

/// Receives sound on the audio thread. The lock covers everything the main actor also reads.
final class MeetingAudioSink: @unchecked Sendable {
    struct Reading { let seconds: Double, level: Double, failure: Error? }

    private let lock = NSLock()
    private var file: AVAudioFile?
    private var toFile: PCMConverter?
    private var toCaptions: PCMConverter?
    private var captions: (feed: AsyncStream<AnalyzerInput>.Continuation, format: AVAudioFormat)?
    private var frames: AVAudioFramePosition = 0
    private var level = 0.0
    private var failure: Error?

    init(url: URL) throws {
        guard let format = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1,
                                         interleaved: true) else { throw MeetingError.conversion }
        file = try AVAudioFile(forWriting: url, settings: format.settings,
                               commonFormat: .pcmFormatInt16, interleaved: true)
        try FileManager.default.setAttributes(
            [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication], ofItemAtPath: url.path)
    }

    // Formed here, not in the main-actor recorder: the audio thread calls it.
    var tap: AVAudioNodeTapBlock { { [weak self] buffer, _ in self?.receive(buffer) } }

    var reading: Reading {
        lock.withLock { Reading(seconds: Double(frames) / 16_000, level: level, failure: failure) }
    }

    func setCaptions(_ feed: AsyncStream<AnalyzerInput>.Continuation?, format: AVAudioFormat? = nil) {
        lock.withLock {
            toCaptions = nil
            captions = feed.flatMap { feed in format.map { (feed, $0) } }
        }
    }

    func fail(_ error: Error) { lock.withLock { failure = failure ?? error } }

    func close() {
        lock.withLock {
            file?.close()
            file = nil
            captions?.feed.finish()
            captions = nil
        }
    }

    private func receive(_ buffer: AVAudioPCMBuffer) {
        lock.withLock {
            guard let file, failure == nil else { return }
            let sound: AVAudioPCMBuffer
            do {
                sound = try PCMConverter.convert(buffer, to: file.processingFormat, using: &toFile)
            } catch {
                failure = error
                return
            }
            guard sound.frameLength > 0 else { return }
            do { try file.write(from: sound) } catch {
                failure = MeetingError.storage
                return
            }
            frames += AVAudioFramePosition(sound.frameLength)
            level = Self.level(sound)
            // Captions are a convenience: a sound they cannot take never stops the recording.
            if let captions, let input = try? PCMConverter.convert(sound, to: captions.format, using: &toCaptions) {
                captions.feed.yield(AnalyzerInput(buffer: input))
            }
        }
    }

    /// Loudest sample, from 0 at −50 dB to 1 at full scale.
    private static func level(_ buffer: AVAudioPCMBuffer) -> Double {
        guard let samples = buffer.int16ChannelData?[0] else { return 0 }
        let peak = UnsafeBufferPointer(start: samples, count: Int(buffer.frameLength))
            .reduce(0) { max($0, abs(Int32($1))) }
        return peak == 0 ? 0 : max(0, 1 + 20 * log10(Double(peak) / 32_768) / 50)
    }
}

/// Keeps one converter while the source format lasts, so no samples are lost between buffers.
private struct PCMConverter {
    private let converter: AVAudioConverter

    static func convert(_ buffer: AVAudioPCMBuffer, to format: AVAudioFormat,
                        using cached: inout PCMConverter?) throws -> AVAudioPCMBuffer {
        if buffer.format == format { return buffer }
        if cached?.converter.inputFormat != buffer.format {
            guard let converter = AVAudioConverter(from: buffer.format, to: format) else { throw MeetingError.conversion }
            converter.downmix = true
            cached = PCMConverter(converter: converter)
        }
        guard let converter = cached?.converter else { throw MeetingError.conversion }
        let ratio = format.sampleRate / buffer.format.sampleRate
        let capacity = AVAudioFrameCount((Double(buffer.frameLength) * ratio).rounded(.up)) + 64
        guard let output = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: capacity) else {
            throw MeetingError.conversion
        }
        var given = false
        var problem: NSError?
        let status = converter.convert(to: output, error: &problem) { _, state in
            state.pointee = given ? .noDataNow : .haveData
            defer { given = true }
            return given ? nil : buffer
        }
        if status == .error { throw problem ?? MeetingError.conversion }
        return output
    }
}
