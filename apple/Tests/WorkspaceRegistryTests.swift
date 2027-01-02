import XCTest
@testable import Basa

final class WorkspaceRegistryTests: XCTestCase {
    private func library() throws -> WorkspaceLibrary {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let documents = base.appendingPathComponent("Documents")
        try FileManager.default.createDirectory(at: documents, withIntermediateDirectories: true)
        addTeardownBlock { try FileManager.default.removeItem(at: base) }
        return WorkspaceLibrary(file: base.appendingPathComponent("State/workspaces.json"), documents: documents)
    }

    func testAnUpgradeOpensTheVaultItAlwaysHad() throws {
        let library = try library()
        let registry = library.load()
        XCTAssertEqual(registry.current, WorkspaceRegistry.defaultID)
        XCTAssertEqual(try library.resolve(registry.currentEntry).url.lastPathComponent, "Vault")
    }

    func testNewWorkspacesAreKeptAndForgettingKeepsTheirFiles() throws {
        let library = try library()
        var registry = library.load()
        let first = try library.create(named: " Trips ", in: &registry)
        XCTAssertEqual(first.folder, "Workspaces/Trips")
        XCTAssertEqual(try library.create(named: "Trips", in: &registry).folder, "Workspaces/Trips 2")
        XCTAssertThrowsError(try library.create(named: "../", in: &registry))
        registry.open(first.id)
        try library.save(registry)

        var reopened = library.load()
        XCTAssertEqual(reopened.currentEntry.name, "Trips")
        XCTAssertEqual(reopened.recent.first?.id, first.id)
        // The open workspace and the default stay listed.
        reopened.forget(first.id)
        reopened.forget(WorkspaceRegistry.defaultID)
        XCTAssertEqual(reopened.entries.count, 3)
        reopened.open(WorkspaceRegistry.defaultID)
        reopened.forget(first.id)
        XCTAssertEqual(reopened.entries.count, 2)
        XCTAssertTrue(FileManager.default.fileExists(atPath: library.documents.appendingPathComponent("Workspaces/Trips").path))
    }

    func testAFolderInDocumentsIsListedOnce() throws {
        let library = try library()
        var registry = library.load()
        let folder = library.documents.appendingPathComponent("Shared")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let entry = try library.add(folder, to: &registry)
        XCTAssertEqual(entry.folder, "Shared")
        XCTAssertEqual(try library.add(folder, to: &registry).id, entry.id)
        XCTAssertEqual(registry.entries.count, 2)
    }
}
