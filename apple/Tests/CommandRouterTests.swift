import XCTest
@testable import Basa

@MainActor
final class CommandRouterTests: XCTestCase {
    func testBatchesWaitForPriorDeliveryAndRemainInArrivalOrder() async {
        let queue = CommandBatchQueue()
        let firstStarted = expectation(description: "first started")
        let completed = expectation(description: "all delivered")
        var events: [String] = []
        var release: CheckedContinuation<Void, Never>?

        queue.enqueue {
            events.append("execute 1")
            firstStarted.fulfill()
            await withCheckedContinuation { release = $0 }
            events.append("result 1")
            events.append("mirror 1")
            return .applied
        }
        queue.enqueue {
            events.append("execute 2")
            events.append("result 2")
            events.append("mirror 2")
            completed.fulfill()
            return .applied
        }
        await fulfillment(of: [firstStarted], timeout: 2)
        XCTAssertEqual(events, ["execute 1"])
        release?.resume()
        await fulfillment(of: [completed], timeout: 2)
        XCTAssertEqual(events, ["execute 1", "result 1", "mirror 1", "execute 2", "result 2", "mirror 2"])
    }

    // Leaving with a command pending: a drain returns only after every queued and running batch was delivered

    func testDrainWaitsForTheRunningAndTheQueuedBatch() async {
        let queue = CommandBatchQueue()
        let gate = Gate()
        var events: [String] = []
        queue.enqueue { await gate.wait(); events.append("delivered 1"); return .applied }
        queue.enqueue { events.append("delivered 2"); return .applied }
        XCTAssertTrue(queue.hasPending)

        var drained: CommandDrain?
        let drain = Task { @MainActor in
            drained = await queue.drain(timeout: .seconds(5))
            events.append("drained")
        }
        try? await Task.sleep(for: .milliseconds(80))
        XCTAssertNil(drained, "the drain returned while a batch was still running")
        XCTAssertTrue(queue.hasPending)

        gate.open()
        await drain.value
        XCTAssertEqual(events, ["delivered 1", "delivered 2", "drained"])
        XCTAssertEqual(drained, CommandDrain(waited: true, refusal: nil, standing: nil, timedOut: false))
        XCTAssertFalse(queue.hasPending)
    }

    func testDrainOfAnEmptyQueueReturnsAtOnce() async {
        let queue = CommandBatchQueue()
        let drained = await queue.drain(timeout: .seconds(5))
        XCTAssertEqual(drained, CommandDrain())
    }

    func testDrainReportsARefusalThatFinishedDuringIt() async {
        let queue = CommandBatchQueue()
        let gate = Gate()
        queue.enqueue { await gate.wait(); return .refused("The vault is locked.") }
        queue.enqueue { .applied }
        let drain = Task { @MainActor in await queue.drain(timeout: .seconds(5)) }
        try? await Task.sleep(for: .milliseconds(30))
        gate.open()
        let drained = await drain.value
        XCTAssertEqual(drained.refusal, "The vault is locked.")
        XCTAssertTrue(drained.waited)
        XCTAssertNil(drained.standing, "a successful batch after the refusal is the most recent result")
    }

    func testARefusalBeforeTheDrainIsOnlyStanding() async {
        let queue = CommandBatchQueue()
        queue.enqueue { .refused("Refused.") }
        let first = await queue.drain(timeout: .seconds(5))
        XCTAssertEqual(first.refusal, "Refused.")
        let second = await queue.drain(timeout: .seconds(5))
        XCTAssertNil(second.refusal, "a refusal is reported by the drain that waited for it, not by a later one")
        XCTAssertFalse(second.waited)
        XCTAssertEqual(second.standing, "Refused.")
        queue.enqueue { .applied }
        let third = await queue.drain(timeout: .seconds(5))
        XCTAssertNil(third.standing)
    }

    func testDrainGivesUpAfterItsCapAndTheBatchStillFinishes() async {
        let queue = CommandBatchQueue()
        let gate = Gate()
        var delivered = false
        queue.enqueue { await gate.wait(); delivered = true; return .applied }
        let drained = await queue.drain(timeout: .milliseconds(80))
        XCTAssertTrue(drained.timedOut)
        XCTAssertTrue(queue.hasPending)
        gate.open()
        let later = await queue.drain(timeout: .seconds(5))
        XCTAssertFalse(later.timedOut)
        XCTAssertTrue(delivered)
        XCTAssertFalse(queue.hasPending)
    }

    // The app-level questions: a command with no page body edit still holds quit, window close and page switch.

    func testPendingBatchKeepsTheAppOpenUntilItIsDelivered() async throws {
        let host = PageHost(store: FakeVaultStore(), pageID: "test", onOpenPage: { _, _, _ in }, onOpenTag: { _ in },
                            onOpenToday: { _ in })
        let router = try XCTUnwrap(host.commandRouter)
        let gate = Gate()
        XCTAssertFalse(EditCoordinator.hasOpenPages)
        router.queue.enqueue { await gate.wait(); return .applied }
        XCTAssertTrue(EditCoordinator.hasOpenPages, "a pending batch must keep the quit from terminating")

        var allowed: Bool?
        let leave = Task { @MainActor in
            allowed = await EditCoordinator.leaveAll(.quit)
        }
        try? await Task.sleep(for: .milliseconds(80))
        XCTAssertNil(allowed, "quit completed while a command batch was pending")
        gate.open()
        await leave.value
        XCTAssertEqual(allowed, true)
        XCTAssertFalse(EditCoordinator.hasOpenPages)
    }

    func testRefusedBatchCancelsTheLeaveAndShowsTheError() async throws {
        let host = PageHost(store: FakeVaultStore(), pageID: "test", onOpenPage: { _, _, _ in }, onOpenTag: { _ in },
                            onOpenToday: { _ in })
        let router = try XCTUnwrap(host.commandRouter)
        let gate = Gate()
        router.queue.enqueue { await gate.wait(); return .refused("The vault is locked.") }
        let leave = Task { @MainActor in await EditCoordinator.leaveAll(.windowClose) }
        try? await Task.sleep(for: .milliseconds(30))
        gate.open()
        let allowed = await leave.value
        XCTAssertFalse(allowed)
        let bar = try XCTUnwrap(host.features.compactMap { $0 as? PageStatusBar }.first)
        XCTAssertEqual(bar.state, .error("The vault is locked."))
        XCTAssertFalse(EditCoordinator.hasOpenPages)
    }

    // A tab unloaded or closed while a leave of its page is running lets its page view, and so its host, go.

    func testALeaveInFlightKeepsItsHostWhenThePageViewLetsGo() async throws {
        var host: PageHost? = PageHost(store: FakeVaultStore(), pageID: "test", onOpenPage: { _, _, _ in },
                                       onOpenTag: { _ in }, onOpenToday: { _ in })
        weak var released = host
        let router = try XCTUnwrap(host?.commandRouter)
        let bar = try XCTUnwrap(host?.features.compactMap { $0 as? PageStatusBar }.first)
        let gate = Gate()
        router.queue.enqueue { await gate.wait(); return .refused("The vault is locked.") }
        let leave = Task { @MainActor in await EditCoordinator.leaveAll(.quit) }
        try? await Task.sleep(for: .milliseconds(30))
        host = nil
        XCTAssertNotNil(released, "the leave must hold the host until it ends")
        gate.open()
        let allowed = await leave.value
        XCTAssertFalse(allowed, "the refusal that arrives after the page view went must still cancel the leave")
        XCTAssertEqual(bar.state, .error("The vault is locked."))
        XCTAssertNil(released, "the host is released when the leave ends")
    }

    func testAHostThatIsGoneBeforeItsTurnHasNothingToLeave() async throws {
        let first = PageHost(store: FakeVaultStore(), pageID: "first", onOpenPage: { _, _, _ in }, onOpenTag: { _ in },
                             onOpenToday: { _ in })
        var second: PageHost? = PageHost(store: FakeVaultStore(), pageID: "second", onOpenPage: { _, _, _ in },
                                         onOpenTag: { _ in }, onOpenToday: { _ in })
        weak var released = second
        let router = try XCTUnwrap(first.commandRouter)
        let gate = Gate()
        router.queue.enqueue { await gate.wait(); return .applied }
        // the quit leaves the first page, then the second; the second page's tab is closed in between
        let leave = Task { @MainActor in await EditCoordinator.leaveAll(.quit) }
        try? await Task.sleep(for: .milliseconds(30))
        second = nil
        XCTAssertNil(released, "the second host must be gone while its coordinator waits for its turn")
        gate.open()
        let allowed = await leave.value
        XCTAssertTrue(allowed)
        withExtendedLifetime(first) {}
    }
}
