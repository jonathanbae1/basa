import Foundation

/// A page of a database that a date property puts on the calendar.
struct DatedPage: Identifiable, Hashable {
    let pageID: String
    let property: String
    let title: String
    let first: String
    let last: String
    let revision: String?
    var id: String { "\(pageID).\(property)" }

    /// The command that moves the page to `day`, keeping the length of its range.
    func moved(to day: String) -> [String: Any]? {
        guard let from = TaskDate.date(first), let end = TaskDate.date(last), let to = TaskDate.date(day) else { return nil }
        let calendar = Calendar(identifier: .gregorian)
        guard let length = calendar.dateComponents([.day], from: from, to: end).day,
              let shifted = calendar.date(byAdding: .day, value: length, to: to) else { return nil }
        let value = length == 0 ? day : "\(day)/\(TaskDate.day(shifted))"
        return VaultHandle.command("page.setProperties", ["id": pageID, "values": [property: value]])
    }
}

/// What the vault puts on a day: daily notes, dated pages, the to-dos of pages and the person's own tasks.
/// Stored dates are civil days (`YYYY-MM-DD`), which compare as text.
struct CalendarAgenda {
    private(set) var notes: [String: String] = [:]
    private(set) var pages: [DatedPage] = []
    private(set) var tasks: [FfiTask] = []

    private struct Record: Decodable {
        struct Database: Decodable {
            struct Column: Decodable { let id: String; let type: String }
            let properties: [Column]
        }
        let id: String
        let title: String
        let parent: String?
        let revision: String?
        let dailyDate: String?
        let trashedAt: Double?
        let database: Database?
        let properties: [String: Value]?
    }

    /// Only text values matter here; the rest of a page's properties are read over.
    private struct Value: Decodable {
        let text: String?
        init(from decoder: Decoder) throws { text = try? decoder.singleValueContainer().decode(String.self) }
    }

    init() {}

    init(_ vault: VaultHandle) throws {
        let records = try JSONDecoder().decode([Record].self, from: Data(vault.mirrorJson().utf8)).filter { $0.trashedAt == nil }
        var columns: [String: [String]] = [:]
        for record in records {
            if let day = record.dailyDate { notes[day] = record.id }
            if let database = record.database { columns[record.id] = database.properties.filter { $0.type == "date" }.map(\.id) }
        }
        for record in records where record.dailyDate == nil {
            for column in record.parent.flatMap({ columns[$0] }) ?? [] {
                guard let value = record.properties?[column]?.text else { continue }
                let ends = value.split(separator: "/").map { String($0.prefix(10)) }
                guard let first = ends.first, TaskDate.date(first) != nil else { continue }
                let last = ends.count > 1 && TaskDate.date(ends[1]) != nil ? max(first, ends[1]) : first
                pages.append(DatedPage(pageID: record.id, property: column, title: record.title, first: first, last: last,
                                       revision: record.revision))
            }
        }
        pages.sort { ($0.first, $0.title) < ($1.first, $1.title) }
        tasks = vault.tasks().filter { !$0.checked && $0.due != nil }.sorted {
            ($0.due ?? "", $0.remindAt ?? "~") < ($1.due ?? "", $1.remindAt ?? "~")
        }
    }

    func pages(on day: String) -> [DatedPage] { pages.filter { $0.first <= day && $0.last >= day } }

    /// Calendar without tasks shows events, dated pages and daily notes only.
    mutating func removeTasks() { tasks.removeAll() }

    /// Only what the days from `first` to `last` show, so that drawing them does not go through the whole vault.
    func narrowed(from first: String, to last: String) -> CalendarAgenda {
        var result = self
        result.pages.removeAll { $0.first > last || $0.last < first }
        result.tasks.removeAll { task in task.due.map { $0 < first || $0 > last } ?? true }
        return result
    }
}
