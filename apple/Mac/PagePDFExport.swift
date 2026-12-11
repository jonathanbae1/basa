import AppKit
import UniformTypeIdentifiers
import WebKit

// Print the shown page with the editor bundle’s paginated print stylesheet. Temporarily apply
// its light theme for PDF export, then restore the user’s preference.

@MainActor
enum PagePDFExport {
    struct Failure: LocalizedError {
        var message: String
        var errorDescription: String? { message }
    }

    /// Asks where to save, prints the page of `host` there, and shows the file in Finder.
    static func run(host: PageHost, title: String) async throws {
        let webView = host.session.controller.webView
        guard let window = webView.window else { throw Failure(message: String(localized: "The page is not shown in a window.")) }

        let panel = NSSavePanel()
        panel.allowedContentTypes = [.pdf]
        panel.nameFieldStringValue = fileName(for: title) + ".pdf"
        panel.title = String(localized: "Export as PDF")
        panel.prompt = String(localized: "Export")
        panel.canCreateDirectories = true
        guard await panel.begin() == .OK, let url = panel.url else { return }

        let restoreTheme = try await forceLightTheme(in: host)
        let printed = await printPDF(webView, to: url, title: title, in: window)
        await restoreTheme()
        guard printed else { throw Failure(message: String(localized: "The page could not be printed to a PDF.")) }
        NSWorkspace.shared.activateFileViewerSelecting([url])
    }

    /// A page title as a file name: path separators and the colon, which Finder shows as a slash, become hyphens.
    static func fileName(for title: String) -> String {
        let cleaned = title.map { "/:\\".contains($0) ? "-" : $0 }
            .map(String.init).joined()
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return cleaned.isEmpty ? UnusedNewPage.defaultTitle : cleaned
    }

    // MARK: Printing

    private static func printPDF(_ webView: WKWebView, to url: URL, title: String, in window: NSWindow) async -> Bool {
        let info = (NSPrintInfo.shared.copy() as? NSPrintInfo) ?? NSPrintInfo()
        info.jobDisposition = .save
        info.dictionary()[NSPrintInfo.AttributeKey.jobSavingURL] = url
        info.horizontalPagination = .fit
        info.verticalPagination = .automatic
        info.isHorizontallyCentered = false
        info.isVerticallyCentered = false
        info.topMargin = 54
        info.bottomMargin = 54
        info.leftMargin = 54
        info.rightMargin = 54

        let operation = webView.printOperation(with: info)
        operation.jobTitle = title
        operation.showsPrintPanel = false
        operation.showsProgressPanel = true
        // a web view's print view prints blank pages until it has a frame of the printable size
        operation.view?.frame = NSRect(
            x: 0, y: 0,
            width: info.paperSize.width - info.leftMargin - info.rightMargin,
            height: info.paperSize.height - info.topMargin - info.bottomMargin
        )

        let delegate = PrintDelegate()
        return await withCheckedContinuation { continuation in
            delegate.continuation = continuation
            operation.runModal(
                for: window,
                delegate: delegate,
                didRun: #selector(PrintDelegate.printOperationDidRun(_:success:contextInfo:)),
                contextInfo: nil
            )
        }
    }

    private final class PrintDelegate: NSObject {
        var continuation: CheckedContinuation<Bool, Never>?

        @objc func printOperationDidRun(_ operation: NSPrintOperation, success: Bool, contextInfo: UnsafeMutableRawPointer?) {
            continuation?.resume(returning: success)
            continuation = nil
        }
    }

    // MARK: Light theme

    /// Makes the editor draw the light theme and returns what puts the user's preferences back. Nothing changes when the
    /// editor already draws it.
    private static func forceLightTheme(in host: PageHost) async throws -> () async -> Void {
        let webView = host.session.controller.webView
        let theme = try await webView.callAsyncJavaScript(
            "return document.documentElement.dataset.theme ?? null;", contentWorld: .page
        ) as? String
        guard theme != "light" else { return {} }

        let preferences = VaultPreferences(root: host.store.vaultRoot)
        let stored = (try? preferences?.stored()) ?? [:]
        let original = preferences?.values(stored: stored) ?? VaultPreferences.defaults
        var light = original
        light["theme"] = "light"
        _ = try await host.session.send(.raw(["type": "preferencesChanged", "values": light]))
        for _ in 0..<40 {
            let now = try? await webView.callAsyncJavaScript(
                "return document.documentElement.dataset.theme ?? null;", contentWorld: .page
            ) as? String
            if now == "light" { break }
            try? await Task.sleep(for: .milliseconds(50))
        }
        // the page's styles and its diagrams redraw after the attribute changes
        try? await Task.sleep(for: .milliseconds(250))
        return {
            _ = try? await host.session.send(.raw(["type": "preferencesChanged", "values": original]))
        }
    }
}
