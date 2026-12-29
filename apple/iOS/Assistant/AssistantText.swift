import SwiftUI

extension FfiAssistantReply {
    var displayNotices: [String] {
        var seen: Set<String> = [text.trimmingCharacters(in: .whitespacesAndNewlines)]
        return notices.filter { notice in
            let value = notice.trimmingCharacters(in: .whitespacesAndNewlines)
            return !value.isEmpty && seen.insert(value).inserted
        }
    }
}

/// A model's answer as it is shown: headings, lists, emphasis and code. A link is written out and can't be tapped,
/// because pages the model read may have told it where to point.
func assistantText(_ source: String) -> AttributedString {
    var result = AttributedString()
    var inCode = false
    var first = true
    for line in source.split(separator: "\n", omittingEmptySubsequences: false) {
        let content = line.drop(while: \.isWhitespace)
        if content.hasPrefix("```") {
            inCode.toggle()
            continue
        }
        if !first { result += AttributedString("\n") }
        first = false
        if inCode {
            var code = AttributedString(line)
            code.font = .callout.monospaced()
            result += code
            continue
        }
        let indent = line.prefix(line.count - content.count)
        let marks = content.prefix(while: { $0 == "#" }).count
        if (1...6).contains(marks), content.dropFirst(marks).first == " " {
            var heading = inline(content.dropFirst(marks + 1))
            heading.font = .headline
            result += heading
        } else if content.hasPrefix("- ") || content.hasPrefix("* ") {
            result += AttributedString(indent + "•  ") + inline(content.dropFirst(2))
        } else {
            result += inline(line)
        }
    }
    return result
}

private func inline(_ text: Substring) -> AttributedString {
    let options = AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
    guard let parsed = try? AttributedString(markdown: String(text), options: options) else { return AttributedString(text) }
    var result = AttributedString()
    for (link, range) in parsed.runs[\.link] {
        var piece = AttributedString(parsed[range])
        piece.link = nil
        result += piece
        if let link, String(piece.characters) != link.absoluteString {
            result += AttributedString(" (\(link.absoluteString))")
        }
    }
    return result
}
