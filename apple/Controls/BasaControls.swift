import SwiftUI
import WidgetKit

@main
struct BasaControls: WidgetBundle {
    var body: some Widget {
        QuickCaptureControl()
    }
}

private struct QuickCaptureControl: ControlWidget {
    var body: some ControlWidgetConfiguration {
        StaticControlConfiguration(kind: "dev.basa.ios.controls.capture") {
            ControlWidgetButton(action: OpenCaptureIntent()) {
                Label("Quick Capture", systemImage: "square.and.pencil")
            }
        }
        .displayName("Quick Capture")
        .description("Write a note or task in Basa.")
    }
}
