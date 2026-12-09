import AppKit
import XCTest
@testable import Basa

final class RepeatReportTests: XCTestCase {
    func testTheRequestCarriesTheLocalDayAndTheZoneOffset() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try XCTUnwrap(TimeZone(identifier: "Asia/Seoul"))
        // 2026-11-17 23:30 UTC is 2026-11-18 08:30 in Seoul
        let now = Date(timeIntervalSince1970: 1_794_958_200)
        let json = RepeatRunner.request(now: now, calendar: calendar)
        let request = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
        XCTAssertEqual(request["type"] as? String, "execute")
        XCTAssertNotNil(request["bases"] as? [String: Any])
        let command = try XCTUnwrap((request["commands"] as? [[String: Any]])?.first)
        XCTAssertEqual(command["type"] as? String, "templates.runDue")
        XCTAssertEqual(command["today"] as? String, "2026-11-18")
        XCTAssertEqual(command["tzOffsetMinutes"] as? Int, 540)
        XCTAssertEqual(command["now"] as? Double, now.timeIntervalSince1970 * 1000)
    }

    func testAResultThatMadeOnePageSaysWhichAndSeveralSaySHowMany() throws {
        let one = try XCTUnwrap(RepeatReport.parse(#"{"type":"commandResult","commandId":"x","ok":true,"repeat":{"made":[{"templateId":"t","pageId":"p","period":"2026-11-16","title":"Review 2026-11-18"}],"recorded":[],"skipped":[],"failed":[],"repeatOrphans":[]}}"#))
        XCTAssertEqual(one.made, [RepeatReport.Page(templateID: "t", pageID: "p", period: "2026-11-16", title: "Review 2026-11-18")])
        XCTAssertEqual(one.message, "Made “Review 2026-11-18” from its repeating template.")
        let page = #"{"templateId":"t","pageId":"p","period":"d","title":"T"}"#
        let many = try XCTUnwrap(RepeatReport.parse(#"{"ok":true,"repeat":{"made":[\#(page),\#(page),\#(page)]}}"#))
        XCTAssertEqual(many.message, "Made 3 pages from repeating templates.")
    }

    func testARunThatMadeNothingHasNothingToSay() throws {
        let none = try XCTUnwrap(RepeatReport.parse(#"{"ok":true,"repeat":{"made":[],"recorded":[{"templateId":"t","pageId":"p","period":"d","title":"T"}],"skipped":[],"failed":[],"repeatOrphans":[]}}"#))
        XCTAssertNil(none.message, "a page found by its marker is recorded without a word")
        XCTAssertEqual(none.recorded.count, 1)
        let plain = try XCTUnwrap(RepeatReport.parse(#"{"ok":true,"revisions":{},"repeat":null}"#))
        XCTAssertNil(plain.message)
    }

    func testAFailureASkippedTemplateAndAnOrphanAreSaid() throws {
        let failed = try XCTUnwrap(RepeatReport.parse(#"{"ok":false,"failedIndex":0,"error":"disk full","repeat":{"made":[],"failed":[{"templateId":"t","error":"disk full"}],"skipped":[{"templateId":"u","reason":"repeat_into_missing"}],"repeatOrphans":[{"templateId":"t","id":"o","path":"Work/Review 2026-11-11","title":"Review 2026-11-11"}]}}"#))
        let message = try XCTUnwrap(failed.message)
        XCTAssertTrue(message.contains("could not make its page: disk full"), message)
        XCTAssertTrue(message.contains("the page it repeats into is not in the vault"), message)
        XCTAssertTrue(message.contains("Work/Review 2026-11-11"), message)
        XCTAssertNil(failed.error, "the failure is named by its step")
        // a refusal of the whole command (no step to blame) is shown as it is
        let refused = try XCTUnwrap(RepeatReport.parse(#"{"ok":false,"failedIndex":0,"error":"today is not a date written YYYY-MM-DD","repeat":null}"#))
        XCTAssertEqual(refused.message, "today is not a date written YYYY-MM-DD")
        XCTAssertNil(RepeatReport.parse("not json"))
    }
}

final class RepeatSettingsTests: XCTestCase {
    private var suites: [String] = []

    override func tearDown() {
        suites.forEach { UserDefaults(suiteName: $0)?.removePersistentDomain(forName: $0) }
    }

    /// A device: its own UserDefaults, so its own id.
    private func device() throws -> UserDefaults {
        let name = "RepeatSettingsTests." + UUID().uuidString
        suites.append(name)
        return try XCTUnwrap(UserDefaults(suiteName: name))
    }

    private func mirror(templatesExtra: [String: Any]? = [:]) -> String {
        var entries: [[String: Any]] = [["id": "p1", "title": "Plain", "parent": NSNull(), "kind": "page", "extra": [String: Any]()]]
        if let templatesExtra {
            entries.append(["id": "tpls", "title": "Templates", "parent": NSNull(), "kind": "templates", "extra": templatesExtra])
        }
        return String(decoding: try! JSONSerialization.data(withJSONObject: entries), as: UTF8.self)
    }

    private final class Requests: @unchecked Sendable {
        private let lock = NSLock()
        private var all: [String] = []
        var requests: [String] { lock.withLock { all } }
        func record(_ json: String) -> String {
            lock.withLock { all.append(json) }
            return #"{"type":"commandResult","commandId":"x","ok":true,"revisions":{},"writePaths":[]}"#
        }
    }

    private func command(_ request: String) throws -> [String: Any] {
        let object = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(request.utf8)) as? [String: Any])
        return try XCTUnwrap((object["commands"] as? [[String: Any]])?.first)
    }

    func testADeviceWithAnotherIdIsNotTheScheduler() async throws {
        let first = try device(), second = try device()
        let id = RepeatSettings.deviceID(defaults: first)
        XCTAssertNotEqual(id, RepeatSettings.deviceID(defaults: second))
        XCTAssertEqual(RepeatSettings.deviceID(defaults: first), id, "the id is stable")
        let named = mirror(templatesExtra: ["repeatScheduler": id])
        let firstIsScheduler = await RepeatSettings.isScheduler(mirror: { named }, defaults: first)
        let secondIsScheduler = await RepeatSettings.isScheduler(mirror: { named }, defaults: second)
        XCTAssertTrue(firstIsScheduler)
        XCTAssertFalse(secondIsScheduler)
        // no key, or no Templates page: nobody makes pages
        for bare in [mirror(), mirror(templatesExtra: nil)] {
            let none = await RepeatSettings.isScheduler(mirror: { bare }, defaults: first)
            XCTAssertFalse(none)
        }
    }

    func testTheDeviceThatIsNotTheSchedulerMakesNothingAndReadingWritesNothing() async throws {
        let other = try device()
        let requests = Requests()
        let named = mirror(templatesExtra: ["repeatScheduler": "some-other-device"])
        let runner = await RepeatRunner(
            execute: { requests.record($0) },
            isOn: { await RepeatSettings.isScheduler(mirror: { named }, defaults: other) }, onReport: { _ in }
        )
        let report = await runner.run()
        XCTAssertNil(report)
        XCTAssertTrue(requests.requests.isEmpty, "no templates.runDue, and nothing else was written to open or check the vault")
    }

    func testTurningTheToggleOnWritesTheKeyOnTheTemplatesPageAndTakesOver() async throws {
        let defaults = try device()
        let requests = Requests()
        let before = mirror(templatesExtra: ["repeatScheduler": "some-other-device", "note": "kept"])
        let done = await RepeatSettings.setScheduler(true, mirror: { before }, execute: { requests.record($0) }, defaults: defaults)
        XCTAssertTrue(done)
        let sent = try command(try XCTUnwrap(requests.requests.first))
        XCTAssertEqual(sent["type"] as? String, "page.setFields")
        XCTAssertEqual(sent["id"] as? String, "tpls")
        let extra = try XCTUnwrap(sent["extra"] as? [String: Any])
        XCTAssertEqual(extra["repeatScheduler"] as? String, RepeatSettings.deviceID(defaults: defaults))
        XCTAssertEqual(extra["note"] as? String, "kept")
    }

    func testTurningTheToggleOffRemovesOnlyItsOwnKey() async throws {
        let defaults = try device()
        let id = RepeatSettings.deviceID(defaults: defaults)
        let requests = Requests()
        let mine = mirror(templatesExtra: ["repeatScheduler": id, "note": "kept"])
        let off = await RepeatSettings.setScheduler(false, mirror: { mine }, execute: { requests.record($0) }, defaults: defaults)
        XCTAssertTrue(off)
        let extra = try XCTUnwrap(try command(try XCTUnwrap(requests.requests.first))["extra"] as? [String: Any])
        XCTAssertNil(extra["repeatScheduler"])
        XCTAssertEqual(extra["note"] as? String, "kept")
        // another device's key is left alone
        let theirs = mirror(templatesExtra: ["repeatScheduler": "some-other-device"])
        _ = await RepeatSettings.setScheduler(false, mirror: { theirs }, execute: { requests.record($0) }, defaults: defaults)
        XCTAssertEqual(requests.requests.count, 1)
    }

    func testAVaultWithNoTemplatesPageCannotChooseAScheduler() async throws {
        let requests = Requests()
        let bare = mirror(templatesExtra: nil)
        let done = await RepeatSettings.setScheduler(true, mirror: { bare }, execute: { requests.record($0) }, defaults: try device())
        XCTAssertFalse(done)
        XCTAssertTrue(requests.requests.isEmpty)
    }
}

@MainActor
final class RepeatRunnerTests: XCTestCase {
    private final class Calls: @unchecked Sendable {
        private let lock = NSLock()
        private var requests: [String] = []
        var gate: CheckedContinuation<Void, Never>?
        var count: Int { lock.withLock { requests.count } }
        var all: [String] { lock.withLock { requests } }
        func record(_ request: String) { lock.withLock { requests.append(request) } }
    }

    private static let okResult = #"{"type":"commandResult","commandId":"x","ok":true,"repeat":{"made":[{"templateId":"t","pageId":"p","period":"d","title":"Made"}],"recorded":[],"skipped":[],"failed":[],"repeatOrphans":[]}}"#

    private func runner(_ calls: Calls, on: @escaping () -> Bool = { true }, reports: @escaping (RepeatReport) -> Void = { _ in }) -> RepeatRunner {
        RepeatRunner(
            execute: { request in
                calls.record(request)
                return Self.okResult
            },
            isOn: on, onReport: reports
        )
    }

    private func wait(_ condition: () -> Bool) async {
        for _ in 0..<200 where !condition() { try? await Task.sleep(for: .milliseconds(10)) }
    }

    func testADeviceThatIsNotTheSchedulerSendsNothing() async {
        let calls = Calls()
        let result = await runner(calls, on: { false }).run()
        XCTAssertNil(result)
        XCTAssertEqual(calls.count, 0)
    }

    func testARunSendsTheCommandAndReportsWhatWasMade() async {
        let calls = Calls()
        var heard: [RepeatReport] = []
        let report = await runner(calls, reports: { heard.append($0) }).run()
        XCTAssertEqual(calls.count, 1)
        XCTAssertTrue(calls.all[0].contains("templates.runDue"))
        XCTAssertEqual(report?.made.map(\.title), ["Made"])
        XCTAssertEqual(heard.count, 1)
    }

    func testTheToggleTakesEffectAtTheNextRunWithoutRestartingTheRunner() async {
        let calls = Calls()
        var on = false
        let runner = runner(calls, on: { on })
        await runner.run()
        XCTAssertEqual(calls.count, 0)
        on = true
        await runner.run()
        XCTAssertEqual(calls.count, 1)
    }

    func testARunThatArrivesDuringARunIsFoldedIntoOneMoreRun() async {
        let calls = Calls()
        let started = expectation(description: "the first run started")
        let runner = RepeatRunner(
            execute: { request in
                calls.record(request)
                if calls.count == 1 {
                    started.fulfill()
                    await withCheckedContinuation { calls.gate = $0 }
                }
                return Self.okResult
            },
            isOn: { true }, onReport: { _ in }
        )
        let first = Task { await runner.run() }
        await fulfillment(of: [started], timeout: 5)
        // a wake and a day change that come while the first run waits
        let second = await runner.run()
        XCTAssertNil(second, "a run during a run does not start another at once")
        XCTAssertEqual(calls.count, 1)
        calls.gate?.resume()
        _ = await first.value
        XCTAssertEqual(calls.count, 2, "the folded request ran once after the first")
    }

    func testStartRunsAtOnceAndAgainOnWakeAndOnTheDayChange() async {
        let calls = Calls()
        let runner = runner(calls)
        runner.start()
        await wait { calls.count >= 1 }
        XCTAssertEqual(calls.count, 1, "vault open")
        NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.didWakeNotification, object: nil)
        await wait { calls.count >= 2 }
        XCTAssertEqual(calls.count, 2, "wake")
        NotificationCenter.default.post(name: .NSCalendarDayChanged, object: nil)
        await wait { calls.count >= 3 }
        XCTAssertEqual(calls.count, 3, "a new local day")
        runner.stop()
        NSWorkspace.shared.notificationCenter.post(name: NSWorkspace.didWakeNotification, object: nil)
        try? await Task.sleep(for: .milliseconds(200))
        XCTAssertEqual(calls.count, 3, "stopped: a vault that was left runs nothing")
    }
}
