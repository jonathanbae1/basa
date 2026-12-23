import Foundation
import Observation

/// A saved meeting, read back from its page. The phone and the desktop write the same page: headings with the
/// summary and its lists, then a “Transcript” toggle whose paragraphs begin with a bold time.
struct MeetingContent: Equatable, Sendable {
    struct Item: Equatable, Sendable {
        let text: String
        /// Set for a checkbox.
        let done: Bool?
        let sources: [Source]
    }
    struct Source: Equatable, Sendable {
        let clock: String
        let href: String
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
    struct Turn: Equatable, Sendable {
        let block: Int
        let body: Int
        let paragraph: Int
        let id: String?
    }
    private(set) var turns: [Turn] = []
    private var uniqueTurns = [String: Int]()

    func target(for source: Source, pageID: String) -> Int? {
        let prefix = "basa://page/\(pageID)#"
        guard source.href.hasPrefix(prefix) else { return nil }
        let fragment = source.href.dropFirst(prefix.count)
        guard let match = fragment.wholeMatch(of: #/(?:%5[Ee]|\^)(mt([1-9][0-9]*)-[a-f0-9]{16})/#),
              let original = Int(match.2) else { return nil }
        let id = String(match.1)
        guard let index = uniqueTurns[id],
              transcript[index].clock == source.clock,
              MeetingSources.blockID(index: original - 1, text: transcript[index].text) == id else { return nil }
        return index
    }

    func canMerge(_ index: Int) -> Bool {
        guard turns.indices.contains(index), turns.indices.contains(index + 1) else { return false }
        let first = turns[index], next = turns[index + 1]
        return first.block == next.block && first.body == next.body && next.paragraph == first.paragraph + 1
    }

    /// Nil when the page is not a meeting.
    init?(docJSON: String) throws {
        let blocks = try JSONDecoder().decode(Node.self, from: Data(docJSON.utf8)).content ?? []
        var seen = Set<String>()
        var duplicates = Set<String>()
        func collectIDs(_ node: Node) {
            if let id = node.attrs?.blockId, !seen.insert(id).inserted { duplicates.insert(id) }
            for child in node.content ?? [] { collectIDs(child) }
        }
        for block in blocks { collectIDs(block) }
        for (blockIndex, block) in blocks.enumerated() {
            switch block.type {
            case "details" where block.content?.first?.plain == "Transcript":
                guard let children = block.content else { continue }
                for (body, child) in children.enumerated() where child.type == "detailsContent" {
                    for (offset, paragraph) in (child.content ?? []).enumerated() {
                        let id = paragraph.attrs?.blockId
                        guard paragraph.type == "paragraph", let line = Self.line(paragraph) else { continue }
                        if let id, !duplicates.contains(id) { uniqueTurns[id] = transcript.count }
                        turns.append(Turn(block: blockIndex, body: body, paragraph: offset, id: id))
                        transcript.append(line)
                    }
                }
            case "heading":
                sections.append(Section(title: block.plain, items: []))
            default:
                let items = block.items
                guard !items.isEmpty else { continue }
                if sections.isEmpty { sections.append(Section(title: "Notes", items: [])) }
                sections[sections.count - 1].items += items
            }
        }
        sections.removeAll { $0.items.isEmpty }
        guard !transcript.isEmpty || sections.contains(where: { $0.items.contains { !$0.sources.isEmpty } })
                && blocks.contains(where: { $0.type == "details" && $0.content?.first?.plain == "Transcript" })
        else { return nil }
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
              let bold = first.text, let match = bold.prefixMatch(of: #/([0-9]{1,12}(?::[0-5][0-9]){1,2})(?=\D|$)/#) else { return nil }
        var speaker = bold[match.range.upperBound...].trimmingCharacters(in: .whitespaces)
        if let first = speaker.first, "·-–—:".contains(first), speaker.dropFirst().first?.isWhitespace == true {
            speaker = speaker.dropFirst().trimmingCharacters(in: .whitespaces)
        }
        let text = (paragraph.content ?? []).dropFirst().map(\.plain).joined()
        return Line(clock: String(match.1), speaker: speaker.isEmpty ? nil : speaker,
                    text: text.trimmingCharacters(in: .whitespaces))
    }

    private struct Node: Decodable {
        struct Mark: Decodable {
            let type: String
            let attrs: Attributes?
        }
        struct Attributes: Decodable {
            let checked: Bool?
            let href: String?
            let blockId: String?
            private enum CodingKeys: CodingKey { case checked, href, blockId }
            init(from decoder: Decoder) throws {
                // Other blocks use other types for their attributes.
                let values = try? decoder.container(keyedBy: CodingKeys.self)
                checked = try? values?.decode(Bool.self, forKey: .checked)
                href = try? values?.decode(String.self, forKey: .href)
                blockId = try? values?.decode(String.self, forKey: .blockId)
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

        private func append(to text: inout String, sources: inout [Source]) {
            if let label = self.text, let link = marks?.first(where: { $0.type == "link" }) {
                let href = link.attrs?.href ?? ""
                if href.hasPrefix("basa://page/"),
                   label.wholeMatch(of: #/[0-9]+(?::[0-9]{2}){1,2}/#) != nil
                    || href.contains("#%5Emt") || href.contains("#%5emt") || href.contains("#^mt") {
                    sources.append(Source(clock: label, href: href))
                    return
                }
            }
            if let value = self.text { text += value }
            else if type == "hardBreak" { text += " " }
            else { for child in content ?? [] { child.append(to: &text, sources: &sources) } }
        }

        private func note(_ nodes: [Node]) -> [Item] {
            var text = ""
            var sources = [Source]()
            for node in nodes {
                if !text.isEmpty { text += " " }
                node.append(to: &text, sources: &sources)
            }
            text = text.trimmingCharacters(in: .whitespaces)
            guard !text.isEmpty || !sources.isEmpty else { return [] }
            return [Item(text: text, done: type == "taskItem" ? attrs?.checked ?? false : nil, sources: sources)]
        }

        var items: [Item] {
            switch type {
            case "bulletList", "orderedList", "taskList": return (content ?? []).flatMap(\.items)
            case "listItem", "taskItem":
                let own = (content ?? []).filter { !$0.type.hasSuffix("List") }
                let nested = (content ?? []).filter { $0.type.hasSuffix("List") }.flatMap(\.items)
                return note(own) + nested
            default: return note([self])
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
