import CryptoKit
import Foundation

/// The block trees the fixture harness loads through bridge v1 (`loadPage { doc }`), built in Swift.
///
/// Build the block tree for the FFI’s `fixture_page(lines)` Markdown. The 12-line source block
/// is the repeating unit: a heading, paragraph, nested list and three-column table.
enum FixtureDoc {
    /// Lines of `FIXTURE_BLOCK` in `crates/ffi/src/lib.rs`.
    static let blockLines = 12

    /// The page id and title the `[[Link]]` of the fixture paragraph resolves to (see the mirror that
    /// `EditorSession` sends).
    static let linkPageId = "page-link"
    static let linkLabel = "Link"

    /// `{"type":"doc","content":[...]}` for the blocks of `fixture_page(lines)`.
    static func page(lines: UInt32) -> [String: Any] {
        let repeats = (Int(lines) + blockLines - 1) / blockLines
        return doc((0..<repeats).flatMap { _ in fixtureBlock() })
    }

    /// A page with one empty paragraph: what the parser yields for an empty source.
    static func emptyParagraph() -> [String: Any] {
        doc([["type": "paragraph"]])
    }

    /// A page with one bullet list whose only item is empty (`"- "`).
    static func emptyListItem() -> [String: Any] {
        doc([node("bulletList", [node("listItem", [node("paragraph", [])])])])
    }

    /// A page with a table of one header row and one body row, `columns` empty cells wide.
    static func emptyTable(columns: Int = 2) -> [String: Any] {
        func row(_ cell: String) -> [String: Any] {
            node("tableRow", (0..<columns).map { _ in node(cell, [node("paragraph", [])]) })
        }
        return doc([node("table", [row("tableHeader"), row("tableCell")])])
    }

    /// The revision the fixture host reports for its `serial`-th state of the page: a SHA-256 hex string,
    /// like the revision of a file, of a name that no file has.
    static func revision(_ serial: Int) -> String {
        SHA256.hash(data: Data("m0-fixture-revision-\(serial)".utf8)).map { String(format: "%02x", $0) }.joined()
    }

    // MARK: - Nodes

    private static func doc(_ content: [[String: Any]]) -> [String: Any] {
        ["type": "doc", "content": content]
    }

    private static func node(_ type: String, _ content: [[String: Any]]) -> [String: Any] {
        ["type": type, "content": content]
    }

    private static func text(_ value: String, mark: String? = nil) -> [String: Any] {
        var result: [String: Any] = ["type": "text", "text": value]
        if let mark { result["marks"] = [["type": mark]] }
        return result
    }

    private static func paragraph(_ text: String) -> [String: Any] {
        node("paragraph", [Self.text(text)])
    }

    private static func cells(_ type: String, _ values: [String]) -> [String: Any] {
        node("tableRow", values.map { node(type, [paragraph($0)]) })
    }

    /// The top-level blocks of one `FIXTURE_BLOCK`.
    private static func fixtureBlock() -> [[String: Any]] {
        let heading: [String: Any] = [
            "type": "heading", "attrs": ["level": 2], "content": [text("Section heading")],
        ]
        let link: [String: Any] = ["type": "pageLink", "attrs": ["id": linkPageId, "label": linkLabel]]
        let body = node("paragraph", [
            text("A paragraph with "), text("bold", mark: "bold"), text(", a "), link, text(" and some "),
            text("code", mark: "code"), text(" in it, long enough to be a real line of text."),
        ])
        let list = node("bulletList", [
            node("listItem", [paragraph("item one")]),
            node("listItem", [paragraph("item two"), node("bulletList", [node("listItem", [paragraph("nested")])])]),
        ])
        let table = node("table", [cells("tableHeader", ["a", "b", "c"]), cells("tableCell", ["1", "2", "3"])])
        return [heading, body, list, table]
    }
}
