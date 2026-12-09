import XCTest
@testable import Basa

/// The tab and recents writes of a navigation are stored later and off the main thread; a read that follows them (the
/// next launch, a second `Tabs`) still sees the last value of each key.
final class DeferredDefaultsTests: XCTestCase {
    func testTheLastValueOfAKeyIsStoredOnDrain() {
        let key = "basa.tests.deferred.\(UUID().uuidString)"
        defer { UserDefaults.standard.removeObject(forKey: key) }

        DeferredDefaults.set(["a"], forKey: key)
        DeferredDefaults.set(["a", "b"], forKey: key)
        DeferredDefaults.drain()
        XCTAssertEqual(UserDefaults.standard.stringArray(forKey: key), ["a", "b"])
    }

    func testRecentPagesAreReadBackAfterTheyAreSaved() {
        let root = URL(fileURLWithPath: NSTemporaryDirectory()).appendingPathComponent("deferred-\(UUID().uuidString)")
        let recents = RecentPages(root: root)
        defer { if let key = recents.key { UserDefaults.standard.removeObject(forKey: key) } }

        recents.save(["a", "b"])
        XCTAssertEqual(recents.load(), ["a", "b"])
    }

    func testProbeLaunchesKeepStandardVaultRecentsUntouched() {
        let key = "basa.tests.recentVaultPaths.\(UUID().uuidString)"
        let standard = UserDefaults.standard
        let originalRecents = standard.object(forKey: RecentVaultsStore.defaultKey)
        let originalLast = standard.object(forKey: "basa.lastVaultPath")
        defer { standard.removeObject(forKey: key) }
        standard.set(["user"], forKey: key)

        for arguments in [["Basa", "-vault", "/tmp/test"], ["Basa", "-m4-control", "/tmp/control"],
                          ["Basa", "-m3-probe", "search"]] {
            let recents = RecentVaultsStore(launch: ShellLaunch(arguments: arguments), key: key)
            recents.remember("/tmp/test")
            XCTAssertEqual(recents.paths, ["/tmp/test"])
            XCTAssertEqual(standard.stringArray(forKey: key), ["user"])
        }

        // Negative control: an ordinary launch uses the standard store.
        RecentVaultsStore(launch: ShellLaunch(arguments: ["Basa"]), key: key).remember("ordinary")
        XCTAssertEqual(standard.stringArray(forKey: key), ["ordinary", "user"])
        XCTAssertEqual(standard.object(forKey: RecentVaultsStore.defaultKey) as? [String], originalRecents as? [String])
        XCTAssertEqual(standard.object(forKey: "basa.lastVaultPath") as? String, originalLast as? String)
    }

    /// The view state of a throwaway vault whose folder is gone is removed, and so are window frames saved under the old
    /// per-build name. A throwaway vault that exists keeps its state, so does a gone vault outside the temporary folders (a
    /// disk that is not mounted), and so do editor preferences.
    func testStaleStateIsPruned() throws {
        let suite = "basa.tests.prune.\(UUID().uuidString)"
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let kept = ["basa.tabs./tmp/here", "basa.recents./tmp/here", "basa.tabs./Volumes/Gone/Vault",
                    "basa.inbox./Volumes/Gone/Vault", "basa.preferences./tmp/gone", "basa.lastVaultPath",
                    "NSWindow Frame vault-AppWindow-1"]
        let gone = ["basa.tabs./tmp/gone", "basa.recents./tmp/gone", "basa.sidebar.expanded./tmp/gone", "basa.sidebar.sort./tmp/gone", "basa.inbox./tmp/gone",
                    "basa.tasks.selectedTag./tmp/gone", "NSWindow Frame SwiftUI.WindowGroup<X (unknown context at $1).Y>-1-AppWindow-1"]
        for key in kept + gone { defaults.set("x", forKey: key) }

        CFPreferencesAppSynchronize(suite as CFString)
        DeferredDefaults.removeStale(domain: suite, roots: ["/tmp/"], exists: { $0 == "/tmp/here" })
        defaults.synchronize()
        for key in kept { XCTAssertNotNil(defaults.object(forKey: key), key) }
        for key in gone { XCTAssertNil(defaults.object(forKey: key), key) }
    }
}
