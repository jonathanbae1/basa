import SwiftUI

/// Adds or changes one event. A change of a repeating event applies to the shown occurrence only.
struct EventEditor: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    let original: CalendarEvent?
    let initial: EventDraft
    @State private var draft: EventDraft
    @State private var saving = false
    @State private var failure: String?
    @State private var discard = false

    init(original: CalendarEvent?, day: Date) {
        self.original = original
        let calendar = Calendar.current
        let draft: EventDraft
        if let original {
            // An all-day event ends at the end of its last day; the form names that day.
            let end = original.allDay && original.end > original.start ? original.end.addingTimeInterval(-1) : original.end
            draft = EventDraft(calendarID: original.calendarID, title: original.title, location: original.location, notes: original.notes,
                               start: original.start, end: original.allDay ? calendar.startOfDay(for: end) : end, allDay: original.allDay)
        } else {
            let hour = calendar.isDateInToday(day) ? min(calendar.component(.hour, from: .now) + 1, 23) : 9
            let start = calendar.date(bySettingHour: hour, minute: 0, second: 0, of: day) ?? day
            draft = EventDraft(calendarID: "", start: start, end: start.addingTimeInterval(3_600))
        }
        initial = draft
        _draft = State(initialValue: draft)
    }

    private var editable: Bool { original?.editable ?? true }
    private var targets: [CalendarSource] { workspace.events.calendars.filter(\.editable) }
    private var valid: Bool {
        let title = draft.title.trimmingCharacters(in: .whitespacesAndNewlines)
        return !title.isEmpty && targets.contains { $0.id == draft.calendarID }
            && (draft.allDay ? draft.end >= draft.start : draft.end > draft.start)
    }
    private var changed: Bool {
        draft.title != initial.title || draft.location != initial.location || draft.notes != initial.notes
            || draft.start != initial.start || draft.end != initial.end || draft.allDay != initial.allDay
            || (original != nil && draft.calendarID != initial.calendarID)
    }

    var body: some View {
        NavigationStack {
            CanvasForm {
                Section {
                    TextField("Title", text: $draft.title).accessibilityIdentifier("event.title")
                    TextField("Location", text: $draft.location)
                }
                Section {
                    Toggle("All day", isOn: Binding(get: { draft.allDay }, set: { allDay in
                        draft.allDay = allDay
                        // An all-day event of one day starts and ends at the same moment here.
                        if !allDay, draft.end <= draft.start { draft.end = draft.start.addingTimeInterval(3_600) }
                    }))
                    let parts: DatePickerComponents = draft.allDay ? .date : [.date, .hourAndMinute]
                    DatePicker("Starts", selection: Binding(get: { draft.start }, set: { draft.move(to: $0) }), displayedComponents: parts)
                    DatePicker("Ends", selection: $draft.end, in: draft.start..., displayedComponents: parts)
                } footer: {
                    if original?.occurrence != nil { Text("Changes apply only to this occurrence.") }
                }
                Section {
                    if editable {
                        Picker("Calendar", selection: $draft.calendarID) {
                            ForEach(targets) { Text($0.account.isEmpty ? $0.title : "\($0.title) · \($0.account)").tag($0.id) }
                        }
                    } else {
                        LabeledContent("Calendar", value: workspace.events.calendars.first { $0.id == draft.calendarID }?.title ?? "")
                    }
                } footer: {
                    if !editable { Text("This calendar is read-only.") }
                }
                Section("Notes") {
                    TextField("Notes", text: $draft.notes, axis: .vertical).lineLimit(3...12)
                }
            }
            .disabled(!editable || saving)
            .navigationTitle(original == nil ? "New Event" : editable ? "Edit Event" : "Event").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(editable ? "Cancel" : "Close") { if changed { discard = true } else { dismiss() } }.disabled(saving)
                }
                if editable {
                    ToolbarItem(placement: .confirmationAction) {
                        if saving { ProgressView() }
                        else { Button("Save", action: save).disabled(!valid).accessibilityIdentifier("event.save") }
                    }
                }
            }
            .confirmationDialog("Discard this event?", isPresented: $discard, titleVisibility: .visible) {
                Button("Discard changes", role: .destructive) { dismiss() }
            }
            .alert("Couldn’t save the event", isPresented: Binding(get: { failure != nil }, set: { if !$0 { failure = nil } })) {
                Button("OK") { failure = nil }
            } message: { Text(failure ?? "") }
        }
        .interactiveDismissDisabled(saving || changed)
        .holdsArrival(when: saving || changed)
        .onAppear {
            guard draft.calendarID.isEmpty else { return }
            draft.calendarID = targets.first { $0.id == workspace.events.preferredCalendar }?.id ?? targets.first?.id ?? ""
        }
    }

    private func save() {
        var event = draft
        event.title = event.title.trimmingCharacters(in: .whitespacesAndNewlines)
        if event.allDay {
            event.start = Calendar.current.startOfDay(for: event.start)
            event.end = Calendar.current.startOfDay(for: event.end)
        }
        saving = true
        Task {
            defer { saving = false }
            do {
                try await workspace.events.save(original, as: event)
                Feedback.success()
                dismiss()
            } catch {
                Feedback.error()
                failure = error.localizedDescription
            }
        }
    }
}

struct MoveDatedPage: View {
    @Environment(Workspace.self) private var workspace
    @Environment(\.dismiss) private var dismiss
    let page: DatedPage
    @State private var date: Date

    init(page: DatedPage) {
        self.page = page
        _date = State(initialValue: TaskDate.parse(page.first))
    }

    var body: some View {
        NavigationStack {
            CanvasForm {
                DatePicker("Date", selection: $date, displayedComponents: .date).datePickerStyle(.graphical).labelsHidden()
            }
            .holdsArrival(when: TaskDate.day(date) != page.first)
            .navigationTitle(page.title.isEmpty ? String(localized: "Untitled") : page.title).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        guard let command = page.moved(to: TaskDate.day(date)) else { return }
                        let bases = page.revision.map { [page.pageID: $0] } ?? [:]
                        workspace.act {
                            _ = try await workspace.perform { try $0.apply([command], bases: bases) }
                            Feedback.success()
                            workspace.refresh()
                        }
                        dismiss()
                    }
                }
            }
        }
    }
}
