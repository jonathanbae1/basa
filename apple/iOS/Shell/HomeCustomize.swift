import SwiftUI

extension HomeSection {
    var title: String {
        switch self {
        case .recent: String(localized: "Recently opened")
        case .pinned: String(localized: "Favorites")
        case .today: String(localized: "Today")
        case .upcoming: String(localized: "Upcoming")
        case .tasks: String(localized: "Tasks")
        case .activity: String(localized: "Activity")
        case .onThisDay: String(localized: "On this day")
        case .week: String(localized: "Week ahead")
        case .balance: String(localized: "Task balance")
        case .pages: String(localized: "Pages")
        case .daily: String(localized: "Daily note")
        case .brief: String(localized: "Today and tomorrow")
        case .rhythm: String(localized: "Recent changes")
        case .focus: String(localized: "Today’s focus")
        case .outlook: String(localized: "Seven-day outlook")
        case .board: String(localized: "Week board")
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
        case .week: String(localized: "How full each of the next seven days is")
        case .balance: String(localized: "Open tasks by when they are due")
        case .pages: String(localized: "Pages by day, from the dates on this iPhone")
        case .daily: String(localized: "Today’s note and yesterday’s page")
        case .brief: String(localized: "Today and tomorrow at a glance")
        case .rhythm: String(localized: "Inbox and seven days of activity")
        case .focus: String(localized: "Today’s tasks and events")
        case .outlook: String(localized: "The week and what comes next")
        case .board: String(localized: "Events and deadlines by day")
        }
    }
}

extension HomeTemplate {
    var name: String {
        switch self {
        case .notebook: String(localized: "Notebook Canvas")
        case .desk: String(localized: "Day Desk")
        case .horizon: String(localized: "Horizon Matrix")
        }
    }

    var hint: String {
        switch self {
        case .notebook: String(localized: "Daily note and recent work")
        case .desk: String(localized: "Today’s priorities and deadlines")
        case .horizon: String(localized: "Your week, day by day")
        }
    }

    var symbol: String {
        switch self {
        case .notebook: "doc.text"
        case .desk: "checkmark.square"
        case .horizon: "calendar"
        }
    }
}

/// Customize Home: a template, which sections show and in what order, and how each is set up. Shared with every device
/// that syncs the workspace.
struct HomeSections: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    /// The layout as it will be stored.
    @State private var stored: [String] = []
    @State private var saving = false
    /// The settings as this form read them: what a save replaces.
    @State private var base: FfiWorkspaceSettings?
    @State private var failure: String?

    private func read() {
        base = workspace.settings
        stored = workspace.settings.home
    }

    var body: some View {
        let changed = base.map { $0.home != stored } ?? false
        let entries = HomeLayout.resolve(stored)
        NavigationStack {
            CanvasList {
                Section("Home templates") {
                    ForEach(HomeTemplate.allCases) { template in
                        Button {
                            Feedback.selection()
                            stored = template.apply(to: stored)
                        } label: {
                            HStack(spacing: 12) {
                                SettingsIcon(template.symbol)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(verbatim: template.name)
                                    Text(verbatim: template.hint).font(.footnote).foregroundStyle(.secondary)
                                }
                                Spacer(minLength: 4)
                                if HomeTemplate.current(stored) == template {
                                    Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Color.basaAccent)
                                }
                            }.contentShape(Rectangle())
                        }
                        .foregroundStyle(.primary)
                        .accessibilityIdentifier("home.template.\(template.id)")
                    }
                }
                Section {
                    ForEach(entries, id: \.section) { entry in
                        row(entry, in: entries)
                    }
                    .onMove { source, target in
                        var next = entries
                        next.move(fromOffsets: source, toOffset: target)
                        stored = HomeLayout.encode(next, over: stored)
                    }
                } header: { Text("Sections") } footer: {
                    Text(verbatim: workspace.settingsFailure
                         ?? String(localized: "Touch and hold a section to move it. Every device with this workspace uses the same Home."))
                }
                Button("Reset to default") { stored = [] }
            }
            .disabled(saving || workspace.settingsFailure != nil)
            .navigationTitle("Customize Home").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(saving) }
                ToolbarItem(placement: .confirmationAction) { Button("Save", action: save).disabled(saving || !changed) }
            }
            .alert("Couldn’t save Home", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(verbatim: failure ?? "") }
        }
        .interactiveDismissDisabled(saving)
        .holdsArrival(when: saving || changed)
        .onAppear { if base == nil { read() } }
    }

    private func row(_ entry: HomeLayout.Entry, in entries: [HomeLayout.Entry]) -> some View {
        HStack(spacing: 8) {
            Toggle(isOn: Binding(get: { entry.shown }, set: { shown in
                let next = entries.map { HomeLayout.Entry(section: $0.section, shown: $0.section == entry.section ? shown : $0.shown) }
                stored = HomeLayout.encode(next, over: stored)
            })) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: entry.section.title)
                    Text(verbatim: entry.section.summary).font(.footnote).foregroundStyle(.secondary)
                }
            }
            if entry.shown, !entry.section.limits.isEmpty || entry.section.isChart {
                options(entry.section)
            }
        }
    }

    private func options(_ section: HomeSection) -> some View {
        let current = HomeLayout.options(stored, section)
        func set(_ change: (inout HomeOptions) -> Void) {
            var next = current
            change(&next)
            stored = HomeLayout.configure(stored, section, next)
        }
        return Menu {
            if !section.limits.isEmpty {
                Picker("Lines", selection: Binding(get: { current.limit }, set: { value in set { $0.limit = value } })) {
                    ForEach(section.limits, id: \.self) { Text($0, format: .number).tag($0) }
                }
            }
            if section.isChart {
                Toggle("Bars", isOn: Binding(get: { current.bars }, set: { value in set { $0.bars = value } }))
            }
            if section.hasMetric {
                Picker("Count", selection: Binding(get: { current.metric }, set: { value in set { $0.metric = value } })) {
                    ForEach(HomeMetric.allCases) { Text(verbatim: $0.option).tag($0) }
                }
            }
        } label: {
            Image(systemName: "slider.horizontal.3").frame(width: 32, height: 44).contentShape(Rectangle())
        }
        .accessibilityLabel(Text("Options for \(section.title)"))
        .accessibilityIdentifier("home.options.\(section.id)")
    }

    private func save() {
        guard let base else { return }
        var next = base
        next.home = stored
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
