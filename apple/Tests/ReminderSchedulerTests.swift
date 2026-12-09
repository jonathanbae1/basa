import XCTest
@testable import Basa

/// A notification center that keeps its requests in memory and answers the permission as the test says.
final class FakeNotificationCenter: NotificationCentering, @unchecked Sendable {
    private let lock = NSLock()
    private var _authorization: ReminderAuthorization
    private let answer: ReminderAuthorization
    private var _requests: [String: ReminderRequest] = [:]
    private var _asked = 0

    /// `authorization` is what the system says before the user is asked; `answer` is what the user says.
    init(authorization: ReminderAuthorization = .notDetermined, answer: ReminderAuthorization = .allowed) {
        _authorization = authorization
        self.answer = answer
    }

    var asked: Int { lock.withLock { _asked } }
    var requests: [ReminderRequest] { lock.withLock { _requests.values.sorted { $0.identifier < $1.identifier } } }

    func authorization() async -> ReminderAuthorization { lock.withLock { _authorization } }

    func requestAuthorization() async -> ReminderAuthorization {
        lock.withLock {
            _asked += 1
            _authorization = answer
            return answer
        }
    }

    func pendingReminders(vaultKey: String) async -> [PendingReminder] {
        let prefix = ReminderReconciler.prefix(vaultKey: vaultKey)
        return lock.withLock {
            _requests.values.filter { $0.identifier.hasPrefix(prefix) }
                .map { PendingReminder(identifier: $0.identifier, fire: $0.fire, title: $0.title, body: $0.body) }
        }
    }

    func add(_ request: ReminderRequest) async throws { lock.withLock { _requests[request.identifier] = request } }
    func remove(identifiers: [String]) { lock.withLock { identifiers.forEach { _requests[$0] = nil } } }
    func setAuthorization(_ value: ReminderAuthorization) { lock.withLock { _authorization = value } }
}

final class ReminderPlanTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 1_800_000_000)
    private let key = ReminderReconciler.vaultKey(path: "/vaults/one")

    private func reminder(_ id: String, page: String = "p1", in seconds: TimeInterval) -> Reminder {
        Reminder(id: id, pageID: page, date: "2027-01-15", at: now.addingTimeInterval(seconds))
    }

    private func plan(
        _ reminders: [Reminder], live: [String: String] = ["p1": "Dentist"], pending: [PendingReminder] = [], canSchedule: Bool = true
    ) -> ReminderPlan {
        ReminderReconciler.plan(
            vaultKey: key, vaultPath: "/vaults/one", reminders: reminders, livePages: live, pending: pending, now: now,
            canSchedule: canSchedule
        )
    }

    private func held(_ request: ReminderRequest) -> PendingReminder {
        PendingReminder(identifier: request.identifier, fire: request.fire, title: request.title, body: request.body)
    }

    func testAFutureReminderOfALivePageIsAddedWithItsVaultAndPage() {
        let result = plan([reminder("a", in: 3600)])
        let request = try? XCTUnwrap(result.add.first)
        XCTAssertEqual(result.add.count, 1)
        XCTAssertEqual(request?.identifier, "basa.reminder.\(key).a")
        XCTAssertEqual(request?.vaultPath, "/vaults/one")
        XCTAssertEqual(request?.pageID, "p1")
        XCTAssertEqual(request?.title, "Dentist")
        XCTAssertEqual(request?.body, "Reminder for 2027-01-15")
        XCTAssertEqual(request?.fire, now.addingTimeInterval(3600))
        XCTAssertTrue(result.remove.isEmpty)
    }

    func testPastRemindersAndRemindersOfTrashedOrGonePagesAreNotAdded() {
        let result = plan([
            reminder("past", in: -60), reminder("now", in: 0), reminder("gone", page: "missing", in: 3600), reminder("ok", in: 3600),
        ])
        XCTAssertEqual(result.add.map(\.identifier), ["basa.reminder.\(key).ok"])
    }

    func testAnUntitledPageGetsAName() {
        XCTAssertEqual(plan([reminder("a", in: 60)], live: ["p1": ""]).add.first?.title, "Untitled")
    }

    func testRequestsWithoutAReminderOrForAPageThatIsGoneAreRemoved() throws {
        let kept = try XCTUnwrap(plan([reminder("a", in: 60)]).add.first)
        let stale = PendingReminder(identifier: "basa.reminder.\(key).deleted", fire: now.addingTimeInterval(10), title: "x", body: "y")
        // the page of `b` was trashed: its reminder stays in the preference, its request goes
        let result = plan([reminder("a", in: 60), reminder("b", page: "trashed", in: 60)], pending: [held(kept), stale, PendingReminder(identifier: "basa.reminder.\(key).b", fire: nil, title: "t", body: "b")])
        XCTAssertTrue(result.add.isEmpty, "a request that is up to date is not added again")
        XCTAssertEqual(result.remove, ["basa.reminder.\(key).b", "basa.reminder.\(key).deleted"])
    }

    func testARestoredPageGetsItsRequestBack() {
        let reminders = [reminder("a", in: 60)]
        XCTAssertTrue(plan(reminders, live: [:]).add.isEmpty)
        XCTAssertEqual(plan(reminders, live: ["p1": "Dentist"]).add.map(\.identifier), ["basa.reminder.\(key).a"])
    }

    func testARequestWithAnotherTimeOrNameIsAddedAgainUnderItsIdentifier() throws {
        let request = try XCTUnwrap(plan([reminder("a", in: 60)]).add.first)
        XCTAssertTrue(plan([reminder("a", in: 60)], pending: [held(request)]).add.isEmpty)
        XCTAssertEqual(plan([reminder("a", in: 120)], pending: [held(request)]).add.map(\.fire), [now.addingTimeInterval(120)])
        XCTAssertEqual(plan([reminder("a", in: 60)], live: ["p1": "Renamed"], pending: [held(request)]).add.map(\.title), ["Renamed"])
    }

    func testNothingIsAddedAndEverythingIsRemovedWhenNotificationsAreOff() throws {
        let request = try XCTUnwrap(plan([reminder("a", in: 60)]).add.first)
        let result = plan([reminder("a", in: 60), reminder("b", in: 90)], pending: [held(request)], canSchedule: false)
        XCTAssertTrue(result.add.isEmpty)
        XCTAssertEqual(result.remove, [request.identifier])
    }

    func testTheOrderOfRequestsFollowsTheirTime() {
        let result = plan([reminder("late", in: 900), reminder("early", in: 60), reminder("tie", in: 60)])
        XCTAssertEqual(result.add.map(\.identifier).map { String($0.split(separator: ".").last!) }, ["early", "tie", "late"])
    }

    func testTheIdentifiersOfOneVaultAreNeverThePrefixOfAnothers() {
        let nested = ReminderReconciler.vaultKey(path: "/a/b")
        let sibling = ReminderReconciler.vaultKey(path: "/a/b.c")
        XCTAssertNotEqual(nested, sibling)
        XCTAssertFalse(ReminderReconciler.identifier(vaultKey: sibling, reminderID: "x").hasPrefix(ReminderReconciler.prefix(vaultKey: nested)))
        XCTAssertEqual(nested.count, 12)
        XCTAssertEqual(nested, ReminderReconciler.vaultKey(path: "/a/b"), "the key is stable")
    }

    func testRemindersAreReadFromThePreferenceAndMalformedRecordsAreSkipped() {
        let list = Reminder.list(in: ["reminders": [
            ["id": "a", "pageId": "p1", "date": "2027-01-15", "at": 1_800_000_000_000.0],
            ["id": "b", "pageId": "p2", "date": "2027-01-16"],
            ["pageId": "p3", "date": "2027-01-16", "at": 5],
            "text",
            ["id": "c", "pageId": "p4", "date": "2027-01-17", "at": 1_800_086_400_000 as Int],
        ]])
        XCTAssertEqual(list.map(\.id), ["a", "c"])
        XCTAssertEqual(list.first?.at, Date(timeIntervalSince1970: 1_800_000_000))
        XCTAssertTrue(Reminder.list(in: [:]).isEmpty)
    }
}

@MainActor
final class ReminderSchedulerTests: XCTestCase {
    private var roots: [URL] = []

    override func tearDown() async throws {
        for root in roots {
            UserDefaults.standard.removeObject(forKey: "basa.preferences." + root.standardizedFileURL.resolvingSymlinksInPath().path)
            try? FileManager.default.removeItem(at: root)
        }
        roots = []
    }

    private func vault() throws -> URL {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent("reminders-" + UUID().uuidString)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        roots.append(root)
        return root
    }

    private func setReminders(_ reminders: [[String: Any]], in root: URL) throws {
        _ = try XCTUnwrap(VaultPreferences(root: root)).update(["reminders": reminders])
    }

    private func record(_ id: String, page: String, at date: Date) -> [String: Any] {
        ["id": id, "pageId": page, "date": "2027-01-15", "at": date.timeIntervalSince1970 * 1000]
    }

    private func nodes(_ pages: [String: String]) -> [PageNode] {
        pages.sorted { $0.key < $1.key }.map {
            PageNode(id: $0.key, parentID: nil, path: $0.value + ".md", title: $0.value, icon: nil, kind: .page, depth: 0, hasFile: true)
        }
    }

    private func reconcile(_ scheduler: ReminderScheduler, root: URL, pages: [String: String], now: Date) async {
        await scheduler.reconcile(root: root, pages: { [self] in nodes(pages) }, now: { now })
    }

    func testThePermissionIsAskedForTheFirstReminderAndTheRequestIsScheduled() async throws {
        let root = try vault()
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let center = FakeNotificationCenter()
        let scheduler = ReminderScheduler(center: center)
        await reconcile(scheduler, root: root, pages: ["p1": "Dentist"], now: now)
        XCTAssertEqual(center.asked, 0, "no reminder yet: nobody is asked")
        try setReminders([record("a", page: "p1", at: now.addingTimeInterval(3600))], in: root)
        await reconcile(scheduler, root: root, pages: ["p1": "Dentist"], now: now)
        XCTAssertEqual(center.asked, 1)
        XCTAssertEqual(center.requests.map(\.pageID), ["p1"])
        XCTAssertEqual(center.requests.first?.vaultPath, root.standardizedFileURL.resolvingSymlinksInPath().path)
        XCTAssertEqual(scheduler.authorization, .allowed)
        XCTAssertNil(scheduler.notice)
        await reconcile(scheduler, root: root, pages: ["p1": "Dentist"], now: now)
        XCTAssertEqual(center.asked, 1, "asked once")
    }

    func testDeniedPermissionSchedulesNothingAndSaysWhy() async throws {
        let root = try vault()
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let center = FakeNotificationCenter(authorization: .denied)
        let scheduler = ReminderScheduler(center: center)
        try setReminders([record("a", page: "p1", at: now.addingTimeInterval(3600))], in: root)
        await reconcile(scheduler, root: root, pages: ["p1": "Dentist"], now: now)
        XCTAssertEqual(center.asked, 0, "a denial is not asked again")
        XCTAssertTrue(center.requests.isEmpty)
        XCTAssertEqual(scheduler.authorization, .denied)
        XCTAssertEqual(scheduler.notice, ReminderScheduler.deniedNotice)
        XCTAssertTrue(ReminderScheduler.deniedNotice.contains("System Settings"))

        // an answer of "no" to the question is the same
        let answered = FakeNotificationCenter(answer: .denied)
        let second = ReminderScheduler(center: answered)
        await reconcile(second, root: root, pages: ["p1": "Dentist"], now: now)
        XCTAssertEqual(answered.asked, 1)
        XCTAssertTrue(answered.requests.isEmpty)
        XCTAssertNotNil(second.notice)
    }

    func testRevokedPermissionRemovesTheRequestsThatWereScheduled() async throws {
        let root = try vault()
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let center = FakeNotificationCenter(authorization: .allowed)
        let scheduler = ReminderScheduler(center: center)
        try setReminders([record("a", page: "p1", at: now.addingTimeInterval(3600))], in: root)
        await reconcile(scheduler, root: root, pages: ["p1": "Dentist"], now: now)
        XCTAssertEqual(center.requests.count, 1)
        center.setAuthorization(.denied)
        await reconcile(scheduler, root: root, pages: ["p1": "Dentist"], now: now)
        XCTAssertTrue(center.requests.isEmpty)
    }

    func testTrashingAPageRemovesItsRequestAndRestoringItBringsItBack() async throws {
        let root = try vault()
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let center = FakeNotificationCenter(authorization: .allowed)
        let scheduler = ReminderScheduler(center: center)
        try setReminders([record("a", page: "p1", at: now.addingTimeInterval(3600)), record("b", page: "p2", at: now.addingTimeInterval(7200))], in: root)
        await reconcile(scheduler, root: root, pages: ["p1": "One", "p2": "Two"], now: now)
        XCTAssertEqual(center.requests.map(\.pageID), ["p1", "p2"])
        await reconcile(scheduler, root: root, pages: ["p2": "Two"], now: now)
        XCTAssertEqual(center.requests.map(\.pageID), ["p2"])
        await reconcile(scheduler, root: root, pages: ["p1": "One", "p2": "Two"], now: now)
        XCTAssertEqual(center.requests.map(\.pageID), ["p1", "p2"])
        // removing the reminder from the preference removes the request
        try setReminders([record("b", page: "p2", at: now.addingTimeInterval(7200))], in: root)
        await reconcile(scheduler, root: root, pages: ["p1": "One", "p2": "Two"], now: now)
        XCTAssertEqual(center.requests.map(\.pageID), ["p2"])
    }

    func testAPageListThatCannotBeReadRemovesNothing() async throws {
        struct Unreadable: Error {}
        let root = try vault()
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let center = FakeNotificationCenter(authorization: .allowed)
        let scheduler = ReminderScheduler(center: center)
        try setReminders([record("a", page: "p1", at: now.addingTimeInterval(3600))], in: root)
        await reconcile(scheduler, root: root, pages: ["p1": "One"], now: now)
        await scheduler.reconcile(root: root, pages: { throw Unreadable() }, now: { now })
        XCTAssertEqual(center.requests.count, 1)
    }

    func testTwoVaultsKeepTheirOwnRequestsAndRouteToTheirOwnVault() async throws {
        let first = try vault(), second = try vault()
        let now = Date(timeIntervalSince1970: 1_800_000_000)
        let center = FakeNotificationCenter(authorization: .allowed)
        let scheduler = ReminderScheduler(center: center)
        try setReminders([record("a", page: "p1", at: now.addingTimeInterval(3600))], in: first)
        try setReminders([record("a", page: "p9", at: now.addingTimeInterval(3600))], in: second)
        await reconcile(scheduler, root: first, pages: ["p1": "One"], now: now)
        await reconcile(scheduler, root: second, pages: ["p9": "Nine"], now: now)
        XCTAssertEqual(center.requests.count, 2, "the same reminder id in two vaults is two requests")
        let byVault = Dictionary(uniqueKeysWithValues: center.requests.map { ($0.vaultPath, $0.pageID) })
        XCTAssertEqual(byVault[first.standardizedFileURL.resolvingSymlinksInPath().path], "p1")
        XCTAssertEqual(byVault[second.standardizedFileURL.resolvingSymlinksInPath().path], "p9")
        // a page trashed in one vault does not touch the other's request
        await reconcile(scheduler, root: first, pages: [:], now: now)
        XCTAssertEqual(center.requests.map(\.pageID), ["p9"])
    }
}
