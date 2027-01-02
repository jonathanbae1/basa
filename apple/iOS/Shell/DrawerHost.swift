import SwiftUI

/// The app with the workspace drawer under its leading edge. The content slides aside at full height.
struct DrawerHost<Content: View>: View {
    @Binding var isOpen: Bool
    let canOpenByEdgeSwipe: Bool
    @ViewBuilder let content: () -> Content

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.layoutDirection) private var direction
    @State private var motion = DrawerMotion()
    @State private var expanded: Set<String> = []
    @State private var container = DrawerContainer()

    init(isOpen: Binding<Bool>, canOpenByEdgeSwipe: Bool, @ViewBuilder content: @escaping () -> Content) {
        _isOpen = isOpen
        self.canOpenByEdgeSwipe = canOpenByEdgeSwipe
        self.content = content
    }

    private var sign: CGFloat { direction == .rightToLeft ? -1 : 1 }

    // Nothing here may read motion.offset: only the small modifiers below follow it, so a drag
    // never evaluates the drawer or the content again.
    var body: some View {
        ZStack(alignment: .leading) {
            Color.basaSidebar.ignoresSafeArea()
            if motion.presented || isOpen {
                WorkspaceDrawer(expanded: $expanded, close: { isOpen = false })
                    .frame(width: container.drawerWidth)
                    .modifier(DrawerPlacement(motion: motion, sign: sign, still: reduceMotion))
                    .allowsHitTesting(isOpen)
                    .accessibilityHidden(!isOpen)
                    .transition(.identity)
                    .zIndex(reduceMotion ? 1 : 0)
            }
            content()
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                // Runs past the trailing edge, for a drag beyond closed.
                .background(Color.basaCanvas.padding(.trailing, -80).ignoresSafeArea())
                .allowsHitTesting(!isOpen)
                .accessibilityHidden(isOpen)
                .overlay { scrim.ignoresSafeArea() }
                .modifier(DrawerSlide(motion: motion, sign: sign, still: reduceMotion))
        }
        .contentShape(Rectangle())
        .gesture(ShellPan(motion: motion, canOpen: canOpenByEdgeSwipe, sign: sign, began: resignKeyboard) { isOpen = $0 })
        .onGeometryChange(for: DrawerContainer.self) {
            DrawerContainer(width: $0.size.width, leading: $0.safeAreaInsets.leading, trailing: $0.safeAreaInsets.trailing)
        } action: {
            container = $0
            motion.setExtent($0.extent)
        }
        .onChange(of: isOpen, initial: true) { _, open in
            // A drag has already sent the drawer where it wants it.
            guard motion.destination != open else { return }
            if open {
                resignKeyboard()
                Feedback.snap()
            }
            motion.settle(open: open)
        }
    }

    private var scrim: some View {
        ZStack(alignment: reduceMotion ? .trailing : .leading) {
            Color.black
                .modifier(DrawerDim(motion: motion))
                .allowsHitTesting(isOpen)
                .accessibilityHidden(true)
            if !reduceMotion { DrawerEdge(motion: motion, sign: sign) }
            if isOpen {
                Button {
                    Feedback.snap()
                    isOpen = false
                } label: {
                    Color.clear.contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Close menu")
                .accessibilityIdentifier("shell.closeMenu")
                // Only the part that stays on screen, so its center can be tapped.
                .frame(width: container.remainder)
                .transition(.identity)
            }
        }
    }

    private func resignKeyboard() {
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }
}

private struct DrawerContainer: Equatable {
    var width: CGFloat = 0
    var leading: CGFloat = 0
    var trailing: CGFloat = 0

    var drawerWidth: CGFloat { max(1, min(390, width - 72)) }
    /// How far the content moves. It is drawn from the screen's edge, the drawer from the safe area.
    var extent: CGFloat { drawerWidth + leading }
    var remainder: CGFloat { max(0, width + leading + trailing - extent) }
}

private struct DrawerSlide: ViewModifier {
    let motion: DrawerMotion
    let sign: CGFloat
    let still: Bool

    func body(content: Content) -> some View {
        content.offset(x: still ? 0 : sign * motion.offset)
    }
}

/// With Reduce Motion the drawer fades in over the content, and nothing moves.
private struct DrawerPlacement: ViewModifier {
    let motion: DrawerMotion
    let sign: CGFloat
    let still: Bool

    func body(content: Content) -> some View {
        content
            .offset(x: still ? 0 : -24 * sign * (1 - motion.progress))
            .opacity(still ? motion.progress : 1)
    }
}

private struct DrawerDim: ViewModifier {
    let motion: DrawerMotion

    func body(content: Content) -> some View { content.opacity(0.36 * motion.progress) }
}

/// A hairline on the content's leading edge and its shadow on the drawer, drawn as a gradient because a real
/// shadow would render the whole content again on every frame.
private struct DrawerEdge: View {
    @Environment(\.displayScale) private var displayScale
    let motion: DrawerMotion
    let sign: CGFloat

    var body: some View {
        HStack(spacing: 0) {
            LinearGradient(colors: [.clear, .black.opacity(0.14)], startPoint: .leading, endPoint: .trailing)
                .flipsForRightToLeftLayoutDirection(true)
                .frame(width: 14)
            Color(.separator).frame(width: 1 / displayScale)
        }
        .offset(x: -14 * sign)
        .opacity(min(1, max(0, motion.offset / 24)))
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Where the drawer is on screen. A drag and the spring that follows it write the same value, so either
/// can take over from the other at any point without a jump.
@MainActor @Observable
final class DrawerMotion {
    nonisolated private static let response: CGFloat = 0.32
    private static let deceleration: CGFloat = 0.995
    private static let resistance: CGFloat = 0.55

    /// The distance the content has moved, on screen now.
    private(set) var offset: CGFloat = 0
    /// The distance it moves to open the drawer.
    private(set) var extent: CGFloat = 1
    /// Any of the drawer may be visible.
    private(set) var presented = false
    /// Where the drawer rests, or is going to.
    @ObservationIgnored private(set) var destination = false

    var progress: CGFloat { min(1, max(0, offset / extent)) }

    private struct Drag {
        let base: CGFloat
        let startedOpen: Bool
        var travel: CGFloat = 0
        var crossed = false
    }

    /// A critically damped spring in closed form, measured from its target.
    private struct Settle {
        let displacement: CGFloat
        let velocity: CGFloat
        let frequency: CGFloat
        var elapsed: CGFloat = 0

        init(displacement: CGFloat, velocity: CGFloat) {
            self.displacement = displacement
            self.velocity = velocity
            let frequency = 2 * .pi / DrawerMotion.response
            // A flick too fast for the distance left gets a stiffer spring. It keeps the finger's speed
            // and still arrives without passing the target.
            self.frequency = displacement * velocity < 0 ? max(frequency, abs(velocity / displacement)) : frequency
        }

        var now: (displacement: CGFloat, velocity: CGFloat) {
            let slope = velocity + frequency * displacement
            let decay = exp(-frequency * elapsed)
            let value = displacement + slope * elapsed
            return (value * decay, (slope - frequency * value) * decay)
        }
    }

    @ObservationIgnored private var drag: Drag?
    @ObservationIgnored private var spring: Settle?
    @ObservationIgnored private var link: CADisplayLink?
    @ObservationIgnored private var lastFrame: CFTimeInterval?
    @ObservationIgnored private var held = false

    private var target: CGFloat { destination ? extent : 0 }

    func setExtent(_ value: CGFloat) {
        guard value != extent else { return }
        let velocity = spring?.now.velocity
        extent = value
        if let velocity { settle(open: destination, velocity: velocity) }
        else if drag == nil, !held { offset = target }
    }

    /// Continue from the current place and speed to open or closed.
    func settle(open: Bool) {
        settle(open: open, velocity: spring?.now.velocity ?? 0)
    }

    private func settle(open: Bool, velocity: CGFloat) {
        drag = nil
        held = false
        destination = open
        if open { present() }
        spring = Settle(displacement: offset - target, velocity: velocity)
        guard !arrive() else { return }
        guard link == nil else { return }
        let link = CADisplayLink(target: self, selector: #selector(step))
        link.preferredFrameRateRange = CAFrameRateRange(minimum: 80, maximum: 120, preferred: 120)
        link.add(to: .main, forMode: .common)
        self.link = link
    }

    @objc private func step(_ link: CADisplayLink) {
        guard spring != nil else { return }
        let frame = link.targetTimestamp - (lastFrame ?? link.timestamp)
        lastFrame = link.targetTimestamp
        // A late frame, such as the one that mounts the drawer, delays the spring instead of skipping ahead.
        spring?.elapsed += CGFloat(min(frame, 1 / 30))
        guard !arrive(), let spring else { return }
        offset = target + spring.now.displacement
    }

    private func arrive() -> Bool {
        guard let now = spring?.now, abs(now.displacement) < 0.25, abs(now.velocity) < 10 else { return false }
        stop()
        offset = target
        if !destination, presented { presented = false }
        return true
    }

    private func stop() {
        spring = nil
        link?.invalidate()
        link = nil
        lastFrame = nil
    }

    private func present() {
        if !presented { presented = true }
    }

    /// A finger came down on the moving drawer: it stops under it.
    func hold() {
        guard spring != nil else { return }
        stop()
        held = true
    }

    /// The finger that held the drawer did not drag it.
    func letGo() {
        guard held else { return }
        settle(open: destination, velocity: 0)
    }

    func beginDrag() {
        stop()
        held = false
        present()
        drag = Drag(base: unbanded(offset), startedOpen: offset > extent / 2)
    }

    func drag(by travel: CGFloat) {
        guard var drag else { return }
        drag.travel = travel
        offset = banded(drag.base + travel)
        if !drag.crossed, (offset > extent / 2) != drag.startedOpen {
            drag.crossed = true
            Feedback.threshold()
        }
        self.drag = drag
    }

    /// Settle where the drag would coast to. Returns nothing when something else moved the drawer meanwhile.
    func endDrag(velocity: CGFloat) -> Bool? {
        guard let drag else { return nil }
        let raw = drag.base + drag.travel
        let coast = velocity / 1000 * Self.deceleration / (1 - Self.deceleration)
        let open = abs(drag.travel) > 12 ? raw + coast > extent / 2 : destination
        if open != destination, !drag.crossed { Feedback.snap() }
        settle(open: open, velocity: shownVelocity(velocity, at: raw))
        return open
    }

    func cancelDrag() {
        guard drag != nil else { return }
        settle(open: destination, velocity: 0)
    }

    // MARK: Resistance past either end

    private func banded(_ raw: CGFloat) -> CGFloat {
        let end = min(extent, max(0, raw))
        let over = raw - end
        return end + over * extent * Self.resistance / (extent + Self.resistance * abs(over))
    }

    /// The finger position that `banded` shows at this offset.
    private func unbanded(_ offset: CGFloat) -> CGFloat {
        let end = min(extent, max(0, offset))
        let over = offset - end
        return end + over * extent / (Self.resistance * (extent - abs(over)))
    }

    /// The speed on screen for a finger's speed. Past an end the resistance has already taken what pushes outward.
    private func shownVelocity(_ velocity: CGFloat, at raw: CGFloat) -> CGFloat {
        if raw > 0, raw < extent { return velocity }
        let over = raw - min(extent, max(0, raw))
        guard raw <= 0 ? velocity > 0 : velocity < 0 else { return 0 }
        let scale = extent / (extent + Self.resistance * abs(over))
        return over == 0 ? velocity : velocity * Self.resistance * scale * scale
    }
}
