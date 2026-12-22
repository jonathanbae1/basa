import AppIntents
import Foundation

struct SaveCaptureIntent: AppIntent {
    static let title: LocalizedStringResource = "Save to Basa"
    static let description = IntentDescription("Queue text as a note or task. Basa adds it to your workspace when the app opens.")

    @Parameter(title: "Text", requestValueDialog: "What would you like to save?")
    var text: String

    @Parameter(title: "Create a task", default: false)
    var task: Bool

    static var parameterSummary: some ParameterSummary {
        Summary("Save \(\.$text) to Basa") { \.$task }
    }

    func perform() async throws -> some IntentResult & ProvidesDialog {
        let receipt = try CaptureReceipt(text: text, task: task)
        try Task.checkCancellation()
        try CaptureQueue.shared().enqueue(receipt)
        await MainActor.run {
            NotificationCenter.default.post(name: .basaCaptureQueued, object: nil)
        }
        return .result(dialog: "Saved for import into Basa.")
    }
}

struct BasaShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(intent: OpenCaptureIntent(), phrases: [
            "Open quick capture in \(.applicationName)",
            "Quick capture in \(.applicationName)"
        ], shortTitle: "Quick Capture", systemImageName: "square.and.pencil")
        AppShortcut(intent: SaveCaptureIntent(), phrases: [
            "Save to \(.applicationName)",
            "Take a note in \(.applicationName)"
        ], shortTitle: "Save to Basa", systemImageName: "note.text.badge.plus")
    }
}
