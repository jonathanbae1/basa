import AVFoundation

enum MeetingError: LocalizedError {
    case microphone, conversion, storage, noteInTrash

    var errorDescription: String? {
        switch self {
        case .microphone: String(localized: "The microphone isn’t available. Another app may be using it.")
        case .conversion: String(localized: "The microphone’s sound couldn’t be recorded.")
        case .storage: String(localized: "The recording couldn’t be written. This iPhone may be out of space.")
        case .noteInTrash: String(localized: "Its note is in the Trash. The recording is still on this iPhone.")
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
    /// The system paused it, and it may continue by itself.
    var interrupted: Bool { pause.isOn && pause.endsItself }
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
