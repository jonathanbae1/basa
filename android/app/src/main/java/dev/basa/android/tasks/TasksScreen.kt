package dev.basa.android.tasks

import android.Manifest
import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import androidx.compose.animation.core.animate
import androidx.compose.animation.core.spring
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipRect
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.layout
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.LifecycleOwner
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.dates.DatePicker
import dev.basa.android.dates.DateRequest
import dev.basa.android.dates.DateSlot
import dev.basa.android.dates.quickPick
import dev.basa.android.shell.LocalShellInsets
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.underBars
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.glass
import dev.basa.android.ui.surfaceCard
import java.time.Instant
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlin.math.roundToInt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.basa_ffi.FfiPersonalTasks
import uniffi.basa_ffi.FfiQuickDue
import uniffi.basa_ffi.FfiTask
import uniffi.basa_ffi.FfiTodo
import uniffi.basa_ffi.resetTaskClock

private val ISO_DAY: DateTimeFormatter = DateTimeFormatter.ofPattern("uuuu-MM-dd")

/** Where a row's text starts in its card: past the check's 48 dp target, level with the quick-add field's text. */
internal val TextIndent = 52.dp

private sealed interface TaskEntry {
    data class Header(val section: TaskSection) : TaskEntry
    data class Row(val item: TaskItem, val underToday: Boolean) : TaskEntry
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TasksScreen(workspace: Workspace, navigator: Navigator) {
    val context = LocalContext.current
    val locale = LocalConfiguration.current.locales[0] ?: Locale.getDefault()
    val scope = rememberCoroutineScope()
    val prefs = workspace.taskPrefs
    val stateKey = workspace.stateKey

    var order by remember(stateKey) { mutableStateOf(readOrder(prefs, stateKey)) }
    var grouping by remember(stateKey) { mutableStateOf(readGrouping(prefs, stateKey)) }
    var collapsed by remember(stateKey) { mutableStateOf(setOf<String>()) }
    var searching by remember(stateKey) { mutableStateOf(false) }
    var scopeMenu by remember { mutableStateOf(false) }
    var optionsMenu by remember { mutableStateOf(false) }
    var editing by remember { mutableStateOf<Pair<FfiTodo, Boolean>?>(null) }
    var listsOpen by remember { mutableStateOf(false) }
    var pagesOpen by remember { mutableStateOf(false) }
    var scheduling by remember { mutableStateOf<FfiTask?>(null) }
    var deleting by remember { mutableStateOf<FfiTodo?>(null) }
    var clearConfirm by remember { mutableStateOf<TaskItem?>(null) }
    var creating by remember { mutableStateOf(false) }
    var refreshing by remember { mutableStateOf(false) }

    var quick by remember { mutableStateOf("") }
    var quickSaving by remember { mutableStateOf(false) }
    var quickPreview by remember { mutableStateOf<FfiQuickDue?>(null) }
    var quickError by remember { mutableStateOf<String?>(null) }
    var quickElsewhere by remember { mutableStateOf<FfiTodo?>(null) }
    val quickFocus = remember { FocusRequester() }

    var minuteKey by remember { mutableLongStateOf(System.currentTimeMillis() / 60_000) }
    var zoneEpoch by remember { mutableIntStateOf(0) }

    LaunchedEffect(Unit) {
        while (true) {
            val now = System.currentTimeMillis()
            val next = (now / 60_000 + 1) * 60_000 + 50
            delay((next - now).coerceAtLeast(200))
            minuteKey = System.currentTimeMillis() / 60_000
        }
    }

    DisposableEffect(context) {
        val lifecycleOwner = context as? LifecycleOwner
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                minuteKey = System.currentTimeMillis() / 60_000
            }
        }
        lifecycleOwner?.lifecycle?.addObserver(observer)
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(receiverContext: Context?, intent: Intent?) {
                minuteKey = System.currentTimeMillis() / 60_000
                zoneEpoch += 1
                workspace.scope.launch {
                    try {
                        workspace.perform { resetTaskClock() }
                        workspace.refresh()
                        workspace.reloadShared()
                        workspace.reminders.schedule(force = true)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    }
                }
            }
        }
        ContextCompat.registerReceiver(
            context,
            receiver,
            IntentFilter().apply {
                addAction(Intent.ACTION_TIMEZONE_CHANGED)
                addAction(Intent.ACTION_TIME_CHANGED)
            },
            ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        onDispose {
            lifecycleOwner?.lifecycle?.removeObserver(observer)
            runCatching { context.unregisterReceiver(receiver) }
        }
    }

    val today = remember(minuteKey, zoneEpoch) { LocalDate.now().format(ISO_DAY) }

    val rawFilter = navigator.taskFilter
    LaunchedEffect(workspace.personal.lists, rawFilter.scope, rawFilter.list) {
        val resolved = rawFilter.resolved(workspace.personal.lists)
        if (resolved != rawFilter) navigator.taskFilter = resolved
    }
    val filter = rawFilter.resolved(workspace.personal.lists)

    LaunchedEffect(navigator.revealPersonal, workspace.personal.tasks, workspace.personalReady) {
        val id = navigator.revealPersonal ?: return@LaunchedEffect
        val task = workspace.personal.tasks.firstOrNull { it.id == id }
        if (task != null) {
            editing = task to false
            navigator.consumePersonal(id)
        } else if (workspace.personalReady) {
            navigator.consumePersonal(id)
        }
    }

    val personalFailure = workspace.personalFailure
    val pageFailure = workspace.tasksFailure
    val pageItems = remember(workspace.tasks) {
        workspace.tasks
            .sortedWith(compareBy<FfiTask>({ it.due ?: "\uFFFF" }, { it.remindAt ?: "\uFFFF" }))
            .map { TaskItem.Page(it) }
    }
    val ownItems = remember(workspace.personal.tasks, personalFailure) {
        if (personalFailure == null) workspace.personal.tasks.map { TaskItem.Own(it) } else emptyList()
    }
    val allItems = remember(ownItems, pageItems) { ownItems + pageItems }
    val arranged = remember(allItems, filter, today, order) {
        arrange(allItems.filter { filter.includes(it, today) }, order)
    }
    val grouped = remember(arranged, grouping, order, filter.scope, today) {
        sections(arranged, grouping, order, filter.scope, today)
    }
    val tags = remember(allItems, filter.tag) {
        val all = allItems.flatMap { it.tags } + listOfNotNull(filter.tag)
        all.map { it to it.lowercase(Locale.ROOT) }
            .distinctBy { it.second }
            .sortedBy { it.second }
            .map { it.first }
    }

    val quickAllowed = filter.scope != TaskScope.Completed && personalFailure == null && workspace.personalReady

    LaunchedEffect(quick, minuteKey) {
        if (quick.isBlank()) {
            quickPreview = null
            return@LaunchedEffect
        }
        quickPreview = try {
            quickPick(workspace, quick, System.currentTimeMillis())
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
            null
        }
    }

    fun persist(key: String, value: String) {
        workspace.scope.launch {
            val ok = withContext(Dispatchers.IO) { prefs.edit().putString(key, value).commit() }
            if (!ok) {
                workspace.report(IllegalStateException(workspace.application.getString(R.string.foundation_save_confirm)))
            }
        }
    }

    fun addQuick() {
        if (quickSaving) return
        val text = quick.trim()
        if (text.isEmpty()) return
        quickSaving = true
        quickError = null
        scope.launch {
            try {
                val parsed = quickPick(workspace, text, System.currentTimeMillis())
                if (parsed != null && parsed.title.isEmpty()) {
                    quickPreview = parsed
                    return@launch
                }
                val draft = workspace.taskActions.draft(parsed?.title ?: text, parsed?.due, parsed?.time, filter)
                workspace.storePersonal(
                    FfiPersonalTasks(emptyList(), emptyList()),
                    FfiPersonalTasks(listOf(draft), emptyList()),
                )
                workspace.application.emitFeedback(Feedback.Success)
                quick = ""
                quickError = null
                quickElsewhere = if (filter.includes(TaskItem.Own(draft), today)) null else draft
                runCatching { quickFocus.requestFocus() }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.application.emitFeedback(Feedback.Error)
                quickError = workspace.message(error)
                workspace.report(error)
            } finally {
                quickSaving = false
            }
        }
    }

    fun openItem(item: TaskItem) {
        when (item) {
            is TaskItem.Page -> navigator.openTask(item.task.pageId, item.task.index)
            is TaskItem.Own -> editing = item.task to false
        }
    }

    fun hasLosses(item: TaskItem): Boolean = when (item) {
        is TaskItem.Own -> item.task.time != null || item.task.repeat.isNotEmpty() || item.task.reminder != null
        is TaskItem.Page -> item.task.remindAt != null
    }

    fun applyClear(item: TaskItem) {
        scope.launch { workspace.taskActions.move(item, null, null) }
    }

    fun scheduleDay(item: TaskItem, day: String?) {
        if (day == null) {
            if (hasLosses(item)) clearConfirm = item else applyClear(item)
            return
        }
        scope.launch {
            when (item) {
                is TaskItem.Page -> workspace.taskActions.move(item, day, item.task.remindAt)
                is TaskItem.Own -> workspace.taskActions.move(item, day, null)
            }
        }
    }

    val visibleOwn = remember(arranged) { arranged.filterIsInstance<TaskItem.Own>() }

    fun moveVisible(item: TaskItem.Own, delta: Int) {
        val index = visibleOwn.indexOfFirst { it.task.id == item.task.id }
        if (index < 0) return
        val target = index + delta
        if (target !in visibleOwn.indices) return
        val (before, after) = moveOwnSlots(visibleOwn.map { it.task }, index, target) ?: return
        scope.launch {
            try {
                workspace.storePersonal(
                    FfiPersonalTasks(before, emptyList()),
                    FfiPersonalTasks(after, emptyList()),
                )
                workspace.application.emitFeedback(Feedback.Success)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    fun createTask() {
        if (creating) return
        creating = true
        scope.launch {
            try {
                val draft = workspace.taskActions.draft("", null, null, filter)
                editing = draft to true
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            } finally {
                creating = false
            }
        }
    }

    fun refresh() {
        if (refreshing) return
        refreshing = true
        scope.launch {
            try {
                workspace.sync.synchronize()
                workspace.refresh()
                workspace.reloadShared()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            } finally {
                refreshing = false
            }
        }
    }

    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier
            .fillMaxSize()
            .canvasBackground()
            .padding(top = LocalShellInsets.current.calculateTopPadding()),
    ) {
        Row(
            // Less what lies inside the text button before its text, and inside the last target after the "+"
            // glyph (16 dp), so both sit on the edges of the cards below.
            modifier = Modifier
                .fillMaxWidth()
                .padding(start = Space.screen - Space.inline, end = Space.screen - Space.card),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(Modifier.weight(1f)) {
                TextButton(
                    onClick = { scopeMenu = true },
                    contentPadding = PaddingValues(horizontal = Space.inline),
                    modifier = Modifier.semantics {
                        contentDescription = workspace.application.getString(R.string.tasks_show)
                    },
                ) {
                    Text(
                        text = scopeTitle(filter, workspace.application),
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.ink,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.tasks_ic_chevron_down),
                        contentDescription = null,
                        tint = colors.secondary,
                        modifier = Modifier.size(18.dp),
                    )
                }
                BasaDropdownMenu(expanded = scopeMenu, onDismissRequest = { scopeMenu = false }) {
                    for (option in DATE_SCOPES) {
                        DropdownMenuItem(
                            text = { Text(scopeLabel(option, workspace.application)) },
                            onClick = {
                                navigator.taskFilter = filter.copy(scope = option, list = null)
                                scopeMenu = false
                            },
                        )
                    }
                    HorizontalDivider()
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.tasks_scope_inbox)) },
                        onClick = {
                            navigator.taskFilter = filter.copy(scope = TaskScope.Inbox, list = null)
                            scopeMenu = false
                        },
                    )
                    for (list in workspace.personal.lists) {
                        DropdownMenuItem(
                            text = { Text(list) },
                            onClick = {
                                navigator.taskFilter = filter.copy(scope = TaskScope.List, list = list)
                                scopeMenu = false
                            },
                        )
                    }
                    HorizontalDivider()
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.tasks_edit_lists)) },
                        onClick = {
                            scopeMenu = false
                            listsOpen = true
                        },
                    )
                }
            }
            val hasQuery = filter.query.isNotEmpty()
            IconButton(
                onClick = {
                    if (searching || hasQuery) {
                        searching = false
                        navigator.taskFilter = filter.copy(query = "")
                    } else {
                        searching = true
                    }
                },
                modifier = Modifier.semantics {
                    contentDescription = workspace.application.getString(
                        if (searching || hasQuery) R.string.tasks_close_search else R.string.tasks_search,
                    )
                },
            ) {
                Icon(
                    painter = rememberVectorPainter(
                        ImageVector.vectorResource(if (searching || hasQuery) R.drawable.foundation_ic_close else R.drawable.foundation_ic_search),
                    ),
                    contentDescription = null,
                    tint = colors.ink,
                )
            }
            Box {
                IconButton(
                    onClick = { optionsMenu = true },
                    modifier = Modifier.semantics {
                        contentDescription = workspace.application.getString(R.string.tasks_options)
                    },
                ) {
                    Icon(
                        painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_more)),
                        contentDescription = null,
                        tint = colors.ink,
                    )
                }
                BasaDropdownMenu(expanded = optionsMenu, onDismissRequest = { optionsMenu = false }) {
                    Text(
                        text = stringResource(R.string.tasks_sort_by),
                        style = MaterialTheme.typography.labelMedium,
                        modifier = Modifier.padding(horizontal = Space.inline, vertical = Space.heading),
                    )
                    for (option in TaskOrder.entries) {
                        DropdownMenuItem(
                            text = {
                                Text(
                                    text = stringResource(orderLabel(option)),
                                    color = if (order == option) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
                                )
                            },
                            onClick = {
                                order = option
                                persist("order.$stateKey", option.name)
                                optionsMenu = false
                            },
                        )
                    }
                    HorizontalDivider()
                    Text(
                        text = stringResource(R.string.tasks_group_by),
                        style = MaterialTheme.typography.labelMedium,
                        modifier = Modifier.padding(horizontal = Space.inline, vertical = Space.heading),
                    )
                    for (option in TaskGrouping.entries) {
                        DropdownMenuItem(
                            text = {
                                Text(
                                    text = stringResource(groupLabel(option)),
                                    color = if (grouping == option) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
                                )
                            },
                            onClick = {
                                grouping = option
                                persist("group.$stateKey", option.name)
                                optionsMenu = false
                            },
                        )
                    }
                    if (tags.isNotEmpty()) {
                        HorizontalDivider()
                        Text(
                            text = stringResource(R.string.tasks_filter_tag),
                            style = MaterialTheme.typography.labelMedium,
                            modifier = Modifier.padding(horizontal = Space.inline, vertical = Space.heading),
                        )
                        DropdownMenuItem(
                            text = {
                                Text(
                                    stringResource(R.string.tasks_all_tags),
                                    color = if (filter.tag == null) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
                                )
                            },
                            onClick = {
                                navigator.taskFilter = filter.copy(tag = null)
                                optionsMenu = false
                            },
                        )
                        for (tag in tags) {
                            DropdownMenuItem(
                                text = {
                                    Text(
                                        text = stringResource(R.string.tasks_tag_label, tag),
                                        color = if (filter.tag == tag) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurface,
                                    )
                                },
                                onClick = {
                                    navigator.taskFilter = filter.copy(tag = tag)
                                    optionsMenu = false
                                },
                            )
                        }
                    }
                    HorizontalDivider()
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.tasks_choose_pages)) },
                        onClick = {
                            optionsMenu = false
                            pagesOpen = true
                        },
                    )
                    if (filter != TaskFilter()) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_reset)) },
                            onClick = {
                                searching = false
                                navigator.taskFilter = TaskFilter()
                                optionsMenu = false
                            },
                        )
                    }
                }
            }
            IconButton(
                onClick = { createTask() },
                enabled = !creating && workspace.personalReady && personalFailure == null,
                modifier = Modifier.semantics {
                    contentDescription = workspace.application.getString(R.string.tasks_new_task)
                },
            ) {
                Icon(
                    painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_add)),
                    contentDescription = null,
                    tint = colors.ink,
                )
            }
        }

        if (searching || filter.query.isNotEmpty()) {
            // Inside the content the bars sample: glass that sampled it back would draw itself.
            CompositionLocalProvider(LocalGlassBackdrop provides null) {
                GlassSearchField(
                    value = filter.query,
                    onValueChange = { navigator.taskFilter = filter.copy(query = it) },
                    placeholder = stringResource(R.string.tasks_search),
                    modifier = Modifier.padding(start = Space.screen, end = Space.screen, bottom = Space.group),
                    clearLabel = stringResource(R.string.tasks_search_clear),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                )
            }
        }

        val loadingPersonal = !workspace.personalReady && personalFailure == null
        if (loadingPersonal && pageItems.isEmpty()) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(bottom = LocalShellInsets.current.calculateBottomPadding()),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(Space.group, Alignment.CenterVertically),
            ) {
                CircularProgressIndicator()
                Text(stringResource(R.string.tasks_loading), color = colors.secondary)
            }
        } else {
            PullToRefreshBox(
                isRefreshing = refreshing,
                onRefresh = { refresh() },
                modifier = Modifier.fillMaxSize(),
            ) {
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = underBars(
                        PaddingValues(start = Space.screen, end = Space.screen, bottom = Space.end),
                        top = false,
                    ),
                ) {
                    personalFailure?.let { message ->
                        item(key = "personal-failure") {
                            TaskFailure(
                                title = stringResource(R.string.tasks_personal_failed),
                                message = message,
                                onRetry = { scope.launch { workspace.reloadShared() } },
                            )
                        }
                    }
                    pageFailure?.let { message ->
                        item(key = "page-failure") {
                            TaskFailure(
                                title = stringResource(R.string.tasks_pages_unavailable),
                                message = message,
                                onRetry = { scope.launch { workspace.refresh() } },
                            )
                        }
                    }

                    if (quickAllowed) {
                        item(key = "quick") {
                            Column(modifier = Modifier.fillMaxWidth()) {
                                BasaTextField(
                                    value = quick,
                                    onValueChange = {
                                        quick = it
                                        quickError = null
                                    },
                                    modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).focusRequester(quickFocus),
                                    placeholder = { Text(stringResource(R.string.tasks_quick_hint)) },
                                    leadingIcon = {
                                        Icon(
                                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_add),
                                            contentDescription = null,
                                            tint = colors.secondary,
                                            modifier = Modifier.size(20.dp),
                                        )
                                    },
                                    trailingIcon = if (quick.isNotBlank()) {
                                        {
                                            IconButton(
                                                onClick = { addQuick() },
                                                enabled = !quickSaving,
                                            ) {
                                                Icon(
                                                    painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_check)),
                                                    contentDescription = stringResource(R.string.tasks_quick_add),
                                                    tint = colors.accent,
                                                )
                                            }
                                        }
                                    } else null,
                                    singleLine = true,
                                    enabled = !quickSaving,
                                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                                    keyboardActions = KeyboardActions(onDone = { addQuick() }),
                                )
                                val preview = quickPreview
                                when {
                                    quickError != null -> Text(
                                        text = quickError.orEmpty(),
                                        color = colors.danger,
                                        style = MaterialTheme.typography.bodySmall,
                                        modifier = Modifier.padding(start = TextIndent, top = Space.heading),
                                    )
                                    quick.isNotBlank() && preview != null -> {
                                        val day = relativeDay(workspace.application, preview.due, today, locale)
                                        val time = preview.time?.let { displayTime(it, locale) }
                                        val whenText = listOfNotNull(day, time).joinToString(" ")
                                        Text(
                                            text = if (preview.title.isEmpty()) {
                                                workspace.application.getString(R.string.tasks_quick_named, workspace.application.getString(R.string.tasks_quick_date_only), whenText)
                                            } else {
                                                whenText
                                            },
                                            color = colors.secondary,
                                            style = MaterialTheme.typography.bodySmall,
                                            modifier = Modifier.padding(start = TextIndent, top = Space.heading),
                                        )
                                    }
                                    quick.isBlank() && quickElsewhere != null -> {
                                        val task = quickElsewhere!!
                                        val destination = task.due?.let { relativeDay(workspace.application, it, today, locale) }
                                            ?: if (task.list.isEmpty()) {
                                                workspace.application.getString(R.string.tasks_inbox)
                                            } else {
                                                task.list
                                            }
                                        Row(
                                            modifier = Modifier.padding(start = TextIndent),
                                            verticalAlignment = Alignment.CenterVertically,
                                        ) {
                                            Text(
                                                text = workspace.application.getString(R.string.tasks_added_to, destination),
                                                color = colors.secondary,
                                                style = MaterialTheme.typography.bodySmall,
                                                modifier = Modifier.weight(1f),
                                            )
                                            TextButton(onClick = {
                                                quickElsewhere = null
                                                editing = task to false
                                            }) {
                                                Text(stringResource(R.string.tasks_show_destination))
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if (arranged.isEmpty() && !loadingPersonal && personalFailure == null && pageFailure == null) {
                        item(key = "empty") {
                            EmptyTasks(
                                workspace = workspace,
                                filter = filter,
                                none = allItems.isEmpty(),
                                onShowAll = {
                                    searching = false
                                    navigator.taskFilter = TaskFilter()
                                },
                            )
                        }
                    }

                    for (section in grouped) {
                        val isCollapsed = section.collapsible && section.key in collapsed
                        if (section.kind != SectionKind.Flat) {
                            item(key = "h:${section.key}") {
                                SectionHeader(
                                    workspace = workspace,
                                    section = section,
                                    collapsed = isCollapsed,
                                    onToggle = {
                                        collapsed = if (section.key in collapsed) collapsed - section.key else collapsed + section.key
                                    },
                                )
                            }
                        } else {
                            item(key = "h:${section.key}") { Spacer(Modifier.height(Space.group)) }
                        }
                        if (!isCollapsed) {
                            itemsIndexed(section.items, key = { _, item -> item.id }) { index, item ->
                                val own = item as? TaskItem.Own
                                val ownIndex = own?.let { o -> visibleOwn.indexOfFirst { it.task.id == o.task.id } } ?: -1
                                val manual = order == TaskOrder.Manual && filter.query.isEmpty()
                                TaskRow(
                                    workspace = workspace,
                                    item = item,
                                    first = index == 0,
                                    last = index == section.items.lastIndex,
                                    today = today,
                                    underToday = section.kind == SectionKind.DueToday,
                                    locale = locale,
                                    manual = manual && own != null,
                                    canMoveUp = ownIndex > 0,
                                    canMoveDown = ownIndex >= 0 && ownIndex < visibleOwn.lastIndex,
                                    onOpen = { openItem(item) },
                                    onToggle = { scope.launch { workspace.taskActions.toggle(item) } },
                                    onSchedule = {
                                        when (item) {
                                            is TaskItem.Page -> scheduling = item.task
                                            is TaskItem.Own -> editing = item.task to false
                                        }
                                    },
                                    onScheduleDay = { day -> scheduleDay(item, day) },
                                    onMoveList = { list ->
                                        if (item is TaskItem.Own) {
                                            scope.launch { workspace.taskActions.moveToList(item.task, list) }
                                        }
                                    },
                                    onMoveUp = { own?.let { moveVisible(it, -1) } },
                                    onMoveDown = { own?.let { moveVisible(it, 1) } },
                                    onDelete = { if (item is TaskItem.Own) deleting = item.task },
                                    lists = workspace.personal.lists,
                                    tomorrow = LocalDate.now().plusDays(1).format(ISO_DAY),
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    editing?.let { (todo, isNew) ->
        TodoEditor(workspace, navigator, todo, isNew, onClose = { editing = null })
    }
    if (listsOpen) {
        TaskLists(workspace, onClose = { listsOpen = false })
    }
    if (pagesOpen) {
        TaskPages(workspace, onClose = { pagesOpen = false })
    }

    scheduling?.let { task ->
        BasaSheet(onClose = { scheduling = null }) { close ->
            DatePicker(
                workspace = workspace,
                request = DateRequest(
                    slot = DateSlot.PageDue,
                    day = task.due,
                    time = task.remindAt,
                    anchorDay = task.due,
                    anchorTime = task.remindAt,
                    reminderMs = null,
                    zone = ZoneId.systemDefault(),
                ),
                onPick = { pick ->
                    scheduling = null
                    scope.launch {
                        workspace.taskActions.move(TaskItem.Page(task), pick.day, pick.time)
                    }
                },
                onCancel = close,
                header = true,
                note = if (workspace.reminders.enabled) null else stringResource(R.string.tasks_reminder_hint),
            )
        }
    }

    deleting?.let { task ->
        AlertDialog(
            onDismissRequest = { deleting = null },
            title = { Text(stringResource(R.string.tasks_delete_confirm_title)) },
            text = {
                Text(
                    stringResource(
                        R.string.tasks_delete_confirm_body,
                        task.title.ifEmpty { stringResource(R.string.tasks_untitled) },
                    ),
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    deleting = null
                    scope.launch { workspace.taskActions.deleteTodo(task) }
                }) {
                    Text(stringResource(R.string.tasks_delete_task), color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { deleting = null }) {
                    Text(stringResource(R.string.tasks_cancel))
                }
            },
        )
    }

    clearConfirm?.let { item ->
        val name = item.rawName.ifEmpty { stringResource(R.string.tasks_untitled) }
        AlertDialog(
            onDismissRequest = { clearConfirm = null },
            title = { Text(stringResource(R.string.tasks_clear_date_confirm_title)) },
            text = { Text(stringResource(R.string.tasks_clear_date_confirm_body, name)) },
            confirmButton = {
                TextButton(onClick = {
                    clearConfirm = null
                    applyClear(item)
                }) {
                    Text(stringResource(R.string.tasks_clear_date_confirm), color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { clearConfirm = null }) {
                    Text(stringResource(R.string.tasks_cancel))
                }
            },
        )
    }

}

@Composable
private fun SectionHeader(
    workspace: Workspace,
    section: TaskSection,
    collapsed: Boolean,
    onToggle: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val title = sectionTitle(section, workspace.application)
    val text = workspace.application.getString(R.string.tasks_section_count, title, section.items.size)
    // The text sits low in the 48 dp target, so the room above it is part of the gap above the heading.
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(top = Space.group)
            .then(if (section.collapsible) Modifier.clickable(onClick = onToggle) else Modifier)
            .heightIn(min = 48.dp)
            .padding(bottom = Space.heading),
        verticalAlignment = Alignment.Bottom,
    ) {
        Row(
            horizontalArrangement = Arrangement.spacedBy(Space.line),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = text,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = if (section.kind == SectionKind.DueOverdue) colors.danger else colors.ink,
                modifier = Modifier.weight(1f, fill = false).semantics { heading() },
            )
            if (section.collapsible) {
                Icon(
                    imageVector = ImageVector.vectorResource(
                        if (collapsed) R.drawable.library_ic_chevron_right else R.drawable.tasks_ic_chevron_down,
                    ),
                    contentDescription = null,
                    tint = colors.secondary,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
    }
}

@Composable
private fun TaskFailure(title: String, message: String, onRetry: () -> Unit) {
    val colors = LocalBasaColors.current
    Column(
        // The retry button's own target supplies the room under it.
        modifier = Modifier
            .fillMaxWidth()
            .padding(bottom = Space.group)
            .surfaceCard()
            .padding(start = Space.card, top = Space.card, end = Space.card, bottom = Space.line),
        verticalArrangement = Arrangement.spacedBy(Space.line),
    ) {
        Text(text = title, style = MaterialTheme.typography.bodyLarge, color = colors.danger)
        Text(text = message, style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
        TextButton(onClick = onRetry, contentPadding = PaddingValues()) { Text(stringResource(R.string.tasks_retry)) }
    }
}

@Composable
private fun EmptyTasks(
    workspace: Workspace,
    filter: TaskFilter,
    none: Boolean,
    onShowAll: () -> Unit,
) {
    Column(
        modifier = Modifier.fillMaxWidth().padding(vertical = Space.section),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.heading),
    ) {
        if (none) {
            Text(
                text = stringResource(R.string.tasks_empty),
                style = MaterialTheme.typography.titleMedium,
            )
            Text(
                text = stringResource(R.string.tasks_empty_hint),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            TextButton(onClick = { workspace.today() }) {
                Text(stringResource(R.string.tasks_open_today))
            }
        } else {
            val message = when {
                filter.query.isNotEmpty() -> R.string.tasks_empty_query
                filter.tag != null -> R.string.tasks_empty_tag
                filter.scope == TaskScope.Completed -> R.string.tasks_empty_completed
                filter.scope == TaskScope.Today -> R.string.tasks_empty_today
                filter.scope == TaskScope.Open -> R.string.tasks_empty_open
                else -> R.string.tasks_empty_here
            }
            Text(
                text = stringResource(message),
                style = MaterialTheme.typography.titleMedium,
            )
            if (filter != TaskFilter()) {
                TextButton(onClick = onShowAll) {
                    Text(stringResource(R.string.tasks_show_all_open))
                }
            }
        }
    }
}

@Composable
fun TaskCheck(workspace: Workspace, item: TaskItem) {
    val scope = rememberCoroutineScope()
    val app = workspace.application
    val colors = LocalBasaColors.current
    val scheme = MaterialTheme.colorScheme
    val busy = workspace.taskActions.busyKey == item.id
    val locked = workspace.taskActions.busyKey != null
    val name = item.rawName.ifEmpty { app.getString(R.string.tasks_untitled) }
    val label = app.getString(if (item.done) R.string.tasks_reopen_task else R.string.tasks_complete_task, name)
    val priority = item.priority
    Box(
        modifier = Modifier
            .size(48.dp)
            .semantics { contentDescription = label; role = Role.Button }
            .clickable(enabled = !locked, role = Role.Button) {
                scope.launch { workspace.taskActions.toggle(item) }
            },
        contentAlignment = Alignment.Center,
    ) {
        if (busy) {
            CircularProgressIndicator(modifier = Modifier.size(22.dp), strokeWidth = 2.dp)
        } else {
            val ringColor = when (priority) {
                3 -> colors.danger
                2 -> colors.warning
                1 -> colors.graphSlate
                else -> colors.muted
            }
            Box(
                modifier = Modifier
                    .size(22.dp)
                    .clip(CircleShape)
                    .then(
                        if (item.done) Modifier.background(scheme.primary)
                        else Modifier.border(1.75.dp, ringColor, CircleShape),
                    ),
                contentAlignment = Alignment.Center,
            ) {
                if (item.done) {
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
}

@Composable
fun TaskNotice(workspace: Workspace) {
    val completion = workspace.taskActions.lastCompletion ?: return
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    LaunchedEffect(completion.token) {
        val accessible = (context.getSystemService(Context.ACCESSIBILITY_SERVICE) as? android.view.accessibility.AccessibilityManager)
            ?.let { it.isEnabled && it.isTouchExplorationEnabled } == true
        delay(if (accessible) 20_000L else 8_000L)
        workspace.taskActions.dismissCompletion(completion.token)
    }
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = Space.screen, vertical = Space.heading)
            .glass(radius = 24.dp)
            .heightIn(min = 48.dp)
            .padding(start = Space.card, end = Space.card - Space.inline),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = completion.message,
            color = colors.ink,
            modifier = Modifier.weight(1f).semantics { liveRegion = LiveRegionMode.Polite },
        )
        TextButton(
            onClick = { scope.launch { workspace.taskActions.undo() } },
            enabled = workspace.taskActions.busyKey == null,
        ) {
            Text(stringResource(R.string.tasks_undo))
        }
    }
}

@Composable
private fun TaskRow(
    workspace: Workspace,
    item: TaskItem,
    first: Boolean,
    last: Boolean,
    today: String,
    underToday: Boolean,
    locale: Locale,
    manual: Boolean,
    canMoveUp: Boolean,
    canMoveDown: Boolean,
    onOpen: () -> Unit,
    onToggle: () -> Unit,
    onSchedule: () -> Unit,
    onScheduleDay: (String?) -> Unit,
    onMoveList: (String) -> Unit,
    onMoveUp: () -> Unit,
    onMoveDown: () -> Unit,
    onDelete: () -> Unit,
    lists: List<String>,
    tomorrow: String,
) {
    val app = workspace.application
    val colors = LocalBasaColors.current
    val density = androidx.compose.ui.platform.LocalDensity.current
    val configuration = LocalConfiguration.current
    // Large type on a narrow screen leaves the details no room beside "Schedule", which then goes under them.
    val stackSchedule = configuration.fontScale > 1.3f && configuration.screenWidthDp < 360
    val leadingPx = with(density) { 96.dp.toPx() }
    val revealPx = with(density) { 150.dp.toPx() }
    var offset by remember(item.id) { mutableFloatStateOf(0f) }
    var menuOpen by remember(item.id) { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    val locked = workspace.taskActions.busyKey != null
    val latestToggle by rememberUpdatedState(onToggle)
    val name = item.rawName.ifEmpty { app.getString(R.string.tasks_untitled) }
    val (parts, overdue) = detailParts(app, item, today, underToday, locale)
    val nextWeek = LocalDate.parse(tomorrow, ISO_DAY).plusDays(6).format(ISO_DAY)

    suspend fun settle(target: Float) {
        animate(offset, target, animationSpec = spring()) { value, _ -> offset = value }
    }

    val detail: @Composable (Modifier) -> Unit = { modifier ->
        if (parts.isNotEmpty()) {
            Text(
                text = parts.joinToString(" · "),
                modifier = modifier,
                style = MaterialTheme.typography.bodyMedium,
                color = if (overdue) colors.danger else colors.secondary,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
    val scheduleLink: @Composable () -> Unit = {
        Box(
            modifier = Modifier
                .targetOverLine()
                .clickable(enabled = !locked, role = Role.Button, onClick = onSchedule),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = stringResource(R.string.tasks_schedule),
                style = MaterialTheme.typography.bodyMedium,
                color = if (locked) colors.muted else colors.accent,
                maxLines = 1,
            )
        }
    }

    Box(modifier = Modifier.fillMaxWidth().cardSegment(first, last)) {
        if (offset > 1f) {
            Box(
                modifier = Modifier.matchParentSize().padding(start = Space.card),
                contentAlignment = Alignment.CenterStart,
            ) {
                Icon(
                    painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_check)),
                    contentDescription = null,
                    tint = colors.accent,
                )
            }
        }
        if (offset < -1f) {
            Row(
                modifier = Modifier.matchParentSize().padding(end = Space.card - Space.inline),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                TextButton(
                    onClick = {
                        scope.launch { settle(0f) }
                        onScheduleDay(tomorrow)
                    },
                    enabled = !locked,
                ) {
                    Text(stringResource(R.string.tasks_swipe_tomorrow))
                }
                if (item is TaskItem.Own) {
                    TextButton(
                        onClick = {
                            scope.launch { settle(0f) }
                            onDelete()
                        },
                        enabled = !locked,
                    ) {
                        Text(stringResource(R.string.tasks_delete), color = colors.danger)
                    }
                }
            }
        }
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .offset { IntOffset(offset.roundToInt(), 0) }
                .pointerInput(item.id) {
                    detectHorizontalDragGestures(
                        onDragCancel = {
                            scope.launch { settle(0f) }
                        },
                        onDragEnd = {
                            if (offset > leadingPx) {
                                scope.launch { settle(0f) }
                                latestToggle()
                            } else if (offset < -revealPx * 0.45f) {
                                scope.launch { settle(-revealPx) }
                            } else {
                                scope.launch { settle(0f) }
                            }
                        },
                        onHorizontalDrag = { change, dragAmount ->
                            change.consume()
                            offset = (offset + dragAmount).coerceIn(-revealPx, leadingPx * 2)
                        },
                    )
                }
                .background(colors.card)
                // The check and the menu sit in 48 dp targets; this leaves their glyphs on the card's padding.
                .padding(horizontal = Space.card - Space.inline),
            verticalAlignment = Alignment.Top,
        ) {
            TaskCheck(workspace, item)
            Column(
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = 48.dp)
                    .clickable(onClick = onOpen)
                    .padding(vertical = Space.row),
                verticalArrangement = Arrangement.spacedBy(Space.line, Alignment.CenterVertically),
            ) {
                Text(
                    text = name,
                    style = MaterialTheme.typography.bodyLarge,
                    textDecoration = if (item.done) TextDecoration.LineThrough else null,
                    color = if (item.done) colors.secondary else colors.ink,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
                if (item !is TaskItem.Page) {
                    detail(Modifier)
                } else if (stackSchedule) {
                    detail(Modifier)
                    scheduleLink()
                } else {
                    Row(horizontalArrangement = Arrangement.spacedBy(Space.inline)) {
                        detail(Modifier.weight(1f, fill = false))
                        scheduleLink()
                    }
                }
            }
            Box {
                IconButton(
                    onClick = { menuOpen = true },
                    enabled = !locked,
                    modifier = Modifier.semantics {
                        contentDescription = app.getString(R.string.tasks_more, name)
                    },
                ) {
                    Icon(
                        painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_more)),
                        contentDescription = null,
                        tint = colors.secondary,
                        modifier = Modifier.size(20.dp),
                    )
                }
                BasaDropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                    DropdownMenuItem(
                        text = { Text(stringResource(if (item.done) R.string.tasks_reopen else R.string.tasks_complete)) },
                        onClick = {
                            menuOpen = false
                            onToggle()
                        },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.tasks_date_today)) },
                        onClick = {
                            menuOpen = false
                            onScheduleDay(today)
                        },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.tasks_date_tomorrow)) },
                        onClick = {
                            menuOpen = false
                            onScheduleDay(tomorrow)
                        },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.tasks_in_a_week)) },
                        onClick = {
                            menuOpen = false
                            onScheduleDay(nextWeek)
                        },
                    )
                    if (item.due != null) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_remove_date)) },
                            onClick = {
                                menuOpen = false
                                onScheduleDay(null)
                            },
                        )
                    }
                    if (item is TaskItem.Own && lists.isNotEmpty()) {
                        HorizontalDivider()
                        Text(
                            text = stringResource(R.string.tasks_move_to_list),
                            style = MaterialTheme.typography.labelMedium,
                            modifier = Modifier.padding(horizontal = Space.inline, vertical = Space.heading),
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_inbox)) },
                            enabled = item.task.list.isNotEmpty(),
                            onClick = {
                                menuOpen = false
                                onMoveList("")
                            },
                        )
                        for (list in lists) {
                            DropdownMenuItem(
                                text = { Text(list) },
                                enabled = item.task.list != list,
                                onClick = {
                                    menuOpen = false
                                    onMoveList(list)
                                },
                            )
                        }
                    }
                    if (item is TaskItem.Own && manual) {
                        HorizontalDivider()
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_move_up)) },
                            enabled = canMoveUp,
                            onClick = {
                                menuOpen = false
                                onMoveUp()
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_move_down)) },
                            enabled = canMoveDown,
                            onClick = {
                                menuOpen = false
                                onMoveDown()
                            },
                        )
                    }
                    if (item is TaskItem.Own) {
                        HorizontalDivider()
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_delete), color = colors.danger) },
                            onClick = {
                                menuOpen = false
                                onDelete()
                            },
                        )
                    }
                }
            }
        }
        if (!first) {
            HorizontalDivider(
                modifier = Modifier.align(Alignment.TopStart).padding(start = TextIndent),
                thickness = 0.5.dp,
                color = colors.line,
            )
        }
    }
}

/** Gives a one-line control its 48 dp target without the height: the target spills evenly above and below the line. */
private fun Modifier.targetOverLine(): Modifier = layout { measurable, constraints ->
    val line = measurable.minIntrinsicHeight(constraints.maxWidth)
    val placeable = measurable.measure(
        constraints.copy(minHeight = maxOf(line, 48.dp.roundToPx()), maxHeight = Constraints.Infinity),
    )
    layout(placeable.width, line) { placeable.place(0, (line - placeable.height) / 2) }
}

/** One row's share of a card in a lazy list: corners on the first and last row, the card's edge around the whole. */
@Composable
private fun Modifier.cardSegment(first: Boolean, last: Boolean): Modifier {
    val colors = LocalBasaColors.current
    val radius = 18.dp
    val top = if (first) radius else 0.dp
    val bottom = if (last) radius else 0.dp
    val edge = colors.ink.copy(alpha = if (colors.dark) 0.10f else 0.08f)
    return drawWithContent {
        drawContent()
        val line = 0.5.dp.toPx()
        val corner = radius.toPx()
        val from = if (first) line / 2 else -corner
        val to = if (last) size.height - line / 2 else size.height + corner
        clipRect {
            drawRoundRect(
                color = edge,
                topLeft = Offset(line / 2, from),
                size = Size(size.width - line, to - from),
                cornerRadius = CornerRadius(corner),
                style = Stroke(line),
            )
        }
    }
        .clip(RoundedCornerShape(topStart = top, topEnd = top, bottomEnd = bottom, bottomStart = bottom))
        .background(colors.card)
}

private val DATE_SCOPES = listOf(
    TaskScope.Open,
    TaskScope.Today,
    TaskScope.Upcoming,
    TaskScope.Overdue,
    TaskScope.NoDate,
    TaskScope.Completed,
)

private fun scopeLabel(scope: TaskScope, app: Application): String = app.getString(
    when (scope) {
        TaskScope.Open -> R.string.tasks_scope_open
        TaskScope.Today -> R.string.tasks_scope_today
        TaskScope.Upcoming -> R.string.tasks_scope_upcoming
        TaskScope.Overdue -> R.string.tasks_scope_overdue
        TaskScope.NoDate -> R.string.tasks_scope_no_date
        TaskScope.Completed -> R.string.tasks_scope_completed
        TaskScope.Inbox -> R.string.tasks_scope_inbox
        TaskScope.List -> R.string.tasks_scope_inbox
    },
)

private fun scopeTitle(filter: TaskFilter, app: Application): String = when (filter.scope) {
    TaskScope.List -> filter.list ?: app.getString(R.string.tasks_scope_inbox)
    else -> scopeLabel(filter.scope, app)
}

private fun orderLabel(order: TaskOrder): Int = when (order) {
    TaskOrder.Due -> R.string.tasks_sort_due
    TaskOrder.Priority -> R.string.tasks_sort_priority
    TaskOrder.Title -> R.string.tasks_sort_title
    TaskOrder.Manual -> R.string.tasks_sort_manual
}

private fun groupLabel(grouping: TaskGrouping): Int = when (grouping) {
    TaskGrouping.Page -> R.string.tasks_group_page
    TaskGrouping.Tag -> R.string.tasks_group_tag
    TaskGrouping.Due -> R.string.tasks_group_due
    TaskGrouping.None -> R.string.tasks_group_none
}

private fun sectionTitle(section: TaskSection, app: Application): String = when (section.kind) {
    SectionKind.Page -> section.label.ifEmpty { app.getString(R.string.tasks_untitled) }
    SectionKind.List -> section.label.ifEmpty { app.getString(R.string.tasks_inbox) }
    SectionKind.Inbox -> app.getString(R.string.tasks_inbox)
    SectionKind.Tag -> app.getString(R.string.tasks_tag_label, section.label)
    SectionKind.Untagged -> app.getString(R.string.tasks_untagged)
    SectionKind.DueOverdue -> app.getString(R.string.tasks_group_overdue)
    SectionKind.DueToday -> app.getString(R.string.tasks_group_today)
    SectionKind.DueUpcoming -> app.getString(R.string.tasks_group_upcoming)
    SectionKind.DueUndated -> app.getString(R.string.tasks_group_undated)
    SectionKind.Flat -> ""
}

private fun readOrder(prefs: android.content.SharedPreferences, stateKey: String): TaskOrder =
    runCatching { TaskOrder.valueOf(prefs.getString("order.$stateKey", null).orEmpty()) }.getOrDefault(TaskOrder.Due)

private fun readGrouping(prefs: android.content.SharedPreferences, stateKey: String): TaskGrouping =
    runCatching { TaskGrouping.valueOf(prefs.getString("group.$stateKey", null).orEmpty()) }.getOrDefault(TaskGrouping.Page)

private fun relativeDay(app: Application, day: String, today: String, locale: Locale): String {
    return when (day) {
        today -> app.getString(R.string.tasks_due_today)
        LocalDate.parse(today, ISO_DAY).plusDays(1).format(ISO_DAY) -> app.getString(R.string.tasks_due_tomorrow)
        LocalDate.parse(today, ISO_DAY).minusDays(1).format(ISO_DAY) -> app.getString(R.string.tasks_due_yesterday)
        else -> {
            val date = runCatching { LocalDate.parse(day, ISO_DAY) }.getOrNull() ?: return day
            val pattern = app.getString(R.string.tasks_date_pattern_month_day)
            date.format(DateTimeFormatter.ofPattern(pattern, locale))
        }
    }
}

private fun displayTime(time: String, locale: Locale): String {
    val clock = runCatching { LocalTime.parse(time, DateTimeFormatter.ofPattern("HH:mm")) }.getOrNull() ?: return time
    return clock.format(DateTimeFormatter.ofLocalizedTime(FormatStyle.SHORT).withLocale(locale))
}

private fun repeatName(app: Application, repeat: String): String = app.getString(
    when (repeat) {
        "daily" -> R.string.tasks_repeat_daily
        "weekly" -> R.string.tasks_repeat_weekly
        "monthly" -> R.string.tasks_repeat_monthly
        "yearly" -> R.string.tasks_repeat_yearly
        else -> R.string.tasks_repeat_never
    },
)

private fun detailParts(
    app: Application,
    item: TaskItem,
    today: String,
    underToday: Boolean,
    locale: Locale,
): Pair<List<String>, Boolean> {
    val parts = mutableListOf<String>()
    var overdue = false
    val due = item.due
    if (due != null) {
        val relative = if (underToday) null else relativeDay(app, due, today, locale)
        val time = item.time?.let { displayTime(it, locale) }
        val combined = listOfNotNull(relative, time).filter { it.isNotEmpty() }.joinToString(" ")
        if (combined.isNotEmpty()) parts.add(combined)
        overdue = !item.done && due < today
    }
    item.place?.let { parts.add(it) }
    if (item is TaskItem.Own) {
        if (item.task.repeat.isNotEmpty()) parts.add(repeatName(app, item.task.repeat))
        if (item.task.subtasks.isNotEmpty()) {
            val done = item.task.subtasks.count { it.done }
            parts.add(app.getString(R.string.tasks_steps_done, done, item.task.subtasks.size))
        }
        for (tag in item.task.tags) parts.add(app.getString(R.string.tasks_tag_label, tag))
    }
    return parts to overdue
}
