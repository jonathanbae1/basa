import AppKit
import SwiftUI
import XCTest
@testable import Basa

/// The sidebar's order of pages, the shortcuts its icons name, and the identifiers the UI tests and the probe reach it by
/// (the vault row, the four destinations, the Pages header with Sort and +, the footer).
@MainActor
final class SidebarLayoutTests: XCTestCase {
    // MARK: Sort

    private func row(_ id: String, _ title: String, parent: String? = nil, expanded: Bool = false, hasChildren: Bool = false) -> SidebarRow {
        SidebarRow(
            node: PageNode(id: id, parentID: parent, path: id + ".md", title: title, icon: nil, kind: .page,
                           depth: parent == nil ? 0 : 1, hasFile: true),
            hasChildren: hasChildren, isExpanded: expanded
        )
    }

    func testTitleOrderSortsEveryLevelAndKeepsSubpagesUnderTheirPage() {
        // the tree's own order: Zebra (open, with Mango and apple), Beta, alpha
        let rows = [
            row("z", "Zebra", expanded: true, hasChildren: true),
            row("z1", "Mango", parent: "z"),
            row("z2", "apple", parent: "z"),
            row("b", "Beta"),
            row("a", "alpha"),
        ]
        let ordered = SidebarSort.title.ordered(rows) { $0.title }
        XCTAssertEqual(ordered.map(\.id), ["a", "b", "z", "z2", "z1"], "alpha, Beta, Zebra, and under Zebra: apple, Mango")
        XCTAssertEqual(SidebarSort.manual.ordered(rows) { $0.title }.map(\.id), rows.map(\.id), "manual order is the tree's own")
    }

    func testTitleOrderIsNumericAndKeepsTheTreeOrderOfEqualTitles() {
        let rows = [row("t10", "Week 10"), row("t2", "Week 2"), row("x2", "Same"), row("x1", "Same")]
        XCTAssertEqual(SidebarSort.title.ordered(rows) { $0.title }.map(\.id), ["x2", "x1", "t2", "t10"])
    }

    func testAPageWhoseParentIsMissingIsSortedWithTheTopLevel() {
        let rows = [row("o", "Orphan", parent: "gone"), row("a", "Alpha")]
        XCTAssertEqual(SidebarSort.title.ordered(rows) { $0.title }.map(\.id), ["a", "o"], "the tree shows it at the top level too")
    }

    func testTheSortIsKeptPerVaultAndNeverInAPage() throws {
        let one = URL(fileURLWithPath: "/tmp/sidebar-sort-\(UUID().uuidString)-one")
        let two = URL(fileURLWithPath: "/tmp/sidebar-sort-\(UUID().uuidString)-two")
        let keys = try [one, two].map { try XCTUnwrap(SidebarSort.key(for: $0)) }
        addTeardownBlock { keys.forEach { UserDefaults.standard.removeObject(forKey: $0) } }
        XCTAssertEqual(SidebarSort.stored(for: one), .manual, "a vault starts in the tree's order")
        SidebarSort.title.store(for: one)
        XCTAssertEqual(SidebarSort.stored(for: one), .title)
        XCTAssertEqual(SidebarSort.stored(for: two), .manual, "another vault is not changed")
        XCTAssertEqual(SidebarSort.stored(for: nil), .manual, "a store without a folder keeps nothing")
        XCTAssertTrue(DeferredDefaults.vaultStatePrefixes.contains { keys[0].hasPrefix($0) }, "pruned with the vault's other state")
    }

    // MARK: Shortcuts

    func testNoTwoMenuShortcutsAreTheSameKey() {
        var seen: [String: String] = [:]
        let table = AppShortcut.all + (1...9).map(AppShortcut.tab)
        for shortcut in table {
            let key = shortcut.display
            XCTAssertNil(seen[key], "\(shortcut.id) and \(seen[key] ?? "") are both \(key)")
            seen[key] = shortcut.id
        }
    }

    func testTheSidebarsTooltipsNameTheShortcutsTheMenusHave() {
        XCTAssertEqual(SidebarShortcuts.home, "⌃⌘1")
        XCTAssertEqual(SidebarShortcuts.tasks, "⌃⌘2")
        XCTAssertEqual(SidebarShortcuts.inbox, "⌃⌘3")
        XCTAssertEqual(SidebarShortcuts.calendar, "⌃⌘4")
        // every icon of the footer names its shortcut
        XCTAssertEqual(SidebarFooter.screens.map(SidebarShortcuts.footer), ["⌃⌘5", "⇧⌘G", "⌃⌘6", "⌃⌘8", "⌃⌘7"])
        XCTAssertEqual(AppShortcut.today.display, "⌥⌘T", "Today's note moved from ⇧⌘D")
        XCTAssertEqual(SidebarShortcuts.tooltip("Search", SidebarShortcuts.search), "Search  ⌘P")
        XCTAssertEqual(SidebarShortcuts.tooltip("Tags", nil), "Tags")
    }

    func testEveryShortcutTheSidebarNamesIsInTheHotkeysListAndTheMenusTable() {
        let listed = Set(SettingsCatalog.entries.filter { $0.category == .hotkeys }.flatMap(\.keywords))
        let table = Set((AppShortcut.all + (1...9).map(AppShortcut.tab)).map(\.display))
        let named = [SidebarShortcuts.search, SidebarShortcuts.newPage, SidebarShortcuts.home, SidebarShortcuts.tasks,
                     SidebarShortcuts.inbox, SidebarShortcuts.calendar] + SidebarFooter.screens.map(SidebarShortcuts.footer)
        for shortcut in named.compactMap({ $0 }) {
            XCTAssertTrue(listed.contains(shortcut), "\(shortcut) is in a tooltip but not in Settings ▸ Hotkeys")
            XCTAssertTrue(table.contains(shortcut), "\(shortcut) is in a tooltip but not in a menu")
        }
    }

    // MARK: Hosted sidebar

    private func elements(in element: Any, identifier: String) -> [NSObject] {
        guard let object = element as? NSObject else { return [] }
        var found: [NSObject] = []
        let id = object.responds(to: NSSelectorFromString("accessibilityIdentifier"))
            ? object.value(forKey: "accessibilityIdentifier") as? String : nil
        if id == identifier { found.append(object) }
        let children = object.responds(to: NSSelectorFromString("accessibilityChildren"))
            ? object.value(forKey: "accessibilityChildren") as? [Any] : nil
        for child in children ?? [] { found += elements(in: child, identifier: identifier) }
        return found
    }

    private func spin(_ seconds: Double) async {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            await Task.yield()
        }
    }

    /// The sidebar's three parts, hosted as the window stacks them, on a vault of three pages with one favorite.
    private func hostSidebar() async throws -> (view: NSView, state: AppState) {
        let state = AppState(picker: FixedFolderPicker(url: nil), events: StaticEventSource(access: .denied))
        state.attach(FakeVaultStore(favoriteIDs: ["orchard"]))
        let models = try XCTUnwrap(state.models)
        await models.favorites.reload()
        let content = VStack(spacing: 0) {
            SidebarHeader(
                vaultName: "Vault", vaultURL: nil, appearances: state.vaultAppearances, recents: [], onOpenVault: { _ in },
                onNewVault: {}, onForgetVault: { _ in }, appearanceShown: .constant(false), onSearch: {},
                templates: [], onNew: { state.perform($0) }, onUseTemplate: { _ in }
            )
            SidebarView(models: models, onNewPage: { _ in })
            SidebarFooter(models: models)
        }
        .frame(width: 280, height: 520)
        let host = NSHostingView(rootView: content)
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 280, height: 520), styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = host
        window.orderBack(nil)
        addTeardownBlock { window.orderOut(nil) }
        // SwiftUI builds its accessibility tree only for a client that asked for it
        NSApp.accessibilitySetValue(true as NSNumber, forAttribute: NSAccessibility.Attribute(rawValue: "AXEnhancedUserInterface"))
        await spin(1.0)
        return (host, state)
    }

    func testTheSidebarKeepsTheIdentifiersTheUITestsUse() async throws {
        let host = try await hostSidebar().view
        for identifier in ["sidebar.header", "sidebar.vaultName", "sidebar.search", "sidebar.newPage", "sidebar.home", "sidebar.tasks",
                           "sidebar.inbox", "sidebar.calendar", "sidebar.pages.toggle", "sidebar.pages.sort", "sidebar.pages.add",
                           "sidebar.list", "sidebar.favorite.orchard", "sidebar.settings", "sidebar.tags", "sidebar.graph",
                           "sidebar.templates", "sidebar.trash"] {
            XCTAssertEqual(elements(in: host, identifier: identifier).count, 1, identifier)
        }
    }

    func testTheFootersTemplatesButtonOpensTemplates() async throws {
        let (host, state) = try await hostSidebar()
        XCTAssertNotEqual(state.navigation.route, .templates)
        let button = try XCTUnwrap(elements(in: host, identifier: "sidebar.templates").first)
        _ = button.perform(NSSelectorFromString("accessibilityPerformPress"))
        await spin(0.5) // leaving the page for a route is asynchronous
        XCTAssertEqual(state.navigation.route, .templates)
    }
}
