import XCTest
@testable import Basa

final class FolderRecordsTests: XCTestCase {
    private func root() throws -> URL {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        addTeardownBlock { try FileManager.default.removeItem(at: root) }
        return root
    }

    func testALayoutSurvivesSavingAndKeepsWhatANewerVersionAdded() {
        XCTAssertEqual(FolderLayout([]), FolderLayout())
        XCTAssertEqual(FolderLayout().stored(), [])
        let stored = ["connections", "-tasks", "pages", "-icon", "cover_orbit_text_00c0ffee", "header_wide",
                      "pages_cards", "goals", "tasks_n5"]
        let layout = FolderLayout(stored)
        XCTAssertFalse(layout.showsIcon)
        XCTAssertTrue(layout.wide && layout.pageCards)
        XCTAssertEqual(layout.stored(), stored)
        XCTAssertEqual(layout.sections, [.connections, .pages])

        var unreadable = FolderLayout(["cover_cave_pixel_00000001", "goals"])
        XCTAssertEqual(unreadable.cover, .automatic)
        unreadable.setCover(.hidden)
        XCTAssertEqual(unreadable.stored(), ["cover_none", "goals"])
        unreadable.reset()
        XCTAssertTrue(unreadable.isDefault)
        XCTAssertEqual(unreadable.stored(), ["goals"])
    }

    func testASaveIsRefusedWhenAnotherDeviceChangedTheLayout() throws {
        let root = try root()
        try FolderRecords.saveLayout(root: root, folderID: "folder", before: [], sections: ["pages_cards"])
        XCTAssertEqual(try FolderRecords.layout(root: root, folderID: "folder"), ["pages_cards"])
        XCTAssertThrowsError(try FolderRecords.saveLayout(root: root, folderID: "folder", before: [], sections: ["-icon"]))
        XCTAssertEqual(try FolderRecords.layout(root: root, folderID: "folder"), ["pages_cards"])
        XCTAssertThrowsError(try FolderRecords.saveLayout(root: root, folderID: "folder", before: ["pages_cards"],
                                                          sections: ["bad id"]))
    }

    func testConnectionsAreAddedChangedAndRemovedOnlyAsTheyWereRead() throws {
        let root = try root()
        let site = try FolderConnection.make(id: "one", kind: .web, input: "www.example.com/docs")
        XCTAssertEqual(site.url, "https://www.example.com/docs")
        XCTAssertEqual(site.name, "example.com")
        try FolderRecords.save(root: root, folderID: "folder", connection: site)
        XCTAssertThrowsError(try FolderRecords.save(root: root, folderID: "folder", connection: site))
        let repo = try FolderConnection.make(id: "two", kind: .repo, input: "app")
        try FolderRecords.save(root: root, folderID: "folder", connection: repo)
        XCTAssertEqual(FolderRecords.connections(root: root, folderID: "folder"), [repo, site])
        XCTAssertEqual(FolderRecords.connections(root: root, folderID: "other"), [])

        let moved = try FolderConnection.make(id: "one", kind: .web, input: "https://basa.example.org")
        try FolderRecords.save(root: root, folderID: "folder", connection: moved, replacing: site)
        // The old record is no longer what the file holds.
        XCTAssertThrowsError(try FolderRecords.remove(root: root, folderID: "folder", connection: site))
        try FolderRecords.remove(root: root, folderID: "folder", connection: moved)
        XCTAssertEqual(FolderRecords.connections(root: root, folderID: "folder"), [repo])
    }

    func testWebAddressesAreMadeSafe() {
        XCTAssertEqual(FolderConnection.webAddress(" docs.rs/serde ")?.url, "https://docs.rs/serde")
        XCTAssertEqual(FolderConnection.webAddress("http://www.example.com:8080/a?b#c")?.name, "example.com")
        for bad in ["", "ftp://example.com", "https://user@example.com", "a b.com", "https://", "https://exa$mple.com"] {
            XCTAssertNil(FolderConnection.webAddress(bad), bad)
        }
        XCTAssertThrowsError(try FolderConnection.make(id: "x", kind: .directory, input: "a/b"))
    }

    func testALinkThatMayHoldASecretStaysOnThisIPhone() throws {
        let link = try FolderConnection.make(id: "one", kind: .web, input: "https://example.com/?key=1")
        XCTAssertTrue(link.local)
        XCTAssertThrowsError(try FolderRecords.save(root: try root(), folderID: "folder", connection: link))
        let suite = UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        addTeardownBlock { defaults.removePersistentDomain(forName: suite) }
        let local = LocalConnections(vaultKey: "vault", defaults: defaults)
        local.save(link, folderID: "folder")
        XCTAssertEqual(local.list(folderID: "folder"), [link])
        local.remove(id: "one", folderID: "folder")
        XCTAssertEqual(local.list(folderID: "folder"), [])
    }

    func testACoverFrameFillsAndMovesAsTheDesktopFramesIt() {
        let image = CGSize(width: 1_000, height: 1_000)
        let box = CGSize(width: 500, height: 100)
        XCTAssertEqual(CoverFrame().placement(image, in: box), CGRect(x: 0, y: -200, width: 500, height: 500))
        var contain = CoverFrame()
        contain.fit = .contain
        XCTAssertEqual(contain.placement(image, in: box), CGRect(x: 200, y: 0, width: 100, height: 100))
        // Dragging down shows more of the top.
        XCTAssertEqual(CoverFrame().moved(image, in: box, by: CGSize(width: 0, height: 100)).y, 0.25)
        XCTAssertEqual(CoverFrame().moved(image, in: box, by: CGSize(width: 40, height: 900)).y, 0)
    }

    func testDrawnCoverEntriesReadBack() throws {
        let art = FolderCoverArt.offer(folderID: "folder", ink: .character, batch: 1, opened: nil)
        XCTAssertEqual(art.count, FolderCoverArt.Scene.allCases.count)
        for one in art {
            XCTAssertEqual(FolderCoverArt.parse("cover_\(one.encoded)"), one)
        }
        let first = FolderCoverArt.offer(folderID: "folder", ink: .pixel, batch: 0, opened: nil)
        XCTAssertTrue(first.contains(.automatic(folderID: "folder")))
    }
}
