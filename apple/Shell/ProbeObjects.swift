import Foundation

// What the test probes (the Mac's `-m4-control`, the iPhone's `-ios-control`) report about sync, in one shape for both.

extension SyncModel.Status {
    /// What the sidebar's mark shows: `off`, `waiting`, `syncing`, `held`, `synced` or `failed`.
    var probeName: String {
        switch self {
        case .off: "off"
        case .waiting: "waiting"
        case .syncing: "syncing"
        case .held: "held"
        case .synced: "synced"
        case .failed: "failed"
        }
    }
}

extension SyncReport {
    /// The report as JSON: the cycle's counts and every list it kept.
    var probeObject: [String: Any] {
        func counts(_ value: SyncCounts) -> [String: Int] { ["puts": value.puts, "moves": value.moves, "deletes": value.deletes] }
        func notes(_ value: [SyncNote]) -> [[String: String]] { value.map { ["path": $0.path, "reason": $0.reason] } }
        return [
            "finished": ISO8601DateFormatter().string(from: finished), "device": device, "complete": complete,
            "pushed": counts(pushed), "adopted": counts(adopted),
            "conflicts": conflicts.map { ["path": $0.path, "copy": $0.copy ?? NSNull()] as [String: Any] },
            "rejected": notes(rejected), "deferred": notes(deferred), "excluded": notes(excluded),
            "incompleteLocal": incompleteLocal, "incompleteHub": incompleteHub,
            "warnings": warnings, "errors": errors,
        ]
    }
}
