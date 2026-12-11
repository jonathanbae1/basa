import Foundation
import Observation
import SwiftUI

// New in Basa: a vault has a color and, if its owner wants one, an emoji, so that two vaults can be told
// apart in the vault switcher and in its list of recent vaults. Both are app settings of this device, kept in UserDefaults
// under a key per vault (`VaultIdentity.key`), and never written into the vault: the folder stays a plain folder of pages.

/// What a vault looks like in the vault switcher. `color` names one of `EditorSettings.accents`; no color means the vault's own
/// accent, and no emoji means the vault's initial.
struct VaultAppearance: Equatable {
    var color: String?
    var emoji: String?

    static let automatic = VaultAppearance()

    var isAutomatic: Bool { color == nil && emoji == nil }

    /// The color of the badge: the chosen one, else `automatic` (the accent of the vault).
    func color(dark: Bool, automatic: Color) -> Color {
        guard let color, let chosen = EditorSettings.accents.first(where: { $0.name == color }) else { return automatic }
        return dark ? chosen.dark : chosen.light
    }

    /// The first emoji of what was typed or pasted, else `nil`: a letter, a digit or punctuation is not an emoji, so the field
    /// that takes the emoji never ends up with the vault's initial in it.
    static func emoji(from text: String) -> String? {
        text.first { character in
            let scalars = character.unicodeScalars
            return scalars.contains { $0.properties.isEmojiPresentation }
                || (scalars.count > 1 && scalars.first?.properties.isEmoji == true)
        }.map(String.init)
    }

    /// The color a vault with no chosen color shows when it is not the open one: its accent, or the accent of the chosen colour
    /// theme, as `VaultAccent` resolves it for the open vault.
    static func automaticColor(of root: URL, dark: Bool) -> Color {
        if let theme = ThemeLibrary.selected() { return ShellPalette(theme).accent }
        let name = (try? VaultPreferences(root: root)?.stored())?["accent"] as? String
        return EditorSettings.accentColor(named: name, dark: dark)
    }
}

/// The appearances of the vaults, in UserDefaults: `basa.vaultAppearance.<VaultIdentity.key>` holds a dictionary with the keys
/// that were chosen. Choosing nothing removes the key.
struct VaultAppearanceStore {
    static let prefix = "basa.vaultAppearance."

    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) { self.defaults = defaults }

    /// The store of a launch: a probe, capture or test launch keeps to the suite it keeps its recent vaults in
    /// (`RecentVaultsStore`), so it never reads or changes the user's choices.
    init(launch: ShellLaunch) { self.init(defaults: RecentVaultsStore.defaults(for: launch)) }

    static func key(of root: URL) -> String { prefix + VaultIdentity.key(of: root) }

    func appearance(of root: URL) -> VaultAppearance {
        let stored = defaults.dictionary(forKey: Self.key(of: root)) as? [String: String] ?? [:]
        return VaultAppearance(color: stored["color"], emoji: stored["emoji"])
    }

    func set(_ appearance: VaultAppearance, for root: URL) {
        var stored: [String: String] = [:]
        stored["color"] = appearance.color
        stored["emoji"] = appearance.emoji
        if stored.isEmpty {
            defaults.removeObject(forKey: Self.key(of: root))
        } else {
            defaults.set(stored, forKey: Self.key(of: root))
        }
    }
}

/// The appearances for the views: reading one registers the view for changes, setting one redraws every switcher.
@MainActor @Observable
final class VaultAppearances {
    @ObservationIgnored private let store: VaultAppearanceStore
    private var revision = 0

    init(store: VaultAppearanceStore = VaultAppearanceStore()) { self.store = store }

    func appearance(of root: URL?) -> VaultAppearance {
        _ = revision
        return root.map(store.appearance(of:)) ?? .automatic
    }

    func set(_ appearance: VaultAppearance, for root: URL) {
        store.set(appearance, for: root)
        revision += 1
    }
}

/// The badge of a vault: its emoji, or its initial, on its color.
struct VaultBadge: View {
    var name: String
    var appearance: VaultAppearance
    var color: Color
    var side: CGFloat
    var fontSize: CGFloat

    var body: some View {
        Group {
            if let emoji = appearance.emoji {
                Text(emoji).font(.system(size: fontSize + 2))
            } else {
                Text(String(name.prefix(1)).uppercased())
                    .font(.system(size: fontSize, weight: .bold))
                    .foregroundStyle(color)
            }
        }
        .frame(width: side, height: side)
        .background(color.opacity(appearance.emoji == nil ? selectedRowOpacity : 0.22), in: RoundedRectangle(cornerRadius: 5))
        .accessibilityHidden(true)
    }
}

#if os(macOS)
import AppKit

extension VaultAppearance {
    /// The dot a menu item of a vault carries in front of its name. Not a template image, so the menu keeps its color.
    static func dot(_ color: Color) -> Image {
        let size = NSSize(width: 10, height: 10)
        let image = NSImage(size: size, flipped: false) { rect in
            NSColor(color).setFill()
            NSBezierPath(ovalIn: rect).fill()
            return true
        }
        image.isTemplate = false
        return Image(nsImage: image)
    }
}

/// "Vault Appearance…": the color and the emoji of the open vault, in a sheet over the window.
struct VaultAppearanceEditor: View {
    var name: String
    var appearance: VaultAppearance
    /// The color of the vault when it has no chosen one: its accent.
    var automaticColor: Color
    var onChange: (VaultAppearance) -> Void
    var onDone: () -> Void

    @Environment(\.colorScheme) private var colorScheme
    @State private var emojiText = ""

    /// A short list to pick from; the field and Characters… take any other.
    static let suggestions = ["📚", "🗂️", "📝", "💼", "🏠", "🎓", "🔬", "🎨", "🎵", "✈️", "🌱", "💡", "🧪", "🚀", "🔒", "⭐"]

    private var dark: Bool { colorScheme == .dark }
    private var shown: Color { appearance.color(dark: dark, automatic: automaticColor) }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Vault Appearance").font(.headline)
            HStack(spacing: 8) {
                VaultBadge(name: name, appearance: appearance, color: shown, side: 28, fontSize: 15)
                Text(name).lineLimit(1).truncationMode(.middle)
            }
            VStack(alignment: .leading, spacing: 6) {
                Text("Color").font(.caption).foregroundStyle(.secondary)
                HStack(spacing: 6) {
                    swatch(name: nil, fill: automaticColor, label: String(localized: "Automatic (the vault's accent)"))
                    ForEach(EditorSettings.accents, id: \.name) { accent in
                        swatch(name: accent.name, fill: dark ? accent.dark : accent.light, label: accent.name.capitalized)
                    }
                }
            }
            VStack(alignment: .leading, spacing: 6) {
                Text("Emoji").font(.caption).foregroundStyle(.secondary)
                HStack(spacing: 6) {
                    TextField("None", text: $emojiText)
                        .textFieldStyle(.roundedBorder)
                        .font(.system(size: 15))
                        .frame(width: 70)
                        .accessibilityIdentifier("vault.appearance.emoji")
                        .onChange(of: emojiText) { _, text in
                            // keeps the first emoji only; what is not one is dropped, so the field never holds a letter
                            let emoji = VaultAppearance.emoji(from: text)
                            if emoji != text { emojiText = emoji ?? "" }
                            var next = appearance
                            next.emoji = emoji
                            if next != appearance { onChange(next) }
                        }
                    Button("Characters…") { NSApp.orderFrontCharacterPalette(nil) }
                        .controlSize(.small)
                    Spacer(minLength: 0)
                    if appearance.emoji != nil {
                        Button("Remove") { emojiText = "" }
                            .controlSize(.small)
                    }
                }
                LazyVGrid(columns: Array(repeating: GridItem(.fixed(26), spacing: 4), count: 8), spacing: 4) {
                    ForEach(Self.suggestions, id: \.self) { emoji in
                        Button { emojiText = emoji } label: {
                            Text(emoji).font(.system(size: 16)).frame(width: 26, height: 26)
                        }
                        .buttonStyle(HoverRowButtonStyle())
                        .accessibilityLabel(emoji)
                    }
                }
            }
            HStack {
                Spacer()
                Button("Done", action: onDone)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("vault.appearance.done")
            }
        }
        .padding(20)
        .frame(width: 320)
        .onAppear { emojiText = appearance.emoji ?? "" }
        .accessibilityIdentifier("vault.appearance")
    }

    private func swatch(name chosen: String?, fill: Color, label: String) -> some View {
        let selected = appearance.color == chosen
        return Button {
            var next = appearance
            next.color = chosen
            onChange(next)
        } label: {
            ZStack {
                Circle().fill(fill)
                if chosen == nil {
                    // Automatic: the vault's accent, marked with an A
                    Image(systemName: "a.circle")
                        .font(.system(size: 9, weight: .bold))
                        .foregroundStyle(.white)
                }
            }
            .frame(width: 20, height: 20)
            .overlay(Circle().strokeBorder(Color.primary.opacity(selected ? 0.9 : 0), lineWidth: 2).padding(-3))
        }
        .buttonStyle(.plain)
        .help(label)
        .accessibilityLabel(label)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("vault.appearance.color.\(chosen ?? "automatic")")
    }
}
#endif
