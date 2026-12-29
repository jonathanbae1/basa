package dev.basa.android.tasks

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.dates.DateChip
import dev.basa.android.dates.DatePick
import dev.basa.android.dates.DatePicker
import dev.basa.android.dates.DateRequest
import dev.basa.android.dates.DateSlot
import dev.basa.android.library.PagePicker
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.surfaceCard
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
import uniffi.basa_ffi.FfiPageKind
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiReminderChoice
import uniffi.basa_ffi.FfiSubtask
import uniffi.basa_ffi.FfiTodo
import uniffi.basa_ffi.personalRescheduled
import uniffi.basa_ffi.taskReminderChoices

@OptIn(ExperimentalLayoutApi::class)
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
    var deleteConfirm by remember { mutableStateOf(false) }
    var linking by remember { mutableStateOf(false) }
    var reminderChoices by remember { mutableStateOf<List<FfiReminderChoice>>(emptyList()) }
    var minuteKey by remember { mutableLongStateOf(System.currentTimeMillis() / 60_000) }

    val result = remember(task, tags, subtask) { resolveEditorTask(task, tags, subtask) }
    val changed = result != original
    val remindersEnabled = workspace.reminders.enabled
    val scope = rememberCoroutineScope()

    HoldArrival(navigator, saving || changed)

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

    BasaSheet(
        onClose = onClose,
        locked = saving,
        unsaved = changed,
        discardMessage = stringResource(R.string.tasks_discard_body),
    ) { close ->
        SheetHeader(
            title = stringResource(if (isNew) R.string.tasks_new_task else R.string.tasks_edit_task),
            closeLabel = stringResource(R.string.tasks_cancel),
            onClose = close,
            closeEnabled = !saving,
            confirm = if (saving) null else stringResource(if (isNew) R.string.tasks_quick_add else R.string.tasks_save),
            confirmEnabled = result.title.isNotEmpty() && (isNew || changed),
            onConfirm = { save(result) },
            trailing = { CircularProgressIndicator(modifier = Modifier.size(24.dp), strokeWidth = 2.dp) },
        )
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = Space.screen, end = Space.screen, bottom = Space.end),
            verticalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            FormCard {
                BasaTextField(
                    value = task.title,
                    onValueChange = { task = task.copy(title = it) },
                    modifier = Modifier.fillMaxWidth(),
                    placeholder = { Text(stringResource(R.string.tasks_task)) },
                    enabled = !saving,
                    minLines = 1,
                    maxLines = 5,
                )
                FormDivider()
                BasaTextField(
                    value = task.notes,
                    onValueChange = { task = task.copy(notes = it) },
                    modifier = Modifier.fillMaxWidth(),
                    placeholder = { Text(stringResource(R.string.tasks_notes)) },
                    enabled = !saving,
                    minLines = 2,
                    maxLines = 12,
                )
            }

            Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                FormCard {
                    FormRow(stringResource(R.string.tasks_due), dueText, enabled = !saving) {
                        picking = if (picking == DateSlot.Due) null else DateSlot.Due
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
                    if (task.due != null) {
                        FormDivider()
                        Box {
                            FormRow(stringResource(R.string.tasks_repeat), repeatText, enabled = !saving) { repeatMenu = true }
                            BasaDropdownMenu(expanded = repeatMenu, onDismissRequest = { repeatMenu = false }) {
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
                    FormDivider()
                    FormRow(stringResource(R.string.tasks_reminder), reminderText, enabled = !saving) {
                        picking = if (picking == DateSlot.Reminder) null else DateSlot.Reminder
                    }
                    if (picking == DateSlot.Reminder) {
                        if (reminderChoices.isNotEmpty()) {
                            FlowRow(
                                modifier = Modifier.padding(horizontal = Space.card),
                                horizontalArrangement = Arrangement.spacedBy(Space.heading),
                            ) {
                                for (choice in reminderChoices) {
                                    DateChip(
                                        text = reminderChoiceLabel(choice.kind),
                                        selected = task.reminder == choice.atMs,
                                        enabled = !saving,
                                    ) {
                                        task = task.copy(reminder = choice.atMs)
                                        picking = null
                                    }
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
                }
                if (task.reminder != null && !remindersEnabled) FormFooter(stringResource(R.string.tasks_reminder_hint))
            }

            Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                FormCard {
                    Box {
                        FormRow(stringResource(R.string.tasks_list), listLabel, enabled = !saving) { listMenu = true }
                        BasaDropdownMenu(expanded = listMenu, onDismissRequest = { listMenu = false }) {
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
                    FormDivider()
                    Box {
                        FormRow(
                            stringResource(R.string.tasks_priority),
                            stringResource(priorityLabel(task.priority)),
                            enabled = !saving,
                        ) { priorityMenu = true }
                        BasaDropdownMenu(expanded = priorityMenu, onDismissRequest = { priorityMenu = false }) {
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
                    FormDivider()
                    BasaTextField(
                        value = tags,
                        onValueChange = { tags = it },
                        modifier = Modifier.fillMaxWidth(),
                        placeholder = { Text(stringResource(R.string.tasks_tags)) },
                        singleLine = true,
                        enabled = !saving,
                        keyboardOptions = KeyboardOptions(
                            capitalization = KeyboardCapitalization.None,
                            autoCorrectEnabled = false,
                            imeAction = ImeAction.Done,
                        ),
                    )
                }
                FormFooter(stringResource(R.string.tasks_tags_hint))
            }

            FormSection(stringResource(R.string.tasks_subtasks)) {
                for ((index, step) in task.subtasks.withIndex()) {
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.card - Space.inline),
                        verticalAlignment = Alignment.CenterVertically,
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
                        StepField(
                            value = step.title,
                            onValueChange = { value ->
                                val updated = task.subtasks.toMutableList()
                                if (index in updated.indices) {
                                    updated[index] = updated[index].copy(title = value)
                                    task = task.copy(subtasks = updated)
                                }
                            },
                            enabled = !saving,
                            modifier = Modifier.weight(1f),
                        )
                        Box {
                            IconButton(
                                onClick = { stepMenu = if (stepMenu == index) null else index },
                                enabled = !saving,
                                modifier = Modifier.semantics {
                                    contentDescription = workspace.application.getString(R.string.tasks_more_actions)
                                },
                            ) {
                                Icon(
                                    painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_more)),
                                    contentDescription = null,
                                    tint = LocalBasaColors.current.secondary,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                            BasaDropdownMenu(expanded = stepMenu == index, onDismissRequest = { stepMenu = null }) {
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
                    FormDivider(TextIndent)
                }
                Row(
                    modifier = Modifier.fillMaxWidth().padding(horizontal = Space.card - Space.inline),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) {
                        Icon(
                            painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_add)),
                            contentDescription = null,
                            tint = LocalBasaColors.current.secondary,
                            modifier = Modifier.size(20.dp),
                        )
                    }
                    StepField(
                        value = subtask,
                        onValueChange = { subtask = it },
                        enabled = !saving,
                        modifier = Modifier.weight(1f),
                        placeholder = stringResource(R.string.tasks_add_step),
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                        keyboardActions = KeyboardActions(onDone = {
                            val title = subtask.trim()
                            if (title.isNotEmpty()) {
                                task = task.copy(subtasks = task.subtasks + FfiSubtask(title, false))
                                subtask = ""
                            }
                        }),
                    )
                }
            }

            FormSection(stringResource(R.string.tasks_pages)) {
                val colors = LocalBasaColors.current
                for (pageId in task.pages) {
                    val page = workspace.page(pageId)
                    val opens = page != null && !changed && !saving
                    Row(
                        modifier = Modifier.fillMaxWidth().padding(end = Space.card - Space.inline),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Row(
                            modifier = Modifier
                                .weight(1f)
                                .heightIn(min = 48.dp)
                                .clickable(enabled = opens, role = Role.Button) {
                                    onClose()
                                    navigator.open(pageId)
                                }
                                .padding(horizontal = Space.card, vertical = Space.row),
                            horizontalArrangement = Arrangement.spacedBy(Space.inline),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            PageMark(page?.icon, page?.kind ?: FfiPageKind.PAGE, page?.isFolder == true)
                            Text(
                                text = page?.title?.ifEmpty { null }
                                    ?: stringResource(if (page == null) R.string.tasks_missing_page else R.string.tasks_untitled),
                                style = MaterialTheme.typography.bodyLarge,
                                color = if (opens) colors.ink else colors.secondary,
                            )
                        }
                        IconButton(
                            onClick = { task = task.copy(pages = task.pages.filter { it != pageId }) },
                            enabled = !saving,
                            modifier = Modifier.semantics {
                                contentDescription = workspace.application.getString(R.string.tasks_unlink_page, page?.title.orEmpty())
                            },
                        ) {
                            Icon(
                                painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_close)),
                                contentDescription = null,
                                tint = colors.secondary,
                                modifier = Modifier.size(20.dp),
                            )
                        }
                    }
                    FormDivider(TextIndent)
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 48.dp)
                        .clickable(enabled = !saving, role = Role.Button) { linking = true }
                        .padding(horizontal = Space.card, vertical = Space.row),
                    horizontalArrangement = Arrangement.spacedBy(Space.inline),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(Modifier.size(24.dp), contentAlignment = Alignment.Center) {
                        Icon(
                            painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_add)),
                            contentDescription = null,
                            tint = colors.accent,
                            modifier = Modifier.size(20.dp),
                        )
                    }
                    Text(
                        text = stringResource(R.string.tasks_link_page),
                        style = MaterialTheme.typography.bodyLarge,
                        color = colors.accent,
                    )
                }
            }

            if (!isNew) {
                FormCard {
                    Text(
                        text = stringResource(R.string.tasks_delete_task),
                        style = MaterialTheme.typography.bodyLarge,
                        color = LocalBasaColors.current.danger,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable(enabled = !saving, role = Role.Button) { deleteConfirm = true }
                            .padding(horizontal = Space.card, vertical = Space.row),
                    )
                }
            }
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
internal fun FormCard(content: @Composable ColumnScope.() -> Unit) {
    Column(Modifier.fillMaxWidth().surfaceCard().clip(RoundedCornerShape(18.dp)), content = content)
}

/** A card under its heading. */
@Composable
private fun FormSection(title: String, content: @Composable ColumnScope.() -> Unit) {
    Column(
        // The form's own spacing supplies the rest of the room above a heading.
        modifier = Modifier.padding(top = Space.section - Space.group),
        verticalArrangement = Arrangement.spacedBy(Space.heading),
    ) {
        Text(
            text = title,
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            color = LocalBasaColors.current.ink,
            modifier = Modifier.semantics { heading() },
        )
        FormCard(content)
    }
}

@Composable
internal fun FormFooter(text: String, color: Color = LocalBasaColors.current.secondary) {
    Text(text = text, style = MaterialTheme.typography.bodySmall, color = color)
}

@Composable
internal fun FormDivider(start: Dp = Space.card) {
    HorizontalDivider(
        modifier = Modifier.padding(start = start),
        thickness = 0.5.dp,
        color = LocalBasaColors.current.line,
    )
}

/** Label left, value right; the value drops under the label when both do not fit on one line. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun FormRow(label: String, value: String, enabled: Boolean, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    FlowRow(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .heightIn(min = 48.dp)
            .padding(horizontal = Space.card, vertical = Space.row),
        horizontalArrangement = Arrangement.SpaceBetween,
        verticalArrangement = Arrangement.spacedBy(Space.line),
    ) {
        Text(
            text = label,
            style = MaterialTheme.typography.bodyLarge,
            color = colors.ink,
            modifier = Modifier.padding(end = Space.inline),
        )
        Text(text = value, style = MaterialTheme.typography.bodyLarge, color = colors.secondary)
    }
}

/** A field that is part of its row, so its text starts where the other rows' text does. */
@Composable
private fun StepField(
    value: String,
    onValueChange: (String) -> Unit,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default,
) {
    val colors = LocalBasaColors.current
    BasicTextField(
        value = value,
        onValueChange = onValueChange,
        modifier = modifier,
        enabled = enabled,
        singleLine = true,
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = colors.ink),
        cursorBrush = SolidColor(colors.accent),
        keyboardOptions = keyboardOptions,
        keyboardActions = keyboardActions,
        decorationBox = { field ->
            Box(Modifier.padding(vertical = Space.row)) {
                if (placeholder != null && value.isEmpty()) {
                    Text(text = placeholder, style = MaterialTheme.typography.bodyLarge, color = colors.muted)
                }
                field()
            }
        },
    )
}

@Composable
private fun StepCheck(done: Boolean, label: String, enabled: Boolean, onToggle: () -> Unit) {
    val colors = LocalBasaColors.current
    val scheme = MaterialTheme.colorScheme
    Box(
        modifier = Modifier
            .size(48.dp)
            .semantics { contentDescription = label; role = Role.Button }
            .clickable(enabled = enabled, role = Role.Button, onClick = onToggle),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .size(22.dp)
                .clip(CircleShape)
                .then(
                    if (done) Modifier.background(scheme.primary)
                    else Modifier.border(1.75.dp, colors.muted, CircleShape),
                ),
            contentAlignment = Alignment.Center,
        ) {
            if (done) {
                Icon(
                    painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_check)),
                    contentDescription = null,
                    tint = scheme.onPrimary,
                    modifier = Modifier.size(15.dp),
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
            modifier = Modifier.fillMaxWidth().padding(Space.screen),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            Text(failure.orEmpty(), color = LocalBasaColors.current.secondary)
            Button(onClick = { attempt += 1 }) { Text(stringResource(R.string.tasks_retry)) }
        }
        else -> Column(
            modifier = Modifier.fillMaxWidth().padding(Space.screen),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            CircularProgressIndicator()
            Text(stringResource(R.string.tasks_loading))
        }
    }
}
