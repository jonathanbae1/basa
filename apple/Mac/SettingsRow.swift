import SwiftUI

// New in Basa: the two pieces every category of the Settings window is made of. A `SettingsGroup` is a section
// heading over a card; a `SettingsRow` is one line of the card: a bold label with a one-line grey description on the left, and
// the control on the right (a toggle, a popup, a button, or grey text when the row only states a fact).

struct SettingsRow<Control: View, Footer: View>: View {
    let label: String
    var detail: String?
    /// The accessibility identifier of the description, for a line a test reads (a status).
    var detailIdentifier: String?
    @ViewBuilder var control: Control
    @ViewBuilder var footer: Footer

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .center, spacing: 16) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(label)
                        .fontWeight(.semibold)
                    if let detail {
                        if let detailIdentifier {
                            description(detail).accessibilityIdentifier(detailIdentifier)
                        } else {
                            description(detail)
                        }
                    }
                }
                Spacer(minLength: 16)
                control
            }
            footer
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func description(_ text: String) -> some View {
        Text(text)
            .font(.callout)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}

extension SettingsRow where Footer == EmptyView {
    init(_ label: String, detail: String? = nil, detailIdentifier: String? = nil, @ViewBuilder control: () -> Control) {
        self.init(label: label, detail: detail, detailIdentifier: detailIdentifier, control: control, footer: { EmptyView() })
    }
}

extension SettingsRow {
    init(_ label: String, detail: String? = nil, detailIdentifier: String? = nil, @ViewBuilder control: () -> Control, @ViewBuilder footer: () -> Footer) {
        self.init(label: label, detail: detail, detailIdentifier: detailIdentifier, control: control, footer: footer)
    }
}

/// A section heading over a card of rows. Dividers go between the rows; a group with no row draws nothing, not even its heading.
struct SettingsGroup<Content: View>: View {
    var title: String?
    @ViewBuilder var content: Content

    var body: some View {
        Group(subviews: content) { rows in
            if !rows.isEmpty {
                VStack(alignment: .leading, spacing: 6) {
                    if let title {
                        Text(title)
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(.secondary)
                            .padding(.leading, 4)
                    }
                    VStack(spacing: 0) {
                        ForEach(rows) { row in
                            row
                            if row.id != rows.last?.id { Divider() }
                        }
                    }
                    .background(RoundedRectangle(cornerRadius: 10).fill(Color.primary.opacity(0.04)))
                    .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(Color.primary.opacity(0.1)))
                }
            }
        }
    }
}

/// The text a row shows in place of a control when it only states a fact.
struct SettingsValue: View {
    let text: String
    var monospaced = false

    init(_ text: String, monospaced: Bool = false) {
        self.text = text
        self.monospaced = monospaced
    }

    var body: some View {
        Text(text)
            .font(monospaced ? .system(.callout, design: .monospaced) : .callout)
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .truncationMode(.middle)
            .textSelection(.enabled)
    }
}

/// A shortcut as the menus write it, in a small key cap.
struct SettingsKeys: View {
    let text: String

    init(_ text: String) { self.text = text }

    var body: some View {
        Text(text)
            .font(.system(.callout, design: .rounded).weight(.medium))
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(RoundedRectangle(cornerRadius: 6).fill(Color.primary.opacity(0.08)))
            .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(Color.primary.opacity(0.1)))
    }
}
