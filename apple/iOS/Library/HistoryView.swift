import SwiftUI

func libraryDate(_ ms: UInt64) -> String {
    Date(timeIntervalSince1970: Double(ms) / 1000).formatted(date: .abbreviated, time: .shortened)
}

struct HistoryView: View {
    let pageID: String
    @Environment(Workspace.self) private var workspace
    @State private var versions: [FfiVersion]?
    @State private var selected: FfiVersion?
    @State private var failure: String?

    var body: some View {
        CanvasList(rows: .clear) {
            if let page = workspace.pages.first(where: { $0.id == pageID }) {
                Text(page.title.isEmpty ? "Untitled" : page.title).font(.title2.bold())
                    .accessibilityAddTraits(.isHeader).listRowSeparator(.hidden)
            }
            if let failure {
                ContentUnavailableView {
                    Label("Couldn’t load history", systemImage: "clock")
                } description: { Text(failure) } actions: {
                    Button("Reload history") { Task { await reload() } }
                }.listRowSeparator(.hidden)
            } else if let versions {
                if versions.isEmpty { ArtworkUnavailableView("No saved versions", systemImage: "clock").listRowSeparator(.hidden) }
                ForEach(versions, id: \.revision) { version in
                    Button { selected = version } label: {
                        HStack(spacing: 14) {
                            Image(systemName: version.source == .current ? "checkmark.circle.fill" : "clock.arrow.circlepath")
                                .foregroundStyle(version.source == .current ? Color.basaAccent : .secondary)
                            VStack(alignment: .leading, spacing: 4) {
                                Text(version.source == .current ? "Current version" : libraryDate(version.tMs)).font(.headline)
                                Text(description(version)).font(.subheadline).foregroundStyle(.secondary)
                            }
                            Spacer()
                            Image(systemName: "chevron.right").font(.caption).foregroundStyle(.tertiary)
                        }.frame(minHeight: 52).contentShape(Rectangle())
                    }.buttonStyle(.plain)
                    .accessibilityHint(version.source == .current ? "Read this version" : "Compare or restore this version")
                }
            } else {
                DelayedActivityMark(.waiting, label: "Loading versions…").frame(maxWidth: .infinity).padding().listRowSeparator(.hidden)
            }
        }
        .listStyle(.plain)
        .task(id: workspace.generation) { await reload() }
        .sheet(item: $selected) { version in
            VersionReader(pageID: pageID, version: version)
        }
    }

    private func description(_ version: FfiVersion) -> String {
        let author = version.writer == "app" ? String(localized: "You") : version.writer
        let source = version.source == .snapshot ? String(localized: "Snapshot") : version.kind.capitalized
        return [version.source == .current ? libraryDate(version.tMs) : source, author]
            .filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private func reload() async {
        failure = nil
        do {
            let list = try await workspace.perform { try $0.pageVersions(pageId: pageID) }
            if !Task.isCancelled { versions = list }
        } catch {
            if !Task.isCancelled { versions = nil; failure = error.localizedDescription }
        }
    }
}

extension FfiVersion: Identifiable {
    public var id: String { revision }
}

private struct VersionReader: View {
    let pageID: String
    let version: FfiVersion
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var full = false
    @State private var confirm = false
    @State private var restoring = false
    @State private var loaded = false
    @State private var failure: String?

    private var title: String {
        let name = workspace.pages.first { $0.id == pageID }?.title ?? ""
        return name.isEmpty ? String(localized: "Untitled") : name
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                if version.source != .current {
                    Picker("Compare version", selection: $full) {
                        Text("Changes since").tag(false)
                        Text("Full version").tag(true)
                    }.pickerStyle(.segmented).padding(.horizontal).padding(.vertical, 8).disabled(restoring)
                }
                let snapshot = full || version.source == .current
                RevisionDiff(pageID: pageID, from: snapshot ? nil : version.revision,
                             to: snapshot ? version.revision : nil, snapshot: snapshot, loaded: $loaded)
                    .id(snapshot)
            }
            .canvasBackground()
            .navigationTitle(title).navigationBarTitleDisplayMode(.inline)
            .navigationSubtitle(version.source == .current ? "Current version" : libraryDate(version.tMs))
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Close", systemImage: "xmark") { dismiss() }.disabled(restoring)
                }
                if version.source != .current {
                    ToolbarItem(placement: .confirmationAction) {
                        if restoring { ProgressView("Restoring…") }
                        else { Button("Restore") { confirm = true }.disabled(!loaded) }
                    }
                }
            }
            .confirmationDialog("Restore this version?", isPresented: $confirm, titleVisibility: .visible) {
                Button("Restore version", role: .destructive) { restore() }
            } message: { Text("This will replace “\(title)” with the version from \(libraryDate(version.tMs)).") }
            .alert("Couldn’t restore version", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
        }.interactiveDismissDisabled(restoring)
        .presentationDragIndicator(.visible)
    }

    private func restore() {
        restoring = true
        Task {
            defer { restoring = false }
            do {
                _ = try await workspace.perform { try $0.restoreVersion(pageId: pageID, revision: version.revision) }
                Feedback.success()
                dismiss()
                workspace.refresh()
                workspace.open(pageID)
            } catch { failure = error.localizedDescription }
        }
    }
}

struct RevisionDiff: View {
    let pageID: String
    let from: String?
    let to: String?
    var snapshot = false
    var heading: String?
    var detail: String?
    /// A diff that is not between two stored versions, shown instead of reading one.
    var suppliedDiff: FfiPageDiff? = nil
    var effects: [String] = []
    var warnings: [String] = []
    @Binding var loaded: Bool
    @State private var retry = 0
    @Environment(Workspace.self) private var workspace
    @State private var diff: FfiPageDiff?
    @State private var failure: String?

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if let heading {
                    Text(heading).font(.title2.bold()).accessibilityAddTraits(.isHeader).padding(.horizontal)
                }
                if let detail {
                    Text(detail).font(.subheadline).foregroundStyle(.secondary).padding(.horizontal).padding(.vertical, 6)
                }
                ForEach(warnings.enumerated(), id: \.offset) { _, warning in
                    Label(warning, systemImage: "exclamationmark.triangle").font(.callout).padding(.horizontal)
                }
                if !effects.isEmpty {
                    DisclosureGroup("Review affected items (\(effects.count))") {
                        ForEach(effects.enumerated(), id: \.offset) { _, effect in
                            Text(verbatim: effect).frame(maxWidth: .infinity, alignment: .leading).padding(.vertical, 4)
                        }
                    }.padding()
                }
                if let diff {
                    if diff.identical && suppliedDiff == nil {
                        ContentUnavailableView(snapshot ? "Empty version" : "No differences", systemImage: "doc.on.doc")
                    }
                    ForEach(diff.frontmatter.enumerated(), id: \.offset) { _, property in
                        Text(property.key).font(.headline).padding(.horizontal).padding(.vertical, 8)
                        if let old = property.old { line(old, kind: .removed) }
                        if let new = property.new { line(new, kind: .added) }
                    }
                    ForEach(diff.hunks.enumerated(), id: \.offset) { _, hunk in
                        if !snapshot && (diff.hunks.count > 1 || hunk.oldStart > 1 || hunk.oldStart != hunk.newStart) {
                            Text(hunk.oldStart == hunk.newStart ? "Line \(hunk.oldStart)" : "Line \(hunk.oldStart) → \(hunk.newStart)")
                                .font(.caption.monospacedDigit())
                                .foregroundStyle(.secondary).padding()
                        }
                        ForEach(hunk.lines.enumerated(), id: \.offset) { _, item in
                            line(item.text, kind: item.kind, changed: item.changed)
                        }
                    }
                } else if let failure {
                    ContentUnavailableView {
                        Label("Version unavailable", systemImage: "doc.badge.ellipsis")
                    } description: { Text(failure) } actions: {
                        Button("Reload version") { retry += 1 }
                    }
                } else { ProgressView("Loading version…").frame(maxWidth: .infinity).padding() }
            }.textSelection(.enabled).padding(.vertical)
        }
        .task(id: retry) {
            if let suppliedDiff {
                diff = suppliedDiff
                loaded = true
                return
            }
            loaded = false
            diff = nil
            failure = nil
            do {
                let value = try await workspace.perform { try $0.pageDiff(pageId: pageID, fromRevision: from, toRevision: to) }
                if !Task.isCancelled { diff = value; loaded = true }
            } catch { if !Task.isCancelled { failure = error.localizedDescription } }
        }
    }

    private func line(_ text: String, kind: FfiDiffKind, changed: [FfiRange] = []) -> some View {
        let edited = !snapshot && kind != .context
        let color: Color = !edited ? .clear : kind == .added ? .green : .red
        let whitespace = edited && text.allSatisfy(\.isWhitespace)
        return HStack(alignment: .firstTextBaseline, spacing: 8) {
            if !snapshot {
                Text(kind == .context ? " " : kind == .added ? "+" : "−")
                    .font(.body.monospaced().bold())
                    .accessibilityLabel(kind == .context ? Text(verbatim: "") : kind == .added ? Text("Added") : Text("Removed"))
            }
            Group {
                if whitespace {
                    Text(whitespaceDescription(text)).font(.callout.italic()).foregroundStyle(.secondary)
                } else if edited && !changed.isEmpty {
                    Text(highlighted(text, changed: changed, color: color)).font(.body)
                } else {
                    Text(verbatim: text).font(.body)
                }
            }.frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal).padding(.vertical, 4)
        .background(color.opacity(0.09))
        .overlay(alignment: .leading) { Rectangle().fill(color).frame(width: 4) }
        .accessibilityElement(children: .combine)
    }

    private func highlighted(_ text: String, changed: [FfiRange], color: Color) -> AttributedString {
        var value = AttributedString(text)
        for mark in changed {
            let start = String.Index(utf16Offset: Int(mark.start), in: text)
            let end = String.Index(utf16Offset: Int(mark.end), in: text)
            if let range = Range(start..<end, in: value) { value[range].backgroundColor = color.opacity(0.22) }
        }
        return value
    }

    private func whitespaceDescription(_ text: String) -> String {
        guard !text.isEmpty else { return String(localized: "Blank line") }
        var runs: [String] = []
        var start = text.startIndex
        while start != text.endIndex {
            let character = text[start]
            let end = text[start...].firstIndex { $0 != character } ?? text.endIndex
            let count = text.distance(from: start, to: end)
            switch character {
            case " ": runs.append(count == 1 ? String(localized: "1 space") : String(localized: "\(count) spaces"))
            case "\t": runs.append(count == 1 ? String(localized: "1 tab") : String(localized: "\(count) tabs"))
            case "\n", "\r", "\r\n":
                runs.append(count == 1 ? String(localized: "1 line break") : String(localized: "\(count) line breaks"))
            default:
                let codes = character.unicodeScalars.map { String(format: "U+%04X", $0.value) }.joined(separator: " ")
                runs.append("\(count) × \(codes)")
            }
            start = end
        }
        return runs.joined(separator: ", ")
    }
}
