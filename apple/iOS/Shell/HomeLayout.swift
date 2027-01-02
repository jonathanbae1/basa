import Foundation

// Which Home sections a workspace shows, in what order and how each one is set up. `Basa Workspace/home.json` stores a
// list of entries in display order: a section id, with a `-` prefix while it is hidden, or a section's options as
// `id_option_option` (`today_right_n12`). Apps keep the entries they do not know, so options and newer sections survive
// an older build. An empty list means the Notebook Canvas template. The desktop app reads the same list the same way.

/// The sections of Home, by their stored ids, in their default order.
enum HomeSection: String, CaseIterable, Identifiable {
    case recent = "continue"
    case today, week, upcoming, pinned, tasks, pages, activity, onThisDay, balance, daily, brief, rhythm, focus, outlook
    case board

    var id: String { rawValue }

    var shownByDefault: Bool {
        switch self {
        case .recent, .pinned, .today, .upcoming, .tasks, .activity, .onThisDay, .week, .pages: true
        default: false
        }
    }

    var defaults: HomeOptions {
        let place: HomePlace = switch self {
        case .recent, .board: .full
        case .today, .upcoming, .tasks, .daily, .brief, .focus, .outlook: .left
        default: .right
        }
        return HomeOptions(place: place, limit: 6, bars: false, metric: .edited)
    }

    /// The line counts a list offers; empty for sections that are not lists.
    var limits: [Int] {
        switch self {
        case .recent: [3, 5, 6]
        case .pinned: [3, 6]
        case .today, .upcoming, .tasks, .brief, .focus, .outlook, .board: [3, 6, 12]
        default: []
        }
    }

    var isChart: Bool { self == .week || self == .balance || self == .pages || self == .rhythm }
    var hasMetric: Bool { self == .pages || self == .rhythm }
}

/// Where a section stands on a wide screen. The iPhone shows one column; the choice is kept for other devices.
enum HomePlace: String {
    case left, middle, right, full
}

/// What the charts of pages count.
enum HomeMetric: String, CaseIterable, Identifiable {
    case edited, created, notes
    var id: String { rawValue }
}

struct HomeOptions: Equatable {
    var place: HomePlace
    /// How many lines a list shows.
    var limit: Int
    /// Charts draw bars instead of one block per item.
    var bars: Bool
    var metric: HomeMetric

    /// Applies one stored option; false when this build does not know it.
    @discardableResult
    mutating func apply(_ token: String, to section: HomeSection) -> Bool {
        if let place = HomePlace(rawValue: token) {
            self.place = place
        } else if token == "bars", section.isChart {
            bars = true
        } else if let metric = HomeMetric(rawValue: token), section.hasMetric {
            self.metric = metric
        } else if token.hasPrefix("n"), let number = Int(token.dropFirst()), section.limits.contains(number) {
            limit = number
        } else {
            return false
        }
        return true
    }

    /// The options that differ from the section's defaults, as stored.
    func tokens(for section: HomeSection) -> [String] {
        let defaults = section.defaults
        var tokens: [String] = []
        if place != defaults.place { tokens.append(place.rawValue) }
        if limit != defaults.limit { tokens.append("n\(limit)") }
        if bars != defaults.bars { tokens.append("bars") }
        if metric != defaults.metric { tokens.append(metric.rawValue) }
        return tokens
    }
}

/// Templates seed the same section list that Customize edits.
enum HomeTemplate: String, CaseIterable, Identifiable {
    case notebook, desk, horizon
    var id: String { rawValue }

    static func current(_ stored: [String]) -> HomeTemplate? {
        if stored.isEmpty { return .notebook }
        for raw in stored where raw.hasPrefix("template_") {
            if let template = HomeTemplate(rawValue: String(raw.dropFirst("template_".count))) { return template }
        }
        return nil
    }

    private var sections: [String] {
        switch self {
        case .notebook:
            ["daily", "continue", "pinned", "brief", "balance", "rhythm", "continue_right_n5", "pinned_full",
             "balance_middle_bars", "rhythm_bars"]
        case .desk:
            ["focus", "continue", "outlook", "pinned", "pages", "continue_right_n5", "outlook_n3"]
        case .horizon:
            ["board", "continue", "pages", "pinned", "balance", "continue_left_n5", "pinned_left", "balance_bars"]
        }
    }

    func seed() -> [String] {
        let sections = self.sections
        var list = ["template_\(rawValue)"] + sections
        // Explicitly hidden, so other apps don't add them back.
        for section in HomeSection.allCases where section.shownByDefault && !sections.contains(section.id) {
            list.append("-\(section.id)")
        }
        return HomeLayout.encode(HomeLayout.resolve(list), over: list)
    }

    /// Replaces the known choices only; newer sections and option tokens stay.
    func apply(to stored: [String]) -> [String] {
        var list = seed()
        for raw in stored {
            let id = String(raw.drop { $0 == "-" })
            if HomeSection(rawValue: id) != nil
                || (id.hasPrefix("template_") && HomeTemplate(rawValue: String(id.dropFirst("template_".count))) != nil) {
                continue
            }
            if let split = raw.firstIndex(of: "_"), let section = HomeSection(rawValue: String(raw[..<split])) {
                let unknown = raw[raw.index(after: split)...].split(separator: "_", omittingEmptySubsequences: false)
                    .map(String.init).filter { token in
                        var options = section.defaults
                        return !options.apply(token, to: section)
                    }
                if !unknown.isEmpty { list.append("\(section.id)_\(unknown.joined(separator: "_"))") }
            } else {
                list.append(raw)
            }
        }
        return list
    }
}

enum HomeLayout {
    struct Entry: Equatable {
        let section: HomeSection
        var shown: Bool
    }

    private static func effective(_ stored: [String]) -> [String] {
        stored.isEmpty ? HomeTemplate.notebook.seed() : stored
    }

    /// The options of a stored entry, when it holds those of `section`.
    private static func tokens(of raw: String, for section: HomeSection) -> [String]? {
        let prefix = section.id + "_"
        guard raw.hasPrefix(prefix) else { return nil }
        return raw.dropFirst(prefix.count).split(separator: "_", omittingEmptySubsequences: false).map(String.init)
    }

    static func options(_ stored: [String], _ section: HomeSection) -> HomeOptions {
        var options = section.defaults
        for raw in effective(stored) {
            for token in tokens(of: raw, for: section) ?? [] { options.apply(token, to: section) }
        }
        return options
    }

    /// `stored` with the options of one section replaced. Options this build does not know stay.
    static func configure(_ stored: [String], _ section: HomeSection, _ options: HomeOptions) -> [String] {
        var kept = options.tokens(for: section)
        var list: [String] = []
        for raw in effective(stored) {
            if let old = tokens(of: raw, for: section) {
                kept += old.filter { token in
                    var probe = section.defaults
                    return !probe.apply(token, to: section)
                }
            } else {
                list.append(raw)
            }
        }
        if !kept.isEmpty { list.append("\(section.id)_\(kept.joined(separator: "_"))") }
        return list
    }

    /// The stored list as a full, ordered list: unknown and repeated ids are ignored, and sections the list does not
    /// mention follow in default order.
    static func resolve(_ stored: [String]) -> [Entry] {
        var entries: [Entry] = []
        var seen: Set<HomeSection> = []
        for raw in effective(stored) {
            let hidden = raw.hasPrefix("-")
            guard let section = HomeSection(rawValue: hidden ? String(raw.dropFirst()) : raw),
                  seen.insert(section).inserted else { continue }
            entries.append(Entry(section: section, shown: !hidden))
        }
        for section in HomeSection.allCases where !seen.contains(section) {
            entries.append(Entry(section: section, shown: section.shownByDefault))
        }
        return entries
    }

    /// The list to save: every known section that needs a record, in order, then the entries of `stored` that are not
    /// sections of this build (options, a newer build's sections).
    static func encode(_ entries: [Entry], over stored: [String]) -> [String] {
        let stored = effective(stored)
        let mentioned = Set(stored.map { String($0.drop { $0 == "-" }) })
        var list = entries.filter { entry in
            // Unused optional sections need no record. A hidden one keeps its slot, so showing it restores its place.
            entry.shown || entry.section.shownByDefault || entry.section == .balance || mentioned.contains(entry.section.id)
        }.map { $0.shown ? $0.section.id : "-\($0.section.id)" }
        for raw in stored {
            let id = raw.hasPrefix("-") ? String(raw.dropFirst()) : raw
            if !id.isEmpty, HomeSection(rawValue: id) == nil, !list.contains(raw) { list.append(raw) }
        }
        return list
    }

    static func visible(_ stored: [String]) -> [HomeSection] {
        resolve(stored).filter(\.shown).map(\.section)
    }
}

// MARK: - Chart data

/// What each of the next seven days holds.
struct HomeDayTally: Equatable {
    var events = 0, due = 0, overdue = 0
    var total: Int { events + due + overdue }

    /// `events` are the first and last day of each event; `due` the due day of each open task. Days are `YYYY-MM-DD`,
    /// `days` are the seven shown, today first. Overdue tasks land on today.
    static func week(events: [(first: String, last: String)], due: [String], days: [String]) -> [HomeDayTally] {
        var tally = Array(repeating: HomeDayTally(), count: days.count)
        guard let today = days.first else { return tally }
        for (index, day) in days.enumerated() {
            tally[index].events = events.count { $0.first <= day && day <= $0.last }
        }
        for day in due {
            if day < today { tally[0].overdue += 1 }
            else if let index = days.firstIndex(of: day) { tally[index].due += 1 }
        }
        return tally
    }
}

/// Open tasks by when they are due.
struct HomeBalance: Equatable {
    var overdue = 0, today = 0, week = 0, later = 0, undated = 0
    var open: Int { overdue + today + week + later + undated }

    /// `due` of each open task; `weekEnd` is the last day of the next six.
    init(due: [String?], today: String, weekEnd: String) {
        for day in due {
            guard let day else { undated += 1; continue }
            if day < today { overdue += 1 }
            else if day == today { self.today += 1 }
            else if day <= weekEnd { week += 1 }
            else { later += 1 }
        }
    }
}

/// Page changes by local day, for the charts of pages.
struct HomePageActivity: Equatable {
    static let weeks = 26
    private(set) var edited: [String: Int] = [:]
    private(set) var created: [String: Int] = [:]
    private(set) var notes: [String: Int] = [:]

    private struct Page: Decodable {
        var createdAt: Double?
        var updatedAt: Double?
        var trashedAt: Double?
        var kind: String?
        var dailyDate: String?
    }

    init() {}

    /// `mirrorJSON` is the vault's page list; `earliest` and `today` bound what is counted.
    init(mirrorJSON: String, earliest: String, today: String, calendar: Calendar = .current) {
        guard let pages = try? JSONDecoder().decode([Page].self, from: Data(mirrorJSON.utf8)) else { return }
        let formatter = DateFormatter()
        formatter.locale = Locale(identifier: "en_US_POSIX")
        formatter.calendar = Calendar(identifier: .gregorian)
        formatter.timeZone = calendar.timeZone
        formatter.dateFormat = "yyyy-MM-dd"
        func day(_ milliseconds: Double?) -> String? {
            guard let milliseconds, milliseconds > 0 else { return nil }
            return formatter.string(from: Date(timeIntervalSince1970: milliseconds / 1_000))
        }
        func count(_ day: String?, in map: inout [String: Int]) {
            if let day, day >= earliest, day <= today { map[day, default: 0] += 1 }
        }
        for page in pages where page.trashedAt == nil && page.kind != "templates" {
            count(day(page.createdAt), in: &created)
            count(day(page.updatedAt), in: &edited)
            count(page.dailyDate, in: &notes)
        }
    }

    func counts(_ metric: HomeMetric) -> [String: Int] {
        switch metric {
        case .edited: edited
        case .created: created
        case .notes: notes
        }
    }
}
