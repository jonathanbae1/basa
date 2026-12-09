import SwiftUI

// New in Basa: the diff of one page between two revisions, shared by the Version History sheet and the Inbox. The
// frontmatter keys that changed come first, one row each as "key: old → new"; the body follows as hunks. A line has the
// line numbers of the old and the new body beside it, a red tint when it was removed and a green one when it was added;
// the parts of a line that differ from its counterpart (`DiffLine.changed`) have a stronger tint, and context lines are
// grey. The text uses the body font, not a monospaced one, and wraps. Between two hunks a separator says how many lines
// of the old body lie between them.
//
// Accessibility identifiers: `diff.view`, `diff.identical`, `diff.frontmatter.<key>`, `diff.gap.<index>`.

struct DiffView: View {
    var diff: PageDiff

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if diff.identical || (diff.frontmatter.isEmpty && diff.hunks.isEmpty) {
                Text("No changes")
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("diff.identical")
            } else {
                if !diff.frontmatter.isEmpty {
                    VStack(alignment: .leading, spacing: 4) {
                        ForEach(diff.frontmatter) { change in
                            FrontmatterRow(change: change)
                        }
                    }
                }
                ForEach(Array(diff.hunks.enumerated()), id: \.element.id) { index, hunk in
                    if index > 0 {
                        let gap = Self.unchangedLines(between: diff.hunks[index - 1], and: hunk)
                        if gap > 0 {
                            Text("⋯ \(gap) unchanged \(gap == 1 ? "line" : "lines")")
                                .font(.caption)
                                .foregroundStyle(.tertiary)
                                .padding(.horizontal, 6)
                                .accessibilityIdentifier("diff.gap.\(index)")
                        }
                    }
                    HunkView(hunk: hunk)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .textSelection(.enabled)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("diff.view")
    }

    /// How many lines of the old body lie between the end of `previous` and the start of `next`.
    static func unchangedLines(between previous: DiffHunk, and next: DiffHunk) -> Int {
        let oldLinesShown = previous.lines.filter { $0.kind != .added }.count
        return max(0, next.oldStart - (previous.oldStart + oldLinesShown))
    }

    /// The lines of a hunk with the numbers shown beside each: the old number for a context or removed line, the new one
    /// for a context or added line.
    static func numbered(_ hunk: DiffHunk) -> [NumberedLine] {
        var old = hunk.oldStart
        var new = hunk.newStart
        return hunk.lines.enumerated().map { index, line in
            let numbers: (old: Int?, new: Int?)
            switch line.kind {
            case .context: numbers = (old, new); old += 1; new += 1
            case .removed: numbers = (old, nil); old += 1
            case .added: numbers = (nil, new); new += 1
            }
            return NumberedLine(id: index, old: numbers.old, new: numbers.new, line: line)
        }
    }

    struct NumberedLine: Identifiable {
        var id: Int
        var old: Int?
        var new: Int?
        var line: DiffLine
    }
}

private struct FrontmatterRow: View {
    var change: FrontmatterChange

    var body: some View {
        let old = change.old ?? "(none)"
        let new = change.new ?? "(removed)"
        (Text(change.key + ": ").fontWeight(.semibold)
            + Text(old).foregroundStyle(.red)
            + Text(" → ").foregroundStyle(.secondary)
            + Text(new).foregroundStyle(.green))
            .font(PlatformMetrics.isTouch ? .subheadline : .system(size: 12.5))
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 6)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel("\(change.key): \(old) to \(new)")
            .accessibilityIdentifier("diff.frontmatter.\(change.key)")
    }
}

private struct HunkView: View {
    var hunk: DiffHunk

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(DiffView.numbered(hunk)) { entry in
                DiffLineRow(entry: entry)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.primary.opacity(0.08)))
    }
}

private struct DiffLineRow: View {
    var entry: DiffView.NumberedLine

    private var line: DiffLine { entry.line }

    var body: some View {
        HStack(alignment: .top, spacing: 0) {
            number(entry.old)
            number(entry.new)
            Text(marker)
                .foregroundStyle(markerColor)
                .frame(width: PlatformMetrics.isTouch ? 14 : 18)
            Text(Self.attributed(line, strongTint: strongTint))
                .foregroundStyle(line.kind == .context ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.trailing, 8)
        }
        .font(PlatformMetrics.isTouch ? .subheadline : .system(size: 12.5))
        .padding(.vertical, 2)
        .background(tint)
        .accessibilityElement(children: .combine)
    }

    private func number(_ value: Int?) -> some View {
        Text(value.map(String.init) ?? "")
            .font(.system(size: PlatformMetrics.isTouch ? 10 : 11).monospacedDigit())
            .foregroundStyle(.tertiary)
            // two numbers share the narrow width of a phone, so each column is slimmer there
            .frame(width: PlatformMetrics.isTouch ? 26 : 34, alignment: .trailing)
            .padding(.trailing, 4)
    }

    private var marker: String {
        switch line.kind {
        case .context: ""
        case .added: "+"
        case .removed: "−"
        }
    }

    private var markerColor: Color {
        switch line.kind {
        case .context: .secondary
        case .added: .green
        case .removed: .red
        }
    }

    private var tint: Color {
        switch line.kind {
        case .context: .clear
        case .added: Color.green.opacity(0.12)
        case .removed: Color.red.opacity(0.12)
        }
    }

    private var strongTint: Color {
        switch line.kind {
        case .context: .clear
        case .added: Color.green.opacity(0.34)
        case .removed: Color.red.opacity(0.34)
        }
    }

    /// The line's text with the changed ranges (UTF-16 offsets) tinted. A range that does not fall on character
    /// boundaries of the text is skipped, not trimmed.
    static func attributed(_ line: DiffLine, strongTint: Color) -> AttributedString {
        // an empty line still takes a line's height
        var text = AttributedString(line.text.isEmpty ? " " : line.text)
        guard !line.text.isEmpty else { return text }
        let utf16 = line.text.utf16
        for range in line.changed where range.lowerBound < range.upperBound && range.upperBound <= utf16.count {
            let lower = utf16.index(utf16.startIndex, offsetBy: range.lowerBound)
            let upper = utf16.index(utf16.startIndex, offsetBy: range.upperBound)
            guard let target = Range<AttributedString.Index>(lower ..< upper, in: text) else { continue }
            text[target].backgroundColor = strongTint
        }
        return text
    }
}
