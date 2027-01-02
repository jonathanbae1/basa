import Observation
import Speech
import SwiftUI

/// The speech models this iPhone really has. One list serves the recording screen and Settings, so a download
/// started in one is shown in the other.
@MainActor @Observable
final class MeetingModels {
    enum State: Equatable {
        case available, downloading(Double)
        /// `kept`: Basa asked iOS to keep it. A model that is only there for another app may go away.
        case installed(kept: Bool)
    }

    private(set) var locales: [Locale] = []
    private(set) var loaded = false
    private(set) var states: [String: State] = [:]
    var problem: String?
    @ObservationIgnored private var downloads: [String: Task<Void, Never>] = [:]

    static func name(_ locale: Locale) -> String {
        Locale.current.localizedString(forIdentifier: locale.identifier) ?? locale.identifier
    }

    func state(_ locale: Locale) -> State { states[Self.key(locale)] ?? .available }

    func isInstalled(_ locale: Locale) -> Bool {
        if case .installed = state(locale) { true } else { false }
    }

    /// The same language as this list spells it, which is what a picker compares with.
    func supported(_ identifier: String) -> Locale? {
        let wanted = Self.key(Locale(identifier: identifier))
        return locales.first { Self.key($0) == wanted }
    }

    /// Asks iOS again each time: another app or iOS itself may have added or removed a model.
    func load() async {
        if locales.isEmpty {
            locales = await MeetingSpeech.locales().sorted {
                Self.name($0).localizedStandardCompare(Self.name($1)) == .orderedAscending
            }
        }
        await refresh()
        loaded = true
    }

    func download(_ locale: Locale) {
        let key = Self.key(locale)
        guard downloads[key] == nil else { return }
        states[key] = .downloading(0)
        downloads[key] = Task {
            do {
                try await MeetingSpeech.install(locale) { self.states[key] = .downloading($0) }
            } catch {
                await MeetingSpeech.release(locale)
                if !Task.isCancelled {
                    problem = String(localized: "The speech model for \(Self.name(locale)) couldn’t be downloaded. Check the internet connection and the free space, then try again.")
                }
            }
            downloads[key] = nil
            states[key] = .available
            await refresh()
        }
    }

    func cancelDownload(_ locale: Locale) { downloads[Self.key(locale)]?.cancel() }

    func remove(_ locale: Locale) async {
        await MeetingSpeech.release(locale)
        await refresh()
    }

    private func refresh() async {
        let installed = Set(await MeetingSpeech.installed().map(Self.key))
        let kept = Set(await AssetInventory.reservedLocales.map(Self.key))
        for key in locales.map(Self.key) where downloads[key] == nil {
            states[key] = installed.contains(key) ? .installed(kept: kept.contains(key)) : .available
        }
    }

    private static func key(_ locale: Locale) -> String { locale.identifier(.bcp47) }
}

/// The speech model of one language: what it is doing, and the download when it is missing.
struct MeetingModelRow: View {
    let models: MeetingModels
    let locale: Locale

    var body: some View {
        switch models.state(locale) {
        case .installed:
            LabeledContent("Speech model", value: String(localized: "Ready, works offline"))
        case let .downloading(fraction):
            MeetingDownload(models: models, locale: locale, title: String(localized: "Downloading speech model…"),
                            fraction: fraction)
        case .available:
            Button("Download speech model", systemImage: "arrow.down.circle") { models.download(locale) }
                .frame(minHeight: 44).accessibilityIdentifier("meeting.download")
        }
    }
}

private struct MeetingDownload: View {
    let models: MeetingModels
    let locale: Locale
    let title: String
    let fraction: Double

    var body: some View {
        HStack(spacing: 12) {
            ProgressView(title, value: min(1, max(0, fraction)))
            Button("Cancel download of \(MeetingModels.name(locale))", systemImage: "xmark.circle.fill") {
                models.cancelDownload(locale)
            }
            .labelStyle(.iconOnly).buttonStyle(.borderless).foregroundStyle(.secondary)
            .frame(minWidth: 44, minHeight: 44)
        }
    }
}

/// Settings of meetings, for a navigation stack: the usual language, speech models and what writes summaries.
struct MeetingSettingsView: View {
    @Environment(Workspace.self) private var workspace
    @State private var query = ""

    private var session: MeetingSession { workspace.meetings }
    private var models: MeetingModels { session.models }

    private var shown: [Locale] {
        query.isEmpty ? models.locales
            : models.locales.filter {
                MeetingModels.name($0).localizedStandardContains(query) || $0.identifier.localizedStandardContains(query)
            }
    }

    var body: some View {
        @Bindable var models = session.models
        let available = shown.filter { models.state($0) == .available }
        let present = shown.filter { models.state($0) != .available }
        CanvasForm {
            if !models.loaded {
                ProgressView().frame(maxWidth: .infinity, minHeight: 44)
            } else if models.locales.isEmpty {
                Text("This iPhone can’t turn speech into text on the device, so it can’t make meeting notes.")
                    .foregroundStyle(.secondary)
            } else {
                if query.isEmpty {
                    Section {
                        Picker("Spoken language", selection: Binding(
                            get: { session.language }, set: { session.choose($0) }
                        )) {
                            ForEach(models.locales, id: \.self) { Text(MeetingModels.name($0)).tag(Optional($0)) }
                        }
                        .pickerStyle(.navigationLink).accessibilityIdentifier("meeting.settings.language")
                    } footer: { Text("New recordings start with this language.") }
                    summaries
                }
                if !present.isEmpty {
                    Section {
                        ForEach(present, id: \.self) { row($0) }
                    } header: { Text("On this iPhone") } footer: {
                        Text("Basa can keep \(AssetInventory.maximumReservedLocales) languages at a time; downloading one more lets go of the oldest. After you remove a language, iOS deletes its model when nothing else uses it.")
                    }
                }
                if !available.isEmpty {
                    Section("Available to download") { ForEach(available, id: \.self) { row($0) } }
                }
                if shown.isEmpty { Text("No matching languages").foregroundStyle(.secondary) }
            }
        }
        .searchable(text: $query, prompt: "Languages")
        .navigationTitle("Meetings").navigationBarTitleDisplayMode(.inline)
        .task { await session.prepare() }
        .alert("Speech model", isPresented: Binding(
            get: { models.problem != nil }, set: { if !$0 { models.problem = nil } }
        )) { Button("OK") {} } message: { Text(models.problem ?? "") }
    }

    private var summaries: some View {
        let problem = MeetingSummary.problem(for: session.language ?? .current)
        return Section {
            LabeledContent("Apple Intelligence",
                           value: problem == nil ? String(localized: "Ready, works offline") : String(localized: "Not available"))
        } header: { Text("Summaries") } footer: {
            Text(verbatim: problem.map { String(localized: "\($0.localizedDescription) Notes will have the transcript only.") }
                ?? String(localized: "Apple’s model on this iPhone writes the summary. Nothing is sent anywhere."))
        }
    }

    @ViewBuilder private func row(_ locale: Locale) -> some View {
        let name = MeetingModels.name(locale)
        switch models.state(locale) {
        case .available:
            Button { models.download(locale) } label: {
                HStack {
                    Text(name).foregroundStyle(.primary)
                    Spacer()
                    Image(systemName: "arrow.down.circle").foregroundStyle(.tint)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain).accessibilityLabel("Download \(name)")
            .accessibilityIdentifier("meeting.model.download.\(locale.identifier)")
        case let .downloading(fraction):
            MeetingDownload(models: models, locale: locale, title: name, fraction: fraction)
        case let .installed(kept):
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(name)
                    if !kept {
                        Text("Provided by iOS").font(.subheadline).foregroundStyle(.secondary)
                    }
                }
                Spacer()
                if kept {
                    Button("Remove", role: .destructive) { Task { await models.remove(locale) } }
                        .buttonStyle(.borderless).accessibilityLabel("Remove \(name)")
                        .accessibilityIdentifier("meeting.model.remove.\(locale.identifier)")
                }
            }
        }
    }
}
