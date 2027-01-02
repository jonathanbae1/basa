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

extension FfiReviewItem: Identifiable {
    var needsReview: Bool { mark == .unread }
    var pageTitle: String { title.isEmpty ? path ?? String(localized: "Untitled") : title }
    var descriptionLine: String {
        if let action { return "\(action.status) · \(action.operation.label)" }
        guard let change, change.newRevision != nil else { return String(localized: "Removed") }
        if change.oldRevision == nil { return String(localized: "Created") }
        return change.kind == "merged" ? String(localized: "Merged") : String(localized: "Edited")
    }
}

enum ReviewFilter: String, CaseIterable {
    case all = "All", unread = "Unread", cleared = "Cleared"

    func pageRoute(_ pageID: String) -> String { "\(rawValue):\(pageID)" }

    func includes(_ item: FfiReviewItem) -> Bool {
        switch self {
        case .all: item.mark != .cleared
        case .unread: item.needsReview
        case .cleared: item.mark == .cleared
        }
    }

    func items(_ rows: [FfiReviewItem], route: String?) -> [FfiReviewItem] {
        guard let route else { return rows.filter(includes) }
        if let run = AgentRun.scope(route) {
            return rows.filter { $0.writer == run.agent && Double($0.tMs) >= run.start && Double($0.tMs) <= run.finish }
        }
        let fields = route.split(separator: ":", maxSplits: 1)
        let filter = fields.first.flatMap { ReviewFilter(rawValue: String($0)) }
        let pageID = fields.last.map(String.init)
        return rows.filter { $0.pageId == pageID && filter?.includes($0) != false }
    }
}

struct InboxView: View {
    var body: some View { ReviewList(route: nil) }
}

struct RunView: View {
    let runID: String
    var body: some View { ReviewList(route: runID).id(runID) }
}

private struct ReviewList: View {
    let route: String?
    @Environment(Workspace.self) private var workspace
    @State private var filter = ReviewFilter.all
    @State private var selected: FfiReviewItem?
    private var feed: AssistantEdits { workspace.assistantSession.edits }

    var body: some View {
        let items = filter.items(feed.rows, route: route)
        let unread = items.filter(\.needsReview).map(\.id)
        CanvasList(rows: .clear) {
            if let route {
                if let run = AgentRun.scope(route) {
                    Text(run.agent).font(.title2.bold()).accessibilityAddTraits(.isHeader).listRowSeparator(.hidden)
                } else if let id = route.split(separator: ":").last.map(String.init) {
                    let page = workspace.pages.first { $0.id == id }
                    HStack {
                        Text(verbatim: items.first?.pageTitle ?? page?.title ?? String(localized: "Page unavailable"))
                            .font(.title2.bold()).accessibilityAddTraits(.isHeader)
                        Spacer()
                        if page != nil {
                            Button("Open page", systemImage: "arrow.up.right.square") { workspace.open(id) }
                                .labelStyle(.iconOnly).frame(width: 44, height: 44).buttonStyle(.borderless)
                        }
                    }.listRowSeparator(.hidden)
                }
            } else {
                Picker("Inbox", selection: $filter) {
                    ForEach(ReviewFilter.allCases, id: \.self) {
                        Text(verbatim: String(localized: String.LocalizationValue($0.rawValue))).tag($0)
                    }
                }.pickerStyle(.segmented).listRowSeparator(.hidden)
            }
            if let cleared = feed.cleared {
                Button("Undo Clear", systemImage: "arrow.uturn.backward") { mark([cleared.id], cleared.previous) }
                    .disabled(feed.updating)
            }
            if let failure = feed.failure {
                ContentUnavailableView { Label("Couldn’t load changes", systemImage: "tray") } description: {
                    Text(failure)
                } actions: { Button("Reload changes") { Task { await feed.load(in: workspace) } } }.listRowSeparator(.hidden)
            } else if !feed.loaded {
                DelayedActivityMark(.waiting, label: "Loading changes…").frame(maxWidth: .infinity).padding().listRowSeparator(.hidden)
            } else if items.isEmpty {
                ArtworkUnavailableView(filter == .unread ? "All caught up" : filter == .cleared ? "No cleared changes" : "No changes",
                                       systemImage: "tray", description: nil).listRowSeparator(.hidden)
            } else {
                if unread.count > 1 {
                    Button("Keep all (\(unread.count))") { mark(unread, .read) }.disabled(feed.updating)
                        .accessibilityHint("Marks changes as read without accepting proposals")
                }
                if route == nil { groups(items) }
                else { ForEach(items) { row($0, group: [$0]) } }
            }
        }
        .listStyle(.plain)
        .refreshable { await workspace.sync.synchronize(); await feed.load(in: workspace) }
        .sheet(item: $selected) { item in
            if item.action != nil {
                NavigationStack { AssistantEditDetail(id: item.id, inInbox: true) }
            } else if let change = item.change { ChangeReader(item: item, change: change) }
        }
    }

    // Page-less tasks and proposals are independent, not one group with a missing page ID.
    private enum GroupKey: Hashable { case page(String), single(FfiReviewId) }
    private func groups(_ items: [FfiReviewItem]) -> some View {
        let groups = Dictionary(grouping: items) { $0.pageId.map(GroupKey.page) ?? .single($0.id) }
        return ForEach(items) { item in
            let group = groups[item.pageId.map(GroupKey.page) ?? .single(item.id)] ?? []
            if group.first?.id == item.id { row(item, group: group) }
        }
    }

    private func row(_ item: FfiReviewItem, group: [FfiReviewItem]) -> some View {
        let unread = group.filter(\.needsReview).map(\.id)
        return Button {
            if group.count > 1, let id = item.pageId { workspace.go(.run(filter.pageRoute(id))) }
            else { selected = item }
        } label: {
            HStack(spacing: 12) {
                Circle().fill(unread.isEmpty ? Color.clear : Color.basaAccent).frame(width: 8, height: 8)
                VStack(alignment: .leading, spacing: 4) {
                    Text(item.pageTitle).fontWeight(unread.isEmpty ? .regular : .semibold).lineLimit(3)
                    Text(group.count == 1 ? "\(item.descriptionLine) by \(item.writer)" : "\(group.count) changes").font(.subheadline).foregroundStyle(.secondary)
                    Text(libraryDate(item.tMs)).font(.subheadline).foregroundStyle(.secondary)
                    if item.mark == .cleared { Text("Cleared").font(.caption).foregroundStyle(.secondary) }
                }
                Spacer()
                Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
            }.frame(minHeight: 60).contentShape(Rectangle()).accessibilityValue(unread.isEmpty ? "" : "Unread")
        }.buttonStyle(.plain).disabled(feed.updating)
        .contextMenu {
            actions(item, count: group.count, unread: unread)
            if let id = item.pageId, workspace.pages.contains(where: { $0.id == id }) {
                Button("Open page", systemImage: "doc.text") { workspace.open(id) }
            }
        }
        .swipeActions(allowsFullSwipe: false) { actions(item, count: group.count, unread: unread) }
    }

    @ViewBuilder private func actions(_ item: FfiReviewItem, count: Int, unread: [FfiReviewId]) -> some View {
        if count == 1 && item.mark != .cleared {
            Button("Clear", systemImage: "archivebox") { mark([item.id], .cleared) }.tint(.orange)
        }
        if !unread.isEmpty {
            Button(unread.count == 1 ? "Keep" : "Keep all (\(unread.count))", systemImage: "checkmark") { mark(unread, .read) }.tint(.green)
        } else if count == 1 {
            Button("Mark unread", systemImage: "envelope.badge") { mark([item.id], .unread) }.tint(.blue)
        }
    }

    private func mark(_ ids: [FfiReviewId], _ state: FfiInboxState) {
        Task {
            do { try await feed.mark(ids, state, in: workspace) }
            catch { workspace.report(error) }
        }
    }
}

private struct ChangeReader: View {
    let item: FfiReviewItem
    let change: FfiAgentChange
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var confirm = false
    @State private var busy = false
    @State private var failure: String?
    @State private var reverted = false
    @State private var loaded = false
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        NavigationStack {
            Group {
                if change.newRevision != nil {
                    RevisionDiff(pageID: change.pageId, from: change.oldRevision, to: change.newRevision,
                                 heading: item.pageTitle,
                                 detail: String(localized: "\(item.descriptionLine) by \(change.writer) · \(libraryDate(change.tMs))"),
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
                ToolbarItem(placement: .primaryAction) {
                    Menu("More", systemImage: "ellipsis") {
                        if workspace.pages.contains(where: { $0.id == change.pageId }) {
                            Button("Open page", systemImage: "doc.text") { dismiss(); workspace.open(change.pageId) }
                            Button("Page history", systemImage: "clock") { dismiss(); workspace.go(.history(change.pageId)) }
                        } else { Button("Open Trash", systemImage: "trash") { dismiss(); workspace.go(.trash) } }
                        if !item.needsReview { Button("Mark unread", systemImage: "envelope.badge") { review(.unread) } }
                        if item.mark != .cleared { Button("Clear from Inbox", systemImage: "archivebox") { review(.cleared) } }
                    }.disabled(busy)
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
                        if item.needsReview { Button("Keep") { review(.read) }.buttonStyle(.glassProminent) }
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
        busy = true
        Task {
            defer { busy = false }
            do {
                if revert, let revision = change.newRevision {
                    try await workspace.flushEditor?()
                    _ = try await workspace.perform { try $0.revertChange(pageId: change.pageId, oldRevision: change.oldRevision, newRevision: revision) }
                    reverted = true
                    Feedback.success()
                    workspace.refresh()
                }
                try await workspace.assistantSession.edits.mark([item.id], state, in: workspace)
                dismiss()
            } catch { failure = assistantMessage(error) }
        }
    }
}
