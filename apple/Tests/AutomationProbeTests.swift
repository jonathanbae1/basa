#if os(macOS)
import XCTest
@testable import Basa

/// The probe's first step makes sure a page is shown. It must not move a route that already shows one: with a tab restored on a
/// page, a first step sent after the person pressed New page took the new page back to the restored one (and the leave
/// trashed the untouched new page), so a scenario measured its own instrument.
@MainActor
final class AutomationProbeTests: XCTestCase {
    private func node(_ id: String, _ title: String) -> PageNode {
        PageNode(id: id, parentID: nil, path: "\(title).md", title: title, icon: nil, kind: .page, depth: 0, hasFile: true)
    }

    private var pages: [PageNode] { [node("a", "Alpha"), node("b", "Beta")] }

    func testAShownPageStaysWhenTheFirstStepNamesNone() throws {
        XCTAssertNil(try AutomationProbe.firstStepPage(named: nil, shown: "new", in: pages))
    }

    func testTheFirstPageIsShownWhenNoPageIsAndNoneIsNamed() throws {
        XCTAssertEqual(try AutomationProbe.firstStepPage(named: nil, shown: nil, in: pages), "a")
    }

    func testANamedPageIsShownByPathTitleOrIDWhateverIsShown() throws {
        XCTAssertEqual(try AutomationProbe.firstStepPage(named: "Beta", shown: "a", in: pages), "b")
        XCTAssertEqual(try AutomationProbe.firstStepPage(named: "Beta.md", shown: nil, in: pages), "b")
        XCTAssertEqual(try AutomationProbe.firstStepPage(named: "b", shown: "a", in: pages), "b")
    }

    func testAnUnknownNameFallsBackToTheFirstPage() throws {
        XCTAssertEqual(try AutomationProbe.firstStepPage(named: "Missing", shown: "b", in: pages), "a")
    }

    func testAVaultWithoutPagesRefusesWhenAPageIsNeeded() {
        XCTAssertThrowsError(try AutomationProbe.firstStepPage(named: nil, shown: nil, in: []))
        XCTAssertNil(try? AutomationProbe.firstStepPage(named: nil, shown: "x", in: []), "a shown page needs no selection")
    }
}
#endif
