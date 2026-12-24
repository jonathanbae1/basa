import SwiftUI

/// Share and the page menu in the navigation bar of an open page.
struct PageActions: ToolbarContent {
    let pageID: String

    var body: some ToolbarContent {
        ToolbarItemGroup(placement: .primaryAction) {
            PageShareButton(pageID: pageID)
            PageMenuButton(pageID: pageID)
        }
    }
}

private struct PageShareButton: View {
    @Environment(Workspace.self) private var workspace
    let pageID: String

    var body: some View {
        Button("Share page text", systemImage: "square.and.arrow.up") {
            Feedback.selection()
            workspace.shareText(pageID)
        }
        .disabled(workspace.working)
        .accessibilityIdentifier("page.share")
    }
}

private struct PageMenuButton: View {
    @Environment(Workspace.self) private var workspace
    let pageID: String

    var body: some View {
        Menu {
            PageMenu(pageID: pageID, isOpen: true)
        } label: {
            if workspace.working { ProgressView() }
            else { Label("Page actions", systemImage: "ellipsis") }
        }
        .disabled(workspace.working)
        .accessibilityLabel("Page actions").accessibilityIdentifier("shell.pageMenu")
    }
}

/// Every action on one page, the same in the page's header, the drawer and the lists.
struct PageMenu: View {
    @Environment(Workspace.self) private var workspace
    let pageID: String
    /// The page is on screen: it can also be asked about and printed.
    var isOpen = false
    /// The menu is in the drawer, whose place it can move to.
    var inDrawer = false

    var body: some View {
        if let page = workspace.page(pageID) {
            let favorite = workspace.favorites.contains(pageID)
            if isOpen {
                Button("Ask assistant", systemImage: "sparkles") { workspace.askAssistant(about: pageID) }
                    .accessibilityIdentifier("page.ask")
            }
            Button(favorite ? "Remove from Favorites" : "Add to Favorites", systemImage: favorite ? "star.slash" : "star") {
                workspace.toggleFavorite(pageID)
            }.accessibilityIdentifier("page.favorite")
            Divider()
            Button("Rename", systemImage: "pencil") { workspace.pagePrompt = .rename(pageID) }
                .accessibilityIdentifier("page.rename")
            Button("Change icon…", systemImage: "face.smiling") { workspace.pageSheet = .icon(pageID) }
                .accessibilityIdentifier("page.icon")
            Button("Duplicate", systemImage: "doc.on.doc") { workspace.duplicate(pageID) }
                .accessibilityIdentifier("page.duplicate")
            Button("Move to…", systemImage: "folder") { workspace.pageSheet = .move([pageID]) }
                .accessibilityIdentifier("page.move")
            if inDrawer {
                Button("Move up", systemImage: "arrow.up") { workspace.shift(pageID, by: -1) }
                Button("Move down", systemImage: "arrow.down") { workspace.shift(pageID, by: 1) }
            }
            Divider()
            Button("New subpage", systemImage: "doc.badge.plus") { workspace.newPage(parentID: pageID) }
                .accessibilityIdentifier("page.newChild")
            Menu("Add inside", systemImage: "plus.square.on.square") {
                Button("From a template…", systemImage: "square.on.square") { workspace.pageSheet = .newFromTemplate(parent: pageID) }
                Button("Database", systemImage: "tablecells") { workspace.newDatabase(parentID: pageID) }
                Button("Folder…", systemImage: "folder.badge.plus") { workspace.pagePrompt = .newFolder(parent: pageID) }
            }
            if page.isFolder || page.kind == .page {
                Menu("Folder", systemImage: "folder.badge.gearshape") {
                    if page.isFolder {
                        Button("Show only this folder", systemImage: "scope") { workspace.focus(on: pageID) }
                            .disabled(workspace.focusedFolder == pageID)
                        Button("Turn into page", systemImage: "doc.text") { workspace.setFolder(pageID, false) }
                    } else {
                        Button("Turn into folder", systemImage: "folder") { workspace.setFolder(pageID, true) }
                    }
                }
            }
            Divider()
            Button("Backlinks", systemImage: "link") { workspace.pageSheet = .backlinks(pageID) }
                .accessibilityIdentifier("page.backlinks")
            Button("Show in graph", systemImage: "point.3.connected.trianglepath.dotted") { workspace.go(.graph(pageID)) }
                .accessibilityIdentifier("page.graph")
            Button("Properties", systemImage: "list.bullet.rectangle") {
                workspace.act { workspace.pageSheet = .properties(pageID) }
            }.accessibilityIdentifier("page.properties")
            if page.hasFile {
                Button("History", systemImage: "clock.arrow.circlepath") { workspace.go(.history(pageID)) }
                    .accessibilityIdentifier("page.history")
            }
            Menu("Copy and export", systemImage: "square.and.arrow.up.on.square") {
                Button("Copy link", systemImage: "link") { workspace.copyLink(pageID) }
                Button("Copy as Markdown", systemImage: "doc.on.clipboard") { workspace.copyMarkdown(pageID) }
                if page.hasFile {
                    Button("Export Markdown…", systemImage: "doc.plaintext") { workspace.exportMarkdown(pageID) }
                }
                if isOpen { Button("Export PDF…", systemImage: "doc.richtext") { workspace.exportPDF(pageID) } }
                if page.hasFile {
                    Button("Save as template", systemImage: "square.on.square") { workspace.saveAsTemplate(pageID) }
                }
            }
            Divider()
            Button("Move to Trash", systemImage: "trash", role: .destructive) { workspace.pagePrompt = .trash([pageID]) }
                .accessibilityIdentifier("page.trash")
        }
    }
}
