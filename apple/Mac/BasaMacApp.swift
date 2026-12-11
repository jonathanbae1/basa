import AppKit
import ObjectiveC
import SwiftUI

@main
struct BasaMacApp: App {
    @NSApplicationDelegateAdaptor(MacAppDelegate.self) private var appDelegate
    @State private var state: AppState
    /// Mouse side buttons and trackpad swipes for Back and Forward; the vault window attaches it (`WindowCloseGuard`).
    private let navigationInput: NavigationInputMonitor

    init() {
        // A model probe run must not take the focus from the person using the Mac.
        if ProcessInfo.processInfo.arguments.contains("-m3-probe") {
            NSApplication.shared.setActivationPolicy(.accessory)
        }
        let state = AppState(picker: MacFolderPicker())
        _state = State(initialValue: state)
        navigationInput = NavigationInputMonitor(state: state)
        // Finder's Open With and `open` reach the app delegate (`application(_:open:)`), which exists before this runs
        MacAppDelegate.openDocuments = { [state] urls in state.openDocuments(urls) }
        // from the first key or click on: the keyboard's focus ring is drawn only after a key (`FocusRing`)
        _ = InputModality.shared
    }

    /// The `-m0-*` launch arguments show the measurement and test harness screens; every other launch shows the vault
    /// window.
    private let harness: Bool = {
        let options = LaunchOptions()
        return options.hostingTest || options.perf || options.device || options.testMode
    }()

    var body: some Scene {
        // The vault and tabs are shared app state. Opening a document brings up this window, not another editor for
        // the same tab.
        Window("Basa", id: "vault") {
            if harness {
                ContentView()
                    .frame(minWidth: 640, minHeight: 640)
            } else {
                MainWindow(state: state)
                    .frame(minWidth: 720, minHeight: 480)
                    .background(WindowCloseGuard(navigationInput: navigationInput))
                    .task {
                        PageHost.probeAppState = state
                        AutomationProbe.shared.start(appState: state)
                        let args = ProcessInfo.processInfo.arguments
                        if let index = args.firstIndex(of: "-m4-first-frame-page"), args.indices.contains(index + 1) {
                            for _ in 0..<400 {
                                if let models = state.models {
                                    if let page = try? await models.store.pageTree().first(where: { $0.path == args[index + 1] }) {
                                        models.sidebar.select(page.id)
                                    }
                                    break
                                }
                                try? await Task.sleep(for: .milliseconds(50))
                            }
                        }
                    }
            }
        }
        .defaultSize(width: harness ? 640 : 1280, height: harness ? 640 : 820)
        // one compact toolbar row holds the tabs; the title is not shown
        .windowToolbarStyle(.unifiedCompact(showsTitle: false))
        .commands { BasaCommands(state: state) }
        Settings {
            SettingsView(state: state)
        }
    }
}

/// Quit leaves every open page first (EP-SW-31): the editor is flushed and the process ends only when the page is
/// clean or its conflict copy is written, every command batch (a property or database edit) has been delivered, and
/// every page command the shell sent itself (favorite, rename, trash, ...) has been answered, also with no page open.
/// A page that cannot be saved, or a refused command batch, cancels the quit; asking again offers to discard the
/// edits (CP-11).
@MainActor
final class MacAppDelegate: NSObject, NSApplicationDelegate {
    /// Takes the files the system asks the app to open (`application(_:open:)`); `BasaMacApp` sets it.
    static var openDocuments: (([URL]) -> Void)?

    private var leaving = false
    private var left = false

    /// Finder's Open With and `open` arrive here. On a cold document launch SwiftUI creates the vault window without
    /// ordering it front.
    func application(_ application: NSApplication, open urls: [URL]) {
        guard urls.contains(where: MarkdownImport.isMarkdown) else { return }
        Self.openDocuments?(urls)
        Task { @MainActor in
            guard let window = MainWindowReference.window else { return }
            application.activate()
            if window.isMiniaturized { window.deminiaturize(nil) }
            window.makeKeyAndOrderFront(nil)
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard !left, EditCoordinator.hasOpenPages else { return .terminateNow }
        guard !leaving else { return .terminateCancel }
        leaving = true
        Task { @MainActor in
            let proceed = await EditCoordinator.leaveAll(.quit)
            leaving = false
            guard proceed else { return }
            left = true
            sender.terminate(nil)
        }
        return .terminateCancel
    }
}

/// Closing the window leaves the open page first (EP-SW-27): the window stays when the page cannot be saved or a
/// command batch is refused, and until the pending command batches have finished.
/// It wraps the window's delegate and forwards everything else to it.
private struct WindowCloseGuard: NSViewRepresentable {
    let navigationInput: NavigationInputMonitor

    func makeNSView(context: Context) -> NSView { GuardView(navigationInput: navigationInput) }
    func updateNSView(_ nsView: NSView, context: Context) {}

    private final class GuardView: NSView {
        private let navigationInput: NavigationInputMonitor

        init(navigationInput: NavigationInputMonitor) {
            self.navigationInput = navigationInput
            super.init(frame: .zero)
        }

        required init?(coder: NSCoder) { fatalError("GuardView is created in code") }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            guard let window else { return }
            navigationInput.attach(to: window)
            MainWindowReference.window = window
            guard objc_getAssociatedObject(window, &CloseGuardDelegate.key) == nil else { return }
            let proxy = CloseGuardDelegate(original: window.delegate)
            objc_setAssociatedObject(window, &CloseGuardDelegate.key, proxy, .OBJC_ASSOCIATION_RETAIN_NONATOMIC)
            window.delegate = proxy
        }
    }
}

private final class CloseGuardDelegate: NSObject, NSWindowDelegate {
    nonisolated(unsafe) static var key = 0
    private weak var original: NSWindowDelegate?
    private var leaving = false
    private var left = false

    init(original: NSWindowDelegate?) { self.original = original }

    override func responds(to selector: Selector!) -> Bool {
        super.responds(to: selector) || (original as AnyObject?)?.responds(to: selector) == true
    }

    override func forwardingTarget(for selector: Selector!) -> Any? { original }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if left { return original?.windowShouldClose?(sender) ?? true }
        guard EditCoordinator.hasOpenPages else { return original?.windowShouldClose?(sender) ?? true }
        guard !leaving else { return false }
        leaving = true
        Task { @MainActor in
            let proceed = await EditCoordinator.leaveAll(.windowClose)
            leaving = false
            guard proceed else { return }
            left = true
            sender.close()
        }
        return false
    }
}
