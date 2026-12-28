package dev.basa.android.meetings

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.text.format.Formatter
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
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
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.library.MovePages
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.SettingsSection
import dev.basa.android.shell.Sheet
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.BasaIconButton
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.surfaceCard
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MeetingSheet(workspace: Workspace, navigator: Navigator) {
    val session = workspace.meetings
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val sheetState = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { value ->
            if (value != SheetValue.Hidden) {
                true
            } else {
                val state = session.phase
                !session.saving && (
                    state == MeetingPhase.Setup ||
                        state == MeetingPhase.Recording ||
                        state is MeetingPhase.Transcribing ||
                        state == MeetingPhase.Summarizing
                    )
            }
        },
    )
    val phase = session.phase
    val saved = session.saved
    val runs = phase == MeetingPhase.Recording || phase is MeetingPhase.Transcribing || phase == MeetingPhase.Summarizing
    var confirmDelete by remember { mutableStateOf(false) }
    var moreOpen by remember { mutableStateOf(false) }

    val permissionLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        val token = session.permissionRequest
        if (token != null) session.onPermissionResult(token, granted)
    }
    LaunchedEffect(session.permissionRequest) {
        val token = session.permissionRequest ?: return@LaunchedEffect
        permissionLauncher.launch(android.Manifest.permission.RECORD_AUDIO)
    }

    LaunchedEffect(session) { session.screenOpened() }
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner, session) {
        val observer = LifecycleEventObserver { _, event ->
            when (event) {
                Lifecycle.Event.ON_PAUSE -> session.onHostPause()
                Lifecycle.Event.ON_RESUME -> session.onHostResume()
                else -> Unit
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose {
            lifecycleOwner.lifecycle.removeObserver(observer)
            session.screenClosed()
        }
    }

    fun closeSheet() {
        if (session.saving) return
        if (session.starting) {
            session.cancelPendingStart()
            navigator.dismiss()
            return
        }
        if (runs) {
            navigator.dismiss()
            return
        }
        if (phase == MeetingPhase.Setup) {
            navigator.dismiss()
            return
        }
        scope.launch {
            if (session.putAside()) navigator.dismiss()
        }
    }

    val title = when {
        saved != null -> stringResource(R.string.meetings_phase_saved)
        phase == MeetingPhase.Setup -> stringResource(R.string.meetings_record_a_meeting)
        phase == MeetingPhase.Recording -> if (session.recordingPaused) {
            stringResource(R.string.meetings_phase_paused)
        } else {
            stringResource(R.string.meetings_phase_recording)
        }
        phase is MeetingPhase.Transcribing || phase == MeetingPhase.Summarizing -> stringResource(R.string.meetings_phase_making_note)
        phase == MeetingPhase.Review -> stringResource(R.string.meetings_phase_review)
        phase is MeetingPhase.Pending -> stringResource(R.string.meetings_phase_recorded)
        else -> stringResource(R.string.meetings_stuck_title)
    }

    ModalBottomSheet(
        onDismissRequest = { closeSheet() },
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(modifier = Modifier.fillMaxWidth().fillMaxHeight().imePadding()) {
            BackHandler { closeSheet() }
            Row(
                modifier = Modifier.fillMaxWidth().padding(start = 8.dp, end = 12.dp, bottom = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                BasaIconButton(
                    icon = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                    label = stringResource(if (runs) R.string.meetings_minimize else R.string.meetings_close),
                    enabled = !session.saving,
                    onClick = { closeSheet() },
                )
                Text(
                    text = title,
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f).padding(horizontal = 4.dp),
                )
                if (phase == MeetingPhase.Review) {
                    Button(
                        onClick = { session.save() },
                        enabled = !session.saving,
                        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
                    ) {
                        Text(stringResource(if (session.saving) R.string.meetings_saving else R.string.meetings_save))
                    }
                } else if (session.isActive) {
                    Box {
                        IconButton(onClick = { moreOpen = true }, enabled = !session.saving) {
                            Icon(
                                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_more),
                                contentDescription = stringResource(R.string.meetings_more),
                                tint = colors.ink,
                            )
                        }
                        DropdownMenu(expanded = moreOpen, onDismissRequest = { moreOpen = false }) {
                            if (phase == MeetingPhase.Recording) {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.meetings_stop_without_note)) },
                                    onClick = {
                                        moreOpen = false
                                        session.stopAndKeep()
                                        navigator.dismiss()
                                    },
                                )
                            } else if (runs) {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.meetings_continue_later)) },
                                    onClick = {
                                        moreOpen = false
                                        scope.launch { if (session.putAside()) navigator.dismiss() }
                                    },
                                )
                            }
                            DropdownMenuItem(
                                text = { Text(stringResource(R.string.meetings_delete_recording), color = colors.danger) },
                                onClick = {
                                    moreOpen = false
                                    confirmDelete = true
                                },
                            )
                        }
                    }
                }
            }

            Box(modifier = Modifier.fillMaxWidth().weight(1f)) {
                when {
                    phase == MeetingPhase.Setup && saved != null -> SavedScreen(session, workspace, navigator)
                    phase == MeetingPhase.Setup -> SetupScreen(session, workspace)
                    phase == MeetingPhase.Recording -> RecordingScreen(session)
                    phase is MeetingPhase.Transcribing || phase == MeetingPhase.Summarizing -> ProgressScreen(
                        session = session,
                        phase = phase,
                        onContinueLater = { scope.launch { if (session.putAside()) navigator.dismiss() } },
                    )
                    phase == MeetingPhase.Review -> ReviewScreen(session, workspace, navigator, scope)
                    phase is MeetingPhase.Pending -> PendingScreen(session, scope)
                    phase is MeetingPhase.Stuck -> StuckScreen(session, scope)
                }
            }
        }
    }

    if (confirmDelete) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text(stringResource(R.string.meetings_delete_recording_title)) },
            text = { Text(stringResource(R.string.meetings_delete_recording_message)) },
            confirmButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    session.deleteCurrent()
                    navigator.dismiss()
                }) {
                    Text(stringResource(R.string.meetings_delete_recording), color = colors.danger)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmDelete = false }) {
                    Text(stringResource(R.string.foundation_cancel))
                }
            },
        )
    }
    MeetingNoticeHost(session)
}

@Composable
internal fun MeetingNoticeHost(session: MeetingSession) {
    val notice = session.notice ?: return
    AlertDialog(
        onDismissRequest = { session.notice = null },
        title = { Text(stringResource(R.string.meetings_detail_title)) },
        text = { Text(noticeLabel(notice)) },
        confirmButton = {
            TextButton(onClick = { session.notice = null }) {
                Text(stringResource(R.string.foundation_close))
            }
        },
    )
}

@Composable
private fun meetingPlaceName(workspace: Workspace, id: String?): String {
    val page = workspace.page(id) ?: return stringResource(R.string.meetings_setup_top_level)
    return page.title.ifEmpty { stringResource(R.string.meetings_setup_untitled) }
}

// region setup

@Composable
private fun SetupScreen(session: MeetingSession, workspace: Workspace) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    var choosingLanguage by remember { mutableStateOf(false) }
    var choosingPlace by remember { mutableStateOf(false) }
    val chosen = workspace.meetingNotesParent
    val gone = chosen != null && workspace.page(chosen)?.takesMovedPages() != true
    val place = if (gone) null else chosen
    val languages = session.languages
    val language = session.language
    val modelFlow = remember(language) { session.modelState(language) }
    val modelState by modelFlow.collectAsState()

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (language != null) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable(role = Role.Button) { choosingLanguage = true }
                        .padding(vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = stringResource(R.string.meetings_setup_language),
                        style = MaterialTheme.typography.bodyLarge,
                        color = colors.ink,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        text = languageLabel(language),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = stringResource(R.string.meetings_setup_change),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.accent,
                    )
                }
                SpeechModelStatus(session, language)
                if (modelState is ModelState.Absent) {
                    Text(
                        text = stringResource(R.string.meetings_setup_language_hint),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                }
            } else if (session.languagesLoaded && languages.isEmpty()) {
                Text(
                    text = stringResource(R.string.meetings_setup_no_languages),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            } else {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(10.dp))
                    Text(
                        text = stringResource(R.string.meetings_setup_checking_languages),
                        color = colors.secondary,
                    )
                }
            }
        }

        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .surfaceCard(16.dp)
                    .clickable(role = Role.Button) { choosingPlace = true }
                    .padding(16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = stringResource(R.string.meetings_setup_place, meetingPlaceName(workspace, place)),
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    text = stringResource(R.string.meetings_setup_change),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.accent,
                )
            }
            if (gone) {
                Text(
                    text = stringResource(R.string.meetings_setup_place_gone),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
            }
        }

        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            ConsentRow(session, enabled = !session.starting && !session.saving)
            Button(
                onClick = { session.requestStart() },
                enabled = session.canRecord,
                modifier = Modifier.fillMaxWidth().height(48.dp),
            ) {
                Text(
                    text = stringResource(if (session.starting) R.string.meetings_setup_starting else R.string.meetings_start),
                    style = MaterialTheme.typography.titleSmall,
                )
            }
            if (session.microphoneDenied) {
                Text(
                    text = stringResource(R.string.meetings_setup_mic_denied),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
                Text(
                    text = stringResource(R.string.meetings_setup_mic_rationale),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
                OutlinedButton(onClick = {
                    val intent = Intent(
                        Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                        Uri.fromParts("package", context.packageName, null),
                    ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    context.startActivity(intent)
                }) {
                    Text(stringResource(R.string.meetings_open_settings))
                }
            }
        }

        Text(
            text = stringResource(R.string.meetings_setup_audio_stays),
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
        )
        Text(
            text = stringResource(R.string.meetings_setup_summary_optional),
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
        )
        Spacer(Modifier.height(12.dp))
    }

    if (choosingLanguage) {
        LanguageDialog(
            selected = language,
            languages = languages,
            onChoose = { tag ->
                session.chooseLanguage(tag)
                choosingLanguage = false
            },
            onDismiss = { choosingLanguage = false },
        )
    }
    if (choosingPlace) {
        MovePages(
            workspace = workspace,
            ids = emptyList(),
            title = stringResource(R.string.meetings_setup_select_place_title),
            currentKnown = true,
            current = place,
            onChoose = { destination ->
                workspace.setMeetingNotesParent(destination)
                choosingPlace = false
            },
            onDismiss = { choosingPlace = false },
        )
    }
}

@Composable
private fun ConsentRow(session: MeetingSession, enabled: Boolean = true) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .toggleable(
                value = session.agreed,
                enabled = enabled,
                role = Role.Checkbox,
                onValueChange = { session.setAgreed(it) },
            )
            .padding(vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(checked = session.agreed, onCheckedChange = null, enabled = enabled)
        Spacer(Modifier.width(8.dp))
        Text(
            text = stringResource(R.string.meetings_consent),
            style = MaterialTheme.typography.bodyLarge,
            color = if (enabled) colors.ink else colors.muted,
        )
    }
}

@Composable
internal fun SpeechModelStatus(session: MeetingSession, language: String) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val flow = remember(language) { session.modelState(language) }
    val state by flow.collectAsState()
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        when (val current = state) {
            ModelState.Checking -> Row(verticalAlignment = Alignment.CenterVertically) {
                CircularProgressIndicator(modifier = Modifier.size(18.dp), strokeWidth = 2.dp)
                Spacer(Modifier.width(10.dp))
                Text(stringResource(R.string.meetings_speech_checking), color = colors.secondary)
            }
            ModelState.Ready -> Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = stringResource(R.string.meetings_speech_model),
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = stringResource(R.string.meetings_speech_ready),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
            ModelState.Absent -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = stringResource(
                        R.string.meetings_speech_download_host,
                        session.speechHost,
                        Formatter.formatShortFileSize(context, session.speechBytes(language)),
                    ),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
                Button(onClick = { session.startDownload(language) }) {
                    Text(stringResource(R.string.meetings_speech_download))
                }
            }
            is ModelState.Downloading -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                val total = if (current.total > 0) current.total else session.speechBytes(language)
                val fraction = if (total > 0) (current.bytes.toFloat() / total.toFloat()).coerceIn(0f, 1f) else 0f
                Text(stringResource(R.string.meetings_speech_downloading), color = colors.ink)
                LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth())
                Text(
                    text = stringResource(
                        R.string.meetings_speech_download_progress,
                        Formatter.formatShortFileSize(context, current.bytes),
                        Formatter.formatShortFileSize(context, total),
                    ),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
                OutlinedButton(onClick = { session.cancelDownload(language) }) {
                    Text(stringResource(R.string.meetings_speech_cancel_download))
                }
            }
            is ModelState.Failed -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = speechFailureLabel(current.reason),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.danger,
                )
                Button(onClick = { session.startDownload(language) }) {
                    Text(stringResource(R.string.foundation_retry))
                }
            }
        }
    }
}

// endregion

// region saved

@Composable
private fun SavedScreen(session: MeetingSession, workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val note = session.saved ?: return
    val parent = workspace.page(note.id)?.parentId ?: note.parent
    var moving by remember { mutableStateOf(false) }
    val cleanup = session.saveProblem is SaveProblem.Cleanup

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                contentDescription = null,
                tint = colors.accent,
            )
            Spacer(Modifier.width(10.dp))
            Text(
                text = stringResource(R.string.meetings_saved_in, meetingPlaceName(workspace, parent)),
                style = MaterialTheme.typography.titleMedium,
                color = colors.ink,
            )
        }
        if (note.chosenGone && !cleanup) {
            Text(
                text = stringResource(R.string.meetings_saved_place_gone),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
        }
        if (cleanup) {
            Column(
                modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    text = stringResource(R.string.meetings_saved_cleanup_retry),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
                OutlinedButton(onClick = { session.retryCleanup() }) {
                    Text(stringResource(R.string.meetings_saved_retry_cleanup))
                }
            }
        }
        OutlinedButton(
            onClick = { moving = true },
            modifier = Modifier.fillMaxWidth().height(48.dp),
        ) {
            Text(stringResource(R.string.meetings_saved_move))
        }
        Button(
            onClick = {
                session.dismissSaved()
                navigator.dismiss()
                navigator.open(note.id)
            },
            modifier = Modifier.fillMaxWidth().height(48.dp),
        ) {
            Text(stringResource(R.string.meetings_saved_open))
        }
        Spacer(Modifier.height(12.dp))
    }

    if (moving) {
        MovePages(
            workspace = workspace,
            ids = listOf(note.id),
            currentKnown = true,
            current = parent,
            onChoose = { destination ->
                session.moveSaved(destination)
                moving = false
            },
            onDismiss = { moving = false },
        )
    }
}

// endregion

// region recording

@Composable
private fun RecordingScreen(session: MeetingSession) {
    val colors = LocalBasaColors.current
    val recording by Recording.state.collectAsState()
    val recordingLanguage = session.current?.language ?: session.language ?: ""
    val modelFlow = remember(recordingLanguage) { session.modelState(recordingLanguage) }
    val modelState by modelFlow.collectAsState()
    val time = meetingClock(session.recordingFrames)
    val timeLabel = stringResource(R.string.meetings_recording_time)
    val reason = session.recordingReason
    val status = when {
        session.recordingInterrupted -> when (reason) {
            CaptureReason.Mute -> stringResource(R.string.meetings_recording_interrupted_muted)
            CaptureReason.RouteLost, CaptureReason.Route -> stringResource(R.string.meetings_recording_interrupted_route)
            CaptureReason.Agreement -> stringResource(R.string.meetings_recording_interrupted_agreement)
            else -> stringResource(R.string.meetings_recording_interrupted)
        }
        session.recordingPaused && reason == CaptureReason.Agreement ->
            stringResource(R.string.meetings_recording_interrupted_agreement)
        session.recordingPaused -> stringResource(R.string.meetings_recording_nothing)
        else -> stringResource(R.string.meetings_recording_keeps) + " " +
            stringResource(
                if (session.alertsAllowed) R.string.meetings_recording_keeps_alerts
                else R.string.meetings_recording_keeps_no_alerts,
            )
    }
    val finishing = recording.phase == CapturePhase.Finishing || recording.phase == CapturePhase.Starting
    val fontScale = LocalDensity.current.fontScale.coerceAtLeast(1f)
    val timeSize = (260f / (0.62f * time.length.coerceAtLeast(1) * fontScale)).coerceIn(22f, 56f)

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        Text(
            text = time,
            fontSize = timeSize.sp,
            lineHeight = (timeSize * 1.15f).sp,
            fontWeight = FontWeight.SemiBold,
            color = if (session.recordingPaused) colors.secondary else colors.ink,
            textAlign = TextAlign.Center,
            modifier = Modifier
                .fillMaxWidth()
                .semantics {
                    contentDescription = timeLabel
                    stateDescription = time
                },
        )
        MeetingWave(
            meter = Recording.meter,
            paused = session.recordingPaused,
            compact = false,
            modifier = Modifier.fillMaxWidth().height(168.dp),
        )
        Text(
            text = status,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
            textAlign = TextAlign.Center,
            modifier = Modifier.fillMaxWidth(),
        )
        if (session.silentInput) {
            Text(
                text = stringResource(R.string.meetings_recording_silent_input),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.warning,
                textAlign = TextAlign.Center,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        if (session.captionsOn) {
            val caption = when {
                session.captionsFailed -> stringResource(R.string.meetings_captions_error)
                session.captionsText.isEmpty() -> stringResource(R.string.meetings_captions_listening)
                else -> session.captionsText
            }
            Text(
                text = caption,
                style = MaterialTheme.typography.titleMedium,
                color = if (session.captionsText.isEmpty()) colors.secondary else colors.ink,
                modifier = Modifier.fillMaxWidth(),
            )
        }

        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
        ) {
            ConsentRow(session)
            if (modelState is ModelState.Ready) {
                HorizontalDivider(color = colors.line)
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .toggleable(
                            value = session.captionsOn,
                            role = Role.Switch,
                            onValueChange = { session.setCaptions(it) },
                        )
                        .padding(vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = stringResource(R.string.meetings_captions),
                        style = MaterialTheme.typography.bodyLarge,
                        color = colors.ink,
                        modifier = Modifier.weight(1f),
                    )
                    Switch(checked = session.captionsOn, onCheckedChange = null)
                }
            }
        }

        Row(
            modifier = Modifier.fillMaxWidth().padding(bottom = 16.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            val canResume = session.recordingPaused && session.agreed
            val pauseEnabled = !finishing && (!session.recordingPaused || canResume)
            OutlinedButton(
                onClick = { session.togglePause() },
                enabled = pauseEnabled,
                modifier = Modifier.weight(1f).height(48.dp),
            ) {
                Icon(
                    imageVector = ImageVector.vectorResource(
                        if (session.recordingPaused) R.drawable.meetings_ic_play else R.drawable.meetings_ic_pause,
                    ),
                    contentDescription = null,
                    modifier = Modifier.size(18.dp),
                )
                Spacer(Modifier.width(8.dp))
                Text(stringResource(if (session.recordingPaused) R.string.meetings_resume else R.string.meetings_pause))
            }
            Button(
                onClick = { session.stop() },
                enabled = !finishing,
                modifier = Modifier.weight(1f).height(48.dp),
            ) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.meetings_ic_stop),
                    contentDescription = null,
                    modifier = Modifier.size(18.dp),
                )
                Spacer(Modifier.width(8.dp))
                Text(stringResource(R.string.meetings_stop))
            }
        }
    }
}

// endregion

// region progress

@Composable
private fun ProgressScreen(session: MeetingSession, phase: MeetingPhase, onContinueLater: () -> Unit) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val draft = session.current
    val fraction = (phase as? MeetingPhase.Transcribing)?.progress
    val doneLabel = stringResource(R.string.meetings_done)

    DisposableEffect(Unit) {
        val window = context.findActivity()?.window
        window?.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        onDispose { window?.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Text(
            text = draft?.title.orEmpty(),
            style = MaterialTheme.typography.titleLarge,
            fontWeight = FontWeight.SemiBold,
            color = colors.ink,
        )
        Text(
            text = meetingClock(draft?.frames ?: 0L),
            style = MaterialTheme.typography.bodyMedium,
            fontFamily = FontFamily.Monospace,
            color = colors.secondary,
        )
        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(horizontal = 16.dp),
        ) {
            ProgressRow(
                title = stringResource(R.string.meetings_recorded),
                done = true,
                doneLabel = doneLabel,
            )
            HorizontalDivider(color = colors.line)
            ProgressRow(
                title = stringResource(R.string.meetings_progress_transcribing),
                done = fraction == null,
                doneLabel = doneLabel,
                progress = fraction,
                activity = ActivityKind.Listening,
            )
            HorizontalDivider(color = colors.line)
            ProgressRow(
                title = stringResource(R.string.meetings_progress_summarizing),
                done = false,
                waiting = fraction != null,
                activity = ActivityKind.Writing,
                doneLabel = doneLabel,
            )
        }
        Text(
            text = stringResource(R.string.meetings_progress_keep_open),
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
        )
        if (phase == MeetingPhase.Summarizing) {
            Text(
                text = stringResource(R.string.meetings_summary_waiting),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
            )
            OutlinedButton(onClick = { session.cancelSummary() }) {
                Text(stringResource(R.string.meetings_summary_cancel_waiting))
            }
        }
        OutlinedButton(onClick = onContinueLater) {
            Text(stringResource(R.string.meetings_continue_later))
        }
        Spacer(Modifier.height(16.dp))
    }
}

@Composable
private fun ProgressRow(
    title: String,
    done: Boolean,
    doneLabel: String,
    waiting: Boolean = false,
    progress: Float? = null,
    activity: ActivityKind = ActivityKind.Listening,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            Text(
                text = title,
                style = MaterialTheme.typography.bodyLarge,
                color = if (waiting) colors.secondary else colors.ink,
            )
            if (progress != null) {
                LinearProgressIndicator(
                    progress = { progress.coerceIn(0f, 1f) },
                    modifier = Modifier.fillMaxWidth(),
                )
            }
        }
        if (done) {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                contentDescription = doneLabel,
                tint = colors.accent,
            )
        } else if (!waiting) {
            ActivityMark(activity, Modifier.size(20.dp))
        }
    }
}

// endregion

// region review

@Composable
private fun ReviewScreen(session: MeetingSession, workspace: Workspace, navigator: Navigator, scope: CoroutineScope) {
    val colors = LocalBasaColors.current
    val draft = session.current ?: return
    val digest = draft.digest
    var prompt by remember { mutableStateOf<SummaryPrompt?>(null) }
    var preparing by remember { mutableStateOf(false) }
    var transcriptOpen by remember { mutableStateOf(false) }
    var languageMenu by remember { mutableStateOf(false) }
    var staleConfirm by remember { mutableStateOf(false) }

    fun requestSummary() {
        if (preparing) return
        preparing = true
        scope.launch {
            try {
                prompt = session.prepareSummary()
            } finally {
                preparing = false
            }
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        OutlinedTextField(
            value = draft.title,
            onValueChange = { session.updateTitle(it) },
            label = { Text(stringResource(R.string.meetings_review_title)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )

        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
        ) {
            PlaybackControls(session.player)
        }

        val problem = session.summaryProblem
        if (digest == null) {
            if (draft.lines.isNullOrEmpty()) {
                Text(
                    text = stringResource(R.string.meetings_speech_no_speech),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            } else if (problem != null) {
                Column(
                    modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        text = summaryProblemLabel(problem),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                    if (problem == SummaryProblem.MISSING_CONFIG || problem == SummaryProblem.NOT_CONNECTED ||
                        problem == SummaryProblem.MISSING_KEY || problem == SummaryProblem.OFFLINE
                    ) {
                        OutlinedButton(onClick = { navigator.show(Sheet.Settings(SettingsSection.Assistant)) }) {
                            Text(stringResource(R.string.meetings_open_settings))
                        }
                    }
                    Button(onClick = { requestSummary() }, enabled = !preparing) {
                        Text(stringResource(R.string.meetings_review_retry_summary))
                    }
                    Text(
                        text = stringResource(R.string.meetings_review_transcript_only),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                }
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedButton(
                        onClick = { requestSummary() },
                        enabled = !preparing,
                        modifier = Modifier.fillMaxWidth().height(48.dp),
                    ) {
                        Text(stringResource(R.string.meetings_review_summarize))
                    }
                    Text(
                        text = stringResource(R.string.meetings_setup_summary_optional),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                }
            }
        } else {
            if (draft.stale) {
                Column(
                    modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        text = stringResource(R.string.meetings_review_stale),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.warning,
                    )
                    TextButton(onClick = { staleConfirm = true }) {
                        Text(stringResource(R.string.meetings_review_stale_clear))
                    }
                }
            }
            OutlinedTextField(
                value = digest.summary,
                onValueChange = { session.updateDigest(summary = it) },
                label = { Text(stringResource(R.string.meetings_review_summary)) },
                supportingText = { Text(stringResource(R.string.meetings_review_summary_provider_hint)) },
                minLines = 3,
                modifier = Modifier.fillMaxWidth(),
            )
            DigestField(
                label = stringResource(R.string.meetings_review_decisions),
                value = digest.decisions,
                onChange = { session.updateDigest(decisions = it) },
            )
            DigestField(
                label = stringResource(R.string.meetings_review_actions),
                value = digest.actions,
                onChange = { session.updateDigest(actions = it) },
            )
            DigestField(
                label = stringResource(R.string.meetings_review_questions),
                value = digest.questions,
                onChange = { session.updateDigest(questions = it) },
            )
        }

        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable(role = Role.Button) { transcriptOpen = !transcriptOpen }
                    .padding(vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = stringResource(R.string.meetings_review_transcript),
                    style = MaterialTheme.typography.titleMedium,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                    contentDescription = null,
                    tint = colors.secondary,
                    modifier = Modifier.graphicsLayer { rotationZ = if (transcriptOpen) 90f else -90f },
                )
            }
            if (transcriptOpen) {
                val lines = draft.lines.orEmpty()
                for (line in lines) {
                    Column(modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp)) {
                        TextButton(
                            onClick = { session.player.seek(line.startFrame) },
                            contentPadding = PaddingValues(horizontal = 0.dp, vertical = 2.dp),
                        ) {
                            Text(
                                text = meetingClock(line.startFrame),
                                style = MaterialTheme.typography.bodySmall,
                                fontFamily = FontFamily.Monospace,
                                color = colors.accent,
                            )
                        }
                        SelectionContainer {
                            Text(
                                text = line.text,
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.ink,
                            )
                        }
                    }
                }
            }
            Spacer(Modifier.height(8.dp))
            if (session.languages.isNotEmpty()) {
                Box {
                    TextButton(onClick = { languageMenu = true }) {
                        Text(stringResource(R.string.meetings_review_again))
                    }
                    DropdownMenu(expanded = languageMenu, onDismissRequest = { languageMenu = false }) {
                        for (tag in session.languages) {
                            DropdownMenuItem(
                                text = { Text(languageLabel(tag)) },
                                onClick = {
                                    languageMenu = false
                                    session.transcribeAgain(tag)
                                },
                            )
                        }
                    }
                }
            }
            val wanted = session.wanted
            if (wanted != null) {
                val wantedFlow = remember(wanted) { session.modelState(wanted) }
                val wantedState by wantedFlow.collectAsState()
                if (wantedState is ModelState.Ready) {
                    Button(onClick = { session.transcribeAgain(wanted) }) {
                        Text(stringResource(R.string.meetings_review_again_named, languageLabel(wanted)))
                    }
                } else {
                    Text(
                        text = stringResource(R.string.meetings_review_again_missing, languageLabel(wanted)),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                    SpeechModelStatus(session, wanted)
                }
            }
        }

        Text(
            text = stringResource(R.string.meetings_review_save_note),
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
        )
        Spacer(Modifier.height(12.dp))
    }

    prompt?.let { consent ->
        val provider = if (consent.provider == uniffi.basa_ffi.FfiAssistantProvider.OPEN_AI_COMPATIBLE) {
            stringResource(R.string.meetings_provider_openai_compatible)
        } else {
            stringResource(R.string.meetings_settings_summary_provider_none)
        }
        AlertDialog(
            onDismissRequest = {
                session.clearApproval()
                prompt = null
            },
            title = { Text(stringResource(R.string.meetings_summary_consent_title)) },
            text = {
                Text(
                    stringResource(
                        R.string.meetings_summary_consent_message,
                        consent.clock,
                        provider,
                        consent.endpoint,
                        consent.model,
                    ),
                )
            },
            confirmButton = {
                TextButton(onClick = {
                    val selected = consent
                    prompt = null
                    session.summarize(selected.config)
                }) {
                    Text(stringResource(R.string.meetings_summary_consent_send))
                }
            },
            dismissButton = {
                Column {
                    TextButton(onClick = {
                        session.clearApproval()
                        prompt = null
                        session.save()
                    }) {
                        Text(stringResource(R.string.meetings_summary_consent_transcript_only))
                    }
                    TextButton(onClick = {
                        session.clearApproval()
                        prompt = null
                    }) {
                        Text(stringResource(R.string.meetings_summary_consent_cancel))
                    }
                }
            },
        )
    }

    if (staleConfirm) {
        AlertDialog(
            onDismissRequest = { staleConfirm = false },
            title = { Text(stringResource(R.string.meetings_review_stale_clear)) },
            text = { Text(stringResource(R.string.meetings_review_stale)) },
            confirmButton = {
                TextButton(onClick = {
                    staleConfirm = false
                    session.clearDigest()
                }) {
                    Text(stringResource(R.string.meetings_review_stale_clear))
                }
            },
            dismissButton = {
                TextButton(onClick = { staleConfirm = false }) {
                    Text(stringResource(R.string.foundation_cancel))
                }
            },
        )
    }

    val saveProblem = session.saveProblem
    if (saveProblem != null && saveProblem !is SaveProblem.Cleanup) {
        val message = when (saveProblem) {
            SaveProblem.Failed -> stringResource(R.string.meetings_saved_failed)
            SaveProblem.Refused -> stringResource(R.string.meetings_saved_refused)
            SaveProblem.InTrash -> stringResource(R.string.meetings_saved_in_trash)
            is SaveProblem.NeedsResolution -> stringResource(R.string.meetings_saved_ambiguous)
            else -> stringResource(R.string.meetings_saved_failed)
        }
        AlertDialog(
            onDismissRequest = { session.clearSaveProblem() },
            title = { Text(stringResource(R.string.meetings_detail_title)) },
            text = { Text(message) },
            confirmButton = {
                if (saveProblem is SaveProblem.NeedsResolution) {
                    TextButton(onClick = {
                        val pageId = saveProblem.pageId
                        session.clearSaveProblem()
                        navigator.dismiss()
                        navigator.open(pageId)
                    }) {
                        Text(stringResource(R.string.meetings_saved_open_existing))
                    }
                } else {
                    TextButton(onClick = { session.clearSaveProblem() }) {
                        Text(stringResource(R.string.foundation_close))
                    }
                }
            },
            dismissButton = {
                if (saveProblem is SaveProblem.NeedsResolution) {
                    TextButton(onClick = { session.clearSaveProblem() }) {
                        Text(stringResource(R.string.foundation_cancel))
                    }
                }
            },
        )
    }
}

@Composable
private fun DigestField(label: String, value: String, onChange: (String) -> Unit) {
    OutlinedTextField(
        value = value,
        onValueChange = onChange,
        label = { Text(label) },
        placeholder = { Text(stringResource(R.string.meetings_review_summary_hint)) },
        minLines = 2,
        modifier = Modifier.fillMaxWidth(),
    )
}

// endregion

// region pending and stuck

@Composable
private fun PendingScreen(session: MeetingSession, scope: CoroutineScope) {
    val colors = LocalBasaColors.current
    val draft = session.current ?: return
    val modelFlow = remember(draft.language) { session.modelState(draft.language) }
    val modelState by modelFlow.collectAsState()
    var choosingLanguage by remember { mutableStateOf(false) }
    val languages = session.languages

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        SelectionContainer {
            Text(
                text = draft.title,
                style = MaterialTheme.typography.titleLarge,
                fontWeight = FontWeight.SemiBold,
                color = colors.ink,
            )
        }
        Text(
            text = meetingClock(draft.frames),
            style = MaterialTheme.typography.bodyMedium,
            fontFamily = FontFamily.Monospace,
            color = colors.secondary,
        )
        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
        ) {
            PlaybackControls(session.player)
        }
        if (languages.isNotEmpty()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .surfaceCard(16.dp)
                    .clickable(role = Role.Button) { choosingLanguage = true }
                    .padding(16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = stringResource(R.string.meetings_setup_language),
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = draft.language.takeIf { it.isNotBlank() }?.let { languageLabel(it) }
                        ?: stringResource(R.string.meetings_stuck_choose),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    text = stringResource(R.string.meetings_setup_change),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.accent,
                )
            }
        }
        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            SpeechModelStatus(session, draft.language)
        }
        Button(
            onClick = { session.makeNote(draft.id, draft.language) },
            enabled = draft.language.isNotBlank() && session.hasAudio(draft.id) && draft.frames > 0L &&
                modelState is ModelState.Ready && !session.busy,
            modifier = Modifier.fillMaxWidth().height(48.dp),
        ) {
            Text(stringResource(R.string.meetings_make_note))
        }
        Text(
            text = stringResource(R.string.meetings_audio_retention_short),
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
        )
        Spacer(Modifier.height(12.dp))
    }

    if (choosingLanguage) {
        LanguageDialog(
            selected = draft.language.takeIf { it.isNotBlank() } ?: session.language,
            languages = languages,
            onChoose = { tag ->
                session.setDraftLanguage(draft.id, tag)
                choosingLanguage = false
            },
            onDismiss = { choosingLanguage = false },
        )
    }
}

@Composable
private fun StuckScreen(session: MeetingSession, scope: CoroutineScope) {
    val colors = LocalBasaColors.current
    val phase = session.phase as? MeetingPhase.Stuck ?: return
    val draft = session.current ?: return
    val modelFlow = remember(draft.language) { session.modelState(draft.language) }
    val modelState by modelFlow.collectAsState()
    var choosingLanguage by remember { mutableStateOf(false) }
    val languages = session.languages
    val problem = phase.problem
    val reasonText = when (problem) {
        is MeetingProblem.Capture -> stringResource(
            R.string.meetings_recording_stopped,
            captureFailureLabel(problem.reason),
        )
        else -> meetingProblemLabel(problem)
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 20.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = draft.title,
                style = MaterialTheme.typography.titleMedium,
                color = colors.ink,
                modifier = Modifier.weight(1f),
            )
            Text(
                text = meetingClock(draft.frames),
                style = MaterialTheme.typography.bodyMedium,
                fontFamily = FontFamily.Monospace,
                color = colors.secondary,
            )
        }
        Text(
            text = reasonText,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.warning,
        )
        if (draft.frames > 0L) {
            Column(
                modifier = Modifier.fillMaxWidth().surfaceCard(16.dp).padding(16.dp),
            ) {
                PlaybackControls(session.player)
            }
        }
        if (draft.lines == null && languages.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .surfaceCard(16.dp)
                        .clickable(role = Role.Button) { choosingLanguage = true }
                        .padding(16.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = stringResource(R.string.meetings_setup_language),
                        style = MaterialTheme.typography.bodyLarge,
                        color = colors.ink,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        text = draft.language.takeIf { it.isNotBlank() }?.let { languageLabel(it) }
                            ?: stringResource(R.string.meetings_stuck_choose),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = stringResource(R.string.meetings_setup_change),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.accent,
                    )
                }
                Text(
                    text = stringResource(R.string.meetings_stuck_language_hint),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
                if (draft.language.isNotBlank()) {
                    SpeechModelStatus(session, draft.language)
                }
            }
        }
        Button(
            onClick = { session.makeNote(draft.id, draft.language) },
            enabled = session.hasAudio(draft.id) && draft.frames > 0L && draft.language.isNotBlank() &&
                (draft.lines != null || modelState is ModelState.Ready) && !session.busy,
            modifier = Modifier.fillMaxWidth().height(48.dp),
        ) {
            Text(stringResource(R.string.meetings_make_note))
        }
        Text(
            text = stringResource(R.string.meetings_audio_retention_short),
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
        )
        Spacer(Modifier.height(12.dp))
    }

    if (choosingLanguage) {
        LanguageDialog(
            selected = draft.language.takeIf { it.isNotBlank() } ?: session.language,
            languages = languages,
            onChoose = { tag ->
                session.setDraftLanguage(draft.id, tag)
                choosingLanguage = false
            },
            onDismiss = { choosingLanguage = false },
        )
    }
}

// endregion

private fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}
