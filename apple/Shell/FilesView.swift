import Observation
import QuickLook
import QuickLookThumbnailing
import SwiftUI
import UniformTypeIdentifiers
#if os(macOS)
import AppKit
#endif

/// How the Files screen orders its rows. Each order has its own direction: names A to Z, the newest and the largest first.
enum FileSort: String, CaseIterable, Hashable, Sendable {
    case name, date, size

    var title: String {
        switch self {
        case .name: String(localized: "Name")
        case .date: String(localized: "Date")
        case .size: String(localized: "Size")
        }
    }
}

/// What a file's name says it is: the system's description of its type, and a symbol that stands for it until a thumbnail
/// is drawn, or for good when the file has none.
enum FileKind {
    private static func type(of name: String) -> UTType? {
        let ext = (name as NSString).pathExtension
        return ext.isEmpty ? nil : UTType(filenameExtension: ext)
    }

    static func label(for name: String) -> String {
        if let description = type(of: name)?.localizedDescription, !description.isEmpty {
            return description.prefix(1).uppercased() + description.dropFirst()
        }
        let ext = (name as NSString).pathExtension
        return ext.isEmpty ? String(localized: "File") : String(localized: "\(ext.uppercased()) file")
    }

    static func symbol(for name: String) -> String {
        guard let type = type(of: name) else { return "doc" }
        if type.conforms(to: .image) { return "photo" }
        if type.conforms(to: .pdf) { return "doc.richtext" }
        if type.conforms(to: .audio) { return "waveform" }
        if type.conforms(to: .movie) || type.conforms(to: .video) { return "film" }
        if type.conforms(to: .archive) { return "doc.zipper" }
        if type.conforms(to: .spreadsheet) { return "tablecells" }
        if type.conforms(to: .presentation) { return "rectangle.on.rectangle" }
        if type.conforms(to: .text) || type.conforms(to: .sourceCode) { return "doc.text" }
        return "doc"
    }
}

@MainActor @Observable
final class FilesModel {
    private let store: any VaultStore
    private var listRead = 0
    private(set) var files: [VaultFile] = []
    private(set) var isLoaded = false
    private(set) var readError: String?
    /// While files are being stored.
    private(set) var isAdding = false
    /// What went wrong in the last Add, one line per file; `nil` while the last Add stored everything it was given.
    private(set) var addError: String?
    /// The text the names are filtered by.
    var filter = ""
    var sort: FileSort = .date

    init(store: any VaultStore) { self.store = store }

    /// The files whose name holds `filter` (ignoring case and accents), in the order `sort` names.
    var visible: [VaultFile] { Self.arranged(files, filter: filter, sort: sort) }

    static func arranged(_ files: [VaultFile], filter: String, sort: FileSort) -> [VaultFile] {
        let words = filter.trimmingCharacters(in: .whitespacesAndNewlines)
        let kept = words.isEmpty ? files : files.filter {
            $0.name.range(of: words, options: [.caseInsensitive, .diacriticInsensitive]) != nil
        }
        let byName: (VaultFile, VaultFile) -> Bool = {
            switch $0.name.localizedStandardCompare($1.name) {
            case .orderedAscending: true
            case .orderedDescending: false
            case .orderedSame: $0.path < $1.path
            }
        }
        switch sort {
        case .name: return kept.sorted(by: byName)
        case .date: return kept.sorted { $0.modified != $1.modified ? $0.modified > $1.modified : byName($0, $1) }
        case .size: return kept.sorted { $0.size != $1.size ? $0.size > $1.size : byName($0, $1) }
        }
    }

    func reload() async {
        listRead += 1
        let read = listRead
        do {
            let listed = try await store.files()
            guard read == listRead, !Task.isCancelled else { return }
            files = listed
            isLoaded = true
            readError = nil
        } catch {
            if read == listRead, !Task.isCancelled { readError = error.localizedDescription }
        }
    }

    /// Stores the files at `urls` as attachments, through the vault's own write path, then lists the vault again. A file
    /// that cannot be read or stored is named in `addError`; the others are stored.
    func add(_ urls: [URL]) async {
        guard !urls.isEmpty, !isAdding else { return }
        isAdding = true
        defer { isAdding = false }
        var failures: [String] = []
        for url in urls {
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            do {
                let bytes = try await Task.detached { try Data(contentsOf: url) }.value
                _ = try await store.storeFile(name: url.lastPathComponent, bytes: bytes)
            } catch {
                failures.append("\(url.lastPathComponent): \(error.localizedDescription)")
            }
        }
        addError = failures.isEmpty ? nil : failures.joined(separator: "\n")
        await reload()
    }

    /// The file on disk, below the vault; `nil` when it is gone or the store has no folder.
    func url(of file: VaultFile) -> URL? {
        store.vaultRoot.flatMap { BasaSchemeHandler.safeFileURL(root: $0, relative: file.path) }
    }

    var vaultRoot: URL? { store.vaultRoot }
}

// New in Basa: the Files screen, the vault's files that are not pages (the `attachments` folder and any other file kept
// beside the pages), each with a thumbnail, its kind, size and date, and the pages that link it. A filter by name and
// the order (name, date or size) sit above the list. Clicking a file previews it with Quick Look; on the Mac a file also
// opens in its own app and shows in Finder, from the pointer's row actions or its context menu. Add Files stores what the
// file panel returns through the vault's attachment write path, as a file dropped on a page is. The screen follows the
// vault's change events while it is shown. On the iPhone the list and the preview are there, and Finder and the
// default app are not.
//
// Accessibility identifiers: `files.view`, `files.header`, `files.count`, `files.add` (the header's icon), `files.filter`
// (the name field), `files.sort` (the order), `files.error`, `files.empty` (nothing to list), `files.row.<path>`,
// `files.preview.<path>`, `files.open.<path>`, `files.reveal.<path>`, `files.page.<path>.<pageID>` (a page that links the
// file).

struct FilesView: View {
    let models: ShellModels
    @State private var previewed: URL?
    @State private var choosing = false

    private var model: FilesModel { models.files }

    var body: some View {
        let shown = model.visible
        ScreenPage(
            title: String(localized: "Files"), systemImage: Route.files.systemImage, count: model.isLoaded ? model.files.count : nil,
            identifier: "files", isLoaded: model.isLoaded || model.readError != nil
        ) {
            ScreenIconButton(title: String(localized: "Add Files…"), systemImage: "plus", identifier: "files.add") { choosing = true }
                .disabled(model.isAdding)
        } content: {
            if !model.files.isEmpty { controls }
            if let error = model.readError ?? model.addError {
                Label(error, systemImage: "exclamationmark.triangle")
                    .foregroundStyle(.red)
                    .accessibilityIdentifier("files.error")
            }
            if model.readError == nil {
                if model.files.isEmpty {
                    emptyState
                } else if shown.isEmpty {
                    CollectionEmptyState(systemImage: "magnifyingglass", message: String(localized: "No file matches this name."))
                } else {
                    list(shown)
                }
            }
        }
        .task { await model.reload() }
        .fileImporter(isPresented: $choosing, allowedContentTypes: [.data], allowsMultipleSelection: true) { result in
            guard case .success(let urls) = result else { return }
            Task { await model.add(urls) }
        }
        .quickLookPreview($previewed)
    }

    // MARK: Pieces

    private var controls: some View {
        let field = HStack(spacing: 6) {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary).accessibilityHidden(true)
            TextField("Filter by name", text: Binding(get: { model.filter }, set: { model.filter = $0 }))
                .textFieldStyle(.plain)
                .accessibilityIdentifier("files.filter")
            if !model.filter.isEmpty {
                Button { model.filter = "" } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(.secondary).touchTarget()
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear filter")
            }
        }
        .padding(.horizontal, 10)
        .frame(minHeight: PlatformMetrics.isTouch ? PlatformMetrics.touchTarget : 30)
        .cardSurface()
        let order = Picker("Sort by", selection: Binding(get: { model.sort }, set: { model.sort = $0 })) {
            ForEach(FileSort.allCases, id: \.self) { Text($0.title).tag($0) }
        }
        .labelsHidden()
        .pickerStyle(.segmented)
        .fixedSize(horizontal: true, vertical: false)
        .help("Order the files by name, by date (newest first) or by size (largest first)")
        .accessibilityLabel("Sort by")
        .accessibilityIdentifier("files.sort")
        return Group {
            if PlatformMetrics.isTouch {
                VStack(alignment: .leading, spacing: 10) { field; order }
            } else {
                HStack(spacing: 12) { field; order }
            }
        }
    }

    private var emptyState: some View {
        VStack(spacing: 8) {
            Image(systemName: Route.files.systemImage).font(.system(size: 30, weight: .light))
            Text("No files yet").font(.system(size: 15, weight: .medium))
            Text("Files you attach to a page, or add here, are kept in the vault's attachments folder.")
                .font(.system(size: 12))
                .multilineTextAlignment(.center)
        }
        .foregroundStyle(.secondary)
        .frame(maxWidth: .infinity)
        .padding(.top, 48)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("files.empty")
    }

    private func list(_ files: [VaultFile]) -> some View {
        // the rows' fill starts 8 pt left of the header's icon and their text lines up with it
        LazyVStack(alignment: .leading, spacing: 2) {
            ForEach(files) { file in
                FileRow(
                    file: file, root: model.vaultRoot, url: { model.url(of: file) },
                    preview: { previewed = model.url(of: file) },
                    openPage: { models.tabs.open($0) }
                )
            }
        }
        .padding(.horizontal, -8)
    }
}

/// One file: its thumbnail, its name, its kind, size and date, and the pages that link it. The grey fill under the pointer
/// is the one the sidebar's rows have, and the Mac's two actions come in with it.
private struct FileRow: View {
    let file: VaultFile
    let root: URL?
    let url: () -> URL?
    let preview: () -> Void
    let openPage: (PageID) -> Void

    @Environment(\.vaultAccent) private var accent
    @State private var hovered = false
    #if os(macOS)
    private enum Action { case open, reveal }
    @FocusState private var focus: Action?
    #endif

    /// The pages named on the row before the rest go into a menu.
    private static let pagesShown = 3

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 12) {
                Button(action: preview) {
                    HStack(spacing: 12) {
                        FileThumbnail(file: file, root: root)
                        caption
                        Spacer(minLength: 0)
                    }
                    .contentShape(Rectangle())
                }
                .ringButton(cornerRadius: CardRadius.control)
                .accessibilityLabel(file.name)
                .accessibilityHint("Previews the file")
                .accessibilityIdentifier("files.preview.\(file.path)")
                #if os(macOS)
                actions
                    .opacity(hovered || focus != nil ? 1 : 0)
                    .allowsHitTesting(hovered || focus != nil)
                #endif
            }
            if !file.linkedFrom.isEmpty { pages }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 6)
        .background(rowBackground(isSelected: false, hovered: hovered, accent: accent))
        .contentShape(Rectangle())
        .onHover { hovered = $0 }
        .contextMenu { menu }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("files.row.\(file.path)")
    }

    private var caption: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(file.name)
                .lineLimit(1)
                .truncationMode(.middle)
            Text("\(FileKind.label(for: file.name)) · \(Self.size(file.size)) · \(file.modified.formatted(date: .abbreviated, time: .omitted))")
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private static func size(_ bytes: Int64) -> String {
        ByteCountFormatter.string(fromByteCount: bytes, countStyle: .file)
    }

    /// "Linked from" and the first pages by title; the pages past `pagesShown` are in a menu.
    private var pages: some View {
        HStack(spacing: 10) {
            Text("Linked from")
                .font(.caption)
                .foregroundStyle(.secondary)
            ForEach(file.linkedFrom.prefix(Self.pagesShown)) { page in
                Button { openPage(page.id) } label: {
                    Text(page.title.isEmpty ? String(localized: "Untitled") : page.title).lineLimit(1).touchTarget()
                }
                .linkButtonStyle()
                .font(.caption)
                .accessibilityIdentifier("files.page.\(file.path).\(page.id)")
            }
            if file.linkedFrom.count > Self.pagesShown {
                Menu("+\(file.linkedFrom.count - Self.pagesShown) more") {
                    ForEach(file.linkedFrom.dropFirst(Self.pagesShown)) { page in
                        Button(page.title.isEmpty ? String(localized: "Untitled") : page.title) { openPage(page.id) }
                    }
                }
                .menuStyle(.button)
                .buttonStyle(.plain)
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize()
            }
            Spacer(minLength: 0)
        }
        .padding(.leading, FileThumbnail.side + 12)
    }

    @ViewBuilder private var menu: some View {
        Button("Preview", action: preview)
        #if os(macOS)
        Button("Open") { open() }
        Button("Reveal in Finder") { reveal() }
        #endif
        if !file.linkedFrom.isEmpty {
            Divider()
            ForEach(file.linkedFrom) { page in
                Button("Open \(page.title.isEmpty ? String(localized: "Untitled") : page.title)") { openPage(page.id) }
            }
        }
    }

    #if os(macOS)
    private func open() {
        if let url = url() { NSWorkspace.shared.open(url) }
    }

    private func reveal() {
        if let url = url() { NSWorkspace.shared.activateFileViewerSelecting([url]) }
    }

    private var actions: some View {
        HStack(spacing: 6) {
            Button { open() } label: { Text("Open") }
                .focused($focus, equals: .open)
                .focusEffectDisabled()
                .focusRing(focus == .open, cornerRadius: 8)
                .accessibilityLabel("Open \(file.name)")
                .accessibilityIdentifier("files.open.\(file.path)")
            Button { reveal() } label: { Text("Reveal in Finder") }
                .focused($focus, equals: .reveal)
                .focusEffectDisabled()
                .focusRing(focus == .reveal, cornerRadius: 8)
                .accessibilityLabel("Reveal \(file.name) in Finder")
                .accessibilityIdentifier("files.reveal.\(file.path)")
        }
        .buttonStyle(.bordered)
        .controlSize(.small)
    }
    #endif
}

/// The picture of a file: the system's thumbnail (an image's own pixels, a PDF's first page) once it is drawn, the symbol
/// of the file's kind before that and for a file that has no thumbnail.
private struct FileThumbnail: View {
    let file: VaultFile
    let root: URL?

    static let side: CGFloat = 40

    @Environment(\.displayScale) private var scale
    @State private var picture: CGImage?

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: CardRadius.chip).fill(Color.secondary.opacity(0.12))
            if let picture {
                Image(decorative: picture, scale: scale).resizable().scaledToFill()
            } else {
                Image(systemName: FileKind.symbol(for: file.name))
                    .font(.system(size: 17, weight: .light))
                    .foregroundStyle(.secondary)
            }
        }
        .frame(width: Self.side, height: Self.side)
        .clipShape(RoundedRectangle(cornerRadius: CardRadius.chip))
        .overlay(RoundedRectangle(cornerRadius: CardRadius.chip).strokeBorder(Color.hairline))
        .accessibilityHidden(true)
        .task(id: file) {
            guard let root, let url = BasaSchemeHandler.safeFileURL(root: root, relative: file.path) else { return }
            let request = QLThumbnailGenerator.Request(
                fileAt: url, size: CGSize(width: Self.side, height: Self.side), scale: scale, representationTypes: .thumbnail
            )
            picture = try? await QLThumbnailGenerator.shared.generateBestRepresentation(for: request).cgImage
        }
    }
}
