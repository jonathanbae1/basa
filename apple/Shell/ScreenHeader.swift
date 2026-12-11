import SwiftUI

// New in Basa: the one header every main screen (Home, Tasks, Inbox, Calendar, Tags, Graph, Templates, Trash) has,
// and the placeholder those screens show while they load.
//
// The header is a single row: the screen's icon, its 20 pt title and a count in grey, then the screen's own controls on
// the right as icons (`ScreenIconButton`). No large title and no sentence under it. Accessibility identifiers:
// `<identifier>.header` (the row, a header trait on the title), `<identifier>.count`, `<identifier>.detail`.

/// The header row of a main screen.
struct ScreenHeader<Actions: View>: View {
    let title: String
    let systemImage: String
    /// The number beside the title (open tasks, unread changes, pages in the Trash); nothing is drawn for `nil`.
    var count: Int?
    /// A short grey line beside the title, on the same row (Home's date); nothing is drawn for `nil`.
    var detail: String?
    /// The screen's accessibility identifier; the header's elements are named after it.
    let identifier: String
    @ViewBuilder var actions: () -> Actions

    @Environment(\.vaultAccent) private var accent

    var body: some View {
        HStack(alignment: .center, spacing: 8) {
            Image(systemName: systemImage)
                .font(.system(size: 16, weight: .medium))
                .foregroundStyle(accent)
                .frame(width: 22)
                .accessibilityHidden(true)
            Text(title)
                .font(.system(size: Self.titleSize, weight: .semibold))
                .lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            if let count {
                Text("\(count)")
                    .font(.system(size: 13, weight: .medium))
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 1)
                    .background(Color.primary.opacity(0.06), in: Capsule())
                    .accessibilityIdentifier("\(identifier).count")
            }
            if let detail {
                Text(detail)
                    .font(.system(size: 14))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .accessibilityIdentifier("\(identifier).detail")
            }
            Spacer(minLength: 12)
            HStack(spacing: 2) { actions() }
        }
        .frame(minHeight: 32)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("\(identifier).header")
    }

    static var titleSize: CGFloat { 20 }
}

extension ScreenHeader where Actions == EmptyView {
    init(title: String, systemImage: String, count: Int? = nil, detail: String? = nil, identifier: String) {
        self.init(title: title, systemImage: systemImage, count: count, detail: detail, identifier: identifier) { EmptyView() }
    }
}

/// An action of a screen header: an icon with a tooltip that names it and, where it has one, its shortcut.
struct ScreenIconButton: View {
    let title: String
    let systemImage: String
    /// The shortcut as the menus write it ("⌘N"), shown in the tooltip.
    var shortcut: String?
    let identifier: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(systemName: systemImage)
        }
        .toolbarIconButton()
        .help(shortcut.map { "\(title)  \($0)" } ?? title)
        .accessibilityLabel(title)
        .accessibilityIdentifier(identifier)
    }
}

/// The placeholder of a main screen while it loads: the header's outline and a few rows, in the same grey and the
/// same column as `PageSkeleton`, so a screen that loads never flashes blank.
struct ScreenSkeleton: View {
    var rows = 6

    var body: some View {
        let bar = SkeletonStyle.fill
        VStack(alignment: .leading, spacing: 14) {
            RoundedRectangle(cornerRadius: 6).fill(bar).frame(width: 180, height: 22).padding(.bottom, 10)
            ForEach(0..<rows, id: \.self) { index in
                RoundedRectangle(cornerRadius: 4).fill(bar).frame(height: 12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .scaleEffect(x: SkeletonStyle.share(index), anchor: .leading)
            }
        }
        .frame(maxWidth: 788, alignment: .leading)
        .padding(.horizontal, PlatformMetrics.isTouch ? 16 : 28)
        .padding(.top, ScreenLayout.topInset)
        .padding(.bottom, 24)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// What every placeholder of the app draws with: one grey, and line lengths that vary the same way.
enum SkeletonStyle {
    static let fill = Color.primary.opacity(0.06)
    private static let shares: [CGFloat] = [1.0, 0.92, 0.97, 0.6, 0.85, 0.74]

    static func share(_ index: Int) -> CGFloat { shares[index % shares.count] }
}
