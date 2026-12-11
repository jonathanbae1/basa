import SwiftUI

// New in Basa: the frame Home, Tasks and Inbox share. The screen's header (`ScreenHeader`) stays at the top and the
// content scrolls under it, in the same column the loading placeholder (`ScreenSkeleton`) draws in, so a screen that has
// loaded does not shift against the placeholder it replaces. While `isLoaded` is false the frame shows the placeholder
// and nothing else.
//
// Accessibility identifiers: `<identifier>.view` (the whole screen), then the header's (`ScreenHeader`).

enum ScreenLayout {
    /// The width of the column of a main screen's content.
    static let maxWidth: CGFloat = 788
    static var horizontalPadding: CGFloat { PlatformMetrics.isTouch ? 16 : 28 }
    /// The space between the toolbar row and a screen's header; `ScreenSkeleton` leaves the same.
    static var topInset: CGFloat { PlatformMetrics.isTouch ? 24 : 32 }
    /// The space between the groups, filters and chips of a screen's content.
    static var groupSpacing: CGFloat { PlatformMetrics.isTouch ? 20 : 28 }
}

struct ScreenPage<Actions: View, Content: View>: View {
    let title: String
    let systemImage: String
    var count: Int?
    var detail: String?
    let identifier: String
    /// False while the screen's data is being read: the placeholder is shown instead of the screen.
    var isLoaded = true
    @ViewBuilder var actions: () -> Actions
    @ViewBuilder var content: () -> Content

    var body: some View {
        Group {
            if isLoaded {
                VStack(spacing: 0) {
                    ScreenHeader(title: title, systemImage: systemImage, count: count, detail: detail, identifier: identifier,
                                 actions: actions)
                        .frame(maxWidth: ScreenLayout.maxWidth, alignment: .leading)
                        .padding(.horizontal, ScreenLayout.horizontalPadding)
                        .padding(.top, ScreenLayout.topInset)
                        .padding(.bottom, 12)
                        .frame(maxWidth: .infinity)
                    ScrollView {
                        VStack(alignment: .leading, spacing: ScreenLayout.groupSpacing) { content() }
                            .frame(maxWidth: ScreenLayout.maxWidth, alignment: .leading)
                            .padding(.horizontal, ScreenLayout.horizontalPadding)
                            .padding(.top, 4)
                            .padding(.bottom, 32)
                            .frame(maxWidth: .infinity)
                    }
                }
            } else {
                ScreenSkeleton()
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("\(identifier).view")
    }
}

/// A header action that opens a menu: an icon like `ScreenIconButton`, with a tooltip.
struct ScreenIconMenu<MenuContent: View>: View {
    let title: String
    let systemImage: String
    let identifier: String
    @ViewBuilder var content: () -> MenuContent

    var body: some View {
        Menu(content: content) {
            Image(systemName: systemImage)
        }
        .menuStyle(.button)
        .buttonStyle(ToolbarIconButtonStyle())
        .menuIndicator(.hidden)
        .fixedSize()
        .help(title)
        .accessibilityLabel(title)
        .accessibilityIdentifier(identifier)
    }
}
