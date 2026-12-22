import Foundation
import Observation

/// A saved meeting, read back from its page. The phone and the desktop write the same page: headings with the
/// summary and its lists, then a “Transcript” toggle whose paragraphs begin with a bold time.
struct MeetingContent: Equatable, Sendable {
    struct Item: Equatable, Sendable {
        let text: String
        /// Set for a checkbox.
        let done: Bool?
    }
    struct Section: Equatable, Sendable {
        let title: String
        var items: [Item]
    }
    struct Line: Equatable, Sendable {
        let clock: String
        /// Whoever is named beside the time. Transcripts made on this iPhone don't tell voices apart.
        let speaker: String?
        let text: String
    }

    var sections: [Section] = []
    var transcript: [Line] = []

    /// Nil when the page is not a meeting.
    init?(docJSON: String) throws {
        let blocks = try JSONDecoder().decode(Node.self, from: Data(docJSON.utf8)).content ?? []
        for block in blocks {
            switch block.type {
            case "details" where transcript.isEmpty && block.content?.first?.plain == "Transcript":
                transcript = (block.content?.dropFirst().flatMap { $0.content ?? [] } ?? []).compactMap(Self.line)
            case "heading":
                sections.append(Section(title: block.plain, items: []))
            default:
                let items = block.items
                guard !items.isEmpty else { continue }
                if sections.isEmpty { sections.append(Section(title: "Notes", items: [])) }
                sections[sections.count - 1].items += items
            }
        }
        guard !transcript.isEmpty else { return nil }
        sections.removeAll { $0.items.isEmpty }
    }

    var preview: String {
        (sections.first { $0.title == "Summary" } ?? sections.first)?.items.first?.text ?? transcript[0].text
    }

    var openActions: Int { sections.reduce(0) { $0 + $1.items.count { $0.done == false } } }

    var speakers: [String] {
        var seen = Set<String>()
        return transcript.compactMap(\.speaker).filter { seen.insert($0).inserted }
    }

    /// To where the transcript reaches. The page does not keep the length of the sound.
    var minutes: Int {
        let seconds = (transcript.last?.clock ?? "").split(separator: ":").reduce(0) { $0 * 60 + (Int($1) ?? 0) }
        return seconds / 60 + 1
    }

    private static func line(_ paragraph: Node) -> Line? {
        guard let first = paragraph.content?.first, first.marks?.contains(where: { $0.type == "bold" }) == true,
              let bold = first.text, let match = bold.prefixMatch(of: #/(\d+(?::\d{2}){1,2})(?=\D|$)/#) else { return nil }
        let edge = CharacterSet.whitespaces.union(CharacterSet(charactersIn: "·-–—:"))
        let speaker = bold[match.range.upperBound...].trimmingCharacters(in: edge)
        let text = (paragraph.content ?? []).dropFirst().map(\.plain).joined()
        return Line(clock: String(match.1), speaker: speaker.isEmpty ? nil : speaker,
                    text: text.trimmingCharacters(in: .whitespaces))
    }

    private struct Node: Decodable {
        struct Mark: Decodable { let type: String }
        struct Attributes: Decodable {
            let checked: Bool?
            private enum CodingKeys: CodingKey { case checked }
            init(from decoder: Decoder) throws {
                // Other blocks use other types for their attributes.
                checked = try? decoder.container(keyedBy: CodingKeys.self).decode(Bool.self, forKey: .checked)
            }
        }
        let type: String
        let text: String?
        let marks: [Mark]?
        let attrs: Attributes?
        let content: [Node]?

        var plain: String {
            if type == "hardBreak" { return " " }
            return text ?? (content ?? []).map(\.plain).joined()
        }

        var items: [Item] {
            switch type {
            case "bulletList", "orderedList", "taskList": return (content ?? []).flatMap(\.items)
            case "listItem", "taskItem":
                let own = (content ?? []).filter { !$0.type.hasSuffix("List") }.map(\.plain).joined(separator: " ")
                let nested = (content ?? []).filter { $0.type.hasSuffix("List") }.flatMap(\.items)
                return (own.isEmpty ? [] : [Item(text: own, done: type == "taskItem" ? attrs?.checked ?? false : nil)])
                    + nested
            default: return plain.isEmpty ? [] : [Item(text: plain, done: nil)]
            }
        }
    }
}

struct MeetingNote: Identifiable, Equatable, Sendable {
    let id: String
    let title: String
    let date: Date
    /// The title says when it was. Without it, only the day the page was made is known.
    let hasTime: Bool
    let minutes: Int
    let preview: String
    let openActions: Int

    init(page: FfiMeetingPage, content: MeetingContent) {
        id = page.id
        title = page.title
        let stamp = page.startedMs.map { Date(timeIntervalSince1970: Double($0) / 1000) } ?? Self.stamp(in: page.title)
        date = stamp ?? Date(timeIntervalSince1970: Double(page.createdMs) / 1000)
        hasTime = stamp != nil
        minutes = content.minutes
        preview = content.preview
        openActions = content.openActions
    }

    /// The time that a new meeting's title carries, on the phone and on the desktop.
    static func stamp(in title: String) -> Date? {
        guard let match = title.firstMatch(of: #/(\d{4})-(\d{2})-(\d{2}) (\d{2}):(\d{2})/#) else { return nil }
        let parts = [match.1, match.2, match.3, match.4, match.5].compactMap { Int($0) }
        guard parts.count == 5 else { return nil }
        let when = DateComponents(calendar: Calendar(identifier: .gregorian), timeZone: .current, year: parts[0],
                                  month: parts[1], day: parts[2], hour: parts[3], minute: parts[4])
        return when.isValidDate ? when.date : nil
    }
}

/// The meetings among the vault's pages, wherever they were recorded.
@MainActor @Observable
final class MeetingHistory {
    struct Known: Sendable { let revision: String?, note: MeetingNote? }
    struct Scan: Sendable {
        var notes: [MeetingNote] = []
        var known: [String: Known] = [:]
        var unreadable = 0
    }

    private(set) var notes: [MeetingNote] = []
    private(set) var loaded = false
    /// Pages that may be meetings but could not be read.
    private(set) var unreadable = 0
    @ObservationIgnored private var known: [String: Known] = [:]

    func refresh(in workspace: Workspace) async {
        let known = known
        guard let scan = try? await workspace.perform({ Self.scan($0, known: known) }),
              !Task.isCancelled else { return }
        self.known = scan.known
        if notes != scan.notes { notes = scan.notes }
        unreadable = scan.unreadable
        loaded = true
    }

    /// Only read changed pages whose indexed content includes a transcript.
    nonisolated static func scan(_ vault: VaultHandle, known: [String: Known] = [:]) -> Scan {
        var scan = Scan()
        for page in vault.meetingPages() {
            if let old = known[page.id], let revision = page.revision, old.revision == revision, old.note?.title ?? page.title == page.title {
                scan.known[page.id] = old
                if let note = old.note { scan.notes.append(note) }
                continue
            }
            do {
                let content = try MeetingContent(docJSON: vault.readPage(pageId: page.id).docJson)
                let note = content.map { MeetingNote(page: page, content: $0) }
                scan.known[page.id] = Known(revision: page.revision, note: note)
                if let note { scan.notes.append(note) }
            } catch { scan.unreadable += 1 }
        }
        scan.notes.sort { $0.date > $1.date }
        return scan
    }
}
