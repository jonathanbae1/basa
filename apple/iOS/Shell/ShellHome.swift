import SwiftUI

struct BasaMark: View {
    let size: CGFloat
    var body: some View {
        Image("BasaMark")
            .resizable()
            .frame(width: size, height: size)
            .clipShape(RoundedRectangle(cornerRadius: size * 0.23, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// The sections of Home, by the ids every device stores (`Basa Workspace/home.json`), in their default order.
enum HomeSection: String, CaseIterable, Identifiable {
    case recent = "continue"
    case pinned, today, upcoming, tasks, activity, onThisDay
    var id: String { rawValue }

    var title: String {
        switch self {
        case .recent: String(localized: "Recently opened")
        case .pinned: String(localized: "Favorites")
        case .today: String(localized: "Today")
        case .upcoming: String(localized: "Upcoming")
        case .tasks: String(localized: "Tasks")
        case .activity: String(localized: "Activity")
        case .onThisDay: String(localized: "On this day")
        }
    }

    var summary: String {
        switch self {
        case .recent: String(localized: "Pages you opened last on this iPhone")
        case .pinned: String(localized: "Your favorite pages and folders")
        case .today: String(localized: "Events, tasks due and overdue")
        case .upcoming: String(localized: "The next seven days")
        case .tasks: String(localized: "Open tasks with no date")
        case .activity: String(localized: "Changes from connected tools")
        case .onThisDay: String(localized: "Daily notes of earlier years")
        }
    }

    /// The stored layout with the sections it does not name yet added, shown, at the end.
    static func resolve(_ stored: [String]) -> [(section: HomeSection, shown: Bool)] {
        var result: [(section: HomeSection, shown: Bool)] = []
        for entry in stored {
            guard let section = HomeSection(rawValue: String(entry.drop { $0 == "-" })),
                  !result.contains(where: { $0.section == section }) else { continue }
            result.append((section, !entry.hasPrefix("-")))
        }
        for section in allCases where !result.contains(where: { $0.section == section }) { result.append((section, true)) }
        return result
    }

    /// Ids of a newer version stay in the stored layout.
    static func store(_ entries: [(section: HomeSection, shown: Bool)], over stored: [String]) -> [String] {
        entries.map { ($0.shown ? "" : "-") + $0.section.rawValue }
            + stored.filter { HomeSection(rawValue: String($0.drop { $0 == "-" })) == nil }
    }
}

struct HomeSections: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var entries: [(section: HomeSection, shown: Bool)] = []
    @State private var reset = false
    @State private var saving = false
    /// The settings as this form read them: what a save replaces.
    @State private var base: FfiWorkspaceSettings?
    @State private var failure: String?

    /// The layout to store, or the stored one when nothing was changed: it may leave out sections added since.
    private func edited(_ base: FfiWorkspaceSettings) -> FfiWorkspaceSettings {
        var next = base
        if reset { next.home = [] }
        else if HomeSection.store(entries, over: []) != HomeSection.store(HomeSection.resolve(base.home), over: []) {
            next.home = HomeSection.store(entries, over: base.home)
        }
        return next
    }

    private func read() {
        base = workspace.settings
        entries = HomeSection.resolve(workspace.settings.home)
        reset = false
    }

    var body: some View {
        let changed = base.map { edited($0) != $0 } ?? false
        NavigationStack {
            CanvasList {
                Section {
                    ForEach(entries, id: \.section) { entry in
                        Toggle(isOn: Binding(get: { entry.shown }, set: { shown in
                            guard let index = entries.firstIndex(where: { $0.section == entry.section }) else { return }
                            entries[index].shown = shown
                            reset = false
                        })) {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(entry.section.title)
                                Text(entry.section.summary).font(.footnote).foregroundStyle(.secondary)
                            }
                        }
                    }
                    .onMove {
                        entries.move(fromOffsets: $0, toOffset: $1)
                        reset = false
                    }
                } footer: { Text(workspace.settingsFailure ?? "Touch and hold a section to move it. Every device with this workspace uses the same Home.") }
                Button("Reset to default") {
                    entries = HomeSection.resolve([])
                    reset = true
                }
            }
            .disabled(saving || workspace.settingsFailure != nil)
            .navigationTitle("Customize Home").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(saving) }
                ToolbarItem(placement: .confirmationAction) { Button("Save", action: save).disabled(saving || !changed) }
            }
            .alert("Couldn’t save Home", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
        }
        .interactiveDismissDisabled(saving)
        .holdsArrival(when: saving || changed)
        .onAppear { if base == nil { read() } }
    }

    private func save() {
        guard let base else { return }
        let next = edited(base)
        saving = true
        Task {
            defer { saving = false }
            do {
                try await workspace.storeSettings(base, as: next)
                Feedback.success()
                dismiss()
            } catch {
                Feedback.error()
                failure = Workspace.message(for: error)
                // Another device's change won: show it, so that the next save is made knowing it.
                if workspace.settings != base { read() }
            }
        }
    }
}

struct ShellHome: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.colorScheme) private var colorScheme
    @State private var agenda = CalendarAgenda()
    @State private var events: [CalendarEvent] = []
    @State private var undated: [TaskItem] = []
    @State private var showAllUndated = false
    @State private var showAllOverdue = false
    private var changes: [FfiReviewItem] {
        let since = UInt64(max(0, Date.now.addingTimeInterval(-7 * 86_400).timeIntervalSince1970 * 1_000))
        return Array(workspace.assistantSession.edits.rows.lazy.filter {
            $0.mark != .cleared && ($0.tMs >= since || $0.action?.state == .proposed || $0.action?.needsAttention == true)
        }.prefix(3))
    }
    @State private var sheet: CalendarSheet?

    private struct Reload: Equatable {
        let vault: UInt64, events: Int, day: String
    }

    var body: some View {
        ScrollView {
            if workspace.pages.isEmpty {
                VStack(alignment: .leading, spacing: 0) {
                    PixelField.mark.frame(maxWidth: .infinity)
                    Text("Welcome to Basa").font(.largeTitle.bold()).tracking(-0.5).padding(.top, 16)
                        .accessibilityAddTraits(.isHeader)
                    Text("Your pages live on this iPhone. You can read and edit them offline.")
                        .foregroundStyle(.secondary).lineSpacing(3).padding(.top, 10)
                    Button {
                        Feedback.selection()
                        workspace.newPage()
                    } label: {
                        Label("Create a page", systemImage: "square.and.pencil")
                            .font(.headline).frame(maxWidth: .infinity, minHeight: 44)
                            .foregroundStyle(.white)
                    }
                    .buttonStyle(.glassProminent).accessibilityIdentifier("home.newPage")
                    .padding(.top, 24).padding(.bottom, 16)
                    VStack(alignment: .leading, spacing: 4) {
                        starterLink
                        todayLink
                        if workspace.sync.configuration == nil {
                            Button {
                                Feedback.selection()
                                workspace.showSettings = true
                            } label: {
                                action("Connect to a hub", subtitle: "Sync an existing workspace", icon: "arrow.triangle.2.circlepath")
                            }.accessibilityIdentifier("home.connect")
                        }
                    }
                }
                .padding(.horizontal, 20).padding(.top, 16).padding(.bottom, 32).frame(maxWidth: 530)
                .frame(maxWidth: .infinity)
            } else {
                LazyVStack(alignment: .leading, spacing: 0) {
                    TimelineView(.periodic(from: Calendar.current.startOfDay(for: .now), by: 3600)) { context in
                        HStack(alignment: .center, spacing: 14) {
                            Text(context.date, format: .dateTime.weekday(.wide).month(.wide).day())
                                .font(.title2.bold()).tracking(-0.4)
                                .lineLimit(1).minimumScaleFactor(0.75)
                                .accessibilityAddTraits(.isHeader)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            HomeSkyStamp(date: context.date)
                            homeMenu
                        }
                        .task(id: Reload(vault: workspace.generation, events: workspace.events.generation, day: TaskDate.day(context.date))) {
                            await load()
                        }
                    }
                    .padding(.top, 10)
                    .padding(.bottom, 12)

                    todayLink
                        .padding(.horizontal, 16)
                        .surfaceCard(cornerRadius: 14)

                    let sections = HomeSection.resolve(workspace.settings.home).filter(\.shown).map(\.section)
                    let pinned = Set(sections.contains(.pinned) ? workspace.favorites : [])
                    let recent = sections.contains(.recent)
                        ? Array(workspace.pages.ordered(by: workspace.recent.filter { !pinned.contains($0) }).prefix(6)) : []
                    ForEach(sections) { section($0, recent: recent) }
                    let shown = pinned.union(recent.map(\.id))
                    let other = workspace.pages.filter { $0.parentId == nil && !shown.contains($0.id) }
                    if !other.isEmpty {
                        ShellHeading(shown.isEmpty ? "Top-level pages" : "Other pages")
                        pageSection(other, prefix: "home.page")
                    }

                    Rectangle()
                        .fill(Color.primary.opacity(colorScheme == .dark ? 0.09 : 0.06))
                        .frame(height: 0.5)
                        .padding(.top, 22)
                        .padding(.bottom, 6)
                    starterLink
                }
                .padding(.horizontal, 20)
                .padding(.bottom, 32)
            }
        }
        .scrollEdgeEffectStyle(.soft, for: .all)
        .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
        .sheet(item: $sheet) { sheet in
            switch sheet {
            case let .event(event, day): EventEditor(original: event, day: day)
            case let .task(task, isNew): TodoEditor(task: task, isNew: isNew)
            case let .date(page): MoveDatedPage(page: page)
            }
        }
    }

    private func load() async {
        do {
            let (next, open) = try await workspace.perform { vault in
                (try CalendarAgenda(vault), vault.tasks().filter { !$0.checked && $0.due == nil }.map(TaskItem.page))
            }
            guard !Task.isCancelled else { return }
            agenda = next
            undated = open
        } catch { workspace.report(error) }
        let start = Calendar.current.startOfDay(for: .now)
        guard let end = Calendar.current.date(byAdding: .day, value: 8, to: start) else { return }
        let next = await workspace.events.events(in: start..<end)
        if !Task.isCancelled { events = next }
    }

    @ViewBuilder private func section(_ section: HomeSection, recent: [FfiPageNode]) -> some View {
        let today = TaskDate.day(.now)
        let contents = DayContents(events: events, agenda: agenda, personal: workspace.personal.tasks)
        switch section {
        case .pinned:
            let favorites = workspace.pages.ordered(by: workspace.favorites)
            if !favorites.isEmpty {
                ShellHeading(section.title)
                pageSection(favorites, prefix: "home.favorite")
            }
        case .recent:
            if !recent.isEmpty {
                ShellHeading(section.title)
                pageSection(recent, prefix: "home.recent")
            }
        case .today:
            let late = overdue(before: today)
            let items = contents.items(on: today)
            if !late.isEmpty || !items.isEmpty || workspace.events.connected {
                heading(section.title, action: "Calendar") { workspace.go(.calendar) }
                card {
                    if late.isEmpty && items.isEmpty {
                        Text("Nothing planned").foregroundStyle(.secondary).padding(.vertical, 12)
                    } else {
                        if !late.isEmpty {
                            Text("Overdue").font(.caption.weight(.semibold)).foregroundStyle(.red).padding(.top, 10)
                            taskPreview(late, expanded: $showAllOverdue, followed: !items.isEmpty)
                        }
                        ForEach(items) { item in
                            DayItemRow(item: item, sheet: $sheet)
                            if item.id != items.last?.id { Divider() }
                        }
                    }
                }
            }
        case .upcoming:
            let days = (1...7).map { TaskDate.day(today, plus: $0) }.filter { !contents.items(on: $0).isEmpty }
            if !days.isEmpty {
                heading(section.title, action: "Calendar") { workspace.go(.calendar) }
                card {
                    ForEach(days, id: \.self) { day in
                        let rows = contents.items(on: day)
                        if day != days.first { Divider() }
                        Text(TaskDate.relative(day, today: today))
                            .font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                            .padding(.top, 10).padding(.bottom, 2)
                        ForEach(rows) { item in
                            DayItemRow(item: item, sheet: $sheet)
                            if item.id != rows.last?.id { Divider() }
                        }
                    }
                }
            }
        case .tasks:
            let items = workspace.personal.tasks.filter { !$0.done && $0.due == nil }.map(TaskItem.own) + undated
            if !items.isEmpty {
                heading(section.title, action: "All tasks") { workspace.showOpenTasks() }
                card {
                    taskPreview(items, expanded: $showAllUndated)
                }
            }
        case .activity:
            let changes = self.changes
            if !changes.isEmpty {
                heading(section.title, action: "Inbox") { workspace.go(.inbox) }
                card {
                    ForEach(changes.enumerated(), id: \.offset) { index, change in
                        Button { workspace.go(.inbox) } label: {
                            VStack(alignment: .leading, spacing: 2) {
                                Text(change.pageTitle).lineLimit(1).fontWeight(change.needsReview ? .semibold : .regular)
                                Text(change.descriptionLine).font(.footnote).foregroundStyle(.secondary)
                                Text("\(change.writer) · \(Date(timeIntervalSince1970: Double(change.tMs) / 1_000), format: .relative(presentation: .named))")
                                    .font(.footnote).foregroundStyle(.secondary)
                            }
                            .padding(.vertical, 8)
                            .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading).contentShape(Rectangle())
                        }
                        if index != changes.count - 1 { Divider() }
                    }
                }
            }
        case .onThisDay:
            let earlier = agenda.notes
                .filter { $0.key.dropFirst(4) == today.dropFirst(4) && $0.key < today }
                .sorted { $0.key > $1.key }
                .compactMap { entry in workspace.page(entry.value).map { (day: entry.key, page: $0) } }
            if !earlier.isEmpty {
                ShellHeading(section.title)
                card {
                    ForEach(earlier, id: \.day) { entry in
                        ShellPageLink(page: entry.page, prefix: "home.earlier", detail: String(entry.day.prefix(4)))
                        if entry.day != earlier.last?.day { Divider() }
                    }
                }
            }
        }
    }

    private func overdue(before today: String) -> [TaskItem] {
        workspace.personal.tasks.filter { !$0.done && ($0.due ?? today) < today }.map(TaskItem.own)
            + agenda.tasks.filter { ($0.due ?? today) < today }.map(TaskItem.page)
    }

    @ViewBuilder private func taskPreview(_ items: [TaskItem], expanded: Binding<Bool>, followed: Bool = false) -> some View {
        let shown = Array(items.prefix(expanded.wrappedValue ? items.count : 5))
        ForEach(shown) { item in
            DayItemRow(item: .task(item), sheet: $sheet)
            if item.id != shown.last?.id || followed || items.count > 5 { Divider() }
        }
        if items.count > 5 {
            Button {
                expanded.wrappedValue.toggle()
            } label: {
                Group {
                    if expanded.wrappedValue { Text("Show less") }
                    else { Text("\(items.count - 5) more") }
                }
                .font(.subheadline.weight(.medium)).foregroundStyle(.tint).frame(minHeight: 44)
            }
        }
    }

    private func card<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 0) { content() }
            .padding(.horizontal, 16)
            .surfaceCard(cornerRadius: 14)
    }

    private var homeMenu: some View {
        Menu {
            Button("Customize Home…", systemImage: "slider.horizontal.3") { workspace.pageSheet = .homeSections }
            Button("Workspace name and icon…", systemImage: "paintpalette") { workspace.pageSheet = .appearance }
            Divider()
            Button("Record a meeting", systemImage: "waveform") { workspace.recordMeeting() }
            Button("Ask assistant", systemImage: "sparkles") { workspace.askAssistant(about: nil) }
        } label: { ShellSymbol("ellipsis").foregroundStyle(.secondary) }
            .accessibilityLabel("Home actions").accessibilityIdentifier("home.menu")
    }

    private func heading(_ title: String, action: LocalizedStringKey, perform: @escaping () -> Void) -> some View {
        HStack(alignment: .lastTextBaseline) {
            ShellHeading(title)
            Spacer()
            Button(action: perform) { Text(action).font(.footnote.weight(.medium)).foregroundStyle(.tint).frame(minWidth: 44, minHeight: 36) }
        }
    }

    private func pageSection(_ pages: [FfiPageNode], prefix: String) -> some View {
        card {
            ForEach(pages, id: \.id) { page in
                ShellPageLink(page: page, prefix: prefix)
                if page.id != pages.last?.id { Divider() }
            }
        }
    }

    private var starterLink: some View {
        Button {
            Feedback.selection()
            workspace.go(.templates)
        } label: {
            action("Browse starters", subtitle: "Try a journal, budget or planner", icon: "rectangle.stack")
        }.accessibilityIdentifier("home.templates")
    }

    private var todayLink: some View {
        Button {
            Feedback.selection()
            workspace.today()
        } label: {
            action("Today’s note", subtitle: "Open your daily journal", icon: "calendar")
        }.accessibilityIdentifier("home.today")
    }

    private func action(_ title: String, subtitle: String, icon: String) -> some View {
        HStack(spacing: 12) {
            Image(systemName: icon)
                .fontWeight(.regular)
                .foregroundStyle(.secondary)
                .font(.title3)
                .frame(width: 28)
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body.weight(.medium))
                Text(subtitle).font(.subheadline).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
            Image(systemName: "chevron.forward").font(.caption2.weight(.semibold)).foregroundStyle(.tertiary)
        }.padding(.vertical, 12).contentShape(Rectangle())
    }
}

struct ShellHeading: View {
    let title: String
    init(_ title: String) { self.title = title }
    var body: some View {
        Text(title).font(.headline)
            .accessibilityAddTraits(.isHeader)
            .padding(.top, 28).padding(.bottom, 6)
    }
}

struct ShellPageLink: View {
    @Environment(Workspace.self) private var workspace
    let page: FfiPageNode
    let prefix: String
    var detail: String?
    var body: some View {
        Button {
            Feedback.selection()
            workspace.open(page.id)
        } label: {
            HStack(spacing: 12) {
                PageMark(icon: page.icon, kind: page.kind, isFolder: page.isFolder)
                Text(page.title).lineLimit(2)
                Spacer(minLength: 0)
                if let detail { Text(detail).font(.subheadline).foregroundStyle(.secondary) }
            }.frame(maxWidth: .infinity, minHeight: 46, alignment: .leading).contentShape(Rectangle())
        }
        .contextMenu { PageMenu(pageID: page.id) }
        .accessibilityIdentifier("\(prefix).\(page.id)")
    }
}
