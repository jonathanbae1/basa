import SwiftUI

/// Places timed items of one day side by side where they overlap.
enum DayColumns {
    struct Place: Equatable {
        let column: Int
        let columns: Int
    }

    /// `spans` are minutes from midnight, `end` exclusive; the result keeps their order.
    static func arrange(_ spans: [(start: Int, end: Int)]) -> [Place] {
        let order = spans.indices.sorted { (spans[$0].start, spans[$0].end, $0) < (spans[$1].start, spans[$1].end, $1) }
        var places = Array(repeating: Place(column: 0, columns: 1), count: spans.count)
        var cluster: [(index: Int, column: Int)] = []
        var ends: [Int] = []
        var clusterEnd = 0
        func close() {
            for entry in cluster { places[entry.index] = Place(column: entry.column, columns: ends.count) }
            cluster.removeAll()
            ends.removeAll()
        }
        for index in order {
            let span = spans[index]
            if span.start >= clusterEnd { close() }
            let column = ends.firstIndex { $0 <= span.start } ?? ends.count
            if column == ends.count { ends.append(span.end) } else { ends[column] = span.end }
            cluster.append((index, column))
            clusterEnd = max(clusterEnd, span.end)
        }
        close()
        return places
    }
}

/// One day by the hour: whole-day items first, then the timed events and tasks on their hours.
struct CalendarDayGrid: View {
    @Environment(Workspace.self) private var workspace
    let day: Date
    let content: DayContents
    @Binding var sheet: CalendarSheet?
    @ScaledMetric(relativeTo: .caption) private var hourHeight: CGFloat = 48

    private struct Block: Identifiable {
        let item: DayItem
        let start: Int
        let end: Int
        let title: String
        var id: String { item.id }
    }

    var body: some View {
        let key = TaskDate.day(day)
        let items = content.items(on: key)
        let blocks = blocks(items)
        let timed = Set(blocks.map(\.id))
        let whole = items.filter { !timed.contains($0.id) }
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(day, format: .dateTime.weekday(.wide).month().day()).font(.headline).accessibilityAddTraits(.isHeader)
                Spacer()
                Button { workspace.dailyNote(on: key) } label: {
                    Label(content.agenda.notes[key] == nil ? "Create daily note" : "Daily note",
                          systemImage: content.agenda.notes[key] == nil ? "plus" : "note.text")
                        .font(.subheadline).foregroundStyle(.tint).frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(PressHighlightButtonStyle(cornerRadius: 10))
                .accessibilityIdentifier("calendar.note.\(key)")
            }.padding(.top, 14)
            if !whole.isEmpty {
                Text("All day").font(.caption.weight(.semibold)).foregroundStyle(.secondary)
                ForEach(whole) { DayItemRow(item: $0, sheet: $sheet) }
                Divider()
            }
            grid(blocks)
        }
    }

    /// Timed events and tasks, clipped to the day.
    private func blocks(_ items: [DayItem]) -> [Block] {
        let calendar = Calendar.current
        let start = calendar.startOfDay(for: day)
        guard let end = calendar.date(byAdding: .day, value: 1, to: start) else { return [] }
        func minutes(_ date: Date) -> Int { Int(max(start, min(end, date)).timeIntervalSince(start) / 60) }
        return items.compactMap { item in
            switch item {
            case let .event(event):
                guard !event.allDay else { return nil }
                let from = minutes(event.start)
                return Block(item: item, start: from, end: max(from + 30, minutes(event.end)), title: event.name)
            case let .task(task):
                guard let time = task.time, let moment = TaskDate.moment(day: TaskDate.day(day), time: time) else { return nil }
                let from = minutes(moment)
                return Block(item: item, start: from, end: from + 30, title: task.name)
            case .page:
                return nil
            }
        }
    }

    private func grid(_ blocks: [Block]) -> some View {
        let places = DayColumns.arrange(blocks.map { ($0.start, $0.end) })
        let first = min(7, blocks.map { $0.start / 60 }.min() ?? 7)
        let last = max(22, blocks.map { min(24, ($0.end + 59) / 60) }.max() ?? 22)
        let gutter: CGFloat = 52
        return ZStack(alignment: .topLeading) {
            VStack(spacing: 0) {
                ForEach(first..<last, id: \.self) { hour in
                    HStack(alignment: .top, spacing: 8) {
                        Text(verbatim: label(hour)).font(.caption2).foregroundStyle(.secondary)
                            .frame(width: gutter - 8, alignment: .trailing)
                        VStack(spacing: 0) { Divider() }
                    }
                    .frame(height: hourHeight, alignment: .top)
                }
            }
            GeometryReader { geometry in
                let width = max(0, geometry.size.width - gutter)
                ForEach(Array(blocks.enumerated()), id: \.element.id) { index, block in
                    let place = places[index]
                    let column = width / CGFloat(place.columns)
                    let height = max(22, CGFloat(block.end - block.start) / 60 * hourHeight - 2)
                    blockView(block)
                        .frame(width: max(0, column - 3), height: height, alignment: .topLeading)
                        .offset(x: gutter + column * CGFloat(place.column),
                                y: CGFloat(block.start - first * 60) / 60 * hourHeight)
                }
                if Calendar.current.isDateInToday(day) {
                    TimelineView(.everyMinute) { context in
                        let now = Calendar.current.dateComponents([.hour, .minute], from: context.date)
                        let minute = (now.hour ?? 0) * 60 + (now.minute ?? 0)
                        if minute >= first * 60, minute <= last * 60 {
                            Rectangle().fill(Color.red).frame(width: width, height: 1.5)
                                .offset(x: gutter, y: CGFloat(minute - first * 60) / 60 * hourHeight)
                                .accessibilityHidden(true)
                        }
                    }
                    .allowsHitTesting(false)
                }
            }
        }
        .frame(height: CGFloat(last - first) * hourHeight)
        .padding(.top, 8)
        .dynamicTypeSize(...DynamicTypeSize.xxLarge)
    }

    private func label(_ hour: Int) -> String {
        let date = Calendar.current.date(bySettingHour: hour % 24, minute: 0, second: 0, of: day) ?? day
        return date.formatted(.dateTime.hour())
    }

    private func blockView(_ block: Block) -> some View {
        Button { open(block.item) } label: {
            HStack(spacing: 5) {
                Capsule().fill(block.item.color(in: workspace.events)).frame(width: 3)
                Text(verbatim: block.title).font(.caption.weight(.medium)).multilineTextAlignment(.leading)
                Spacer(minLength: 0)
            }
            .padding(4)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(block.item.color(in: workspace.events).opacity(0.14), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("calendar.block.\(block.id)")
    }

    private func open(_ item: DayItem) {
        switch item {
        case let .event(event): sheet = .event(event, day: event.start)
        case let .task(.page(task)): workspace.open(task)
        case let .task(.own(task)): sheet = .task(task, isNew: false)
        case let .page(page): workspace.open(page.pageID)
        }
    }
}
