#if os(macOS)
import AppKit
import WebKit

/// App-local input for the Mac harness. Korean keys use an unposted private-source CGEvent wrapped
/// as an NSEvent; drags are posted only to this application's event queue.
@MainActor
enum MacInput {
    /// ANSI key codes of the characters the harness types.
    static let keyCodes: [Character: UInt16] = [
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11,
        "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "o": 31, "u": 32, "i": 34, "p": 35,
        "l": 37, "j": 38, "k": 40, "n": 45, "m": 46, " ": 49, ",": 43, ".": 47,
    ]

    static func prepareProbeWindow(_ window: NSWindow) {
        window.collectionBehavior.insert([.canJoinAllSpaces, .fullScreenAuxiliary])
        window.level = .floating
        window.orderFrontRegardless()
        NSApp.activate()
        window.makeKeyAndOrderFront(nil)
    }

    static func prepare(_ window: NSWindow, webView: WKWebView) {
        NSApp.activate()
        window.makeKeyAndOrderFront(nil)
        window.makeFirstResponder(webView)
    }

    /// The event number of every mouse event the harness posts. The probe window floats over every space, so the
    /// user's pointer crossing it reaches the web view as well; one such move between a hover and a press clears
    /// the column handle prosemirror-tables sets on hover, and a table drag then changes nothing.
    static let probeEventNumber = 0x4D34
    private static var hardwareMouseMonitor: Any?

    /// While the probe drives the app, drops the mouse moves, presses, drags and scrolls it did not post. Enter and
    /// exit events pass: AppKit hands a posted move only to the tracking areas it saw the pointer enter, so without
    /// them the probe's own hovers stop reaching the web view.
    static func ignoreHardwareMouse() {
        guard hardwareMouseMonitor == nil else { return }
        let mask: NSEvent.EventTypeMask = [
            .mouseMoved, .scrollWheel,
            .leftMouseDown, .leftMouseUp, .leftMouseDragged, .rightMouseDown, .rightMouseUp, .rightMouseDragged,
            .otherMouseDown, .otherMouseUp, .otherMouseDragged,
        ]
        hardwareMouseMonitor = NSEvent.addLocalMonitorForEvents(matching: mask) { event in
            // the harness posts no scroll events, and a scroll event has no event number to read
            event.type != .scrollWheel && event.eventNumber == probeEventNumber ? event : nil
        }
    }

    /// Click at a page coordinate, optionally delivering a double click.
    static func click(at point: CGPoint, in webView: WKWebView, clickCount: Int = 1, right: Bool = false) {
        guard let window = webView.window else { return }
        let location = webView.convert(point, to: nil)
        let types: [NSEvent.EventType] = right ? [.rightMouseDown, .rightMouseUp] : [.leftMouseDown, .leftMouseUp]
        for count in 1...clickCount {
            for type in types {
                if let event = NSEvent.mouseEvent(
                    with: type, location: location, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, eventNumber: probeEventNumber, clickCount: count, pressure: 1
                ) {
                    NSApp.postEvent(event, atStart: false)
                }
            }
        }
    }

    static func hover(at point: CGPoint, in webView: WKWebView) async throws {
        guard let window = webView.window,
              let event = NSEvent.mouseEvent(with: .mouseMoved, location: webView.convert(point, to: nil),
                  modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                  context: nil, eventNumber: probeEventNumber, clickCount: 0, pressure: 0) else {
            throw CocoaError(.coderInvalidValue)
        }
        NSApp.postEvent(event, atStart: false)
        try await Task.sleep(for: .milliseconds(100))
    }

    /// Types `text` one key at a time, `intervalMs` apart. Returns how many characters were sent.
    static func type(_ text: String, into window: NSWindow, intervalMs: Int) async -> Int {
        var sent = 0
        for character in text {
            guard let code = keyCodes[character] else { continue }
            let string = String(character)
            for type in [NSEvent.EventType.keyDown, .keyUp] {
                if let event = NSEvent.keyEvent(
                    with: type, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, characters: string,
                    charactersIgnoringModifiers: string, isARepeat: false, keyCode: code
                ) {
                    window.sendEvent(event)
                }
            }
            sent += 1
            try? await Task.sleep(for: .milliseconds(intervalMs))
        }
        return sent
    }

    static let fullKeyCodes: [Character: UInt16] = [
        "a": 0, "s": 1, "d": 2, "f": 3, "h": 4, "g": 5, "z": 6, "x": 7, "c": 8, "v": 9, "b": 11,
        "q": 12, "w": 13, "e": 14, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "3": 20, "4": 21,
        "6": 22, "5": 23, "=": 24, "9": 25, "7": 26, "-": 27, "8": 28, "0": 29, "]": 30, "o": 31,
        "u": 32, "[": 33, "i": 34, "p": 35, "l": 37, "j": 38, "'": 39, "k": 40, ";": 41, "\\": 42,
        ",": 43, "/": 44, "n": 45, "m": 46, ".": 47, " ": 49,
    ]

    static func press(keyCode: UInt16, characters: String, modifiers: NSEvent.ModifierFlags = [], in window: NSWindow) {
        for type in [NSEvent.EventType.keyDown, .keyUp] {
            if let event = NSEvent.keyEvent(with: type, location: .zero, modifierFlags: modifiers,
                timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, characters: characters, charactersIgnoringModifiers: characters,
                isARepeat: false, keyCode: keyCode) {
                window.sendEvent(event)
            }
        }
    }

    static func pressBacked(keyCode: UInt16, shift: Bool, in window: NSWindow) -> Bool {
        let source = CGEventSource(stateID: .privateState)
        for down in [true, false] {
            guard let cg = CGEvent(keyboardEventSource: source, virtualKey: keyCode, keyDown: down) else { return false }
            if shift { cg.flags.insert(.maskShift) }
            guard let event = NSEvent(cgEvent: cg) else { return false }
            window.sendEvent(event)
        }
        return true
    }

    /// Presses at `from`, moves to `to` in 20 steps and releases. A move to `from` goes first, in the same turn as
    /// the press so no other event can come between them: a page that arms a drag on hover (a table's column
    /// border) is armed whatever reached it before.
    static func drag(from: CGPoint, to: CGPoint, in webView: WKWebView) async throws {
        guard let window = webView.window else { throw CocoaError(.fileNoSuchFile) }
        func post(_ type: NSEvent.EventType, _ point: CGPoint) throws {
            let pressed = type == .leftMouseDown || type == .leftMouseDragged
            guard let event = NSEvent.mouseEvent(with: type, location: webView.convert(point, to: nil),
                modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                context: nil, eventNumber: probeEventNumber, clickCount: type == .mouseMoved ? 0 : 1, pressure: pressed ? 1 : 0)
            else { throw CocoaError(.coderInvalidValue) }
            NSApp.postEvent(event, atStart: false)
        }
        try post(.mouseMoved, from)
        try post(.leftMouseDown, from)
        try await Task.sleep(for: .milliseconds(20))
        for i in 1...20 {
            let f = CGFloat(i) / 20
            try post(.leftMouseDragged, CGPoint(x: from.x + (to.x - from.x) * f, y: from.y + (to.y - from.y) * f))
            try await Task.sleep(for: .milliseconds(20))
        }
        try post(.leftMouseUp, to)
        try await Task.sleep(for: .milliseconds(100))
    }
}
#endif
