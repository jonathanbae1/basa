import SwiftUI
import UniformTypeIdentifiers

private struct LibraryFile: Identifiable {
    let id: String
    let size: UInt64
    let links: [FfiPageRef]
    let local: Bool
    let removable: Bool

    var name: String { (id as NSString).lastPathComponent }
    var folder: String { (id as NSString).deletingLastPathComponent }
    var symbol: String {
        guard let type = UTType(filenameExtension: (name as NSString).pathExtension) else { return "doc" }
        if type.conforms(to: .image) { return "photo" }
        if type.conforms(to: .movie) { return "film" }
        if type.conforms(to: .audio) { return "waveform" }
        if type.conforms(to: .pdf) { return "doc.richtext" }
        if type.conforms(to: .archive) { return "doc.zipper" }
        return "doc.text"
    }
}

struct FilesView: View {
    @Environment(Workspace.self) private var workspace
    @State private var disk: [FfiVaultFile]?
    @State private var query = ""
    @State private var largeOnly = false
    @State private var busy: String?
    @State private var failure: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    private struct Preview: Identifiable { let id: URL }
    @State private var preview: Preview?
    @State private var removal: LibraryFile?
    @State private var adding = false
    @State private var importing = false
    @AppStorage("files.bySize") private var bySize = false

    private var files: [LibraryFile] {
        let large = workspace.sync.largeFiles
        let local = Dictionary(uniqueKeysWithValues: (disk ?? []).map { ($0.path, $0) })
        var rows = large.map { file in
            LibraryFile(id: file.path, size: file.size, links: local[file.path]?.linkedFrom ?? [],
                        local: file.downloaded, removable: file.downloaded)
        }
        if !largeOnly {
            let managed = Set(large.map(\.path))
            for file in local.values where !managed.contains(file.path) {
                rows.append(LibraryFile(id: file.path, size: file.size, links: file.linkedFrom,
                                        local: true, removable: false))
            }
        }
        if !query.isEmpty { rows.removeAll { !$0.id.localizedCaseInsensitiveContains(query) } }
        return rows.sorted {
            if largeOnly || bySize, $0.size != $1.size { return $0.size > $1.size }
            return $0.name.localizedStandardCompare($1.name) == .orderedAscending
        }
    }

    var body: some View {
        let results = files
        CanvasList(rows: .clear) {
            HStack {
                Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
                TextField("Search files", text: $query).autocorrectionDisabled()
                    .textInputAutocapitalization(.never).submitLabel(.search).frame(minHeight: 44)
                if !query.isEmpty {
                    Button { query = "" } label: {
                        Label("Clear search", systemImage: "xmark.circle.fill").labelStyle(.iconOnly)
                            .frame(width: 44, height: 44).contentShape(Rectangle())
                    }.buttonStyle(.borderless).foregroundStyle(.secondary)
                }
            }
            .padding(.leading, 12)
            .background(Color.basaCard, in: RoundedRectangle(cornerRadius: 13))
            .listRowSeparator(.hidden)
            HStack {
                Button { adding = true } label: {
                    if importing { HStack { ActivityMark(.transfer); Text("Adding files…") } }
                    else { Label("Add files…", systemImage: "plus") }
                }.disabled(importing).accessibilityIdentifier("files.add")
                Spacer()
                Picker("Sort by", selection: $bySize) {
                    Text("Name").tag(false)
                    Text("Size").tag(true)
                }.pickerStyle(.menu).labelsHidden()
            }
            .buttonStyle(.borderless).frame(minHeight: 44).listRowSeparator(.hidden)
            if !workspace.sync.largeFiles.isEmpty || largeOnly {
                Picker("Show files", selection: $largeOnly) {
                    Text("All files").tag(false)
                    Text("Large files").tag(true)
                }.pickerStyle(.segmented).listRowSeparator(.hidden)
            }
            if let failure {
                ContentUnavailableView {
                    Label("Couldn’t load files", systemImage: "folder")
                } description: { Text(failure) } actions: {
                    Button("Reload files") { Task { await reload() } }
                }.listRowSeparator(.hidden)
            } else if disk == nil {
                DelayedActivityMark(.waiting, label: "Loading files…").frame(maxWidth: .infinity).padding().listRowSeparator(.hidden)
            } else if results.isEmpty {
                if query.isEmpty {
                    ArtworkUnavailableView(largeOnly ? "No large files" : "No files yet", systemImage: "folder",
                        description: Text("Attachments and other files in this workspace appear here.")).listRowSeparator(.hidden)
                } else { ContentUnavailableView.search(text: query).listRowSeparator(.hidden) }
            } else {
                ForEach(results) { file in
                    fileRow(file)
                        .swipeActions(allowsFullSwipe: false) {
                            if file.removable && busy == nil { removeButton(file) }
                        }
                }
            }
        }
        .listStyle(.plain).scrollDismissesKeyboard(.interactively)
        .animation(reduceMotion ? nil : .snappy(duration: 0.22), value: largeOnly)
        .task(id: workspace.generation) { await reload() }
        .refreshable { await workspace.sync.synchronize(); await reload() }
        .fileImporter(isPresented: $adding, allowedContentTypes: [.item], allowsMultipleSelection: true) { result in
            do { add(try result.get()) } catch { workspace.report(error) }
        }
        .sheet(item: $preview) { file in
            DocumentPreview(url: file.id)
                .presentationDragIndicator(.visible)
        }
        .confirmationDialog("Remove this download?", isPresented: Binding(get: { removal != nil }, set: { if !$0 { removal = nil } }), titleVisibility: .visible, presenting: removal) { file in
            Button("Remove download", role: .destructive) { transfer(file, remove: true) }
        } message: { file in
            Text("\(file.name) will stay on the hub. You can download it again.")
        }
    }

    private func fileRow(_ file: LibraryFile) -> some View {
        let size = ByteCountFormatter.string(fromByteCount: Int64(clamping: file.size), countStyle: .file)
        return HStack(spacing: 4) {
            Button { open(file) } label: {
                HStack(spacing: 12) {
                    Image(systemName: file.symbol).font(.title2).foregroundStyle(.secondary).frame(width: 30)
                        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(file.name).lineLimit(2).truncationMode(.middle)
                        if !file.folder.isEmpty {
                            Text(file.folder).font(.caption).foregroundStyle(.secondary).lineLimit(2).truncationMode(.middle)
                        }
                        Text(verbatim: file.removable ? String(localized: "\(size) · On this iPhone") : size)
                            .font(.subheadline).foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 0)
                    if busy == file.id { ProgressView() }
                    else if !file.local {
                        Image(systemName: "icloud.and.arrow.down").foregroundStyle(.tint).font(.title3)
                            .accessibilityLabel("Download")
                    } else if !file.removable && file.links.isEmpty {
                        Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
                    }
                }.frame(minHeight: 56).contentShape(Rectangle())
            }.buttonStyle(.plain).accessibilityHint(file.local ? "Preview file" : "Download and preview file")
            if file.local || !file.links.isEmpty {
                Menu {
                    if file.local, let url = BasaSchemeHandler.attachment(root: workspace.root, relative: file.id) {
                        ShareLink(item: url) { Label("Share", systemImage: "square.and.arrow.up") }
                    }
                    if !file.links.isEmpty {
                        Section("Linked from") {
                            ForEach(file.links, id: \.id) { link in
                                Button(link.title.isEmpty ? "Untitled" : link.title, systemImage: "doc.text") { workspace.open(link.id) }
                            }
                        }
                    }
                    if file.removable { removeButton(file) }
                } label: {
                    Image(systemName: "ellipsis.circle").font(.title3).frame(width: 44, height: 44).contentShape(Rectangle())
                }.accessibilityLabel("Actions for \(file.name)")
            }
        }.disabled(busy != nil)
    }

    private func removeButton(_ file: LibraryFile) -> some View {
        Button("Remove download", systemImage: "icloud.slash", role: .destructive) { removal = file }
    }

    private func reload() async {
        failure = nil
        do {
            let items = try await workspace.perform { $0.listFiles() }
            if !Task.isCancelled { disk = items }
        } catch { if !Task.isCancelled { disk = nil; failure = error.localizedDescription } }
    }

    private func add(_ urls: [URL]) {
        importing = true
        Task {
            defer { importing = false }
            do {
                try await workspace.perform { vault in
                    for url in urls {
                        let scoped = url.startAccessingSecurityScopedResource()
                        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                        _ = try vault.storeFile(name: url.lastPathComponent, bytes: Data(contentsOf: url, options: .mappedIfSafe))
                    }
                }
                Feedback.success()
                workspace.scheduleSync()
            } catch { workspace.report(error) }
            await reload()
        }
    }

    private func open(_ file: LibraryFile) {
        if file.local, let url = BasaSchemeHandler.attachment(root: workspace.root, relative: file.id) {
            preview = Preview(id: url)
        } else {
            transfer(file, remove: false)
        }
    }

    private func transfer(_ file: LibraryFile, remove: Bool) {
        busy = file.id
        Task {
            defer { busy = nil }
            do {
                if remove {
                    try await workspace.sync.evict(path: file.id)
                    Feedback.success()
                } else {
                    try await workspace.sync.download(path: file.id)
                    guard let url = BasaSchemeHandler.attachment(root: workspace.root, relative: file.id) else {
                        throw CocoaError(.fileReadNoPermission)
                    }
                    preview = Preview(id: url)
                }
                await reload()
            } catch { workspace.report(error) }
        }
    }
}
