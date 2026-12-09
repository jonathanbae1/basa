import Foundation
#if os(iOS)
import UIKit
#endif

/// What a result file says about the machine it ran on.
enum HostInfo {
    static var platform: String {
        #if os(macOS)
        "mac"
        #elseif targetEnvironment(simulator)
        "simulator"
        #else
        "iphone"
        #endif
    }

    static var device: String {
        #if os(iOS)
        ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] ?? UIDevice.current.model
        #else
        var size = 0
        sysctlbyname("hw.model", nil, &size, nil, 0)
        var model = [CChar](repeating: 0, count: size)
        sysctlbyname("hw.model", &model, &size, nil, 0)
        return String(cString: model)
        #endif
    }

    static var os: String { ProcessInfo.processInfo.operatingSystemVersionString }

    /// Monotonic host clock in nanoseconds (does not run while the machine sleeps, never jumps).
    static func nowNs() -> UInt64 { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }

    /// Where a result file goes: iOS the app's Documents directory; macOS Application Support of the app,
    /// which needs no privacy permission (a non-sandboxed app writing into ~/Documents would trigger a prompt).
    static func resultURL(named name: String) -> URL {
        #if os(iOS)
        let base = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        #else
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("BasaMac", isDirectory: true)
        try? FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        #endif
        return base.appendingPathComponent(name)
    }
}
