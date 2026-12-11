import SwiftUI
import Observation

enum TrashAlert: Equatable {
    case delete(TrashedPage, links: Int)
    case empty(count: Int)
    case failure(String)

    var title: String {
        switch self {
        case let .delete(page, _): String(localized: "Delete “\(page.title)” forever?")
        case let .empty(count): String(localized: "Delete \(count) pages forever?")
        case .failure: String(localized: "Trash Action Failed")
        }
    }

    var message: String {
        switch self {
        case let .failure(message): return message
        case let .delete(_, links) where links > 0:
            return String(localized: "This cannot be undone. \(links) pages link to it, and those links will break.")
        default:
            return String(localized: "This cannot be undone.")
        }
    }
}

@MainActor @Observable
final class TrashModel {
    private let store: any VaultStore
    private let commands: PageCommands
    private var listRead = 0
    private var confirmationRead = 0
    private(set) var pages: [TrashedPage] = []
    private(set) var isLoaded = false
    private(set) var alert: TrashAlert?
    private(set) var isWriting = false
    private(set) var readError: String?

    init(store: any VaultStore, commands: PageCommands) {
        (self.commands, self.store) = (commands, store)
    }

    func reload() async {
        do {
            try await readPages()
        } catch {
            if !Task.isCancelled { readError = error.localizedDescription }
        }
    }

    private func readPages() async throws {
        listRead += 1
        let read = listRead
        do {
            let entries = try await store.trash()
            guard read == listRead, !Task.isCancelled else { return }
            pages = entries
            isLoaded = true
            readError = nil
        } catch {
            if read == listRead { throw error }
        }
    }

    func restore(_ page: TrashedPage) async {
        await write { try await commands.restore(page.id) }
    }

    func requestDelete(_ page: TrashedPage) async {
        guard !isWriting else { return }
        confirmationRead += 1
        let read = confirmationRead
        do {
            let sources = try await store.backlinks(of: page.id)
            guard read == confirmationRead, !Task.isCancelled else { return }
            alert = .delete(page, links: sources.count)
        } catch {
            if read == confirmationRead, !Task.isCancelled { alert = .failure(error.localizedDescription) }
        }
    }

    func requestEmpty() {
        guard !isWriting, !pages.isEmpty else { return }
        confirmationRead += 1
        alert = .empty(count: pages.count)
    }

    func dismissAlert() { alert = nil }

    func confirm(_ confirmation: TrashAlert) async {
        switch confirmation {
        case let .delete(page, _): await write { try await commands.deleteForever(page.id) }
        case .empty: await write { try await commands.emptyTrash() }
        case .failure: dismissAlert()
        }
    }

    private func write(_ operation: () async throws -> Void) async {
        guard !isWriting else { return }
        confirmationRead += 1
        isWriting = true
        alert = nil
        defer { isWriting = false }
        var writeError: String?
        do { try await operation() }
        catch { writeError = error.localizedDescription }
        do { try await readPages() }
        catch { if writeError == nil { writeError = error.localizedDescription } }
        if let writeError { alert = .failure(writeError) }
    }

    static func restoreLabel(for page: TrashedPage) -> String {
        page.restoreTo.map { String(localized: "Restores to \($0)") } ?? String(localized: "Restores to the top level")
    }

    static func trashedLabel(for page: TrashedPage, now: Date = Date()) -> String {
        let relative = RelativeDateTimeFormatter().localizedString(for: page.trashedAt, relativeTo: now)
        return String(localized: "Trashed \(relative)")
    }
}

// New in Basa: the Trash screen on the shared header. "Empty Trash…" is the header's icon and asks first; a page's
// Restore and Delete for good appear while the pointer is on its row (a phone has no pointer, so they are always there),
// and Delete for good asks first as well. An empty Trash says so with a short line of what the Trash is for.
//
// Accessibility identifiers: `trash.view`, `trash.header`, `trash.count`, `trash.emptyTrash` (the header's icon),
// `trash.empty` (the empty state), `trash.row.<pageID>`, `trash.restore.<pageID>`, `trash.delete.<pageID>`.

struct TrashView: View {
    let models: ShellModels

    private static var margin: CGFloat { PlatformMetrics.isTouch ? 16 : 28 }

    var body: some View {
        let model = models.trash
        Group {
            if model.readError == nil, !model.isLoaded {
                ScreenSkeleton()
            } else {
                VStack(alignment: .leading, spacing: 0) {
                    ScreenHeader(
                        title: String(localized: "Trash"), systemImage: "trash", count: model.pages.isEmpty ? nil : model.pages.count, identifier: "trash"
                    ) {
                        ScreenIconButton(title: String(localized: "Empty Trash…"), systemImage: "trash.slash", identifier: "trash.emptyTrash") {
                            model.requestEmpty()
                        }
                        .disabled(model.pages.isEmpty || model.isWriting)
                    }
                    .padding(.horizontal, 8)
                    .padding(.bottom, 12)
                    content(model)
                }
                // the rows' fill starts 8 pt left of the header's icon and the rows' text lines up with it, in the column
                // of the placeholder (788 pt)
                .frame(maxWidth: 804, maxHeight: .infinity, alignment: .topLeading)
                .padding(.horizontal, Self.margin - 8)
                .padding(.top, 20)
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("trash.view")
        .task { await model.reload() }
        .alert(model.alert?.title ?? String(localized: "Trash"), isPresented: Binding(
            get: { model.alert != nil }, set: { if !$0 { model.dismissAlert() } }
        ), presenting: model.alert) { alert in
            switch alert {
            case .failure:
                Button("OK", role: .cancel) {}
            case .delete, .empty:
                Button("Cancel", role: .cancel) {}
                Button("Delete Forever", role: .destructive) {
                    Task { await model.confirm(alert) }
                }
            }
        } message: { alert in
            Text(alert.message)
        }
    }

    @ViewBuilder private func content(_ model: TrashModel) -> some View {
        if let message = model.readError {
            CollectionEmptyState(systemImage: "exclamationmark.triangle", message: message)
                .padding(.horizontal, 8)
        } else if model.pages.isEmpty {
            VStack(spacing: 8) {
                Image(systemName: "trash").font(.system(size: 30, weight: .light))
                Text("Trash is empty").font(.system(size: 15, weight: .medium))
                Text("Pages you move to the Trash wait here until you restore them or delete them for good.")
                    .font(.system(size: 12))
                    .multilineTextAlignment(.center)
            }
            .foregroundStyle(.secondary)
            .frame(maxWidth: .infinity)
            .padding(.top, 72)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("trash.empty")
        } else {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    ForEach(model.pages) { page in
                        TrashRow(
                            page: page, isDisabled: model.isWriting,
                            restore: { Task { await model.restore(page) } },
                            delete: { Task { await model.requestDelete(page) } }
                        )
                    }
                }
                .padding(.bottom, 16)
            }
        }
    }
}

/// A trashed page: its icon, its title, when it was trashed and where it returns to. The grey fill under the pointer is
/// the one the sidebar's rows have, and the two actions come in with it.
private struct TrashRow: View {
    let page: TrashedPage
    let isDisabled: Bool
    let restore: () -> Void
    let delete: () -> Void

    private enum Action { case restore, delete }

    @Environment(\.vaultAccent) private var accent
    @State private var hovered = false
    @FocusState private var focus: Action?

    /// The corner of a small bordered button, which the ring around it follows.
    private static let buttonCorner: CGFloat = 8

    private var showsActions: Bool { PlatformMetrics.isTouch || hovered || focus != nil }

    var body: some View {
        Group {
            if PlatformMetrics.isTouch {
                VStack(alignment: .leading, spacing: 8) {
                    caption
                    actions
                }
            } else {
                HStack(spacing: 12) {
                    caption
                    Spacer(minLength: 12)
                    actions
                        .opacity(showsActions ? 1 : 0)
                        .allowsHitTesting(showsActions)
                }
            }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(rowBackground(isSelected: false, hovered: hovered, accent: accent))
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("trash.row.\(page.id)")
    }

    private var caption: some View {
        HStack(alignment: .top, spacing: 10) {
            PageRefIcon(icon: page.icon)
            VStack(alignment: .leading, spacing: 2) {
                Text(page.title.isEmpty ? String(localized: "Untitled") : page.title)
                    .lineLimit(1)
                Text("\(TrashModel.trashedLabel(for: page)) · \(TrashModel.restoreLabel(for: page))")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
        }
    }

    private var actions: some View {
        HStack(spacing: 6) {
            Button(action: restore) { Text("Restore").touchTarget() }
                .focused($focus, equals: .restore)
                .focusEffectDisabled()
                .focusRing(focus == .restore, cornerRadius: Self.buttonCorner)
                .accessibilityLabel("Restore \(page.title)")
                .accessibilityIdentifier("trash.restore.\(page.id)")
            Button(role: .destructive, action: delete) { Text("Delete for good").touchTarget() }
                .focused($focus, equals: .delete)
                .focusEffectDisabled()
                .focusRing(focus == .delete, cornerRadius: Self.buttonCorner)
                .accessibilityLabel("Delete \(page.title) for good")
                .accessibilityIdentifier("trash.delete.\(page.id)")
        }
        .buttonStyle(.bordered)
        .controlSize(PlatformMetrics.isTouch ? .regular : .small)
        .disabled(isDisabled)
    }
}
