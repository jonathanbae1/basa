import SwiftUI

/// The assistant over the workspace. `pageID` is the page it was asked from; `selection` what was selected there.
/// or the data a button of the page attached, as JSON. `prompt` is a draft the page wrote, empty for a highlighted
/// text: it is shown for the person to send, never sent by itself.
struct AssistantRequest: Identifiable {
    let id = UUID()
    let pageID: String?
    var selection: String?
    var prompt: String?
}

/// A sheet that acts on pages. `BasaShell` presents it, so a page's menu works from any screen.
enum PageSheet: Identifiable {
    case move([String])
    case icon(String)
    case properties(String)
    case backlinks(String)
    case newFromTemplate(parent: String?)
    case fill(String)
    case share([Any])
    case appearance
    case homeSections

    var id: String {
        switch self {
        case let .move(ids): "move." + ids.joined(separator: ".")
        case let .icon(id): "icon." + id
        case let .properties(id): "properties." + id
        case let .backlinks(id): "backlinks." + id
        case let .newFromTemplate(parent): "template." + (parent ?? "")
        case let .fill(id): "fill." + id
        case .share: "share"
        case .appearance: "appearance"
        case .homeSections: "home"
        }
    }
}

/// A question with a short answer, asked in an alert.
enum PagePrompt: Equatable {
    case rename(String)
    case newFolder(parent: String?)
    case trash([String])
}

enum ChangeFeedback {
    case selection, success, warning, snap

    @MainActor func play() {
        switch self {
        case .selection: Feedback.selection()
        case .success: Feedback.success()
        case .warning: Feedback.warning()
        case .snap: Feedback.snap()
        }
    }
}

extension Workspace {
    func page(_ id: String?) -> FfiPageNode? {
        guard let id else { return nil }
        return pages.first { $0.id == id }
    }

    func title(of id: String) -> String { page(id)?.title ?? String(localized: "this page") }

    /// Goes where a notification or a link leads. A form with unsaved text stays open: the visit follows when the
    /// person has saved or discarded it.
    func arrive(_ visit: @escaping () -> Void) {
        arrival = visit
        arriveWhenClear()
    }

    fileprivate func arriveWhenClear() {
        guard drafts.isEmpty, let visit = arrival else { return }
        arrival = nil
        closeSheets()
        visit()
    }

    private func closeSheets() {
        showCapture = false
        showSettings = false
        showMeeting = false
        assistant = nil
        pageSheet = nil
        pagePrompt = nil
    }

    /// Saves the open page, then runs one page command. A second one is ignored while it runs.
    func act(_ action: @escaping () async throws -> Void) {
        guard !working else { return }
        working = true
        Task {
            defer { working = false }
            do {
                try await flushEditor?()
                try await action()
            } catch { report(error) }
        }
    }

    func change(_ commands: [[String: Any]], feedback: ChangeFeedback = .success, after: @escaping () -> Void = {}) {
        act { [self] in
            _ = try await perform { try $0.apply(commands) }
            feedback.play()
            refresh()
            after()
        }
    }

    func rename(_ id: String, to title: String) {
        change([VaultHandle.command("page.rename", ["id": id, "title": title])])
    }

    func duplicate(_ id: String) {
        let copy = newPageID()
        change([VaultHandle.command("page.duplicate", ["id": id, "newId": copy])]) { self.open(copy) }
    }

    /// `after` runs only when the move was made.
    func move(_ ids: [String], to parent: String?, after: @escaping () -> Void = {}) {
        change(outermost(ids).map { VaultHandle.command("page.move", ["id": $0, "parentId": parent as Any]) }, after: after)
    }

    /// Puts a page before or after its neighbour under the same parent.
    func shift(_ id: String, by step: Int) {
        guard let page = page(id) else { return }
        let siblings = pages.filter { $0.parentId == page.parentId }
        guard let index = siblings.firstIndex(where: { $0.id == id }), siblings.indices.contains(index + step) else { return }
        act { [self] in
            _ = try await perform { try $0.reorder(pageId: id, newIndex: UInt32(index + step)) }
            Feedback.selection()
            refresh()
        }
    }

    func trash(_ ids: [String]) {
        let roots = outermost(ids)
        let gone = trashTargets(roots)
        change(roots.map { VaultHandle.command("page.trash", ["id": $0]) }, feedback: .warning) { [self] in
            didTrash(gone)
        }
    }

    func trashTargets(_ roots: [String]) -> Set<String> {
        var gone = Set(roots)
        for id in roots { gone.formUnion(pages.descendants(of: id).map(\.id)) }
        return gone
    }

    func didTrash(_ gone: Set<String>) {
        if let focusedFolder, gone.contains(focusedFolder) { focus(on: nil) }
        switch route {
        case let .page(id), let .history(id): if gone.contains(id) { back() }
        default: break
        }
    }

    func pin(_ ids: [String], _ pinned: Bool) {
        change(ids.map { VaultHandle.command("page.setFavorite", ["id": $0, "favorite": pinned]) }, feedback: .selection)
    }

    func setFolder(_ id: String, _ folder: Bool) {
        change([VaultHandle.command("page.setFolder", ["id": id, "folder": folder])]) { [self] in
            if !folder, focusedFolder == id { focus(on: nil) }
        }
    }

    func setIcon(_ id: String, _ icon: String?) {
        change([VaultHandle.command("page.setIcon", ["id": id, "icon": icon as Any])], feedback: .selection)
    }

    func newFolder(title: String, parent: String?) {
        act { [self] in
            let id = try await perform { try $0.createFolder(title: title, parentID: parent) }
            Feedback.success()
            refresh()
            open(id)
        }
    }

    func saveAsTemplate(_ id: String) {
        let copy = newPageID()
        change([VaultHandle.command("page.saveAsTemplate", ["id": copy, "pageId": id])]) { self.go(.templates) }
    }

    func copyLink(_ id: String) {
        UIPasteboard.general.string = "basa://page/\(id)"
        Feedback.success()
    }

    func copyMarkdown(_ id: String) {
        act { [self] in
            UIPasteboard.general.string = try await perform { try $0.pageMarkdown(pageId: id) }
            Feedback.success()
        }
    }

    func shareText(_ id: String) {
        act { [self] in
            let body = try await perform { try $0.pageMarkdown(pageId: id) }
            let heading = page(id)?.title ?? String(localized: "Untitled")
            pageSheet = .share([body.isEmpty ? heading : "\(heading)\n\n\(body)"])
        }
    }

    /// The page as a Markdown file, or a folder when it has subpages or attachments.
    func exportMarkdown(_ id: String) {
        act { [self] in
            let folder = try exportFolder()
            let path = try await perform { try $0.exportMarkdown(pageId: id, destinationDir: folder.path) }
            pageSheet = .share([URL(fileURLWithPath: path)])
        }
    }

    func exportPDF(_ id: String) {
        act { [self] in
            guard route == .page(id), let printPage else {
                throw EditorError(String(localized: "Open the page before exporting it as a PDF."))
            }
            pageSheet = .share([try await printPage(title(of: id))])
        }
    }

    /// Only the newest export is kept: the share sheet may still read the file after it closes.
    func exportFolder() throws -> URL {
        let exports = FileManager.default.temporaryDirectory.appending(path: "Exports", directoryHint: .isDirectory)
        if FileManager.default.fileExists(atPath: exports.path) { try FileManager.default.removeItem(at: exports) }
        try FileManager.default.createDirectory(at: exports, withIntermediateDirectories: true)
        return exports
    }

    /// Opens the recorder over Meetings, where the recording and its note are once it closes.
    func recordMeeting() {
        act { [self] in
            go(.meetings)
            showMeeting = true
        }
    }

    /// From the open page when `pageID` is given. The selection is read before the save, which ends editing.
    func askAssistant(about pageID: String?) {
        guard !working else { return }
        Task {
            let selection = pageID == nil ? nil : await selectedText?()
            act { [self] in assistant = AssistantRequest(pageID: pageID, selection: selection) }
        }
    }

    /// The editor's `askAgent`: what the page wrote and attached is page content, kept apart from the person's words.
    func askAssistant(from pageID: String, prompt: String, context: [String: Any]) {
        guard route == .page(pageID), assistant == nil else { return }
        act { [self] in
            let attached: String?
            if context.isEmpty { attached = nil }
            else if context.count == 1, let text = context["selection"] as? String { attached = text }
            else {
                let data = try JSONSerialization.data(withJSONObject: context, options: [.prettyPrinted, .sortedKeys])
                attached = String(decoding: data, as: UTF8.self)
            }
            assistant = AssistantRequest(pageID: pageID, selection: attached, prompt: prompt)
        }
    }

    /// Changes one to-do of a page. Returns whether it was written; the reason is reported when it was not.
    func update(_ task: FfiTask, fields: [String: Any]) async -> Bool {
        do {
            try await flushEditor?()
            try await perform { vault in
                // The bridge addresses checkboxes by position. A reordered list must not
                // silently turn the tapped row into a different task.
                guard let revision = vault.taskRevision(task: task) else {
                    throw VaultError.WriteRefused(message: String(localized: "This task changed. Check the updated list and try again."))
                }
                var command = fields
                command["pageId"] = task.pageId
                command["index"] = task.index
                command["now"] = Date.now.timeIntervalSince1970 * 1000
                try vault.apply([command], bases: [task.pageId: revision])
            }
            refresh()
            return true
        } catch {
            refresh()
            report(error)
            return false
        }
    }

    /// Completes or reopens a task where it is stored. `undoCompletion` takes a completion back.
    func toggle(_ item: TaskItem) async {
        guard changingTask == nil else { return }
        changingTask = item.id
        defer { changingTask = nil }
        let saved: Bool
        let completed: CompletedTask
        switch item {
        case var .page(task):
            saved = await update(task, fields: ["type": "task.setChecked", "checked": !task.checked])
            task.checked.toggle()
            completed = .page(task)
        case let .own(task):
            let next = personalToggled(task: task)
            saved = await savePersonal(task, as: next)
            completed = .own(next, before: task)
        }
        guard saved else { return }
        completedTask = item.done ? nil : completed
        item.done ? Feedback.selection() : Feedback.snap()
    }

    /// Both stores refuse the undo when the task is no longer as the tick left it.
    func undoCompletion() async {
        guard changingTask == nil, let completed = completedTask else { return }
        completedTask = nil
        let saved: Bool
        switch completed {
        case let .page(task):
            changingTask = TaskItem.page(task).id
            saved = await update(task, fields: ["type": "task.setChecked", "checked": false])
        case let .own(task, before):
            changingTask = TaskItem.own(task).id
            saved = await savePersonal(task, as: before)
        }
        changingTask = nil
        if saved { Feedback.selection() }
    }

    /// Opens the page of a to-do at the to-do.
    func open(_ task: FfiTask) {
        revealTask = (pageID: task.pageId, index: Int(task.index))
        open(task.pageId)
    }

    /// Tasks with every open task, whatever it was narrowed to before.
    func showOpenTasks() {
        taskFilter = TaskFilter()
        go(.tasks)
    }

    /// Pages chosen together may hold one another: a command on the outer page takes the inner one along.
    private func outermost(_ ids: [String]) -> [String] {
        let chosen = Set(ids)
        return ids.filter { id in !pages.ancestors(of: id).contains { chosen.contains($0.id) } }
    }

    // MARK: - Editor preferences

    /// The editor's preferences on this iPhone (`Preferences` of the bridge), only the ones that were set.
    func editorPreferences() throws -> [String: Any] {
        guard let data = UserDefaults.standard.data(forKey: preferencesKey) else { return [:] }
        guard let saved = try JSONSerialization.jsonObject(with: data) as? [String: Any] else { throw CocoaError(.coderReadCorrupt) }
        return saved
    }

    @discardableResult
    func setEditorPreferences(_ patch: [String: Any]) throws -> [String: Any] {
        let values = try editorPreferences().merging(patch) { _, new in new }
        UserDefaults.standard.set(try JSONSerialization.data(withJSONObject: values), forKey: preferencesKey)
        return values
    }

    private var preferencesKey: String { "basa.preferences." + vault.stateKey() }

    // MARK: - Personal tasks

    /// Saves one task: `old` as it was shown (nil for a new one), `new` as it should be (nil deletes it).
    @discardableResult
    func savePersonal(_ old: FfiTodo?, as new: FfiTodo?) async -> Bool {
        await savePersonal(FfiPersonalTasks(tasks: old.map { [$0] } ?? [], lists: []),
                           as: FfiPersonalTasks(tasks: new.map { [$0] } ?? [], lists: []))
    }

    /// `before` and `after` hold only the tasks concerned, so tasks another device changed meanwhile stay as they are.
    @discardableResult
    func savePersonal(_ before: FfiPersonalTasks, as after: FfiPersonalTasks) async -> Bool {
        do {
            try await storePersonal(before, as: after)
            return true
        } catch {
            report(error)
            return false
        }
    }

    /// For a form, which shows its own error: an alert of the workspace waits behind the form's sheet.
    func storePersonal(_ before: FfiPersonalTasks, as after: FfiPersonalTasks) async throws {
        do { try await perform { try $0.personalSave(before: before, after: after) } }
        catch {
            await reloadShared()
            throw error
        }
        await reloadShared()
        scheduleSync()
    }

    // MARK: - Shared settings

    /// `before` is the settings as the form read them when it opened, never the current ones: a sync may have brought
    /// another device's change since, and the vault refuses a save over it.
    func storeSettings(_ before: FfiWorkspaceSettings, as after: FfiWorkspaceSettings) async throws {
        guard before != after else { return }
        do { try await perform { try $0.saveWorkspaceSettings(before: before, after: after) } }
        catch {
            await reloadShared()
            throw error
        }
        await reloadShared()
        scheduleSync()
    }
}

private struct HoldsArrival: ViewModifier {
    @Environment(Workspace.self) private var workspace
    @State private var id = UUID()
    let dirty: Bool

    func body(content: Content) -> some View {
        content
            .onChange(of: dirty, initial: true) {
                if dirty { workspace.drafts.insert(id) } else { workspace.drafts.remove(id) }
            }
            // Only closing the form lets a held visit go on: an emptied field may be about to be typed in again.
            .onDisappear {
                workspace.drafts.remove(id)
                workspace.arriveWhenClear()
            }
    }
}

extension View {
    /// On the root of a sheet: a notification or a link does not close it while `dirty`.
    func holdsArrival(when dirty: Bool) -> some View { modifier(HoldsArrival(dirty: dirty)) }
}

/// The accents of `editor/src/host/preferences.ts`, with their light and dark values from `color.css`.
enum WorkspaceAccent: String, CaseIterable, Identifiable {
    case sage, ember, ocean, aqua, violet, forest, rose, amber, graphite
    var id: String { rawValue }

    var title: String {
        switch self {
        case .sage: String(localized: "Sage")
        case .ember: String(localized: "Ember")
        case .ocean: String(localized: "Ocean")
        case .aqua: String(localized: "Aqua")
        case .violet: String(localized: "Violet")
        case .forest: String(localized: "Forest")
        case .rose: String(localized: "Rose")
        case .amber: String(localized: "Amber")
        case .graphite: String(localized: "Graphite")
        }
    }

    private var values: (light: UInt32, dark: UInt32) {
        switch self {
        case .sage: (0x3a7e5d, 0x4f9a75)
        case .ember: (0xc0582f, 0xe27d50)
        case .ocean: (0x1e88d8, 0x4aa8f0)
        case .aqua: (0x0a9bc4, 0x2ec4e8)
        case .violet: (0x6b5cf0, 0x9d90ff)
        case .forest: (0x2f8f5b, 0x4fbf82)
        case .rose: (0xd63f6e, 0xf06a94)
        case .amber: (0xc97a0a, 0xf0a830)
        case .graphite: (0x4b5563, 0xb4bcc8)
        }
    }

    var color: Color {
        let values = values
        return Color(uiColor: UIColor { UIColor(rgb: $0.userInterfaceStyle == .dark ? values.dark : values.light) })
    }
}

extension UIColor {
    convenience init(rgb: UInt32) {
        self.init(red: CGFloat(rgb >> 16 & 0xff) / 255, green: CGFloat(rgb >> 8 & 0xff) / 255, blue: CGFloat(rgb & 0xff) / 255, alpha: 1)
    }
}
