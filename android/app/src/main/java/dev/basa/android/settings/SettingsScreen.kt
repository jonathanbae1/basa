package dev.basa.android.settings

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.BuildConfig
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.assistant.AssistantSettings
import dev.basa.android.assistant.assistantServiceNames
import dev.basa.android.calendar.CalendarSourceList
import dev.basa.android.meetings.MeetingSettings
import dev.basa.android.meetings.installedSpeechCount
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.shell.SettingsSection
import dev.basa.android.shell.Sheet
import dev.basa.android.sync.HubProblem
import dev.basa.android.sync.HubState
import dev.basa.android.sync.HubStatus
import dev.basa.android.sync.hubProblemLabel
import dev.basa.android.sync.hubStatusLabel
import dev.basa.android.tasks.TaskReminderSettings
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.BasaIconButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.surfaceCard
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.FormatStyle
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiSyncConflict
import uniffi.basa_ffi.FfiSyncHold
import uniffi.basa_ffi.FfiSyncReport

/** Set while a setup form or connection change must keep the sheet open. */
internal val LocalSettingsDismissLock = staticCompositionLocalOf<androidx.compose.runtime.MutableState<Boolean>?> { null }

@Composable
internal fun LockSheet(locked: Boolean) {
    val lock = LocalSettingsDismissLock.current ?: return
    DisposableEffect(locked) {
        if (locked) lock.value = true
        onDispose { if (locked) lock.value = false }
    }
}

private enum class SettingsPanel { Root, Hub, Setup, Editor, Assistant, Meetings, Calendar, Licenses }

private fun initialPanel(section: SettingsSection): String = when (section) {
    SettingsSection.Root -> SettingsPanel.Root.name
    SettingsSection.Hub -> SettingsPanel.Hub.name
    SettingsSection.Assistant -> SettingsPanel.Assistant.name
    SettingsSection.Meetings -> SettingsPanel.Meetings.name
    SettingsSection.Calendar -> SettingsPanel.Calendar.name
    SettingsSection.Licenses -> SettingsPanel.Licenses.name
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SettingsScreen(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val requested = (navigator.sheet as? Sheet.Settings)?.section ?: SettingsSection.Root
    val state by workspace.sync.state.collectAsState()
    val sheetLock = remember { mutableStateOf(false) }
    var panel by rememberSaveable { mutableStateOf(initialPanel(requested)) }
    var setupEntry by rememberSaveable { mutableStateOf(requested == SettingsSection.Hub) }
    var query by rememberSaveable { mutableStateOf("") }
    var summaryRefresh by remember { mutableIntStateOf(0) }
    var seenRequested by remember { mutableStateOf(requested) }

    LaunchedEffect(requested) {
        if (requested != seenRequested) {
            seenRequested = requested
            panel = initialPanel(requested)
            setupEntry = requested == SettingsSection.Hub
        }
    }

    val sheetState = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { value -> value != SheetValue.Hidden || !sheetLock.value },
    )

    ModalBottomSheet(
        onDismissRequest = { if (!sheetLock.value) navigator.dismiss() },
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        CompositionLocalProvider(LocalSettingsDismissLock provides sheetLock) {
            BackHandler(enabled = panel != SettingsPanel.Root.name && !sheetLock.value) {
                if (panel == SettingsPanel.Hub.name && setupEntry && state.configuration == null) {
                    navigator.dismiss()
                } else {
                    panel = SettingsPanel.Root.name
                    summaryRefresh += 1
                }
            }
            Column(
                modifier = Modifier.fillMaxWidth().fillMaxHeight(0.94f),
            ) {
                when (panel) {
                    SettingsPanel.Root.name -> RootSettings(
                        workspace = workspace,
                        navigator = navigator,
                        state = state,
                        query = query,
                        onQuery = { query = it },
                        sheetLocked = sheetLock.value,
                        summaryRefresh = summaryRefresh,
                        onPanel = { panel = it },
                        listModifier = Modifier.weight(1f),
                    )

                    SettingsPanel.Hub.name -> {
                        val directSetup = setupEntry && state.status != HubStatus.LOADING && state.configuration == null
                        SettingsHeader(
                            title = stringResource(R.string.settings_section_hub),
                            onBack = {
                                if (!sheetLock.value) {
                                    if (setupEntry && state.configuration == null) navigator.dismiss()
                                    else panel = SettingsPanel.Root.name
                                }
                            },
                            backEnabled = !sheetLock.value,
                        )
                        Box(Modifier.fillMaxWidth().weight(1f).padding(horizontal = 16.dp)) {
                            if (state.status == HubStatus.LOADING && state.configuration == null) {
                                LoadingRow()
                            } else if (directSetup) {
                                HubSetup(workspace, onDone = { navigator.dismiss() })
                            } else {
                                HubSettings(workspace)
                            }
                        }
                    }

                    SettingsPanel.Setup.name -> {
                        SettingsHeader(
                            title = stringResource(R.string.settings_section_hub),
                            onBack = { if (!sheetLock.value) panel = SettingsPanel.Root.name },
                            backEnabled = !sheetLock.value,
                        )
                        Box(Modifier.fillMaxWidth().weight(1f).padding(horizontal = 16.dp)) {
                            HubSetup(workspace, onDone = { panel = SettingsPanel.Root.name })
                        }
                    }

                    SettingsPanel.Editor.name -> {
                        SettingsHeader(
                            title = stringResource(R.string.settings_section_editor),
                            onBack = { panel = SettingsPanel.Root.name },
                        )
                        Box(Modifier.fillMaxWidth().weight(1f).padding(horizontal = 16.dp)) {
                            Column(
                                modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 24.dp),
                                verticalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                EditorSettings(workspace)
                            }
                        }
                    }

                    SettingsPanel.Assistant.name -> Box(Modifier.fillMaxWidth().weight(1f)) {
                        AssistantSettings(workspace) {
                            panel = SettingsPanel.Root.name
                            summaryRefresh += 1
                        }
                    }

                    SettingsPanel.Meetings.name -> Box(Modifier.fillMaxWidth().weight(1f)) {
                        MeetingSettings(workspace) {
                            panel = SettingsPanel.Root.name
                            summaryRefresh += 1
                        }
                    }

                    SettingsPanel.Calendar.name -> Box(Modifier.fillMaxWidth().weight(1f)) {
                        CalendarSourceList(workspace) {
                            panel = SettingsPanel.Root.name
                        }
                    }

                    SettingsPanel.Licenses.name -> Box(Modifier.fillMaxWidth().weight(1f)) {
                        LicenseNotices {
                            panel = SettingsPanel.Root.name
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SettingsHeader(
    title: String,
    onBack: (() -> Unit)? = null,
    onDone: (() -> Unit)? = null,
    backEnabled: Boolean = true,
    doneEnabled: Boolean = true,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp).heightIn(min = 56.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (onBack != null) {
            BasaIconButton(
                icon = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                label = stringResource(R.string.foundation_accessibility_back),
                enabled = backEnabled,
                onClick = onBack,
            )
            Spacer(Modifier.width(4.dp))
        }
        Text(
            text = title,
            style = MaterialTheme.typography.titleLarge,
            color = colors.ink,
            modifier = Modifier.weight(1f),
        )
        if (onDone != null) {
            TextButton(onClick = onDone, enabled = doneEnabled) {
                Text(stringResource(R.string.foundation_done))
            }
        }
    }
}

@Composable
private fun LoadingRow() {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        ActivityMark(ActivityKind.Checking, Modifier.size(22.dp))
        Spacer(Modifier.width(10.dp))
        Text(stringResource(R.string.foundation_loading), style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
    }
}

@Composable
private fun RootSettings(
    workspace: Workspace,
    navigator: Navigator,
    state: HubState,
    query: String,
    onQuery: (String) -> Unit,
    sheetLocked: Boolean,
    summaryRefresh: Int,
    onPanel: (String) -> Unit,
    listModifier: Modifier,
) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val look by workspace.deviceSettings.look.collectAsState()
    val conflicts = state.conflicts
    val versionText = remember {
        val name = BuildConfig.VERSION_NAME
        val code = BuildConfig.VERSION_CODE
        if (name == code.toString()) {
            context.getString(R.string.settings_version_short, name)
        } else {
            context.getString(R.string.settings_version_full, name, code)
        }
    }
    val statusLabel = stringResource(hubStatusLabel(state.status))
    val problemLabel = state.problem?.let { stringResource(hubProblemLabel(it)) }
    val hold = state.hold
    val holdText = hold?.let { holdSummary(it, context) }
    val lastSync = state.report?.takeIf { !state.busy && state.status != HubStatus.LOADING && state.status != HubStatus.UPDATING }
        ?.let { context.getString(R.string.sync_last_completed, formatLocalDateTime(it.finishedMs, context)) }
    val model = workspace.assistant.config?.model?.takeIf { it.isNotBlank() }
    var speechLoaded by remember { mutableStateOf<SpeechSummary>(SpeechSummary.Loading) }
    LaunchedEffect(summaryRefresh) {
        speechLoaded = SpeechSummary.Loading
        speechLoaded = try {
            SpeechSummary.Ready(installedSpeechCount(workspace))
        } catch (error: CancellationException) {
            throw error
        } catch (_: Throwable) {
            SpeechSummary.Failed
        }
    }

    val syncWords = listOf(
        context.getString(R.string.settings_section_sync),
        context.getString(R.string.settings_alias_sync),
        context.getString(R.string.settings_sync_now),
        context.getString(R.string.settings_sync_try_again),
        context.getString(R.string.settings_connect_hub),
        context.getString(R.string.settings_reconnect_hub),
        context.getString(R.string.settings_hub_connection),
        statusLabel,
        problemLabel.orEmpty(),
        holdText.orEmpty(),
        lastSync.orEmpty(),
    )
    val conflictWords = listOf(
        context.getString(R.string.settings_section_conflicts),
        context.getString(R.string.settings_alias_conflicts),
        context.getString(R.string.settings_conflict_open_original),
    ) + conflicts.flatMap { listOf(it.path, it.conflictFile.orEmpty()) }
    val assistantWords = listOf(
        context.getString(R.string.settings_assistant),
        context.getString(R.string.settings_alias_assistant),
        context.getString(R.string.settings_assistant_not_set_up),
        context.getString(R.string.settings_section_assistant),
        model.orEmpty(),
    ) + assistantServiceNames()
    val meetingsWords = listOf(
        context.getString(R.string.settings_meetings),
        context.getString(R.string.settings_alias_meetings),
        context.getString(R.string.settings_meetings_no_languages),
        context.getString(R.string.settings_section_assistant),
    )
    val workspaceWords = listOf(
        context.getString(R.string.settings_section_workspace),
        context.getString(R.string.settings_alias_workspace),
        context.getString(R.string.settings_workspace_identity),
        context.getString(R.string.settings_workspace_home),
    )
    val calendarWords = listOf(
        context.getString(R.string.settings_calendars),
        context.getString(R.string.settings_alias_calendar),
    )
    val appearanceWords = listOf(
        context.getString(R.string.settings_section_appearance),
        context.getString(R.string.settings_alias_appearance),
        context.getString(R.string.settings_appearance_mode),
        context.getString(R.string.settings_appearance_system),
        context.getString(R.string.settings_appearance_light),
        context.getString(R.string.settings_appearance_dark),
        context.getString(R.string.settings_theme_section),
        context.getString(R.string.settings_theme_default),
        context.getString(R.string.settings_theme_bundled),
        context.getString(R.string.settings_theme_imported),
        context.getString(R.string.settings_theme_import),
        context.getString(R.string.settings_language),
        context.getString(R.string.settings_language_system),
        context.getString(R.string.settings_language_english),
        context.getString(R.string.settings_language_korean),
    ) + look.themes.map { it.name }
    val editorWords = listOf(
        context.getString(R.string.settings_section_editor),
        context.getString(R.string.settings_alias_editor),
        context.getString(R.string.settings_editor_look),
        context.getString(R.string.settings_editor_typing),
        context.getString(R.string.settings_editor_font),
        context.getString(R.string.settings_font_sans),
        context.getString(R.string.settings_font_serif),
        context.getString(R.string.settings_font_mono),
        context.getString(R.string.settings_editor_accent),
        context.getString(R.string.settings_accent_sage),
        context.getString(R.string.settings_accent_ember),
        context.getString(R.string.settings_accent_ocean),
        context.getString(R.string.settings_accent_aqua),
        context.getString(R.string.settings_accent_violet),
        context.getString(R.string.settings_accent_forest),
        context.getString(R.string.settings_accent_rose),
        context.getString(R.string.settings_accent_amber),
        context.getString(R.string.settings_accent_graphite),
        context.getString(R.string.settings_editor_colorful),
        context.getString(R.string.settings_editor_spelling),
        context.getString(R.string.settings_editor_typography),
        context.getString(R.string.settings_editor_read_only),
    )
    val reminderWords = listOf(context.getString(R.string.settings_alias_reminders))
    val pagesWords = listOf(context.getString(R.string.settings_pages), context.getString(R.string.settings_alias_pages))
    val filesWords = listOf(context.getString(R.string.settings_files), context.getString(R.string.settings_alias_files))
    val trashWords = listOf(context.getString(R.string.settings_trash), context.getString(R.string.settings_alias_trash))
    val noticesWords = listOf(
        context.getString(R.string.settings_notices),
        context.getString(R.string.settings_alias_notices),
    )
    val versionWords = listOf(context.getString(R.string.settings_alias_version), versionText)

    val showSync = matchesSetting(query, syncWords)
    val showConflicts = conflicts.isNotEmpty() && matchesSetting(query, conflictWords)
    val showAssistant = matchesSetting(query, assistantWords)
    val showMeetings = matchesSetting(query, meetingsWords)
    val showWorkspace = matchesSetting(query, workspaceWords)
    val showCalendar = matchesSetting(query, calendarWords)
    val showAppearance = matchesSetting(query, appearanceWords)
    val showEditor = matchesSetting(query, editorWords)
    val showReminders = matchesSetting(query, reminderWords)
    val showPages = matchesSetting(query, pagesWords)
    val showFiles = matchesSetting(query, filesWords)
    val showTrash = matchesSetting(query, trashWords)
    val showNotices = matchesSetting(query, noticesWords)
    val showVersion = matchesSetting(query, versionWords)
    val anyVisible = showSync || showConflicts || showAssistant || showMeetings || showWorkspace || showCalendar ||
        showAppearance || showEditor || showReminders || showPages || showFiles || showTrash || showNotices ||
        showVersion

    SettingsHeader(
        title = stringResource(R.string.settings_title),
        onDone = { navigator.dismiss() },
        doneEnabled = !sheetLocked,
    )

    OutlinedTextField(
        value = query,
        onValueChange = onQuery,
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp),
        singleLine = true,
        placeholder = { Text(stringResource(R.string.settings_search)) },
        leadingIcon = {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_search),
                contentDescription = null,
            )
        },
        trailingIcon = {
            if (query.isNotEmpty()) {
                IconButton(
                    onClick = { onQuery("") },
                    modifier = Modifier.semantics { contentDescription = context.getString(R.string.settings_clear_search) },
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                        contentDescription = null,
                    )
                }
            }
        },
        keyboardOptions = KeyboardOptions(imeAction = androidx.compose.ui.text.input.ImeAction.Search),
    )
    Spacer(Modifier.height(8.dp))

    if (!anyVisible) {
        NoMatches(query)
        return
    }

    LazyColumn(
        modifier = listModifier.fillMaxWidth().padding(horizontal = 16.dp),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(bottom = 24.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (showSync) {
            item(key = "sync") {
                SettingsGroup(
                    title = stringResource(R.string.settings_section_sync),
                    footer = if (state.configuration != null) {
                        stringResource(R.string.settings_over_large_hint)
                    } else {
                        stringResource(R.string.settings_hub_connect_hint)
                    },
                ) {
                    SyncStatus(state)
                    if (state.configuration == null) {
                        SettingsActionRow(
                            title = stringResource(R.string.settings_connect_hub),
                            enabled = !state.busy,
                            onClick = { onPanel(SettingsPanel.Setup.name) },
                        )
                    } else {
                        val badCredential = state.problem == HubProblem.CREDENTIAL ||
                            state.problem == HubProblem.ADDRESS ||
                            state.problem == HubProblem.UNLOCK ||
                            state.problem == HubProblem.CONFIGURATION
                        val showSyncAction = state.connected ||
                            (state.problem != null && !badCredential) ||
                            state.status == HubStatus.PENDING ||
                            state.status == HubStatus.SYNCED ||
                            state.status == HubStatus.ATTENTION ||
                            state.status == HubStatus.HELD ||
                            state.status == HubStatus.OFFLINE ||
                            state.status == HubStatus.METERED
                        if (badCredential || (!state.connected && !showSyncAction)) {
                            SettingsActionRow(
                                title = stringResource(R.string.settings_reconnect_hub),
                                enabled = !state.busy,
                                onClick = { onPanel(SettingsPanel.Hub.name) },
                            )
                        } else if (showSyncAction) {
                            val needsRetry = state.problem != null || state.status == HubStatus.ATTENTION
                            SyncNowRow(
                                workspace = workspace,
                                state = state,
                                label = stringResource(if (needsRetry) R.string.settings_sync_try_again else R.string.settings_sync_now),
                            )
                        }
                        if (!badCredential) {
                            SettingsActionRow(
                                title = stringResource(R.string.settings_hub_connection),
                                enabled = !state.busy,
                                onClick = { onPanel(SettingsPanel.Hub.name) },
                            )
                        }
                    }
                }
            }
        }
        if (showConflicts) {
            item(key = "conflicts") {
                SettingsGroup(
                    title = stringResource(R.string.settings_section_conflicts),
                    footer = stringResource(R.string.settings_conflicts_footer),
                ) {
                    for (conflict in conflicts) {
                        ConflictRow(conflict, workspace, navigator)
                    }
                }
            }
        }
        if (showAssistant || showMeetings) {
            item(key = "assistant") {
                SettingsGroup(
                    title = stringResource(R.string.settings_section_assistant),
                    footer = stringResource(R.string.settings_assistant_footer),
                ) {
                    if (showAssistant) {
                        SettingsActionRow(
                            title = stringResource(R.string.settings_assistant),
                            summary = model ?: stringResource(R.string.settings_assistant_not_set_up),
                            onClick = { onPanel(SettingsPanel.Assistant.name) },
                        )
                    }
                    if (showMeetings) {
                        val summary = when (val loaded = speechLoaded) {
                            SpeechSummary.Loading -> stringResource(R.string.foundation_loading)
                            SpeechSummary.Failed -> stringResource(R.string.settings_summary_failure)
                            is SpeechSummary.Ready -> when (loaded.count) {
                                0 -> stringResource(R.string.settings_meetings_no_languages)
                                else -> androidx.compose.ui.res.pluralStringResource(
                                    R.plurals.settings_meetings_language_count,
                                    loaded.count,
                                    loaded.count,
                                )
                            }
                        }
                        SettingsActionRow(
                            title = stringResource(R.string.settings_meetings),
                            summary = summary,
                            onClick = { onPanel(SettingsPanel.Meetings.name) },
                        )
                    }
                }
            }
        }
        if (showWorkspace || showCalendar) {
            item(key = "workspace") {
                SettingsGroup(
                    title = stringResource(R.string.settings_section_workspace),
                    footer = if (showWorkspace) stringResource(R.string.settings_workspace_shared_footer) else null,
                ) {
                    if (showWorkspace) {
                        SettingsActionRow(
                            title = stringResource(R.string.settings_workspace_identity),
                            onClick = {
                                navigator.dismiss()
                                navigator.show(Sheet.Appearance)
                            },
                        )
                        SettingsActionRow(
                            title = stringResource(R.string.settings_workspace_home),
                            onClick = {
                                navigator.dismiss()
                                navigator.show(Sheet.HomeSections)
                            },
                        )
                    }
                    if (showCalendar) {
                        SettingsActionRow(
                            title = stringResource(R.string.settings_calendars),
                            onClick = { onPanel(SettingsPanel.Calendar.name) },
                        )
                    }
                }
            }
        }
        if (showAppearance || showEditor) {
            item(key = "appearance") {
                SettingsGroup(title = stringResource(R.string.settings_section_appearance)) {
                    if (showAppearance) {
                        AppearanceSettings(workspace)
                    }
                    if (showEditor) {
                        SettingsActionRow(
                            title = stringResource(R.string.settings_section_editor),
                            onClick = { onPanel(SettingsPanel.Editor.name) },
                        )
                    }
                }
            }
        }
        if (showReminders) {
            item(key = "reminders") {
                TaskReminderSettings(workspace)
            }
        }
        if (showPages || showFiles || showTrash) {
            item(key = "contents") {
                SettingsGroup(title = stringResource(R.string.settings_section_contents)) {
                    if (showPages) {
                        SettingsInfoRow(
                            title = stringResource(R.string.settings_pages),
                            value = workspace.pages.size.toString(),
                        )
                    }
                    if (showFiles) {
                        SettingsActionRow(
                            title = stringResource(R.string.settings_files),
                            onClick = {
                                navigator.dismiss()
                                navigator.go(Route.Files)
                            },
                        )
                    }
                    if (showTrash) {
                        SettingsActionRow(
                            title = stringResource(R.string.settings_trash),
                            onClick = {
                                navigator.dismiss()
                                navigator.go(Route.Trash)
                            },
                        )
                    }
                }
            }
        }
        if (showNotices) {
            item(key = "notices") {
                SettingsGroup {
                    SettingsActionRow(
                        title = stringResource(R.string.settings_notices),
                        onClick = { onPanel(SettingsPanel.Licenses.name) },
                    )
                }
            }
        }
        if (showVersion) {
            item(key = "version") {
                Text(
                    text = versionText,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp),
                )
            }
        }
    }
}


@Composable
private fun SyncNowRow(workspace: Workspace, state: HubState, label: String) {
    val scope = rememberCoroutineScope()
    var manualBusy by remember { mutableStateOf(false) }
    var showMetered by remember { mutableStateOf(false) }
    val enabled = !state.busy && !manualBusy

    fun run(allowMetered: Boolean) {
        if (manualBusy) return
        manualBusy = true
        scope.launch {
            try {
                val result = workspace.sync.synchronize(dev.basa.android.sync.Trigger.MANUAL, allowMetered)
                if (!allowMetered && result == dev.basa.android.sync.SyncResult.WAITING &&
                    workspace.sync.state.value.status == HubStatus.METERED
                ) {
                    showMetered = true
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: dev.basa.android.sync.HubFailure) {
                if (!allowMetered && error.problem == dev.basa.android.sync.HubProblem.METERED) {
                    showMetered = true
                } else {
                    workspace.report(error)
                }
            } catch (error: Throwable) {
                workspace.report(error)
            } finally {
                manualBusy = false
            }
        }
    }

    SettingsActionRow(title = label, enabled = enabled, onClick = { run(false) })
    if (showMetered) {
        MeteredConsent(
            sizeBytes = null,
            onConfirm = {
                showMetered = false
                run(true)
            },
            onDismiss = { showMetered = false },
        )
    }
}

@Composable
private fun ConflictRow(conflict: FfiSyncConflict, workspace: Workspace, navigator: Navigator) {
    SettingsActionRow(
        title = conflict.path,
        summary = conflict.conflictFile ?: stringResource(R.string.settings_conflict_open_original),
        onClick = {
            val copy = conflict.conflictFile
            if (copy != null) {
                navigator.dismiss()
                if (copy.endsWith(".md")) navigator.show(Sheet.ConflictCopy(copy)) else navigator.go(Route.Files)
            } else {
                val page = workspace.pages.firstOrNull { it.path == conflict.path }
                navigator.dismiss()
                if (page != null) navigator.open(page.id) else navigator.go(Route.Files)
            }
        },
    )
}

@Composable
private fun NoMatches(query: String) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth().padding(top = 48.dp, start = 24.dp, end = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            text = stringResource(R.string.settings_no_matches, query.trim()),
            style = MaterialTheme.typography.titleMedium,
            color = colors.ink,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(6.dp))
        Text(
            text = stringResource(R.string.settings_no_matches_hint),
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
            textAlign = TextAlign.Center,
        )
    }
}

private sealed interface SpeechSummary {
    data object Loading : SpeechSummary
    data object Failed : SpeechSummary
    data class Ready(val count: Int) : SpeechSummary
}

@Composable
fun SyncStatus(state: HubState) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val busy = state.busy || state.status == HubStatus.UPDATING || state.status == HubStatus.LOADING
    val title = stringResource(hubStatusLabel(state.status))
    val problem = state.problem?.let { stringResource(hubProblemLabel(it)) }
    val hold = state.hold
    val secondary = when {
        problem != null -> problem
        hold != null -> holdSummary(hold, context)
        state.report != null && !busy -> context.getString(
            R.string.sync_last_completed,
            formatLocalDateTime(state.report.finishedMs, context),
        )
        else -> null
    }
    val attention = state.problem != null || state.status == HubStatus.ATTENTION
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (busy) {
            ActivityMark(
                kind = ActivityKind.Transfer,
                modifier = Modifier.size(22.dp).semantics { contentDescription = context.getString(R.string.settings_sync_status_label) },
            )
            Spacer(Modifier.width(10.dp))
        }
        Column(Modifier.weight(1f)) {
            Text(
                text = title,
                style = MaterialTheme.typography.bodyLarge,
                color = if (attention) colors.danger else colors.ink,
            )
            if (secondary != null) {
                Text(
                    text = secondary,
                    style = MaterialTheme.typography.bodySmall,
                    color = if (problem != null) colors.danger else colors.secondary,
                )
            }
        }
    }
}

@Composable
internal fun holdSummary(hold: FfiSyncHold, context: android.content.Context): String {
    val detail = context.getString(R.string.sync_hold_detail, hold.holder, hold.reason)
    val expiry = if (hold.expired) {
        context.getString(R.string.sync_hold_expired)
    } else {
        context.getString(R.string.sync_hold_expires, formatLocalDateTime(hold.expiresMs, context))
    }
    return context.getString(R.string.settings_hold_summary, detail, expiry)
}

internal fun formatLocalDateTime(ms: ULong, context: android.content.Context): String {
    val locale = context.resources.configuration.locales[0] ?: Locale.getDefault()
    val formatter = DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT).withLocale(locale)
    return try {
        Instant.ofEpochMilli(ms.toLong()).atZone(ZoneId.systemDefault()).format(formatter)
    } catch (_: Exception) {
        Instant.ofEpochMilli(ms.toLong()).atZone(ZoneId.systemDefault())
            .format(DateTimeFormatter.ofLocalizedDateTime(FormatStyle.MEDIUM, FormatStyle.SHORT))
    }
}

@Composable
internal fun SettingsGroup(
    title: String? = null,
    footer: String? = null,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = LocalBasaColors.current
    Column(modifier = modifier.fillMaxWidth()) {
        if (title != null) {
            Text(
                text = title,
                style = MaterialTheme.typography.labelLarge,
                color = colors.secondary,
                modifier = Modifier.padding(start = 4.dp, end = 4.dp, bottom = 6.dp),
            )
        }
        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(12.dp).padding(vertical = 2.dp),
            content = content,
        )
        if (footer != null) {
            Text(
                text = footer,
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
                modifier = Modifier.padding(start = 4.dp, end = 4.dp, top = 6.dp),
            )
        }
    }
}

@Composable
internal fun SettingsActionRow(
    title: String,
    summary: String? = null,
    enabled: Boolean = true,
    destructive: Boolean = false,
    trailing: (@Composable () -> Unit)? = null,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)
            .clickable(enabled = enabled, role = Role.Button, onClickLabel = title, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                text = title,
                style = MaterialTheme.typography.bodyLarge,
                color = when {
                    !enabled -> colors.muted
                    destructive -> colors.danger
                    else -> colors.ink
                },
            )
            if (!summary.isNullOrEmpty()) {
                Text(
                    text = summary,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
            }
        }
        if (trailing != null) trailing()
    }
}

@Composable
internal fun SettingsInfoRow(title: String, value: String) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text = title, style = MaterialTheme.typography.bodyLarge, color = colors.ink)
        Spacer(Modifier.width(12.dp))
        Text(
            text = value,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
            textAlign = TextAlign.End,
            modifier = Modifier.weight(1f),
        )
    }
}

@Composable
internal fun SettingsSelectableRow(
    title: String,
    summary: String? = null,
    selected: Boolean,
    enabled: Boolean = true,
    trailing: (@Composable () -> Unit)? = null,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val selectedState = stringResource(R.string.settings_appearance_selected)
    Row(
        modifier = Modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            modifier = Modifier.weight(1f).heightIn(min = 48.dp)
                .selectable(selected = selected, enabled = enabled, role = Role.RadioButton, onClick = onClick)
                .semantics {
                    if (selected) stateDescription = selectedState
                }
                .padding(horizontal = 14.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(
                    text = title,
                    style = MaterialTheme.typography.bodyLarge,
                    color = if (enabled) colors.ink else colors.muted,
                )
                if (!summary.isNullOrEmpty()) {
                    Text(text = summary, style = MaterialTheme.typography.bodySmall, color = colors.secondary)
                }
            }
            if (selected) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.padding(start = 8.dp).size(20.dp),
                )
            }
        }
        if (trailing != null) trailing()
    }
}

@Composable
internal fun SettingsToggleRow(
    title: String,
    checked: Boolean,
    enabled: Boolean = true,
    onChange: (Boolean) -> Unit,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp)
            .toggleable(value = checked, enabled = enabled, role = Role.Switch, onValueChange = onChange)
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = title,
            style = MaterialTheme.typography.bodyLarge,
            color = if (enabled) colors.ink else colors.muted,
            modifier = Modifier.weight(1f),
        )
        Spacer(Modifier.width(12.dp))
        Switch(checked = checked, onCheckedChange = null, enabled = enabled)
    }
}

@Composable
internal fun SettingsChoiceRow(
    label: String,
    value: String,
    options: List<Pair<String, String>>,
    enabled: Boolean = true,
    onSelect: (String) -> Unit,
) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    var expanded by remember { mutableStateOf(false) }
    val current = options.firstOrNull { it.first == value }?.second ?: value
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(horizontal = 14.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = label,
            style = MaterialTheme.typography.bodyLarge,
            color = if (enabled) colors.ink else colors.muted,
            modifier = Modifier.weight(1f),
        )
        Spacer(Modifier.width(12.dp))
        Box {
            OutlinedButton(
                onClick = { expanded = true },
                enabled = enabled,
                modifier = Modifier.semantics {
                    contentDescription = context.getString(R.string.settings_choice_description, label, current)
                },
            ) {
                Text(
                    text = current,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }) {
                for (option in options) {
                    DropdownMenuItem(
                        text = { Text(option.second) },
                        onClick = {
                            expanded = false
                            if (option.first != value) onSelect(option.first)
                        },
                    )
                }
            }
        }
    }
}
