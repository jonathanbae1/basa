import AppKit
import SwiftUI

// New in Basa: the template picker, a large resizable sheet in the manner of Notion's. The list of
// templates is on the left, grouped as the gallery groups them; the selected template is drawn on the right by the editor,
// read-only, with "Use this template" at the top right. Up and Down move through the list, Return uses the template, Escape
// closes the sheet. The keys are taken from the window while the list or the sheet has the focus; while the preview's web view
// has it, they belong to the page (a search field, an open menu) and pass through.
//
// Accessibility identifiers: `templates.preview` (the sheet), `templates.picker.<choice id>` (a row of the list),
// `templates.preview.title`, `templates.preview.crumb.<n>` (the trail inside the preview), `templates.preview.error`,
// `templates.use`, `templates.cancel`.

/// The picker over a new page ("Browse templates…" in the editor's "Start with a template"): the same sheet as the gallery's,
/// but its choice fills the page (`page.applyTemplate`) instead of making another one, and it lists what can fill a page.
/// The first template is selected when the sheet opens, since nothing else asked for one.
struct ApplyTemplateSheet: View {
    var models: ShellModels
    @State private var picker: TemplatePickerModel

    init(state: AppState, models: ShellModels, pageID: PageID) {
        self.models = models
        _picker = State(initialValue: .applying(to: pageID, state: state, models: models))
    }

    var body: some View {
        TemplatePickerView(picker: picker)
            .task {
                picker.prepare()
                await models.templates.reload()
                if picker.selection == nil { picker.select(picker.entries.first?.choice) }
            }
            .onChange(of: models.templates.selection) { picker.refresh() }
            .onDisappear { Task { await picker.shutdown() } }
    }
}

struct TemplatePickerView: View {
    var picker: TemplatePickerModel

    var body: some View {
        HStack(spacing: 0) {
            TemplatePickerList(picker: picker)
                .frame(width: 252)
            Divider()
            VStack(spacing: 0) {
                TemplatePickerHeader(picker: picker)
                Divider()
                preview
            }
        }
        .frame(minWidth: 780, idealWidth: 1000, maxWidth: .infinity, minHeight: 520, idealHeight: 700, maxHeight: .infinity)
        .background(PickerKeys(webView: { picker.host?.session?.controller.webView }) { key, isRepeat in
            // a key held down repeats; Return and Escape act once
            if isRepeat && (key == .use || key == .close) { return true }
            return picker.handle(key)
        })
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("templates.preview")
    }

    @ViewBuilder private var preview: some View {
        ZStack {
            if let host = picker.host {
                TemplatePreviewPane(host: host)
            }
            if let failure = picker.failure {
                Text(failure)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .padding(24)
                    .background(.background)
                    .accessibilityIdentifier("templates.preview.error")
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

/// The templates, grouped.
private struct TemplatePickerList: View {
    var picker: TemplatePickerModel

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 2) {
                    ForEach(picker.groups) { group in
                        Text(group.title)
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, 10)
                            .padding(.top, 12)
                            .padding(.bottom, 2)
                        ForEach(group.entries) { entry in
                            row(entry)
                        }
                    }
                }
                .padding(8)
            }
            .onChange(of: picker.selection) {
                if let selection = picker.selection { proxy.scrollTo(selection.id) }
            }
        }
        .background(Color.primary.opacity(0.03))
    }

    private func row(_ entry: TemplatePickerModel.Entry) -> some View {
        let selected = picker.selection == entry.choice
        return Button { picker.select(entry.choice) } label: {
            HStack(spacing: 8) {
                PageRefIcon(icon: entry.icon, width: 20)
                Text(entry.title)
                    .font(.system(size: 13))
                    .lineLimit(1)
                Spacer(minLength: 0)
                if let badge = entry.badge {
                    Text(badge)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(Rectangle())
        }
        .hoverRowButton(isSelected: selected)
        .id(entry.choice.id)
        .accessibilityLabel(entry.title)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("templates.picker." + entry.choice.id)
    }
}

/// The title of the template, the trail inside the preview, and the buttons.
private struct TemplatePickerHeader: View {
    var picker: TemplatePickerModel

    var body: some View {
        HStack(spacing: 12) {
            if let detail = picker.detail {
                PageRefIcon(icon: detail.icon, width: 28).font(.title2)
                VStack(alignment: .leading, spacing: 2) {
                    Text(detail.title)
                        .font(.system(size: 15, weight: .semibold))
                        .lineLimit(1)
                        .accessibilityIdentifier("templates.preview.title")
                    if let host = picker.host {
                        TemplatePreviewTrail(host: host, fallback: detail.kind)
                    } else {
                        Text(detail.kind).font(.caption).foregroundStyle(.secondary)
                    }
                }
            }
            Spacer(minLength: 12)
            if let message = picker.templates.errorMessage {
                Text(message)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .lineLimit(2)
                    .accessibilityIdentifier("templates.error")
            }
            Button("Use this template") { picker.use() }
                .buttonStyle(.borderedProminent)
                .disabled(picker.selection == nil || picker.templates.isUsing)
                .accessibilityIdentifier("templates.use")
            Button { picker.select(nil) } label: { Image(systemName: "xmark") }
                .buttonStyle(.borderless)
                .help("Close")
                .accessibilityLabel("Close")
                .accessibilityIdentifier("templates.cancel")
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(height: 56)
    }
}

/// What the template is, or, once a row or a link was opened inside the preview, the way back.
private struct TemplatePreviewTrail: View {
    @ObservedObject var host: TemplatePreviewHost
    var fallback: String

    var body: some View {
        if host.trail.count > 1 {
            HStack(spacing: 4) {
                ForEach(Array(host.trail.enumerated()), id: \.element.id) { at, crumb in
                    if at > 0 { Image(systemName: "chevron.right").font(.system(size: 8)).foregroundStyle(.tertiary) }
                    Button(crumb.title.isEmpty ? String(localized: "Untitled") : crumb.title) { Task { await host.go(toTrail: at) } }
                        .buttonStyle(.plain)
                        .font(.caption)
                        .foregroundStyle(at == host.trail.count - 1 ? Color.primary : Color.accentColor)
                        .disabled(at == host.trail.count - 1)
                        .lineLimit(1)
                        .accessibilityIdentifier("templates.preview.crumb.\(at)")
                }
            }
        } else {
            Text(fallback + " · " + String(localized: "Preview, read-only"))
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }
}

/// The editor's web view.
private struct TemplatePreviewPane: View {
    @ObservedObject var host: TemplatePreviewHost

    var body: some View {
        if let session = host.session {
            EditorWebView(controller: session.controller)
        }
    }
}

/// Takes the picker's keys from the window the sheet is in, unless the preview's web view has the focus.
private struct PickerKeys: NSViewRepresentable {
    var webView: () -> NSView?
    var handler: (TemplatePickerKey, _ isRepeat: Bool) -> Bool

    func makeNSView(context: Context) -> KeyView {
        let view = KeyView()
        view.handler = handler
        view.webView = webView
        return view
    }

    func updateNSView(_ view: KeyView, context: Context) {
        view.handler = handler
        view.webView = webView
    }

    final class KeyView: NSView {
        var handler: ((TemplatePickerKey, Bool) -> Bool)?
        var webView: (() -> NSView?)?
        private var monitor: Any?

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if let monitor { NSEvent.removeMonitor(monitor) }
            monitor = nil
            guard window != nil else { return }
            monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
                guard let self, event.window === self.window,
                      let key = TemplatePickerKey.command(keyCode: event.keyCode, modifiers: event.modifierFlags),
                      TemplatePickerKey.isTaken(firstResponder: self.window?.firstResponder, webView: self.webView?()),
                      self.handler?(key, event.isARepeat) == true else { return event }
                return nil
            }
        }

        deinit {
            if let monitor { NSEvent.removeMonitor(monitor) }
        }
    }
}

/// The picker's keys as the Mac reports them.
extension TemplatePickerKey {
    /// The command of a key press, `nil` for any other key or a press with ⌘, ⌃ or ⌥ held.
    static func command(keyCode: UInt16, modifiers: NSEvent.ModifierFlags) -> TemplatePickerKey? {
        guard modifiers.intersection([.command, .control, .option]).isEmpty else { return nil }
        switch keyCode {
        case 126: return .previous
        case 125: return .next
        case 36, 76: return .use
        case 53: return .close
        default: return nil
        }
    }

    /// Whether the picker takes a key press or leaves it to the focused view. While the preview's web view has the focus, the
    /// keys are the page's: Return in a search field, the arrows in an open view menu. The picker takes them only when the focus
    /// is on its list or the sheet. Escape follows the same rule, since the host has no signal that a web popup is open; the
    /// close button is always there.
    static func isTaken(firstResponder: NSResponder?, webView: NSView?) -> Bool {
        guard let webView, let view = firstResponder as? NSView else { return true }
        return !view.isDescendant(of: webView)
    }
}
