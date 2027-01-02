import Foundation

nonisolated func newPageID() -> String {
    var random = SystemRandomNumberGenerator()
    var bytes = Data(count: 12)
    for i in bytes.indices { bytes[i] = random.next() }
    return bytes.base64EncodedString()
        .replacingOccurrences(of: "+", with: "-")
        .replacingOccurrences(of: "/", with: "_")
}

struct CaptureReceipt: Codable, Sendable {
    let id: String
    let text: String
    let task: Bool
    let created: Date
    /// The page the capture becomes a child of. Absent, as in every receipt written before
    /// destinations existed and in every queued one, means the top level.
    let parent: String?

    init(text: String, task: Bool, parent: String? = nil) throws {
        guard !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !text.contains("\0") else { throw CaptureError.invalidText }
        self.id = newPageID()
        self.text = text
        self.task = task
        self.created = Date()
        self.parent = parent
    }

    // The full first line remains in the body, even when the filename needs shortening.
    var title: String {
        let first = text.split(whereSeparator: \.isNewline).lazy
            .map { $0.trimmingCharacters(in: .whitespaces) }.first { !$0.isEmpty } ?? ""
        var result = ""
        for character in first.prefix(64) {
            guard result.utf8.count + character.utf8.count <= 160 else { break }
            result.append(character)
        }
        return result.isEmpty ? (task ? "Task" : "Note") : result
    }
}

enum CaptureError: LocalizedError {
    case unavailable, invalidText, unreadable, unsupported, missingParent

    var errorDescription: String? {
        switch self {
        case .unavailable: String(localized: "Basa can’t access shared captures. Check the app group configuration.")
        case .invalidText: String(localized: "Enter some text without null characters.")
        case .unreadable: String(localized: "A saved capture couldn’t be read. It remains in the queue.")
        case .unsupported: String(localized: "Share a web link or plain text with Basa.")
        case .missingParent: String(localized: "The page you chose no longer exists. Choose another place to save.")
        }
    }
}

struct CaptureQueue: Sendable {
    let directory: URL

    static func shared() throws -> Self {
        guard let container = FileManager.default.containerURL(
            forSecurityApplicationGroupIdentifier: "group.dev.basa.ios"
        ) else { throw CaptureError.unavailable }
        return Self(directory: container.appendingPathComponent("Captures", isDirectory: true))
    }

    // One immutable file per producer operation. Only the app acknowledges deliveries.
    func enqueue(_ receipt: CaptureReceipt) throws {
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        let data = try JSONEncoder().encode(receipt)
        try data.write(to: directory.appendingPathComponent(receipt.id + ".json"),
                       options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
    }

    func drain(_ save: (CaptureReceipt) throws -> Void) throws -> Bool {
        let files: [URL]
        do {
            files = try FileManager.default.contentsOfDirectory(
                at: directory, includingPropertiesForKeys: nil, options: .skipsHiddenFiles
            )
        } catch CocoaError.fileReadNoSuchFile {
            return false
        }
        var firstError: Error?
        var imported = false
        for url in files where url.pathExtension == "json" {
            try Task.checkCancellation()
            do {
                let receipt = try JSONDecoder().decode(CaptureReceipt.self, from: Data(contentsOf: url))
                guard receipt.id + ".json" == url.lastPathComponent, receipt.id.utf8.count == 16 else {
                    throw CaptureError.unreadable
                }
                try save(receipt)
                try FileManager.default.removeItem(at: url)
                imported = true
            } catch is DecodingError {
                firstError = firstError ?? CaptureError.unreadable
            } catch {
                firstError = firstError ?? error
            }
        }
        if let firstError { throw firstError }
        return imported
    }
}
