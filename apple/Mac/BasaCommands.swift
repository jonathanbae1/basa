import AppKit
import SwiftUI

/// The menu commands of the Mac app: New Page, New Tab, New Vault…, Open Vault… (⇧⌘O), Close Tab, Reopen Closed Tab, File ▸ Export, the
/// sidebar commands, Toggle Backlinks, a Go menu with Back, Forward, the four destinations of the sidebar (Home, Tasks,
/// Inbox, Calendar: ⌃⌘1 to ⌃⌘4), Search, the command palette, Today's Note, Graph, Tags, Templates and Trash (the icons
/// of the sidebar's footer), File ▸ New Database and New Page from Template…, a Page menu for the shown page, and the tab
/// switching commands in the Window menu. Settings (⌘,) comes
/// from the `Settings` scene. A command that needs an open vault is disabled while none is open, and one that acts on a page
/// while none is shown. Move to Trash has no shortcut here: ⌘⌫ is the editor's own (delete to the start of the line), and
/// the sidebar handles it for its selected row.
struct BasaCommands: Commands {
    var state: AppState

    private var hasVault: Bool { state.models != nil }
    /// The page actions of the open vault, `nil` while none is open.
    private var actions: PageActions? { state.models?.actions }
    /// The page the selected tab shows; the page commands act on it.
    private var shownPage: PageID? { hasVault ? state.navigation.selectedID : nil }

    var body: some Commands {
        CommandGroup(replacing: .newItem) {
            Button("New Page") { state.createPage() }
                .appShortcut(.newPage)
                .disabled(!hasVault)
            Button("New Database") { state.createDatabase() }
                .disabled(!hasVault)
            Button("New Page from Template…") { state.navigation.show(.templates) }
                .disabled(!hasVault)
            Button("New Tab") { state.tabs.newTab() }
                .appShortcut(.newTab)
                .disabled(!hasVault)
            Button("New Vault…") { Task { await state.newVault() } }
                .disabled(state.notionImportShown)
            Button("Import from Notion…") { state.notionImportShown = true }
                .disabled(state.notionImportShown || state.openVault.isOpening)
            Button("Open Vault…") { Task { await state.switchVault(to: nil) } }
                .disabled(state.notionImportShown)
                .appShortcut(.openVault)
        }
        // replaces the system's Close (⌘W): in the main window it closes the selected tab, and the window with its last
        CommandGroup(replacing: .saveItem) {
            Button("Close Tab") {
                if let key = NSApp.keyWindow, key !== MainWindowReference.window {
                    key.performClose(nil)
                } else {
                    Task { await state.tabs.closeSelected() }
                }
            }
            .appShortcut(.closeTab)
            Button("Reopen Closed Tab") { state.tabs.reopenClosed() }
                // the shortcut is shown here; `NavigationInput` handles the key, which the menu would give New Tab
                .appShortcut(.reopenClosedTab)
                .disabled(!hasVault || !state.tabs.canReopen)
        }
        CommandGroup(after: .importExport) {
            Menu("Export") {
                Button("Markdown…") { if let page = shownPage { actions?.exportMarkdown(page) } }
                Button("PDF…") { if let page = shownPage { actions?.exportPDF(page) } }
            }
            .disabled(shownPage == nil)
        }
        SidebarCommands()
        CommandGroup(after: .sidebar) {
            Button("Toggle Backlinks") { state.backlinksOpen.toggle() }
                .appShortcut(.toggleBacklinks)
                .disabled(state.navigation.selectedID == nil)
        }
        CommandMenu("Go") {
            Button("Back") { state.navigation.goBack() }
                .appShortcut(.back)
                .disabled(!hasVault || !state.navigation.canGoBack)
            Button("Forward") { state.navigation.goForward() }
                .appShortcut(.forward)
                .disabled(!hasVault || !state.navigation.canGoForward)
            Divider()
            Button("Home") { state.navigation.show(.home) }
                .appShortcut(.home)
                .disabled(!hasVault)
            Button("Tasks") { state.navigation.show(.tasks) }
                .appShortcut(.tasks)
                .disabled(!hasVault)
            Button("Inbox") { state.navigation.show(.inbox) }
                .appShortcut(.inbox)
                .disabled(!hasVault)
            Button("Calendar") { state.navigation.show(.calendar) }
                .appShortcut(.calendar)
                .disabled(!hasVault)
            Divider()
            // ⌘P as Notion's quick find; ⌘K stays the editor's link shortcut
            Button("Search") { state.showPalette() }
                .appShortcut(.search)
                .disabled(!hasVault)
            Button("Command Palette") { state.showPalette(commands: true) }
                .appShortcut(.commandPalette)
                .disabled(!hasVault)
            Divider()
            Button("Today's Note") { state.openToday() }
                .appShortcut(.today)
                .disabled(!hasVault)
            Button("Graph") { state.navigation.show(.graph) }
                .appShortcut(.graph)
                .disabled(!hasVault)
            Button("Tags") { state.navigation.show(.tags) }
                .appShortcut(.tags)
                .disabled(!hasVault)
            Button("Templates") { state.navigation.show(.templates) }
                .appShortcut(.templates)
                .disabled(!hasVault)
            Button("Trash") { state.navigation.show(.trash) }
                .appShortcut(.trash)
                .disabled(!hasVault)
            Button("Files") { state.navigation.show(.files) }
                .appShortcut(.files)
                .disabled(!hasVault)
        }
        CommandMenu("Page") {
            Group {
                Button(shownPage.map { actions?.isFavorite($0) == true } == true ? String(localized: "Remove from Favorites") : String(localized: "Add to Favorites")) {
                    if let page = shownPage { actions?.toggleFavorite(page) }
                }
                Button("Change Icon…") { if let page = shownPage { actions?.changeIcon(of: page) } }
                Button("Duplicate") { if let page = shownPage { actions?.duplicate(page) } }
                Button("Move To…") { if let page = shownPage { actions?.requestMove(page) } }
                Divider()
                Button("Copy Link") { if let page = shownPage { actions?.copyLink(page) } }
                Button("Copy as Markdown") { if let page = shownPage { actions?.copyAsMarkdown(page) } }
                Button("Version History…") { if let page = shownPage { actions?.requestHistory(page) } }
                    .appShortcut(.versionHistory)
                Divider()
                Button("Move to Trash") { if let page = shownPage { Task { await actions?.trash(page) } } }
            }
            .disabled(shownPage == nil)
        }
        // the icons of the Tasks and Inbox headers, as menu commands; each works on the screen it belongs to
        CommandGroup(after: .toolbar) {
            Divider()
            Menu("Group Tasks By") {
                Picker("Group Tasks By", selection: Binding(
                    get: { state.models?.tasks.grouping ?? .page }, set: { state.models?.tasks.grouping = $0 }
                )) {
                    ForEach(TaskGrouping.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                .pickerStyle(.inline)
            }
            .disabled(!hasVault || state.navigation.route != .tasks)
            Button("Keep All Inbox Changes") { state.models?.inbox.markAllRead() }
                .disabled(!hasVault || state.navigation.route != .inbox || (state.models?.inbox.unreadCount ?? 0) == 0)
            Button("Clear Inbox…") { state.models?.inbox.requestClear() }
                .disabled(!hasVault || state.navigation.route != .inbox || (state.models?.inbox.changes.isEmpty ?? true))
        }
        CommandGroup(before: .windowList) {
            Button("Show Next Tab") { state.tabs.selectNext() }
                .appShortcut(.nextTab)
                .disabled(state.tabs.tabs.count < 2)
            Button("Show Previous Tab") { state.tabs.selectPrevious() }
                .appShortcut(.previousTab)
                .disabled(state.tabs.tabs.count < 2)
            ForEach(1..<10) { number in
                Button(number == 9 ? String(localized: "Last Tab") : String(localized: "Tab \(number)")) { state.tabs.selectNumber(number) }
                    .appShortcut(.tab(number))
                    .disabled(number != 9 && number > state.tabs.tabs.count)
            }
            Divider()
        }
    }
}

/// The vault window, so that Close Tab closes a tab only there and closes any other window (Settings) as Close would.
@MainActor
enum MainWindowReference {
    static weak var window: NSWindow?
}
