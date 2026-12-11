import Foundation
import UniformTypeIdentifiers
import SwiftUI

/// Where a dragged page lands against the row under the pointer: above it, inside it (its last subpage), or below it.
enum SidebarDropZone: Equatable {
    case before, inside, after
}

/// The row a drag is over and where on it, for the drop indicator.
struct SidebarDropTarget: Equatable {
    let rowID: PageID
    let zone: SidebarDropZone
}

/// The page being dragged toward the sidebar tree, whichever started the drag last: a row of the tree (`onDrag`), or a
/// block of the editor that is only a link to a page, which the editor reports over the bridge (`pageDrag`,
/// `SidebarReorder`) when its drag starts and clears when it ends or is cancelled. A tree drag has no end callback in
/// SwiftUI, so its record can outlive a cancelled drag; a drop takes it only when the dropped text is that page's id
/// (`accepts`), and any later drag replaces it.
@MainActor
enum PageDrag {
    enum Source: Equatable { case sidebar, editor }

    /// One drag: its page and where it started. A drop copies it before it reads the dropped item, so the editor's end of
    /// the drag (which can arrive while the item loads) does not take the page away from a drop already made.
    struct Record: Equatable {
        let pageID: PageID
        let source: Source

        /// The page a drop moves, given the text the dropped item carries: a tree drag only when that text is its page's
        /// id (a stale record of a cancelled tree drag never moves a page for some other drop), an editor drag when the
        /// item carries text at all (the block's text; the editor reports the page itself over the bridge).
        func accepts(payload: String?) -> PageID? {
            switch source {
            case .sidebar: return payload == pageID ? pageID : nil
            case .editor: return payload == nil ? nil : pageID
            }
        }
    }

    private(set) static var current: Record?
    static var pageID: PageID? { current?.pageID }

    static func began(_ id: PageID, from source: Source) {
        current = Record(pageID: id, source: source)
    }

    /// The editor's drag ended; a tree drag that started since is kept.
    static func editorDragEnded() {
        if current?.source == .editor { clear() }
    }

    static func clear() {
        current = nil
    }
}

/// The move a drop makes: `parent` (`nil`: the top level) and the page's position among its new siblings, counted after the
/// move, as `PageCommands.move` takes it.
struct SidebarMove: Equatable {
    let pageID: PageID
    let parent: PageID?
    let index: Int
}

/// The rules of a drop on the page tree: which pages can move, which can take subpages, and the move a zone makes. They
/// follow the core's refusals (`check_move`): a journal, its daily notes and a canvas stay where they are, nothing moves
/// into itself or its subpages, and a database or a row of one takes no new subpages (its rows only reorder).
enum SidebarDrop {
    /// The zone of a row for a pointer `y` points from its top: the top and bottom quarters place the page beside the row,
    /// the middle half inside it; a row that cannot take subpages is split in half.
    static func zone(y: CGFloat, height: CGFloat, canContain: Bool) -> SidebarDropZone {
        guard height > 0 else { return .inside }
        let fraction = y / height
        if canContain {
            return fraction < 0.25 ? .before : fraction > 0.75 ? .after : .inside
        }
        return fraction < 0.5 ? .before : .after
    }

    static func canMove(_ id: PageID, in tree: PageTree) -> Bool {
        guard let node = tree.node(id) else { return false }
        if node.kind == .journal || node.kind == .canvas { return false }
        return parentKind(of: node, in: tree) != .journal
    }

    /// Whether `target` can take `moving` as a subpage.
    static func canContain(_ target: PageID, moving: PageID, in tree: PageTree) -> Bool {
        guard let node = tree.node(target), canMove(moving, in: tree),
              !MoveTargets.subtree(of: moving, in: tree).contains(target) else { return false }
        if tree.node(moving)?.parentID == target { return true }
        return takesSubpages(node, in: tree)
    }

    /// Whether a new page can be made under `target`, as an imported Markdown file is when it is dropped on the row: any page
    /// that takes a moved page, with no moved page to rule out.
    static func canTakeNewSubpage(_ target: PageID, in tree: PageTree) -> Bool {
        tree.node(target).map { takesSubpages($0, in: tree) } ?? false
    }

    private static func takesSubpages(_ node: PageNode, in tree: PageTree) -> Bool {
        switch node.kind {
        case .database, .journal, .canvas: return false
        case .page, .templates: return parentKind(of: node, in: tree) != .database
        }
    }

    /// Whether a drop below `target` makes `moving` its first subpage: the row shows its subpages and can take one.
    static func nestsBelow(_ target: PageID, moving: PageID, tree: PageTree, expanded: Set<PageID>) -> Bool {
        expanded.contains(target) && !tree.children(of: target).isEmpty && canContain(target, moving: moving, in: tree)
    }

    /// The move that dropping `moving` in `zone` of `target` makes, `nil` when the core would refuse it or nothing changes.
    /// Below a row whose subpages are shown, the page becomes its first subpage, where the indicator line is.
    static func move(_ moving: PageID, onto target: PageID, zone: SidebarDropZone, tree: PageTree, expanded: Set<PageID>) -> SidebarMove? {
        guard moving != target, canMove(moving, in: tree), let node = tree.node(target), let source = tree.node(moving),
              !MoveTargets.subtree(of: moving, in: tree).contains(target) else { return nil }
        let parent: PageID?
        let index: Int
        let nested = zone == .after && nestsBelow(target, moving: moving, tree: tree, expanded: expanded)
        if zone == .inside || nested {
            guard canContain(target, moving: moving, in: tree) else { return nil }
            let children = tree.children(of: target).filter { $0.id != moving }
            parent = target
            index = zone == .inside ? children.count : 0
        } else {
            parent = node.parentID.flatMap { tree.node($0) == nil ? nil : $0 }
            if let parent, parent != source.parentID {
                guard let holder = tree.node(parent), holder.kind != .database, holder.kind != .journal,
                      parentKind(of: holder, in: tree) != .database else { return nil }
            }
            let siblings = (parent.map { tree.children(of: $0) } ?? tree.roots).filter { $0.id != moving }
            guard let at = siblings.firstIndex(where: { $0.id == target }) else { return nil }
            index = zone == .after ? at + 1 : at
        }
        if parent == source.parentID.flatMap({ tree.node($0) == nil ? nil : $0 }) {
            let current = (parent.map { tree.children(of: $0) } ?? tree.roots).firstIndex { $0.id == moving }
            if current == index { return nil }
        }
        return SidebarMove(pageID: moving, parent: parent, index: index)
    }

    private static func parentKind(of node: PageNode, in tree: PageTree) -> PageKind? {
        node.parentID.flatMap { tree.node($0)?.kind }
    }
}

/// Whether a drop on the sidebar brings files from outside the app (Markdown files from Finder, imported as pages) rather
/// than a page to move.
enum SidebarFileDrop {
    #if os(macOS)
    static let rowTypes: [UTType] = [.text, .fileURL]
    #else
    static let rowTypes: [UTType] = [.text]
    #endif

    /// A drop is a file drop when it carries file URLs and no page block of the editor is being dragged: such a block can
    /// carry the file URL of the page it links to, and moving that page is what it means. A tree drag's record never
    /// counts: it can outlive a cancelled drag, and a tree drag carries no file URL.
    static func accepts(carriesFileURLs: Bool, dragged record: PageDrag.Record?) -> Bool {
        carriesFileURLs && record?.source != .editor
    }

    @MainActor static func accepts(_ info: DropInfo) -> Bool {
        #if os(macOS)
        accepts(carriesFileURLs: info.hasItemsConforming(to: [.fileURL]), dragged: PageDrag.current)
        #else
        false
        #endif
    }

    @MainActor static func importFiles(_ info: DropInfo, using actions: PageActions, under parent: PageID?) {
        let providers = info.itemProviders(for: [.fileURL])
        Task { await actions.importDropped(providers, under: parent) }
    }
}

/// A drop on a row of the page tree: a page dragged from the tree, or a page block dragged out of the editor, moves beside
/// the row or into it (`SidebarDrop`), and `target` shows where while the drag is over the row. Files dragged in from
/// Finder (`SidebarFileDrop`) are imported as subpages of the row's page, which the row's outline shows.
struct SidebarDropDelegate: DropDelegate {
    let targetID: PageID
    let rowHeight: CGFloat
    let model: SidebarModel
    let actions: PageActions
    @Binding var target: SidebarDropTarget?
    @Binding var movePending: Bool

    private var moving: PageID? { PageDrag.pageID }

    private func plan(_ info: DropInfo) -> (zone: SidebarDropZone, move: SidebarMove)? {
        guard !movePending, let moving else { return nil }
        let tree = model.tree
        let zone = SidebarDrop.zone(y: info.location.y, height: rowHeight,
                                    canContain: SidebarDrop.canContain(targetID, moving: moving, in: tree))
        guard let move = SidebarDrop.move(moving, onto: targetID, zone: zone, tree: tree, expanded: model.expanded) else { return nil }
        return (zone, move)
    }

    private var takesImport: Bool { SidebarDrop.canTakeNewSubpage(targetID, in: model.tree) }

    func validateDrop(info: DropInfo) -> Bool { SidebarFileDrop.accepts(info) || moving != nil }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        if SidebarFileDrop.accepts(info) {
            let shown = takesImport ? SidebarDropTarget(rowID: targetID, zone: .inside) : nil
            if target != shown { target = shown }
            return DropProposal(operation: takesImport ? .copy : .forbidden)
        }
        let planned = plan(info)
        let shown = planned.map { SidebarDropTarget(rowID: targetID, zone: $0.zone) }
        if target != shown { target = shown }
        return DropProposal(operation: planned == nil ? .forbidden : .move)
    }

    func dropExited(info: DropInfo) {
        if target?.rowID == targetID { target = nil }
    }

    func performDrop(info: DropInfo) -> Bool {
        if SidebarFileDrop.accepts(info) {
            target = nil
            guard takesImport else { return false }
            SidebarFileDrop.importFiles(info, using: actions, under: targetID)
            return true
        }
        let planned = plan(info)
        target = nil
        // the record as it is at the drop: an end of drag reported while the item loads changes the live one only
        guard let move = planned?.move, let record = PageDrag.current, record.pageID == move.pageID else { return false }
        PageDrag.clear()
        let provider = info.itemProviders(for: [.text]).first
        movePending = true
        Task {
            defer { movePending = false }
            guard await Self.page(droppedBy: record, provider: provider) == move.pageID else { return }
            await actions.drop(move)
        }
        return true
    }

    /// The page a drop moves once its item has loaded, judged by the record copied at the drop.
    static func page(droppedBy record: PageDrag.Record, provider: NSItemProvider?) async -> PageID? {
        record.accepts(payload: await text(of: provider))
    }

    /// The plain text an item carries, `nil` when it has none.
    private static func text(of provider: NSItemProvider?) async -> String? {
        guard let provider, provider.canLoadObject(ofClass: NSString.self) else { return nil }
        return await withCheckedContinuation { continuation in
            _ = provider.loadObject(ofClass: NSString.self) { object, _ in
                continuation.resume(returning: (object as? NSString).map { String($0) })
            }
        }
    }
}

/// Reorders the Favorites when a favorite is dropped on another; imports Markdown files dropped on a favorite as its
/// subpages, just like a drop on the same page in the tree.
struct FavoriteDropDelegate: DropDelegate {
    let targetID: PageID
    let actions: PageActions
    let model: SidebarModel
    @Binding var draggedID: PageID?

    private var accepts: Bool { draggedID != nil && draggedID != targetID }

    func validateDrop(info: DropInfo) -> Bool { SidebarFileDrop.accepts(info) || accepts }

    func dropUpdated(info: DropInfo) -> DropProposal? {
        if SidebarFileDrop.accepts(info) {
            return DropProposal(operation: SidebarDrop.canTakeNewSubpage(targetID, in: model.tree) ? .copy : .forbidden)
        }
        return DropProposal(operation: accepts ? .move : .forbidden)
    }

    func performDrop(info: DropInfo) -> Bool {
        if SidebarFileDrop.accepts(info) {
            guard SidebarDrop.canTakeNewSubpage(targetID, in: model.tree) else { return false }
            SidebarFileDrop.importFiles(info, using: actions, under: targetID)
            return true
        }
        defer { draggedID = nil }
        guard let moving = draggedID else { return false }
        return actions.dropFavorite(moving, onto: targetID)
    }
}

/// Markdown files dropped outside the page rows become top-level pages. A dragged page never lands here.
struct SidebarFilesDropDelegate: DropDelegate {
    let actions: PageActions

    func validateDrop(info: DropInfo) -> Bool { SidebarFileDrop.accepts(info) }

    func dropUpdated(info: DropInfo) -> DropProposal? { DropProposal(operation: .copy) }

    func performDrop(info: DropInfo) -> Bool {
        guard SidebarFileDrop.accepts(info) else { return false }
        SidebarFileDrop.importFiles(info, using: actions, under: nil)
        return true
    }
}

/// Answers the editor's `pageDrag` (spec/BRIDGE.md): the page whose link block a drag carries, or `null` when it ends.
final class SidebarReorder: BridgeFeature {
    unowned let host: PageHost
    init(host: PageHost) { self.host = host }

    func register(with router: BridgeRouter) {
        router.register("pageDrag") { body in
            if let id = body["pageId"] as? String, !id.isEmpty {
                PageDrag.began(id, from: .editor)
            } else {
                PageDrag.editorDragEnded()
            }
            return nil
        }
    }
}
