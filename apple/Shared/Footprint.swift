import Foundation
import WebKit

/// Harness-only instrument for the memory figure: the physical footprint of the WebContent process that
/// serves a web view.
///
/// The pid comes from the `_webProcessIdentifier` SPI of `WKWebView` (harness only, not product code), the
/// numbers from one `proc_pid_rusage(pid, RUSAGE_INFO_CURRENT)` call: `ri_phys_footprint`, the quantity
/// `footprint(1)` prints as "Footprint", and `ri_lifetime_max_phys_footprint`, the highest footprint the process
/// has had since it started. On macOS and on the simulator the WebContent process is an ordinary process of this
/// user, so the call works. On a real iPhone the sandbox refuses it for another process; then the result is nil
/// and the figure has to be read from Xcode.
enum Footprint {
    // declared here because the iOS SDK headers do not declare it; the symbol is in libSystem on every platform
    @_silgen_name("proc_pid_rusage")
    private static func procPidRusage(_ pid: Int32, _ flavor: Int32, _ buffer: UnsafeMutableRawPointer?) -> Int32

    @MainActor
    static func webContentPid(of webView: WKWebView) -> Int32? {
        let selector = NSSelectorFromString("_webProcessIdentifier")
        guard webView.responds(to: selector), let imp = webView.method(for: selector) else { return nil }
        typealias Getter = @convention(c) (AnyObject, Selector) -> Int32
        let pid = unsafeBitCast(imp, to: Getter.self)(webView, selector)
        return pid > 0 ? pid : nil
    }

    /// Current and lifetime-maximum physical footprint in bytes, nil when the process cannot be read.
    static func physicalFootprint(pid: Int32) -> (current: UInt64, peak: UInt64)? {
        var info = rusage_info_current()
        let result = withUnsafeMutablePointer(to: &info) {
            procPidRusage(pid, RUSAGE_INFO_CURRENT, UnsafeMutableRawPointer($0))
        }
        return result == 0 ? (info.ri_phys_footprint, info.ri_lifetime_max_phys_footprint) : nil
    }
}
