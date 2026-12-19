import AppIntents
import Foundation

extension Notification.Name {
    static let basaCaptureQueued = Notification.Name("dev.basa.ios.capture.queued")
}

enum CaptureDestination: String, AppEnum {
    case quickCapture
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Destination"
    static let caseDisplayRepresentations: [Self: DisplayRepresentation] = [.quickCapture: "Quick Capture"]
}

struct OpenCaptureIntent: OpenIntent {
    static let title: LocalizedStringResource = "Open Quick Capture"
    static let supportedModes: IntentModes = .foreground(.immediate)

    @Parameter(title: "Destination", default: .quickCapture)
    var target: CaptureDestination

    // The intent runs in the foreground app. A cold launch can precede the scene's subscriber.
    @MainActor static var pending = false

    @MainActor func perform() async throws -> some IntentResult {
        Self.pending = true
        NotificationCenter.default.post(name: .basaCaptureQueued, object: nil)
        return .result()
    }
}
