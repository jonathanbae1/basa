package dev.basa.android.tasks

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.dates.DatePick
import dev.basa.android.dates.DatePicker
import dev.basa.android.dates.DateRequest
import dev.basa.android.dates.DateSlot
import dev.basa.android.library.PagePicker
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiReminderChoice
import uniffi.basa_ffi.FfiSubtask
import uniffi.basa_ffi.FfiTodo
import uniffi.basa_ffi.personalRescheduled
import uniffi.basa_ffi.taskReminderChoices

@OptIn(ExperimentalLayoutApi::class, ExperimentalMaterial3Api::class)
@Composable
fun TodoEditor(workspace: Workspace, navigator: Navigator, original: FfiTodo, isNew: Boolean, onClose: () -> Unit) {
    val locale = LocalConfiguration.current.locales[0] ?: Locale.getDefault()
    val zone = remember { ZoneId.systemDefault() }
    var task by remember(original) { mutableStateOf(original) }
    var tags by remember(original) { mutableStateOf(original.tags.joinToString(", ")) }
    var subtask by remember(original) { mutableStateOf("") }
    var picking by remember(original) { mutableStateOf<DateSlot?>(null) }
    var listMenu by remember { mutableStateOf(false) }
    var priorityMenu by remember { mutableStateOf(false) }
    var repeatMenu by remember { mutableStateOf(false) }
    var stepMenu by remember { mutableStateOf<Int?>(null) }
    var saving by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var discardConfirm by remember { mutableStateOf(false) }
    var deleteConfirm by remember { mutableStateOf(false) }
    var linking by remember { mutableStateOf(false) }
    var reminderChoices by remember { mutableStateOf<List<FfiReminderChoice>>(emptyList()) }
    var minuteKey by remember { mutableLongStateOf(System.currentTimeMillis() / 60_000) }

    val result = remember(task, tags, subtask) { resolveEditorTask(task, tags, subtask) }
    val changed = result != original
    val remindersEnabled = workspace.reminders.enabled
    val scope = rememberCoroutineScope()

    HoldArrival(navigator, saving || changed)
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)

    LaunchedEffect(Unit) {
        while (true) {
            val now = System.currentTimeMillis()
            val next = (now / 60_000 + 1) * 60_000 + 50
            delay((next - now).coerceAtLeast(200))
            minuteKey = System.currentTimeMillis() / 60_000
        }
    }

    LaunchedEffect(picking, task.due, task.time, minuteKey) {
        if (picking != DateSlot.Reminder) {
            reminderChoices = emptyList()
            return@LaunchedEffect
        }
        reminderChoices = try {
            workspace.perform { taskReminderChoices(task.due, task.time, System.currentTimeMillis()) }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            emptyList()
        }
    }

    fun applyDuePick(pick: DatePick) {
        val priorDone = task.done
        if (pick.day == null) {
            val priorReminder = task.reminder
            scope.launch {
                val before = task
                val next = try {
                    val rescheduled = workspace.perform { personalRescheduled(before, null, null) }
                    rescheduled.copy(done = priorDone, reminder = priorReminder)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                    return@launch
                }
                task = next
            }
            return
        }
        if (pick.time == null && task.time != null) {
            scope.launch {
                val before = task
                val next = try {
                    val rescheduled = workspace.perform { personalRescheduled(before, pick.day, null) }
                    rescheduled.copy(time = null, done = priorDone)
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                    return@launch
                }
                task = next
            }
            return
        }
        val minutes = pick.time?.let { parseMinutes(it) }
        if (pick.time != null && minutes == null) {
            workspace.report(IllegalStateException(workspace.application.getString(R.string.tasks_date_invalid_time)))
            return
        }
        scope.launch {
            val before = task
            val next = try {
                val rescheduled = workspace.perform { personalRescheduled(before, pick.day, minutes) }
                val keepingDone = rescheduled.copy(done = priorDone)
                workspace.taskActions.seedFirstReminder(before, keepingDone, pick.instantMs)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
                return@launch
            }
            task = next
        }
    }

    fun applyReminderPick(pick: DatePick) {
        if (pick.day == null) {
            task = task.copy(reminder = null)
        } else {
            val instant = pick.instantMs ?: return
            task = task.copy(reminder = instant)
        }
    }

    fun save(next: FfiTodo?) {
        if (saving) return
        saving = true
        failure = null
        scope.launch {
            try {
                workspace.storePersonal(
                    FfiPersonalTasks(if (isNew) emptyList() else listOf(original), emptyList()),
                    FfiPersonalTasks(next?.let { listOf(it) } ?: emptyList(), emptyList()),
                )
                workspace.application.emitFeedback(if (next == null) Feedback.Warning else Feedback.Success)
                onClose()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.application.emitFeedback(Feedback.Error)
                failure = workspace.message(error)
            } finally {
                saving = false
            }
        }
    }

    val listNames = remember(workspace.personal.lists, task.list) {
        val names = workspace.personal.lists
        if (task.list.isEmpty() || task.list in names) names else names + task.list
    }
    val listLabel = if (task.list.isEmpty()) stringResource(R.string.tasks_inbox) else task.list
    val repeatText = stringResource(repeatLabel(task.repeat))
    val dueText = remember(task.due, task.time, locale) {
        summarize(workspace.application, task.due, task.time, locale)
    }
    val reminderText = remember(task.reminder, locale, zone) {
        val ms = task.reminder
        if (ms == null) {
            workspace.application.getString(R.string.tasks_reminder_none)
        } else {
            val time = Instant.ofEpochMilli(ms).atZone(zone)
            val dayText = time.toLocalDate().format(DateTimeFormatter.ofPattern(
                workspace.application.getString(R.string.tasks_date_pattern_full), locale))
            val clock = time.toLocalTime().format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale))
            workspace.application.getString(R.string.tasks_due_at_time, dayText, clock)
        }
    }

    ModalBottomSheet(
        onDismissRequest = {
            if (!saving) {
                if (changed) discardConfirm = true else onClose()
            }
        },
        sheetState = sheetState,
        containerColor = LocalBasaColors.current.canvas,
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = stringResource(if (isNew) R.string.tasks_new_task else R.string.tasks_edit_task),
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.weight(1f),
            )
            TextButton(
                onClick = {
                    if (changed) discardConfirm = true else onClose()
                },
                enabled = !saving,
            ) {
                Text(stringResource(R.string.tasks_cancel))
            }
            if (saving) {
                CircularProgressIndicator(modifier = Modifier.size(24.dp), strokeWidth = 2.dp)
            } else {
                Button(
                    onClick = { save(result) },
                    enabled = result.title.isNotEmpty() && (isNew || changed),
                ) {
                    Text(stringResource(if (isNew) R.string.tasks_quick_add else R.string.tasks_save))
                }
            }
        }

        OutlinedTextField(
            value = task.title,
            onValueChange = { task = task.copy(title = it) },
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.tasks_task)) },
            enabled = !saving,
            minLines = 1,
            maxLines = 5,
        )
        OutlinedTextField(
            value = task.notes,
            onValueChange = { task = task.copy(notes = it) },
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.tasks_notes)) },
            enabled = !saving,
            minLines = 2,
            maxLines = 12,
        )

        HorizontalDivider()
        Text(stringResource(R.string.tasks_due), style = MaterialTheme.typography.labelLarge)
        OutlinedButton(
            onClick = { picking = if (picking == DateSlot.Due) null else DateSlot.Due },
            modifier = Modifier.fillMaxWidth(),
            enabled = !saving,
        ) {
            Text(dueText)
        }
        if (task.due != null) {
            Text(stringResource(R.string.tasks_repeat), style = MaterialTheme.typography.labelLarge)
            Box {
                OutlinedButton(
                    onClick = { repeatMenu = true },
                    modifier = Modifier.fillMaxWidth(),
                    enabled = !saving,
                ) {
                    Text(repeatText)
                }
                DropdownMenu(expanded = repeatMenu, onDismissRequest = { repeatMenu = false }) {
                    for ((value, label) in REPEAT_OPTIONS) {
                        DropdownMenuItem(
                            text = { Text(stringResource(label)) },
                            onClick = {
                                task = task.copy(repeat = value)
                                repeatMenu = false
                            },
                        )
                    }
                }
            }
        }
        if (picking == DateSlot.Due) {
            DatePicker(
                workspace = workspace,
                request = DateRequest(
                    slot = DateSlot.Due,
                    day = task.due,
                    time = task.time,
                    anchorDay = task.due,
                    anchorTime = task.time,
                    reminderMs = task.reminder,
                    zone = zone,
                ),
                onPick = {
                    applyDuePick(it)
                    picking = null
                },
                onCancel = { picking = null },
            )
        }

        Text(stringResource(R.string.tasks_reminder), style = MaterialTheme.typography.labelLarge)
        OutlinedButton(
            onClick = { picking = if (picking == DateSlot.Reminder) null else DateSlot.Reminder },
            modifier = Modifier.fillMaxWidth(),
            enabled = !saving,
        ) {
            Text(reminderText)
        }
        if (task.reminder != null && !remindersEnabled) {
            Text(
                text = stringResource(R.string.tasks_reminder_hint),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (picking == DateSlot.Reminder) {
            if (reminderChoices.isNotEmpty()) {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    for (choice in reminderChoices) {
                        FilterChip(
                            selected = task.reminder == choice.atMs,
                            onClick = {
                                task = task.copy(reminder = choice.atMs)
                                picking = null
                            },
                            label = { Text(reminderChoiceLabel(choice.kind)) },
                            enabled = !saving,
                        )
                    }
                }
            }
            DatePicker(
                workspace = workspace,
                request = DateRequest(
                    slot = DateSlot.Reminder,
                    day = null,
                    time = null,
                    anchorDay = task.due,
                    anchorTime = task.time,
                    reminderMs = task.reminder,
                    zone = zone,
                ),
                onPick = {
                    applyReminderPick(it)
                    picking = null
                },
                onCancel = { picking = null },
            )
        }

        HorizontalDivider()
        Text(stringResource(R.string.tasks_list), style = MaterialTheme.typography.labelLarge)
        Box {
            OutlinedButton(
                onClick = { listMenu = true },
                modifier = Modifier.fillMaxWidth(),
                enabled = !saving,
            ) {
                Text(listLabel)
            }
            DropdownMenu(expanded = listMenu, onDismissRequest = { listMenu = false }) {
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.tasks_inbox)) },
                    onClick = {
                        task = task.copy(list = "")
                        listMenu = false
                    },
                )
                for (name in listNames) {
                    DropdownMenuItem(
                        text = { Text(name) },
                        onClick = {
                            task = task.copy(list = name)
                            listMenu = false
                        },
                    )
                }
            }
        }

        Text(stringResource(R.string.tasks_priority), style = MaterialTheme.typography.labelLarge)
        Box {
            OutlinedButton(
                onClick = { priorityMenu = true },
                modifier = Modifier.fillMaxWidth(),
                enabled = !saving,
            ) {
                Text(stringResource(priorityLabel(task.priority)))
            }
            DropdownMenu(expanded = priorityMenu, onDismissRequest = { priorityMenu = false }) {
                for ((value, label) in PRIORITY_OPTIONS) {
                    DropdownMenuItem(
                        text = { Text(stringResource(label)) },
                        onClick = {
                            task = task.copy(priority = value.toUByte())
                            priorityMenu = false
                        },
                    )
                }
            }
        }

        OutlinedTextField(
            value = tags,
            onValueChange = { tags = it },
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.tasks_tags)) },
            supportingText = { Text(stringResource(R.string.tasks_tags_hint)) },
            singleLine = true,
            enabled = !saving,
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                imeAction = ImeAction.Done,
            ),
        )

        HorizontalDivider()
        Text(stringResource(R.string.tasks_subtasks), style = MaterialTheme.typography.labelLarge)
        for ((index, step) in task.subtasks.withIndex()) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                StepCheck(
                    done = step.done,
                    label = workspace.application.getString(R.string.tasks_step_checkbox, step.title),
                    enabled = !saving,
                ) {
                    val updated = task.subtasks.toMutableList()
                    if (index in updated.indices) {
                        updated[index] = updated[index].copy(done = !updated[index].done)
                        task = task.copy(subtasks = updated)
                    }
                }
                OutlinedTextField(
                    value = step.title,
                    onValueChange = { value ->
                        val updated = task.subtasks.toMutableList()
                        if (index in updated.indices) {
                            updated[index] = updated[index].copy(title = value)
                            task = task.copy(subtasks = updated)
                        }
                    },
                    modifier = Modifier.weight(1f),
                    enabled = !saving,
                    singleLine = true,
                )
                Box {
                    IconButton(
                        onClick = { stepMenu = if (stepMenu == index) null else index },
                        enabled = !saving,
                        modifier = Modifier.semantics {
                            contentDescription = workspace.application.getString(R.string.tasks_more_actions)
                        },
                    ) {
                        Icon(rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_more)), contentDescription = null)
                    }
                    DropdownMenu(expanded = stepMenu == index, onDismissRequest = { stepMenu = null }) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_move_up)) },
                            enabled = index > 0,
                            onClick = {
                                val updated = task.subtasks.toMutableList()
                                val item = updated.removeAt(index)
                                updated.add(index - 1, item)
                                task = task.copy(subtasks = updated)
                                stepMenu = null
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_move_down)) },
                            enabled = index < task.subtasks.lastIndex,
                            onClick = {
                                val updated = task.subtasks.toMutableList()
                                val item = updated.removeAt(index)
                                updated.add(index + 1, item)
                                task = task.copy(subtasks = updated)
                                stepMenu = null
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_remove_step)) },
                            onClick = {
                                val updated = task.subtasks.toMutableList()
                                if (index in updated.indices) updated.removeAt(index)
                                task = task.copy(subtasks = updated)
                                stepMenu = null
                            },
                        )
                    }
                }
            }
        }
        OutlinedTextField(
            value = subtask,
            onValueChange = { subtask = it },
            modifier = Modifier.fillMaxWidth(),
            label = { Text(stringResource(R.string.tasks_add_step)) },
            enabled = !saving,
            singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = {
                val title = subtask.trim()
                if (title.isNotEmpty()) {
                    task = task.copy(subtasks = task.subtasks + FfiSubtask(title, false))
                    subtask = ""
                }
            }),
        )

        HorizontalDivider()
        Text(stringResource(R.string.tasks_pages), style = MaterialTheme.typography.labelLarge)
        for (pageId in task.pages) {
            val page = workspace.page(pageId)
            Row(
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                TextButton(
                    onClick = {
                        if (!changed && !saving) {
                            onClose()
                            navigator.open(pageId)
                        }
                    },
                    enabled = page != null && !changed && !saving,
                    modifier = Modifier.weight(1f),
                ) {
                    Text(page?.title?.ifEmpty { null } ?: stringResource(if (page == null) R.string.tasks_missing_page else R.string.tasks_untitled))
                }
                IconButton(
                    onClick = { task = task.copy(pages = task.pages.filter { it != pageId }) },
                    enabled = !saving,
                    modifier = Modifier.semantics {
                        contentDescription = workspace.application.getString(R.string.tasks_unlink_page, page?.title.orEmpty())
                    },
                ) {
                    Icon(rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_close)), contentDescription = null)
                }
            }
        }
        OutlinedButton(
            onClick = { linking = true },
            modifier = Modifier.fillMaxWidth(),
            enabled = !saving,
        ) {
            Text(stringResource(R.string.tasks_link_page))
        }

        if (!isNew) {
            HorizontalDivider()
            TextButton(
                onClick = { deleteConfirm = true },
                enabled = !saving,
                modifier = Modifier.fillMaxWidth(),
            ) {
                Text(stringResource(R.string.tasks_delete_task), color = MaterialTheme.colorScheme.error)
            }
        }
        Spacer(Modifier.size(8.dp))
        }
    }

    if (linking) {
        PagePicker(
            workspace = workspace,
            title = stringResource(R.string.tasks_link_page),
            excluded = task.pages.toSet(),
            onChoose = { pageId ->
                if (pageId !in task.pages) task = task.copy(pages = task.pages + pageId)
                linking = false
            },
            onDismiss = { linking = false },
        )
    }

    if (discardConfirm) {
        AlertDialog(
            onDismissRequest = { discardConfirm = false },
            title = { Text(stringResource(R.string.tasks_discard_title)) },
            text = { Text(stringResource(R.string.tasks_discard_body)) },
            confirmButton = {
                TextButton(onClick = {
                    discardConfirm = false
                    onClose()
                }) { Text(stringResource(R.string.tasks_discard), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = {
                TextButton(onClick = {
                    discardConfirm = false
                    if (!sheetState.isVisible) scope.launch { runCatching { sheetState.show() } }
                }) { Text(stringResource(R.string.tasks_keep_editing)) }
            },
        )
    }

    if (deleteConfirm) {
        AlertDialog(
            onDismissRequest = { deleteConfirm = false },
            title = { Text(stringResource(R.string.tasks_delete_confirm_title)) },
            text = { Text(stringResource(R.string.tasks_delete_confirm_body, result.title.ifEmpty { stringResource(R.string.tasks_untitled) })) },
            confirmButton = {
                TextButton(
                    onClick = {
                        deleteConfirm = false
                        save(null)
                    },
                    enabled = !saving,
                ) { Text(stringResource(R.string.tasks_delete_task), color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = {
                TextButton(onClick = { deleteConfirm = false }) { Text(stringResource(R.string.tasks_cancel)) }
            },
        )
    }

    failure?.let { message ->
        AlertDialog(
            onDismissRequest = { failure = null },
            title = { Text(stringResource(R.string.tasks_save_failed)) },
            text = { Text(message) },
            confirmButton = {
                TextButton(onClick = { failure = null }) { Text(stringResource(R.string.tasks_close)) }
            },
        )
    }
}

@Composable
private fun StepCheck(done: Boolean, label: String, enabled: Boolean, onToggle: () -> Unit) {
    val colors = MaterialTheme.colorScheme
    Box(
        modifier = Modifier
            .size(48.dp)
            .semantics { contentDescription = label; role = Role.Button }
            .clickable(enabled = enabled, role = Role.Button, onClick = onToggle),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .size(24.dp)
                .clip(CircleShape)
                .then(
                    if (done) Modifier.background(colors.primary)
                    else Modifier.border(1.5.dp, colors.outline, CircleShape),
                ),
            contentAlignment = Alignment.Center,
        ) {
            if (done) {
                Icon(
                    painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_check)),
                    contentDescription = null,
                    tint = colors.onPrimary,
                    modifier = Modifier.size(16.dp),
                )
            }
        }
    }
}

@Composable
private fun reminderChoiceLabel(kind: String): String = stringResource(
    when (kind) {
        "due" -> R.string.tasks_reminder_due
        "before10" -> R.string.tasks_reminder_before10
        "before60" -> R.string.tasks_reminder_before60
        "beforeDay" -> R.string.tasks_reminder_beforeday
        "day9" -> R.string.tasks_reminder_day9
        "previous9" -> R.string.tasks_reminder_previous9
        "in10" -> R.string.tasks_reminder_in10
        "in60" -> R.string.tasks_reminder_in60
        else -> R.string.tasks_reminder_custom
    },
)

private fun priorityLabel(priority: UByte): Int = when (priority.toInt()) {
    1 -> R.string.tasks_priority_low
    2 -> R.string.tasks_priority_medium
    3 -> R.string.tasks_priority_high
    else -> R.string.tasks_priority_none
}

private fun repeatLabel(repeat: String): Int = when (repeat) {
    "daily" -> R.string.tasks_repeat_daily
    "weekly" -> R.string.tasks_repeat_weekly
    "monthly" -> R.string.tasks_repeat_monthly
    "yearly" -> R.string.tasks_repeat_yearly
    else -> R.string.tasks_repeat_never
}

private val PRIORITY_OPTIONS = listOf(
    0 to R.string.tasks_priority_none,
    1 to R.string.tasks_priority_low,
    2 to R.string.tasks_priority_medium,
    3 to R.string.tasks_priority_high,
)

private val REPEAT_OPTIONS = listOf(
    "" to R.string.tasks_repeat_never,
    "daily" to R.string.tasks_repeat_daily,
    "weekly" to R.string.tasks_repeat_weekly,
    "monthly" to R.string.tasks_repeat_monthly,
    "yearly" to R.string.tasks_repeat_yearly,
)

private fun parseMinutes(time: String): Int? {
    val clock = runCatching { LocalTime.parse(time, DateTimeFormatter.ofPattern("HH:mm")) }.getOrNull() ?: return null
    return clock.hour * 60 + clock.minute
}

private fun summarize(app: android.app.Application, day: String?, time: String?, locale: Locale): String {
    if (day == null) return app.getString(R.string.tasks_scope_no_date)
    val date = runCatching { LocalDate.parse(day) }.getOrNull() ?: return day
    val pattern = app.getString(R.string.tasks_date_pattern_full)
    val dayText = date.format(DateTimeFormatter.ofPattern(pattern, locale))
    val clock = time?.let {
        runCatching { LocalTime.parse(it) }.getOrNull()
            ?.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale))
    }
    return if (clock == null) dayText else app.getString(R.string.tasks_due_at_time, dayText, clock)
}

@Composable
fun NewPersonalTask(workspace: Workspace, navigator: Navigator, pageId: String, onClose: () -> Unit) {
    var draft by remember(pageId) { mutableStateOf<FfiTodo?>(null) }
    var failure by remember(pageId) { mutableStateOf<String?>(null) }
    var attempt by remember(pageId) { mutableIntStateOf(0) }

    LaunchedEffect(pageId, attempt) {
        failure = null
        draft = null
        try {
            val base = workspace.taskActions.draft("", null, null, TaskFilter())
            draft = if (pageId.isNotEmpty()) base.copy(pages = listOf(pageId)) else base
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            failure = workspace.message(error)
        }
    }

    val current = draft
    when {
        current != null -> TodoEditor(workspace, navigator, current, true, onClose)
        failure != null -> Column(
            modifier = Modifier.fillMaxWidth().padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(failure.orEmpty(), color = LocalBasaColors.current.secondary)
            Button(onClick = { attempt += 1 }) { Text(stringResource(R.string.tasks_retry)) }
        }
        else -> Column(
            modifier = Modifier.fillMaxWidth().padding(24.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            CircularProgressIndicator()
            Text(stringResource(R.string.tasks_loading))
        }
    }
}
