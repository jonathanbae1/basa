import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

extension FolderLayout.Section {
    var title: String {
        switch self {
        case .pages: String(localized: "Pages")
        case .tasks: String(localized: "Tasks")
        case .connections: String(localized: "Connections")
        }
    }
}

extension FolderConnection.Kind {
    var title: String {
        switch self {
        case .web: String(localized: "Website")
        case .repo: String(localized: "Repository")
        case .directory: String(localized: "Folder")
        }
    }

    var symbol: String {
        switch self {
        case .web: "globe"
        case .repo: "chevron.left.forwardslash.chevron.right"
        case .directory: "folder.badge.gearshape"
        }
    }
}

/// How a picture sits in the cover's frame, as the desktop app frames it: filled or whole, zoomed and placed. `x` and
/// `y` are CSS `object-position` fractions. The framed picture is baked into the file the page's cover names.
struct CoverFrame: Equatable {
    enum Fit: String, CaseIterable, Identifiable {
        case fill, contain
        var id: String { rawValue }
    }

    static let size = CGSize(width: 1_500, height: 480)
    static let maxZoom: CGFloat = 4

    var fit = Fit.fill
    var zoom: CGFloat = 1
    var x: CGFloat = 0.5
    var y: CGFloat = 0.5

    /// Where a picture of `image` lands in a frame of `box`.
    func placement(_ image: CGSize, in box: CGSize) -> CGRect {
        guard image.width > 0, image.height > 0 else { return .zero }
        let across = box.width / image.width, down = box.height / image.height
        let scale = (fit == .fill ? max(across, down) : min(across, down)) * zoom
        let width = image.width * scale, height = image.height * scale
        return CGRect(x: (box.width - width) * x, y: (box.height - height) * y, width: width, height: height)
    }

    /// The framing after the picture moves by `delta` points of a frame of `box`.
    func moved(_ image: CGSize, in box: CGSize, by delta: CGSize) -> CoverFrame {
        let placed = placement(image, in: box)
        var next = self
        let slackX = box.width - placed.width, slackY = box.height - placed.height
        if abs(slackX) > 0.5 { next.x = min(1, max(0, x + delta.width / slackX)) }
        if abs(slackY) > 0.5 { next.y = min(1, max(0, y + delta.height / slackY)) }
        return next
    }

    /// The baked picture: JPEG when the frame is full and opaque, PNG when it has see-through edges.
    @MainActor func bake(_ image: UIImage) -> (data: Data, name: String)? {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        let placed = placement(image.size, in: Self.size)
        let full = placed.insetBy(dx: -0.5, dy: -0.5).contains(CGRect(origin: .zero, size: Self.size))
        let alpha = image.cgImage?.alphaInfo
        let opaque = full && (alpha == CGImageAlphaInfo.none || alpha == .noneSkipFirst || alpha == .noneSkipLast)
        format.opaque = opaque
        let renderer = UIGraphicsImageRenderer(size: Self.size, format: format)
        let picture = renderer.image { _ in image.draw(in: placed) }
        if opaque { return picture.jpegData(compressionQuality: 0.86).map { ($0, "folder-cover.jpg") } }
        return picture.pngData().map { ($0, "folder-cover.png") }
    }
}

/// A picture of the vault or of the web named by a page cover.
struct FolderCoverImage: View {
    @Environment(Workspace.self) private var workspace
    /// A vault path or an address. A `gradient-N` cover is the editor's own and shows `fallback`.
    let cover: String
    let fallback: AnyView
    @State private var image: UIImage?

    var body: some View {
        Group {
            if cover.hasPrefix("http"), let url = URL(string: cover) {
                AsyncImage(url: url) { $0.resizable().scaledToFill() } placeholder: { fallback }
            } else if let image {
                Image(uiImage: image).resizable().scaledToFill()
            } else {
                fallback
            }
        }
        .task(id: cover) { image = await Self.load(cover, in: workspace) }
    }

    /// The picture of a vault file, downloaded first when only the hub has it.
    static func load(_ path: String, in workspace: Workspace) async -> UIImage? {
        guard !path.hasPrefix("gradient-"), !path.hasPrefix("http") else { return nil }
        var url = BasaSchemeHandler.attachment(root: workspace.root, relative: path)
        if url == nil {
            do { try await workspace.sync.download(path: path) } catch { return nil }
            url = BasaSchemeHandler.attachment(root: workspace.root, relative: path)
        }
        guard let url else { return nil }
        return await Task.detached(priority: .userInitiated) {
            UIImage(contentsOfFile: url.path).flatMap { image in
                let longest = max(image.size.width, image.size.height)
                guard longest > 2_400 else { return image }
                let scale = 2_400 / longest
                return image.preparingThumbnail(of: CGSize(width: image.size.width * scale, height: image.size.height * scale))
            }
        }.value
    }
}

/// Customize folder: which sections the overview shows and in what order, its cover and icon, and how pages show.
/// Saved with the workspace, so every device shows the folder the same way.
struct FolderCustomize: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    let folderID: String
    /// The stored list as the sheet read it: what a save replaces.
    @State private var base: [String]?
    @State private var layout = FolderLayout()
    @State private var cover: String?
    @State private var ink = FolderCoverArt.Ink.pixel
    @State private var batch: UInt32 = 0
    @State private var opened: FolderCoverArt?
    @State private var photo: PhotosPickerItem?
    @State private var choosingFile = false
    @State private var framing: FramingSource?
    @State private var removing = false
    @State private var saving = false
    @State private var failure: String?

    private struct FramingSource: Identifiable {
        let id = UUID()
        let image: UIImage
    }

    private var changed: Bool { base.map { layout.stored() != $0 } ?? false }

    var body: some View {
        NavigationStack {
            CanvasList {
                sectionsSection
                Section("Icon") { Toggle("Show icon", isOn: $layout.showsIcon) }
                Section("Pages") {
                    Picker("Pages", selection: $layout.pageCards) {
                        Text("List").tag(false)
                        Text("Cards").tag(true)
                    }.pickerStyle(.segmented)
                }
                coverSection
                Button("Reset to default") { layout.reset() }.disabled(layout.isDefault)
            }
            .disabled(saving || base == nil)
            .navigationTitle("Customize folder").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(saving) }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { save() }.disabled(saving || !changed)
                }
            }
            .alert("Couldn’t save the folder", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(verbatim: failure ?? "") }
        }
        .interactiveDismissDisabled(saving)
        .holdsArrival(when: saving || changed)
        .task { if base == nil { await read() } }
        .fileImporter(isPresented: $choosingFile, allowedContentTypes: [.image]) { result in
            do {
                let url = try result.get()
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                try offer(Data(contentsOf: url))
            } catch { failure = error.localizedDescription }
        }
        .onChange(of: photo) {
            guard let item = photo else { return }
            photo = nil
            Task {
                do {
                    guard let data = try await item.loadTransferable(type: Data.self) else { return }
                    try offer(data)
                } catch { failure = error.localizedDescription }
            }
        }
        .sheet(item: $framing) { source in
            CoverFraming(image: source.image, replaces: cover != nil) { crop in
                framing = nil
                if let picture = crop.bake(source.image) { usePicture(picture.data, name: picture.name) }
            }
        }
        .confirmationDialog("Remove the folder’s picture?", isPresented: $removing, titleVisibility: .visible) {
            Button("Remove picture", role: .destructive) { removePicture() }
        } message: { Text("It is also this page’s cover, which is removed too.") }
    }

    private var sectionsSection: some View {
        Section("Sections") {
            ForEach(layout.entries, id: \.section) { entry in
                Toggle(isOn: Binding(get: { entry.shown }, set: { layout.show(entry.section, $0) })) {
                    Text(verbatim: entry.section.title)
                }
            }
            .onMove { layout.move(fromOffsets: $0, toOffset: $1) }
        }
    }

    @ViewBuilder private var coverSection: some View {
        Section {
            Picker("Cover", selection: Binding(get: { coverMode }, set: { setCoverMode($0) })) {
                Text("Automatic").tag(0)
                Text("Drawn").tag(1)
                Text("Hidden").tag(2)
            }
            if coverMode != 2 {
                Picker("Placement", selection: $layout.wide) {
                    Text("Beside the title").tag(false)
                    Text("Across the top").tag(true)
                }
                drawings
                PhotosPicker(selection: $photo, matching: .images) {
                    Label("Choose a photo…", systemImage: "photo")
                }
                Button("Choose an image file…", systemImage: "doc") { choosingFile = true }
                if let cover {
                    if !cover.hasPrefix("gradient-") && !cover.hasPrefix("http") {
                        Button("Adjust the picture…", systemImage: "crop") { adjust(cover) }
                    }
                    Button("Remove picture", systemImage: "trash", role: .destructive) { removing = true }
                }
            }
        } header: { Text("Cover") } footer: {
            Text("A picture of your own is also this page’s cover: it shows above the page and syncs with it.")
        }
    }

    private var drawings: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Picker("Style", selection: $ink) {
                    Text("Pixels").tag(FolderCoverArt.Ink.pixel)
                    Text("Characters").tag(FolderCoverArt.Ink.character)
                }.pickerStyle(.segmented)
                Button("Previous drawings", systemImage: "chevron.backward") { batch -= 1 }
                    .labelStyle(.iconOnly).buttonStyle(.borderless).disabled(batch == 0)
                Button("More drawings", systemImage: "shuffle") { batch += 1 }
                    .labelStyle(.iconOnly).buttonStyle(.borderless)
            }
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 2), spacing: 8) {
                ForEach(FolderCoverArt.offer(folderID: folderID, ink: ink, batch: batch, opened: opened), id: \.self) { art in
                    Button {
                        Feedback.selection()
                        layout.setCover(.drawn(art))
                    } label: {
                        FolderCoverView(folderID: folderID, art: art, height: 48)
                            .background(FolderColor.color(for: folderID).opacity(0.1))
                            .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                            .overlay {
                                RoundedRectangle(cornerRadius: 10, style: .continuous)
                                    .strokeBorder(layout.cover == .drawn(art) ? Color.basaAccent : Color.primary.opacity(0.12),
                                                  lineWidth: layout.cover == .drawn(art) ? 2 : 0.5)
                            }
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(Text("Drawn cover"))
                    .accessibilityAddTraits(layout.cover == .drawn(art) ? .isSelected : [])
                }
            }
        }
    }

    private var coverMode: Int {
        switch layout.cover {
        case .automatic: 0
        case .drawn: 1
        case .hidden: 2
        }
    }

    private func setCoverMode(_ mode: Int) {
        switch mode {
        case 0: layout.setCover(.automatic)
        case 1: layout.setCover(.drawn(opened ?? .automatic(folderID: folderID)))
        default: layout.setCover(.hidden)
        }
    }

    private func read() async {
        let root = workspace.root, id = folderID
        do {
            let (stored, picture) = try await workspace.perform { vault in
                (try FolderRecords.layout(root: root, folderID: id), vault.pageCover(pageId: id))
            }
            base = stored
            layout = FolderLayout(stored)
            cover = picture
            if case let .drawn(art) = layout.cover { opened = art; ink = art.ink }
        } catch {
            failure = error.localizedDescription
        }
    }

    /// Opens the framing sheet on a chosen picture.
    private func offer(_ data: Data) throws {
        guard data.count <= 25_000_000, let image = UIImage(data: data) else {
            throw FolderRecordError(String(localized: "This picture can’t be used."))
        }
        framing = FramingSource(image: image)
    }

    private func adjust(_ path: String) {
        Task {
            if let image = await FolderCoverImage.load(path, in: workspace) { framing = FramingSource(image: image) }
            else { failure = String(localized: "This picture can’t be used.") }
        }
    }

    /// A folder that is only a directory has no page to hold a cover or to share records with yet.
    private func ensurePage() async throws {
        guard workspace.page(folderID)?.hasFile == false else { return }
        let id = folderID
        try await workspace.perform { vault in
            _ = try vault.apply([VaultHandle.command("page.setFolder", ["id": id, "folder": true])])
        }
    }

    private func setPicture(_ path: String?) async throws {
        try await ensurePage()
        let id = folderID
        try await workspace.perform { vault in
            _ = try vault.apply([VaultHandle.command("page.setCover", ["id": id, "cover": path as Any? ?? NSNull()])])
        }
        cover = path
        workspace.refresh()
    }

    private func usePicture(_ data: Data, name: String) {
        saving = true
        Task {
            defer { saving = false }
            do {
                let stored = try await workspace.perform { try $0.storeFile(name: name, bytes: data) }
                guard let path = try editorObject(stored)["id"] as? String else {
                    throw FolderRecordError(String(localized: "This picture can’t be used."))
                }
                try await setPicture(path)
                // The new picture replaces a drawn cover, at once as the picture itself.
                if let before = base {
                    var saved = FolderLayout(before)
                    saved.setCover(.automatic)
                    try await store(before: before, sections: saved.stored())
                    base = saved.stored()
                }
                layout.setCover(.automatic)
                Feedback.success()
            } catch { failure = Workspace.message(for: error) }
        }
    }

    private func removePicture() {
        saving = true
        Task {
            defer { saving = false }
            do { try await setPicture(nil) } catch { failure = Workspace.message(for: error) }
        }
    }

    private func store(before: [String], sections: [String]) async throws {
        guard before != sections else { return }
        try await ensurePage()
        let root = workspace.root, id = folderID
        try await workspace.perform { _ in
            try FolderRecords.saveLayout(root: root, folderID: id, before: before, sections: sections)
        }
        workspace.scheduleSync()
    }

    private func save() {
        guard let before = base else { return }
        saving = true
        Task {
            defer { saving = false }
            do {
                try await store(before: before, sections: layout.stored())
                Feedback.success()
                dismiss()
            } catch {
                Feedback.error()
                failure = Workspace.message(for: error)
                // Another device's change won: show it, so that the next save is made knowing it.
                await read()
            }
        }
    }
}

/// Place a picture in the cover's frame before it is saved.
private struct CoverFraming: View {
    @Environment(\.dismiss) private var dismiss
    let image: UIImage
    let replaces: Bool
    let save: (CoverFrame) -> Void
    @State private var crop = CoverFrame()
    @State private var start: CoverFrame?
    @State private var box = CGSize(width: 340, height: 109)
    @State private var confirming = false

    var body: some View {
        NavigationStack {
            CanvasForm {
                Section {
                    GeometryReader { geometry in
                        let placed = crop.placement(image.size, in: geometry.size)
                        Image(uiImage: image).resizable()
                            .frame(width: placed.width, height: placed.height)
                            .position(x: placed.midX, y: placed.midY)
                    }
                    .aspectRatio(CoverFrame.size.width / CoverFrame.size.height, contentMode: .fit)
                    .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .contentShape(Rectangle())
                    .onGeometryChange(for: CGSize.self) { $0.size } action: { box = $0 }
                    .gesture(DragGesture(minimumDistance: 1)
                        .onChanged { drag in
                            let from = start ?? crop
                            start = from
                            crop = from.moved(image.size, in: box, by: drag.translation)
                        }
                        .onEnded { _ in start = nil })
                    .accessibilityLabel(Text("Picture position. Drag to move."))
                } footer: { Text("Drag the picture to place it.") }
                Section {
                    Picker("Fit", selection: $crop.fit) {
                        Text("Fill").tag(CoverFrame.Fit.fill)
                        Text("Fit").tag(CoverFrame.Fit.contain)
                    }.pickerStyle(.segmented)
                    LabeledContent("Zoom") {
                        Slider(value: $crop.zoom, in: 1...CoverFrame.maxZoom, step: 0.25)
                        Text(verbatim: "\(Int((crop.zoom * 100).rounded()))%").monospacedDigit().frame(minWidth: 48)
                    }
                    Button("Reset position") { crop = CoverFrame() }.disabled(crop == CoverFrame())
                }
            }
            .navigationTitle("Adjust picture").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") { if replaces { confirming = true } else { save(crop) } }
                }
            }
            .confirmationDialog("Replace the page’s cover?", isPresented: $confirming, titleVisibility: .visible) {
                Button("Replace cover") { save(crop) }
            }
        }
    }
}

/// Connect a website, a repository or a folder to a folder, or change one.
struct ConnectionEditor: View {
    struct Draft: Identifiable {
        let id = UUID()
        var kind: FolderConnection.Kind
        var old: FolderConnection?
    }

    @Environment(\.dismiss) private var dismiss
    let draft: Draft
    let save: (FolderConnection, FolderConnection?) async throws -> Void
    @State private var input = ""
    @State private var saving = false
    @State private var failure: String?

    var body: some View {
        NavigationStack {
            CanvasForm {
                Section {
                    if draft.kind == .web {
                        TextField("Website address", text: $input)
                            .keyboardType(.URL).textContentType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                            .accessibilityIdentifier("connection.input")
                    } else {
                        TextField("Name", text: $input).autocorrectionDisabled().accessibilityIdentifier("connection.input")
                    }
                } footer: {
                    if draft.kind == .web {
                        Text("Website links sync with the workspace. Links containing ? or # stay on this iPhone.")
                    } else {
                        Text("The name syncs with the workspace. Choose where it is on each computer.")
                    }
                }
                if let failure { Text(verbatim: failure).foregroundStyle(.red) }
            }
            .navigationTitle(draft.kind.title).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save", action: submit)
                        .disabled(saving || input.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
            }
        }
        .presentationDetents([.medium])
        .holdsArrival(when: !input.isEmpty && input != (draft.old?.url ?? draft.old?.name ?? ""))
        .onAppear { if input.isEmpty { input = draft.old?.url ?? draft.old?.name ?? "" } }
    }

    private func submit() {
        saving = true
        failure = nil
        Task {
            defer { saving = false }
            do {
                let next = try FolderConnection.make(id: draft.old?.id ?? newPageID(), kind: draft.kind, input: input)
                try await save(next, draft.old)
                Feedback.success()
                dismiss()
            } catch { failure = error.localizedDescription }
        }
    }
}
