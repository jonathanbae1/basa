package dev.basa.android.assistant

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.capture.PagePicker
import dev.basa.android.settings.IconRowInset
import dev.basa.android.settings.SettingsActionRow
import dev.basa.android.settings.SettingsGroup
import dev.basa.android.settings.SettingsInfoRow
import dev.basa.android.settings.SettingsToggleRow
import dev.basa.android.settings.dividerInset
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiAssistantEdit
import uniffi.basa_ffi.FfiAssistantEditState
import uniffi.basa_ffi.FfiAssistantOrigin
import uniffi.basa_ffi.FfiUpkeepScope

@Composable
internal fun AssistantUpkeep(w: Workspace, pageId: String?) {
    val session = w.assistant
    val rules = session.upkeep
    val review = session.review
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var selectedId by rememberSaveable { mutableStateOf<String?>(pageId) }
    var showPicker by remember { mutableStateOf(false) }
    var confirmRun by remember { mutableStateOf(false) }
    var detail by remember { mutableStateOf<FfiAssistantEdit?>(null) }
    var keyPresent by remember { mutableStateOf<Boolean?>(null) }

    val selected = w.page(selectedId)
    val config = session.provider

    fun loadFor(id: String?) {
        val resolved = w.page(id)?.takeIf { it.hasFile }?.id
        scope.launch { rules.load(resolved) }
    }

    LaunchedEffect(Unit) {
        loadFor(selectedId ?: pageId)
        try {
            review.load(null)
        } catch (cancel: kotlinx.coroutines.CancellationException) {
            throw cancel
        } catch (_: Throwable) {
            // The review state holds any failure for the suggestion list.
        }
    }
    LaunchedEffect(confirmRun, config?.baseUrl) {
        if (confirmRun && config != null) {
            keyPresent = try {
                session.settings.hasSavedKey(config.baseUrl)
            } catch (_: Throwable) {
                null
            }
        }
    }

    fun value(target: FfiUpkeepScope): Boolean? = rules.rules.firstOrNull { it.scope == target }?.on

    fun save(target: FfiUpkeepScope, on: Boolean?) {
        scope.launch { rules.set(target, on) }
    }

    val wholeOn = value(FfiUpkeepScope.Vault) == true
    val overrides = rules.rules.filter { it.scope != FfiUpkeepScope.Vault }
    val suggestions = review.items.filter {
        it.origin == FfiAssistantOrigin.UPKEEP && it.state == FfiAssistantEditState.PROPOSED
    }
    val runFailure = assistantFailureMessage(context, rules.runFailure)
    val loadFailure = assistantFailureMessage(context, rules.failure)

    val ruleEnabled = !rules.busy && rules.ready && !rules.loading

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(start = Space.screen, end = Space.screen, bottom = Space.end),
        verticalArrangement = Arrangement.spacedBy(Space.section),
    ) {
        SettingsGroup(footer = stringResource(R.string.assist_upkeep_explainer)) {
            SettingsToggleRow(
                title = stringResource(R.string.assist_upkeep_whole),
                checked = wholeOn,
                enabled = ruleEnabled,
                onChange = { save(FfiUpkeepScope.Vault, it) },
            )
        }

        SettingsGroup(
            footer = if (selected?.hasFile == true) {
                stringResource(if (rules.pageEnabled) R.string.assist_upkeep_page_on else R.string.assist_upkeep_page_off)
            } else {
                null
            },
        ) {
            SettingsActionRow(
                title = stringResource(R.string.assist_upkeep_page_or_folder),
                icon = R.drawable.foundation_ic_search,
                value = selected?.title ?: stringResource(R.string.assist_upkeep_choose),
                chevron = true,
                enabled = ruleEnabled,
                onClick = { showPicker = true },
            )
            if (selected != null) {
                RulePicker(
                    title = stringResource(R.string.assist_upkeep_page_subpages),
                    kind = RuleKind.Folder,
                    value = value(FfiUpkeepScope.Folder(selected.id)),
                    enabled = ruleEnabled,
                    onChoose = { save(FfiUpkeepScope.Folder(selected.id), it) },
                )
                if (selected.hasFile) {
                    RulePicker(
                        title = stringResource(R.string.assist_upkeep_page_only),
                        kind = RuleKind.Page,
                        value = value(FfiUpkeepScope.Page(selected.id)),
                        enabled = ruleEnabled,
                        onChoose = { save(FfiUpkeepScope.Page(selected.id), it) },
                    )
                }
            }
        }

        if (overrides.isNotEmpty()) {
            SettingsGroup(
                title = stringResource(R.string.assist_upkeep_overrides),
                footer = stringResource(R.string.assist_upkeep_override_hint),
            ) {
                for (rule in overrides) {
                    RulePicker(
                        title = rule.title,
                        kind = if (rule.scope is FfiUpkeepScope.Folder) RuleKind.Folder else RuleKind.Page,
                        value = rule.on,
                        enabled = ruleEnabled,
                        onChoose = { save(rule.scope, it) },
                    )
                }
            }
        }

        Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
            if (rules.loading) {
                DelayedActivityMark(ActivityKind.Waiting, label = stringResource(R.string.assist_upkeep_loading_rules))
            }
            if (rules.busy) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.inline),
                ) {
                    ActivityMark(if (rules.stopping) ActivityKind.Waiting else ActivityKind.Thinking)
                    Text(
                        text = if (rules.stopping) {
                            stringResource(R.string.assist_stopping)
                        } else {
                            assistantProgressText(context, rules.progress, R.string.assist_connecting)
                        },
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.ink,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(
                        onClick = { rules.stop() },
                        enabled = !rules.stopping,
                        contentPadding = PaddingValues(start = Space.inline),
                    ) {
                        Text(stringResource(R.string.assist_stop))
                    }
                }
            } else if (config != null) {
                GlassButton(
                    text = stringResource(R.string.assist_upkeep_check),
                    modifier = Modifier.fillMaxWidth(),
                    prominent = true,
                    enabled = rules.ready && !rules.loading && rules.rules.any { it.on },
                    minHeight = 48.dp,
                    onClick = { confirmRun = true },
                )
            } else {
                Text(
                    text = stringResource(R.string.assist_upkeep_need_model),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
            if (runFailure != null) {
                Text(
                    text = runFailure,
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.danger,
                )
            }
            if (loadFailure != null) {
                Text(
                    text = loadFailure,
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.danger,
                )
                if (!rules.ready) {
                    TextButton(onClick = { loadFor(selectedId ?: pageId) }, contentPadding = PaddingValues()) {
                        Text(stringResource(R.string.assist_upkeep_reload))
                    }
                }
            }
        }

        if (suggestions.isNotEmpty()) {
            SettingsGroup(title = stringResource(R.string.assist_upkeep_suggestions)) {
                for (edit in suggestions) {
                    AssistantEditRow(edit = edit, enabled = !rules.busy) { detail = it }
                }
            }
        }

        rules.report?.let { report ->
            SettingsGroup(
                title = stringResource(R.string.assist_upkeep_last_check),
                footer = report.notices.joinToString("\n").ifEmpty { null },
            ) {
                SettingsInfoRow(title = stringResource(R.string.assist_upkeep_checked), value = report.checked.toString())
                SettingsInfoRow(title = stringResource(R.string.assist_upkeep_waiting), value = report.waiting.toString())
            }
        }
    }

    if (confirmRun) {
        val active = config
        if (active == null) {
            confirmRun = false
        } else {
            AssistDialog(
                title = stringResource(R.string.assist_confirm_upkeep_title),
                confirmLabel = stringResource(R.string.assist_confirm_send_review),
                onConfirm = {
                    confirmRun = false
                    rules.run()
                },
                onDismiss = { confirmRun = false },
            ) {
                DisclosureHeading(stringResource(R.string.assist_confirm_destination))
                DisclosureText(stringResource(R.string.assist_confirm_destination_line, active.baseUrl, active.model))
                keyPresent?.let { present ->
                    DisclosureHeading(stringResource(R.string.assist_confirm_key))
                    DisclosureText(
                        stringResource(
                            if (present) R.string.assist_confirm_key_saved else R.string.assist_confirm_key_none,
                        ),
                    )
                }
                DisclosureHeading(stringResource(R.string.assist_confirm_scope))
                val wholeLabel = stringResource(R.string.assist_confirm_upkeep_scope_vault)
                val onText = stringResource(R.string.assist_upkeep_on)
                val offText = stringResource(R.string.assist_upkeep_off)
                DisclosureText(
                    stringResource(R.string.assist_confirm_upkeep_scope_line, wholeLabel, if (wholeOn) onText else offText),
                )
                for (rule in overrides) {
                    DisclosureText(
                        stringResource(
                            R.string.assist_confirm_upkeep_scope_line,
                            rule.title,
                            if (rule.on) onText else offText,
                        ),
                    )
                }
                DisclosureText(stringResource(R.string.assist_confirm_upkeep_body, transmissionNotice(active)))
                DisclosureText(stringResource(R.string.assist_confirm_upkeep_no_lookups))
                DisclosureText(stringResource(R.string.assist_confirm_upkeep_cost))
                val service = AssistantService.matching(active.baseUrl).first
                if (service.isHosted) {
                    DisclosureText(
                        stringResource(
                            R.string.assist_confirm_show_hosted_terms,
                            stringResource(serviceTitle(service)),
                        ),
                    )
                }
                if (service == AssistantService.OPEN_ROUTER || service == AssistantService.OTHER) {
                    DisclosureText(stringResource(R.string.assist_confirm_gateway_terms))
                }
                if (isInsecureBase(active.baseUrl)) {
                    DisclosureText(stringResource(R.string.assist_confirm_lan))
                }
            }
        }
    }

    if (showPicker) {
        Dialog(
            onDismissRequest = { showPicker = false },
            properties = DialogProperties(usePlatformDefaultWidth = false),
        ) {
            Surface(Modifier.fillMaxSize(), color = colors.canvas) {
                Column(
                    modifier = Modifier
                        .fillMaxSize()
                        .windowInsetsPadding(WindowInsets.safeDrawing)
                        .imePadding()
                        .padding(top = Space.group),
                ) {
                    AssistantTopBar(
                        title = stringResource(R.string.assist_upkeep_page_or_folder),
                        onBack = { showPicker = false },
                        backLabel = stringResource(R.string.assist_back),
                    )
                    PagePicker(
                        w = w,
                        selected = setOfNotNull(selectedId),
                        allowRoot = false,
                        onPick = { id ->
                            if (id != null) {
                                selectedId = id
                                showPicker = false
                                loadFor(id)
                            }
                        },
                    )
                }
            }
        }
    }

    detail?.let { opened ->
        AssistantEditDetailDialog(
            workspace = w,
            review = review,
            opened = opened,
            onClose = { detail = null },
        )
    }
}

private enum class RuleKind { Folder, Page }

@Composable
private fun RulePicker(
    title: String,
    kind: RuleKind,
    value: Boolean?,
    enabled: Boolean,
    onChoose: (Boolean?) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    val label = when (value) {
        null -> stringResource(R.string.assist_upkeep_inherit)
        true -> stringResource(R.string.assist_upkeep_on)
        false -> stringResource(R.string.assist_upkeep_off)
    }
    Box(Modifier.dividerInset(IconRowInset)) {
        SettingsActionRow(
            title = title,
            icon = if (kind == RuleKind.Folder) R.drawable.foundation_ic_folder else R.drawable.foundation_ic_doc,
            value = label,
            enabled = enabled,
            onClick = { open = true },
        )
        BasaDropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.assist_upkeep_inherit)) },
                onClick = {
                    open = false
                    if (value != null) onChoose(null)
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.assist_upkeep_on)) },
                onClick = {
                    open = false
                    if (value != true) onChoose(true)
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.assist_upkeep_off)) },
                onClick = {
                    open = false
                    if (value != false) onChoose(false)
                },
            )
        }
    }
}
