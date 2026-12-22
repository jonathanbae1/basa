import Security
import SwiftUI

/// One device-only item per vault. A server change can never reuse the last server's key.
struct AssistantKeychain {
    private struct Credential: Codable {
        let endpoint: String
        let key: String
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
        guard URL(string: endpoint)?.scheme?.lowercased() == "https" else { return nil }
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        let status = SecItemCopyMatching(request as CFDictionary, &result)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = result as? Data else { throw SettingsError.keychain }
        let credential = try JSONDecoder().decode(Credential.self, from: data)
        return credential.endpoint.utf8.elementsEqual(endpoint.utf8) ? credential.key : nil
    }

    func store(_ key: String?, for endpoint: String) throws {
        guard let key else {
            let status = SecItemDelete(query as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else { throw SettingsError.keychain }
            return
        }
        guard URL(string: endpoint)?.scheme?.lowercased() == "https" else { throw SettingsError.address }
        let data = try JSONEncoder().encode(Credential(endpoint: endpoint, key: key))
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
    var errorDescription: String? { rawValue }
}

struct AssistantSettings: View {
    @State private var original: FfiAssistantConfig?
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    @State private var address = ""
    @State private var model = ""
    @State private var key = ""
    @State private var keepKey = false
    @State private var hasKey = false
    @State private var check: FfiAssistantCheck?
    @State private var busy = false
    @State private var failure: String?
    @State private var confirmOff = false
    @State private var confirmSwitch = false
    @State private var keyUnavailable = false

    private var endpoint: String { address.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var session: AssistantSession { workspace.assistantSession }
    private var secure: Bool { URL(string: endpoint)?.scheme?.lowercased() == "https" }
    private var config: FfiAssistantConfig {
        .init(provider: .openAiCompatible, baseUrl: endpoint, model: model.trimmingCharacters(in: .whitespacesAndNewlines))
    }

    var body: some View {
        Form {
            Section {
                Menu("Use a provider address", systemImage: "server.rack") {
                    preset("OpenAI", "https://api.openai.com/v1")
                    preset("Claude", "https://api.anthropic.com/v1")
                    preset("Gemini", "https://generativelanguage.googleapis.com/v1beta/openai")
                    preset("OpenRouter", "https://openrouter.ai/api/v1")
                }
                TextField("Server address", text: $address).keyboardType(.URL)
                    .onChange(of: address) {
                        key = ""
                        check = nil
                        keepKey = hasKey && endpoint == original?.baseUrl
                    }
                if secure {
                    if hasKey && endpoint == original?.baseUrl {
                        Toggle("Use saved key", isOn: $keepKey).onChange(of: keepKey) { check = nil; key = "" }
                    }
                    if !keepKey {
                        SecureField("API key, if required", text: $key).onChange(of: key) { check = nil }
                    }
                }
            } header: { Text("Model server") } footer: {
                Text("For Ollama, enter your computer’s address, such as http://computer.local:11434/v1. For LM Studio, use port 1234. HTTP is only for trusted local networks. It sends unencrypted text and cannot use a key.")
            }
            Section {
                Button("Check connection and list models", systemImage: "network") { submit(.check) }
                    .disabled(endpoint.isEmpty)
                if let check {
                    Text(check.message).font(.callout).foregroundStyle(.secondary)
                    if !check.models.isEmpty {
                        Menu("Choose model") {
                            ForEach(check.models, id: \.self) { name in Button(name) { model = name } }
                        }
                    }
                }
                TextField("Model name", text: $model)
            } footer: {
                Text("Checking contacts the server without sending pages. Saving replaces the previous key in this iPhone’s Keychain. Another server or model starts a new conversation and stops a running request.")
            }
            if let failure { Text(failure).foregroundStyle(.red) }
            if original != nil {
                Button("Turn off assistant and forget key", role: .destructive) { confirmOff = true }
                    .confirmationDialog("Turn off the assistant?", isPresented: $confirmOff, titleVisibility: .visible) {
                        if session.unsaved { Button("Save conversation and turn off") { submit(.disable, keeping: true) } }
                        Button("Turn off and forget key", role: .destructive) { submit(.disable) }
                    } message: {
                        Text(session.unsaved ? "Messages that aren’t saved will be lost." : "Changes already made to pages will stay.")
                    }
            }
        }
        .textInputAutocapitalization(.never).autocorrectionDisabled()
        .disabled(busy || session.saving)
        .holdsArrival(when: busy || !key.isEmpty || endpoint != (original?.baseUrl ?? "") || model != (original?.model ?? ""))
        .navigationTitle("Assistant settings").navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .confirmationAction) {
                if busy { ProgressView() }
                else {
                    Button("Save") {
                        if session.unsaved && config != session.config { confirmSwitch = true } else { submit(.save) }
                    }
                    .disabled(keyUnavailable || endpoint.isEmpty || config.model.isEmpty)
                    .confirmationDialog("Start a new conversation?", isPresented: $confirmSwitch, titleVisibility: .visible) {
                        Button("Save conversation and switch") { submit(.save, keeping: true) }
                        Button("Switch without saving", role: .destructive) { submit(.save) }
                    } message: { Text("Your messages won’t be sent to the new server or model.") }
                }
            }
        }
        .task {
            busy = true
            defer { busy = false }
            do {
                original = try await workspace.perform { try $0.assistantConfig() }
                guard let original, original.provider == .openAiCompatible else { return }
                address = original.baseUrl
                model = original.model
                let store = AssistantKeychain(root: workspace.root)
                hasKey = try await workspace.perform { _ in try store.read(for: original.baseUrl) != nil }
                keepKey = hasKey
            } catch { keyUnavailable = true; failure = assistantMessage(error) }
        }
    }

    private func preset(_ name: String, _ url: String) -> some View {
        Button(name) {
            if endpoint != url { model = ""; address = url }
        }
    }

    private enum Action { case check, save, disable }

    private func submit(_ action: Action, keeping: Bool = false) {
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
        let reuse = keepKey && secure && endpoint == original?.baseUrl
        busy = true
        failure = nil
        Task {
            defer { busy = false }
            do {
                if keeping { try await session.saveAll(in: workspace) }
                let result: FfiAssistantCheck? = try await workspace.perform { vault in
                    let secret = try reuse && action != .disable ? store.read(for: config.baseUrl) : (entered.isEmpty ? nil : entered)
                    if action == .check { return vault.assistantCheck(config: config, apiKey: secret) }
                    try vault.assistantSetConfig(config: action == .disable ? nil : config)
                    do {
                        if action == .disable { try store.store(nil, for: config.baseUrl) }
                        else if !reuse { try store.store(secret, for: config.baseUrl) }
                    } catch {
                        try vault.assistantSetConfig(config: previous)
                        throw error
                    }
                    return nil
                }
                if let result { check = result }
                else {
                    key = ""
                    session.adopt(action == .save ? config : nil, in: workspace)
                    dismiss()
                }
            } catch { failure = assistantMessage(error) }
        }
    }
}
