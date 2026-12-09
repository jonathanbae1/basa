import Foundation

/// The timeline of page switches, for measuring them from outside. Off unless the app is launched with
/// `-basa.perf.trace <file>`; then each mark appends one JSON line to that file:
/// `{"ns": <uptime ns>, "event": <name>, "page": <page id or null>, "view": <page view number or null>}`.
///
/// The events, in the order one navigation produces them: `route` (the navigation moved; `page` is the route's key),
/// `viewInit` (a page view and its web view were made: the editor bundle loads from scratch), `webLoadStart`,
/// `showStart`, `leaveEnd` (the open page was left: flush and command drain), `coreOpened` (the core opened the page),
/// `coreLoaded` (the core read the file and built the editor's document), `delivered` (`loadPage` reached the web view),
/// `ready` (a new web view's editor is editable, once per web view) and `pageRendered` (the editor drew the page:
/// the first frame after it was filled).
enum PageSwitchTrace {
    private static let handle: FileHandle? = {
        guard let path = UserDefaults.standard.string(forKey: "basa.perf.trace") else { return nil }
        FileManager.default.createFile(atPath: path, contents: nil)
        return FileHandle(forWritingAtPath: path)
    }()
    private static let lock = NSLock()

    static var isOn: Bool { handle != nil }

    static func mark(_ event: String, page: String? = nil, view: Int? = nil) {
        guard let handle else { return }
        let line: [String: Any] = ["ns": DispatchTime.now().uptimeNanoseconds, "event": event,
                                   "page": page ?? NSNull(), "view": view ?? NSNull()]
        guard var data = try? JSONSerialization.data(withJSONObject: line, options: [.sortedKeys]) else { return }
        data.append(0x0a)
        lock.lock()
        handle.write(data)
        lock.unlock()
    }
}
