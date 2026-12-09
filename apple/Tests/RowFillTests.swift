import AppKit
import SwiftUI
import XCTest
@testable import Basa

/// The one fill every row of the shell uses, and the rule that the keyboard's ring is for the keyboard.
@MainActor
final class RowFillTests: XCTestCase {
    private func resolved(_ color: Color) -> Color.Resolved { color.resolve(in: EnvironmentValues()) }

    func testASelectedRowIsTheAccentAtTheSelectionOpacityWhateverThePointerDoes() {
        let accent = Color(.sRGB, red: 0.2, green: 0.4, blue: 0.8)
        for (hovered, pressed) in [(false, false), (true, false), (true, true)] {
            let fill = resolved(RowFill.color(isSelected: true, hovered: hovered, pressed: pressed, accent: accent))
            XCTAssertEqual(Double(fill.opacity), selectedRowOpacity, accuracy: 0.005, "hovered \(hovered), pressed \(pressed)")
            XCTAssertEqual(fill.red, resolved(accent).red, accuracy: 0.005)
            XCTAssertEqual(fill.blue, resolved(accent).blue, accuracy: 0.005)
        }
    }

    func testAnUnselectedRowHasTheOneGreyUnderThePointerAndAStrongerOneWhilePressed() {
        let accent = Color.red
        let ink = Color.white
        XCTAssertEqual(Double(resolved(RowFill.color(isSelected: false, hovered: false, accent: accent, ink: ink)).opacity), 0)
        let hover = resolved(RowFill.color(isSelected: false, hovered: true, accent: accent, ink: ink))
        XCTAssertEqual(Double(hover.opacity), hoverRowOpacity, accuracy: 0.005)
        XCTAssertEqual(hover.green, resolved(ink).green, accuracy: 0.005, "grey, not the accent")
        let pressed = resolved(RowFill.color(isSelected: false, hovered: true, pressed: true, accent: accent, ink: ink))
        XCTAssertEqual(Double(pressed.opacity), pressedRowOpacity, accuracy: 0.005)
    }

    func testTheRingFollowsTheLastInputNotTheFocus() {
        func post(_ event: NSEvent?) { if let event { NSApp.sendEvent(event) } }
        let key = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                   windowNumber: 0, context: nil, characters: "\t", charactersIgnoringModifiers: "\t", isARepeat: false, keyCode: 48)
        let click = NSEvent.mouseEvent(with: .leftMouseDown, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                       windowNumber: 0, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)
        post(key)
        XCTAssertTrue(InputModality.shared.isKeyboard, "a key shows the ring on the focused view")
        post(click)
        XCTAssertFalse(InputModality.shared.isKeyboard, "a click that moved the focus does not")
    }
}
