import Foundation

/// What the user granted each agent writer on this Mac, read from `<state root>/writers.json`
/// (`crates/app/src/grants.rs`). Settings → Agents shows it and never writes it: the file is the user's, and no command
/// of Basa changes it, so an agent cannot grant itself anything by the way it calls Basa.
///
/// ```json
/// { "writers": { "claude": { "schema": true } } }
/// ```
struct AgentGrants: Equatable {
    struct Writer: Equatable {
        let name: String
        /// Whether the writer may add and change a database's properties and views (`add_property`, `update_property`,
        /// `save_view`).
        let schema: Bool
    }

    /// The writers the file names, by name. Empty when the file is missing: a missing file grants nothing.
    let writers: [Writer]

    static let fileName = "writers.json"

    /// The state root of this process, as the core finds it (`state_root`, FORMAT ST-1): `BASA_STATE_DIR` when set and not
    /// empty, else `~/Library/Application Support/Basa`.
    static func stateRoot(environment: [String: String] = ProcessInfo.processInfo.environment) -> URL {
        if let override = environment["BASA_STATE_DIR"], !override.isEmpty { return URL(fileURLWithPath: override, isDirectory: true) }
        return FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Library/Application Support/Basa", isDirectory: true)
    }

    static func file(environment: [String: String] = ProcessInfo.processInfo.environment) -> URL {
        stateRoot(environment: environment).appendingPathComponent(fileName)
    }

    /// The file's grants. A missing file is no grants; a file that cannot be read or does not have the format is an error
    /// that names it, as the core's is, never a silent "no grants".
    static func read(from file: URL) throws -> AgentGrants {
        let data: Data
        do {
            data = try Data(contentsOf: file)
        } catch let error as CocoaError where error.code == .fileReadNoSuchFile || error.code == .fileNoSuchFile {
            return AgentGrants(writers: [])
        } catch {
            throw Failure(text: "Cannot read \(file.path): \(error.localizedDescription)")
        }
        guard let root = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any],
              Set(root.keys).isSubset(of: ["writers"]) else {
            throw Failure(text: "\(file.path) is not valid: it must be an object that holds only \"writers\".")
        }
        let table: [String: Any]
        if let raw = root["writers"] {
            guard let object = raw as? [String: Any] else {
                throw Failure(text: "\(file.path) is not valid: \"writers\" must be an object.")
            }
            table = object
        } else {
            table = [:]
        }
        var writers: [Writer] = []
        for (name, value) in table.sorted(by: { $0.key < $1.key }) {
            guard let grants = value as? [String: Any], Set(grants.keys).isSubset(of: ["schema"]) else {
                throw Failure(text: "\(file.path) is not valid: \"\(name)\" must be an object that holds only \"schema\".")
            }
            switch grants["schema"] {
            case nil: writers.append(Writer(name: name, schema: false))
            // JSONSerialization makes 0 and 1 NSNumbers too; only a JSON true or false is a boolean (the core refuses `1`)
            case let flag as NSNumber where CFGetTypeID(flag) == CFBooleanGetTypeID(): writers.append(Writer(name: name, schema: flag.boolValue))
            default: throw Failure(text: "\(file.path) is not valid: \"schema\" of \"\(name)\" must be true or false.")
            }
        }
        return AgentGrants(writers: writers)
    }

    struct Failure: LocalizedError, Equatable {
        let text: String
        var errorDescription: String? { text }
    }
}
