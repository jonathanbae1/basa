import Security
import SwiftUI

/// One device-only item per vault. A server change can never reuse the last server's key.
struct AssistantKeychain {
    private struct Credential: Codable {
        let endpoint: String
        let key: String?
        let generation: UInt64?
    }

    private let account: String

    init(root: URL) {
        let parts = root.standardizedFileURL.pathComponents
        let start = parts.lastIndex(of: "Documents").map { $0 + 1 } ?? parts.count - 1
        account = parts.dropFirst(start).joined(separator: "/")
    }

    private var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "dev.basa.assistant",
         kSecAttrAccount as String: account,
         kSecAttrSynchronizable as String: false]
    }

    func read(for endpoint: String) throws -> String? {
        try identity(for: endpoint).key
    }

    func identity(for endpoint: String) throws -> (key: String?, generation: UInt64) {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &result)
        if status == errSecItemNotFound { return (nil, 0) }
        guard status == errSecSuccess, let data = result as? Data else { throw SettingsError.keychain }
        let credential = try JSONDecoder().decode(Credential.self, from: data)
        let matches = URL(string: endpoint)?.scheme?.lowercased() == "https" && credential.endpoint.utf8.elementsEqual(endpoint.utf8)
        return (matches ? credential.key : nil, credential.generation ?? 0)
    }

    func store(_ key: String?, for endpoint: String) throws {
        if key != nil, URL(string: endpoint)?.scheme?.lowercased() != "https" { throw SettingsError.address }
        // Replace the secret and account generation atomically, including when forgetting the key.
        let data = try JSONEncoder().encode(Credential(endpoint: key == nil ? "" : endpoint, key: key,
                                                       generation: UInt64.random(in: 1...UInt64.max)))
        let attributes: [String: Any] = [
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleWhenUnlockedThisDeviceOnly,
        ]
        var status = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound {
            status = SecItemAdd(query.merging(attributes) { _, new in new } as CFDictionary, nil)
        }
        guard status == errSecSuccess else { throw SettingsError.keychain }
    }
}

private enum SettingsError: String, LocalizedError {
    case keychain = "Couldn’t access the assistant key. Unlock this iPhone and try again."
    case address = "Enter the server address without a username, password, query or fragment. API keys require HTTPS."
    var errorDescription: String? { String(localized: String.LocalizationValue(rawValue)) }
}

struct AssistantSettings: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var loaded = false
    @State private var original: FfiAssistantConfig?
    @State private var service: AssistantService?
    /// Showing the services, to choose the first one or another.
    @State private var choosing = true
    /// What the person typed for a server of their own.
    @State private var entry = ""
    @State private var model = ""
    @State private var key = ""
    @State private var keepKey = false
    @State private var hasKey = false
    @State private var check: FfiAssistantCheck?
    @State private var busy = false
    @State private var failure: String?
    @State private var confirmOff = false
    @State private var confirmForget = false
    @State private var memory = false
    @State private var keyUnavailable = false

    private var endpoint: String { service?.endpoint(for: entry) ?? "" }
    private var host: String { URL(string: endpoint)?.host() ?? endpoint }
    private var session: AssistantSession { workspace.assistantSession }
    private var secure: Bool { URL(string: endpoint)?.scheme?.lowercased() == "https" }
    /// The key in Keychain belongs to one address, and is offered only for it.
    private var savedKey: Bool { hasKey && endpoint == original?.baseUrl }
    /// A hosted service answers nothing without a key.
    private var missingKey: Bool {
        service?.address != nil && !(savedKey && keepKey) && key.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
    private var config: FfiAssistantConfig {
        .init(provider: .openAiCompatible, baseUrl: endpoint, model: model.trimmingCharacters(in: .whitespacesAndNewlines))
    }
    private var changed: Bool {
        loaded && service != nil && (endpoint != (original?.baseUrl ?? "") || model != (original?.model ?? ""))
    }

    var body: some View {
        CanvasForm {
            if loaded {
                if let service, !choosing {
                    connection(service)
                    modelSection(service)
                    privacy
                    if original != nil { offSection }
                } else {
                    services(String(localized: "Hosted"), AssistantService.hosted,
                             footer: String(localized: "Your messages go to the company you choose, under its terms and prices."))
                    services(String(localized: "Your own server"), AssistantService.own,
                             footer: String(localized: "Codex, Claude Code and other command-line agents run only in Basa on a computer."))
                }
            }
            if let failure { Text(failure).foregroundStyle(.red).accessibilityIdentifier("assistant.failure") }
        }
        .textInputAutocapitalization(.never).autocorrectionDisabled()
        .scrollDismissesKeyboard(.interactively)
        .disabled(busy || session.saving || session.chat.busy || session.upkeep.busy)
        .holdsArrival(when: busy || !key.isEmpty || changed)
        .onChange(of: endpoint) {
            key = ""
            check = nil
            keepKey = savedKey
        }
        .navigationTitle(choosing ? "Choose a service" : "Assistant settings").navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $memory) { AssistantContext(session: session, memoryOnly: true) }
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                if busy { HStack(spacing: 4) { ActivityMark(.checking); Text("Checking…").font(.footnote) } }
                else if !choosing {
                    Button("Save") { submit(.save) }
                    .disabled(keyUnavailable || endpoint.isEmpty || config.model.isEmpty || missingKey || session.chat.busy || session.upkeep.busy)
                    .accessibilityIdentifier("assistant.save")
                }
            }
        }
        .task {
            // Coming back from the list of models must not undo what was entered.
            guard !loaded else { return }
            busy = true
            defer { busy = false; loaded = true }
            do {
                original = try await workspace.perform { try $0.assistantConfig() }
                guard let original, original.provider == .openAiCompatible else { return }
                let store = AssistantKeychain(root: workspace.root)
                restore(original)
                choosing = false
                hasKey = try await workspace.perform { _ in try store.read(for: original.baseUrl) != nil }
                keepKey = hasKey
            } catch { keyUnavailable = true; failure = assistantMessage(error) }
        }
    }

    // MARK: Service

    private func services(_ title: LocalizedStringKey, _ items: [AssistantService], footer: LocalizedStringKey) -> some View {
        Section {
            ForEach(items) { item in
                Button { choose(item) } label: {
                    HStack(spacing: 12) {
                        SettingsIcon(item.symbol)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(item.title).foregroundStyle(.primary)
                            Text(item.detail).font(.footnote).foregroundStyle(.secondary)
                        }
                        Spacer(minLength: 4)
                        if item == service {
                            Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(.tint).accessibilityHidden(true)
                        }
                    }.contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(item == service ? .isSelected : [])
                .accessibilityIdentifier("assistant.service.\(item.rawValue)")
            }
        } header: { Text(title) } footer: { Text(footer) }
    }

    private func choose(_ next: AssistantService) {
        Feedback.selection()
        withAnimation(reduceMotion ? nil : .snappy(duration: 0.24)) {
            if next != service {
                failure = nil
                if let original, original.provider == .openAiCompatible, AssistantService.matching(original.baseUrl).service == next {
                    restore(original)
                } else {
                    service = next
                    entry = ""
                    model = ""
                }
            }
            choosing = false
        }
    }

    private func restore(_ config: FfiAssistantConfig) {
        (service, entry) = AssistantService.matching(config.baseUrl)
        model = config.model
    }

    private func connection(_ service: AssistantService) -> some View {
        Section {
            HStack(spacing: 12) {
                SettingsIcon(service.symbol)
                Text(service.title).font(.headline)
                Spacer(minLength: 8)
                Button("Change") {
                    withAnimation(reduceMotion ? nil : .snappy(duration: 0.24)) { choosing = true }
                }
                .buttonStyle(.borderless).accessibilityLabel("Change service")
                .accessibilityIdentifier("assistant.service.change")
            }
            if service.address == nil {
                TextField(service == .other ? "Server address" : "Computer name or address", text: $entry,
                          prompt: Text(verbatim: service == .other ? "https://example.com/v1" : "my-computer.local"))
                    .keyboardType(.URL).textContentType(.URL).submitLabel(.done)
                    .accessibilityIdentifier("assistant.address")
            }
            if secure { keyRows(service) }
        } footer: {
            VStack(alignment: .leading, spacing: 6) {
                if service.address == nil, !endpoint.isEmpty, endpoint != entry { Text("Basa connects to \(Text(verbatim: endpoint)).") }
                switch service {
                case .ollama: Text("On the computer, turn on “Expose Ollama to the network” in Ollama’s settings.")
                case .lmStudio: Text("On the computer, start the server in LM Studio and turn on “Serve on Local Network”.")
                case .other: Text("Include the version part, such as /v1. An API key needs HTTPS.")
                default: EmptyView()
                }
            }
        }
    }

    @ViewBuilder private func keyRows(_ service: AssistantService) -> some View {
        if savedKey && keepKey {
            LabeledContent("API key", value: "Saved in Keychain")
            Button("Replace key") { keepKey = false; check = nil }
                .accessibilityIdentifier("assistant.key.replace")
            Button("Remove saved key", role: .destructive) { confirmForget = true }
                .accessibilityIdentifier("assistant.key.remove")
                .confirmationDialog("Remove the saved key?", isPresented: $confirmForget, titleVisibility: .visible) {
                    Button("Remove key", role: .destructive, action: forgetKey)
                } message: {
                    Text("The model stays chosen, but requests that need the key fail until you add another one.")
                }
        } else {
            SecureField(service.address == nil ? "API key, if required" : "API key", text: $key)
                .submitLabel(.go).onSubmit { if !endpoint.isEmpty && !missingKey { submit(.check) } }
                .onChange(of: key) { check = nil }
                .accessibilityIdentifier("assistant.key")
            if savedKey { Button("Use saved key") { key = ""; keepKey = true; check = nil } }
            if let page = service.keyPage { Link("Get an API key", destination: page) }
        }
    }

    private func forgetKey() {
        let store = AssistantKeychain(root: workspace.root)
        let endpoint = endpoint
        busy = true
        failure = nil
        Task {
            defer { busy = false }
            do {
                try await session.flush(in: workspace)
                try await workspace.perform { _ in try store.store(nil, for: endpoint) }
                await session.load(in: workspace)
                hasKey = false
                keepKey = false
                check = nil
            } catch { failure = assistantMessage(error) }
        }
    }

    // MARK: Model

    private func modelSection(_ service: AssistantService) -> some View {
        Section {
            Button("Check connection", systemImage: "network") { submit(.check) }
                .disabled(endpoint.isEmpty || missingKey)
                .accessibilityIdentifier("assistant.check")
            if let check { result(check) }
            if let models = check?.models, !models.isEmpty {
                NavigationLink { AssistantModelPicker(models: models, model: $model) } label: {
                    LabeledContent("Model") { Text(verbatim: model.isEmpty ? "Choose" : model).lineLimit(1) }
                }
                .accessibilityIdentifier("assistant.models")
            } else {
                TextField("Model name", text: $model).accessibilityIdentifier("assistant.model")
            }
        } header: { Text("Model") } footer: {
            VStack(alignment: .leading, spacing: 6) {
                Text("Check connection asks \(service.title) for available models. No pages are sent.")
                if original != nil && changed {
                    Text("Another service or model starts a new conversation and stops a running request.")
                }
            }
        }
    }

    private func result(_ check: FfiAssistantCheck) -> some View {
        // The answer is about the model that was entered then; another one may have been chosen from the list since.
        let model = config.model
        let (ready, message) = if check.models.isEmpty { (check.state == .ready, check.message) }
            else if model.isEmpty { (true, String(localized: "Connected. Choose one of \(check.models.count) models.")) }
            else if check.models.contains(model) { (true, String(localized: "Connected. This model is available.")) }
            else { (false, String(localized: "The server has no model named \(model).")) }
        return Label {
            Text(verbatim: message)
        } icon: {
            Image(systemName: ready ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(ready ? .green : .orange)
        }
        .font(.callout).accessibilityIdentifier("assistant.check.result")
    }

    // MARK: Privacy

    private var privacy: some View {
        Section("Privacy") {
            Button("Saved facts", systemImage: "brain") { memory = true }.disabled(session.chat.busy)
            Label("Chats, drafts and saved facts stay on this iPhone unless you file a conversation as a page. Switching models or keys starts a separate conversation.", systemImage: "lock.doc")
            if !host.isEmpty {
                Label("When you send a message, \(host) receives it with this conversation, the context you include and the pages the assistant reads.",
                      systemImage: "arrow.up.forward")
            }
            if secure {
                Label("The API key stays in this iPhone’s Keychain. It isn’t saved in the workspace or synced.", systemImage: "key")
            } else if !endpoint.isEmpty {
                Label("This connection isn’t encrypted. Use it only on a network you trust.", systemImage: "lock.open")
            }
        }
        .font(.footnote).foregroundStyle(.secondary)
    }

    private var offSection: some View {
        Section {
            Button("Turn off assistant and forget key", role: .destructive) { confirmOff = true }
                .accessibilityIdentifier("assistant.off")
                .confirmationDialog("Turn off the assistant?", isPresented: $confirmOff, titleVisibility: .visible) {
                    Button("Turn off and forget key", role: .destructive) { submit(.disable) }
                } message: {
                    Text("Local conversations and changes already made to pages will stay.")
                }
        }
    }

    private enum Action { case check, save, disable }

    private func submit(_ action: Action) {
        let config = config
        if action != .disable {
            guard let url = URLComponents(string: endpoint), ["http", "https"].contains(url.scheme?.lowercased() ?? ""),
                  let host = url.host, !host.isEmpty, url.user == nil, url.password == nil, url.query == nil, url.fragment == nil else {
                failure = SettingsError.address.localizedDescription
                return
            }
        }
        let store = AssistantKeychain(root: workspace.root)
        let previous = original
        let entered = key.trimmingCharacters(in: .whitespacesAndNewlines)
        let reuse = keepKey && secure && savedKey
        let replacing = hasKey || !entered.isEmpty
        busy = true
        failure = nil
        Task {
            defer { busy = false }
            do {
                if action != .check { try await session.flush(in: workspace) }
                let result: FfiAssistantCheck? = try await workspace.perform { vault in
                    let secret = try reuse && action != .disable ? store.read(for: config.baseUrl) : (entered.isEmpty ? nil : entered)
                    if action == .check { return vault.assistantCheck(config: config, apiKey: secret) }
                    try vault.assistantSetConfig(config: action == .disable ? nil : config)
                    do {
                        if action == .disable { try store.store(nil, for: config.baseUrl) }
                        else if !reuse && replacing { try store.store(secret, for: config.baseUrl) }
                    } catch {
                        try vault.assistantSetConfig(config: previous)
                        throw error
                    }
                    return nil
                }
                if let result { check = result }
                else {
                    key = ""
                    await session.load(in: workspace)
                    dismiss()
                }
            } catch { failure = assistantMessage(error) }
        }
    }
}

/// The models a server listed. Some list hundreds, so the search narrows them, and takes a name that isn't listed.
private struct AssistantModelPicker: View {
    let models: [String]
    @Binding var model: String
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""

    var body: some View {
        let term = query.trimmingCharacters(in: .whitespacesAndNewlines)
        CanvasList {
            ForEach(models.filter { term.isEmpty || $0.localizedCaseInsensitiveContains(term) }, id: \.self) { name in
                Button { pick(name) } label: {
                    HStack {
                        Text(verbatim: name).foregroundStyle(.primary)
                        Spacer(minLength: 8)
                        if name == model { Image(systemName: "checkmark").fontWeight(.semibold).accessibilityHidden(true) }
                    }.contentShape(Rectangle())
                }
                .accessibilityAddTraits(name == model ? .isSelected : [])
            }
            if !term.isEmpty, !models.contains(term) {
                Button("Use “\(term)”", systemImage: "character.cursor.ibeam") { pick(term) }
            }
        }
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: Text("Find a model"))
        .textInputAutocapitalization(.never).autocorrectionDisabled()
        .navigationTitle("Model").navigationBarTitleDisplayMode(.inline)
    }

    private func pick(_ name: String) {
        Feedback.selection()
        model = name
        dismiss()
    }
}
