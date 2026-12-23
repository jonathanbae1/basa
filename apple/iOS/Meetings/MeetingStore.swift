import AVFoundation
import Foundation

struct TranscriptLine: Codable, Equatable, Sendable {
    let start: Double
    var text: String
}

/// What the model proposes and the person edits. The lists hold one item per line.
struct MeetingDigest: Codable, Equatable, Sendable {
    var summary = ""
    var decisions = ""
    var actions = ""
    var questions = ""
    var provenance: [String: [String: [MeetingSources.Source]]]?
}

/// A meeting whose note is not saved yet. `id` becomes the page's ID, so saving twice makes one page.
struct MeetingRecording: Codable, Identifiable, Equatable, Sendable {
    let id: String
    let started: Date
    var locale: String
    var title: String
    var seconds = 0.0
    var transcript: [TranscriptLine]?
    var digest: MeetingDigest?
    /// The digest was made from an earlier transcript, because summarizing the new one failed.
    var digestIsOlder: Bool?

    init(locale: Locale) {
        id = newPageID()
        started = .now
        self.locale = locale.identifier
        let stamp = Date.VerbatimFormatStyle(
            format: """
            \(year: .defaultDigits)-\(month: .twoDigits)-\(day: .twoDigits) \
            \(hour: .twoDigits(clock: .twentyFourHour, hourCycle: .zeroBased)):\(minute: .twoDigits)
            """,
            timeZone: .current, calendar: Calendar(identifier: .gregorian)
        )
        title = "Meeting \(started.formatted(stamp))"
    }
}

/// Audio of other people stays on this iPhone: outside the vault, so it never syncs, and out of backups.
struct MeetingStore: Sendable {
    let directory: URL

    static let standard = MeetingStore(
        directory: .applicationSupportDirectory.appending(path: "Meetings", directoryHint: .isDirectory)
    )

    func audio(_ id: String) -> URL { directory.appending(path: id + ".caf") }
    private func record(_ id: String) -> URL { directory.appending(path: id + ".json") }

    func save(_ recording: MeetingRecording) throws {
        try FileManager.default.createDirectory(
            at: directory, withIntermediateDirectories: true,
            attributes: [.protectionKey: FileProtectionType.completeUntilFirstUserAuthentication]
        )
        var folder = directory
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try folder.setResourceValues(values)
        try JSONEncoder().encode(recording).write(
            to: record(recording.id), options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication]
        )
    }

    /// Newest first. A recording cut off by the app closing has no length yet; its audio file does.
    func pending() throws -> [MeetingRecording] {
        let files: [URL]
        do {
            files = try FileManager.default.contentsOfDirectory(at: directory, includingPropertiesForKeys: nil)
        } catch CocoaError.fileReadNoSuchFile {
            return []
        }
        return try files.filter { $0.pathExtension == "json" }.map { url in
            var recording = try JSONDecoder().decode(MeetingRecording.self, from: Data(contentsOf: url))
            if recording.seconds == 0, let file = try? AVAudioFile(forReading: audio(recording.id)) {
                recording.seconds = Double(file.length) / file.processingFormat.sampleRate
            }
            return recording
        }.sorted { $0.started > $1.started }
    }

    /// Audio first: if this stops halfway, the row is still listed and can be deleted again.
    func delete(_ id: String) throws {
        for url in [audio(id), record(id)] {
            do { try FileManager.default.removeItem(at: url) } catch CocoaError.fileNoSuchFile {}
        }
    }
}

extension VaultHandle {
    /// Writes the note under `chosen`, or at the top level when that page is gone or has become a place a note could
    /// not leave, and returns where it is.
    @discardableResult
    func saveMeeting(_ recording: MeetingRecording, under chosen: String? = nil) throws -> String? {
        let pages = pageTree()
        // The page was written, then the app closed before the recording was removed.
        if (try? readPage(pageId: recording.id)) != nil {
            // The tree leaves out what is in the Trash: the recording stays with a note that is there.
            guard let written = pages.first(where: { $0.id == recording.id }) else { throw MeetingError.noteInTrash }
            return written.parentId
        }
        let parent = pages.contains { $0.id == chosen && $0.takesMovedPages } ? chosen : nil
        try apply([[
            "type": "page.createFromFolder", "id": recording.id, "parentId": parent ?? NSNull() as Any,
            "title": recording.title, "literal": true,
            "files": [["path": "Meeting.md", "text": recording.markdown]],
            "now": Int64(Date.now.timeIntervalSince1970 * 1_000),
        ]])
        return parent
    }
}

extension MeetingRecording {
    var markdown: String {
        var transcriptBlocks: [String] = []
        var available = Set<MeetingSources.Source>()
        if let transcript {
            for (index, line) in transcript.enumerated() {
                let source = MeetingSources.Source(index: index, line: line)
                transcriptBlocks.append("**\(source.clock)** \(Self.escape(line.text)) ^\(source.blockID)")
                if digest?.provenance != nil, digestIsOlder != true { available.insert(source) }
            }
        }

        var blocks: [String] = []
        if let digest {
            func append(_ section: MeetingSources.Section, _ text: String, mark: String = "") {
                let lines = text.split(whereSeparator: \.isNewline).map { $0.trimmingCharacters(in: .whitespaces) }
                    .filter { !$0.isEmpty }
                guard !lines.isEmpty else { return }
                blocks.append("## " + section.rawValue)
                // The draft is plain text. Only an unchanged, unambiguous line in its original
                // section can carry its sources through insertion, removal or reordering.
                let points = digest.provenance?[section.rawValue] ?? [:]
                var seen = Set<String>()
                var duplicates = Set<String>()
                for line in lines where !seen.insert(line).inserted { duplicates.insert(line) }
                let items = lines.map { line in
                    var item = mark + Self.escape(line)
                    guard !duplicates.contains(line), let sources = points[line] else { return item }
                    for source in sources where available.contains(source) {
                        item += " [\(source.clock)](basa://page/\(id)#%5E\(source.blockID))"
                    }
                    if !sources.allSatisfy(available.contains) { item += " Source unavailable" }
                    return item
                }
                blocks.append(items.joined(separator: mark.isEmpty ? "\n\n" : "\n"))
            }
            append(.summary, digest.summary)
            append(.decisions, digest.decisions, mark: "- ")
            append(.actions, digest.actions, mark: "- [ ] ")
            append(.questions, digest.questions, mark: "- ")
        }
        if !transcriptBlocks.isEmpty {
            blocks.append("<details>\n<summary>Transcript</summary>")
            blocks += transcriptBlocks
            blocks.append("</details>")
        }
        let time = Int64(started.timeIntervalSince1970 * 1000)
        return "---\nicon: \"📝\"\nmeetingStartedMs: \(time)\n---\n" + blocks.joined(separator: "\n\n") + "\n"
    }

    /// Speech is text, never markup: a spoken or generated character must not become a tag, link or list.
    private static func escape(_ text: String) -> String {
        text.replacingOccurrences(of: "\0", with: "")
            .replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression)
            .replacingOccurrences(
                of: #"[\\*_`<\[\]$]|&(?=#?\w+;)|~(?=~)|(?<=~)~|=(?==)|(?<==)=|#(?=\w)|^[-+>#|:^]"#,
                with: #"\\$0"#, options: .regularExpression)
            .replacingOccurrences(of: #"^(\d+)([.)])"#, with: #"$1\\$2"#, options: .regularExpression)
    }
}

func meetingClock(_ seconds: Double) -> String {
    let total = Int(seconds)
    let (hours, minutes, rest) = (total / 3600, total / 60 % 60, total % 60)
    return hours > 0 ? String(format: "%d:%02d:%02d", hours, minutes, rest) : String(format: "%d:%02d", minutes, rest)
}
