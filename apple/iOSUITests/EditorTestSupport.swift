import XCTest

/// What the UI tests read from the app in `-m0-test-mode`: the `debug-state` element (the editor's last
/// `debugState` reply) and the `debug-writes` element (what the writes carried).
extension XCUIApplication {
    func debugState() -> [String: Any] { json(of: "debug-state") as? [String: Any] ?? [:] }
    func debugWrites() -> [[String: Any]] { json(of: "debug-writes") as? [[String: Any]] ?? [] }

    private func json(of identifier: String) -> Any? {
        guard let value = otherElements[identifier].value as? String, let data = value.data(using: .utf8) else { return nil }
        return try? JSONSerialization.jsonObject(with: data)
    }

    /// Waits until `predicate(debugState)` holds. The app polls the editor four times a second.
    @discardableResult
    func waitForState(timeout: TimeInterval = 20, _ predicate: ([String: Any]) -> Bool) -> [String: Any]? {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            let state = debugState()
            if predicate(state) { return state }
            Thread.sleep(forTimeInterval: 0.25)
        }
        return nil
    }

    /// The i-th top-level block on screen, from the editor's own geometry, as a rectangle in screen points.
    func block(_ index: Int, in state: [String: Any]) -> CGRect? {
        guard let blocks = state["blocks"] as? [[String: Any]],
              let block = blocks.first(where: { ($0["index"] as? Int) == index }) else { return nil }
        return screenRect(block)
    }

    func screenRect(_ rect: [String: Any]) -> CGRect? {
        guard let x = (rect["x"] as? NSNumber)?.doubleValue, let y = (rect["y"] as? NSNumber)?.doubleValue,
              let w = (rect["width"] as? NSNumber)?.doubleValue, let h = (rect["height"] as? NSNumber)?.doubleValue
        else { return nil }
        let web = webViews.firstMatch.frame
        return CGRect(x: web.minX + x, y: web.minY + y, width: w, height: h)
    }

    func tap(atScreen point: CGPoint) {
        coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: point.x, dy: point.y)).tap()
    }
}
