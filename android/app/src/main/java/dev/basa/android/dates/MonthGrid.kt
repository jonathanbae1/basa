package dev.basa.android.dates

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import java.time.DayOfWeek
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale

/**
 * Seven columns of civil days in the order given, starting every row at the week's first day. The grid keeps 48 dp
 * targets and scrolls sideways when the screen is narrower than seven of them.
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
    BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
        val minCell = 48.dp
        val total = minCell * 7
        val scrollable = maxWidth < total
        val gridWidth = if (scrollable) total else maxWidth
        val scrollState = rememberScrollState()
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .then(if (scrollable) Modifier.horizontalScroll(scrollState) else Modifier),
        ) {
            Column(modifier = Modifier.width(gridWidth)) {
                if (days.size >= 7) {
                    Row(modifier = Modifier.fillMaxWidth()) {
                        for (index in 0 until 7) {
                            Text(
                                text = weekdayLabel(days[index].dayOfWeek),
                                style = MaterialTheme.typography.labelMedium,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                textAlign = TextAlign.Center,
                                modifier = Modifier.weight(1f).padding(vertical = 4.dp),
                            )
                        }
                    }
                }
                for (week in days.chunked(7)) {
                    Row(modifier = Modifier.fillMaxWidth()) {
                        for (index in 0 until 7) {
                            val day = week.getOrNull(index)
                            if (day == null) {
                                Box(modifier = Modifier.weight(1f).heightIn(min = minCell))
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
    val colors = MaterialTheme.colorScheme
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
            .then(
                if (isSelected) {
                    Modifier.padding(2.dp).clip(CircleShape).background(colors.primary)
                } else if (isToday) {
                    Modifier.padding(2.dp).clip(CircleShape).border(1.dp, colors.primary, CircleShape)
                } else {
                    Modifier
                },
            )
            .then(clickModifier),
        contentAlignment = Alignment.Center,
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally) {
            Text(
                text = day.dayOfMonth.toString(),
                style = MaterialTheme.typography.bodyMedium,
                color = if (isSelected) colors.onPrimary else if (isToday) colors.primary else colors.onSurface,
            )
            marks(day)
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
