import SwiftUI

// New in Basa: the views of the page actions. The Undo toast after a page went to the Trash,
// the Move To… sheet, the alert for a refused action, and the menus of a page: the sidebar row's context menu
// and the toolbar's ⋯ menu. `PageActions` does the work; these only call it.
//
// Accessibility identifiers: `toast.trash` (the toast), `toast.undo`, `move.sheet`, `move.search`, `move.topLevel`,
// `move.row.<pageID>`, `move.error`, `move.cancel`, `toolbar.favorite` and `toolbar.pageMenu` (MainWindow).

extension View {
    /// Draws the toast over the bottom of the window, presents the Move To… sheet and the alert of a failed action.
    func pageActions(_ actions: PageActions) -> some View {
        modifier(PageActionsPresentation(actions: actions))
    }
}

private struct PageActionsPresentation: ViewModifier {
    @Bindable var actions: PageActions

    func body(content: Content) -> some View {
        content
            .overlay(alignment: .bottom) {
                if let toast = actions.toast {
                    TrashToastView(toast: toast, onUndo: actions.undoTrash, onDismiss: { actions.dismissToast(toast.id) })
                        .padding(.bottom, 24)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                        .id(toast.id)
                } else if let notice = actions.templateNotice {
                    TemplateNoticeView(notice: notice, onOpen: actions.openTemplates, onDismiss: { actions.dismissNotice(notice.id) })
                        .padding(.bottom, 24)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                        .id(notice.id)
                }
            }
            .animation(.snappy(duration: 0.25), value: actions.toast)
            .animation(.snappy(duration: 0.25), value: actions.templateNotice)
            .sheet(item: $actions.moveRequest) { request in
                MovePageSheet(actions: actions, request: request)
            }
            .sheet(item: $actions.historyRequest) { request in
                VersionHistorySheet(store: actions.store, request: request)
            }
            .alert("The action could not be completed", isPresented: Binding(
                get: { actions.failure != nil },
                set: { if !$0 { actions.failure = nil } }
            )) {
                Button("OK", role: .cancel) { actions.failure = nil }
            } message: {
                Text(actions.failure ?? "")
            }
    }
}

// MARK: - Undo toast

/// “Title” moved to Trash, with Undo.
private struct TrashToastView: View {
    var toast: TrashToast
    var onUndo: () -> Void
    var onDismiss: () -> Void

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: "trash")
                .foregroundStyle(.secondary)
            Text("“\(toast.title)” moved to Trash")
                .lineLimit(1)
                .truncationMode(.middle)
            Button("Undo", action: onUndo)
                .buttonStyle(.plain)
                .fontWeight(.semibold)
                .foregroundStyle(.tint)
                .accessibilityIdentifier("toast.undo")
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(.secondary)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Dismiss")
        }
        .font(.system(size: 13))
        .padding(.horizontal, 16)
        .frame(height: 38)
        .frame(maxWidth: 520)
        .background(.regularMaterial, in: Capsule())
        .overlay(Capsule().strokeBorder(.separator))
        .shadow(color: .black.opacity(0.18), radius: 10, y: 3)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("“\(toast.title)” moved to Trash")
        .accessibilityIdentifier("toast.trash")
    }
}

/// “Title” saved as a template, with a way to the gallery.
private struct TemplateNoticeView: View {
    var notice: TemplateNotice
    var onOpen: () -> Void
    var onDismiss: () -> Void

    var body: some View {
        HStack(spacing: 14) {
            Image(systemName: Route.templates.systemImage)
                .foregroundStyle(.secondary)
            Text("“\(notice.title)” saved as a template")
                .lineLimit(1)
                .truncationMode(.middle)
            Button("Open Templates", action: onOpen)
                .buttonStyle(.plain)
                .fontWeight(.semibold)
                .foregroundStyle(.tint)
                .accessibilityIdentifier("notice.openTemplates")
            Button(action: onDismiss) {
                Image(systemName: "xmark")
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(.secondary)
            }
            .buttonStyle(.plain)
            .accessibilityLabel("Dismiss")
        }
        .font(.system(size: 13))
        .padding(.horizontal, 16)
        .frame(height: 38)
        .frame(maxWidth: 520)
        .background(.regularMaterial, in: Capsule())
        .overlay(Capsule().strokeBorder(.separator))
        .shadow(color: .black.opacity(0.18), radius: 10, y: 3)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("“\(notice.title)” saved as a template")
        .accessibilityIdentifier("notice.template")
    }
}

// MARK: - Move To…

/// A searchable list of the pages the page can move under, with a "Top level" row. The core refuses a database, or a row of
/// one, and the sheet shows its message and stays open.
private struct MovePageSheet: View {
    var actions: PageActions
    var request: MoveRequest

    @State private var query = ""
    @State private var errorMessage: String?
    @State private var moving = false
    @FocusState private var searchFocused: Bool

    private var tree: PageTree { actions.sidebar.tree }

    var body: some View {
        let candidates = MoveTargets.candidates(in: tree, moving: request.pageID, query: query)
        let searching = !query.trimmingCharacters(in: .whitespaces).isEmpty
        VStack(alignment: .leading, spacing: 10) {
            Text("Move “\(request.title)” to…")
                .font(.headline)
                .lineLimit(1)
                .truncationMode(.middle)
            TextField("Search pages", text: $query)
                .textFieldStyle(.roundedBorder)
                .focused($searchFocused)
                .accessibilityIdentifier("move.search")
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 1) {
                    if MoveTargets.offersTopLevel(query: query) {
                        MoveRow(icon: nil, systemImage: "tray.full", title: String(localized: "Top level"), detail: nil, indent: 0) {
                            perform(parent: nil)
                        }
                        .accessibilityIdentifier("move.topLevel")
                    }
                    ForEach(searching ? Array(candidates.prefix(200)) : candidates) { node in
                        MoveRow(
                            icon: node.icon,
                            systemImage: Self.symbol(for: node.kind),
                            title: actions.sidebar.displayTitle(of: node),
                            detail: searching ? parentTitle(of: node) : nil,
                            indent: searching ? 0 : node.depth
                        ) {
                            perform(parent: node.id)
                        }
                        .accessibilityIdentifier("move.row.\(node.id)")
                    }
                }
            }
            .frame(maxHeight: .infinity)
            .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 8))
            if let errorMessage {
                Text(errorMessage)
                    .font(.callout)
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("move.error")
            }
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { actions.moveRequest = nil }
                    .keyboardShortcut(.cancelAction)
                    .accessibilityIdentifier("move.cancel")
            }
        }
        .padding(16)
        .frame(width: 440, height: 480)
        .disabled(moving)
        .onAppear { searchFocused = true }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("move.sheet")
    }

    private func perform(parent: PageID?) {
        moving = true
        errorMessage = nil
        Task {
            do {
                try await actions.move(request.pageID, to: parent)
                actions.moveRequest = nil
            } catch {
                errorMessage = PageActions.message(for: error)
                moving = false
            }
        }
    }

    private func parentTitle(of node: PageNode) -> String? {
        node.parentID.flatMap { actions.sidebar.displayTitle(of: $0) }
    }

    private static func symbol(for kind: PageKind) -> String {
        switch kind {
        case .journal: "calendar"
        case .database: "tablecells"
        case .page, .templates, .canvas: "doc.text"
        }
    }
}

private struct MoveRow: View {
    var icon: String?
    var systemImage: String
    var title: String
    var detail: String?
    var indent: Int
    var action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 6) {
                Color.clear.frame(width: CGFloat(indent) * 14, height: 1)
                Group {
                    if let icon = PageIcon.own(icon) { Text(icon) } else { Image(systemName: systemImage).foregroundStyle(.secondary) }
                }
                .frame(width: 18)
                Text(title).lineLimit(1)
                if let detail {
                    Text(detail).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .frame(height: 28)
            .contentShape(Rectangle())
        }
        .hoverRowButton()
    }
}

// MARK: - Menus

/// The context menu of a page's row in the sidebar.
struct PageRowMenu: View {
    var actions: PageActions
    var pageID: PageID
    /// The section the row is in; Rename edits the title in that row.
    var site: SidebarSite
    /// Creates a subpage of the page.
    var onNewSubpage: () -> Void

    var body: some View {
        // the iPhone shows one tab
        #if os(macOS)
        Button("Open in New Tab") { actions.openInNewTab(pageID) }
        #endif
        Button("Rename") { actions.beginRename(pageID, in: site) }
        Button("Change Icon…") { actions.changeIcon(of: pageID) }
        Button(actions.isFavorite(pageID) ? "Remove from Favorites" : "Add to Favorites") { actions.toggleFavorite(pageID) }
        Button(actions.hidesTasks(pageID) ? "Show Tasks in Tasks" : "Hide Tasks from Tasks") { actions.toggleTasks(pageID) }
            .disabled(!actions.canToggleTasks(pageID))
        Divider()
        Button("New Subpage", action: onNewSubpage)
        Button("Duplicate") { actions.duplicate(pageID) }
        Button("Move To…") { actions.requestMove(pageID) }
        Button("Save as Template") { actions.saveAsTemplate(pageID) }
        Button("Copy Link") { actions.copyLink(pageID) }
        if actions.fileURL(of: pageID) != nil {
            Button("Version History…") { actions.requestHistory(pageID) }
            #if os(macOS)
            Button("Reveal in Finder") { actions.revealInFinder(pageID) }
            #endif
        }
        Divider()
        Button("Move to Trash", role: .destructive) { Task { await actions.trash(pageID) } }
    }
}

/// The ⋯ menu of the toolbar for the shown page. Backlinks (with their count) and the graph are here
/// and no longer in the toolbar.
///
/// On the Mac the items that have a shortcut in `AppShortcut` show it, taken from the same table as the menu bar. SwiftUI
/// has no way to show a shortcut without also answering it, so these items answer it too, and each does exactly what the
/// menu bar item of that shortcut does for the shown page (the menu exists only while a page is shown): `onBacklinks`
/// toggles, and `onGraph` is `toggleGraph`, which on a page is Go ▸ Graph. Move to Trash and Duplicate have no app
/// shortcut and show none.
///
/// Accessibility identifiers: `toolbar.pageMenu`, `toolbar.pageMenu.backlinks`, `toolbar.pageMenu.graph`.
struct PageToolbarMenu: View {
    var actions: PageActions
    var pageID: PageID
    var backlinkCount: Int
    /// Opens the backlinks popover, which the caller anchors on this menu; on the Mac it toggles it, as the shortcut does.
    var onBacklinks: () -> Void
    var onGraph: () -> Void

    var body: some View {
        Menu {
            Button(actions.isFavorite(pageID) ? "Remove from Favorites" : "Add to Favorites") { actions.toggleFavorite(pageID) }
            Button(actions.hidesTasks(pageID) ? "Show Tasks in Tasks" : "Hide Tasks from Tasks") { actions.toggleTasks(pageID) }
                .disabled(!actions.canToggleTasks(pageID))
            Button("Change Icon…") { actions.changeIcon(of: pageID) }
            Button("Duplicate") { actions.duplicate(pageID) }
            Button("Move To…") { actions.requestMove(pageID) }
            Button("Save as Template") { actions.saveAsTemplate(pageID) }
                .accessibilityIdentifier("toolbar.pageMenu.saveAsTemplate")
            Divider()
            Button("Backlinks (\(backlinkCount))…", action: onBacklinks)
                #if os(macOS)
                .appShortcut(.toggleBacklinks)
                #endif
                .accessibilityIdentifier("toolbar.pageMenu.backlinks")
            // the graph is a Mac view
            #if os(macOS)
            Button("Show in Graph", action: onGraph)
                .appShortcut(.graph)
                .accessibilityIdentifier("toolbar.pageMenu.graph")
            #endif
            Divider()
            Button("Copy Link") { actions.copyLink(pageID) }
            Button("Copy as Markdown") { actions.copyAsMarkdown(pageID) }
            #if os(macOS)
            Menu("Export") {
                Button("Markdown…") { actions.exportMarkdown(pageID) }
                Button("PDF…") { actions.exportPDF(pageID) }
            }
            #endif
            if actions.fileURL(of: pageID) != nil {
                Button("Version History…") { actions.requestHistory(pageID) }
                    #if os(macOS)
                    .appShortcut(.versionHistory)
                    #endif
                #if os(macOS)
                Button("Reveal in Finder") { actions.revealInFinder(pageID) }
                #endif
            }
            Divider()
            Button("Move to Trash", role: .destructive) { Task { await actions.trash(pageID) } }
        } label: {
            Image(systemName: "ellipsis")
        }
        .menuStyle(.button)
        .toolbarIconButton()
        .menuIndicator(.hidden)
        .fixedSize()
        .help("Page actions")
        .accessibilityLabel("Page Menu")
        .accessibilityIdentifier("toolbar.pageMenu")
    }
}

/// The star in the toolbar: filled in the accent while the shown page is a favorite; it toggles.
struct FavoriteToolbarButton: View {
    var actions: PageActions
    var pageID: PageID

    var body: some View {
        let favorite = actions.isFavorite(pageID)
        Button {
            actions.toggleFavorite(pageID)
        } label: {
            Image(systemName: favorite ? "star.fill" : "star")
                .foregroundStyle(favorite ? AnyShapeStyle(.tint) : AnyShapeStyle(.secondary))
        }
        .toolbarIconButton()
        .help(favorite ? "Remove from Favorites" : "Add to Favorites")
        .accessibilityLabel(favorite ? "Remove from Favorites" : "Add to Favorites")
        .accessibilityIdentifier("toolbar.favorite")
    }
}

/// A flat icon button of the toolbar row: a 26 pt square that shows the row fill on hover and dims while disabled. Use it through
/// `toolbarIconButton`.
struct ToolbarIconButtonStyle: ButtonStyle {
    var isFocused = false

    func makeBody(configuration: Configuration) -> some View {
        FlatIcon(configuration: configuration, isFocused: isFocused)
    }

    private struct FlatIcon: View {
        let configuration: ButtonStyleConfiguration
        let isFocused: Bool
        @Environment(\.isEnabled) private var isEnabled
        @Environment(\.vaultAccent) private var accent
        @State private var hovered = false

        var body: some View {
            configuration.label
                .font(.system(size: 13, weight: .medium))
                .frame(width: 26, height: 26)
                .background(rowBackground(isSelected: false, hovered: hovered && isEnabled, pressed: configuration.isPressed, accent: accent))
                .focusRing(isFocused)
                .contentShape(Rectangle())
                .opacity(isEnabled ? 1 : 0.35)
                .onHover { hovered = $0 }
        }
    }
}
