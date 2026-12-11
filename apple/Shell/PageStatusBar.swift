import SwiftUI

@MainActor
final class PageStatusBar: ObservableObject, BridgeFeature {
    enum State: Equatable {
        case saved
        case saving
        case error(String)
        case conflict
    }

    struct Toast: Identifiable {
        let id = UUID()
        let message: String
        let tone: String
        let actionLabel: String?
    }

    unowned let host: PageHost
    @Published private(set) var state: State = .saved
    @Published private(set) var conflictCopies: [String] = []
    @Published private(set) var watching = true
    @Published private(set) var toast: Toast?
    /// When the page last went from saving to saved in this view, `nil` before its first save here.
    @Published private(set) var lastSavedAt: Date?
    var onRetry: () -> Void = {}
    var onKeepMine: () -> Void = {}
    var onUseFile: () -> Void = {}
    private var toastQueue: [(Toast, CheckedContinuation<Bool, Never>)] = []
    private var toastTimeout: Task<Void, Never>?

    init(host: PageHost) { self.host = host }

    func setState(_ state: State, conflictCopies: [String] = []) {
        if state == .saved, self.state == .saving { lastSavedAt = Date() }
        self.state = state
        self.conflictCopies = conflictCopies
    }

    func refreshWatching() async {
        watching = await host.store.watching()
    }

    func register(with router: BridgeRouter) {
        router.register("toast") { [weak self] body in
            guard let self, let message = body["message"] as? String else { return ["action": false] }
            let toast = Toast(message: message, tone: body["tone"] as? String ?? "info",
                              actionLabel: body["actionLabel"] as? String)
            let action = await withCheckedContinuation { continuation in
                self.toastQueue.append((toast, continuation))
                self.showNextToast()
            }
            return ["action": action]
        }
    }

    private func showNextToast() {
        guard toast == nil, let next = toastQueue.first else { return }
        toast = next.0
        let id = next.0.id
        toastTimeout = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 5_000_000_000)
            guard !Task.isCancelled, self?.toast?.id == id else { return }
            self?.dismissToast(action: false)
        }
    }

    func dismissToast(action: Bool) {
        guard toast != nil, !toastQueue.isEmpty else { return }
        toastTimeout?.cancel()
        toastTimeout = nil
        toast = nil
        toastQueue.removeFirst().1.resume(returning: action)
        showNextToast()
    }
}

extension PageStatusBar {
    /// The routine "Saving…" or "Saved", which the toolbar shows; nil while the bar has to show an error or a conflict.
    var quietLabel: String? {
        switch state {
        case .saved: String(localized: "Saved")
        case .saving: String(localized: "Saving…")
        case .error, .conflict: nil
        }
    }
}

/// How long ago a page file was modified, as the toolbar words it.
enum EditedAgo {
    /// "Edited just now", "Edited 5 min ago", "Edited 2 h ago", then the date ("Edited Nov 12"; with the year when it
    /// is not this year's). A date in the future (a clock that differs) reads "just now".
    static func text(modified: Date, now: Date, calendar: Calendar = .current, locale: Locale = .current) -> String {
        let seconds = now.timeIntervalSince(modified)
        if seconds < 60 { return String(localized: "Edited just now") }
        if seconds < 3600 { return String(localized: "Edited \(Int(seconds / 60)) min ago") }
        if seconds < 86400 { return String(localized: "Edited \(Int(seconds / 3600)) h ago") }
        let sameYear = calendar.component(.year, from: modified) == calendar.component(.year, from: now)
        var style = Date.FormatStyle(locale: locale, calendar: calendar).month(.abbreviated).day()
        if !sameYear { style = style.year() }
        return String(localized: "Edited \(modified.formatted(style))")
    }
}

/// The routine save state at the right end of the toolbar row: a spinner and "Saving…" while the page is
/// being saved, otherwise a quiet "Edited 2 h ago" with the page file's modification date, read again after every save
/// and every minute. Errors and conflicts are in the bar under the editor instead. The tooltip has the time of the last
/// save here and the file.
///
/// Accessibility: `page.status`, label "Saved" or "Saving…", value the text shown.
struct PageSaveIndicator: View {
    @ObservedObject var status: PageStatusBar
    var fileURL: URL?
    @State private var modified: Date?
    @State private var now = Date()

    /// How strongly the text is drawn: the primary label colour at this opacity reads at least 4.5:1 (WCAG AA) on the white
    /// light window and on the dark window. The system's secondary label colour is 4.0:1 on white, and tertiary 1.9:1.
    static let textOpacity = 0.6

    /// What restarts the refresh: a save began or ended, the page changed.
    private struct Refresh: Hashable {
        var saving: Bool
        var savedAt: Date?
        var fileURL: URL?
    }

    var body: some View {
        // the refresh runs also while nothing is shown yet, since the text waits for the file's date; an empty `Group`
        // has no view of its own to run a task, so it hangs on a clear one
        ZStack {
            Color.clear
                .frame(width: 0, height: 0)
                .task(id: Refresh(saving: status.state == .saving, savedAt: status.lastSavedAt, fileURL: fileURL)) {
                    while !Task.isCancelled {
                        modified = fileURL.flatMap { try? $0.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate }
                        now = Date()
                        try? await Task.sleep(for: .seconds(60))
                    }
                }
            if let label = status.quietLabel, let text = shownText {
                HStack(spacing: 4) {
                    if status.state == .saving { ProgressView().controlSize(.mini) }
                    Text(text)
                }
                .font(.system(size: 11))
                .foregroundStyle(Color.primary.opacity(Self.textOpacity))
                .lineLimit(1)
                .fixedSize()
                .help(tooltip)
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(label)
                .accessibilityValue(text)
                .accessibilityIdentifier("page.status")
            }
        }
    }

    /// "Saving…", else how long ago the file changed; nothing while the file's date is unknown.
    private var shownText: String? {
        if status.state == .saving { return String(localized: "Saving…") }
        return modified.map { EditedAgo.text(modified: $0, now: now) }
    }

    private var tooltip: String {
        guard status.state == .saved else { return String(localized: "Saving…") }
        let when = status.lastSavedAt.map { String(localized: "Saved at \($0.formatted(date: .omitted, time: .standard))") } ?? String(localized: "Saved")
        return fileURL.map { "\(when)\n\($0.path)" } ?? when
    }
}

/// The bar below the editor: only what the user has to act on or know about, an error, a conflict, conflict
/// copies, a toast, live refresh being off.
struct PageStatusView: View {
    @ObservedObject var status: PageStatusBar

    private var showsBar: Bool {
        status.quietLabel == nil || !status.conflictCopies.isEmpty || !status.watching || status.toast != nil
    }

    var body: some View {
        Group {
            if showsBar { bar }
        }
        .task { await status.refreshWatching() }
    }

    private var bar: some View {
        VStack(alignment: .leading, spacing: 6) {
            switch status.state {
            case .saved, .saving:
                EmptyView()
            case .error(let message):
                HStack {
                    Text(message)
                    Button("Retry", action: status.onRetry).accessibilityIdentifier("page.retry")
                }.accessibilityIdentifier("page.status")
            case .conflict:
                VStack(alignment: .leading) {
                    Text("This page has a conflict.")
                    HStack {
                        Button("Keep mine", action: status.onKeepMine)
                            .accessibilityIdentifier("page.conflict.keepMine")
                        Button("Use the file's version", action: status.onUseFile)
                            .accessibilityIdentifier("page.conflict.useFile")
                    }
                }.accessibilityIdentifier("page.conflict")
            }
            if !status.conflictCopies.isEmpty {
                Text("Conflict copies:")
                ForEach(Array(status.conflictCopies.enumerated()), id: \.offset) { _, copy in
                    Text(copy).textSelection(.enabled)
                }
            }
            if !status.watching {
                Text("Live refresh off")
            }
            if let toast = status.toast {
                HStack {
                    Text(toast.message)
                        .foregroundStyle(toast.tone == "error" ? Color.red : Color.primary)
                        .accessibilityIdentifier("toast.message")
                    if let label = toast.actionLabel {
                        Button(label) { status.dismissToast(action: true) }
                            .accessibilityIdentifier("toast.action")
                    }
                    Button("Dismiss") { status.dismissToast(action: false) }
                }
            }
        }
        .font(.caption)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(8)
    }
}
