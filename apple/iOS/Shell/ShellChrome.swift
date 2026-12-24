import SwiftUI
import UIKit

/// Opens the drawer. A long press offers the ways out of a tab.
struct ShellMenuButton: View {
    @Environment(Workspace.self) private var workspace
    let openDrawer: () -> Void

    var body: some View {
        Group {
            if workspace.canGoForward || workspace.route != .home {
                Menu { actions } label: { label } primaryAction: { openDrawer() }
            } else {
                Button(action: openDrawer) { label }
            }
        }
        .accessibilityLabel("Open menu").accessibilityIdentifier("shell.menu")
    }

    private var label: some View { Label("Open menu", systemImage: "line.3.horizontal") }

    @ViewBuilder private var actions: some View {
        ShellForwardButton()
        if workspace.route != .home {
            Button("Home", systemImage: "house") { workspace.go(.home) }
        }
    }
}

/// Opens the drawer from a screen that has a back button. A long press lists the parents of a page.
struct ShellLocationButton: View {
    @Environment(Workspace.self) private var workspace
    let pageID: String?
    let openDrawer: () -> Void

    var body: some View {
        Menu {
            ShellForwardButton()
            Button("Home", systemImage: "house") { workspace.go(.home) }
            if let pageID {
                ForEach(workspace.pages.ancestors(of: pageID), id: \.id) { parent in
                    Button(parent.title, systemImage: "doc") { workspace.open(parent.id) }
                }
            }
        } label: {
            Label("Open menu", systemImage: "sidebar.leading")
        } primaryAction: {
            openDrawer()
        }
        .accessibilityLabel("Open menu")
        .accessibilityIdentifier("shell.location")
        .accessibilityHint(pageID == nil ? "Browse the workspace." : "Browse the workspace. Touch and hold for parent pages.")
    }
}

private struct ShellForwardButton: View {
    @Environment(Workspace.self) private var workspace

    var body: some View {
        if workspace.canGoForward {
            Button("Forward", systemImage: "chevron.forward") { workspace.forward() }
        }
    }
}

struct ShellCaptureButton: View {
    @Environment(Workspace.self) private var workspace

    var body: some View {
        Menu {
            Button("New page", systemImage: "square.and.pencil") { workspace.newPage() }
            Button("New folder…", systemImage: "folder.badge.plus") { workspace.pagePrompt = .newFolder(parent: workspace.focusedFolder) }
            Button("New database", systemImage: "tablecells") { workspace.newDatabase() }
            Button("From a template…", systemImage: "square.on.square") { workspace.pageSheet = .newFromTemplate(parent: nil) }
            Divider()
            Button("Record a meeting", systemImage: "waveform") { workspace.recordMeeting() }
            Button("Ask assistant", systemImage: "sparkles") { workspace.askAssistant(about: nil) }
            Divider()
            Button("Browse starters", systemImage: "rectangle.stack") { workspace.go(.templates) }
        } label: {
            Label("Quick capture", systemImage: "plus")
        } primaryAction: {
            Feedback.snap()
            workspace.showCapture = true
        }
        .accessibilityLabel("Quick capture").accessibilityIdentifier("shell.capture")
        .accessibilityHint("Capture a note or task, or create a new page.")
    }
}

/// The page shows its own title. The bar repeats it once that has scrolled away, on glass because the bar cannot see
/// the web view scroll and so draws no edge effect over it.
struct ShellPageTitle: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    let title: String
    let scroll: ScrollChrome

    var body: some View {
        let shown = scroll.titleHidden
        Text(title).font(.headline).lineLimit(1)
            .padding(.horizontal, 14).frame(minHeight: 44)
            .glassEffect()
            .opacity(shown ? 1 : 0)
            .animation(reduceMotion ? nil : .easeOut(duration: 0.16), value: shown)
            .accessibilityAddTraits(.isHeader)
            .accessibilityHidden(!shown)
            .allowsHitTesting(false)
    }
}

extension View {
    /// The title of a screen in a tab's stack, which is also its name in the back button of the next one.
    func shellTitle(_ title: String) -> some View {
        navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
    }
}

struct ShellSymbol: View {
    let symbol: String
    init(_ symbol: String) { self.symbol = symbol }
    var body: some View {
        Image(systemName: symbol).font(.body.weight(.medium))
            .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
            .frame(width: 44, height: 44).contentShape(Rectangle())
    }
}
