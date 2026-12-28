package dev.basa.android.dates

import androidx.compose.runtime.Composable
import java.time.LocalDate

@Composable fun MonthGrid(days: List<LocalDate>, selected: LocalDate, today: LocalDate, onSelect: (LocalDate) -> Unit, onHold: ((LocalDate) -> Unit)?, marks: @Composable (LocalDate) -> Unit) = Unit
