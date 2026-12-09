import XCTest

/// Touch on the simulator (indicative only: touch behaviour is decided on a real iPhone). Real touches through
/// XCUITest on the 1,200-line page; every result is read back through the bridge (`debugState`, and what the
/// writes carried), never from the screen. Findings go to /tmp/m0-touch-simulator.json and, with a screenshot of
/// each step, into the test's attachments. Formatting is not tested here: the test-mode fixture never installs the
/// iOS format accessory and only acknowledges writes in memory.
final class TouchUITests: XCTestCase {
    static let outputPath = "/tmp/m0-touch-simulator.json"
    var app: XCUIApplication!
    var findings: [String: Any] = [:]

    override func setUpWithError() throws {
        continueAfterFailure = true
        app = XCUIApplication()
        app.launchArguments = ["-m0-test-mode", "YES"]
        app.launch()
        XCTAssertNotNil(app.waitForState(timeout: 60) { $0["pageId"] as? String == "page-1" }, "editor did not load")
    }

    override func tearDownWithError() throws {
        let data = try JSONSerialization.data(withJSONObject: findings, options: [.prettyPrinted, .sortedKeys])
        try data.write(to: URL(fileURLWithPath: Self.outputPath), options: .atomic)
        let attachment = XCTAttachment(data: data, uniformTypeIdentifier: "public.json")
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    private func freshPage() throws -> [String: Any] {
        let previous = app.debugState()["pageId"] as? String
        app.buttons["load-fixture"].tap()
        let state = app.waitForState { ($0["pageId"] as? String).map { $0 != previous && $0.hasPrefix("ctx-") } ?? false }
        Thread.sleep(forTimeInterval: 1.0)
        return try XCTUnwrap(state, "fresh page did not load")
    }

    private func screenshot(_ name: String) {
        let attachment = XCTAttachment(screenshot: app.screenshot())
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
    }

    // MARK: - Caret, selection and block move

    func testTouchActions() throws {
        var state = try freshPage()
        let startFrom = state["selectionFrom"] as? Int ?? -1
        let blockCount = state["blockCount"] as? Int ?? -1
        findings["viewport"] = state["viewport"] ?? NSNull()
        findings["block_count"] = blockCount

        // 1. caret by tap: a tap on the first line of the paragraph (block 1), a little way in
        let paragraph = try XCTUnwrap(app.block(1, in: state))
        app.tap(atScreen: CGPoint(x: paragraph.minX + 150, y: paragraph.minY + 14))
        state = app.waitForState(timeout: 8) { $0["selectionFrom"] as? Int != startFrom } ?? app.debugState()
        let caretFrom = state["selectionFrom"] as? Int ?? -1
        let placedCaret = state["selectionFrom"] as? Int == state["selectionTo"] as? Int && caretFrom != startFrom
            && state["activeBlockType"] as? String == "paragraph"
        findings["caret"] = [
            "ok": placedCaret,
            "selection_before": startFrom, "selection_after": caretFrom, "active_block": state["activeBlockType"] ?? NSNull(),
        ] as [String: Any]
        XCTAssertTrue(placedCaret, "tap did not place a paragraph caret")
        screenshot("1-caret")

        // 2. range by double-tap on a word of a paragraph lower on the page (block 5)
        state = app.debugState()
        let line = try XCTUnwrap(app.block(5, in: state), "block 5 not on screen")
        app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: line.minX + 62, dy: line.minY + 14)).doubleTap()
        state = app.waitForState(timeout: 8) { ($0["selectedText"] as? String ?? "").count > 0 } ?? app.debugState()
        let selected = state["selectedText"] as? String ?? ""
        findings["range_selection"] = [
            "ok": selected == "paragraph" && state["selectionFrom"] as? Int != state["selectionTo"] as? Int,
            "selected_text": selected, "method": "double-tap on a word",
        ] as [String: Any]
        screenshot("2-range")
        XCTAssertEqual(selected, "paragraph", "double-tap must select the entire fixture word")
        XCTAssertNotEqual(state["selectionFrom"] as? Int, state["selectionTo"] as? Int, "selection collapsed to a caret")
        // These are layout viewport dimensions, not evidence that the form assistant leaves any button hittable.
        findings["toolbar_buttons"] = (state["toolbar"] as? [[String: Any]] ?? []).map {
            ["label": $0["label"] ?? "", "width": $0["width"] ?? 0, "height": $0["height"] ?? 0]
        }

        // 3. long-press the block handle of block 0 and drag it below block 1 (the next block)
        state = try freshPage()
        let first = try XCTUnwrap(app.block(0, in: state))
        app.tap(atScreen: CGPoint(x: first.minX + 60, y: first.midY))
        state = app.waitForState(timeout: 8) { $0["handle"] is [String: Any] } ?? app.debugState()
        let handleRect = (state["handle"] as? [String: Any]).flatMap { app.screenRect($0) }
        findings["handle_points"] = handleRect.map { ["width": $0.width, "height": $0.height] } ?? NSNull()
        if let handleRect, let next = app.block(1, in: state) {
            let writesBefore = lastWriteNumber()
            let from = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: handleRect.midX, dy: handleRect.midY))
            let to = app.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: handleRect.midX, dy: next.maxY + 6))
            from.press(forDuration: 1.0, thenDragTo: to)
            let moved = waitForWrite(after: writesBefore) { write in
                guard let order = write["order"] as? [String] else { return false }
                return order.count == blockCount && order.count >= 2 && order[0].hasSuffix("-1") && order[1].hasSuffix("-0")
                    && (write["ids"] as? [String] ?? []).isEmpty
            }
            findings["long_press_block_move"] = [
                "ok": moved != nil, "write": moved ?? NSNull(), "drag_to_y": next.maxY + 6,
            ] as [String: Any]
        } else {
            findings["long_press_block_move"] = ["ok": false, "reason": "no block handle appeared after touching the block"] as [String: Any]
        }
        screenshot("3-move")
        XCTAssertTrue(
            (findings["long_press_block_move"] as? [String: Any])?["ok"] as? Bool == true,
            "long press and drag did not emit an order-only write for the move"
        )
    }

    private func lastWriteNumber() -> Int { app.debugWrites().last?["n"] as? Int ?? 0 }

    private func waitForWrite(after count: Int, timeout: TimeInterval = 15, matching: ([String: Any]) -> Bool) -> [String: Any]? {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            if let hit = app.debugWrites().filter({ ($0["n"] as? Int ?? 0) > count }).first(where: matching) { return hit }
            Thread.sleep(forTimeInterval: 0.3)
        }
        return nil
    }
}
