import SwiftUI

// New in Basa: the backlinks of the selected page, as the content of the popover that the page menu's
// "Backlinks (n)…" item opens (`PageToolbarMenu`). It lists the pages that link to the selected page, each with its title
// and one line of the text around the link, in the order the core returned them. Choosing a row opens that page and calls
// `onOpen`, which closes the popover. `MainWindow` keeps `BacklinksModel` loaded for the selected page, so the count in
// the menu is always current. The page itself ends with the same list ("Linked from", the editor's `LinkedFrom`).
//
// Accessibility identifiers: `backlinks.panel` (the popover content), `backlinks.list`,
// `backlinks.row.<sourcePageID>` (label: the title of the linking page; value: the link contexts),
// `backlinks.empty`, `backlinks.error`.

struct BacklinksView: View {
    /// The most the list takes before it scrolls.
    static let maxListHeight: CGFloat = 280

    var model: BacklinksModel
    var onOpen: () -> Void

    @State private var listHeight: CGFloat = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let message = model.errorMessage {
                note(message, color: .red)
                    .accessibilityIdentifier("backlinks.error")
            } else if model.pageID != nil, model.backlinks.isEmpty, !model.isLoading {
                note(String(localized: "No backlinks"), color: .secondary)
                    .accessibilityIdentifier("backlinks.empty")
            } else if !model.backlinks.isEmpty {
                list
            }
        }
        .frame(width: 300)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("backlinks.panel")
    }

    private func note(_ text: String, color: Color) -> some View {
        Text(text)
            .font(.callout)
            .foregroundStyle(color)
            .padding(12)
    }

    private var list: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(model.backlinks) { backlink in
                    row(backlink)
                }
            }
            .padding(6)
            .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { listHeight = $0 }
        }
        .frame(height: min(listHeight, Self.maxListHeight))
        .accessibilityIdentifier("backlinks.list")
    }

    private func row(_ backlink: Backlink) -> some View {
        Button {
            model.open(backlink)
            onOpen()
        } label: {
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 4) {
                    PageRefIcon(icon: backlink.icon, width: 16)
                    Text(backlink.title)
                        .font(.callout.weight(.medium))
                        .lineLimit(1)
                }
                if let context = backlink.contexts.first {
                    Text(context)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .hoverRowButton()
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(backlink.title)
        .accessibilityValue(backlink.contexts.joined(separator: " · "))
        .accessibilityIdentifier("backlinks.row.\(backlink.sourceID)")
    }
}

#Preview("Backlinks") {
    BacklinksView(model: BacklinksModel(store: FakeVaultStore(), tabs: Tabs()), onOpen: {})
}
