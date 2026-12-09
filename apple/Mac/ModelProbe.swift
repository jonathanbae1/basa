import CryptoKit
import Foundation
import SwiftUI

// The model probes: launching the Mac app with
// `-m3-probe <name> -m3-result-path <file> -vault <path> [-m3-args <json>]` opens the vault, runs one probe
// through the same view models the window uses (`SearchModel`, `BacklinksModel`, `GraphModel` with the
// `GraphDrawStats` of a `GraphView` that was actually drawn, `SidebarModel.today`), writes the observation
// as JSON and ends the process. An external script launches it and compares the JSON with its
// expectation; the probe itself never judges.
//
// Probes (`-m3-args` keys): `search` (`terms`: [String]), `backlinks` (`pages`: [vault-relative path]),
// `graph` (no args), `today` (`date`: optional `YYYY-MM-DD`, default the local date).
//
// `-m3-identity-path <file>` is for UI tests: after the vault opened, the app writes the same
// `identity` object as the probes do (the SHA-256 of its own executable, the SHA-256 of the `-vault`
// argument), so a test report names the binary that actually answered.

/// The `-m3-*` launch arguments. The values are read the way `ShellLaunch` reads its own: `-key value`.
struct ModelProbeLaunch {
    var name: String
    var resultPath: String
    var vaultPath: String
    var args: [String: Any]

    /// `nil` when the launch has no `-m3-probe`. A probe launch that lacks its other arguments ends the
    /// process with status 2 and a message: falling back to a normal launch would look like a hang.
    static func fromLaunch(_ arguments: [String] = ProcessInfo.processInfo.arguments) -> ModelProbeLaunch? {
        func value(after flag: String) -> String? {
            guard let index = arguments.firstIndex(of: flag), index + 1 < arguments.count else { return nil }
            return arguments[index + 1]
        }
        guard arguments.contains("-m3-probe") else { return nil }
        func refuse(_ reason: String) -> Never {
            FileHandle.standardError.write(Data("model probe: \(reason)\n".utf8))
            exit(2)
        }
        guard let name = value(after: "-m3-probe") else { refuse("-m3-probe needs a name") }
        guard let resultPath = value(after: "-m3-result-path") else { refuse("-m3-result-path is missing") }
        guard let vaultPath = value(after: "-vault") else { refuse("-vault is missing") }
        var args: [String: Any] = [:]
        if let text = value(after: "-m3-args") {
            guard let object = (try? JSONSerialization.jsonObject(with: Data(text.utf8))) as? [String: Any] else {
                refuse("-m3-args is not a JSON object")
            }
            args = object
        }
        return ModelProbeLaunch(name: name, resultPath: resultPath, vaultPath: vaultPath, args: args)
    }
}

/// Which binary and which vault answered.
enum AppIdentity {
    static func sha256Hex(of text: String) -> String {
        SHA256.hash(data: Data(text.utf8)).map { String(format: "%02x", $0) }.joined()
    }

    /// SHA-256 of one file, read in chunks.
    private static func fileSHA256(_ url: URL) -> String? {
        guard let handle = try? FileHandle(forReadingFrom: url) else { return nil }
        defer { try? handle.close() }
        var hasher = SHA256()
        while let chunk = try? handle.read(upToCount: 1 << 20), !chunk.isEmpty {
            hasher.update(data: chunk)
        }
        return hasher.finalize().map { String(format: "%02x", $0) }.joined()
    }

    /// The hash of the code that runs: SHA-256 of the lines `<file name> <file sha256>\n` of the running
    /// executable and of every `*.dylib` beside it (a Debug build keeps the code in `<name>.debug.dylib`),
    /// sorted by file name. An external script can compute the same value for a built app.
    static func binarySHA256() -> String? {
        guard let executable = Bundle.main.executableURL else { return nil }
        let folder = executable.deletingLastPathComponent()
        guard let names = try? FileManager.default.contentsOfDirectory(atPath: folder.path) else { return nil }
        var lines = ""
        for name in names.sorted() where name == executable.lastPathComponent || name.hasSuffix(".dylib") {
            guard let digest = fileSHA256(folder.appendingPathComponent(name)) else { return nil }
            lines += "\(name) \(digest)\n"
        }
        return sha256Hex(of: lines)
    }

    static func object(vaultPath: String) -> [String: Any] {
        [
            "binary_sha256": binarySHA256() ?? "",
            "executable": Bundle.main.executableURL?.path ?? "",
            "vault_path_sha256": sha256Hex(of: vaultPath),
            "pid": Int(ProcessInfo.processInfo.processIdentifier),
        ]
    }

    /// Writes the identity when the launch has `-m3-identity-path`.
    static func writeIfRequested(vaultPath: String, arguments: [String] = ProcessInfo.processInfo.arguments) {
        guard let index = arguments.firstIndex(of: "-m3-identity-path"), index + 1 < arguments.count else { return }
        ModelProbe.write(object(vaultPath: vaultPath), to: arguments[index + 1])
    }
}

@MainActor
enum ModelProbe {
    /// Opens the vault, runs the probe, writes the result and exits. Never returns.
    static func run(_ launch: ModelProbeLaunch, state: AppState) async -> Never {
        var result: [String: Any] = [
            "schema": 1,
            "probe": launch.name,
            "identity": AppIdentity.object(vaultPath: launch.vaultPath),
            "args": launch.args,
        ]
        var ok = false
        if await state.openVault.open(path: launch.vaultPath), let models = state.models {
            do {
                result["data"] = try await runProbe(launch, state: state, models: models)
                ok = true
            } catch {
                result["error"] = "\(error)"
            }
        } else {
            result["error"] = state.openVault.errorMessage ?? "the vault did not open"
        }
        result["ok"] = ok
        write(result, to: launch.resultPath)
        exit(ok ? 0 : 1)
    }

    private struct ProbeFailure: Error, CustomStringConvertible {
        var description: String
    }

    private static func runProbe(_ launch: ModelProbeLaunch, state: AppState, models: ShellModels) async throws -> [String: Any] {
        // The window's own views reload their models when they appear, and a model drops the result of a
        // reload that a newer one has overtaken, so the page paths are read from the store directly.
        let paths = Dictionary(try await models.store.pageTree().map { ($0.id, $0.path) }, uniquingKeysWith: { first, _ in first })
        switch launch.name {
        case "search": return try await search(launch.args, models: models, paths: paths)
        case "backlinks": return try await backlinks(launch.args, models: models, paths: paths)
        case "graph": return try await graph(models: models, paths: paths)
        case "today": return try await today(launch, state: state, models: models)
        default: throw ProbeFailure(description: "unknown probe \(launch.name)")
        }
    }

    // MARK: search

    private static func search(_ args: [String: Any], models: ShellModels, paths: [PageID: String]) async throws -> [String: Any] {
        guard let terms = args["terms"] as? [String] else { throw ProbeFailure(description: "search needs args.terms") }
        var out: [[String: Any]] = []
        for term in terms {
            models.search.setQuery(term)
            await models.search.settle()
            if let message = models.search.errorMessage { throw ProbeFailure(description: "search \"\(term)\": \(message)") }
            guard models.search.lastSearched == term else {
                throw ProbeFailure(description: "the search for \"\(term)\" did not complete")
            }
            out.append([
                "term": term,
                "no_results_shown": models.search.hasNoResults,
                "hits": models.search.results.map { hit in
                    ["id": hit.pageID, "title": hit.title, "path": paths[hit.pageID] ?? ""] as [String: Any]
                },
            ])
        }
        return ["searches": out]
    }

    // MARK: backlinks

    private static func backlinks(_ args: [String: Any], models: ShellModels, paths: [PageID: String]) async throws -> [String: Any] {
        guard let pages = args["pages"] as? [String] else { throw ProbeFailure(description: "backlinks needs args.pages") }
        let ids = Dictionary(paths.map { ($0.value, $0.key) }, uniquingKeysWith: { first, _ in first })
        var out: [[String: Any]] = []
        for path in pages {
            guard let id = ids[path] else { throw ProbeFailure(description: "no page at the requested path") }
            // The window's backlinks panel shows the selected page (none) when it appears; wait for that to
            // pass and ask again until the panel holds this page.
            var attempts = 0
            repeat {
                await models.backlinks.show(id)
                while models.backlinks.isLoading { try await Task.sleep(for: .milliseconds(10)) }
                attempts += 1
            } while models.backlinks.pageID != id && attempts < 50
            guard models.backlinks.pageID == id else { throw ProbeFailure(description: "the backlinks panel did not show the page") }
            if let message = models.backlinks.errorMessage { throw ProbeFailure(description: "backlinks: \(message)") }
            out.append([
                "page": path,
                "page_id": id,
                "backlinks": models.backlinks.backlinks.map { link in
                    [
                        "id": link.sourceID, "title": link.title, "path": paths[link.sourceID] ?? "",
                        "contexts": link.contexts.count,
                    ] as [String: Any]
                },
            ])
        }
        return ["pages": out]
    }

    // MARK: graph

    /// Renders the real `GraphView` of the model once and returns what its `Canvas` closure counted.
    private static func draw(_ model: GraphModel) async throws -> (nodes: Int, links: Int, passes: Int) {
        model.stats.reset()
        let renderer = ImageRenderer(content: GraphView(model: model).frame(width: 1000, height: 800))
        renderer.scale = 1
        guard renderer.cgImage != nil else { throw ProbeFailure(description: "the graph view did not render") }
        // `GraphDrawStats.record` publishes on the main actor; let it arrive.
        for _ in 0 ..< 300 where model.stats.drawPasses == 0 {
            try await Task.sleep(for: .milliseconds(10))
        }
        for _ in 0 ..< 5 { await Task.yield() }
        guard model.stats.drawPasses > 0 else { throw ProbeFailure(description: "the Canvas closure never ran") }
        return (model.stats.nodesDrawn, model.stats.linksDrawn, model.stats.drawPasses)
    }

    private static func graphObject(_ model: GraphModel, drawn: (nodes: Int, links: Int, passes: Int), paths: [PageID: String]) -> [String: Any] {
        let snapshot = model.snapshot
        var linked = Set<String>()
        for link in snapshot.links {
            linked.insert(link.source)
            linked.insert(link.target)
        }
        return [
            "orphans": model.showOrphans,
            "core_nodes": snapshot.nodeCount,
            "core_links": snapshot.linkCount,
            "drawn_nodes": drawn.nodes,
            "drawn_links": drawn.links,
            "draw_passes": drawn.passes,
            "isolated_nodes": snapshot.nodes.filter { !linked.contains($0.id) }.count,
            "node_paths": snapshot.nodes.map { node in node.pageID.flatMap { paths[$0] } ?? node.id }.sorted(),
            "links": snapshot.links.map { link in
                ["source": paths[link.source] ?? link.source, "target": paths[link.target] ?? link.target, "kind": link.kind.rawValue]
            },
        ]
    }

    private static func graph(models: ShellModels, paths: [PageID: String]) async throws -> [String: Any] {
        let model = models.graph
        // The graph opens with orphans off; the probe states the option it measures.
        await model.setOrphans(true)
        if let message = model.errorMessage { throw ProbeFailure(description: "graph: \(message)") }
        let withOrphans = graphObject(model, drawn: try await draw(model), paths: paths)
        await model.setOrphans(false)
        if let message = model.errorMessage { throw ProbeFailure(description: "graph: \(message)") }
        let withoutOrphans = graphObject(model, drawn: try await draw(model), paths: paths)
        return ["orphans_on": withOrphans, "orphans_off": withoutOrphans]
    }

    // MARK: today

    private static func markdownFiles(under root: URL) -> [String] {
        guard let walker = FileManager.default.enumerator(
            at: root, includingPropertiesForKeys: [.isRegularFileKey], options: [.skipsHiddenFiles]
        ) else { return [] }
        let prefix = root.standardizedFileURL.path + "/"
        var out: [String] = []
        for case let url as URL in walker where url.pathExtension == "md" {
            out.append(String(url.standardizedFileURL.path.dropFirst(prefix.count)))
        }
        return out.sorted()
    }

    private static func waitForToday(_ state: AppState, after count: Int) async throws {
        for _ in 0 ..< 500 where state.todayFinished <= count {
            try await Task.sleep(for: .milliseconds(20))
        }
        guard state.todayFinished > count else { throw ProbeFailure(description: "the Today action did not finish") }
    }

    private static func today(_ launch: ModelProbeLaunch, state: AppState, models: ShellModels) async throws -> [String: Any] {
        let root = URL(fileURLWithPath: launch.vaultPath, isDirectory: true)
        let before = markdownFiles(under: root)
        var out: [String: Any] = ["date_key": LocalDateKey.string(), "md_count_before": before.count]
        var previous = Set(before)
        for round in ["first", "second"] {
            let finished = state.todayFinished
            models.sidebar.today()
            try await waitForToday(state, after: finished)
            let files = markdownFiles(under: root)
            let added = Set(files).subtracting(previous).sorted()
            previous = Set(files)
            var step: [String: Any] = [
                "ok": state.lastDailyNote != nil,
                "error": state.errorMessage ?? NSNull(),
                "md_count_after": files.count,
                "files_added": added,
            ]
            if let note = state.lastDailyNote {
                step["page_id"] = note.pageID
                step["path"] = note.path
                step["created"] = note.created
                step["selected"] = state.navigation.selectedID == note.pageID
                step["file_exists"] = FileManager.default.fileExists(atPath: root.appendingPathComponent(note.path).path)
            }
            out[round] = step
        }
        return out
    }

    // MARK: Output

    nonisolated static func write(_ object: [String: Any], to path: String) {
        do {
            let data = try JSONSerialization.data(withJSONObject: object, options: [.prettyPrinted, .sortedKeys])
            let url = URL(fileURLWithPath: path)
            try FileManager.default.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: url, options: .atomic)
        } catch {
            FileHandle.standardError.write(Data("model probe: cannot write \(path): \(error)\n".utf8))
        }
    }
}
