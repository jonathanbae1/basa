import AVFoundation
import XCTest
@testable import Basa

/// Sound here is generated; no test touches the microphone.
final class MeetingTests: XCTestCase {
    private func tone(_ frequency: Double, seconds: Double, amplitude: Float = 0.3) throws -> AVAudioPCMBuffer {
        let format = try XCTUnwrap(AVAudioFormat(standardFormatWithSampleRate: 48_000, channels: 1))
        let count = AVAudioFrameCount(seconds * 48_000)
        let buffer = try XCTUnwrap(AVAudioPCMBuffer(pcmFormat: format, frameCapacity: count))
        buffer.frameLength = count
        let samples = try XCTUnwrap(buffer.floatChannelData?[0])
        for index in 0..<Int(count) {
            samples[index] = amplitude * Float(sin(2 * .pi * frequency * Double(index) / 48_000))
        }
        return buffer
    }

    private func levels(after buffer: AVAudioPCMBuffer) throws -> (last: MeetingMeter.Bands, count: Int, seconds: Double) {
        let url = URL.temporaryDirectory.appending(path: UUID().uuidString + ".caf")
        defer { try? FileManager.default.removeItem(at: url) }
        let sink = try MeetingAudioSink(url: url)
        sink.tap(buffer, AVAudioTime(hostTime: 0))
        sink.close()
        if let failure = sink.reading.failure { throw failure }
        var values = [MeetingMeter.Bands](repeating: .zero, count: MeetingMeter.capacity)
        let count = sink.meter.read(into: &values)
        let file = try AVAudioFile(forReading: url)
        XCTAssertEqual(Double(file.length) / file.processingFormat.sampleRate, sink.reading.seconds, accuracy: 0.001)
        return (try XCTUnwrap(values.last), count, sink.reading.seconds)
    }

    func testTheWaveformFollowsTheSoundThatIsWritten() throws {
        let silence = try levels(after: tone(200, seconds: 1, amplitude: 0))
        XCTAssertEqual(silence.last, .zero)
        XCTAssertEqual(silence.seconds, 1, accuracy: 0.05)
        XCTAssertEqual(Double(silence.count), MeetingMeter.rate, accuracy: 3)

        let voice = try levels(after: tone(150, seconds: 1)).last
        XCTAssertGreaterThan(voice[0], 0.6)
        XCTAssertGreaterThan(voice[0], voice[2])
        let hiss = try levels(after: tone(6_000, seconds: 1)).last
        XCTAssertGreaterThan(hiss[2], 0.6)
        XCTAssertGreaterThan(hiss[2], hiss[0])
    }

    func testSavedMeetingsAreFoundAndReadBack() throws {
        let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
        let root = folder.appending(path: "Vault")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let vault = try VaultHandle.openIn(path: root.path, stateRoot: folder.appending(path: "State").path)

        var recording = MeetingRecording(locale: Locale(identifier: "ko_KR"))
        recording.title = "주간 회의"
        recording.digest = MeetingDigest(summary: "출시 일정을 정했습니다.", decisions: "금요일에 출시",
                                         actions: "문서 정리\n[초대] 보내기", questions: "")
        recording.transcript = [TranscriptLine(start: 0, text: "안녕하세요"), TranscriptLine(start: 3_725, text: "<b> 끝")]
        try vault.saveMeeting(recording)
        // The word alone does not make a page a meeting.
        XCTAssertTrue(try vault.capture(id: newPageID(), title: "Transcript", text: "Transcript", task: false,
                                        now: 1, parentId: nil))

        let scan = MeetingHistory.scan(vault)
        XCTAssertEqual(scan.unreadable, 0)
        XCTAssertEqual(scan.notes.map(\.id), [recording.id])
        let note = try XCTUnwrap(scan.notes.first)
        XCTAssertEqual(note.preview, "출시 일정을 정했습니다.")
        XCTAssertEqual(note.minutes, 63)
        XCTAssertEqual(note.openActions, 2)
        XCTAssertTrue(note.hasTime)
        XCTAssertEqual(note.date.timeIntervalSince1970, recording.started.timeIntervalSince1970, accuracy: 0.001)
        let legacy = try XCTUnwrap(MeetingNote.stamp(in: "주간 회의 2026-03-04 09:30"))
        XCTAssertEqual(Calendar(identifier: .gregorian).dateComponents([.month, .day, .hour, .minute], from: legacy),
                       DateComponents(month: 3, day: 4, hour: 9, minute: 30))

        let content = try XCTUnwrap(MeetingContent(docJSON: vault.readPage(pageId: note.id).docJson))
        XCTAssertEqual(content.sections.map(\.title), ["Summary", "Decisions", "Actions"])
        XCTAssertEqual(content.sections[2].items.map(\.text), ["문서 정리", "[초대] 보내기"])
        XCTAssertEqual(content.transcript, [
            .init(clock: "0:00", speaker: nil, text: "안녕하세요"), .init(clock: "1:02:05", speaker: nil, text: "<b> 끝"),
        ])
        XCTAssertEqual(MeetingHistory.scan(vault, known: scan.known).notes, scan.notes)
    }

    func testANameBesideTheTimeIsTheSpeaker() throws {
        func paragraph(_ bold: String, _ text: String) -> String {
            #"{"type":"paragraph","content":[{"type":"text","text":"\#(bold)","marks":[{"type":"bold"}]},{"type":"text","text":" \#(text)"}]}"#
        }
        let content = try XCTUnwrap(MeetingContent(docJSON: """
            {"type":"doc","content":[{"type":"details","content":[
            {"type":"detailsSummary","content":[{"type":"text","text":"Transcript"}]},
            {"type":"detailsContent","content":[\(paragraph("0:05 · Mina", "Hello")),\(paragraph("1:10", "Bye"))]}]}]}
            """))
        XCTAssertEqual(content.speakers, ["Mina"])
        XCTAssertEqual(content.transcript.map(\.clock), ["0:05", "1:10"])
        XCTAssertEqual(content.preview, "Hello")
    }

    @MainActor func testAnUnfinishedRecordingWaitsUntilItIsDeleted() throws {
        let store = MeetingStore(directory: URL.temporaryDirectory.appending(path: UUID().uuidString))
        defer { try? FileManager.default.removeItem(at: store.directory) }
        let recording = MeetingRecording(locale: Locale(identifier: "en_US"))
        try store.save(recording)
        // The app closed while recording: only the sound knows its length.
        let sink = try MeetingAudioSink(url: store.audio(recording.id))
        sink.tap(try tone(300, seconds: 2), AVAudioTime(hostTime: 0))
        sink.close()

        let session = MeetingSession(store: store)
        XCTAssertFalse(session.isActive)
        session.refreshPending()
        XCTAssertEqual(session.waiting.map(\.id), [recording.id])
        XCTAssertEqual(session.waiting[0].seconds, 2, accuracy: 0.05)
        session.discard(session.waiting[0])
        XCTAssertTrue(session.waiting.isEmpty)
        XCTAssertFalse(FileManager.default.fileExists(atPath: store.audio(recording.id).path))
    }

    @MainActor func testPutAsideKeepsReviewWhenItCannotBePersisted() async throws {
        let base = URL.temporaryDirectory.appending(path: UUID().uuidString)
        try FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: base) }
        let blocked = base.appending(path: "Meetings")
        try Data("blocked".utf8).write(to: blocked)
        let session = MeetingSession(store: MeetingStore(directory: blocked))
        var recording = MeetingRecording(locale: Locale(identifier: "en_US"))
        recording.transcript = [TranscriptLine(start: 0, text: "hello")]
        recording.digest = MeetingDigest(summary: "Summary", decisions: "", actions: "", questions: "")
        session.makeNote(recording)
        let end = ContinuousClock.now + .seconds(3)
        while session.phase != .review && ContinuousClock.now < end {
            try await Task.sleep(for: .milliseconds(10))
        }
        XCTAssertEqual(session.phase, .review)
        XCTAssertFalse(session.putAside())
        XCTAssertEqual(session.phase, .review)
        XCTAssertEqual(session.current?.id, recording.id)
        XCTAssertNotNil(session.notice)
    }
}
