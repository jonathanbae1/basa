import SwiftUI

@main
struct BasaiOSApp: App {
    @State private var state = AppState(picker: ContainerVault())

    /// The `-m0-*` launch arguments show the device harness screens (measurement runs); every other launch shows the vault.
    private let harness: Bool = {
        let options = LaunchOptions()
        return options.hostingTest || options.perf || options.device || options.testMode
    }()

    var body: some Scene {
        WindowGroup {
            if harness {
                ContentView()
            } else {
                IOSRootView(state: state)
                    .task {
                        IOSProbe.shared.start(state: state)
                        // the one vault of the container, found again by its place inside the container (ContainerVault)
                        await state.openVault.chooseAndOpen()
                    }
            }
        }
    }
}
