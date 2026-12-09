#if os(macOS)
import AppKit
import QuartzCore
import SwiftUI
import WebKit

// The visual half of Back and Forward on the Mac: while a swipe runs (or a side button, ⌘[ or ⌘] slides), an overlay
// above the detail column shows the page that leaves, as an image, sliding with the fingers over the page that arrives,
// as Safari does. The navigation itself starts under the overlay at once; `NavigationInputMonitor` drives the overlay
// and holds the arriving page's image until the live page is ready. The layout is a pure function (`SwipeMotion`), so it
// is tested without a window.

/// An image of the detail column's content: the window's own drawing, plus the web view's picture on top, since a
/// web view does not draw into `cacheDisplay`. Both are made into the `CGImage` that a layer shows when the image is
/// taken, so that starting a slide converts nothing.
struct DetailSnapshot {
    struct Piece {
        /// In the overlay's coordinates.
        let frame: CGRect
        let image: CGImage
    }

    let size: CGSize
    let base: CGImage
    let pieces: [Piece]
}

/// What a slide layer shows: the image of the page, or, for a page that was never seen in this window, its name.
enum SwipeDestination<Snapshot> {
    case snapshot(Snapshot)
    case placeholder(title: String)

    /// The image of the cached page when there is one that fits the column; otherwise the title on a plain background.
    static func resolve(cached: Snapshot?, fits: Bool, title: String) -> SwipeDestination {
        if let cached, fits { return .snapshot(cached) }
        return .placeholder(title: title)
    }
}

extension SwipeDestination: Equatable where Snapshot: Equatable {}

typealias SwipeContent = SwipeDestination<DetailSnapshot>

/// The images of pages the window showed, so that a swipe finds the page it goes to. Keyed by the tab and the route,
/// which is the history entry Back or Forward leads to; the least recently stored entry goes first when the cache is full.
struct SwipeSnapshotCache<Snapshot> {
    struct Key: Hashable {
        let tab: UUID
        let route: Route
    }

    let capacity: Int
    private var order: [Key] = []
    private var entries: [Key: Snapshot] = [:]

    init(capacity: Int) {
        self.capacity = capacity
    }

    mutating func store(_ snapshot: Snapshot, tab: UUID, route: Route) {
        let key = Key(tab: tab, route: route)
        order.removeAll { $0 == key }
        order.append(key)
        entries[key] = snapshot
        while order.count > capacity { entries[order.removeFirst()] = nil }
    }

    func snapshot(tab: UUID, route: Route) -> Snapshot? {
        entries[Key(tab: tab, route: route)]
    }
}

/// Where each layer of a slide stands for a progress between 0 (the page at rest) and 1 (the page gone).
struct SwipeLayout: Equatable {
    /// Horizontal offset of the page that leaves.
    var currentOffset: CGFloat
    /// Horizontal offset of the page underneath, which trails the leaving one (parallax).
    var destinationOffset: CGFloat
    var currentAlpha: CGFloat
    /// Opacity of the leaving page's shadow on the page underneath.
    var shadowOpacity: CGFloat
    /// Opacity of the dimming over the page underneath, which fades as it arrives.
    var destinationDim: CGFloat
}

enum SwipeMotion {
    /// The page underneath starts this share of the width away from its place and arrives at it.
    static let parallax: CGFloat = 0.3
    static let maxShadowOpacity: CGFloat = 0.28
    static let maxDim: CGFloat = 0.12
    /// A side button, ⌘[ and ⌘] slide for this long.
    static let slideDuration: TimeInterval = 0.18
    /// The overlay fades out over the live page this long.
    static let fadeDuration: TimeInterval = 0.12
    /// The overlay stays at most this long on the page it holds, when the live page does not report ready.
    static let readyTimeout: TimeInterval = 1.5
    /// What an image may differ from the column by, in points, and still be used for it.
    static let sizeTolerance: CGFloat = 1

    /// The leaving page follows the fingers: to the right for Back, to the left for Forward. With Reduce Motion nothing
    /// moves and the leaving page fades out instead.
    static func layout(direction: NavigationDirection, progress: CGFloat, width: CGFloat, reduceMotion: Bool) -> SwipeLayout {
        let p = min(max(progress, 0), 1)
        if reduceMotion {
            return SwipeLayout(currentOffset: 0, destinationOffset: 0, currentAlpha: 1 - p, shadowOpacity: 0, destinationDim: 0)
        }
        let sign: CGFloat = direction == .back ? 1 : -1
        return SwipeLayout(
            currentOffset: sign * p * width,
            destinationOffset: -sign * (1 - p) * parallax * width,
            currentAlpha: 1,
            // the shadow grows in quickly as the page lifts off, then follows it out
            shadowOpacity: maxShadowOpacity * min(1, p * 12) * (1 - p),
            destinationDim: maxDim * (1 - p)
        )
    }

    /// Ease-out for the timed slide; `t` is the share of the duration that has passed.
    static func eased(_ t: CGFloat) -> CGFloat {
        let clamped = min(max(t, 0), 1)
        return 1 - (1 - clamped) * (1 - clamped) * (1 - clamped)
    }

    static func fits(_ size: CGSize, in bounds: CGSize) -> Bool {
        abs(size.width - bounds.width) <= sizeTolerance && abs(size.height - bounds.height) <= sizeTolerance
    }

    /// How many samples of the layout an animation is made of: 30 over the 180 ms of a slide is one per 6 ms, so the
    /// linear steps between them cannot be told from the curve.
    static let animationSamples = 30
    /// A swipe that is let go finishes at least this fast, and in proportion to the distance still to travel.
    static let minimumReleaseDuration: TimeInterval = 0.12
    static let releaseDuration: TimeInterval = 0.25

    /// How long the rest of a swipe takes once the fingers are up: the share of `releaseDuration` that is left to travel,
    /// never less than `minimumReleaseDuration`.
    static func releaseTime(from progress: CGFloat, to target: CGFloat) -> TimeInterval {
        max(minimumReleaseDuration, releaseDuration * TimeInterval(abs(target - progress)))
    }

    /// The progress at each step of an animation from `start` to `end` that eases out, `count + 1` values including both ends.
    static func progressSamples(from start: CGFloat, to end: CGFloat, count: Int = animationSamples) -> [CGFloat] {
        (0...count).map { start + (end - start) * eased(CGFloat($0) / CGFloat(count)) }
    }
}

/// The overlay above the detail column. It is hidden while no navigation slides, never takes a click, and is found by
/// `NavigationInputMonitor` in the window's view hierarchy.
///
/// Everything on it is a Core Animation layer whose image is set once, and every move is a position or an opacity: a
/// swipe sets them from the gesture's events, and a slide, the release of a swipe and the fade run as explicit animations
/// that the render server plays on its own. The main thread, busy with the navigation that starts under the overlay (the
/// leave protocol, SwiftUI laying out the next page, the web view loading it), cannot make them miss a frame.
final class SwipeOverlayView: NSView {
    /// Whether the overlay is on screen: a swipe or slide is under way, or it holds a page until the live one is ready.
    private(set) var isShowing = false
    /// What the layer underneath shows, which is what the user sees once the leaving page is gone.
    private(set) var heldContent: SwipeContent?
    /// The progress the layers stand at, or are animating to.
    private(set) var progress: CGFloat = 0

    private var direction = NavigationDirection.back
    private var reduceMotion = false
    private var currentLayer: CALayer?
    private var destinationLayer: CALayer?
    private let dimLayer = CALayer()
    /// Numbers the animations and fades, so that the end of an old one does not act on the overlay of a newer swipe.
    private var animationSerial = 0
    private var fadeSerial = 0

    override init(frame: NSRect) {
        super.init(frame: frame)
        // a layer-hosting view: AppKit leaves the layer tree to this class
        layer = CALayer()
        wantsLayer = true
        layer?.masksToBounds = true
        isHidden = true
        dimLayer.backgroundColor = NSColor.black.cgColor
        dimLayer.opacity = 0
        setAccessibilityElement(false)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    // MARK: Showing

    /// Shows the leaving page over the page it goes to, at rest.
    func begin(direction: NavigationDirection, current: SwipeContent, destination: SwipeContent, reduceMotion: Bool) {
        reset()
        self.direction = direction
        self.reduceMotion = reduceMotion
        let under = makePage(destination)
        let over = makePage(current)
        // the leaving page casts a shadow onto the page it uncovers
        over.masksToBounds = false
        over.shadowColor = NSColor.black.cgColor
        over.shadowRadius = 12
        over.shadowOffset = CGSize(width: direction == .back ? -3 : 3, height: 0)
        over.shadowPath = CGPath(rect: over.bounds, transform: nil)
        over.shadowOpacity = 0
        dimLayer.frame = bounds
        layer?.addSublayer(under)
        layer?.addSublayer(dimLayer)
        layer?.addSublayer(over)
        destinationLayer = under
        currentLayer = over
        heldContent = destination
        isShowing = true
        isHidden = false
        progress = 0
        setLayers(to: layout(at: 0))
    }

    /// Puts the layers at `progress` at once, from a gesture's events.
    func apply(progress: CGFloat) {
        guard isShowing else { return }
        self.progress = min(max(progress, 0), 1)
        setLayers(to: layout(at: self.progress))
    }

    /// Moves the layers to `target` over `duration`, the way a timed slide or the release of a swipe does, and calls
    /// `completion` once it has ended. The animation is explicit and goes to the render server before this returns, so
    /// nothing the main thread does afterwards (the navigation that follows) can hold a frame back. `completion` does not run
    /// when another animation, a fade or a reset has taken over.
    func animate(to target: CGFloat, duration: TimeInterval, completion: @escaping () -> Void) {
        guard isShowing, let current = currentLayer, let destination = destinationLayer else {
            completion()
            return
        }
        if abs(target - progress) < 0.001 {
            animationSerial += 1
            apply(progress: target)
            completion()
            return
        }
        animationSerial += 1
        let serial = animationSerial
        let samples = SwipeMotion.progressSamples(from: progress, to: target).map(layout(at:))
        progress = min(max(target, 0), 1)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        CATransaction.setCompletionBlock { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.animationSerial == serial else { return }
                completion()
            }
        }
        // the layers rest at the end when the animations have run
        if let end = samples.last { setLayers(to: end) }
        let positionX = { (offset: CGFloat) in offset + self.bounds.width / 2 }
        current.add(keyframes("position.x", samples.map { positionX($0.currentOffset) }, duration), forKey: "slide")
        current.add(keyframes("opacity", samples.map(\.currentAlpha), duration), forKey: "fade")
        current.add(keyframes("shadowOpacity", samples.map(\.shadowOpacity), duration), forKey: "shadow")
        destination.add(keyframes("position.x", samples.map { positionX($0.destinationOffset) }, duration), forKey: "slide")
        dimLayer.add(keyframes("opacity", samples.map(\.destinationDim), duration), forKey: "dim")
        CATransaction.commit()
        CATransaction.flush()
    }

    /// Fades the overlay out, which shows the live page, and hides it.
    func release() {
        guard isShowing, let root = layer else { return }
        fadeSerial += 1
        let serial = fadeSerial
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        CATransaction.setCompletionBlock { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.fadeSerial == serial else { return }
                self.reset()
            }
        }
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = root.presentation()?.opacity ?? 1
        fade.toValue = 0
        fade.duration = SwipeMotion.fadeDuration
        fade.timingFunction = CAMediaTimingFunction(name: .easeOut)
        root.opacity = 0
        root.add(fade, forKey: "release")
        CATransaction.commit()
        CATransaction.flush()
    }

    /// Removes the overlay at once.
    func reset() {
        fadeSerial += 1
        animationSerial += 1
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        layer?.removeAllAnimations()
        currentLayer?.removeFromSuperlayer()
        destinationLayer?.removeFromSuperlayer()
        dimLayer.removeFromSuperlayer()
        dimLayer.removeAllAnimations()
        layer?.opacity = 1
        CATransaction.commit()
        currentLayer = nil
        destinationLayer = nil
        heldContent = nil
        isShowing = false
        isHidden = true
        progress = 0
    }

    func fits(_ snapshot: DetailSnapshot) -> Bool {
        SwipeMotion.fits(snapshot.size, in: bounds.size)
    }

    // MARK: Layers

    private func layout(at progress: CGFloat) -> SwipeLayout {
        SwipeMotion.layout(direction: direction, progress: progress, width: bounds.width, reduceMotion: reduceMotion)
    }

    /// Sets the layers without an implicit animation: the gesture's events are the motion.
    private func setLayers(to layout: SwipeLayout) {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        currentLayer?.position.x = layout.currentOffset + bounds.width / 2
        currentLayer?.opacity = Float(layout.currentAlpha)
        currentLayer?.shadowOpacity = Float(layout.shadowOpacity)
        destinationLayer?.position.x = layout.destinationOffset + bounds.width / 2
        dimLayer.opacity = Float(layout.destinationDim)
        CATransaction.commit()
    }

    private func keyframes(_ keyPath: String, _ values: [CGFloat], _ duration: TimeInterval) -> CAKeyframeAnimation {
        let animation = CAKeyframeAnimation(keyPath: keyPath)
        animation.values = values.map { NSNumber(value: Double($0)) }
        animation.calculationMode = .linear
        animation.duration = duration
        animation.timingFunction = CAMediaTimingFunction(name: .linear)
        return animation
    }

    private var scale: CGFloat { window?.backingScaleFactor ?? NSScreen.main?.backingScaleFactor ?? 2 }

    private func makePage(_ content: SwipeContent) -> CALayer {
        let page = CALayer()
        page.frame = bounds
        page.contentsScale = scale
        // opaque, so the live page underneath never shows through a transparent part of an image
        var background = NSColor.textBackgroundColor.cgColor
        var secondary = NSColor.secondaryLabelColor.cgColor
        effectiveAppearance.performAsCurrentDrawingAppearance {
            background = NSColor.textBackgroundColor.cgColor
            secondary = NSColor.secondaryLabelColor.cgColor
        }
        page.backgroundColor = background
        switch content {
        case .snapshot(let snapshot):
            page.addSublayer(imageLayer(snapshot.base, frame: CGRect(origin: .zero, size: snapshot.size)))
            for piece in snapshot.pieces { page.addSublayer(imageLayer(piece.image, frame: piece.frame)) }
        case .placeholder(let title):
            let label = CATextLayer()
            label.string = title
            label.font = NSFont.systemFont(ofSize: 17, weight: .medium)
            label.fontSize = 17
            label.foregroundColor = secondary
            label.alignmentMode = .center
            label.truncationMode = .end
            label.contentsScale = scale
            label.frame = CGRect(x: 24, y: bounds.midY - 12, width: max(bounds.width - 48, 0), height: 24)
            page.addSublayer(label)
        }
        return page
    }

    private func imageLayer(_ image: CGImage, frame: CGRect) -> CALayer {
        let layer = CALayer()
        layer.frame = frame
        layer.contentsScale = scale
        layer.contentsGravity = .resize
        layer.contents = image
        return layer
    }

    // MARK: Snapshot

    /// An image of what the detail column shows now, or `nil` while the overlay is up, the window is not visible, or the
    /// web view could not be captured (an image with a white hole where the editor is would be worse than none).
    func captureSnapshot() async -> DetailSnapshot? {
        guard !isShowing, let window, window.isVisible, let content = window.contentView,
              bounds.width > 1, bounds.height > 1 else { return nil }
        let rect = content.convert(bounds, from: self)
        guard let rep = content.bitmapImageRepForCachingDisplay(in: rect) else { return nil }
        content.cacheDisplay(in: rect, to: rep)
        guard let base = rep.cgImage else { return nil }

        var pieces: [DetailSnapshot.Piece] = []
        // A web view draws nothing into `cacheDisplay`; the editor's page is its own picture. The page views of the
        // tabs that are not shown stay in the window, hidden by opacity, so the web view is the one under the middle.
        if let web = webView(under: content) {
            let frame = convert(web.bounds, from: web).intersection(bounds)
            if !frame.isNull, frame.width > 1, frame.height > 1 {
                let configuration = WKSnapshotConfiguration()
                configuration.rect = web.convert(frame, from: self)
                guard let image = try? await web.takeSnapshot(configuration: configuration), !isShowing,
                      let cgImage = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else { return nil }
                pieces.append(DetailSnapshot.Piece(frame: frame, image: cgImage))
            }
        }
        guard !isShowing else { return nil }
        return DetailSnapshot(size: bounds.size, base: base, pieces: pieces)
    }

    private func webView(under content: NSView) -> WKWebView? {
        let middle = convert(NSPoint(x: bounds.midX, y: bounds.midY), to: content)
        var view = content.hitTest(content.superview?.convert(middle, from: content) ?? middle)
        while let current = view {
            if let web = current as? WKWebView { return web }
            view = current.superview
        }
        return nil
    }
}

/// The overlay as a SwiftUI view, for the detail column.
struct SwipeOverlay: NSViewRepresentable {
    func makeNSView(context: Context) -> SwipeOverlayView { SwipeOverlayView(frame: .zero) }
    func updateNSView(_ view: SwipeOverlayView, context: Context) {}
}

extension View {
    /// Lays the Back and Forward slide over this view; it is invisible and passes every click through while idle.
    func swipeNavigationOverlay() -> some View {
        overlay { SwipeOverlay().allowsHitTesting(false).accessibilityHidden(true) }
    }
}
#endif
