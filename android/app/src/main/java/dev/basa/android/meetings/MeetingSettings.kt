package dev.basa.android.meetings

import android.text.format.Formatter
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.BasaIconButton
import dev.basa.android.ui.LocalBasaColors
import java.util.Locale
import dev.basa.android.ui.surfaceCard
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import uniffi.basa_ffi.FfiAssistantProvider

@Composable
internal fun languageLabel(tag: String): String = when (tag) {
    "ko" -> stringResource(R.string.meetings_language_ko)
    "en" -> stringResource(R.string.meetings_language_en)
    "ja" -> stringResource(R.string.meetings_language_ja)
    "zh" -> stringResource(R.string.meetings_language_zh)
    "es" -> stringResource(R.string.meetings_language_es)
    "fr" -> stringResource(R.string.meetings_language_fr)
    "de" -> stringResource(R.string.meetings_language_de)
    "vi" -> stringResource(R.string.meetings_language_vi)
    "th" -> stringResource(R.string.meetings_language_th)
    "ru" -> stringResource(R.string.meetings_language_ru)
    "pt" -> stringResource(R.string.meetings_language_pt)
    "it" -> stringResource(R.string.meetings_language_it)
    "id" -> stringResource(R.string.meetings_language_id)
    "hi" -> stringResource(R.string.meetings_language_hi)
    "ar" -> stringResource(R.string.meetings_language_ar)
    "tr" -> stringResource(R.string.meetings_language_tr)
    else -> {
        val locale = LocalConfiguration.current.locales[0]
        val name = Locale.forLanguageTag(tag).getDisplayName(locale)
        if (name.isBlank() || name.equals(tag, ignoreCase = true)) tag.uppercase(Locale.ROOT)
        else name.replaceFirstChar { char -> if (char.isLowerCase()) char.titlecase(locale) else char.toString() }
    }
}

@Composable
internal fun speechFailureLabel(failure: SpeechFailure): String = when (failure) {
    SpeechFailure.NETWORK -> stringResource(R.string.meetings_speech_network_failed)
    SpeechFailure.STORAGE -> stringResource(R.string.meetings_speech_not_enough_space)
    SpeechFailure.INVALID_FILE -> stringResource(R.string.meetings_speech_corrupt)
    SpeechFailure.LEASED -> stringResource(R.string.meetings_speech_failed)
    SpeechFailure.ENGINE -> stringResource(R.string.meetings_speech_failed)
    SpeechFailure.NOT_INSTALLED -> stringResource(R.string.meetings_speech_not_installed)
    SpeechFailure.UNSUPPORTED_LANGUAGE -> stringResource(R.string.meetings_speech_unsupported)
    SpeechFailure.NO_SPEECH -> stringResource(R.string.meetings_speech_no_speech)
}

@Composable
internal fun summaryProblemLabel(problem: SummaryProblem): String = when (problem) {
    SummaryProblem.MISSING_CONFIG -> stringResource(R.string.meetings_summary_missing_config)
    SummaryProblem.NOT_CONNECTED -> stringResource(R.string.meetings_summary_not_connected)
    SummaryProblem.MISSING_KEY -> stringResource(R.string.meetings_summary_missing_key)
    SummaryProblem.CANCELLED -> stringResource(R.string.meetings_summary_cancelled)
    SummaryProblem.OFFLINE -> stringResource(R.string.meetings_summary_failed_offline)
    SummaryProblem.REFUSED -> stringResource(R.string.meetings_summary_refused)
    SummaryProblem.BAD_OUTPUT -> stringResource(R.string.meetings_summary_bad_output)
    SummaryProblem.NO_POINTS -> stringResource(R.string.meetings_summary_no_points)
    SummaryProblem.LANGUAGE -> stringResource(R.string.meetings_summary_language)
    SummaryProblem.FAILED -> stringResource(R.string.meetings_summary_failed)
}

@Composable
internal fun captureFailureLabel(reason: CaptureReason?): String = when (reason) {
    CaptureReason.Permission -> stringResource(R.string.meetings_error_permission)
    CaptureReason.StartRejected -> stringResource(R.string.meetings_error_start)
    CaptureReason.Microphone -> stringResource(R.string.meetings_error_microphone)
    CaptureReason.Route, CaptureReason.RouteLost -> stringResource(R.string.meetings_error_route)
    CaptureReason.Storage -> stringResource(R.string.meetings_error_storage)
    CaptureReason.Dead -> stringResource(R.string.meetings_error_dead)
    CaptureReason.Saturated -> stringResource(R.string.meetings_error_saturated)
    CaptureReason.Agreement -> stringResource(R.string.meetings_recording_interrupted_agreement)
    CaptureReason.Call, CaptureReason.Silenced, CaptureReason.Mute -> stringResource(R.string.meetings_error_microphone)
    null -> stringResource(R.string.meetings_error_start)
}

@Composable
internal fun meetingProblemLabel(problem: MeetingProblem): String = when (problem) {
    is MeetingProblem.Speech -> speechFailureLabel(problem.failure)
    is MeetingProblem.Capture -> captureFailureLabel(problem.reason)
    is MeetingProblem.Message -> problem.detail
}

@Composable
internal fun noticeLabel(notice: MeetingNotice): String = when (notice) {
    MeetingNotice.NothingRecorded -> stringResource(R.string.meetings_zero_recorded)
    MeetingNotice.DeleteFailed -> stringResource(R.string.meetings_delete_failed)
    MeetingNotice.AudioUnavailable -> stringResource(R.string.meetings_audio_unavailable)
    is MeetingNotice.CaptureFailed -> captureFailureLabel(notice.reason)
    is MeetingNotice.TranscribeFailed -> stringResource(
        R.string.meetings_review_failed_unchanged,
        meetingProblemLabel(notice.problem),
    )
    MeetingNotice.SaveFailed -> stringResource(R.string.meetings_save_failed)
    MeetingNotice.SaveRefused -> stringResource(R.string.meetings_saved_refused)
    is MeetingNotice.Message -> notice.detail
}

suspend fun installedSpeechCount(workspace: Workspace): Int {
    val session = workspace.meetings
    var count = 0
    for (language in session.languages) {
        val state = session.modelState(language)
        val settled = if (state.value is ModelState.Checking) {
            withTimeoutOrNull(3_000L) { state.first { it !is ModelState.Checking } } ?: state.value
        } else {
            state.value
        }
        if (settled is ModelState.Ready) count++
    }
    return count
}

@Composable
fun MeetingSettingsRow(workspace: Workspace, onOpen: () -> Unit) {
    val colors = LocalBasaColors.current
    val session = workspace.meetings
    val count by produceState(0, workspace.workspaceId) { value = installedSpeechCount(workspace) }
    val config = workspace.assistant.config
    val countText = when {
        count <= 0 -> stringResource(R.string.meetings_settings_speech_none)
        count == 1 -> stringResource(R.string.meetings_settings_speech_one)
        else -> stringResource(R.string.meetings_settings_speech_many, count)
    }
    val summaryText = if (config != null && config.provider == FfiAssistantProvider.OPEN_AI_COMPATIBLE &&
        !config.viaOrca && config.model.isNotBlank()
    ) {
        stringResource(
            R.string.meetings_settings_summary_provider_value,
            stringResource(R.string.meetings_provider_openai_compatible),
            config.model.trim(),
        )
    } else {
        stringResource(R.string.meetings_settings_summary_provider_none)
    }
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .surfaceCard(14.dp)
            .clickable(role = Role.Button, onClick = onOpen)
            .padding(horizontal = 16.dp, vertical = 14.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Text(
            text = stringResource(R.string.meetings_settings_title),
            style = MaterialTheme.typography.titleMedium,
            color = colors.ink,
        )
        Text(
            text = "${stringResource(R.string.meetings_settings_model_title)} · $countText",
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
        )
        Text(
            text = "${stringResource(R.string.meetings_settings_summary_provider)} · $summaryText",
            style = MaterialTheme.typography.bodySmall,
            color = colors.muted,
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MeetingSettings(workspace: Workspace, onBack: () -> Unit) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val session = workspace.meetings
    val languages = session.languages
    var query by remember { mutableStateOf("") }
    var choosingLanguage by remember { mutableStateOf(false) }
    var confirmingRemove by remember { mutableStateOf<String?>(null) }
    var removeFailure by remember { mutableStateOf<SpeechFailure?>(null) }
    var storage by remember { mutableStateOf<Triple<Long, Long, Long>?>(null) }

    LaunchedEffect(session) {
        session.prepare()
        session.refreshModel()
    }
    LaunchedEffect(workspace.generation, session.pending) {
        val directory = session.storeDirectory
        val frames = session.pending.sumOf { it.frames }
        storage = withContext(Dispatchers.IO) {
            val used = directory.listFiles()?.sumOf { file -> if (file.isFile) file.length() else 0L } ?: 0L
            Triple(used, directory.usableSpace, frames)
        }
    }

    Column(modifier = Modifier.fillMaxSize().background(colors.canvas)) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(start = 8.dp, end = 12.dp, bottom = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            BasaIconButton(
                icon = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                label = stringResource(R.string.foundation_accessibility_back),
                onClick = onBack,
            )
            Text(
                text = stringResource(R.string.meetings_settings_title),
                style = MaterialTheme.typography.titleLarge,
                color = colors.ink,
                modifier = Modifier.padding(horizontal = 4.dp),
            )
        }
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            if (languages.isNotEmpty()) {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    SettingsHeading(stringResource(R.string.meetings_setup_language))
                    SurfaceRow(
                        title = session.language?.let { languageLabel(it) } ?: stringResource(R.string.meetings_stuck_choose),
                        onClick = { choosingLanguage = true },
                    )
                    Text(
                        text = stringResource(R.string.meetings_settings_language_new),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                SettingsHeading(stringResource(R.string.meetings_settings_summary_section))
                val config = workspace.assistant.config
                val providerValue = if (config != null && config.provider == FfiAssistantProvider.OPEN_AI_COMPATIBLE &&
                    !config.viaOrca && config.model.isNotBlank()
                ) {
                    stringResource(
                        R.string.meetings_settings_summary_provider_value,
                        stringResource(R.string.meetings_provider_openai_compatible),
                        config.model.trim(),
                    )
                } else {
                    stringResource(R.string.meetings_settings_summary_provider_none)
                }
                Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(
                        text = stringResource(R.string.meetings_settings_summary_provider),
                        style = MaterialTheme.typography.bodyLarge,
                        color = colors.ink,
                    )
                    Text(
                        text = providerValue,
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                }
                if (config == null || config.provider != FfiAssistantProvider.OPEN_AI_COMPATIBLE ||
                    config.viaOrca || config.model.isBlank()
                ) {
                    Text(
                        text = stringResource(R.string.meetings_settings_summary_unavailable),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                }
                Text(
                    text = stringResource(R.string.meetings_settings_summary_disclosure),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
            }

            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                SettingsHeading(stringResource(R.string.meetings_settings_model_title))
                Text(
                    text = stringResource(R.string.meetings_speech_one_pack),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
                for (language in languages) {
                    val flow = remember(language) { session.modelState(language) }
                    val state by flow.collectAsState()
                    ModelLanguageCard(
                        session = session,
                        language = language,
                        state = state,
                        onRemove = { confirmingRemove = language },
                    )
                }
                removeFailure?.let { failure ->
                    Text(
                        text = speechFailureLabel(failure),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.danger,
                    )
                }
            }

            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                SettingsHeading(stringResource(R.string.meetings_settings_storage))
                val values = storage
                if (values != null) {
                    val pending = session.pending
                    Text(
                        text = stringResource(
                            R.string.meetings_settings_storage_recording,
                            meetingClock(pending.sumOf { it.frames }),
                        ),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.ink,
                    )
                    Text(
                        text = stringResource(
                            R.string.meetings_settings_storage_used,
                            Formatter.formatShortFileSize(context, values.first),
                        ),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                    Text(
                        text = stringResource(
                            R.string.meetings_settings_storage_free,
                            Formatter.formatShortFileSize(context, values.second),
                        ),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                }
                Text(
                    text = stringResource(R.string.meetings_settings_storage_retention),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
            }

            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                SettingsHeading(stringResource(R.string.meetings_speech_languages))
                val names = languages.map { it to languageLabel(it) }
                val trimmed = query.trim()
                val shown = if (trimmed.isEmpty()) names else names.filter { (tag, name) ->
                    name.contains(trimmed, ignoreCase = true) || tag.contains(trimmed, ignoreCase = true)
                }
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    label = { Text(stringResource(R.string.meetings_speech_search)) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (shown.isEmpty()) {
                    Text(
                        text = stringResource(R.string.meetings_speech_no_match),
                        color = colors.secondary,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                } else {
                    for ((tag, name) in shown) {
                        val flow = remember(tag) { session.modelState(tag) }
                        val state by flow.collectAsState()
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(name, color = colors.ink, modifier = Modifier.weight(1f))
                            when (val current = state) {
                                is ModelState.Ready -> Text(
                                    text = stringResource(R.string.meetings_speech_ready),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.secondary,
                                )
                                is ModelState.Absent -> Text(
                                    text = stringResource(R.string.meetings_speech_available),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.secondary,
                                )
                                is ModelState.Failed -> Text(
                                    text = speechFailureLabel(current.reason),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.danger,
                                )
                                is ModelState.Checking -> Text(
                                    text = stringResource(R.string.meetings_speech_checking),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.secondary,
                                )
                                is ModelState.Downloading -> Text(
                                    text = stringResource(R.string.meetings_speech_downloading),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.secondary,
                                )
                            }
                        }
                    }
                }
            }

            Spacer(Modifier.height(16.dp))
        }
    }

    if (choosingLanguage) {
        LanguageDialog(
            selected = session.language,
            languages = languages,
            onChoose = { tag ->
                session.chooseLanguage(tag)
                choosingLanguage = false
            },
            onDismiss = { choosingLanguage = false },
        )
    }
    confirmingRemove?.let { language ->
        AlertDialog(
            onDismissRequest = { confirmingRemove = null },
            title = { Text(stringResource(R.string.meetings_speech_remove_title, languageLabel(language))) },
            text = { Text(stringResource(R.string.meetings_speech_remove_message, languageLabel(language))) },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmingRemove = null
                        removeFailure = null
                        scope.launch {
                            try {
                                session.removeSpeech(language)
                            } catch (error: CancellationException) {
                                throw error
                            } catch (error: SpeechException) {
                                removeFailure = error.failure
                            } catch (_: Throwable) {
                                removeFailure = SpeechFailure.ENGINE
                            }
                        }
                    },
                ) {
                    Text(stringResource(R.string.meetings_speech_remove))
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmingRemove = null }) {
                    Text(stringResource(R.string.foundation_cancel))
                }
            },
        )
    }
}

@Composable
private fun ModelLanguageCard(
    session: MeetingSession,
    language: String,
    state: ModelState,
    onRemove: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var actionFailure by remember(language) { mutableStateOf<SpeechFailure?>(null) }
    var job by remember(language) { mutableStateOf<Job?>(null) }
    fun startDownload() {
        actionFailure = null
        job = scope.launch {
            try {
                session.downloadSpeech(language)
            } catch (error: CancellationException) {
                throw error
            } catch (error: SpeechException) {
                actionFailure = error.failure
            } catch (_: Throwable) {
                actionFailure = SpeechFailure.STORAGE
            }
        }
    }
    Column(
        modifier = Modifier.fillMaxWidth().surfaceCard(12.dp).padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            text = languageLabel(language),
            style = MaterialTheme.typography.bodyLarge,
            color = colors.ink,
        )
        when (state) {
            is ModelState.Checking -> Row(verticalAlignment = Alignment.CenterVertically) {
                androidx.compose.material3.CircularProgressIndicator(
                    modifier = Modifier.size(18.dp),
                    strokeWidth = 2.dp,
                )
                Spacer(Modifier.size(10.dp))
                Text(stringResource(R.string.meetings_speech_checking), color = colors.secondary)
            }
            is ModelState.Ready -> Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = stringResource(R.string.meetings_speech_ready),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                OutlinedButton(onClick = onRemove, enabled = job?.isActive != true) {
                    Text(stringResource(R.string.meetings_speech_remove))
                }
            }
            is ModelState.Absent -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = stringResource(
                        R.string.meetings_speech_download_host,
                        session.speechHost,
                        Formatter.formatShortFileSize(context, session.speechBytes(language)),
                    ),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
                Button(onClick = { startDownload() }, enabled = job?.isActive != true) {
                    Text(stringResource(R.string.meetings_speech_download_named, languageLabel(language)))
                }
            }
            is ModelState.Downloading -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                val total = if (state.total > 0) state.total else session.speechBytes(language)
                val fraction = if (total > 0) (state.bytes.toFloat() / total.toFloat()).coerceIn(0f, 1f) else 0f
                Text(stringResource(R.string.meetings_speech_downloading), color = colors.ink)
                LinearProgressIndicator(progress = { fraction }, modifier = Modifier.fillMaxWidth())
                Text(
                    text = stringResource(
                        R.string.meetings_speech_download_progress,
                        Formatter.formatShortFileSize(context, state.bytes),
                        Formatter.formatShortFileSize(context, total),
                    ),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
                OutlinedButton(onClick = { job?.cancel() }) {
                    Text(stringResource(R.string.meetings_speech_cancel_download))
                }
            }
            is ModelState.Failed -> Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = speechFailureLabel(state.reason),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.danger,
                )
                Button(onClick = { startDownload() }) {
                    Text(stringResource(R.string.foundation_retry))
                }
            }
        }
        actionFailure?.let { failure ->
            Text(
                text = speechFailureLabel(failure),
                style = MaterialTheme.typography.bodySmall,
                color = colors.danger,
            )
        }
    }
}

@Composable
private fun SettingsHeading(text: String) {
    val colors = LocalBasaColors.current
    Text(
        text = text,
        style = MaterialTheme.typography.titleSmall,
        fontWeight = FontWeight.SemiBold,
        color = colors.ink,
    )
}

@Composable
private fun SurfaceRow(title: String, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .surfaceCard(12.dp)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = title,
            style = MaterialTheme.typography.bodyLarge,
            color = colors.ink,
            modifier = Modifier.weight(1f),
        )
        Text(
            text = stringResource(R.string.meetings_setup_change),
            style = MaterialTheme.typography.bodyMedium,
            color = colors.accent,
        )
    }
}

@Composable
internal fun LanguageDialog(
    selected: String?,
    languages: List<String>,
    onChoose: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var query by remember { mutableStateOf("") }
    val names = languages.map { it to languageLabel(it) }
    val trimmed = query.trim()
    val shown = if (trimmed.isEmpty()) names else names.filter { (tag, name) ->
        name.contains(trimmed, ignoreCase = true) || tag.contains(trimmed, ignoreCase = true)
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.meetings_setup_language)) },
        text = {
            Column(modifier = Modifier.verticalScroll(rememberScrollState())) {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    label = { Text(stringResource(R.string.meetings_speech_search)) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
                )
                if (shown.isEmpty()) {
                    Text(
                        text = stringResource(R.string.meetings_speech_no_match),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(vertical = 8.dp),
                    )
                }
                for ((tag, name) in shown) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .selectable(selected = tag == selected, role = Role.RadioButton, onClick = { onChoose(tag) })
                            .padding(vertical = 10.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        RadioButton(selected = tag == selected, onClick = null)
                        Spacer(Modifier.size(10.dp))
                        Text(name, style = MaterialTheme.typography.bodyLarge)
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.foundation_close))
            }
        },
    )
}
