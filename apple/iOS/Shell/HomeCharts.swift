import Charts
import SwiftUI

// Home's small charts: the next seven days, open tasks by due date, and pages by day. Each draws one block per item, or
// bars when its section is set to.

extension HomeMetric {
    var title: String {
        switch self {
        case .edited: String(localized: "Pages last edited")
        case .created: String(localized: "Pages created")
        case .notes: String(localized: "Daily notes")
        }
    }

    var option: String {
        switch self {
        case .edited: String(localized: "Edited")
        case .created: String(localized: "Created")
        case .notes: String(localized: "Daily notes")
        }
    }
}

/// A narrow weekday name of a `YYYY-MM-DD` day.
private func weekday(_ day: String) -> String {
    TaskDate.date(day)?.formatted(.dateTime.weekday(.abbreviated)) ?? day
}

private struct Legend: View {
    let entries: [(color: Color, name: String, count: Int)]

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 12) { items }
            VStack(alignment: .leading, spacing: 3) { items }
        }
        .font(.caption).foregroundStyle(.secondary)
    }

    private var items: some View {
        ForEach(entries.filter { $0.count > 0 }, id: \.name) { entry in
            HStack(spacing: 5) {
                RoundedRectangle(cornerRadius: 2).fill(entry.color).frame(width: 8, height: 8)
                Text(verbatim: "\(entry.name) \(entry.count)").monospacedDigit()
            }
        }
    }
}

private func themed(_ key: String, _ fallback: Color) -> Color {
    ThemeStore.shared.active?.shellColor(key).map { Color(uiColor: UIColor(rgba: $0)) } ?? fallback
}

/// Up to `limit` squares stacked upwards, one per item.
private struct Blocks: View {
    let colors: [Color]
    var side: CGFloat = 9
    var limit = 8

    var body: some View {
        VStack(spacing: 2) {
            ForEach(Array(colors.prefix(limit).enumerated()), id: \.offset) { _, color in
                RoundedRectangle(cornerRadius: 2).fill(color).frame(width: side, height: side)
            }
        }
    }
}

struct HomeWeekChart: View {
    let tally: [HomeDayTally]
    let days: [String]
    let bars: Bool

    private var overdueColor: Color { .red }
    private var dueColor: Color { Color.basaAccent }
    private var eventColor: Color { themed("chart-upcoming", .secondary) }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if bars {
                Chart {
                    ForEach(Array(tally.enumerated()), id: \.offset) { index, day in
                        BarMark(x: .value("Day", weekday(days[index])), y: .value("Count", day.overdue))
                            .foregroundStyle(overdueColor)
                        BarMark(x: .value("Day", weekday(days[index])), y: .value("Count", day.due))
                            .foregroundStyle(dueColor)
                        BarMark(x: .value("Day", weekday(days[index])), y: .value("Count", day.events))
                            .foregroundStyle(eventColor)
                    }
                }
                .chartYAxis(.hidden)
                .frame(height: 96)
            } else {
                HStack(alignment: .bottom, spacing: 4) {
                    ForEach(Array(tally.enumerated()), id: \.offset) { index, day in
                        VStack(spacing: 4) {
                            Blocks(colors: Array(repeating: overdueColor, count: day.overdue)
                                   + Array(repeating: dueColor, count: day.due)
                                   + Array(repeating: eventColor, count: day.events))
                            Text(verbatim: weekday(days[index])).font(.caption2).foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity)
                    }
                }
                .frame(minHeight: 54, alignment: .bottom)
            }
            Legend(entries: [(overdueColor, String(localized: "Overdue"), tally.reduce(0) { $0 + $1.overdue }),
                             (dueColor, String(localized: "Due"), tally.reduce(0) { $0 + $1.due }),
                             (eventColor, String(localized: "Events"), tally.reduce(0) { $0 + $1.events })])
        }
        .padding(.vertical, 12)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: zip(days, tally).filter { $0.1.total > 0 }.map { day, tally in
            "\(TaskDate.label(day: day, time: nil)): \(tally.total)"
        }.joined(separator: ", ")))
    }
}

struct HomeBalanceChart: View {
    let balance: HomeBalance
    let bars: Bool

    private var groups: [(color: Color, name: String, count: Int)] {
        [(.red, String(localized: "Overdue"), balance.overdue),
         (themed("chart-current", Color.basaAccent), String(localized: "Due today"), balance.today),
         (themed("chart-upcoming", Color.basaAccent.opacity(0.55)), String(localized: "This week"), balance.week),
         (Color.primary.opacity(0.32), String(localized: "Later"), balance.later),
         (Color.primary.opacity(0.14), String(localized: "No date"), balance.undated)]
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if bars {
                Chart(groups.filter { $0.count > 0 }, id: \.name) { group in
                    BarMark(x: .value("Count", group.count))
                        .foregroundStyle(group.color)
                }
                .chartXAxis(.hidden)
                .chartXScale(domain: 0...max(balance.open, 1))
                .frame(height: 16)
            } else {
                let unit = (balance.open + 79) / 80
                let blocks = groups.flatMap { group in
                    Array(repeating: group.color, count: group.count == 0 ? 0 : (group.count + unit - 1) / max(unit, 1))
                }
                LazyVGrid(columns: [GridItem(.adaptive(minimum: 10), spacing: 2)], spacing: 2) {
                    ForEach(Array(blocks.enumerated()), id: \.offset) { _, color in
                        RoundedRectangle(cornerRadius: 2).fill(color).frame(height: 10)
                    }
                }
            }
            Legend(entries: groups)
        }
        .padding(.vertical, 12)
        .accessibilityElement(children: .combine)
    }
}

/// Pages over the last weeks: a calendar of squares, or bars by week.
struct HomePagesChart: View {
    let activity: HomePageActivity
    let metric: HomeMetric
    let bars: Bool
    let today: Date
    @State private var width: CGFloat = 320

    var body: some View {
        let calendar = Calendar.current
        let counts = activity.counts(metric)
        let thisWeek = calendar.dateInterval(of: .weekOfYear, for: today)?.start ?? today
        let columns = max(4, min(HomePageActivity.weeks, Int(width / 14)))
        let starts = (0..<columns).compactMap { calendar.date(byAdding: .day, value: -(columns - 1 - $0) * 7, to: thisWeek) }
        let todayKey = TaskDate.day(today)
        let weeks = starts.map { start -> [(day: String, count: Int)] in
            (0..<7).compactMap { offset in
                calendar.date(byAdding: .day, value: offset, to: start).map { date in
                    let day = TaskDate.day(date)
                    return (day, counts[day] ?? 0)
                }
            }
        }
        let busiest = weeks.flatMap { $0 }.map(\.count).max() ?? 0
        let total = weeks.flatMap { $0 }.reduce(0) { $0 + $1.count }
        VStack(alignment: .leading, spacing: 8) {
            if bars {
                Chart {
                    ForEach(Array(weeks.enumerated()), id: \.offset) { index, week in
                        BarMark(x: .value("Week", starts[index], unit: .weekOfYear), y: .value("Count", week.reduce(0) { $0 + $1.count }))
                            .foregroundStyle(Color.basaAccent)
                    }
                }
                .frame(height: 96)
            } else {
                HStack(alignment: .top, spacing: 2) {
                    ForEach(Array(weeks.enumerated()), id: \.offset) { _, week in
                        VStack(spacing: 2) {
                            ForEach(week, id: \.day) { entry in
                                RoundedRectangle(cornerRadius: 2)
                                    .fill(shade(entry.count, busiest: busiest))
                                    .aspectRatio(1, contentMode: .fit)
                                    .opacity(entry.day > todayKey ? 0 : 1)
                            }
                        }
                    }
                }
            }
            Text("\(total) in the last \(columns) weeks").font(.caption).foregroundStyle(.secondary)
        }
        .padding(.vertical, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: "\(metric.title): \(total)"))
    }

    private func shade(_ count: Int, busiest: Int) -> Color {
        guard count > 0, busiest > 0 else { return Color.primary.opacity(0.07) }
        let level = min(3, (count * 4 - 1) / busiest)
        return Color.basaAccent.opacity([0.3, 0.52, 0.75, 1][level])
    }
}

/// The last seven days, today last.
struct HomeRhythmChart: View {
    let activity: HomePageActivity
    let metric: HomeMetric
    let bars: Bool
    let today: String

    var body: some View {
        let counts = activity.counts(metric)
        let days = (0..<7).map { TaskDate.day(today, plus: $0 - 6) }
        let values = days.map { counts[$0] ?? 0 }
        let peak = values.max() ?? 0
        let unit = max(1, (peak + 4) / 5)
        let total = values.reduce(0, +)
        VStack(alignment: .leading, spacing: 8) {
            if peak == 0 {
                Text(empty).font(.footnote).foregroundStyle(.secondary)
            } else {
                HStack(alignment: .bottom, spacing: 4) {
                    ForEach(Array(days.enumerated()), id: \.element) { index, day in
                        let color = day == today ? themed("chart-current", Color.basaAccent)
                            : themed("chart-recent", Color.basaAccent.opacity(0.48))
                        VStack(spacing: 3) {
                            Text(values[index], format: .number).font(.caption2).monospacedDigit()
                            if bars, values[index] > 0 {
                                RoundedRectangle(cornerRadius: 3).fill(color)
                                    .frame(height: max(2, 40 * CGFloat(values[index]) / CGFloat(peak)))
                            } else if !bars {
                                Blocks(colors: Array(repeating: color, count: (values[index] + unit - 1) / unit), side: 7)
                            }
                            Text(verbatim: weekday(day)).font(.caption2)
                        }
                        .foregroundStyle(day == today ? Color.primary : Color.secondary)
                        .frame(maxWidth: .infinity)
                    }
                }
                Text("\(total) in the last 7 days").font(.caption).foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 8)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(Text(verbatim: "\(metric.title): \(total)"))
    }

    private var empty: LocalizedStringKey {
        switch metric {
        case .edited: "No pages edited in the last 7 days."
        case .created: "No pages created in the last 7 days."
        case .notes: "No daily notes in the last 7 days."
        }
    }
}
