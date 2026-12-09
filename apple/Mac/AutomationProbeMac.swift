#if os(macOS)
import AppKit
import Carbon
import WebKit

/// 2-set Korean: the key that types each jamo.
enum TwoSet {
    static let keys: [Character: (Character, Bool)] = [
        "ㅂ": ("q", false), "ㅈ": ("w", false), "ㄷ": ("e", false), "ㄱ": ("r", false), "ㅅ": ("t", false), "ㅛ": ("y", false),
        "ㅕ": ("u", false), "ㅑ": ("i", false), "ㅐ": ("o", false), "ㅔ": ("p", false), "ㅁ": ("a", false), "ㄴ": ("s", false),
        "ㅇ": ("d", false), "ㄹ": ("f", false), "ㅎ": ("g", false), "ㅗ": ("h", false), "ㅓ": ("j", false), "ㅏ": ("k", false),
        "ㅣ": ("l", false), "ㅋ": ("z", false), "ㅌ": ("x", false), "ㅊ": ("c", false), "ㅍ": ("v", false), "ㅠ": ("b", false),
        "ㅜ": ("n", false), "ㅡ": ("m", false),
        "ㅃ": ("q", true), "ㅉ": ("w", true), "ㄸ": ("e", true), "ㄲ": ("r", true), "ㅆ": ("t", true), "ㅒ": ("o", true), "ㅖ": ("p", true),
    ]
    static let lead = Array("ㄱㄲㄴㄷㄸㄹㅁㅂㅃㅅㅆㅇㅈㅉㅊㅋㅌㅍㅎ")
    static let vowel = Array("ㅏㅐㅑㅒㅓㅔㅕㅖㅗㅘㅙㅚㅛㅜㅝㅞㅟㅠㅡㅢㅣ")
    static let tail: [String] = ["", "ㄱ", "ㄲ", "ㄱㅅ", "ㄴ", "ㄴㅈ", "ㄴㅎ", "ㄷ", "ㄹ", "ㄹㄱ", "ㄹㅁ", "ㄹㅂ", "ㄹㅅ", "ㄹㅌ", "ㄹㅍ", "ㄹㅎ", "ㅁ", "ㅂ", "ㅂㅅ", "ㅅ", "ㅆ", "ㅇ", "ㅈ", "ㅊ", "ㅋ", "ㅌ", "ㅍ", "ㅎ"]
    static let compoundVowel: [Character: String] = ["ㅘ": "ㅗㅏ", "ㅙ": "ㅗㅐ", "ㅚ": "ㅗㅣ", "ㅝ": "ㅜㅓ", "ㅞ": "ㅜㅔ", "ㅟ": "ㅜㅣ", "ㅢ": "ㅡㅣ"]

    /// The jamo keystrokes of `text`; a character that is neither Hangul nor a space is kept as itself.
    static func jamo(of text: String) -> [Character] {
        var out: [Character] = []
        for c in text {
            guard let scalar = c.unicodeScalars.first, c.unicodeScalars.count == 1, (0xAC00 ... 0xD7A3).contains(scalar.value) else {
                out.append(c); continue
            }
            let index = Int(scalar.value) - 0xAC00
            out.append(lead[index / 588])
            let v = vowel[(index % 588) / 28]
            out.append(contentsOf: (compoundVowel[v] ?? String(v)).map { $0 })
            out.append(contentsOf: tail[index % 28].map { $0 })
        }
        return out
    }
}

// MARK: - Input sources (TIS)

enum TIS {
    private static func id(of source: TISInputSource) -> String {
        guard let raw = TISGetInputSourceProperty(source, kTISPropertyInputSourceID) else { return "?" }
        return Unmanaged<CFString>.fromOpaque(raw).takeUnretainedValue() as String
    }
    static func current() -> String { id(of: TISCopyCurrentKeyboardInputSource().takeRetainedValue()) }
    @discardableResult
    static func select(_ wanted: String) -> (status: Int32, now: String) {
        let filter = [kTISPropertyInputSourceID as String: wanted] as CFDictionary
        guard let found = TISCreateInputSourceList(filter, false)?.takeRetainedValue() as? [TISInputSource], let source = found.first else {
            return (-1, current())
        }
        let status = TISSelectInputSource(source)
        return (status, current())
    }
}

final class FileRecordingOpener: ExternalOpener {
    private(set) var opened: [String] = []
    private let path: String?
    init(path: String?) { self.path = path }
    func open(_ url: URL) {
        let value = url.absoluteString
        opened.append(value)
        guard let path else { return }
        do {
            let data = Data((value + "\n").utf8)
            if !FileManager.default.fileExists(atPath: path) {
                guard FileManager.default.createFile(atPath: path, contents: nil) else { throw CocoaError(.fileWriteUnknown) }
            }
            let handle = try FileHandle(forWritingTo: URL(fileURLWithPath: path))
            defer { try? handle.close() }
            try handle.seekToEnd()
            try handle.write(contentsOf: data)
        } catch { NSLog("opener recording failed: %@", String(describing: error)) }
    }
}

@MainActor
enum AutomationMacInput {
    static func confirmSourceDialog(_ text: String, window: NSWindow) async throws {
        var sourceSheet: NSWindow?
        for _ in 0..<100 {
            if let sheet = window.attachedSheet, sheet.accessibilityIdentifier() == "dialog.source" {
                sourceSheet = sheet
                break
            }
            try await Task.sleep(for: .milliseconds(50))
        }
        guard let content = sourceSheet?.contentView else {
            throw AutomationProbeError.message("source dialog is not open")
        }
        func find(_ view: NSView, id: String) -> NSView? {
            if view.accessibilityIdentifier() == id { return view }
            for child in view.subviews {
                if let match = find(child, id: id) { return match }
            }
            return nil
        }
        guard let input = find(content, id: "dialog.source.text") as? NSTextView,
              let button = find(content, id: "dialog.ok") as? NSButton else {
            throw AutomationProbeError.message("source dialog controls not found")
        }
        input.string = text
        button.performClick(nil)
    }

    static func typeLatin(_ text: String, window: NSWindow) async throws -> Int {
        let shifted = Dictionary(uniqueKeysWithValues: zip("!@#$%^&*()_+{}:\"|<>?", "1234567890-=[];'\\,./"))
        var keys: [(UInt16, String, Bool)] = []
        for character in text {
            if character == "\n" { keys.append((36, "\r", false)); continue }
            if character == "\t" { keys.append((48, "\t", false)); continue }
            let lower = String(character).lowercased()
            let base = shifted[character] ?? lower.first
            guard let base, let code = MacInput.fullKeyCodes[base] else {
                throw AutomationProbeError.message("unsupported typing character: \(character)")
            }
            keys.append((code, String(character), shifted[character] != nil || String(character) != lower))
        }
        for (code, character, shift) in keys {
            MacInput.press(keyCode: code, characters: character, modifiers: shift ? [.shift] : [], in: window)
            try await Task.sleep(for: .milliseconds(40))
        }
        return keys.count
    }

    static func typeKorean(_ text: String, window: NSWindow) async throws -> Int {
        let original = TIS.current()
        let selected = TIS.select("com.apple.inputmethod.Korean.2SetKorean")
        guard selected.status == 0, selected.now == "com.apple.inputmethod.Korean.2SetKorean" else {
            _ = TIS.select(original)
            throw AutomationProbeError.message("cannot select Korean 2-set input source: \(selected.status)")
        }
        defer { _ = TIS.select(original) }
        try await Task.sleep(for: .milliseconds(600))
        var sent = 0
        for character in TwoSet.jamo(of: text) {
            let mapping: (Character, Bool)
            if character == " " { mapping = (" ", false) }
            else if let key = TwoSet.keys[character] { mapping = key }
            else { throw AutomationProbeError.message("unsupported Korean character: \(character)") }
            guard let code = MacInput.fullKeyCodes[mapping.0], MacInput.pressBacked(keyCode: code, shift: mapping.1, in: window) else {
                throw AutomationProbeError.message("cannot send Korean key: \(character)")
            }
            sent += 1
            try await Task.sleep(for: .milliseconds(80))
        }
        return sent
    }

    static func paste(file: String, kind: String, window: NSWindow, webView: WKWebView) async throws {
        let data = try Data(contentsOf: URL(fileURLWithPath: file))
        guard let text = String(data: data, encoding: .utf8) else { throw AutomationProbeError.message("paste file is not UTF-8") }
        let board = NSPasteboard.general
        let saved = (board.pasteboardItems ?? []).map { item in item.types.compactMap { type in item.data(forType: type).map { (type, $0) } } }
        defer {
            board.clearContents()
            let items: [NSPasteboardItem] = saved.map { entries in
                let item = NSPasteboardItem()
                for (type, data) in entries { item.setData(data, forType: type) }
                return item
            }
            if !items.isEmpty { board.writeObjects(items) }
        }
        board.clearContents()
        guard ["plain", "markdown", "html"].contains(kind) else { throw AutomationProbeError.message("unknown paste kind") }
        guard board.setString(text, forType: kind == "html" ? .html : .string) else { throw AutomationProbeError.message("cannot set pasteboard") }
        guard board.string(forType: kind == "html" ? .html : .string) == text else {
            throw AutomationProbeError.message("pasteboard did not retain the payload")
        }
        MacInput.prepare(window, webView: webView)
        _ = webView.perform(#selector(NSText.paste(_:)), with: nil)
        try await Task.sleep(for: .milliseconds(400))
    }
}
#endif
