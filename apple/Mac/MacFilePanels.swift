import AppKit
import Foundation
import WebKit

final class MacFilePanels: BridgeFeature {
    unowned let host: PageHost
    init(host: PageHost) { self.host = host }

    func register(with router: BridgeRouter) {
        host.session.onWire.append { controller in
            controller.navigationPolicy.onOpenPanel = { parameters, frame, completion in
                guard frame.isMainFrame else { completion(nil); return }
                let panel = NSOpenPanel()
                panel.canChooseFiles = true
                panel.canChooseDirectories = parameters.allowsDirectories
                panel.allowsMultipleSelection = parameters.allowsMultipleSelection
                panel.begin { response in completion(response == .OK ? panel.urls : nil) }
            }
        }
        router.register("saveFile") { body in
            guard let name = body["name"] as? String, let encoded = body["data"] as? String,
                  let data = Data(base64Encoded: encoded) else { return nil }
            let panel = NSSavePanel()
            panel.nameFieldStringValue = name
            if await panel.begin() == .OK, let url = panel.url {
                do { try data.write(to: url, options: .atomic) }
                catch { NSApp.presentError(error) }
            }
            return nil
        }
        router.register("copyImage") { [weak self] body in
            guard let self, let id = body["fileId"] as? String, let root = self.host.store.vaultRoot,
                  let url = BasaSchemeHandler.safeFileURL(root: root, relative: id),
                  let image = NSImage(contentsOf: url) else { return false }
            let pasteboard = NSPasteboard.general
            pasteboard.clearContents()
            return pasteboard.writeObjects([image])
        }
        router.register("openVaultLink") { [weak self] body in
            guard let self, let href = body["href"] as? String,
                  let root = self.host.store.vaultRoot,
                  let decoded = href.removingPercentEncoding,
                  !decoded.hasPrefix("/"), !decoded.contains("\0"),
                  URLComponents(string: href)?.scheme == nil else { return false }
            let base = (body["pagePath"] as? String).map { ($0 as NSString).deletingLastPathComponent } ?? ""
            let candidate = root.appendingPathComponent(base).appendingPathComponent(decoded).standardizedFileURL
            let resolvedRoot = root.resolvingSymlinksInPath().standardizedFileURL
            let resolved = candidate.resolvingSymlinksInPath().standardizedFileURL
            guard resolved.path.hasPrefix(resolvedRoot.path + "/"),
                  FileManager.default.fileExists(atPath: resolved.path) else { return false }
            return NSWorkspace.shared.open(resolved)
        }
    }
}
