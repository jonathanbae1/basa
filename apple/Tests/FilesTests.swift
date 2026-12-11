import XCTest
@testable import Basa

/// The Files screen's model: what the filter keeps, each order, the refresh, and what Add reports; and the kind a name
/// shows.
@MainActor
final class FilesTests: XCTestCase {
    private func file(_ path: String, size: Int64 = 1, modified: TimeInterval = 0, pages: [PageRef] = []) -> VaultFile {
        VaultFile(path: path, size: size, modified: Date(timeIntervalSince1970: modified), linkedFrom: pages)
    }

    private lazy var sample = [
        file("attachments/report.pdf", size: 4_000, modified: 300),
        file("attachments/Archive.zip", size: 90_000, modified: 100),
        file("attachments/photo 10.png", size: 700, modified: 200),
        file("attachments/photo 2.png", size: 700, modified: 200),
        file("loose/Notes.txt", size: 12, modified: 400),
    ]

    func testTheFilterKeepsTheNamesThatHoldItIgnoringCaseAndAccents() {
        let files = [file("attachments/Café menu.pdf"), file("attachments/cafe.png"), file("attachments/report.pdf"), file("cafe/readme.txt")]
        XCTAssertEqual(Set(FilesModel.arranged(files, filter: "CAFE", sort: .name).map(\.path)), ["attachments/cafe.png", "attachments/Café menu.pdf"])
        XCTAssertEqual(FilesModel.arranged(files, filter: "  ", sort: .name).count, 4, "a blank filter keeps everything")
        XCTAssertEqual(FilesModel.arranged(files, filter: "cafe/", sort: .name).count, 0, "only the name is searched, not the folder")
    }

    func testEachOrderHasItsDirection() {
        XCTAssertEqual(FilesModel.arranged(sample, filter: "", sort: .name).map(\.name),
                       ["Archive.zip", "Notes.txt", "photo 2.png", "photo 10.png", "report.pdf"], "names A to Z, numbers by value")
        XCTAssertEqual(FilesModel.arranged(sample, filter: "", sort: .date).map(\.name),
                       ["Notes.txt", "report.pdf", "photo 2.png", "photo 10.png", "Archive.zip"], "newest first, equal dates by name")
        XCTAssertEqual(FilesModel.arranged(sample, filter: "", sort: .size).map(\.name),
                       ["Archive.zip", "report.pdf", "photo 2.png", "photo 10.png", "Notes.txt"], "largest first, equal sizes by name")
    }

    func testReloadListsWhatTheStoreHoldsAndAFailureIsShown() async {
        let linked = PageRef(id: "plan", title: "Plan", icon: nil, path: [])
        let model = FilesModel(store: FakeVaultStore(files: [file("attachments/a.pdf", pages: [linked])]))
        XCTAssertFalse(model.isLoaded)
        await model.reload()
        XCTAssertTrue(model.isLoaded)
        XCTAssertEqual(model.files.map(\.name), ["a.pdf"])
        XCTAssertEqual(model.files.first?.linkedFrom, [linked])

        let failing = FilesModel(store: FakeVaultStore(failure: .io(path: "/vault", message: "not readable")))
        await failing.reload()
        XCTAssertFalse(failing.isLoaded)
        XCTAssertNotNil(failing.readError)
    }

    func testAFileTheStoreRefusesIsNamedAndNothingIsClaimedStored() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("files-test-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let url = folder.appendingPathComponent("big.bin")
        try Data([1, 2, 3]).write(to: url)
        let model = FilesModel(store: FakeVaultStore())
        await model.add([url, folder.appendingPathComponent("gone.bin")])
        XCTAssertTrue(model.addError?.contains("big.bin") == true, "\(String(describing: model.addError))")
        XCTAssertTrue(model.addError?.contains("gone.bin") == true, "a file that cannot be read is named too")
        XCTAssertFalse(model.isAdding)
    }

    func testTheScreenIsARouteATabCanStoreAndOpenAgain() {
        XCTAssertEqual(Route.files.key, "files")
        XCTAssertEqual(Route(key: "files"), .files)
        XCTAssertEqual(Route.files.title, "Files")
        XCTAssertTrue(SidebarFooter.screens.contains(.files))
    }

    func testAKindIsDescribedBySystemTypeAndFallsBackToTheExtension() {
        XCTAssertEqual(FileKind.symbol(for: "a.png"), "photo")
        XCTAssertEqual(FileKind.symbol(for: "a.PDF"), "doc.richtext")
        XCTAssertEqual(FileKind.symbol(for: "a.zip"), "doc.zipper")
        XCTAssertEqual(FileKind.symbol(for: "a.mp3"), "waveform")
        XCTAssertEqual(FileKind.symbol(for: "a.mov"), "film")
        XCTAssertEqual(FileKind.symbol(for: "README"), "doc")
        XCTAssertFalse(FileKind.label(for: "a.pdf").isEmpty)
        XCTAssertEqual(FileKind.label(for: "README"), "File")
        XCTAssertEqual(FileKind.label(for: "a.basa-unknown-type"), "BASA-UNKNOWN-TYPE file")
    }
}
