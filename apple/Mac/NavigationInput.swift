#if os(macOS)
import AppKit
import Observation
import WebKit

enum NavigationDirection: Equatable {
    case back
    case forward
}

/// What one scroll event of a trackpad gesture means for a back/forward swipe.
enum ScrollSwipeDecision: Equatable {
    /// The event carries no horizontal or vertical movement yet; the next event of the gesture decides.
    case undecided
    /// The gesture is not a horizontal swipe, or does not belong to a swipe at all.
    case ignore
    case start(NavigationDirection)
}

/// Which input event means Back or Forward (mouse side buttons, ⌘[ ⌘], trackpad swipes). Pure functions: the
/// monitor and the web view only ask them, so the mapping is tested without events being posted.
enum NavigationInput {
    /// `NSEvent.buttonNumber` of the side buttons: macOS numbers left 0, right 1, middle 2, then Back 3 and Forward 4,
    /// which is what Logitech Options+ sends while its buttons are left at the default.
    static let backButton = 3
    static let forwardButton = 4

    /// A swipe counts when the horizontal movement is at least this many times the vertical one: a scroll that merely
    /// drifts sideways must keep scrolling the page.
    static let horizontalDominance: CGFloat = 2

    /// A navigation that a swipe has just made; a second swipe signal inside this time is the same gesture reported by
    /// both the scroll and the swipe event.
    static let swipeDebounce: TimeInterval = 0.6

    static func direction(forOtherMouseButton buttonNumber: Int) -> NavigationDirection? {
        switch buttonNumber {
        case backButton: .back
        case forwardButton: .forward
        default: nil
        }
    }

    /// ⌘[ and ⌘] with no other modifier. `characters` are the event's characters ignoring modifiers, so the result
    /// follows the keyboard layout as the menu's key equivalent does.
    static func direction(forKeyEquivalent characters: String?, modifierFlags: NSEvent.ModifierFlags) -> NavigationDirection? {
        guard modifierFlags.intersection([.command, .shift, .option, .control]) == .command else { return nil }
        switch characters {
        case "[": return .back
        case "]": return .forward
        default: return nil
        }
    }

    /// ⌘⇧T, Reopen Closed Tab. A keyboard sends "T" or "t" in `charactersIgnoringModifiers` for it, depending on the event.
    static func isReopenTab(_ characters: String?, modifierFlags: NSEvent.ModifierFlags) -> Bool {
        modifierFlags.intersection([.command, .shift, .option, .control]) == [.command, .shift] && characters?.lowercased() == "t"
    }

    /// The direction the fingers move physically: to the right goes Back, to the left goes Forward, as in Safari.
    /// `scrollingDeltaX` follows the content, so with natural scrolling (`directionInvertedFromDevice`) a positive value
    /// means fingers to the right, and without it the sign flips.
    static func direction(forScrollingDeltaX deltaX: CGFloat, directionInvertedFromDevice: Bool) -> NavigationDirection? {
        guard deltaX != 0 else { return nil }
        let fingersToTheRight = (deltaX > 0) == directionInvertedFromDevice
        return fingersToTheRight ? .back : .forward
    }

    /// A scroll event of a two-finger gesture. Only the first events of a gesture (`began`, `changed`) can start a
    /// swipe, never a momentum event, and only from a device with precise deltas (a trackpad or Magic Mouse; a wheel
    /// that tilts sideways is no swipe).
    static func scrollSwipe(
        phase: NSEvent.Phase,
        momentumPhase: NSEvent.Phase,
        hasPreciseScrollingDeltas: Bool,
        deltaX: CGFloat,
        deltaY: CGFloat,
        directionInvertedFromDevice: Bool
    ) -> ScrollSwipeDecision {
        guard hasPreciseScrollingDeltas, momentumPhase.isEmpty else { return .ignore }
        guard !phase.isDisjoint(with: [.began, .changed]) else { return .ignore }
        if deltaX == 0 && deltaY == 0 { return .undecided }
        guard abs(deltaX) >= abs(deltaY) * horizontalDominance,
              let direction = direction(forScrollingDeltaX: deltaX, directionInvertedFromDevice: directionInvertedFromDevice)
        else { return .ignore }
        return .start(direction)
    }

    /// A three-finger swipe event: `deltaX` is -1 for a swipe to the right and 1 for a swipe to the left, whatever the
    /// scroll direction setting is (AppKit documents the value for `NSEvent.EventType.swipe`).
    static func direction(forSwipeEventDeltaX deltaX: CGFloat) -> NavigationDirection? {
        if deltaX < 0 { return .back }
        if deltaX > 0 { return .forward }
        return nil
    }

    /// `trackSwipeEvent` animates the gesture amount to -1, 0 or 1 once the gesture is over: 0 is a swipe that was let
    /// go too early or turned back. The sign is not used, so the direction stays the one the gesture started with.
    static func swipeCommits(gestureAmount: CGFloat, isComplete: Bool) -> Bool {
        isComplete && abs(gestureAmount) >= 0.999
    }

    static func isRepeatedSwipe(lastNavigation: TimeInterval?, now: TimeInterval) -> Bool {
        guard let lastNavigation else { return false }
        return now - lastNavigation < swipeDebounce
    }
}

/// What `trackSwipeEvent` reports for one swipe, as the progress of the slide and the moment the swipe is known to
/// commit. After the fingers lift, the system animates `gestureAmount` to 1 or 0 and its handler completes only when
/// that animation ends, so navigating there made every swipe act about half a second after the fingers had gone. The
/// animation's first two samples already show which way it goes, and the navigation starts then.
struct SwipeTracker: Equatable {
    enum Outcome: Equatable {
        case commit
        case cancel
    }

    /// A progress at or above this is a page that has slid all the way.
    static let settled: CGFloat = 0.999
    /// Two samples closer than this do not show a direction.
    static let flatTolerance: CGFloat = 0.002

    /// 0 with the page at rest, 1 with the page gone, whatever sign `gestureAmount` has.
    private(set) var progress: CGFloat = 0
    private(set) var outcome: Outcome?
    /// The sign `gestureAmount` has while the page moves toward the destination, learned from the first movement:
    /// AppKit documents the amount only as the gesture's progress, and the swipe's direction is locked.
    private var sign: CGFloat?
    private var released = false
    private var releasedSamples = 0

    /// Feeds one call of the handler. Returns the outcome the first time it is known, `nil` otherwise. `released` is
    /// whether the gesture's phase says the fingers have lifted.
    mutating func update(gestureAmount: CGFloat, released: Bool, isComplete: Bool) -> Outcome? {
        let previous = progress
        if sign == nil, abs(gestureAmount) > 0.001 { sign = gestureAmount > 0 ? 1 : -1 }
        progress = min(max(gestureAmount * (sign ?? 1), 0), 1)
        guard outcome == nil else { return nil }
        // once the fingers are up, the animation's samples count as released whatever phase they carry
        self.released = self.released || released
        let decided = decide(previous: previous, isComplete: isComplete)
        outcome = decided
        return decided
    }

    private mutating func decide(previous: CGFloat, isComplete: Bool) -> Outcome? {
        // the animation is over: the same rule as before the early decision
        if isComplete { return NavigationInput.swipeCommits(gestureAmount: progress, isComplete: true) ? .commit : .cancel }
        guard released else { return nil }
        releasedSamples += 1
        if progress >= Self.settled { return .commit }
        // the sample at the lift may still follow the fingers; the second one belongs to the animation
        guard releasedSamples >= 2 else { return nil }
        if progress > previous + Self.flatTolerance { return .commit }
        if progress < previous - Self.flatTolerance { return .cancel }
        return nil
    }
}

/// Moves the vault window's navigation with the mouse side buttons, ⌘[ ⌘] and trackpad swipes, and shows the slide of
/// the pages while it does (`SwipeOverlayView`). One local event monitor serves the whole app: `attach` installs it for
/// the vault window and the window's close removes it. Events that belong to another window (Settings, a sheet) are left
/// alone.
///
/// A swipe navigates the moment it is known to commit, under the overlay; the overlay keeps the page that arrives as an
/// image until the live page reports ready, then fades out. The leave protocol of the page being left (a flush through
/// the editor, `PageHost.show`) and the load of the next page take their time under it, and the user sees a finished
/// slide meanwhile.
@MainActor
final class NavigationInputMonitor {
    /// The state of one swipe that `trackSwipeEvent` follows.
    private final class SwipeSession {
        var tracker = SwipeTracker()
        let direction: NavigationDirection
        let tab: BrowserTab
        /// The route the swipe starts from and the one it leads to, read when the swipe starts.
        let origin: Route
        let target: Route?
        var committed = false
        /// The swipe ended (cancelled or complete); an image that arrives later is discarded.
        var finished = false
        var overlayShown = false
        /// The overlay finishes the swipe by itself (`SwipeOverlayView.animate`); the system's later samples no longer move it.
        var releasing = false
        /// The page the overlay was held on when this swipe began over it; a cancelled swipe returns to holding it.
        var resumeHold: (route: Route, tab: BrowserTab)?

        init(direction: NavigationDirection, tab: BrowserTab, origin: Route, target: Route?) {
            self.direction = direction
            self.tab = tab
            self.origin = origin
            self.target = target
        }
    }

    private let state: AppState
    private weak var window: NSWindow?
    private weak var overlay: SwipeOverlayView?
    private var monitor: Any?
    private var closeObserver: NSObjectProtocol?
    /// A swipe that `trackSwipeEvent` is still following, until its animation has finished.
    private var tracking = false
    /// Whether this scroll gesture has already been judged (started a swipe or was found not to be one).
    private var gestureResolved = false
    private var consumedButtons: Set<Int> = []
    private var lastNavigation: TimeInterval?
    /// A timed slide (side button, ⌘[ ⌘]) is under way, from the image being taken to the end of the 180 ms.
    private var sliding = false
    /// The input that arrived during a timed slide; it runs when the slide ends.
    private var queuedSlide: NavigationDirection?
    /// Numbers the holds of the overlay; the end of an old hold does not release a newer one.
    private var holdSerial = 0
    private var holdTasks: [Task<Void, Never>] = []
    /// The page the overlay is held on until it is ready.
    private var holding: (route: Route, tab: BrowserTab)?
    private var warmTask: Task<Void, Never>?
    // Do not capture every page for a window that has never used a slide.
    private var hasUsedSlide = false
    /// The route whose kept image was taken after the column last changed; a slide uses that image without waiting.
    private var freshKey: SwipeSnapshotCache<DetailSnapshot>.Key?
    // Each page preview keeps a window bitmap and a full-resolution WebKit snapshot.
    // Budget for the current view and two recent destinations; older routes slide in by title.
    private var snapshots = SwipeSnapshotCache<DetailSnapshot>(capacity: 3)

    init(state: AppState) {
        self.state = state
    }

    func attach(to window: NSWindow) {
        guard self.window !== window else { return }
        detach()
        self.window = window
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.otherMouseDown, .otherMouseUp, .leftMouseUp, .scrollWheel, .swipe, .keyDown]) { [weak self] event in
            guard let self else { return event }
            // Local monitors run on the main thread. `nil` consumes the event.
            return MainActor.assumeIsolated { self.handle(event) }
        }
        closeObserver = NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: window, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.detach() }
        }
        watchRoute()
    }

    func detach() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        if let closeObserver { NotificationCenter.default.removeObserver(closeObserver) }
        monitor = nil
        closeObserver = nil
        cancelHold()
        warmTask?.cancel()
        warmTask = nil
        hasUsedSlide = false
        freshKey = nil
        overlay?.reset()
        overlay = nil
        window = nil
        tracking = false
        sliding = false
        queuedSlide = nil
        gestureResolved = false
        consumedButtons = []
    }

    private func canGo(_ direction: NavigationDirection) -> Bool {
        guard state.models != nil else { return false }
        switch direction {
        case .back: return state.navigation.canGoBack
        case .forward: return state.navigation.canGoForward
        }
    }

    private func go(_ direction: NavigationDirection) {
        guard canGo(direction) else { return }
        switch direction {
        case .back: state.navigation.goBack()
        case .forward: state.navigation.goForward()
        }
    }

    private func targetRoute(_ direction: NavigationDirection) -> Route? {
        switch direction {
        case .back: return state.navigation.backTarget
        case .forward: return state.navigation.forwardTarget
        }
    }

    /// Returns `nil` for an event the monitor consumed, so the web view does not act on it as well.
    private func handle(_ event: NSEvent) -> NSEvent? {
        guard let window, event.window === window else { return event }
        switch event.type {
        case .otherMouseDown:
            guard let direction = NavigationInput.direction(forOtherMouseButton: event.buttonNumber) else { return event }
            consumedButtons.insert(event.buttonNumber)
            slide(direction, in: window)
            return nil
        case .otherMouseUp:
            return consumedButtons.remove(event.buttonNumber) == nil ? event : nil
        case .keyDown:
            // Esc closes the HTML preview whichever web view has the keys, the page's editor under it or the file's own page:
            // the monitor sees the key before either web view and its page do.
            if state.htmlPreview != nil, event.keyCode == 53, event.modifierFlags.intersection(.deviceIndependentFlagsMask).isEmpty {
                state.htmlPreview = nil
                return nil
            }
            // ⌘⇧T reopens the last closed tab. The main menu resolves it to New Tab (⌘T) instead, whether or not Reopen
            // Closed Tab is enabled or listed first (measured 2026-12-06, macOS 27.2), so the monitor takes it first.
            if state.models != nil, NavigationInput.isReopenTab(event.charactersIgnoringModifiers, modifierFlags: event.modifierFlags) {
                state.tabs.reopenClosed()
                return nil
            }
            // The menu's ⌘[ and ⌘] would navigate without a slide; the monitor sees the key first.
            guard state.models != nil,
                  let direction = NavigationInput.direction(forKeyEquivalent: event.charactersIgnoringModifiers, modifierFlags: event.modifierFlags),
                  canGo(direction)
            else {
                contentChanged(afterRouteChange: false)
                return event
            }
            slide(direction, in: window)
            return nil
        case .swipe:
            guard let direction = NavigationInput.direction(forSwipeEventDeltaX: event.deltaX),
                  !tracking,
                  !NavigationInput.isRepeatedSwipe(lastNavigation: lastNavigation, now: event.timestamp)
            else { return event }
            lastNavigation = event.timestamp
            slide(direction, in: window)
            return nil
        case .scrollWheel:
            let passed = handleScroll(event, in: window)
            // a scroll event without movement is the opening of a gesture that may still become a swipe
            if passed != nil, event.scrollingDeltaX != 0 || event.scrollingDeltaY != 0 { contentChanged(afterRouteChange: false) }
            return passed
        case .leftMouseUp:
            contentChanged(afterRouteChange: false)
            return event
        default:
            return event
        }
    }

    private func handleScroll(_ event: NSEvent, in window: NSWindow) -> NSEvent? {
        if event.phase.contains(.mayBegin) || event.phase.contains(.began) { gestureResolved = false }
        defer {
            if !event.phase.isDisjoint(with: [.ended, .cancelled]) || !event.momentumPhase.isEmpty { gestureResolved = false }
        }
        // The graph pans and zooms with the same two-finger gestures, including sideways ones, and an HTML file shown by itself
        // (in its tab or in the preview over the window) scrolls its own page with them; neither has a hit-testable view to
        // ask (`GraphZoomInput` is transparent to hits, and the page of the file is its own), so the route or the preview
        // decides. Side buttons and ⌘[ still navigate, and so does the three-finger swipe (`.swipe`), which never scrolls
        // anything: it exists only when the system setting is "swipe with three fingers", and then no two-finger scroll event
        // is judged here at all.
        guard NSEvent.isSwipeTrackingFromScrollEventsEnabled, !tracking, !sliding, !gestureResolved,
              !state.navigation.route.ownsSidewaysScroll, state.htmlPreview == nil else { return event }
        let decision = NavigationInput.scrollSwipe(
            phase: event.phase,
            momentumPhase: event.momentumPhase,
            hasPreciseScrollingDeltas: event.hasPreciseScrollingDeltas,
            deltaX: event.scrollingDeltaX,
            deltaY: event.scrollingDeltaY,
            directionInvertedFromDevice: event.isDirectionInvertedFromDevice
        )
        switch decision {
        case .undecided:
            return event
        case .ignore:
            gestureResolved = true
            return event
        case .start(let direction):
            gestureResolved = true
            // A wide table or database scrolls sideways under the fingers, and the page does when it overflows.
            guard canGo(direction), !overHorizontalScroller(event, in: window) else { return event }
            track(event, direction: direction, in: window)
            return nil
        }
    }

    // MARK: Swipe

    /// Follows the gesture with the system's fluid swipe (rubber band included), draws the slide under the fingers and
    /// navigates as soon as the swipe is known to commit.
    private func track(_ event: NSEvent, direction: NavigationDirection, in window: NSWindow) {
        tracking = true
        let session = SwipeSession(direction: direction, tab: state.tabs.selected, origin: state.navigation.route, target: targetRoute(direction))
        if let overlay = overlayView(in: window) { prepareOverlay(for: session, overlay: overlay) }
        event.trackSwipeEvent(options: [.lockDirection, .clampGestureAmount], dampenAmountThresholdMin: -1, max: 1) { [weak self] amount, phase, isComplete, _ in
            MainActor.assumeIsolated {
                self?.swipe(session, amount: amount, released: !phase.isDisjoint(with: [.ended, .cancelled]), isComplete: isComplete)
            }
        }
    }

    /// Gets the leaving page's image and shows the overlay with it. The image of a web view arrives a moment after the
    /// swipe starts, so the overlay appears at the progress the fingers have reached by then.
    private func prepareOverlay(for session: SwipeSession, overlay: SwipeOverlayView) {
        hasUsedSlide = true
        let held = overlay.isShowing ? overlay.heldContent : nil
        session.resumeHold = overlay.isShowing ? holding : nil
        cancelHold()
        if let held {
            // A navigation still settles under the overlay: what it shows is what the user sees and leaves.
            showOverlay(for: session, overlay: overlay, current: held)
            return
        }
        if let snapshot = freshSnapshot(tab: session.tab, route: session.origin, overlay: overlay) {
            // no wait: the overlay is there from the first event of the swipe
            showOverlay(for: session, overlay: overlay, current: .snapshot(snapshot))
            return
        }
        Task { [weak self] in
            guard let snapshot = await overlay.captureSnapshot(), let self else { return }
            // After the navigation started the page below is changing and the image would show the new one.
            guard !session.committed, !session.finished else { return }
            self.keep(snapshot, tab: session.tab, route: session.origin)
            self.showOverlay(for: session, overlay: overlay, current: .snapshot(snapshot))
        }
    }

    private func showOverlay(for session: SwipeSession, overlay: SwipeOverlayView, current: SwipeContent) {
        overlay.begin(
            direction: session.direction,
            current: current,
            destination: destination(of: session.target, in: session.tab, overlay: overlay),
            reduceMotion: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        )
        session.overlayShown = true
        overlay.apply(progress: session.tracker.progress)
    }

    private func swipe(_ session: SwipeSession, amount: CGFloat, released: Bool, isComplete: Bool) {
        let outcome = session.tracker.update(gestureAmount: amount, released: released, isComplete: isComplete)
        if session.overlayShown, !session.releasing { overlay?.apply(progress: session.tracker.progress) }
        switch outcome {
        case .commit?:
            session.committed = true
            lastNavigation = ProcessInfo.processInfo.systemUptime
            // the overlay's animation reaches the render server before the navigation starts to occupy the main thread
            release(session, to: 1)
            go(session.direction)
        case .cancel?:
            session.finished = true
            release(session, to: 0)
        case nil:
            break
        }
        guard isComplete else { return }
        tracking = false
        session.finished = true
    }

    /// Ends a swipe whose fingers are up with an animation of the overlay's own, from where the fingers left the page to the
    /// end the swipe is known to have. The system animates `gestureAmount` too, but its samples arrive on the main thread,
    /// where the navigation that has just started is busy; the overlay does not wait for them.
    private func release(_ session: SwipeSession, to target: CGFloat) {
        guard session.overlayShown, let overlay else { return }
        session.releasing = true
        overlay.animate(to: target, duration: SwipeMotion.releaseTime(from: overlay.progress, to: target)) { [weak self] in
            self?.settle(session)
        }
    }

    /// The page has slid all the way or sprung back.
    private func settle(_ session: SwipeSession) {
        guard let overlay else { return }
        if let target = session.target, session.committed {
            holdUntilReady(route: target, tab: session.tab)
        } else if let resume = session.resumeHold {
            // the swipe started over a page that was still settling, and the page has sprung back to it
            holdUntilReady(route: resume.route, tab: resume.tab)
        } else {
            // the swipe was let go early or turned back, and the page has sprung back to its place
            overlay.reset()
        }
    }

    // MARK: Timed slide

    /// Navigates with a 180 ms slide: the image of the page is taken first, so the overlay can cover the change. Input
    /// that arrives while a slide runs waits for it.
    private func slide(_ direction: NavigationDirection, in window: NSWindow) {
        guard canGo(direction) else { return }
        guard !sliding else {
            queuedSlide = direction
            return
        }
        guard !tracking, let overlay = overlayView(in: window), overlay.bounds.width > 1 else {
            go(direction)
            return
        }
        sliding = true
        hasUsedSlide = true
        let held = overlay.isShowing ? overlay.heldContent : nil
        cancelHold()
        let tab = state.tabs.selected
        let origin = state.navigation.route
        let target = targetRoute(direction)
        // The image is already there when the page has been quiet for a moment: the route changes in this very call.
        if let current = held ?? freshSnapshot(tab: tab, route: origin, overlay: overlay).map({ SwipeContent.snapshot($0) }) {
            beginSlide(direction, current: current, tab: tab, target: target, overlay: overlay)
            return
        }
        Task { [weak self] in
            let snapshot = await overlay.captureSnapshot()
            guard let self else { return }
            if let snapshot { self.keep(snapshot, tab: tab, route: origin) }
            guard let snapshot, self.canGo(direction), self.window != nil else {
                // no image, or the history changed meanwhile: navigate as the menu does, without a slide
                self.finishSlide(direction: direction, navigate: snapshot == nil)
                return
            }
            self.beginSlide(direction, current: .snapshot(snapshot), tab: tab, target: target, overlay: overlay)
        }
    }

    /// Shows the overlay, navigates under it and plays the 180 ms slide.
    private func beginSlide(_ direction: NavigationDirection, current: SwipeContent, tab: BrowserTab, target: Route?, overlay: SwipeOverlayView) {
        overlay.begin(
            direction: direction,
            current: current,
            destination: destination(of: target, in: tab, overlay: overlay),
            reduceMotion: NSWorkspace.shared.accessibilityDisplayShouldReduceMotion
        )
        overlay.animate(to: 1, duration: SwipeMotion.slideDuration) { [weak self] in
            guard let self else { return }
            if let target { self.holdUntilReady(route: target, tab: tab) } else { overlay.release() }
            self.finishSlide(direction: nil, navigate: false)
        }
        // after the animation is with the render server: the navigation takes the main thread for a while
        go(direction)
    }

    /// Ends a timed slide; `direction` is navigated first when the slide could not be shown. Then the queued input runs.
    private func finishSlide(direction: NavigationDirection?, navigate: Bool) {
        sliding = false
        if navigate, let direction { go(direction) }
        guard let queued = queuedSlide else { return }
        queuedSlide = nil
        if let window { slide(queued, in: window) }
    }

    // MARK: Overlay

    private func overlayView(in window: NSWindow) -> SwipeOverlayView? {
        if let overlay, overlay.window === window { return overlay }
        overlay = window.contentView.flatMap(Self.findOverlay)
        return overlay
    }

    private static func findOverlay(in view: NSView) -> SwipeOverlayView? {
        if let overlay = view as? SwipeOverlayView { return overlay }
        for subview in view.subviews {
            if let found = findOverlay(in: subview) { return found }
        }
        return nil
    }

    /// The layer under the leaving page: the image the route had when it was left, or its title.
    private func destination(of route: Route?, in tab: BrowserTab, overlay: SwipeOverlayView) -> SwipeContent {
        let cached = route.flatMap { snapshots.snapshot(tab: tab.id, route: $0) }
        return SwipeDestination.resolve(
            cached: cached,
            fits: cached.map(overlay.fits) ?? false,
            title: route.map(title(of:)) ?? ""
        )
    }

    private func title(of route: Route) -> String {
        switch route {
        case .page(let id): return state.models?.sidebar.displayTitle(of: id) ?? String(localized: "Untitled")
        default: return route.title ?? ""
        }
    }

    /// Keeps the overlay on the page that arrived until the live page is ready, or for 1.5 s, then fades it out.
    private func holdUntilReady(route: Route, tab: BrowserTab) {
        cancelHold()
        let serial = holdSerial
        let ready = Task { [weak self] in
            await self?.untilReady(route, in: tab, timeout: .seconds(SwipeMotion.readyTimeout))
            self?.releaseOverlay(serial)
        }
        let deadline = Task { [weak self] in
            try? await Task.sleep(for: .seconds(SwipeMotion.readyTimeout))
            self?.releaseOverlay(serial)
        }
        holdTasks = [ready, deadline]
        holding = (route, tab)
    }

    private func releaseOverlay(_ serial: Int) {
        guard serial == holdSerial else { return }
        cancelHold()
        overlay?.release()
    }

    /// Ends the hold that is running, if any, without touching the overlay.
    private func cancelHold() {
        holdSerial += 1
        for task in holdTasks { task.cancel() }
        holdTasks = []
        holding = nil
    }

    /// Waits until the live page of `route` shows in `tab`: the route is applied (a page left for Home first flushes
    /// its editor), and a page route also has its editor on that page, drawn (`PageHost.renderedPageID`: the editor reports
    /// it once the page is where the reader sees it, at the restored scroll position for a Back or Forward) with the open
    /// finished, which is what `PageHost.openingSettled` reports once `PageHost.show` has switched to it.
    private func untilReady(_ route: Route, in tab: BrowserTab, timeout: Duration) async {
        let deadline = ContinuousClock.now + timeout
        func poll(_ condition: () -> Bool) async -> Bool {
            while !Task.isCancelled, ContinuousClock.now < deadline {
                if condition() { return true }
                try? await Task.sleep(for: .milliseconds(20))
            }
            return false
        }
        guard await poll({ tab.navigation.route == route }) else { return }
        if case .page(let id) = route {
            guard await poll({ tab.host.map { $0.pageID == id && $0.renderedPageID == id } ?? false }) else { return }
            await tab.host?.openingSettled()
        }
        try? await Task.sleep(for: .milliseconds(50))
    }

    // MARK: Snapshot cache

    /// The detail column's image is cached when a route has been shown for a while, so that a later swipe back to it
    /// has a page to slide in. A swipe or slide also stores the image of the page it leaves.
    private func watchRoute() {
        guard monitor != nil else { return }
        withObservationTracking {
            _ = state.tabs.selectedID
            _ = state.navigation.route
            // the store reported a change, which can change the page that is shown
            _ = state.pageRefresh
        } onChange: { [weak self] in
            Task { @MainActor in
                self?.watchRoute()
                self?.contentChanged(afterRouteChange: true)
            }
        }
    }

    /// What the detail column shows may have changed (a route settles, a key, a click or a scroll reaches the window):
    /// the image kept for the shown route is no longer fresh, and a new one is taken once the column has been quiet,
    /// so a Back or a Forward finds an image of the page at the moment it is pressed and does not wait to take one.
    private func contentChanged(afterRouteChange: Bool) {
        guard hasUsedSlide else { return }
        freshKey = nil
        warmTask?.cancel()
        guard let window, let overlay = overlayView(in: window) else { return }
        let tab = state.tabs.selected
        let route = tab.navigation.route
        warmTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(afterRouteChange ? 600 : 400))
            guard let self, !Task.isCancelled else { return }
            if afterRouteChange { await self.untilReady(route, in: tab, timeout: .seconds(3)) }
            // never while a slide plays: the image would be of a column that is changing
            var waited = 0
            while overlay.isShowing || self.tracking || self.sliding, waited < 30, !Task.isCancelled {
                try? await Task.sleep(for: .milliseconds(100))
                waited += 1
            }
            guard !Task.isCancelled, !overlay.isShowing, !self.tracking, !self.sliding,
                  self.state.tabs.selectedID == tab.id, tab.navigation.route == route,
                  let snapshot = await overlay.captureSnapshot() else { return }
            // a cancelled task saw another change while the image was taken
            guard !Task.isCancelled, self.state.tabs.selectedID == tab.id, tab.navigation.route == route else { return }
            self.keep(snapshot, tab: tab, route: route)
        }
    }

    /// Stores the image of the shown route; it stays the fresh one until the column changes.
    private func keep(_ snapshot: DetailSnapshot, tab: BrowserTab, route: Route) {
        snapshots.store(snapshot, tab: tab.id, route: route)
        freshKey = SwipeSnapshotCache<DetailSnapshot>.Key(tab: tab.id, route: route)
    }

    /// The kept image of the shown route, when nothing has changed since it was taken and it fits the column.
    private func freshSnapshot(tab: BrowserTab, route: Route, overlay: SwipeOverlayView) -> DetailSnapshot? {
        guard freshKey == SwipeSnapshotCache<DetailSnapshot>.Key(tab: tab.id, route: route),
              let snapshot = snapshots.snapshot(tab: tab.id, route: route), overlay.fits(snapshot) else { return nil }
        return snapshot
    }

    /// Whether the view under the pointer scrolls sideways, so that a swipe there is the content's own. The editor's
    /// web view answers from what its page reported for the pointer (`EditorWKWebView`), any other web view is left to
    /// itself, and a scroll view answers from its overflow.
    private func overHorizontalScroller(_ event: NSEvent, in window: NSWindow) -> Bool {
        guard let content = window.contentView else { return false }
        let point = content.superview?.convert(event.locationInWindow, from: nil) ?? event.locationInWindow
        var view = content.hitTest(point)
        while let current = view {
            if let editor = current as? EditorWKWebView { return editor.pointerIsOverHorizontalScroller }
            if current is WKWebView { return true }
            if let scroll = current as? NSScrollView, let document = scroll.documentView,
               document.frame.width > scroll.contentSize.width + 1 {
                return true
            }
            view = current.superview
        }
        return false
    }
}
#endif
