import SwiftUI

/// The keyboard shortcuts of the Mac app's menus, declared once: `BasaCommands` attaches each to its menu item with
/// `appShortcut(_:)`, and Settings → Hotkeys lists the same table, so the list cannot differ from what the menus do. The
/// editor's own shortcuts (⌘B, ⌘K, ⌘⌫, ...) belong to the page and are not here.
struct AppShortcut: Identifiable {
    let id: String
    /// The title of the menu item.
    let title: String
    /// The menu the item is in.
    let menu: String
    let key: KeyEquivalent
    let modifiers: EventModifiers

    private init(_ id: String, _ title: LocalizedStringResource, menu: LocalizedStringResource, _ key: KeyEquivalent, _ modifiers: EventModifiers = .command) {
        self.id = id
        self.title = String(localized: title)
        self.menu = String(localized: menu)
        self.key = key
        self.modifiers = modifiers
    }

    static let newPage = AppShortcut("newPage", "New Page", menu: "File", "n")
    static let newTab = AppShortcut("newTab", "New Tab", menu: "File", "t")
    // ⇧⌘O: ⌘O is left free (the editor has no ⌘O or ⇧⌘O of its own)
    static let openVault = AppShortcut("openVault", "Open Vault…", menu: "File", "o", [.command, .shift])
    static let closeTab = AppShortcut("closeTab", "Close Tab", menu: "File", "w")
    static let reopenClosedTab = AppShortcut("reopenClosedTab", "Reopen Closed Tab", menu: "File", "t", [.command, .shift])
    static let toggleBacklinks = AppShortcut("toggleBacklinks", "Toggle Backlinks", menu: "View", "b", [.command, .option])
    static let back = AppShortcut("back", "Back", menu: "Go", "[")
    static let forward = AppShortcut("forward", "Forward", menu: "Go", "]")
    // ⌃⌘1 to ⌃⌘4 are the four destinations of the sidebar: ⌘1 to ⌘9 select the tabs and ⌥⌘1 to ⌥⌘6 are the editor's headings
    static let home = AppShortcut("home", "Home", menu: "Go", "1", [.command, .control])
    static let tasks = AppShortcut("tasks", "Tasks", menu: "Go", "2", [.command, .control])
    static let inbox = AppShortcut("inbox", "Inbox", menu: "Go", "3", [.command, .control])
    static let calendar = AppShortcut("calendar", "Calendar", menu: "Go", "4", [.command, .control])
    static let search = AppShortcut("search", "Search", menu: "Go", "p")
    static let commandPalette = AppShortcut("commandPalette", "Command Palette", menu: "Go", "p", [.command, .shift])
    // ⌥⌘T, as Today's note is written in the sidebar's New page menu (it was ⇧⌘D)
    static let today = AppShortcut("today", "Today's Note", menu: "Go", "t", [.command, .option])
    static let graph = AppShortcut("graph", "Graph", menu: "Go", "g", [.command, .shift])
    // ⌃⌘5 to ⌃⌘8 go on from the destinations to the screens of the sidebar's footer (Graph keeps ⇧⌘G)
    static let tags = AppShortcut("tags", "Tags", menu: "Go", "5", [.command, .control])
    static let templates = AppShortcut("templates", "Templates", menu: "Go", "6", [.command, .control])
    static let trash = AppShortcut("trash", "Trash", menu: "Go", "7", [.command, .control])
    static let files = AppShortcut("files", "Files", menu: "Go", "8", [.command, .control])
    static let versionHistory = AppShortcut("versionHistory", "Version History…", menu: "Page", "y", [.command, .option])
    static let nextTab = AppShortcut("nextTab", "Show Next Tab", menu: "Window", .tab, .control)
    static let previousTab = AppShortcut("previousTab", "Show Previous Tab", menu: "Window", .tab, [.control, .shift])

    /// The shortcut of the Window menu item that selects tab `number` (1 to 9; 9 is the last tab).
    static func tab(_ number: Int) -> AppShortcut {
        number == 9
            ? AppShortcut("tab9", "Last Tab", menu: "Window", KeyEquivalent("9"))
            : AppShortcut("tab\(number)", "Tab \(number)", menu: "Window", KeyEquivalent(Character(String(number))))
    }

    /// Every shortcut in menu order. The tabs ⌘1 to ⌘9 are one line, `tabNumbers`.
    static let all: [AppShortcut] = [
        newPage, newTab, openVault, closeTab, reopenClosedTab, toggleBacklinks,
        back, forward, home, tasks, inbox, calendar, search, commandPalette, today, graph, tags, templates, trash, files,
        versionHistory, nextTab, previousTab,
    ]

    /// What the Hotkeys list shows for the ten tab shortcuts: they differ only in the digit.
    static let tabNumbers = "⌘1 – ⌘9"

    /// The shortcut as the menus write it: modifiers in the system's order, then the key.
    var display: String { Self.glyphs(modifiers) + Self.glyph(key) }

    static func glyphs(_ modifiers: EventModifiers) -> String {
        var text = ""
        if modifiers.contains(.control) { text += "⌃" }
        if modifiers.contains(.option) { text += "⌥" }
        if modifiers.contains(.shift) { text += "⇧" }
        if modifiers.contains(.command) { text += "⌘" }
        return text
    }

    private static func glyph(_ key: KeyEquivalent) -> String {
        key == .tab ? "⇥" : String(key.character).uppercased()
    }
}

extension View {
    /// Attaches the shortcut a menu item shows and answers to.
    func appShortcut(_ shortcut: AppShortcut) -> some View {
        keyboardShortcut(shortcut.key, modifiers: shortcut.modifiers)
    }
}
