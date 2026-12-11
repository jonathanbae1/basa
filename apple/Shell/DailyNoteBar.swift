import SwiftUI

struct DailyNoteBar: View {
    let state: AppState
    let models: ShellModels
    let pageID: PageID
    let dateKey: String
    @State private var pickerDate: Date?

    var body: some View {
        let calendar = Calendar.current
        let notes = DailyNotes.byDate(in: models.sidebar.tree)
        let nearby = DailyNotes.neighbours(of: dateKey, in: notes)
        if let day = DailyNotes.date(of: dateKey, calendar: calendar) {
            HStack(spacing: 6) {
                step(to: nearby.previous, label: String(localized: "Previous daily note"), symbol: "chevron.left")
                Button {
                    pickerDate = day
                } label: {
                    Label(day.formatted(.dateTime.weekday(.abbreviated).month().day().year()), systemImage: "calendar")
                        .lineLimit(1)
                        .touchTarget()
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("daily.date")
                .popover(isPresented: Binding(
                    get: { pickerDate != nil }, set: { if !$0 { pickerDate = nil } }
                )) {
                    if let pickerDate {
                        DailyMonthPicker(month: pickerDate, calendar: calendar, notes: notes, selected: dateKey) { key in
                            self.pickerDate = nil
                            state.openDay(key)
                        }
                        .id(pageID)
                    }
                }
                step(to: nearby.next, label: String(localized: "Next daily note"), symbol: "chevron.right")
                Spacer(minLength: 4)
                Button {
                    state.openDay(LocalDateKey.string(calendar: calendar))
                } label: {
                    Text("Today").touchTarget()
                }
                .linkButtonStyle()
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 5)
            .background(.bar)
            .onChange(of: pageID) { _, _ in pickerDate = nil }
        }
    }

    private func step(to note: PageNode?, label: String, symbol: String) -> some View {
        Button {
            if let note { state.tabs.open(note.id) }
        } label: {
            Image(systemName: symbol).padding(4).touchTarget()
        }
        .buttonStyle(.plain)
        .disabled(note == nil)
        .accessibilityLabel(label)
    }
}

private struct DailyMonthPicker: View {
    @State var month: Date
    let calendar: Calendar
    let notes: [String: PageNode]
    let selected: String
    let open: (String) -> Void

    var body: some View {
        let columns = Array(repeating: GridItem(.flexible(minimum: PlatformMetrics.isTouch ? 44 : 28), spacing: 0), count: 7)
        let weekdays = calendar.veryShortStandaloneWeekdaySymbols
        let today = LocalDateKey.string(calendar: calendar)
        VStack(spacing: 8) {
            HStack {
                monthButton(-1, symbol: "chevron.left", label: String(localized: "Previous month"))
                Spacer()
                Text(month.formatted(.dateTime.month(.wide).year())).font(.headline)
                Spacer()
                monthButton(1, symbol: "chevron.right", label: String(localized: "Next month"))
            }
            LazyVGrid(columns: columns, spacing: 2) {
                ForEach(0..<7) { offset in
                    Text(weekdays[(calendar.firstWeekday - 1 + offset) % 7])
                        .font(.caption).foregroundStyle(.secondary).accessibilityHidden(true)
                }
                ForEach(CalendarModel.gridDates(around: month, mode: .month, calendar: calendar), id: \.self) { day in
                    let key = LocalDateKey.string(for: day, calendar: calendar)
                    dayButton(day, key: key, isToday: key == today)
                }
            }
        }
        .frame(width: PlatformMetrics.isTouch ? 308 : 224)
        .padding(12)
    }

    private func monthButton(_ delta: Int, symbol: String, label: String) -> some View {
        Button {
            let start = calendar.dateInterval(of: .month, for: month)?.start ?? month
            if let next = calendar.date(byAdding: .month, value: delta, to: start) { month = next }
        } label: {
            Image(systemName: symbol).padding(4).touchTarget()
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
    }

    private func dayButton(_ day: Date, key: String, isToday: Bool) -> some View {
        let exists = notes[key] != nil
        let isShownMonth = calendar.isDate(day, equalTo: month, toGranularity: .month)
        return Button { open(key) } label: {
            VStack(spacing: 2) {
                Text(calendar.component(.day, from: day), format: .number)
                    .font(.callout.weight(isToday ? .bold : .regular))
                    .foregroundStyle(isToday ? Color.accentColor : isShownMonth ? Color.primary : Color.secondary)
                Circle().fill(exists ? Color.accentColor : .clear).frame(width: 4, height: 4)
            }
            .frame(maxWidth: .infinity, minHeight: 28)
            .touchTarget()
            .contentShape(Rectangle())
        }
        .hoverRowButton(isSelected: key == selected)
        .accessibilityLabel(day.formatted(date: .complete, time: .omitted))
        .accessibilityValue(isToday ? "Today" : "")
        .accessibilityHint(exists ? "Opens daily note" : "Creates daily note")
        .accessibilityAddTraits(key == selected ? .isSelected : [])
        .accessibilityIdentifier("daily.day.\(key)")
    }
}
