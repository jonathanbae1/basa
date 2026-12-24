import SwiftUI

// Page IDs cannot contain a colon. A run card selects an exact writer and inclusive time window instead.
enum AgentRun {
    static func route(agent: String, start: Double, finish: Double) -> String {
        "run:\(start):\(finish):\(agent)"
    }

    static func scope(_ route: String) -> (agent: String, start: Double, finish: Double)? {
        let fields = route.split(separator: ":", maxSplits: 3)
        guard fields.count == 4, fields[0] == "run", let start = Double(fields[1]), let finish = Double(fields[2]) else { return nil }
        return (String(fields[3]), start, finish)
    }
}

private extension FfiAgentChange {
    var entryKey: String { "\(pageId)@\(newRevision ?? "removed-\(tMs)")" }
    var pageTitle: String { title.isEmpty ? path : title }
    var action: String {
        if newRevision == nil { return "Removed" }
        if oldRevision == nil { return "Created" }
        return kind == "merged" ? "Merged" : "Edited"
    }
}

struct ReviewItem: Identifiable {
    let change: FfiAgentChange
    let state: FfiInboxState
    var id: String { change.entryKey }
    var needsReview: Bool { state == .unread && change.newRevision != nil }
}

struct ReviewFeed {
    let items: [ReviewItem]

    init(_ vault: VaultHandle, route: String?) throws {
        let states = Dictionary(uniqueKeysWithValues: try vault.inboxState().map { ($0.key, $0.state) })
        let run = route.flatMap(AgentRun.scope)
        let page = run == nil ? route?.split(separator: ":", maxSplits: 1) : nil
        let filter = page?.first.flatMap { ReviewFilter(rawValue: String($0)) }
        let pageID = page?.last.map(String.init)
        var seen = Set<String>()
        items = try vault.agentChanges(sinceMs: 0).compactMap { change in
            if let run {
                guard change.writer == run.agent, Double(change.tMs) >= run.start, Double(change.tMs) <= run.finish else { return nil }
            } else if let pageID, change.pageId != pageID { return nil }
            guard seen.insert(change.entryKey).inserted else { return nil }
            let item = ReviewItem(change: change, state: states[change.entryKey] ?? .unread)
            return filter?.includes(item) == false ? nil : item
        }
    }
}

struct InboxView: View {
    var body: some View { ReviewList(route: nil) }
}

struct RunView: View {
    let runID: String
    var body: some View { ReviewList(route: runID).id(runID) }
}

enum ReviewFilter: String, CaseIterable {
    case all = "All", unread = "Unread", cleared = "Cleared"

    func pageRoute(_ pageID: String) -> String { "\(rawValue):\(pageID)" }

    func includes(_ item: ReviewItem) -> Bool {
        switch self {
        case .all: item.state != .cleared
        case .unread: item.needsReview
        case .cleared: item.state == .cleared
        }
    }
}

private struct ReviewList: View {
    let route: String?
    @Environment(Workspace.self) private var workspace
    @State private var feed: ReviewFeed?
    @State private var filter = ReviewFilter.all
    @State private var selected: ReviewItem?
    @State private var busy = false
    @State private var failure: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var localGeneration: UInt64 = 0

    var body: some View {
        let items = route == nil ? feed?.items.filter(filter.includes) ?? [] : feed?.items ?? []
        let unread = items.compactMap { $0.needsReview ? $0.id : nil }
        let run = route.flatMap(AgentRun.scope)
        let pageRoute = route != nil && run == nil
        let scope = pageRoute ? route?.split(separator: ":", maxSplits: 1) : nil
        let activeFilter = scope?.first.flatMap { ReviewFilter(rawValue: String($0)) } ?? filter
        CanvasList(rows: .clear) {
            if route != nil {
                if let run {
                    Text(run.agent).font(.title2.bold()).accessibilityAddTraits(.isHeader).listRowSeparator(.hidden)
                } else if let id = scope?.last.map(String.init) {
                    let page = workspace.pages.first { $0.id == id }
                    HStack {
                        Text(items.first?.change.pageTitle ?? page?.title ?? "Page unavailable")
                            .font(.title2.bold()).accessibilityAddTraits(.isHeader)
                        Spacer()
                        if page != nil {
                            Button { workspace.open(id) } label: {
                                Label("Open page", systemImage: "arrow.up.right.square")
                                    .labelStyle(.iconOnly).frame(width: 44, height: 44).contentShape(Rectangle())
                            }.buttonStyle(.borderless)
                        }
                    }.listRowSeparator(.hidden)
                }
            } else {
                Picker("Inbox", selection: $filter) {
                    ForEach(ReviewFilter.allCases, id: \.self) { Text($0.rawValue).tag($0) }
                }.pickerStyle(.segmented).listRowSeparator(.hidden)
            }
            if let failure {
                ContentUnavailableView {
                    Label("Couldn’t load changes", systemImage: "tray")
                } description: { Text(failure) } actions: {
                    Button("Reload changes") { localGeneration &+= 1 }
                }.listRowSeparator(.hidden)
            } else if feed == nil {
                DelayedActivityMark(.waiting, label: "Loading changes…").frame(maxWidth: .infinity).padding().listRowSeparator(.hidden)
            } else if items.isEmpty {
                ArtworkUnavailableView(activeFilter == .unread ? "All caught up" : activeFilter == .cleared ? "No cleared changes" : "No recent changes",
                    systemImage: "tray", description: route == nil && filter == .all ? Text("Agent changes from the last seven days appear here.") : nil)
                    .listRowSeparator(.hidden)
            } else {
                if route == nil || unread.count > 1 {
                    HStack {
                        if route == nil { Text("Last 7 days").foregroundStyle(.secondary) }
                        Spacer()
                        if busy { ProgressView() }
                        else if unread.count > 1 {
                            Button { mark(unread, .read) } label: {
                                Text("Keep all (\(unread.count))")
                                    .fontWeight(.medium).frame(minHeight: 44).contentShape(Rectangle())
                            }.buttonStyle(.borderless)
                        }
                    }.font(.subheadline).listRowSeparator(.hidden)
                }
                if route == nil { groups(items) }
                else {
                    ForEach(items) { item in
                        Button { selected = item } label: {
                            row(item, title: pageRoute ? "\(item.change.action) by \(item.change.writer)" : item.change.pageTitle,
                                detail: pageRoute ? nil : item.change.action, unread: item.needsReview)
                        }
                        .buttonStyle(.plain).disabled(busy)
                        .contextMenu { reviewActions(item) }
                        .swipeActions(allowsFullSwipe: false) { reviewActions(item) }
                    }
                }
            }
        }
        .listStyle(.plain)
        .task(id: [workspace.generation, workspace.sync.inboxGeneration, localGeneration]) {
            failure = nil
            do {
                let next = try await workspace.perform { try ReviewFeed($0, route: route) }
                guard !Task.isCancelled else { return }
                withAnimation(reduceMotion || feed == nil ? nil : .snappy(duration: 0.22)) { feed = next }
            } catch { if !Task.isCancelled { feed = nil; failure = error.localizedDescription } }
        }
        .refreshable { await workspace.sync.synchronize(); localGeneration &+= 1 }
        .sheet(item: $selected) { item in
            ChangeReader(item: item) { localGeneration &+= 1 }
        }
    }

    private func groups(_ items: [ReviewItem]) -> some View {
        let groups = Dictionary(grouping: items, by: { $0.change.pageId })
        var seen = Set<String>()
        let first = items.filter { seen.insert($0.change.pageId).inserted }
        return ForEach(first) { item in
            let group = groups[item.change.pageId] ?? []
            let keys = group.compactMap { $0.needsReview ? $0.id : nil }
            Button {
                if group.count == 1 { selected = item }
                else { workspace.go(.run(filter.pageRoute(item.change.pageId))) }
            } label: {
                row(item, title: item.change.pageTitle,
                    detail: group.count == 1 ? "\(item.change.action) by \(item.change.writer)" : "\(group.count) changes",
                    unread: !keys.isEmpty)
            }.buttonStyle(.plain).disabled(busy)
            .contextMenu {
                groupActions(item, count: group.count, unread: keys)
                if workspace.pages.contains(where: { $0.id == item.change.pageId }) {
                    Button("Open page", systemImage: "doc.text") { workspace.open(item.change.pageId) }
                }
            }
            .swipeActions(allowsFullSwipe: false) {
                groupActions(item, count: group.count, unread: keys)
            }
        }
    }

    private func row(_ item: ReviewItem, title: String, detail: String?, unread: Bool) -> some View {
        HStack(spacing: 12) {
            Circle().fill(unread ? Color.basaAccent : Color.clear).frame(width: 8, height: 8)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).fontWeight(unread ? .semibold : .regular).lineLimit(3)
                if let detail { Text(detail).font(.subheadline).foregroundStyle(.secondary) }
                Text(libraryDate(item.change.tMs)).font(.subheadline).foregroundStyle(.secondary)
                if item.state == .cleared, route.flatMap(AgentRun.scope) != nil {
                    Text("Cleared").font(.caption).foregroundStyle(.secondary)
                }
            }
            Spacer()
            Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
        }.frame(minHeight: 60).contentShape(Rectangle()).accessibilityValue(unread ? "Unread" : "")
    }

    @ViewBuilder private func groupActions(_ item: ReviewItem, count: Int, unread: [String]) -> some View {
        if count == 1 {
            reviewActions(item)
        } else if !unread.isEmpty {
            Button(unread.count == 1 ? "Keep" : "Keep all (\(unread.count))", systemImage: "checkmark") {
                mark(unread, .read)
            }.tint(.green)
        }
    }

    @ViewBuilder private func reviewActions(_ item: ReviewItem) -> some View {
        if item.change.newRevision != nil && !busy {
            if item.state != .cleared {
                Button("Clear", systemImage: "archivebox") { mark([item.id], .cleared) }.tint(.orange)
            }
            if item.needsReview {
                Button("Keep", systemImage: "checkmark") { mark([item.id], .read) }.tint(.green)
            } else {
                Button("Mark unread", systemImage: "envelope.badge") { mark([item.id], .unread) }.tint(.blue)
            }
        }
    }

    private func mark(_ keys: [String], _ state: FfiInboxState) {
        guard !busy else { return }
        busy = true
        Task {
            do {
                try await workspace.perform { try $0.inboxMark(keys: keys, state: state) }
                Feedback.selection()
                localGeneration &+= 1
                busy = false
                await workspace.sync.synchronize()
            } catch { busy = false; workspace.report(error) }
        }
    }
}

private struct ChangeReader: View {
    let item: ReviewItem
    let didReview: () -> Void
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var confirm = false
    @State private var busy = false
    @State private var failure: String?
    @State private var reverted = false
    @State private var loaded = false
    @Environment(\.dynamicTypeSize) private var typeSize
    private var change: FfiAgentChange { item.change }

    var body: some View {
        NavigationStack {
            Group {
                if change.newRevision != nil {
                    RevisionDiff(pageID: change.pageId, from: change.oldRevision, to: change.newRevision,
                                 heading: change.pageTitle, detail: "\(change.action) by \(change.writer) · \(libraryDate(change.tMs))",
                                 loaded: $loaded)
                } else {
                    ContentUnavailableView {
                        Label("Page removed", systemImage: "trash")
                    } description: {
                        Text("\(change.path)\nRemoved by \(change.writer) · \(libraryDate(change.tMs))")
                    } actions: {
                        Button("Open Trash") { dismiss(); workspace.go(.trash) }
                    }
                }
            }
            .canvasBackground()
            .navigationTitle("Review change").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Close", systemImage: "xmark") { dismiss() }.disabled(busy) }
                let available = workspace.pages.contains { $0.id == change.pageId }
                if change.newRevision != nil || available {
                    ToolbarItem(placement: .primaryAction) {
                        Menu("More", systemImage: "ellipsis") {
                            if available {
                                Button("Open page", systemImage: "doc.text") { dismiss(); workspace.open(change.pageId) }
                                Button("Page history", systemImage: "clock") { dismiss(); workspace.go(.history(change.pageId)) }
                            } else { Button("Open Trash", systemImage: "trash") { dismiss(); workspace.go(.trash) } }
                            if change.newRevision != nil {
                                if !item.needsReview {
                                    Button("Mark unread", systemImage: "envelope.badge") { review(.unread) }
                                }
                                if item.state != .cleared {
                                    Button("Clear from Inbox", systemImage: "archivebox") { review(.cleared) }
                                }
                            }
                        }.disabled(busy)
                    }
                }
            }
            .safeAreaBar(edge: .bottom) {
                let canRevert = change.newRevision != nil && change.oldRevision != nil && !reverted
                if item.needsReview || canRevert || busy {
                    let layout = typeSize.isAccessibilitySize ? AnyLayout(VStackLayout()) : AnyLayout(HStackLayout())
                    layout {
                        if canRevert {
                            Button("Revert", role: .destructive) { confirm = true }
                                .buttonStyle(.glass).foregroundStyle(.red).disabled(!loaded)
                        }
                        if !typeSize.isAccessibilitySize { Spacer() }
                        if busy { ProgressView() }
                        if item.needsReview {
                            Button { review(.read) } label: {
                                Text("Keep").foregroundStyle(Color(uiColor: .systemBackground))
                            }.buttonStyle(.glassProminent)
                        }
                    }.controlSize(.large).disabled(busy).padding(.horizontal).padding(.vertical, 8)
                }
            }
            .confirmationDialog("Revert this change?", isPresented: $confirm, titleVisibility: .visible) {
                Button("Revert change", role: .destructive) { review(.read, revert: true) }
            } message: { Text("Later edits stay. If they overlap this change, nothing will be reverted.") }
            .alert(reverted ? "Reverted, but couldn’t update Inbox" : "Couldn’t review change", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
        }.interactiveDismissDisabled(busy)
        .presentationDragIndicator(.visible)
    }

    private func review(_ state: FfiInboxState, revert: Bool = false) {
        guard let revision = change.newRevision else { return }
        busy = true
        Task {
            defer { busy = false }
            do {
                if revert {
                    _ = try await workspace.perform { try $0.revertChange(pageId: change.pageId, oldRevision: change.oldRevision, newRevision: revision) }
                    reverted = true
                    Feedback.success()
                    workspace.refresh()
                }
                try await workspace.perform { try $0.inboxMark(keys: [item.id], state: state) }
                if !revert { Feedback.selection() }
                didReview()
                dismiss()
                await workspace.sync.synchronize()
            } catch { failure = error.localizedDescription }
        }
    }
}
