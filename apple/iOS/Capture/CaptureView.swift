import SwiftUI

private extension VaultHandle {
    func saveCapture(_ receipt: CaptureReceipt) throws {
        _ = try capture(id: receipt.id, title: receipt.title, text: receipt.text,
                        task: receipt.task, now: receipt.created.timeIntervalSince1970 * 1_000)
    }
}

// Synchronous actor isolation spans read, coordinated write and acknowledgement.
// A second activation waits, then scans again for arrivals during the first pass.
private actor CaptureImporter {
    static let shared = CaptureImporter()

    func drain(into vault: VaultHandle) throws -> Bool {
        try CaptureQueue.shared().drain(vault.saveCapture)
    }
}

extension Workspace {
    func importCaptures() async throws {
        if OpenCaptureIntent.pending {
            OpenCaptureIntent.pending = false
            showCapture = true
        }
        if try await CaptureImporter.shared.drain(into: vault) { refresh() }
    }
}

struct CaptureView: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        CaptureComposer(text: "", cancel: { dismiss() }) { receipt in
            try await workspace.perform { try $0.saveCapture(receipt) }
            Feedback.success()
            workspace.refresh()
            dismiss()
        }
    }
}
