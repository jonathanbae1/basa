import SwiftUI

struct PageProperties: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    let pageID: String
    @State private var details: Details?
    @State private var failure: String?
    @State private var saving = false

    private struct Field: Identifiable {
        let id: String
        let name: String
        let value: String
    }

    private struct Details {
        let path: String
        let created: Date?
        let updated: Date?
        let tags: [String]
        let fields: [Field]
        let revision: String?
        var hideTasks: Bool

        init(vault: VaultHandle, id: String) throws {
            typealias Object = [String: Any]
            // The mirror carries database schemas and typed values; readPage only has the body.
            guard let pages = try JSONSerialization.jsonObject(with: Data(vault.mirrorJson().utf8)) as? [Object],
                  let page = pages.first(where: { $0["id"] as? String == id }),
                  let path = page["path"] as? String else {
                throw VaultError.PageNotFound(pageId: id)
            }
            self.path = path
            revision = page["revision"] as? String
            created = (page["createdAt"] as? Double).map { Date(timeIntervalSince1970: $0 / 1000) }
            updated = (page["updatedAt"] as? Double).map { Date(timeIntervalSince1970: $0 / 1000) }
            tags = page["tags"] as? [String] ?? []
            hideTasks = page["hideTasks"] as? Bool ?? false
            let values = page["properties"] as? Object ?? [:]
            let parent = page["parent"] as? String
            let database = pages.first { $0["id"] as? String == parent }?["database"] as? Object
            let schema = database?["properties"] as? [Object] ?? []
            fields = values.keys.sorted().compactMap { key in
                guard let value = values[key], !(value is NSNull) else { return nil }
                let definition = schema.first { $0["id"] as? String == key }
                let options = definition?["options"] as? [Object] ?? []
                func display(_ item: Any) -> String {
                    if let string = item as? String {
                        return options.first { $0["id"] as? String == string }?["name"] as? String ?? string
                    }
                    if let number = item as? NSNumber, CFGetTypeID(number) == CFBooleanGetTypeID() {
                        return number.boolValue ? String(localized: "Yes") : String(localized: "No")
                    }
                    if let dictionary = item as? Object {
                        return dictionary.keys.sorted().compactMap { k in dictionary[k].map { "\(k): \(display($0))" } }.joined(separator: ", ")
                    }
                    if let array = item as? [Any] { return array.map(display).joined(separator: ", ") }
                    return String(describing: item)
                }
                return Field(id: key, name: definition?["name"] as? String ?? key, value: display(value))
            }
        }
    }

    var body: some View {
        NavigationStack {
            Group {
                if let details {
                    CanvasForm {
                        Section("Page") {
                            LabeledContent("Location", value: details.path).textSelection(.enabled)
                            if let created = details.created { LabeledContent("Created", value: created.formatted()) }
                            if let updated = details.updated { LabeledContent("Edited", value: updated.formatted()) }
                            if !details.tags.isEmpty {
                                LabeledContent("Tags", value: details.tags.map { "#\($0)" }.joined(separator: " "))
                            }
                        }
                        if !details.fields.isEmpty {
                            Section("Properties") {
                                ForEach(details.fields) { field in
                                    LabeledContent(field.name, value: field.value).textSelection(.enabled)
                                }
                            }
                        }
                        if let revision = details.revision {
                            Section {
                                Toggle("Show in Tasks", isOn: Binding(get: { !details.hideTasks }, set: { show in
                                    updateVisibility(show: show, revision: revision)
                                })).disabled(saving).accessibilityIdentifier("properties.showTasks")
                            }
                        }
                    }
                } else if let failure {
                    ContentUnavailableView {
                        Text("Couldn’t load properties").font(.headline)
                    } description: {
                        Text(failure)
                    } actions: {
                        Button("Try again") { Task { await load() } }.frame(minHeight: 44)
                    }
                } else { ProgressView("Loading properties…") }
            }
            .navigationTitle("Properties").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    if saving { ProgressView().accessibilityLabel("Saving") }
                    else { Button("Done") { dismiss() } }
                }
            }
            .alert("Couldn’t update properties", isPresented: Binding(get: { failure != nil && details != nil }, set: { if !$0 { failure = nil } })) {
                Button("Reload") { Task { await load() } }
                Button("Cancel", role: .cancel) {}
            } message: { Text(failure ?? "") }
            .task(id: workspace.generation) { await load() }
        }
        .interactiveDismissDisabled(saving)
    }

    private func load() async {
        failure = nil
        do {
            let loaded = try await workspace.perform { try Details(vault: $0, id: pageID) }
            if !Task.isCancelled { details = loaded }
        } catch {
            if !Task.isCancelled {
                details = nil
                failure = error.localizedDescription
            }
        }
    }

    private func updateVisibility(show: Bool, revision: String) {
        saving = true
        Task {
            defer { saving = false }
            do {
                _ = try await workspace.perform { vault in
                    try vault.apply([["type": "page.setHideTasks", "id": pageID, "hide": !show,
                                      "now": Date.now.timeIntervalSince1970 * 1000]], bases: [pageID: revision])
                }
                details?.hideTasks = !show
                workspace.refresh()
            } catch { failure = error.localizedDescription }
        }
    }
}
