import XCTest
@testable import Basa

@MainActor
final class EditorPreferencesTests: XCTestCase {
    func testPreferencesAndPropertyTypesArePersistedPerVault() async throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let first = base.appendingPathComponent("first")
        let second = base.appendingPathComponent("second")
        try FileManager.default.createDirectory(at: first, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: second, withIntermediateDirectories: true)
        defer {
            try? FileManager.default.removeItem(at: base)
            for root in [first, second] {
                UserDefaults.standard.removeObject(forKey: "basa.preferences." + root.standardizedFileURL.resolvingSymlinksInPath().path)
            }
        }
        let host = try await makeHost(first), otherHost = try await makeHost(second)
        let router = host.session.router, otherRouter = otherHost.session.router
        let initial = try await router.route(["type": "preferences", "operation": "get"]) as! [String: Any]
        XCTAssertEqual(initial["readingMode"] as? Bool, false)
        XCTAssertTrue(initial["lastColor"] is NSNull)
        _ = try await router.route(["type": "preferences", "operation": "set", "patch": ["readingMode": true, "lastColor": ["kind": "text", "color": "red"]]])
        _ = try await router.route(["type": "preferences", "operation": "set", "patch": ["theme": "dark"]])
        let saved = try await router.route(["type": "preferences", "operation": "get"]) as! [String: Any]
        XCTAssertEqual(saved["readingMode"] as? Bool, true)
        XCTAssertEqual(saved["theme"] as? String, "dark")
        let isolated = try await otherRouter.route(["type": "preferences", "operation": "get"]) as! [String: Any]
        XCTAssertEqual(isolated["readingMode"] as? Bool, false)
        let empty = try await router.route(["type": "propertyTypes", "operation": "read"]) as! [String: String]
        XCTAssertTrue(empty.isEmpty)
        _ = try await router.route(["type": "propertyTypes", "operation": "write", "types": ["Status": "select"]])
        let types = try await router.route(["type": "propertyTypes", "operation": "read"]) as! [String: String]
        XCTAssertEqual(types, ["Status": "select"])
        let otherTypes = try await otherRouter.route(["type": "propertyTypes", "operation": "read"]) as! [String: String]
        XCTAssertTrue(otherTypes.isEmpty)
        let data = try Data(contentsOf: first.appendingPathComponent(".basa/property-types.json"))
        let object = try JSONSerialization.jsonObject(with: data) as! [String: [String: String]]
        XCTAssertEqual(object["types"], types)
    }

    func testTheColorThemeIsAnAppSettingTheEditorIsToldAndNeverStoredWithAVault() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        let key = AppSettings.colorThemeKey
        let before = UserDefaults.standard.object(forKey: key)
        defer {
            try? FileManager.default.removeItem(at: root)
            UserDefaults.standard.removeObject(forKey: "basa.preferences." + root.standardizedFileURL.resolvingSymlinksInPath().path)
            if let before { UserDefaults.standard.set(before, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
        }
        let host = try await makeHost(root)
        let router = host.session.router

        UserDefaults.standard.removeObject(forKey: key)
        let plain = try await router.route(["type": "preferences", "operation": "get"]) as! [String: Any]
        XCTAssertTrue(plain["colorTheme"] is NSNull, "Default sends no theme")

        UserDefaults.standard.set("catppuccin-mocha", forKey: key)
        let themed = try await router.route(["type": "preferences", "operation": "get"]) as! [String: Any]
        let theme = try XCTUnwrap(themed["colorTheme"] as? [String: Any])
        XCTAssertEqual(theme["id"] as? String, "catppuccin-mocha")
        XCTAssertEqual(theme["appearance"] as? String, "dark")
        XCTAssertEqual((theme["tokens"] as? [String: String])?["surface-page"], "#1e1e2e")

        // a vault's preferences are saved without it, so the theme of one Mac does not travel with a vault's settings
        _ = try await router.route(["type": "preferences", "operation": "set", "patch": ["readingMode": true]])
        let stored = try XCTUnwrap(VaultPreferences(root: root)).stored()
        XCTAssertNil(stored["colorTheme"])
        XCTAssertEqual(stored["readingMode"] as? Bool, true)
    }

    func testHostStatusCarriesTheVaultKeyOfEachVault() async throws {
        let base = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let first = base.appendingPathComponent("first")
        let second = base.appendingPathComponent("second")
        try FileManager.default.createDirectory(at: first, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: second, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: base) }
        let host = try await makeHost(first), otherHost = try await makeHost(second)
        let status = try await host.session.router.route(["type": "preferences", "operation": "get"]) as! [String: Any]
        let otherStatus = try await otherHost.session.router.route(["type": "preferences", "operation": "get"]) as! [String: Any]
        XCTAssertEqual(status["vaultKey"] as? String, VaultIdentity.key(of: first))
        XCTAssertEqual(otherStatus["vaultKey"] as? String, VaultIdentity.key(of: second))
        XCTAssertNotEqual(status["vaultKey"] as? String, otherStatus["vaultKey"] as? String)
    }

    func testFailedWritesThrowFromRouter() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let host = try await makeHost(root)
        let router = host.session.router
        do {
            _ = try await router.route(["type": "preferences", "operation": "set", "patch": ["invalid": Double.nan]])
            XCTFail("Invalid JSON must reject")
        } catch { }
        let directory = root.appendingPathComponent(".basa")
        if FileManager.default.fileExists(atPath: directory.path) {
            try FileManager.default.removeItem(at: directory)
        }
        try Data().write(to: directory)
        do {
            _ = try await router.route(["type": "propertyTypes", "operation": "write", "types": ["Status": "select"]])
            XCTFail("An inaccessible property types path must reject")
        } catch { }
    }

    func testFilePickerHookSurvivesRestart() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let host = try await makeHost(root)
        XCTAssertNotNil(host.session.controller.navigationPolicy.onOpenPanel)
        host.session.restart()
        XCTAssertNotNil(host.session.controller.navigationPolicy.onOpenPanel)
    }


    /// An older vault keeps its property types in its older folder; opening it moves them to `.basa`, and they still
    /// read the same.
    func testAnOlderVaultsPropertyTypesAreReadAfterItsFolderIsRenamed() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let older = root.appendingPathComponent(legacyFolderName())
        try FileManager.default.createDirectory(at: older, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        try #"{"types":{"Priority":"select"}}"#.write(to: older.appendingPathComponent("property-types.json"), atomically: true, encoding: .utf8)
        let host = try await makeHost(root)
        let types = try await host.session.router.route(["type": "propertyTypes", "operation": "read"]) as! [String: String]
        XCTAssertEqual(types, ["Priority": "select"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: older.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: root.appendingPathComponent(".basa/property-types.json").path))
    }

    /// An older folder that another app still uses stays: its property types are read, but a write goes to `.basa`
    /// and leaves the older folder's bytes as they were.
    func testAKeptOlderFolderIsReadButNeverWritten() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        let older = root.appendingPathComponent(legacyFolderName())
        try FileManager.default.createDirectory(at: older.appendingPathComponent("history"), withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }
        let olderTypes = older.appendingPathComponent("property-types.json")
        let olderBytes = Data(#"{"types":{"Priority":"select"}}"#.utf8)
        try olderBytes.write(to: olderTypes)
        let host = try await makeHost(root)
        let router = host.session.router
        let read = try await router.route(["type": "propertyTypes", "operation": "read"]) as! [String: String]
        XCTAssertEqual(read, ["Priority": "select"])
        _ = try await router.route(["type": "propertyTypes", "operation": "write", "types": ["Status": "select"]])
        XCTAssertEqual(try Data(contentsOf: olderTypes), olderBytes)
        XCTAssertTrue(FileManager.default.fileExists(atPath: root.appendingPathComponent(".basa/property-types.json").path))
        let reread = try await router.route(["type": "propertyTypes", "operation": "read"]) as! [String: String]
        XCTAssertEqual(reread, ["Status": "select"])
        withExtendedLifetime(host) {}
    }

    private func makeHost(_ root: URL) async throws -> PageHost {
        let store = try await FFIVaultStore.open(path: root.path)
        return PageHost(store: store, pageID: "test", onOpenPage: { _, _, _ in }, onOpenTag: { _ in }, onOpenToday: { _ in })
    }
}
