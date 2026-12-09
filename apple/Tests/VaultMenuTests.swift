import XCTest
import SwiftUI
@testable import Basa

/// The vault menu of the sidebar's vault row: making a vault (`NewVaultFolder`, `OpenVaultModel.create`), the list of recent
/// vaults (Remove from Recent, vaults whose folder is gone, the same name twice) and the color and emoji of a vault.
@MainActor
final class VaultMenuTests: XCTestCase {
    private var folders: [URL] = []
    private var suites: [String] = []

    override func tearDown() async throws {
        for folder in folders { try? FileManager.default.removeItem(at: folder) }
        for suite in suites { UserDefaults.standard.removePersistentDomain(forName: suite) }
    }

    private func temporaryFolder() throws -> URL {
        let url = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("vault-menu-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        folders.append(url)
        return url
    }

    private func defaults() -> UserDefaults {
        let suite = "dev.basa.tests.vault-menu.\(UUID().uuidString)"
        suites.append(suite)
        return UserDefaults(suiteName: suite)!
    }

    // MARK: New vault folders

    func testANewFolderIsMadeAndAnEmptyOneIsAccepted() throws {
        let parent = try temporaryFolder()
        let fresh = parent.appendingPathComponent("Fresh")
        XCTAssertTrue(try NewVaultFolder.prepare(fresh))
        var isDirectory: ObjCBool = false
        XCTAssertTrue(FileManager.default.fileExists(atPath: fresh.path, isDirectory: &isDirectory) && isDirectory.boolValue)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: fresh.path), [], "the folder is made and nothing is written into it")

        // the empty folder just made, and one that Finder left its `.DS_Store` in, are both empty folders
        XCTAssertFalse(try NewVaultFolder.prepare(fresh))
        FileManager.default.createFile(atPath: fresh.appendingPathComponent(".DS_Store").path, contents: Data())
        XCTAssertFalse(try NewVaultFolder.prepare(fresh))
    }

    func testAFolderWithSomethingInItIsRefusedAndLeftAlone() throws {
        let parent = try temporaryFolder()
        let notes = parent.appendingPathComponent("Notes")
        try FileManager.default.createDirectory(at: notes, withIntermediateDirectories: true)
        let page = notes.appendingPathComponent("page.md")
        try "# Mine\n".write(to: page, atomically: true, encoding: .utf8)

        XCTAssertThrowsError(try NewVaultFolder.prepare(notes)) { error in
            XCTAssertEqual(error as? NewVaultFolder.Refusal, .notEmpty(name: "Notes"))
            XCTAssertTrue(error.localizedDescription.contains("not empty"), "the message says why")
        }
        XCTAssertEqual(try String(contentsOf: page, encoding: .utf8), "# Mine\n")

        let file = parent.appendingPathComponent("Plain")
        try "x".write(to: file, atomically: true, encoding: .utf8)
        XCTAssertThrowsError(try NewVaultFolder.prepare(file)) { XCTAssertEqual($0 as? NewVaultFolder.Refusal, .isFile(name: "Plain")) }

        let orphan = parent.appendingPathComponent("missing").appendingPathComponent("Vault")
        XCTAssertThrowsError(try NewVaultFolder.prepare(orphan)) {
            XCTAssertEqual($0 as? NewVaultFolder.Refusal, .parentMissing(path: parent.appendingPathComponent("missing").path))
        }
    }

    func testCreatingAVaultOpensItAsTheCurrentAndNewestRecentVault() async throws {
        let parent = try temporaryFolder()
        let existing = parent.appendingPathComponent("Old")
        try FileManager.default.createDirectory(at: existing, withIntermediateDirectories: true)
        let recents = RecentVaultsStore(defaults: defaults())
        recents.remember(existing.path)
        let model = OpenVaultModel(picker: FixedFolderPicker(url: nil), opener: { _ in FakeVaultStore() }, recentVaults: recents)

        let created = await model.create(at: parent.appendingPathComponent("New"))
        XCTAssertTrue(created)
        XCTAssertEqual(model.currentPath, parent.appendingPathComponent("New").path)
        XCTAssertEqual(model.recentPaths, [parent.appendingPathComponent("New").path, existing.path])
        XCTAssertNil(model.errorMessage)
    }

    func testARefusedFolderLeavesTheOpenVaultAndTheRecentOnesAsTheyWere() async throws {
        let parent = try temporaryFolder()
        let notes = parent.appendingPathComponent("Notes")
        try FileManager.default.createDirectory(at: notes, withIntermediateDirectories: true)
        FileManager.default.createFile(atPath: notes.appendingPathComponent("a.md").path, contents: Data("a".utf8))
        let recents = RecentVaultsStore(defaults: defaults())
        let model = OpenVaultModel(picker: FixedFolderPicker(url: nil), opener: { _ in FakeVaultStore() }, recentVaults: recents)
        let open = parent.appendingPathComponent("Open")
        try FileManager.default.createDirectory(at: open, withIntermediateDirectories: true)
        let opened = await model.open(path: open.path)
        XCTAssertTrue(opened)

        let created = await model.create(at: notes)
        XCTAssertFalse(created)
        XCTAssertEqual(model.currentPath, open.path)
        XCTAssertEqual(model.recentPaths, [open.path])
        XCTAssertTrue(try XCTUnwrap(model.errorMessage).contains("not empty"))
    }

    func testAFolderThatCouldNotBeOpenedAsAVaultIsNotLeftBehind() async throws {
        struct Refused: Error {}
        let parent = try temporaryFolder()
        let model = OpenVaultModel(picker: FixedFolderPicker(url: nil), opener: { _ in throw Refused() }, recentVaults: RecentVaultsStore(defaults: defaults()))
        let target = parent.appendingPathComponent("Never")
        let created = await model.create(at: target)
        XCTAssertFalse(created)
        XCTAssertFalse(FileManager.default.fileExists(atPath: target.path), "the folder this made is taken away again")
    }

    func testAPageWrittenIntoTheNewFolderWhileItOpenedIsNeverDeleted() async throws {
        struct Refused: Error {}
        let parent = try temporaryFolder()
        let target = parent.appendingPathComponent("Busy")
        let page = target.appendingPathComponent("Note.md")
        // another writer (a sync, another app) puts a page into the folder before the open fails
        let model = OpenVaultModel(picker: FixedFolderPicker(url: nil), opener: { _ in
            try Data("# Note\n".utf8).write(to: page)
            throw Refused()
        }, recentVaults: RecentVaultsStore(defaults: defaults()))
        let created = await model.create(at: target)
        XCTAssertFalse(created)
        XCTAssertEqual(try String(contentsOf: page, encoding: .utf8), "# Note\n", "only an empty folder is taken away")
    }

    // MARK: Recent vaults

    func testRemovingARecentVaultAndPruningTheOnesWhoseFolderIsGone() throws {
        let parent = try temporaryFolder()
        let names = ["A", "B", "C"]
        for name in names { try FileManager.default.createDirectory(at: parent.appendingPathComponent(name), withIntermediateDirectories: true) }
        let paths = names.map { parent.appendingPathComponent($0).path }
        let store = RecentVaultsStore(defaults: defaults())
        for path in paths.reversed() { store.remember(path) }
        XCTAssertEqual(store.paths, paths)

        store.forget(paths[1])
        XCTAssertEqual(store.paths, [paths[0], paths[2]], "Remove from Recent takes out that vault only")
        XCTAssertTrue(FileManager.default.fileExists(atPath: paths[1]), "and not its folder")

        try FileManager.default.removeItem(atPath: paths[0])
        XCTAssertEqual(store.prune(), [paths[0]])
        XCTAssertEqual(store.paths, [paths[2]], "the store itself no longer holds the vault whose folder is gone")
    }

    func testTheModelDropsAGoneVaultFromItsListWhenAskedToRefresh() throws {
        let parent = try temporaryFolder()
        let kept = parent.appendingPathComponent("Kept")
        let gone = parent.appendingPathComponent("Gone")
        for folder in [kept, gone] { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) }
        let recents = RecentVaultsStore(defaults: defaults())
        recents.remember(gone.path)
        recents.remember(kept.path)
        let model = OpenVaultModel(picker: FixedFolderPicker(url: nil), opener: { _ in FakeVaultStore() }, recentVaults: recents)
        XCTAssertEqual(model.recentPaths, [kept.path, gone.path])

        try FileManager.default.removeItem(at: gone)
        model.refreshRecents()
        XCTAssertEqual(model.recentPaths, [kept.path])
        XCTAssertEqual(recents.paths, [kept.path])

        model.forget(path: kept.path)
        XCTAssertEqual(model.recentPaths, [])
    }

    func testVaultsWithTheSameNameShowTheirFolder() {
        let home = "/Users/ada"
        let items = RecentVaultItem.items(
            ["/Users/ada/Documents/Demo", "/Users/ada/Work/Demo", "/Volumes/Disk/Notes", "/Users/ada/Archive/Other"],
            alongside: "/Users/ada/Other", home: home
        )
        XCTAssertEqual(items.map(\.title), ["Demo (~/Documents)", "Demo (~/Work)", "Notes", "Other (~/Archive)"])
        XCTAssertEqual(RecentVaultItem.items(["/Users/ada/Demo", "/tmp/Demo"], home: home).map(\.title), ["Demo (~)", "Demo (/tmp)"])
    }

    // MARK: Appearance

    func testTheAppearanceOfAVaultIsKeptPerVaultAndNeverInTheVault() throws {
        let first = try temporaryFolder()
        let second = try temporaryFolder()
        let defaults = defaults()
        let store = VaultAppearanceStore(defaults: defaults)

        store.set(VaultAppearance(color: "forest", emoji: "📚"), for: first)
        XCTAssertEqual(store.appearance(of: first), VaultAppearance(color: "forest", emoji: "📚"))
        XCTAssertEqual(store.appearance(of: second), .automatic, "another vault keeps its own")

        store.set(VaultAppearance(color: "rose", emoji: nil), for: second)
        XCTAssertEqual(store.appearance(of: first).color, "forest")
        XCTAssertEqual(store.appearance(of: second), VaultAppearance(color: "rose", emoji: nil))
        XCTAssertEqual(VaultAppearanceStore(defaults: defaults).appearance(of: second).color, "rose", "it is stored, not held")

        store.set(.automatic, for: first)
        XCTAssertNil(defaults.object(forKey: VaultAppearanceStore.key(of: first)), "choosing nothing leaves no key")
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: first.path), [], "nothing is written into the vault")
    }

    func testOnlyAnEmojiIsTakenAsTheVaultsEmoji() {
        XCTAssertEqual(VaultAppearance.emoji(from: "📚"), "📚")
        XCTAssertEqual(VaultAppearance.emoji(from: "ab📚c"), "📚")
        XCTAssertEqual(VaultAppearance.emoji(from: "🏳️‍🌈x"), "🏳️‍🌈")
        XCTAssertEqual(VaultAppearance.emoji(from: "✈️"), "✈️")
        XCTAssertNil(VaultAppearance.emoji(from: "abc 123"))
        XCTAssertNil(VaultAppearance.emoji(from: ""))
    }

    func testAnUnknownColorNameShowsTheAutomaticColor() {
        let automatic = Color(hex: 0x123456)
        XCTAssertEqual(VaultAppearance(color: "nope", emoji: nil).color(dark: false, automatic: automatic), automatic)
        XCTAssertEqual(VaultAppearance(color: "ocean", emoji: nil).color(dark: true, automatic: automatic), EditorSettings.accents[1].dark)
    }
}
