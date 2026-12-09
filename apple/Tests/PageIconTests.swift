import XCTest
@testable import Basa

/// Which page icons the shell draws as the page's own, and which fall back to the line icon of the page's kind.
final class PageIconTests: XCTestCase {
    func testAChosenIconIsDrawn() {
        for icon in ["😀", "📘", "❤️", "👍🏽", "🇰🇷", "Hi", "📃"] {
            XCTAssertEqual(PageIcon.own(icon), icon, icon)
        }
    }

    func testNoIconAndABlankOneAreNotDrawn() {
        XCTAssertNil(PageIcon.own(nil))
        XCTAssertNil(PageIcon.own(""))
        XCTAssertNil(PageIcon.own("  "))
    }

    /// The document emoji of a page imported from Notion is not an icon its author chose, with or without the emoji selector.
    func testTheImportedDocumentEmojiIsNotDrawn() {
        XCTAssertNil(PageIcon.own("📄"))
        XCTAssertNil(PageIcon.own("📄\u{FE0F}"))
        XCTAssertNil(PageIcon.own(" 📄 "))
    }
}
