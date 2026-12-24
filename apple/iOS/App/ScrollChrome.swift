import CoreGraphics
import Observation

/// The scroll state of a page, whose web view the system bars cannot follow. The editor reports offsets measured from
/// the start of its content. Each page has its own (`EditorHost.scroll`), so one that slides away keeps its title;
/// `Workspace.chrome` holds the insets that the next page starts from.
/// Only changes in presentation, not every scroll sample, should invalidate SwiftUI.
@MainActor @Observable
final class ScrollChrome {
    private(set) var topInset: CGFloat = 0
    private(set) var bottomInset: CGFloat = 0
    private(set) var compact = false
    private(set) var titleHidden = false
    @ObservationIgnored private var turningPoint: CGFloat = 0

    func setInsets(top: CGFloat, bottom: CGFloat) {
        topInset = top
        bottomInset = bottom
    }

    func scrolled(to offset: CGFloat) {
        let y = max(0, offset)
        if y <= 16 {
            reset()
            return
        }
        if !titleHidden && y > 48 { titleHidden = true }
        if titleHidden && y < 36 { titleHidden = false }
        // Measure travel from each reversal, not the speed of individual events.
        if compact {
            turningPoint = max(turningPoint, y)
            guard turningPoint - y >= 12 else { return }
            expand()
        } else {
            turningPoint = min(turningPoint, y)
            guard y > 48, y - turningPoint >= 16 else { return }
            compact = true
        }
        turningPoint = y
    }

    func expand() {
        compact = false
    }

    func reset() {
        expand()
        titleHidden = false
        turningPoint = 0
    }
}
