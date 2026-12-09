#if os(macOS)
import AppKit
#else
import UIKit
#endif

// New in Basa: the few platform services the shared shell uses, named once for the Mac and the iPhone, so
// the models in apple/Shell compile for both. Anything with no iPhone counterpart (Finder, open panels, the window) stays
// behind `#if os(macOS)` at its use.

/// The application's lifecycle notifications.
enum AppLifecycle {
    #if os(macOS)
    static let didBecomeActive = NSApplication.didBecomeActiveNotification
    static let didResignActive = NSApplication.didResignActiveNotification
    static let willTerminate = NSApplication.willTerminateNotification
    /// The computer woke from sleep (posted on `NSWorkspace`'s own center).
    static let wakeCenter = NSWorkspace.shared.notificationCenter
    static let didWake = NSWorkspace.didWakeNotification
    #else
    static let didBecomeActive = UIApplication.didBecomeActiveNotification
    /// Posted before the app goes to the background, where iOS may end it without `willTerminate`.
    static let didResignActive = UIApplication.willResignActiveNotification
    static let willTerminate = UIApplication.willTerminateNotification
    /// An iPhone does not report waking; the app coming back to the foreground is the moment it can run again.
    static let wakeCenter = NotificationCenter.default
    static let didWake = UIApplication.willEnterForegroundNotification
    #endif
}

/// The general pasteboard, for plain text.
enum PlatformPasteboard {
    static func setString(_ text: String) {
        #if os(macOS)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #else
        UIPasteboard.general.string = text
        #endif
    }
}

/// Keyboard state read at a click.
enum PlatformInput {
    /// Whether ⌘ is held, which opens a clicked page in a new tab. A touch has no modifiers.
    static var commandHeld: Bool {
        #if os(macOS)
        NSEvent.modifierFlags.contains(.command)
        #else
        false
        #endif
    }
}

/// The app's window.
enum PlatformWindow {
    /// Closes the key window, after its last tab closed. On the iPhone the app's one window is the system's to close.
    static func closeKey() {
        #if os(macOS)
        NSApp.keyWindow?.performClose(nil)
        #endif
    }
}

/// This device.
enum PlatformDevice {
    /// The name a new hub connection suggests for the device: the computer's name, or "iPhone" (iOS gives apps the
    /// model's name, not the one the person chose).
    @MainActor static var name: String {
        #if os(macOS)
        Host.current().localizedName ?? "Mac"
        #else
        UIDevice.current.name
        #endif
    }
}

/// The name a vault goes by in this device's settings (UserDefaults keys). On the Mac it is the vault's resolved path.
/// On the iPhone the app's container moves when the app is installed again or updated, so a vault inside the container
/// is named by its place there, `ios-container:Documents/Vault`, as the core names its state directory (FORMAT ST-1);
/// otherwise every update would start its settings over. (The hub token's Keychain account is `SyncTokenAccount`.)
enum VaultIdentity {
    static func key(of root: URL) -> String {
        let path = root.standardizedFileURL.resolvingSymlinksInPath().path
        #if os(iOS)
        let home = URL(fileURLWithPath: NSHomeDirectory()).standardizedFileURL.resolvingSymlinksInPath().path + "/"
        if path.hasPrefix(home) { return "ios-container:" + path.dropFirst(home.count) }
        #endif
        return path
    }

    /// The folder a vault's name in the settings (`key(of:)`) stands for on this device.
    static func path(ofKey key: String) -> String {
        let container = "ios-container:"
        guard key.hasPrefix(container) else { return key }
        return NSHomeDirectory() + "/" + key.dropFirst(container.count)
    }
}
