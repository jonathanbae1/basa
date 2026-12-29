package dev.basa.android.dates

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

/**
 * Seven equal columns of civil days in the order given, starting every row at the week's first day. The columns share
 * whatever width there is, and each row is at least 48 dp high.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun MonthGrid(
    days: List<LocalDate>,
    selected: LocalDate,
    today: LocalDate,
    onSelect: (LocalDate) -> Unit,
    onHold: ((LocalDate) -> Unit)?,
    marks: @Composable (LocalDate) -> Unit,
) {
    val locale = LocalConfiguration.current.locales[0] ?: Locale.getDefault()
    // Seven columns share one line, so their text grows only as far as it still fits them.
    val density = LocalDensity.current
    CompositionLocalProvider(LocalDensity provides Density(density.density, density.fontScale.coerceAtMost(1.3f))) {
        Column(modifier = Modifier.fillMaxWidth()) {
            if (days.size >= 7) {
                Row(modifier = Modifier.fillMaxWidth()) {
                    for (index in 0 until 7) {
                        Text(
                            text = weekdayLabel(days[index].dayOfWeek),
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            textAlign = TextAlign.Center,
                            maxLines = 1,
                            softWrap = false,
                            modifier = Modifier.weight(1f).padding(bottom = Space.heading),
                        )
                    }
                }
            }
            for (week in days.chunked(7)) {
                Row(modifier = Modifier.fillMaxWidth()) {
                    for (index in 0 until 7) {
                        val day = week.getOrNull(index)
                        if (day == null) {
                            Box(modifier = Modifier.weight(1f).heightIn(min = 48.dp))
                        } else {
                            DayCell(
                                day = day,
                                isSelected = day == selected,
                                isToday = day == today,
                                locale = locale,
                                onSelect = onSelect,
                                onHold = onHold,
                                marks = marks,
                                modifier = Modifier.weight(1f),
                            )
                        }
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun DayCell(
    day: LocalDate,
    isSelected: Boolean,
    isToday: Boolean,
    locale: Locale,
    onSelect: (LocalDate) -> Unit,
    onHold: ((LocalDate) -> Unit)?,
    marks: @Composable (LocalDate) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalBasaColors.current
    // The selected day sits on a filled circle: the action colour for today, ink for any other day.
    val disc = if (!isSelected) null else if (isToday) colors.primaryAction else colors.ink
    val number = when {
        isSelected && isToday -> MaterialTheme.colorScheme.onPrimary
        isSelected -> colors.canvas
        isToday -> colors.accent
        else -> colors.ink
    }
    val label = DateTimeFormatter.ofLocalizedDate(FormatStyle.FULL).withLocale(locale).format(day)
    val clickModifier = if (onHold != null) {
        Modifier.combinedClickable(
            onClick = { onSelect(day) },
            onLongClick = { onHold(day) },
            role = Role.Button,
        )
    } else {
        Modifier.clickable(onClick = { onSelect(day) }, role = Role.Button)
    }
    Box(
        modifier = modifier
            .heightIn(min = 48.dp)
            .semantics(mergeDescendants = true) {
                contentDescription = label
                selected = isSelected
                role = Role.Button
            }
            .clip(RoundedCornerShape(10.dp))
            .then(clickModifier),
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Box(
                modifier = Modifier
                    .defaultMinSize(minWidth = 34.dp, minHeight = 34.dp)
                    // Drawn rather than clipped, so the circle stays round when large text stretches the box.
                    .drawBehind { if (disc != null) drawCircle(disc) },
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = day.dayOfMonth.toString(),
                    style = MaterialTheme.typography.bodyMedium,
                    color = number,
                )
            }
            Box(Modifier.heightIn(min = 5.dp), contentAlignment = Alignment.Center) { marks(day) }
        }
    }
}

@Composable
private fun weekdayLabel(day: DayOfWeek): String = stringResource(
    when (day) {
        DayOfWeek.MONDAY -> R.string.tasks_date_weekday_mon
        DayOfWeek.TUESDAY -> R.string.tasks_date_weekday_tue
        DayOfWeek.WEDNESDAY -> R.string.tasks_date_weekday_wed
        DayOfWeek.THURSDAY -> R.string.tasks_date_weekday_thu
        DayOfWeek.FRIDAY -> R.string.tasks_date_weekday_fri
        DayOfWeek.SATURDAY -> R.string.tasks_date_weekday_sat
        DayOfWeek.SUNDAY -> R.string.tasks_date_weekday_sun
    },
)
