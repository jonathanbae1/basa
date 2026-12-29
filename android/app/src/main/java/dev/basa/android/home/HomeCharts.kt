package dev.basa.android.home

import java.time.DayOfWeek
import java.time.LocalDate

internal fun pageChartSpan(roomDp: Float, bars: Boolean): Int {
    val gutter = if (bars) 0f else 21f
    return ((roomDp - 9f - gutter) / 14f).toInt().coerceIn(4, HOME_MIRROR_WEEKS)
}

internal data class HomePageWindow(
    val first: LocalDate,
    val span: Int,
    val days: List<Int>,
    val weeks: List<Int>,
    val recent: List<Int>,
    val busiest: Int,
    val total: Int,
) {
    val lastSeven: Int get() = recent.sum()
    val shownWeeks: List<Int> get() = weeks.take(span)
}

internal fun pageWindow(
    counts: Map<LocalDate, Int>,
    today: LocalDate,
    weekStart: DayOfWeek,
    span: Int,
): HomePageWindow {
    val weeksCount = span.coerceIn(4, HOME_MIRROR_WEEKS)
    val start = weekStart(today, weekStart).minusWeeks((weeksCount - 1).toLong())
    val days = IntArray(weeksCount * 7)
    val weeks = IntArray(weeksCount)
    val recent = IntArray(7)
    var busiest = 0
    var total = 0
    for ((day, count) in counts) {
        if (count <= 0) continue
        if (day.isBefore(start) || day.isAfter(today)) continue
        val offset = day.toEpochDay() - start.toEpochDay()
        val index = offset.toInt()
        if (index !in days.indices) continue
        days[index] = count
        weeks[index / 7] += count
        busiest = maxOf(busiest, count)
        total += count
        if (day.isAfter(today.minusDays(7))) {
            val recentIndex = (day.toEpochDay() - today.toEpochDay() + 6).toInt()
            if (recentIndex in recent.indices) recent[recentIndex] = count
        }
    }
    return HomePageWindow(
        first = start,
        span = weeksCount,
        days = days.toList(),
        weeks = weeks.toList(),
        recent = recent.toList(),
        busiest = busiest,
        total = total,
    )
}

internal fun pageLevel(count: Int, busiest: Int): Int {
    if (count <= 0 || busiest <= 0) return 0
    val ratio = kotlin.math.sqrt(count.toDouble() / busiest.toDouble())
    return kotlin.math.ceil(ratio * 4.0).toInt().coerceIn(1, 4)
}
