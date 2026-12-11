import AppKit
import SwiftUI

// New in Basa: the peek at a hidden sidebar, as Arc has it. While the sidebar is hidden
// (`columnVisibility == .detailOnly`), holding the pointer within `SidebarPeek.edgeWidth` (20 pt) of the window's left edge
// for `SidebarPeek.dwell` slides the sidebar in as an overlay over the detail column: the page and the toolbar row do not
// reflow, the panel has a shadow, and it is the same `sidebarColumn` the docked sidebar shows, so the selection and the
// expanded branches are the same model state. The pointer leaving the panel (with a grace margin), Esc, or choosing a
// row or a destination (the route changes) slides it out; the pin button, ⌃⌘S (the system's Toggle Sidebar) or the
// toolbar's sidebar button docks it again. It does not start while a mouse button is down (a drag, a selection) or, in
// full screen, while the pointer is in the band at the top where the menu bar comes down. With Reduce Motion the panel
// appears and disappears without sliding.
//
// `SidebarPeek` is the state machine as a pure type, `SidebarPeekModel` runs its timers and reads the pointer,
// `SidebarPeekLayer` is the overlay. The peek is UI state that column visibility already holds: nothing is stored.
// The pointer is followed without a view in the way of a click: while the sidebar is hidden, the model reads the pointer
// twenty times a second and compares it with the strip (nothing runs while the sidebar is shown, and the page's left
// margin outside the strip is the page's); while the panel is shown it reads it ten times a second, which also sees it leave
// the window by its top or bottom. (An AppKit tracking area and the window's mouse-moved events both missed a pointer that
// arrives in steps.)
//
// The strip is 20 pt wide below the title bar and toolbar row, which a pointer reaches without being at the very edge of
// the screen, and 6 pt inside that row: the window's close, minimize and zoom buttons begin 12 pt from the edge, and a
// pointer going for one of them must not open the sidebar. The toolbar row's tabs and buttons start further in than both.
//
// Accessibility identifiers: `sidebar.peek` (the overlay panel), `sidebar.peek.pin` (the pin button).

/// The peek at a hidden sidebar as a state machine: events in, the phase and one effect out. No timers and no AppKit.
struct SidebarPeek: Equatable, Sendable {
    /// How far from the window's left edge the pointer starts a peek, below the title bar. 20 pt is wide enough to hit
    /// without being at the extreme edge of the screen, and still a thin sliver of the page's left margin, which the
    /// dwell and the latch (a pointer that stays in the strip peeks once) keep from firing during normal work.
    static let edgeWidth: CGFloat = 20
    /// The same inside the title bar and toolbar row, where the traffic lights are: they begin 12 pt from the edge, so
    /// the strip stays at the width that never reached them.
    static let titlebarEdgeWidth: CGFloat = 6

    /// Whether a pointer `x` points from the window's left edge and `fromTop` points below its top is in the strip.
    /// `titlebarHeight` is the height of the title bar and toolbar row, 0 in a window without one.
    static func isInStrip(x: CGFloat, fromTop: CGFloat, titlebarHeight: CGFloat) -> Bool {
        x >= 0 && x <= (fromTop < titlebarHeight ? titlebarEdgeWidth : edgeWidth)
    }
    /// How long the pointer stays at the edge before the sidebar slides in.
    static let dwell: Duration = .milliseconds(150)
    /// How far past the panel the pointer may wander before the panel slides out.
    static let graceMargin: CGFloat = 24
    /// In full screen, how far below the screen's top edge the pointer is on its way to the menu bar and the toolbar.
    static let fullScreenTopBand: CGFloat = 80

    enum Phase: Equatable, Sendable {
        /// The sidebar is shown in its column: nothing is tracked.
        case docked
        /// The sidebar is hidden and the pointer is elsewhere.
        case hidden
        /// The pointer is in the edge strip and the dwell runs.
        case dwelling
        /// The overlay is shown.
        case shown
    }

    /// What the pointer is doing when an event happens.
    struct Pointer: Equatable, Sendable {
        /// The pointer is inside the window, in the strip at its left edge.
        var atEdge = true
        /// A mouse button is down: a drag, a text selection or a drag session of files.
        var buttonsDown = false
        /// A menu of the app is open (one of the panel's menus: the vault, New page, Sort).
        var menuOpen = false
        /// The window is full screen and the pointer is in the band under the screen's top edge.
        var inFullScreenTopBand = false

        var suppressesPeek: Bool { !atEdge || buttonsDown || inFullScreenTopBand }
        var holdsPanelOpen: Bool { buttonsDown || menuOpen }
    }

    enum Event: Equatable, Sendable {
        /// The column visibility changed: the sidebar is now hidden or shown in its column.
        case sidebarHidden(Bool)
        case edgeEntered(Pointer)
        case edgeExited
        case dwellElapsed(Pointer)
        /// The pointer is outside the panel and its grace margin.
        case pointerOutsidePanel(Pointer)
        case escape
        /// A row or a destination was chosen.
        case picked
        /// The pin button: the sidebar is docked again.
        case pin
    }

    /// What the model has to do besides showing the phase.
    enum Effect: Equatable, Sendable {
        case none
        case startDwell
        case cancelDwell
        /// The panel is shown: follow the pointer until it leaves.
        case startWatching
        case stopWatching
        /// Show the sidebar in its column (`columnVisibility = .all`).
        case dock
    }

    private(set) var phase = Phase.docked

    @discardableResult
    mutating func send(_ event: Event) -> Effect {
        switch (phase, event) {
        case (_, .sidebarHidden(let hidden)):
            let before = phase
            if hidden {
                if before == .docked { phase = .hidden }
                return .none
            }
            phase = .docked
            return before == .dwelling ? .cancelDwell : .stopWatching
        case (.hidden, .edgeEntered(let pointer)):
            guard !pointer.suppressesPeek else { return .none }
            phase = .dwelling
            return .startDwell
        case (.dwelling, .edgeExited):
            phase = .hidden
            return .cancelDwell
        case (.dwelling, .dwellElapsed(let pointer)):
            guard !pointer.suppressesPeek else {
                phase = .hidden
                return .none
            }
            phase = .shown
            return .startWatching
        case (.shown, .pointerOutsidePanel(let pointer)):
            // a drag that started in the panel, or a menu of it, may leave the panel's rectangle: it stays until it ends
            guard !pointer.holdsPanelOpen else { return .none }
            phase = .hidden
            return .stopWatching
        case (.shown, .escape), (.shown, .picked):
            phase = .hidden
            return .stopWatching
        case (.shown, .pin):
            phase = .docked
            return .dock
        default:
            return .none
        }
    }
}

/// Runs `SidebarPeek`: the dwell timer, the pointer's state and the watch of the pointer while the panel is shown.
@MainActor @Observable
final class SidebarPeekModel {
    private(set) var peek = SidebarPeek()
    var phase: SidebarPeek.Phase { peek.phase }
    /// The width of the panel's region: the panel, its inset and the grace margin. Set by the layer.
    var regionWidth: CGFloat = 0
    /// Shows the sidebar in its column; set by the window.
    @ObservationIgnored var dock: () -> Void = {}
    @ObservationIgnored weak var window: NSWindow?
    /// Where the pointer is, in screen coordinates; the system's position, except in a test.
    @ObservationIgnored var pointerLocation: () -> CGPoint = { NSEvent.mouseLocation }
    /// Whether the app is the active one; the system's answer, except in a test.
    @ObservationIgnored var appIsActive: () -> Bool = { NSApp.isActive }
    /// The number of the window under a screen point; the system's answer, except in a test.
    @ObservationIgnored var windowNumberAt: (CGPoint) -> Int = { NSWindow.windowNumber(at: $0, belowWindowWithWindowNumber: 0) }
    @ObservationIgnored private var dwellTask: Task<Void, Never>?
    @ObservationIgnored private var watchTask: Task<Void, Never>?
    /// Whether the last look found the pointer in the edge strip.
    @ObservationIgnored private var pointerInStrip = false
    @ObservationIgnored private var edgeTask: Task<Void, Never>?

    func send(_ event: SidebarPeek.Event) {
        switch peek.send(event) {
        case .none: break
        case .startDwell:
            dwellTask?.cancel()
            dwellTask = Task { [weak self] in
                try? await Task.sleep(for: SidebarPeek.dwell)
                guard !Task.isCancelled, let self else { return }
                send(.dwellElapsed(pointer()))
            }
        case .cancelDwell: dwellTask?.cancel()
        case .startWatching: watch()
        case .stopWatching: watchTask?.cancel()
        case .dock: dock()
        }
        // a pointer that is in the strip when a peek ends (Esc, a pick, a suppressed dwell) must leave it and come back before
        // the next one: the strip is latched as entered, so the next look sends nothing until the pointer has left
        if phase == .hidden { pointerInStrip = isInStrip() }
    }

    /// Whether the pointer is in the edge strip of an active window that is the one under it.
    private func isInStrip() -> Bool {
        appIsActive() && pointer().atEdge
    }

    /// While the sidebar is hidden: twenty looks a second at whether the pointer is in the strip. A tracking area and the
    /// window's mouse-moved events both missed a pointer that arrived in steps, and the window stops asking for moved
    /// events once the sidebar's hover rows are gone, so the pointer's position is read, only while the sidebar is hidden.
    func followEdge(_ follow: Bool) {
        edgeTask?.cancel()
        edgeTask = nil
        // a pointer already in the strip when the following starts (the sidebar just hidden, a peek just ended) is latched
        pointerInStrip = follow && isInStrip()
        guard follow else { return }
        edgeTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(50))
                guard !Task.isCancelled, let self else { return }
                let inStrip = isInStrip()
                guard inStrip != pointerInStrip else { continue }
                pointerInStrip = inStrip
                send(inStrip ? .edgeEntered(pointer()) : .edgeExited)
            }
        }
    }

    /// What the pointer is doing now, from the system's pointer position and the window's frame.
    func pointer() -> SidebarPeek.Pointer {
        var pointer = SidebarPeek.Pointer()
        pointer.buttonsDown = NSEvent.pressedMouseButtons != 0
        pointer.menuOpen = NSApp.windows.contains { $0.isVisible && $0.level == .popUpMenu }
        guard let window else { return pointer }
        let at = pointerLocation()
        // in the strip, and the window is what is under the pointer there, not another window in front of it
        let titlebarHeight = window.frame.height - window.contentLayoutRect.maxY
        pointer.atEdge = SidebarPeek.isInStrip(x: at.x - window.frame.minX, fromTop: window.frame.maxY - at.y, titlebarHeight: titlebarHeight)
            && at.y >= window.frame.minY && at.y <= window.frame.maxY
            && windowNumberAt(at) == window.windowNumber
        if window.styleMask.contains(.fullScreen) {
            pointer.inFullScreenTopBand = window.frame.maxY - at.y < SidebarPeek.fullScreenTopBand
        }
        return pointer
    }

    /// The panel's region in screen coordinates: the full height of the window from its left edge.
    private var panelRegion: CGRect? {
        window.map { CGRect(x: $0.frame.minX, y: $0.frame.minY, width: regionWidth, height: $0.frame.height) }
    }

    /// While the panel is shown: ten looks a second at whether the pointer is still in it or its margin.
    private func watch() {
        watchTask?.cancel()
        watchTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(100))
                guard !Task.isCancelled, let self, phase == .shown else { return }
                if let region = panelRegion, !region.contains(pointerLocation()) { send(.pointerOutsidePanel(pointer())) }
            }
        }
    }
}

/// Hands the window the view is in to `onWindow`, when it has one and when it changes.
private struct WindowReader: NSViewRepresentable {
    var onWindow: (NSWindow?) -> Void

    func makeNSView(context: Context) -> Reader {
        let view = Reader()
        view.onWindow = onWindow
        return view
    }

    func updateNSView(_ view: Reader, context: Context) {
        view.onWindow = onWindow
    }

    final class Reader: NSView {
        var onWindow: (NSWindow?) -> Void = { _ in }
        /// The view covers what SwiftUI gives its background: it must not take a click from the page under it.
        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            onWindow(window)
        }
    }
}

/// The overlay: the panel while the sidebar is peeked, with the follow of the edge.
struct SidebarPeekLayer<Panel: View>: View {
    var peek: SidebarPeekModel
    /// The width of the sidebar: the one the docked column last had.
    var width: CGFloat
    @ViewBuilder var panel: () -> Panel
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private static var inset: CGFloat { 8 }
    private var shown: Bool { peek.phase == .shown }
    private var tracksEdge: Bool { peek.phase == .hidden || peek.phase == .dwelling }

    var body: some View {
        ZStack(alignment: .leading) {
            if shown {
                VStack(spacing: 0) {
                    HStack {
                        Spacer()
                        Button { peek.send(.pin) } label: { Image(systemName: "pin") }
                            .buttonStyle(ToolbarIconButtonStyle())
                            .help("Dock Sidebar  ⌃⌘S")
                            .accessibilityLabel("Dock Sidebar")
                            .accessibilityIdentifier("sidebar.peek.pin")
                    }
                    .padding(.horizontal, 8)
                    .frame(height: 30)
                    panel()
                }
                .frame(width: width)
                // Esc, while the panel is shown (an unseen button: its shortcut is a key equivalent of the window)
                .background {
                    Button("Hide Sidebar") { peek.send(.escape) }
                        .keyboardShortcut(.cancelAction)
                        .opacity(0)
                        .accessibilityHidden(true)
                }
                .background {
                    ZStack {
                        Rectangle().fill(.thickMaterial)
                        ShellBackground(role: .sidebar)
                    }
                }
                .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Color.primary.opacity(0.1)))
                .shadow(color: .black.opacity(0.28), radius: 16, x: 3, y: 0)
                .contentShape(Rectangle())
                .padding(.leading, Self.inset)
                .padding(.bottom, Self.inset)
                .transition(reduceMotion ? .identity : .move(edge: .leading).combined(with: .opacity))
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("sidebar.peek")
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .leading)
        // pinned, the panel goes at once: the column slides in by itself
        .animation(reduceMotion || peek.phase == .docked ? nil : .easeOut(duration: 0.2), value: shown)
        .background(WindowReader { peek.window = $0 }.frame(width: 0, height: 0))
        .onChange(of: tracksEdge, initial: true) { peek.followEdge(tracksEdge) }
        .onChange(of: width, initial: true) { peek.regionWidth = width + Self.inset + SidebarPeek.graceMargin }
    }
}
