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

struct ShellHome: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.colorScheme) private var colorScheme
    @State private var agenda = CalendarAgenda()
    @State private var events: [CalendarEvent] = []
    /// Open to-dos of pages without a date.
    @State private var undated: [TaskItem] = []
    @State private var activity = HomePageActivity()
    /// The lists opened past their line count.
    @State private var expanded: Set<String> = []
    @State private var sheet: CalendarSheet?

    private struct Reload: Equatable {
        let vault: UInt64, events: Int, day: String
        let charted: Bool
    }

    private var changes: [FfiReviewItem] {
        let since = UInt64(max(0, Date.now.addingTimeInterval(-7 * 86_400).timeIntervalSince1970 * 1_000))
        return Array(workspace.assistantSession.edits.rows.lazy.filter {
            $0.mark != .cleared && ($0.tMs >= since || $0.action?.state == .proposed || $0.action?.needsAttention == true)
        }.prefix(3))
    }

    var body: some View {
        let stored = workspace.settings.home
        let sections = HomeLayout.visible(stored)
        ScrollView {
            if workspace.pages.isEmpty {
                welcome
            } else {
                LazyVStack(alignment: .leading, spacing: 0) {
                    TimelineView(.periodic(from: Calendar.current.startOfDay(for: .now), by: 3600)) { context in
                        HStack(alignment: .center, spacing: 14) {
                            Text(context.date, format: .dateTime.weekday(.wide).month(.wide).day())
                                .font(.title2.bold()).tracking(-0.4).foregroundStyle(Color.basaInk)
                                .lineLimit(1).minimumScaleFactor(0.75)
                                .accessibilityAddTraits(.isHeader)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            HomeSkyStamp(date: context.date)
                            homeMenu
                        }
                        .task(id: Reload(vault: workspace.generation, events: workspace.events.generation,
                                         day: TaskDate.day(context.date),
                                         charted: sections.contains(.pages) || sections.contains(.rhythm))) {
                            await load(charted: sections.contains(.pages) || sections.contains(.rhythm))
                        }
                    }
                    .padding(.top, 10)
                    .padding(.bottom, 12)

                    // The daily note card holds it while that section is shown.
                    if !sections.contains(.daily) {
                        todayLink
                            .padding(.horizontal, 16)
                            .surfaceCard(cornerRadius: 14)
                    }

                    let pinned = Set(sections.contains(.pinned) ? workspace.favorites : [])
                    let recent = sections.contains(.recent)
                        ? Array(workspace.pages.ordered(by: workspace.recent.filter { !pinned.contains($0) })
                            .prefix(HomeLayout.options(stored, .recent).limit))
                        : []
                    ForEach(sections) { section($0, recent: recent, options: HomeLayout.options(stored, $0)) }
                    let shown = pinned.union(recent.map(\.id))
                    let other = workspace.pages.filter { $0.parentId == nil && !shown.contains($0.id) }
                    if !other.isEmpty {
                        ShellHeading(shown.isEmpty ? String(localized: "Top-level pages") : String(localized: "Other pages"))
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

    private var welcome: some View {
        VStack(alignment: .leading, spacing: 0) {
            PixelField.mark.frame(maxWidth: .infinity)
            Text("Welcome to Basa").font(.largeTitle.bold()).tracking(-0.5).padding(.top, 16)
                .foregroundStyle(Color.basaInk)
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
    }

    private func load(charted: Bool) async {
        let today = TaskDate.day(.now)
        let earliest = TaskDate.day(today, plus: -HomePageActivity.weeks * 7)
        do {
            let (next, open, pages) = try await workspace.perform { vault in
                (try CalendarAgenda(vault), vault.tasks().filter { !$0.checked && $0.due == nil }.map(TaskItem.page),
                 charted ? HomePageActivity(mirrorJSON: vault.mirrorJson(), earliest: earliest, today: today)
                         : HomePageActivity())
            }
            guard !Task.isCancelled else { return }
            agenda = next
            undated = open
            activity = pages
        } catch { workspace.report(error) }
        let start = Calendar.current.startOfDay(for: .now)
        guard let end = Calendar.current.date(byAdding: .day, value: 8, to: start) else { return }
        let next = await workspace.events.events(in: start..<end)
        if !Task.isCancelled { events = next }
    }

    // MARK: - Data

    private var today: String { TaskDate.day(.now) }

    private var contents: DayContents { DayContents(events: events, agenda: agenda, personal: workspace.personal.tasks) }

    private func overdue(before today: String) -> [TaskItem] {
        workspace.personal.tasks.filter { !$0.done && ($0.due ?? today) < today }.map(TaskItem.own)
            + agenda.tasks.filter { ($0.due ?? today) < today }.map(TaskItem.page)
    }

    /// The seven days shown, today first.
    private var week: [String] { (0..<7).map { TaskDate.day(today, plus: $0) } }

    private var openDue: [String?] {
        workspace.personal.tasks.filter { !$0.done }.map(\.due) + agenda.tasks.map(\.due)
            + Array(repeating: String?.none, count: undated.count)
    }

    private var eventDays: [(first: String, last: String)] {
        events.map { event in
            let first = TaskDate.day(event.start)
            let last = TaskDate.day(event.end > event.start ? event.end.addingTimeInterval(-1) : event.start)
            return (first, max(first, last))
        }
    }

    // MARK: - Sections

    @ViewBuilder private func section(_ section: HomeSection, recent: [FfiPageNode], options: HomeOptions) -> some View {
        switch section {
        case .pinned:
            let favorites = Array(workspace.pages.ordered(by: workspace.favorites).prefix(options.limit))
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
            todaySection(section, options: options)
        case .upcoming:
            let contents = self.contents
            let days = (1...7).map { TaskDate.day(today, plus: $0) }.filter { !contents.items(on: $0).isEmpty }
            if !days.isEmpty {
                heading(section.title, action: "Calendar") { workspace.go(.calendar) }
                card { dayList(days, contents: contents, limit: options.limit, key: section.id) }
            }
        case .tasks:
            let items = workspace.personal.tasks.filter { !$0.done && $0.due == nil }.map(TaskItem.own) + undated
            if !items.isEmpty {
                heading(section.title, action: "All tasks") { workspace.showOpenTasks() }
                card { preview(items.map(DayItem.task), limit: options.limit, key: section.id) }
            }
        case .activity:
            activitySection(section)
        case .onThisDay:
            onThisDaySection(section)
        case .week:
            let tally = HomeDayTally.week(events: eventDays, due: openDue.compactMap(\.self), days: week)
            if tally.contains(where: { $0.total > 0 }) {
                heading(section.title, action: "Calendar") { workspace.go(.calendar) }
                card { HomeWeekChart(tally: tally, days: week, bars: options.bars) }
            }
        case .balance:
            let balance = HomeBalance(due: openDue, today: today, weekEnd: TaskDate.day(today, plus: 6))
            if balance.open > 0 {
                heading(section.title, action: "All tasks") { workspace.showOpenTasks() }
                card { HomeBalanceChart(balance: balance, bars: options.bars) }
            }
        case .pages:
            if !activity.counts(options.metric).isEmpty {
                ShellHeading(options.metric.title)
                card { HomePagesChart(activity: activity, metric: options.metric, bars: options.bars, today: .now) }
            }
        case .daily:
            dailySection(section)
        case .brief:
            let contents = self.contents
            ShellHeading(section.title)
            card {
                ForEach([today, TaskDate.day(today, plus: 1)], id: \.self) { day in
                    let items = contents.items(on: day)
                    dayTitle(day)
                    if items.isEmpty {
                        Text("Nothing planned").font(.subheadline).foregroundStyle(.secondary).padding(.vertical, 8)
                    } else {
                        preview(items, limit: options.limit, key: "brief.\(day)")
                    }
                }
            }
        case .rhythm:
            rhythmSection(section, options: options)
        case .focus:
            let items = overdue(before: today).map(DayItem.task) + contents.items(on: today)
            heading(section.title, action: "Calendar") { workspace.go(.calendar) }
            card {
                if items.isEmpty { Text("Nothing scheduled or due today.").foregroundStyle(.secondary).padding(.vertical, 12) }
                else { preview(items, limit: options.limit, key: section.id) }
            }
        case .outlook:
            outlookSection(section, options: options)
        case .board:
            let contents = self.contents
            heading(section.title, action: "Calendar") { workspace.go(.calendar) }
            card {
                ForEach(week, id: \.self) { day in
                    let items = contents.items(on: day)
                    if day != week.first { Divider() }
                    dayTitle(day)
                    if items.isEmpty {
                        Text("Free").font(.subheadline).foregroundStyle(.tertiary).padding(.vertical, 6)
                    } else {
                        preview(items, limit: options.limit, key: "board.\(day)")
                    }
                }
            }
        }
    }

    @ViewBuilder private func todaySection(_ section: HomeSection, options: HomeOptions) -> some View {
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
                        preview(late.map(DayItem.task), limit: options.limit, key: "overdue")
                        if !items.isEmpty { Divider() }
                    }
                    preview(items, limit: options.limit, key: section.id)
                }
            }
        }
    }

    @ViewBuilder private func activitySection(_ section: HomeSection) -> some View {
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
    }

    @ViewBuilder private func onThisDaySection(_ section: HomeSection) -> some View {
        let today = self.today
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

    @ViewBuilder private func dailySection(_ section: HomeSection) -> some View {
        let note = agenda.notes[today]
        let yesterday = agenda.notes[TaskDate.day(today, plus: -1)].flatMap { workspace.page($0) }
        ShellHeading(section.title)
        card {
            Button {
                Feedback.selection()
                workspace.today()
            } label: {
                action("Today’s note", subtitle: note == nil ? "Create today’s note" : "Open your daily journal", icon: "calendar")
            }
            .accessibilityIdentifier("home.today")
            if let yesterday {
                Divider()
                ShellPageLink(page: yesterday, prefix: "home.yesterday", detail: String(localized: "Yesterday"))
            }
        }
    }

    @ViewBuilder private func rhythmSection(_ section: HomeSection, options: HomeOptions) -> some View {
        let unread = workspace.assistantSession.edits.unread
        let latest = changes.first
        heading(section.title, action: "Inbox") { workspace.go(.inbox) }
        card {
            Button { workspace.go(.inbox) } label: {
                VStack(alignment: .leading, spacing: 2) {
                    Text(unread == 0 ? String(localized: "Nothing new to review") : String(localized: "\(unread) changes to review"))
                        .fontWeight(.medium).foregroundStyle(unread > 0 ? AnyShapeStyle(.tint) : AnyShapeStyle(.primary))
                    Text(verbatim: latest.map { "\($0.pageTitle) · \($0.writer)" } ?? String(localized: "No recent changes"))
                        .font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                }
                .padding(.vertical, 8).frame(maxWidth: .infinity, minHeight: 46, alignment: .leading).contentShape(Rectangle())
            }
            Divider()
            HomeRhythmChart(activity: activity, metric: options.metric, bars: options.bars, today: today)
        }
    }

    @ViewBuilder private func outlookSection(_ section: HomeSection, options: HomeOptions) -> some View {
        let contents = self.contents
        let days = week
        heading(section.title, action: "Calendar") { workspace.go(.calendar) }
        card {
            HStack(spacing: 4) {
                ForEach(days, id: \.self) { day in
                    let count = contents.items(on: day).count
                    Button { workspace.go(.calendar) } label: {
                        VStack(spacing: 3) {
                            Text(verbatim: TaskDate.date(day)?.formatted(.dateTime.weekday(.narrow)) ?? "")
                                .font(.caption2).foregroundStyle(.secondary)
                            Text(verbatim: TaskDate.date(day)?.formatted(.dateTime.day()) ?? "").font(.subheadline.weight(.semibold))
                            Text(count, format: .number).font(.caption2).monospacedDigit()
                                .foregroundStyle(count == 0 ? AnyShapeStyle(.tertiary) : AnyShapeStyle(.tint))
                        }
                        .frame(maxWidth: .infinity, minHeight: 52).contentShape(Rectangle())
                    }
                    .accessibilityLabel(Text(verbatim: "\(TaskDate.label(day: day, time: nil)): \(count)"))
                }
            }
            .padding(.vertical, 8)
            let ahead = days.dropFirst().flatMap { contents.items(on: $0) }
            if !ahead.isEmpty {
                Divider()
                preview(ahead, limit: options.limit, key: section.id)
            }
        }
    }

    private func dayTitle(_ day: String) -> some View {
        Text(TaskDate.relative(day, today: today))
            .font(.caption.weight(.semibold)).foregroundStyle(.secondary)
            .padding(.top, 10).padding(.bottom, 2)
    }

    /// The first `limit` items of the days, by day.
    private func firstItems(_ all: [(day: String, items: [DayItem])], limit: Int) -> [(day: String, items: [DayItem])] {
        var left = limit
        return all.compactMap { entry in
            guard left > 0 else { return nil }
            let items = Array(entry.items.prefix(left))
            left -= items.count
            return (entry.day, items)
        }
    }

    /// Days of what is ahead, up to `limit` items in all.
    @ViewBuilder private func dayList(_ days: [String], contents: DayContents, limit: Int, key: String) -> some View {
        let all = days.map { (day: $0, items: contents.items(on: $0)) }
        let total = all.reduce(0) { $0 + $1.items.count }
        let rows = firstItems(all, limit: expanded.contains(key) ? total : limit)
        ForEach(rows, id: \.day) { entry in
            if entry.day != rows.first?.day { Divider() }
            dayTitle(entry.day)
            ForEach(entry.items) { item in
                DayItemRow(item: item, sheet: $sheet)
                if item.id != entry.items.last?.id { Divider() }
            }
        }
        if total > limit { more(total - limit, key: key) }
    }

    @ViewBuilder private func preview(_ items: [DayItem], limit: Int, key: String) -> some View {
        let shown = Array(items.prefix(expanded.contains(key) ? items.count : limit))
        ForEach(shown) { item in
            DayItemRow(item: item, sheet: $sheet)
            if item.id != shown.last?.id || items.count > limit { Divider() }
        }
        if items.count > limit { more(items.count - limit, key: key) }
    }

    private func more(_ hidden: Int, key: String) -> some View {
        Button {
            expanded.formSymmetricDifference([key])
        } label: {
            Group {
                if expanded.contains(key) { Text("Show less") }
                else { Text("\(hidden) more") }
            }
            .font(.subheadline.weight(.medium)).foregroundStyle(.tint).frame(minHeight: 44)
        }
    }

    private func card<Content: View>(@ViewBuilder _ content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 0) { content() }
            .frame(maxWidth: .infinity, alignment: .leading)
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

    private func action(_ title: LocalizedStringKey, subtitle: LocalizedStringKey, icon: String) -> some View {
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
        Text(title).font(.headline).foregroundStyle(Color.basaInk)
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
