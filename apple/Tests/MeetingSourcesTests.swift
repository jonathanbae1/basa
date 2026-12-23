import XCTest
@testable import Basa

final class MeetingSourcesTests: XCTestCase {
    private let lines = [TranscriptLine(start: 0, text: "첫 주제"),
                         TranscriptLine(start: 65, text: "hello  world"),
                         TranscriptLine(start: 65, text: "다른 주제")]

    private var inputs: [MeetingSummary.Point] {
        lines.enumerated().map { index, line in
            .init(text: line.text, sources: [.init(index: index, line: line)])
        }
    }

    func testAnchorsMatchDesktopAcrossLanguagesAndWhitespace() {
        XCTAssertEqual(MeetingSources.blockID(index: 1, text: "원문"), "mt2-0201f36241b8014e")
        XCTAssertEqual(MeetingSources.blockID(index: 0, text: " Same\t\nwords "), "mt1-36eeda0da7b3fb51")
    }

    func testOnlyCitedEvidenceSurvivesSuccessiveMerges() throws {
        let rows = MeetingSummary.parts(inputs, budget: 1024)[0]
        var notes = MeetingSummary.Notes()
        notes.append(MeetingPoints(summary: [MeetingPoint(text: "One", sources: ["SRC1"]),
                                              MeetingPoint(text: "Two", sources: ["SRC2"]),
                                              MeetingPoint(text: "Three", sources: ["SRC3"])],
                                   decisions: [MeetingPoint(text: "결정", sources: ["SRC1"])],
                                   actions: [MeetingPoint(text: "Send", sources: ["SRC2"])],
                                   questions: [MeetingPoint(text: "When?", sources: ["SRC3"])]), from: rows)
        let first = MeetingSummary.parts(notes.summary, budget: 1024, firstID: 4)[0]
        notes.summary = MeetingSummary.Input.validated([
            MeetingPoint(text: "Merged", sources: ["SRC5", "SRC6", "SRC5"]),
            MeetingPoint(text: "Other", sources: ["SRC4"]),
        ], in: first)
        let second = MeetingSummary.parts(notes.summary, budget: 1024, firstID: 7)[0]
        notes.summary = MeetingSummary.Input.validated([MeetingPoint(text: "Final", sources: ["SRC7"])], in: second)
        var recording = MeetingRecording(locale: Locale(identifier: "ko-KR"))
        recording.transcript = lines
        let digest = try notes.digest()
        XCTAssertEqual(digest.summary, "Final")
        XCTAssertEqual(digest.actions, "Send")
        recording.digest = digest
        let saved = try JSONDecoder().decode(MeetingRecording.self, from: JSONEncoder().encode(recording))
        func link(_ index: Int) -> String {
            let source = rows[index].point.sources[0]
            return "[\(source.clock)](basa://page/\(saved.id)#%5E\(source.blockID))"
        }
        let markdown = saved.markdown
        XCTAssertTrue(markdown.contains("## Summary\n\nFinal \(link(1)) \(link(2))\n\n## Decisions\n\n- 결정 \(link(0))"))
        XCTAssertTrue(markdown.contains("- [ ] Send \(link(1))\n\n## Open questions\n\n- When? \(link(2))"))
        XCTAssertTrue(markdown.contains("**1:05** hello world ^mt2-b94d27b9934d3e08"))
        XCTAssertFalse(markdown.contains("SRC"))
    }

    func testInputBoundariesRejectGuessesAndLeakedIdentifiers() throws {
        let groups = MeetingSummary.parts(inputs, budget: 20)
        let generated = [MeetingPoint(text: "Other group", sources: ["SRC1"]),
                         MeetingPoint(text: "Partially valid", sources: ["SRC2", "SRC3"]),
                         MeetingPoint(text: "No evidence", sources: []),
                         MeetingPoint(text: "Evidence [SRC2]", sources: ["SRC2"]),
                         MeetingPoint(text: "Malformed", sources: ["SRC02"])]
        var notes = MeetingSummary.Notes()
        notes.append(MeetingPoints(summary: generated, decisions: generated, actions: generated, questions: generated),
                     from: groups[1])
        XCTAssertThrowsError(try notes.digest())
        let merge = MeetingSummary.parts(inputs, budget: 20, firstID: 4)
        let invalid = MeetingSummary.Input.validated([MeetingPoint(text: "Wrong round", sources: ["SRC2"]),
                                                     MeetingPoint(text: "Other group", sources: ["SRC6"])], in: merge[1])
        XCTAssertTrue(invalid.isEmpty)
    }

    func testManualEditsAndRetranscriptionNeverBorrowCitations() throws {
        var recording = MeetingRecording(locale: Locale(identifier: "en"))
        recording.transcript = lines
        var notes = MeetingSummary.Notes()
        notes.actions = inputs
        recording.digest = try notes.digest()
        recording.digest?.actions = "My edit\n다른 주제\n첫 주제\n첫 주제"
        let edited = recording.markdown
        XCTAssertTrue(edited.contains("- [ ] My edit\n- [ ] 다른 주제 [1:05](basa://page/\(recording.id)#%5Emt3-"))
        XCTAssertTrue(edited.contains("- [ ] 첫 주제\n- [ ] 첫 주제\n"))
        recording.transcript?[2].text = "Replaced"
        XCTAssertFalse(recording.markdown.contains("basa://"))
        XCTAssertTrue(recording.markdown.contains("다른 주제 Source unavailable"))
        recording.transcript = lines
        recording.digestIsOlder = true
        XCTAssertFalse(recording.markdown.contains("basa://"))
    }

    func testLegacyAndTranscriptOnlyNotes() throws {
        let json = #"{"summary":"Handwritten","decisions":"","actions":"","questions":""}"#
        var recording = MeetingRecording(locale: Locale(identifier: "en"))
        recording.transcript = lines
        recording.digest = try JSONDecoder().decode(MeetingDigest.self, from: Data(json.utf8))
        XCTAssertTrue(recording.markdown.contains("## Summary\n\nHandwritten\n\n<details>"))
        recording.digest = nil
        XCTAssertFalse(recording.markdown.contains("## Summary"))
        XCTAssertTrue(recording.markdown.contains("**1:05** hello world ^mt2-b94d27b9934d3e08"))
    }
}
