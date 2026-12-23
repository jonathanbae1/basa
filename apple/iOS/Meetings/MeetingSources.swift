import CryptoKit
import Foundation

enum MeetingSources {
    static func blockID(index: Int, text: String) -> String {
        let spoken = text.split(whereSeparator: \.isWhitespace).joined(separator: " ")
        let hash = SHA256.hash(data: Data(spoken.utf8))
        return "mt\(index + 1)-" + hash.prefix(8).map { String(format: "%02x", $0) }.joined()
    }

    struct Source: Codable, Hashable, Sendable {
        let blockID: String
        let clock: String

        init(index: Int, line: TranscriptLine) {
            blockID = MeetingSources.blockID(index: index, text: line.text)
            clock = meetingClock(line.start)
        }
    }

    struct Point: Sendable {
        let text: String
        var sources: [Source]
    }

    enum Section: String {
        case summary = "Summary"
        case decisions = "Decisions"
        case actions = "Actions"
        case questions = "Open questions"
    }
}
