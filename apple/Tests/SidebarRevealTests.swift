import AppKit
import SwiftUI
import XCTest
@testable import Basa

/// The sidebar scrolls to the row of a page opened from outside it (search, a link). The page's row in the tree is
/// far down a long list, and the page is also a Recent and a Favorite: those two rows once shared the identity that
/// `scrollTo` looks up, so the list stayed at the top.
@MainActor
final class SidebarRevealTests: XCTestCase {
    private final class Weak { weak var models: ShellModels? }

    private let rowCount = 200
    private let viewportHeight: CGFloat = 420

    private func pages() -> [FakeVaultStore.SamplePage] {
        (0..<rowCount).map { FakeVaultStore.SamplePage(id: "p\($0)", parentID: nil, path: "p\($0).md", title: "Page \($0)") }
    }

    private func scrollView(in view: NSView) -> NSScrollView? {
        if let found = view as? NSScrollView { return found }
        for child in view.subviews { if let found = scrollView(in: child) { return found } }
        return nil
    }

    private func spin(_ seconds: Double) async {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            await Task.yield()
        }
    }

    /// Hosts the sidebar in a window, opens `first` and then `target` as a search would, and returns the scroll view.
    private func hostAndOpen(favorites: [PageID] = [], recents: Bool, open ids: [PageID]) async throws -> (NSScrollView, ShellModels) {
        let store = FakeVaultStore(pages: pages(), links: [], favoriteIDs: favorites)
        let box = Weak()
        let tabs = Tabs(onPageShown: { if recents { box.models?.sidebar.recordOpened($0) } })
        let models = ShellModels(store: store, tabs: tabs)
        box.models = models
        await models.favorites.reload()
        let host = NSHostingView(rootView: SidebarView(models: models, onNewPage: { _ in })
            .frame(width: 260, height: viewportHeight))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 260, height: viewportHeight), styleMask: [.titled],
                              backing: .buffered, defer: false)
        window.contentView = host
        window.orderBack(nil)
        addTeardownBlock { window.orderOut(nil) }
        await spin(1.0)
        let scroller = try XCTUnwrap(scrollView(in: host))
        for id in ids {
            tabs.open(id)
            await spin(1.2)
        }
        return (scroller, models)
    }

    /// Asserts that row `index` of the tree is inside the viewport. The tree ends the content (4 pt of padding below),
    /// and its rows are 32 pt high with 2 pt between them, so the row's top follows from the content height.
    private func assertTargetInView(_ scroller: NSScrollView, index: Int, _ message: String) {
        let pitch = SidebarDensity.comfortable.rowHeight + SidebarMetrics.rowGap
        let content = scroller.documentView?.frame.height ?? 0
        let rowTop = content - 4 - CGFloat(rowCount - index) * pitch
        let offset = scroller.contentView.bounds.origin.y
        XCTAssertLessThanOrEqual(offset, rowTop, "\(message): row \(index) is above the viewport (list at \(offset), row at \(rowTop))")
        XCTAssertGreaterThanOrEqual(offset + viewportHeight, rowTop + pitch,
                                    "\(message): row \(index) is below the viewport (list at \(offset), row at \(rowTop))")
    }

    func testPageOpenedFromSearchIsScrolledToWithoutRecents() async throws {
        let (scroller, models) = try await hostAndOpen(recents: false, open: ["p150"])
        XCTAssertTrue(models.sidebar.recentIDs.isEmpty)
        assertTargetInView(scroller, index: 150, "no recents")
    }

    func testPageOpenedFromSearchIsScrolledToWhileItIsAlsoARecent() async throws {
        let (scroller, models) = try await hostAndOpen(recents: true, open: ["p3", "p150"])
        XCTAssertEqual(models.sidebar.recentIDs, ["p150", "p3"])
        assertTargetInView(scroller, index: 150, "recents")
    }

    func testPageOpenedFromSearchIsScrolledToWhileItIsAlsoAFavorite() async throws {
        let (scroller, models) = try await hostAndOpen(favorites: ["p150", "p3"], recents: false, open: ["p150"])
        XCTAssertEqual(models.favorites.pages.map(\.id), ["p150", "p3"])
        assertTargetInView(scroller, index: 150, "favorites")
    }
    private func nestedSidebar(expansionStore: SidebarExpansion? = nil) async -> SidebarModel {
        let store = FakeVaultStore(pages: [
            .init(id: "parent", parentID: nil, path: "Parent.md", title: "Parent"),
            .init(id: "db", parentID: "parent", path: "Parent/Database.md", title: "Database", kind: .database),
            .init(id: "row", parentID: "db", path: "Parent/Database/Row.md", title: "Row"),
            .init(id: "other", parentID: nil, path: "Other.md", title: "Other"),
        ], links: [])
        let model = SidebarModel(store: store, tabs: Tabs(), expansionStore: expansionStore)
        model.showDatabaseRows = true
        await model.reload()
        return model
    }

    func testLeavingRevealedRowClosesTransientDatabase() async {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let expansionStore = SidebarExpansion(root: root)
        defer {
            DeferredDefaults.drain()
            if let key = expansionStore.key { UserDefaults.standard.removeObject(forKey: key) }
        }
        let model = await nestedSidebar(expansionStore: expansionStore)
        model.reveal("row")
        XCTAssertEqual(model.shownRowID(for: "row"), "row")
        model.reveal("other")
        XCTAssertFalse(model.expanded.contains("db"))
        DeferredDefaults.drain()
        XCTAssertFalse(expansionStore.load()?.contains("db") ?? false)
        XCTAssertEqual(model.rows.map(\.id), ["parent", "other"])
        await model.reload()
        XCTAssertFalse(model.expanded.contains("db"))
    }

    func testRevealingAnotherPageKeepsUserExpandedAncestors() async {
        let model = await nestedSidebar()
        model.toggle("parent")
        model.toggle("db")
        model.reveal("row")
        model.reveal("other")
        XCTAssertTrue(model.expanded.contains("parent"))
        XCTAssertTrue(model.expanded.contains("db"))
    }

    func testTogglingTransientExpansionMakesItPersistent() async {
        let model = await nestedSidebar()
        model.reveal("row")
        model.toggle("db")
        model.reveal("other")
        XCTAssertTrue(model.expanded.contains("db"))
        model.reveal("db")
        XCTAssertEqual(model.shownRowID(for: "row"), "row")
    }
}
