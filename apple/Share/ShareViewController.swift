import SwiftUI
import UniformTypeIdentifiers

final class ShareViewController: UIViewController {
    private var finished = false

    override func viewDidLoad() {
        super.viewDidLoad()
        isModalInPresentation = true
        let host = UIHostingController(rootView: ShareContent(
            items: extensionContext?.inputItems.compactMap { $0 as? NSExtensionItem } ?? [],
            cancel: { [weak self] in self?.finish(cancelled: true) },
            complete: { [weak self] in self?.finish(cancelled: false) }
        ))
        addChild(host)
        host.view.frame = view.bounds
        host.view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        view.addSubview(host.view)
        host.didMove(toParent: self)
    }

    private func finish(cancelled: Bool) {
        guard !finished else { return }
        finished = true
        if cancelled {
            extensionContext?.cancelRequest(withError: CocoaError(.userCancelled))
        } else {
            extensionContext?.completeRequest(returningItems: nil)
        }
    }
}

private struct ShareContent: View {
    let items: [NSExtensionItem]
    let cancel: () -> Void
    let complete: () -> Void
    @State private var text: String?
    @State private var failure: String?

    var body: some View {
        if let text {
            CaptureComposer(text: text, cancel: cancel) { receipt in
                try await Task.detached(priority: .userInitiated) {
                    try CaptureQueue.shared().enqueue(receipt)
                }.value
                complete()
            }
        } else {
            NavigationStack {
                Group {
                    if let failure {
                        ContentUnavailableView("Couldn’t load share", systemImage: "square.and.arrow.down",
                                               description: Text(failure))
                    } else {
                        ProgressView("Loading…")
                    }
                }
                .navigationTitle("Save to Basa")
                .navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) {
                        Button("Cancel", role: .cancel, action: cancel)
                    }
                }
            }
            .task {
                do {
                    let content = try await read()
                    try Task.checkCancellation()
                    text = content
                } catch {
                    if !Task.isCancelled { failure = error.localizedDescription }
                }
            }
        }
    }

    private func read() async throws -> String {
        var parts: [String] = []
        for item in items {
            let providers = item.attachments ?? []
            if let content = item.attributedContentText?.string, !content.isEmpty {
                parts.append(content)
            }
            for provider in providers {
                try Task.checkCancellation()
                // A share host can vend public.text as bytes rather than NSString,
                // even when canLoadObject(ofClass:) advertises a string.
                let url = provider.hasItemConformingToTypeIdentifier(UTType.url.identifier)
                let type = url ? UTType.url : UTType.text
                guard provider.hasItemConformingToTypeIdentifier(type.identifier) else {
                    throw CaptureError.unsupported
                }
                let value = try await provider.loadItem(forTypeIdentifier: type.identifier)
                try Task.checkCancellation()
                let part: String
                switch value {
                case let address as URL: part = address.absoluteString
                case let string as String: part = string
                case let text as NSAttributedString: part = text.string
                case let data as Data:
                    guard let string = String(data: data, encoding: .utf8) else { throw CaptureError.unsupported }
                    part = string
                default: throw CaptureError.unsupported
                }
                if url {
                    guard let address = URL(string: part), ["http", "https"].contains(address.scheme?.lowercased()),
                          address.host != nil else { throw CaptureError.unsupported }
                }
                if parts.last != part { parts.append(part) }
            }
        }
        let result = parts.joined(separator: "\n")
        guard result.contains(where: { !$0.isWhitespace }) else { throw CaptureError.unsupported }
        return result
    }
}
