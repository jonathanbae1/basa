import AVFoundation
import Speech
import os

/// How loud the microphone's low, middle and high sounds were during the last five seconds, 50 times a second.
/// It has its own lock, held only to copy: drawing never waits for the recording to reach the disk.
final class MeetingMeter: @unchecked Sendable {
    typealias Bands = SIMD3<Float>
    static let rate = 50.0
    static let capacity = 256
    private static let window = 320

    private struct Ring {
        var values = [Bands](repeating: .zero, count: MeetingMeter.capacity)
        var count = 0
    }

    private let ring = OSAllocatedUnfairLock(uncheckedState: Ring())
    // Only the thread that brings the sound touches these.
    private var slow: Float = 0
    private var fast: Float = 0
    private var energy = Bands.zero
    private var filled = 0
    private var shown = Bands.zero

    /// Copies the values, oldest first, and returns how many there have been. The last one has number `count - 1`.
    func read(into values: inout [Bands]) -> Int {
        ring.withLockUnchecked { ring in
            for index in values.indices { values[index] = ring.values[(ring.count + index) % Self.capacity] }
            return ring.count
        }
    }

    /// 16 kHz samples.
    func add(_ samples: UnsafeBufferPointer<Int16>) {
        for sample in samples {
            let value = Float(sample) / 32_768
            slow += 0.111 * (value - slow) // below about 300 Hz: the voice's pitch
            fast += 0.544 * (value - fast) // below about 2 kHz: vowels
            let bands = Bands(slow, fast - slow, value - fast)
            energy += bands * bands
            filled += 1
            if filled == Self.window { finishWindow() }
        }
    }

    private func finishWindow() {
        let mean = energy / Float(filled)
        for band in 0..<3 {
            // Consonants carry far less energy than vowels, so the high band starts lower.
            let quietest: Float = band == 2 ? -62 : -52
            let level = min(1, max(0, (10 * log10(max(mean[band], 1e-9)) - quietest) / 40))
            // Rises at once and falls gently, like a needle.
            shown[band] += (level > shown[band] ? 0.65 : 0.16) * (level - shown[band])
        }
        energy = .zero
        filled = 0
        ring.withLockUnchecked { [shown] ring in
            ring.values[ring.count % Self.capacity] = shown
            ring.count += 1
        }
    }
}

/// Receives sound on the audio thread. The lock covers everything the main actor also reads.
final class MeetingAudioSink: @unchecked Sendable {
    struct Reading { let seconds: Double, failure: Error? }

    let meter = MeetingMeter()
    private let lock = NSLock()
    private var file: AVAudioFile?
    private var toFile: PCMConverter?
    private var toCaptions: PCMConverter?
    private var captions: (feed: AsyncStream<AnalyzerInput>.Continuation, format: AVAudioFormat)?
    private var frames: AVAudioFramePosition = 0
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
        lock.withLock { Reading(seconds: Double(frames) / 16_000, failure: failure) }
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
            if let samples = sound.int16ChannelData?[0] {
                meter.add(UnsafeBufferPointer(start: samples, count: Int(sound.frameLength)))
            }
            // Captions are a convenience: a sound they cannot take never stops the recording.
            if let captions, let input = try? PCMConverter.convert(sound, to: captions.format, using: &toCaptions) {
                captions.feed.yield(AnalyzerInput(buffer: input))
            }
        }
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
