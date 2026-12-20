import XCTest
@testable import Basa

final class CaptureQueueTests: XCTestCase {
    func testFailedDeliverySurvivesReopenAndIsAcknowledgedOnce() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let queue = CaptureQueue(directory: directory)
        XCTAssertFalse(try queue.drain { _ in XCTFail("Unexpected delivery") })
        let receipt = try CaptureReceipt(text: "Buy milk\n우유 사기", task: true)
        try queue.enqueue(receipt)
        XCTAssertThrowsError(try queue.drain { delivered in
            XCTAssertEqual(delivered.id, receipt.id)
            throw CocoaError(.fileWriteOutOfSpace)
        })
        let reopened = CaptureQueue(directory: directory)
        XCTAssertTrue(try reopened.drain { delivered in
            XCTAssertEqual(delivered.id, receipt.id)
            XCTAssertEqual(delivered.text, receipt.text)
            XCTAssertEqual(delivered.title, "Buy milk")
            XCTAssertTrue(delivered.task)
        })
        XCTAssertFalse(try reopened.drain { _ in XCTFail("Acknowledged twice") })
    }

    func testUnreadableReceiptDoesNotBlockOtherCapturesOrGetDeleted() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let queue = CaptureQueue(directory: directory)
        let receipt = try CaptureReceipt(text: "https://example.org", task: false)
        try queue.enqueue(receipt)
        let invalid = directory.appendingPathComponent("broken.json")
        try Data("{".utf8).write(to: invalid)
        var delivered: [String] = []
        XCTAssertThrowsError(try queue.drain { delivered.append($0.id) })
        XCTAssertEqual(delivered, [receipt.id])
        XCTAssertEqual(try Data(contentsOf: invalid), Data("{".utf8))
        XCTAssertThrowsError(try queue.drain { _ in XCTFail("Replayed a successful delivery") })
    }

    func testInvalidTextCannotEnterQueue() {
        XCTAssertThrowsError(try CaptureReceipt(text: "\n \t", task: false))
        XCTAssertThrowsError(try CaptureReceipt(text: "a\0b", task: false))
    }
}
