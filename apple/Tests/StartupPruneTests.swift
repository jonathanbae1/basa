import XCTest
@testable import Basa

/// Opening a vault reads the page tree, then forgets the restored tabs' pages that the tree lacks (`Tabs.forgetMissing`). The
/// read can take long, and its snapshot is older than the vault when it answers: a page New page made in between is not in it,
/// and it is not a restored page that went missing.
@MainActor
final class StartupPruneTests: XCTestCase {
    override func setUp() async throws {
        addTeardownBlock { @MainActor in EditCoordinator.isFreshPage = { _ in false } }
    }

    private func settle(until done: () -> Bool) async {
        for _ in 0..<400 {
            if done() { return }
            await Task.yield()
            try? await Task.sleep(for: .milliseconds(5))
        }
    }

    func testANewPageMadeWhileTheTreeIsBeingReadIsKept() async throws {
        let store = FakeVaultStore()
        store.commandResult = #"{"type":"commandResult","commandId":"x","ok":true,"revisions":{},"writePaths":[]}"#
        store.holdPageTree()
        let state = AppState(picker: FixedFolderPicker(url: nil), events: StaticEventSource(access: .denied))
        state.attach(store)
        let models = try XCTUnwrap(state.models)
        await settle { models.sidebar.isLoading }
        XCTAssertTrue(models.sidebar.isLoading, "control: the read is under way")

        state.createPage()
        await settle { !store.executedRequests.isEmpty }
        let request = try JSONSerialization.jsonObject(with: Data(try XCTUnwrap(store.executedRequests.first).utf8)) as? [String: Any]
        let created = try XCTUnwrap((request?["commands"] as? [[String: Any]])?.first?["id"] as? String)
        await settle { state.navigation.route == .page(created) }
        XCTAssertEqual(state.navigation.route, .page(created), "control: the new page is shown")

        // the read answers with the pages it saw, which do not include the new one
        store.releasePageTree()
        await settle { !models.sidebar.isLoading }
        for _ in 0..<20 { await Task.yield() }
        try await Task.sleep(for: .milliseconds(100))
        XCTAssertFalse(models.sidebar.tree.nodes.contains { $0.id == created }, "control: the snapshot lacks the new page")
        XCTAssertEqual(state.navigation.route, .page(created), "the new page stays shown")
        XCTAssertEqual(state.tabs.tabs.map(\.navigation.route), [.page(created)])
    }

    func testARestoredPageTheTreeLacksIsForgottenAndAPageOpenedSinceIsKept() {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("prune-test-\(UUID().uuidString)")
        addTeardownBlock { @MainActor in
            // the tabs are stored later (`DeferredDefaults`): written now, so that removing the key is the last word
            DeferredDefaults.drain()
            UserDefaults.standard.removeObject(forKey: "basa.tabs." + root.standardizedFileURL.resolvingSymlinksInPath().path)
        }
        let first = Tabs(root: root, leave: { _ in true })
        first.navigation.select("gone")
        first.navigation.pageShown("gone")
        first.routesChanged()
        first.newTab(.page("other"))

        let restored = Tabs(root: root, leave: { _ in true })
        XCTAssertEqual(restored.tabs.map(\.navigation.route), [.page("gone"), .page("other")])
        restored.select(index: 0)
        restored.navigation.select("opened-since")
        restored.navigation.pageShown("opened-since")
        restored.forgetMissing(keeping: [])
        XCTAssertEqual(restored.tabs.map(\.navigation.route), [.page("opened-since"), .home],
                       "tab 2 still shows its restored page, which the tree lacks, so it is forgotten; tab 1 shows a page opened since, which is kept")
    }
}
