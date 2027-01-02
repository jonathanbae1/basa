import Foundation

/// Where the assistant's model can run for an iPhone. All of them are servers: programs on a computer, such as Codex
/// or Claude Code, can't be started from here.
enum AssistantService: String, CaseIterable, Identifiable {
    case openAI, claude, gemini, openRouter, ollama, lmStudio, other

    static let hosted: [Self] = [.openAI, .claude, .gemini, .openRouter]
    static let own: [Self] = [.ollama, .lmStudio, .other]

    var id: String { rawValue }

    var title: String {
        switch self {
        case .openAI: "OpenAI"
        case .claude: "Claude"
        case .gemini: "Gemini"
        case .openRouter: "OpenRouter"
        case .ollama: "Ollama"
        case .lmStudio: "LM Studio"
        case .other: String(localized: "Another server")
        }
    }

    var detail: String {
        switch self {
        case .openAI: String(localized: "Needs an OpenAI API key")
        case .claude: String(localized: "Needs an Anthropic API key")
        case .gemini: String(localized: "Needs a Google AI Studio key")
        case .openRouter: String(localized: "Models of many providers with one key")
        case .ollama, .lmStudio: String(localized: "Runs on your computer, over your network")
        case .other: String(localized: "Any address with the OpenAI chat API")
        }
    }

    var symbol: String {
        switch self {
        case .openAI, .claude, .gemini, .openRouter: "cloud"
        case .ollama, .lmStudio: "desktopcomputer"
        case .other: "server.rack"
        }
    }

    /// The fixed address of a hosted service; the others are asked for theirs.
    var address: String? {
        switch self {
        case .openAI: "https://api.openai.com/v1"
        case .claude: "https://api.anthropic.com/v1"
        case .gemini: "https://generativelanguage.googleapis.com/v1beta/openai"
        case .openRouter: "https://openrouter.ai/api/v1"
        case .ollama, .lmStudio, .other: nil
        }
    }

    var keyPage: URL? {
        switch self {
        case .openAI: URL(string: "https://platform.openai.com/api-keys")
        case .claude: URL(string: "https://console.anthropic.com/settings/keys")
        case .gemini: URL(string: "https://aistudio.google.com/apikey")
        case .openRouter: URL(string: "https://openrouter.ai/settings/keys")
        case .ollama, .lmStudio, .other: nil
        }
    }

    private var port: Int? {
        switch self {
        case .ollama: 11434
        case .lmStudio: 1234
        default: nil
        }
    }

    /// The server address for what the person typed: a computer's name is enough for a program with a known port.
    func endpoint(for entry: String) -> String {
        if let address { return address }
        let entry = entry.trimmingCharacters(in: .whitespacesAndNewlines)
        if entry.isEmpty || entry.contains("://") { return entry }
        guard let port else { return "https://\(entry)" }
        if entry.contains("/") { return "http://\(entry)" }
        return "http://\(entry)\(entry.contains(":") ? "" : ":\(port)")/v1"
    }

    /// The service behind a stored address, and what to show in its field. The entry always gives the address back.
    static func matching(_ endpoint: String) -> (service: Self, entry: String) {
        if let service = hosted.first(where: { $0.address == endpoint }) { return (service, "") }
        if let url = URLComponents(string: endpoint), let host = url.host,
           let service = own.first(where: { $0.port != nil && $0.port == url.port }) {
            return (service, service.endpoint(for: host) == endpoint ? host : endpoint)
        }
        return (.other, endpoint)
    }
}
