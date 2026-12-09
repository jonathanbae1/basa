import Foundation

@MainActor
final class BridgeRouter {
    /// A handler's return value is the reply; a thrown error becomes the reply's error (the editor's promise rejects).
    typealias Handler = ([String: Any]) async throws -> Any?
    private var handlers: [String: Handler] = [:]

    func register(_ type: String, handler: @escaping Handler) { handlers[type] = handler }
    func route(_ body: [String: Any]) async throws -> Any? {
        guard let type = body["type"] as? String, let handler = handlers[type] else { return nil }
        return try await handler(body)
    }
}
