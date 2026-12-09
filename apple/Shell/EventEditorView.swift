import SwiftUI

// New in Basa: the sheet that creates or edits one calendar event. It edits an `EventDraft`:
// title, calendar (only the writable, visible ones), all-day, start, end, location and notes. Save stays disabled while
// `CalendarsModel.validate` names a reason, and the reason is shown under the form; a save the source refuses shows its
// error and keeps the sheet, so nothing typed is lost. There is no delete, and a recurring event is saved for the
// edited occurrence only (`.thisEvent` in `EventKitSource`).
//
// An all-day draft keeps EventKit's convention (`CalendarEvent.end`): `start` is the first day's midnight and `end` is
// the last second of the last day, so a one-day event has `end` a second before the next midnight.
//
// Accessibility identifiers: `event.editor`, `event.title`, `event.calendar`, `event.allDay`, `event.start`, `event.end`,
// `event.location`, `event.notes`, `event.reason`, `event.error`, `event.save`, `event.cancel`.

extension EventDraft {
    /// An all-day draft of the day `dateKey` names, in `calendar`, empty and unsaved. A key that is not a real date
    /// falls back to today.
    static func new(on dateKey: String, calendarID: String, calendar: Calendar) -> EventDraft {
        let day = DailyNotes.date(of: dateKey, calendar: calendar) ?? calendar.startOfDay(for: Date())
        return EventDraft(
            eventID: nil, calendarID: calendarID, title: "", start: day, end: lastSecond(of: day, calendar: calendar),
            isAllDay: true, location: nil, notes: nil
        )
    }

    /// A draft that changes `event`: every field copied, `eventID` set so saving updates the same event, and
    /// `occurrenceStart` set so a repeating event changes this occurrence only.
    init(editing event: CalendarEvent) {
        self.init(
            eventID: event.eventID, calendarID: event.calendarID, title: event.title, start: event.start, end: event.end,
            isAllDay: event.isAllDay, location: event.location, notes: event.notes
        )
        occurrenceStart = event.start
    }

    /// The last second of the day holding `date`: where an all-day event that ends on that day ends.
    static func lastSecond(of date: Date, calendar: Calendar) -> Date {
        let start = calendar.startOfDay(for: date)
        let next = calendar.date(byAdding: .day, value: 1, to: start) ?? start.addingTimeInterval(86_400)
        return next.addingTimeInterval(-1)
    }
}

struct EventEditorView: View {
    var calendars: CalendarsModel
    var onDone: () -> Void

    @State private var draft: EventDraft
    @State private var errorMessage: String?
    @State private var isSaving = false
    @FocusState private var titleFocused: Bool

    private let calendar = Calendar.current

    init(calendars: CalendarsModel, draft: EventDraft, onDone: @escaping () -> Void) {
        self.calendars = calendars
        self.onDone = onDone
        _draft = State(initialValue: draft)
    }

    /// What is saved, by the one rule `EventDraft.normalized` holds for every source.
    private var normalized: EventDraft { draft.normalized(calendar: calendar) }

    private var reason: String? { CalendarsModel.validate(normalized) }

    /// The writable calendars, plus the draft's own when it is not among them, so the picker always has its selection.
    private var options: [CalendarInfo] {
        var list = calendars.writableCalendars
        if !list.contains(where: { $0.id == draft.calendarID }), let own = calendars.calendars.first(where: { $0.id == draft.calendarID }) {
            list.insert(own, at: 0)
        }
        return list
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Text(draft.eventID == nil ? "New Event" : "Edit Event")
                .font(.headline)
                .padding(.horizontal, 20)
                .padding(.top, 18)
            Form {
                TextField("Title", text: $draft.title)
                    .focused($titleFocused)
                    .accessibilityIdentifier("event.title")
                Picker("Calendar", selection: $draft.calendarID) {
                    ForEach(options) { info in
                        Text(info.title).tag(info.id)
                    }
                }
                .accessibilityIdentifier("event.calendar")
                Toggle("All-day", isOn: allDayBinding)
                    .accessibilityIdentifier("event.allDay")
                DatePicker("Starts", selection: startBinding, displayedComponents: components)
                    .accessibilityIdentifier("event.start")
                DatePicker("Ends", selection: endBinding, displayedComponents: components)
                    .accessibilityIdentifier("event.end")
                TextField("Location", text: textBinding(\.location))
                    .accessibilityIdentifier("event.location")
                TextField("Notes", text: textBinding(\.notes), axis: .vertical)
                    .lineLimit(3 ... 8)
                    .accessibilityIdentifier("event.notes")
            }
            .formStyle(.grouped)
            footer
        }
        #if os(macOS)
        .frame(width: 440)
        #endif
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("event.editor")
        .onAppear { titleFocused = draft.eventID == nil }
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 8) {
            if let errorMessage {
                Text(errorMessage)
                    .font(.caption)
                    .foregroundStyle(.red)
                    .accessibilityIdentifier("event.error")
            } else if let reason {
                Text(reason)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .accessibilityIdentifier("event.reason")
            }
            HStack {
                Spacer()
                Button(action: onDone) { Text("Cancel").touchTarget() }
                    .keyboardShortcut(.cancelAction)
                    .disabled(isSaving)
                    .accessibilityIdentifier("event.cancel")
                Button(action: save) { Text("Save").touchTarget() }
                    .keyboardShortcut(.defaultAction)
                    .disabled(reason != nil || isSaving)
                    .accessibilityIdentifier("event.save")
            }
        }
        .padding(.horizontal, 20)
        .padding(.bottom, 16)
    }

    // MARK: Bindings

    private var components: DatePickerComponents {
        draft.isAllDay ? [.date] : [.date, .hourAndMinute]
    }

    private var allDayBinding: Binding<Bool> {
        Binding(get: { draft.isAllDay }, set: setAllDay)
    }

    /// Moving the start moves the end with it, so the length is kept; an all-day event moves by whole days.
    private var startBinding: Binding<Date> {
        Binding(
            get: { draft.start },
            set: { newValue in
                if draft.isAllDay {
                    let oldDay = calendar.startOfDay(for: draft.start)
                    let newDay = calendar.startOfDay(for: newValue)
                    let days = calendar.dateComponents([.day], from: oldDay, to: newDay).day ?? 0
                    let endDay = calendar.date(byAdding: .day, value: days, to: draft.end) ?? draft.end
                    draft.start = newDay
                    draft.end = EventDraft.lastSecond(of: endDay, calendar: calendar)
                } else {
                    draft.end = draft.end.addingTimeInterval(newValue.timeIntervalSince(draft.start))
                    draft.start = newValue
                }
            }
        )
    }

    private var endBinding: Binding<Date> {
        Binding(
            get: { draft.end },
            set: { draft.end = draft.isAllDay ? EventDraft.lastSecond(of: $0, calendar: calendar) : $0 }
        )
    }

    private func textBinding(_ keyPath: WritableKeyPath<EventDraft, String?>) -> Binding<String> {
        Binding(get: { draft[keyPath: keyPath] ?? "" }, set: { draft[keyPath: keyPath] = $0 })
    }

    /// Whole days when switched on; a one-hour event at nine on the first day when switched off.
    private func setAllDay(_ on: Bool) {
        guard on != draft.isAllDay else { return }
        var firstDay = calendar.startOfDay(for: draft.start)
        var lastDay = calendar.startOfDay(for: draft.end)
        // an event that ends exactly at midnight does not reach that day
        if draft.end > draft.start, draft.end == lastDay { lastDay = calendar.date(byAdding: .day, value: -1, to: lastDay) ?? lastDay }
        if lastDay < firstDay { lastDay = firstDay }
        if on {
            draft.start = firstDay
            draft.end = EventDraft.lastSecond(of: lastDay, calendar: calendar)
        } else {
            firstDay = calendar.date(bySettingHour: 9, minute: 0, second: 0, of: firstDay) ?? firstDay
            draft.start = firstDay
            draft.end = calendar.date(byAdding: .hour, value: 1, to: firstDay) ?? firstDay
        }
        draft.isAllDay = on
    }

    // MARK: Saving

    private func save() {
        guard reason == nil, !isSaving else { return }
        isSaving = true
        errorMessage = nil
        let toSave = normalized
        Task {
            do {
                try await calendars.save(toSave)
                onDone()
            } catch {
                errorMessage = error.localizedDescription
                isSaving = false
            }
        }
    }
}
