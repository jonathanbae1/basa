import Foundation

/// Writes `UserDefaults` values later and off the main thread. A write posts the defaults-changed notification and
/// leaves key-value-observing work pending, which AppKit's observers and every `@AppStorage` read on the main thread
/// then pay for; that took about 40 ms for each of the tab and the recents writes of one navigation, and about 17 ms
/// more in the sidebar's next read (measured by sampling the app during Back), in front of the page switch that the
/// user is waiting for. The values are for the next launch, so nothing needs them at once: the latest value of
/// each key is stored 1.5 s after the last change (one write for a burst of navigations), when the app loses focus, and
/// when it terminates. Reads that must see an earlier write call `drain()` first.
enum DeferredDefaults {
    private static let queue = DispatchQueue(label: "dev.basa.defaults", qos: .utility)
    private static let delay: DispatchTimeInterval = .milliseconds(1500)

    /// A property list value moved to the writer's queue; the value is only read there.
    private struct Value: @unchecked Sendable {
        let value: Any
    }

    // Everything below is touched on `queue` only.
    nonisolated(unsafe) private static var pending: [String: Value] = [:]
    nonisolated(unsafe) private static var timer: DispatchWorkItem?
    nonisolated(unsafe) private static var observing = false

    static func set(_ value: Any, forKey key: String) {
        let box = Value(value: value)
        queue.async {
            pending[key] = box
            observeLifecycle()
            timer?.cancel()
            let item = DispatchWorkItem { writePending() }
            timer = item
            queue.asyncAfter(deadline: .now() + delay, execute: item)
        }
    }

    /// Returns once every value set before the call has been stored.
    static func drain() {
        queue.sync { writePending() }
    }

    private static func writePending() {
        timer?.cancel()
        timer = nil
        let writes = pending
        pending = [:]
        for (key, box) in writes { UserDefaults.standard.set(box.value, forKey: key) }
    }

    /// The per-vault view state of a vault: tabs, recents and when they were opened, expanded sidebar branches, the Pages sort,
    /// Inbox read state, the tag and the grouping chosen in Tasks, and the vault's color and emoji, each key the prefix and the
    /// vault's name (`VaultIdentity.key`). The vault's editor preferences are settings the person chose and are not pruned.
    static let vaultStatePrefixes = ["basa.tabs.", "basa.recents.", "basa.recentTimes.", "basa.sidebar.expanded.", "basa.sidebar.sort.",
                                     "basa.inbox.", "basa.tasks.selectedTag.", "basa.tasks.groupBy.", VaultAppearanceStore.prefix]

    /// Where the test, probe and capture runs make their throwaway vaults: the temporary folders and the caches.
    static let throwawayRoots = ["/var/folders/", "/private/var/folders/", "/tmp/", "/private/tmp/",
                                 NSHomeDirectory() + "/Library/Caches/"]

    /// Window and sidebar frames AppKit saved under the vault window's old name, which was its content's type with a code
    /// address that changed with every build (the window group has a fixed id now, `BasaMacApp`): never read again.
    static let staleAutosavePrefixes = ["NSWindow Frame SwiftUI.WindowGroup<", "NSSplitView Subview Frames SwiftUI.WindowGroup<"]

    /// Removes stale keys in the background: the view state of throwaway vaults that are gone, and the frames in
    /// `staleAutosavePrefixes`. Each test, probe and capture run opened a new temporary vault and each build saved its window
    /// under a new name: on one Mac the domain had grown to 7,000 keys and 2.7 MB, and each write of it held the
    /// preferences lock long enough that a read of a setting on the main thread (the accent, at the first page switch after
    /// launch) waited 250-370 ms. Only vaults under `throwawayRoots` are pruned, so a
    /// real vault on a disk that is not mounted keeps its state. It runs on a queue of its own, so `drain()` never waits.
    static func pruneStale() {
        guard let domain = Bundle.main.bundleIdentifier else { return }
        DispatchQueue.global(qos: .utility).async { removeStale(domain: domain) }
    }

    /// The work of `pruneStale` on the defaults domain `domain`: one removal of all the keys, since removing them one by
    /// one in a domain this size took seconds. Returns the keys removed.
    @discardableResult
    static func removeStale(domain: String, roots: [String] = throwawayRoots,
                            exists: (String) -> Bool = { FileManager.default.fileExists(atPath: $0) }) -> [String] {
        guard let values = UserDefaults.standard.persistentDomain(forName: domain) else { return [] }
        let stale = values.keys.filter { key in
            if staleAutosavePrefixes.contains(where: { key.hasPrefix($0) }) { return true }
            guard let prefix = vaultStatePrefixes.first(where: { key.hasPrefix($0) }) else { return false }
            let path = VaultIdentity.path(ofKey: String(key.dropFirst(prefix.count)))
            return roots.contains { path.hasPrefix($0) } && !exists(path)
        }
        guard !stale.isEmpty else { return [] }
        CFPreferencesSetMultiple(nil, stale as CFArray, domain as CFString, kCFPreferencesCurrentUser, kCFPreferencesAnyHost)
        CFPreferencesAppSynchronize(domain as CFString)
        return stale
    }

    private static func observeLifecycle() {
        guard !observing else { return }
        observing = true
        let center = NotificationCenter.default
        // `drain` blocks the notifying thread, which is the main one, for the one write of a few values
        for name in [AppLifecycle.willTerminate, AppLifecycle.didResignActive] {
            center.addObserver(forName: name, object: nil, queue: nil) { _ in drain() }
        }
    }
}
