import AppKit
import SwiftUI

// A toolbar item has one fixed width (SwiftUI sets its minimum and maximum size to what the view measures, so a flexible
// frame does not make it shrink), and AppKit moves an item that does not fit into the "»" menu. The row is as wide as
// `ToolbarMetrics.rowWidth` says, which is computed from the window's width after the window has changed, so a window
// that is made much narrower in one step (a programmatic resize, a zoom, a display change) is narrower than the old row
// while AppKit lays the toolbar out: the row goes into "»" and stays there until the next resize, although `rowWidth`
// has meanwhile become small enough. `ToolbarOverflowGuard` finds that state after a resize and lays the toolbar out
// again, which puts the row back at its new width.

/// Watches the window of the view it is a background of, and restores a toolbar whose items fell into "»".
@MainActor
final class ToolbarOverflowGuard {
    /// When to look again after a resize or a new row width, in seconds. The row's width reaches the toolbar a few frames
    /// after the window's, so the first look can be too early; a look that finds nothing wrong does nothing.
    nonisolated static let checkDelays: [Double] = [0.05, 0.3, 0.8]

    private weak var window: NSWindow?
    private var observers: [NSObjectProtocol] = []
    private var pending: Task<Void, Never>?

    /// Whether a toolbar with `itemCount` items shows `visibleCount` of them: fewer means the rest is in "»".
    nonisolated static func isOverflowed(itemCount: Int, visibleCount: Int) -> Bool {
        itemCount > 0 && visibleCount < itemCount
    }

    func attach(to window: NSWindow?) {
        guard window !== self.window else { return }
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        self.window = window
        guard let window else { return }
        for name in [NSWindow.didResizeNotification, NSWindow.didEndLiveResizeNotification] {
            observers.append(NotificationCenter.default.addObserver(forName: name, object: window, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.schedule() }
            })
        }
    }

    deinit {
        observers.forEach(NotificationCenter.default.removeObserver)
        pending?.cancel()
    }

    /// Looks at the toolbar after each of `checkDelays`; a newer request replaces the one waiting.
    func schedule() {
        pending?.cancel()
        pending = Task { @MainActor [weak self] in
            for delay in Self.checkDelays {
                try? await Task.sleep(for: .seconds(delay))
                if Task.isCancelled { return }
                self?.restoreIfOverflowed()
            }
        }
    }

    /// Lays the toolbar out again when its items are in "»" and the window is not being dragged (during a drag AppKit
    /// lays the toolbar out at every step). Returns whether it did.
    @discardableResult
    func restoreIfOverflowed() -> Bool {
        guard let window, !window.inLiveResize, let toolbar = window.toolbar, toolbar.isVisible else { return false }
        guard Self.isOverflowed(itemCount: toolbar.items.count, visibleCount: toolbar.visibleItems?.count ?? 0) else { return false }
        toolbar.isVisible = false
        toolbar.isVisible = true
        return true
    }
}

/// A background view that hands its window to a `ToolbarOverflowGuard` and asks it to look again whenever SwiftUI updates
/// it, which `VaultSplitView` does when the row's width changes.
struct ToolbarOverflowWatcher: NSViewRepresentable {
    var rowWidth: CGFloat

    func makeCoordinator() -> ToolbarOverflowGuard { ToolbarOverflowGuard() }

    func makeNSView(context: Context) -> WatcherView {
        let view = WatcherView()
        view.onWindow = { [guardian = context.coordinator] window in
            guardian.attach(to: window)
            guardian.schedule()
        }
        return view
    }

    func updateNSView(_ view: WatcherView, context: Context) {
        context.coordinator.schedule()
    }

    final class WatcherView: NSView {
        var onWindow: ((NSWindow?) -> Void)?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            onWindow?(window)
        }
    }
}
