package dev.basa.android.assistant

import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.Intent
import android.net.Uri
import android.view.WindowManager
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.HoldArrival
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.feedback
import dev.basa.android.ui.surfaceCard
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiAssistantCheck
import uniffi.basa_ffi.FfiAssistantCheckState
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantProvider

private enum class SettingsAction { Check, Save, Disable }

@Composable
fun AssistantSettings(workspace: Workspace, onBack: () -> Unit) {
    val session = workspace.assistant
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val context = LocalContext.current
    val view = LocalView.current

    var loaded by remember { mutableStateOf(false) }
    var original by remember { mutableStateOf<FfiAssistantConfig?>(null) }
    var service by remember { mutableStateOf<AssistantService?>(null) }
    var choosing by remember { mutableStateOf(true) }
    var entry by remember { mutableStateOf("") }
    var model by remember { mutableStateOf("") }
    var key by remember { mutableStateOf("") }
    var keepKey by remember { mutableStateOf(false) }
    var hasKey by remember { mutableStateOf(false) }
    var check by remember { mutableStateOf<FfiAssistantCheck?>(null) }
    var busy by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var keyUnavailable by remember { mutableStateOf(false) }
    var confirmOff by remember { mutableStateOf(false) }
    var confirmSwitch by remember { mutableStateOf(false) }
    var confirmForget by remember { mutableStateOf(false) }
    var confirmCheck by remember { mutableStateOf(false) }
    var showModels by remember { mutableStateOf(false) }
    var keyPage by remember { mutableStateOf<String?>(null) }

    val locked = busy || session.saving
    val endpoint = service?.endpoint(entry) ?: ""
    val host = remember(endpoint) { hostOf(endpoint) }
    val secure = endpoint.startsWith("https://", ignoreCase = true)
    val savedKey = original != null && hasKey && endpoint == original?.baseUrl
    val missingKey = service?.isHosted == true && !(savedKey && keepKey) && key.trim().isEmpty()
    val config = FfiAssistantConfig(
        provider = FfiAssistantProvider.OPEN_AI_COMPATIBLE,
        baseUrl = endpoint,
        model = model.trim(),
    )
    val changed = loaded && service != null &&
        (endpoint != (original?.baseUrl ?: "") || model.trim() != (original?.model ?: ""))
    val willHaveKey = secure && (key.trim().isNotEmpty() || (savedKey && keepKey))
    val endpointProblem = remember(endpoint, willHaveKey) {
        if (endpoint.isBlank()) null else assistantEndpointProblem(endpoint, willHaveKey)
    }
    val unsaved = session.current.unsaved || session.earlier.any { it.unsaved }

    fun restore(next: FfiAssistantConfig) {
        val (matched, field) = AssistantService.matching(next.baseUrl)
        service = matched
        entry = field
        model = next.model
    }

    fun choose(next: AssistantService) {
        if (next == service) {
            choosing = false
            return
        }
        failure = null
        val previous = original
        if (previous != null && previous.provider == FfiAssistantProvider.OPEN_AI_COMPATIBLE &&
            AssistantService.matching(previous.baseUrl).first == next
        ) {
            restore(previous)
        } else {
            service = next
            entry = ""
            model = ""
        }
        key = ""
        check = null
        choosing = false
        val nextEndpoint = next.endpoint(entry)
        keepKey = original != null && hasKey && nextEndpoint == original?.baseUrl
    }

    fun forgetKey() {
        confirmForget = false
        if (locked) return
        busy = true
        failure = null
        scope.launch {
            try {
                session.settings.forgetKey(endpoint)
                hasKey = false
                keepKey = false
                check = null
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (error: Throwable) {
                failure = settingsFailureMessage(context, error)
            } finally {
                busy = false
            }
        }
    }

    fun submit(action: SettingsAction, keeping: Boolean = false) {
        if (locked) return
        val target = config
        if (action != SettingsAction.Disable) {
            if (endpoint.isBlank()) {
                failure = context.getString(R.string.assist_endpoint_missing)
                return
            }
            val problem = assistantEndpointProblem(endpoint, willHaveKey)
            if (problem != null) {
                failure = endpointProblemMessage(context, problem)
                return
            }
            if (action == SettingsAction.Save && target.model.isEmpty()) {
                failure = context.getString(R.string.assist_settings_error_no_model)
                return
            }
        }
        val choice: KeyChoice = when {
            action == SettingsAction.Disable -> KeyChoice.Remove
            savedKey && keepKey -> KeyChoice.Keep
            key.trim().isNotEmpty() || (savedKey && !keepKey) -> KeyChoice.Replace(key.trim())
            else -> KeyChoice.Keep
        }
        busy = true
        failure = null
        scope.launch {
            try {
                when (action) {
                    SettingsAction.Check -> {
                        check = session.settings.check(target, choice)
                    }
                    SettingsAction.Save -> {
                        session.settings.commit(target, choice, saveFirst = keeping)
                        key = ""
                        onBack()
                    }
                    SettingsAction.Disable -> {
                        session.settings.commit(null, choice, saveFirst = keeping)
                        key = ""
                        onBack()
                    }
                }
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (error: Throwable) {
                failure = settingsFailureMessage(context, error)
            } finally {
                busy = false
            }
        }
    }

    // The sheet hides its contents from screenshots and the recent-apps list while settings are open.
    val activity = remember(context) { context.findActivity() }
    DisposableEffect(activity) {
        activity?.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        onDispose { activity?.window?.clearFlags(WindowManager.LayoutParams.FLAG_SECURE) }
    }

    LaunchedEffect(Unit) {
        if (loaded) return@LaunchedEffect
        busy = true
        try {
            session.load()
            val stored = session.config
            original = stored
            if (stored != null) {
                if (stored.provider == FfiAssistantProvider.OPEN_AI_COMPATIBLE && stored.command == null && !stored.viaOrca) {
                    restore(stored)
                    choosing = false
                    hasKey = session.settings.hasSavedKey(stored.baseUrl)
                    keepKey = hasKey
                }
            }
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (error: Throwable) {
            keyUnavailable = true
            failure = settingsFailureMessage(context, error)
        } finally {
            busy = false
            loaded = true
        }
        session.settingsProblem?.let { problem ->
            if (failure == null) {
                failure = settingsProblemMessage(context, problem, session.settingsProblemDetail)
                keyUnavailable = problem == AssistantSettingsProblem.KEY_UNAVAILABLE ||
                    problem == AssistantSettingsProblem.KEY_MISMATCH ||
                    problem == AssistantSettingsProblem.KEY_RESTORE_FAILED
            }
        }
    }

    HoldArrival(workspace.navigator, dirty = busy || key.isNotEmpty() || changed)
    BackHandler(enabled = true) { if (!locked) onBack() }

    Surface(Modifier.fillMaxSize(), color = colors.canvas) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .windowInsetsPadding(WindowInsets.safeDrawing)
                .imePadding(),
        ) {
            AssistantTopBar(
                title = stringResource(
                    if (!choosing) R.string.assist_settings_title else R.string.assist_choose_service_title,
                ),
                onBack = { if (!locked) onBack() },
                enabled = !locked,
            ) {
                when {
                    busy -> Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        modifier = Modifier.padding(end = 8.dp),
                    ) {
                        ActivityMark(ActivityKind.Checking)
                        Text(
                            text = stringResource(R.string.assist_checking),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                        )
                    }
                    !choosing -> TextButton(
                        onClick = {
                            val keyChanges = !(savedKey && keepKey) &&
                                (key.trim().isNotEmpty() || (savedKey && !keepKey))
                            if (unsaved && (config != session.config || keyChanges)) {
                                confirmSwitch = true
                            } else {
                                submit(SettingsAction.Save)
                            }
                        },
                        enabled = !locked && (!keyUnavailable || key.trim().isNotEmpty()) &&
                            endpoint.isNotEmpty() && config.model.isNotEmpty() &&
                            !missingKey && endpointProblem == null,
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) {
                        Text(stringResource(R.string.assist_save))
                    }
                }
            }
            Box(Modifier.weight(1f)) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .verticalScroll(rememberScrollState())
                        .padding(horizontal = 20.dp, vertical = 12.dp),
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    if (!loaded) {
                        DelayedActivityMark(ActivityKind.Waiting)
                    } else {
                        val currentService = service
                        if (currentService != null && !choosing) {
                            ConnectionSection(
                                service = currentService,
                                entry = entry,
                                endpoint = endpoint,
                                secure = secure,
                                locked = locked,
                                savedKey = savedKey,
                                keepKey = keepKey,
                                hasKey = hasKey,
                                key = key,
                                endpointProblem = endpointProblem,
                                failure = failure,
                                onEntryChange = { value ->
                                    entry = value
                                    key = ""
                                    check = null
                                    val nextEndpoint = currentService.endpoint(value)
                                    keepKey = original != null && hasKey && nextEndpoint == original?.baseUrl
                                },
                                onChangeService = { choosing = true },
                                onKeyChange = {
                                    key = it
                                    check = null
                                },
                                onReplaceKey = {
                                    keepKey = false
                                    check = null
                                },
                                onRemoveSavedKey = { confirmForget = true },
                                onUseSavedKey = {
                                    key = ""
                                    keepKey = true
                                    check = null
                                },
                                onGetKey = { keyPage = currentService.keyPageUrl },
                            )
                            ModelSection(
                                service = currentService,
                                host = host,
                                model = model,
                                check = check,
                                enabled = !locked,
                                canCheck = !locked && endpoint.isNotBlank() && endpointProblem == null && !missingKey &&
                                    (!keyUnavailable || key.trim().isNotEmpty()),
                                changed = changed,
                                hasOriginal = original != null,
                                onModelChange = { model = it },
                                onCheck = { confirmCheck = true },
                                onOpenModels = { showModels = true },
                            )
                            PrivacySection(host = host, secure = secure, endpoint = endpoint)
                            if (original != null) {
                                TextButton(
                                    onClick = { confirmOff = true },
                                    enabled = !locked,
                                    modifier = Modifier.heightIn(min = 48.dp),
                                ) {
                                    Text(
                                        text = stringResource(R.string.assist_turn_off),
                                        color = colors.danger,
                                    )
                                }
                            }
                        } else {
                            ServiceChooser(
                                selected = currentService,
                                locked = locked,
                                onChoose = ::choose,
                            )
                        }
                        if (keyUnavailable) {
                            Text(
                                text = stringResource(R.string.assist_key_unavailable),
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.danger,
                            )
                        }
                        failure?.let { message ->
                            Text(
                                text = message,
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.danger,
                            )
                        }
                    }
                }
            }
        }
    }

    if (confirmCheck) {
        val keyLabel = when {
            savedKey && keepKey -> stringResource(R.string.assist_confirm_check_key_saved)
            key.trim().isNotEmpty() -> stringResource(R.string.assist_confirm_check_key_entered)
            else -> stringResource(R.string.assist_confirm_check_key_none)
        }
        AssistDialog(
            title = stringResource(R.string.assist_confirm_check_title),
            confirmLabel = stringResource(R.string.assist_check_connection),
            onConfirm = {
                confirmCheck = false
                submit(SettingsAction.Check)
            },
            onDismiss = { confirmCheck = false },
        ) {
            DisclosureText(stringResource(R.string.assist_confirm_check_body, endpoint, keyLabel))
            val matched = AssistantService.matching(endpoint).first
            if (matched.isHosted) {
                DisclosureText(
                    stringResource(
                        R.string.assist_confirm_show_hosted_terms,
                        stringResource(serviceTitle(matched)),
                    ),
                )
            }
            if (matched == AssistantService.OPEN_ROUTER || matched == AssistantService.OTHER) {
                DisclosureText(stringResource(R.string.assist_confirm_gateway_terms))
            }
            if (isInsecureBase(endpoint)) {
                DisclosureText(stringResource(R.string.assist_confirm_lan))
            }
        }
    }

    if (confirmForget) {
        AssistDialog(
            title = stringResource(R.string.assist_remove_key_title),
            confirmLabel = stringResource(R.string.assist_remove_key_confirm),
            onConfirm = ::forgetKey,
            onDismiss = { confirmForget = false },
            destructive = true,
        ) {
            DisclosureText(stringResource(R.string.assist_remove_key_body))
        }
    }

    if (confirmSwitch) {
        var ready by remember { mutableStateOf(false) }
        AssistDialog(
            title = stringResource(R.string.assist_start_new_title),
            confirmLabel = stringResource(R.string.assist_save_and_switch),
            confirmEnabled = ready,
            onConfirm = {
                confirmSwitch = false
                submit(SettingsAction.Save, keeping = true)
            },
            onDismiss = { confirmSwitch = false },
            dismissActionLabel = stringResource(R.string.assist_switch_without_saving),
            onDismissAction = {
                confirmSwitch = false
                submit(SettingsAction.Save, keeping = false)
            },
            dismissActionDestructive = true,
        ) {
            DisclosureText(stringResource(R.string.assist_switch_body))
            FilingDisclosure(session, true) { ready = it }
        }
    }

    if (confirmOff) {
        var ready by remember { mutableStateOf(false) }
        AssistDialog(
            title = stringResource(R.string.assist_turn_off_title),
            confirmEnabled = !unsaved || ready,
            confirmLabel = if (unsaved) {
                stringResource(R.string.assist_turn_off_save)
            } else {
                stringResource(R.string.assist_turn_off_confirm)
            },
            onConfirm = {
                confirmOff = false
                submit(SettingsAction.Disable, keeping = unsaved)
            },
            onDismiss = { confirmOff = false },
            destructive = !unsaved,
            dismissActionLabel = if (unsaved) stringResource(R.string.assist_turn_off_confirm) else null,
            onDismissAction = if (unsaved) {
                {
                    confirmOff = false
                    submit(SettingsAction.Disable, keeping = false)
                }
            } else {
                null
            },
            dismissActionDestructive = true,
        ) {
            if (unsaved) FilingDisclosure(session, true) { ready = it }
            DisclosureText(
                stringResource(if (unsaved) R.string.assist_turn_off_body_lost else R.string.assist_turn_off_body_kept),
            )
        }
    }

    keyPage?.let { url ->
        val pageHost = remember(url) { hostOf(url) }
        AssistDialog(
            title = stringResource(R.string.assist_key_page_title),
            confirmLabel = stringResource(R.string.assist_key_page_open),
            onConfirm = {
                keyPage = null
                try {
                    context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
                } catch (error: Throwable) {
                    failure = workspace.message(error)
                }
            },
            onDismiss = { keyPage = null },
        ) {
            DisclosureText(stringResource(R.string.assist_key_page_body, pageHost))
        }
    }

    val availableModels = check?.models.orEmpty()
    if (showModels && availableModels.isNotEmpty()) {
        ModelPicker(
            models = availableModels,
            model = model,
            onPick = { picked ->
                model = picked
                showModels = false
                view.feedback(Feedback.Selection)
            },
            onBack = { showModels = false },
        )
    }
}

@Composable
private fun SettingsSection(
    title: String?,
    footer: String? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = LocalBasaColors.current
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        if (!title.isNullOrBlank()) {
            Text(text = title, style = MaterialTheme.typography.labelLarge, color = colors.secondary)
        }
        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(12.dp).padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
            content = content,
        )
        if (!footer.isNullOrBlank()) {
            Text(text = footer, style = MaterialTheme.typography.bodySmall, color = colors.secondary)
        }
    }
}

@Composable
private fun ServiceChooser(selected: AssistantService?, locked: Boolean, onChoose: (AssistantService) -> Unit) {
    val colors = LocalBasaColors.current
    val hosted = listOf(
        AssistantService.OPEN_AI,
        AssistantService.CLAUDE,
        AssistantService.GEMINI,
        AssistantService.OPEN_ROUTER,
    )
    val own = listOf(AssistantService.OLLAMA, AssistantService.LM_STUDIO, AssistantService.OTHER)
    SettingsSection(
        title = stringResource(R.string.assist_service_hosted),
        footer = stringResource(R.string.assist_service_hosted_footer),
    ) {
        for (item in hosted) {
            ServiceRow(item, selected = item == selected, locked = locked, onChoose = onChoose)
        }
    }
    SettingsSection(
        title = stringResource(R.string.assist_service_own),
        footer = stringResource(R.string.assist_service_own_footer),
    ) {
        for (item in own) {
            ServiceRow(item, selected = item == selected, locked = locked, onChoose = onChoose)
        }
    }
}

@Composable
private fun ServiceRow(
    item: AssistantService,
    selected: Boolean,
    locked: Boolean,
    onChoose: (AssistantService) -> Unit,
) {
    val colors = LocalBasaColors.current
    val title = stringResource(serviceTitle(item))
    val detail = stringResource(serviceDetail(item))
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .clickable(enabled = !locked, role = Role.Button) { onChoose(item) }
            .semantics { contentDescription = "$title. $detail" },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                text = title,
                style = MaterialTheme.typography.bodyLarge,
                color = colors.ink,
            )
            Text(
                text = detail,
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
        }
        if (selected) {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                contentDescription = stringResource(R.string.assist_selected),
                tint = colors.accent,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}

@Composable
private fun ConnectionSection(
    service: AssistantService,
    entry: String,
    endpoint: String,
    secure: Boolean,
    locked: Boolean,
    savedKey: Boolean,
    keepKey: Boolean,
    hasKey: Boolean,
    key: String,
    endpointProblem: AssistantEndpointProblem?,
    failure: String?,
    onEntryChange: (String) -> Unit,
    onChangeService: () -> Unit,
    onKeyChange: (String) -> Unit,
    onReplaceKey: () -> Unit,
    onRemoveSavedKey: () -> Unit,
    onUseSavedKey: () -> Unit,
    onGetKey: () -> Unit,
) {
    val colors = LocalBasaColors.current
    SettingsSection(title = null) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = stringResource(serviceTitle(service)),
                style = MaterialTheme.typography.titleMedium,
                color = colors.ink,
                modifier = Modifier.weight(1f),
            )
            val changeLabel = stringResource(R.string.assist_change_service)
            TextButton(
                onClick = onChangeService,
                enabled = !locked,
                modifier = Modifier
                    .heightIn(min = 48.dp)
                    .semantics { contentDescription = changeLabel },
            ) {
                Text(stringResource(R.string.assist_change))
            }
        }
        if (service.address == null) {
            OutlinedTextField(
                value = entry,
                onValueChange = onEntryChange,
                modifier = Modifier.fillMaxWidth(),
                enabled = !locked,
                singleLine = true,
                label = {
                    Text(stringResource(
                        if (service == AssistantService.OTHER) R.string.assist_server_address
                        else R.string.assist_computer_address,
                    ))
                },
                placeholder = {
                    Text(stringResource(
                        if (service == AssistantService.OTHER) R.string.assist_address_hint_other
                        else R.string.assist_address_hint_local,
                    ))
                },
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri, imeAction = ImeAction.Done),
            )
            if (endpoint.isNotBlank() && endpointProblem != null) {
                Text(
                    text = endpointProblemMessage(androidx.compose.ui.platform.LocalContext.current, endpointProblem),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.danger,
                )
            }
        }
        if (endpoint.isNotBlank()) {
            Text(
                text = stringResource(R.string.assist_connect_to, endpoint),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
        }
        val hint = when (service) {
            AssistantService.OLLAMA -> stringResource(R.string.assist_ollama_hint)
            AssistantService.LM_STUDIO -> stringResource(R.string.assist_lmstudio_hint)
            AssistantService.OTHER -> stringResource(R.string.assist_other_hint)
            else -> null
        }
        if (hint != null) {
            Text(text = hint, style = MaterialTheme.typography.bodySmall, color = colors.secondary)
        }
        if (secure) {
            HorizontalDivider(color = colors.line)
            if (savedKey && keepKey) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = stringResource(R.string.assist_api_key),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        text = stringResource(R.string.assist_api_key_saved),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.ink,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    TextButton(
                        onClick = onReplaceKey,
                        enabled = !locked,
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) { Text(stringResource(R.string.assist_replace_key)) }
                    TextButton(
                        onClick = onRemoveSavedKey,
                        enabled = !locked,
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) { Text(stringResource(R.string.assist_remove_saved_key), color = colors.danger) }
                }
            } else {
                OutlinedTextField(
                    value = key,
                    onValueChange = onKeyChange,
                    modifier = Modifier.fillMaxWidth(),
                    enabled = !locked,
                    singleLine = true,
                    label = {
                        Text(stringResource(
                            if (service.isHosted) R.string.assist_api_key else R.string.assist_api_key_optional,
                        ))
                    },
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Go),
                )
                if (savedKey) {
                    TextButton(
                        onClick = onUseSavedKey,
                        enabled = !locked,
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) { Text(stringResource(R.string.assist_use_saved_key)) }
                }
                if (service.keyPageUrl != null) {
                    TextButton(
                        onClick = onGetKey,
                        enabled = !locked,
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) { Text(stringResource(R.string.assist_get_api_key)) }
                }
            }
        }
    }
}

@Composable
private fun ModelSection(
    service: AssistantService,
    host: String,
    model: String,
    check: FfiAssistantCheck?,
    enabled: Boolean,
    canCheck: Boolean,
    changed: Boolean,
    hasOriginal: Boolean,
    onModelChange: (String) -> Unit,
    onCheck: () -> Unit,
    onOpenModels: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val models = check?.models.orEmpty()
    val trimmed = model.trim()
    val result = check?.let { value ->
        val ready: Boolean
        val message: String
        if (value.models.isEmpty()) {
            ready = value.state == FfiAssistantCheckState.READY
            message = when (value.state) {
                FfiAssistantCheckState.READY -> stringResource(R.string.assist_check_connected)
                FfiAssistantCheckState.NOT_INSTALLED -> stringResource(R.string.assist_check_not_installed)
                FfiAssistantCheckState.NOT_SIGNED_IN -> stringResource(R.string.assist_check_not_signed_in)
                FfiAssistantCheckState.UNREACHABLE -> stringResource(R.string.assist_check_unreachable)
                FfiAssistantCheckState.REJECTED -> stringResource(R.string.assist_check_rejected)
            }
        } else if (trimmed.isEmpty()) {
            ready = true
            message = stringResource(R.string.assist_check_choose_model, value.models.size)
        } else if (value.models.contains(trimmed)) {
            ready = true
            message = stringResource(R.string.assist_check_ready)
        } else {
            ready = false
            message = stringResource(R.string.assist_check_missing_model, trimmed)
        }
        ready to message
    }
    val baseHint = if (service.isHosted) {
        stringResource(
            R.string.assist_check_connection_hint,
            host.ifBlank { stringResource(serviceTitle(service)) },
        )
    } else {
        stringResource(R.string.assist_check_connection_hint_other)
    }
    val footer = if (hasOriginal && changed) {
        baseHint + "\n" + stringResource(R.string.assist_another_service_warning)
    } else {
        baseHint
    }
    SettingsSection(
        title = stringResource(R.string.assist_model),
        footer = footer,
    ) {
        OutlinedButton(
            onClick = onCheck,
            enabled = canCheck,
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
        ) {
            Text(stringResource(R.string.assist_check_connection))
        }
        if (result != null) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Icon(
                    imageVector = ImageVector.vectorResource(
                        if (result.first) R.drawable.foundation_ic_check else R.drawable.foundation_ic_close,
                    ),
                    contentDescription = null,
                    tint = if (result.first) colors.sage else colors.warning,
                    modifier = Modifier.size(20.dp),
                )
                Text(
                    text = result.second,
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.ink,
                )
            }
        }
        if (models.isNotEmpty()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .clickable(enabled = enabled, role = Role.Button, onClick = onOpenModels),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = stringResource(R.string.assist_model),
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.secondary,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = trimmed.ifEmpty { stringResource(R.string.assist_model_choose) },
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        } else {
            OutlinedTextField(
                value = model,
                onValueChange = onModelChange,
                modifier = Modifier.fillMaxWidth(),
                enabled = enabled,
                singleLine = true,
                label = { Text(stringResource(R.string.assist_model_name)) },
            )
        }
    }
}

@Composable
private fun PrivacySection(host: String, secure: Boolean, endpoint: String) {
    val colors = LocalBasaColors.current
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            text = stringResource(R.string.assist_privacy),
            style = MaterialTheme.typography.labelLarge,
            color = colors.secondary,
        )
        if (host.isNotEmpty()) {
            Text(
                text = stringResource(R.string.assist_privacy_host, host),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
        }
        if (secure) {
            Text(
                text = stringResource(R.string.assist_privacy_key),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
        } else if (endpoint.isNotEmpty()) {
            Text(
                text = stringResource(R.string.assist_privacy_insecure),
                style = MaterialTheme.typography.bodySmall,
                color = colors.warning,
            )
        }
    }
}

@Composable
private fun ModelPicker(
    models: List<String>,
    model: String,
    onPick: (String) -> Unit,
    onBack: () -> Unit,
) {
    val colors = LocalBasaColors.current
    var query by remember { mutableStateOf("") }
    val term = query.trim()
    val sorted = remember(models) { models.sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it }) }
    val filtered = remember(sorted, term) {
        if (term.isEmpty()) sorted else sorted.filter { it.contains(term, ignoreCase = true) }
    }
    Dialog(
        onDismissRequest = onBack,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Surface(Modifier.fillMaxSize(), color = colors.canvas) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .windowInsetsPadding(WindowInsets.safeDrawing)
                    .imePadding(),
            ) {
                AssistantTopBar(
                    title = stringResource(R.string.assist_model_title),
                    onBack = onBack,
                    backLabel = stringResource(R.string.assist_close),
                )
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                    singleLine = true,
                    placeholder = { Text(stringResource(R.string.assist_find_model)) },
                    leadingIcon = {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_search),
                            contentDescription = null,
                        )
                    },
                )
                LazyColumn(Modifier.fillMaxSize()) {
                    items(filtered) { name ->
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 48.dp)
                                .clickable(role = Role.Button) { onPick(name) }
                                .padding(horizontal = 20.dp, vertical = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                text = name,
                                style = MaterialTheme.typography.bodyLarge,
                                color = colors.ink,
                                modifier = Modifier.weight(1f),
                            )
                            if (name == model) {
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                                    contentDescription = stringResource(R.string.assist_selected),
                                    tint = colors.accent,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                        }
                    }
                    if (term.isNotEmpty() && sorted.none { it == term }) {
                        item(key = "\u0000use-typed") {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .heightIn(min = 48.dp)
                                    .clickable(role = Role.Button) { onPick(term) }
                                    .padding(horizontal = 20.dp, vertical = 8.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    text = stringResource(R.string.assist_use_typed_model, term),
                                    style = MaterialTheme.typography.bodyLarge,
                                    color = colors.accent,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun hostOf(url: String): String =
    runCatching { Uri.parse(url).host }.getOrNull().orEmpty().ifBlank { url }

private tailrec fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}
