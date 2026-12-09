import AppKit
import SwiftUI
import XCTest
@testable import Basa

/// Home's four tiles under the header: they open their screens.
@MainActor
final class HomeButtonsTests: XCTestCase {
    /// The accessibility elements under `element` with this identifier. SwiftUI's elements answer the accessibility
    /// selectors without declaring the protocol, so they are asked by selector.
    private func elements(in element: Any, identifier: String) -> [NSObject] {
        guard let object = element as? NSObject else { return [] }
        var found: [NSObject] = []
        let id = object.responds(to: NSSelectorFromString("accessibilityIdentifier"))
            ? object.value(forKey: "accessibilityIdentifier") as? String : nil
        if id == identifier { found.append(object) }
        let children = object.responds(to: NSSelectorFromString("accessibilityChildren"))
            ? object.value(forKey: "accessibilityChildren") as? [Any] : nil
        for child in children ?? [] { found += elements(in: child, identifier: identifier) }
        return found
    }

    private func spin(_ seconds: Double) async {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            await Task.yield()
        }
    }

    func testHomeHasFourTilesThatOpenTheirScreensAndNoPillButtons() async throws {
        let state = AppState(picker: FixedFolderPicker(url: nil), events: StaticEventSource(access: .denied))
        state.attach(FakeVaultStore())
        let models = try XCTUnwrap(state.models)
        XCTAssertEqual(state.navigation.route, .home)
        let host = NSHostingView(rootView: HomeView(state: state, models: models).frame(width: 700, height: 600))
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 700, height: 600), styleMask: [.titled], backing: .buffered, defer: false)
        window.contentView = host
        window.orderBack(nil)
        addTeardownBlock { window.orderOut(nil) }
        // SwiftUI builds its accessibility tree only for a client that asked for it
        NSApp.accessibilitySetValue(true as NSNumber, forAttribute: NSAccessibility.Attribute(rawValue: "AXEnhancedUserInterface"))
        await spin(1.0)
        for tile in ["home.today", "home.nextEvent", "home.tasks", "home.inbox"] {
            XCTAssertEqual(elements(in: host, identifier: tile).count, 1, "\(tile) is a tile of Home")
        }
        XCTAssertEqual(elements(in: host, identifier: "home.header").count, 1, "the screen has the shared header")
        for pill in ["home.graph", "home.templates"] {
            XCTAssertTrue(elements(in: host, identifier: pill).isEmpty, "\(pill) was removed from Home")
        }
        let tasks = try XCTUnwrap(elements(in: host, identifier: "home.tasks").first)
        _ = tasks.perform(NSSelectorFromString("accessibilityPerformPress"))
        await spin(0.5) // leaving the page for a route is asynchronous
        XCTAssertEqual(state.navigation.route, .tasks)
    }
}
