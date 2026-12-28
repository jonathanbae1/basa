package dev.basa.android.assistant

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.capture.PagePicker
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.surfaceCard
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

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(12.dp).padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = stringResource(R.string.assist_upkeep_whole),
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                Switch(
                    checked = wholeOn,
                    onCheckedChange = { save(FfiUpkeepScope.Vault, it) },
                    enabled = !rules.busy && rules.ready && !rules.loading,
                )
            }
            Text(
                text = stringResource(R.string.assist_upkeep_explainer),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
        }

        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(12.dp).padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .clickable(
                        enabled = !rules.busy && rules.ready && !rules.loading,
                        role = Role.Button,
                    ) { showPicker = true },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = stringResource(R.string.assist_upkeep_page_or_folder),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = selected?.let { it.title } ?: stringResource(R.string.assist_upkeep_choose),
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (selected != null) {
                RulePicker(
                    title = stringResource(R.string.assist_upkeep_page_subpages),
                    kind = RuleKind.Folder,
                    value = value(FfiUpkeepScope.Folder(selected.id)),
                    enabled = !rules.busy && rules.ready && !rules.loading,
                    onChoose = { save(FfiUpkeepScope.Folder(selected.id), it) },
                )
                if (selected.hasFile) {
                    RulePicker(
                        title = stringResource(R.string.assist_upkeep_page_only),
                        kind = RuleKind.Page,
                        value = value(FfiUpkeepScope.Page(selected.id)),
                        enabled = !rules.busy && rules.ready && !rules.loading,
                        onChoose = { save(FfiUpkeepScope.Page(selected.id), it) },
                    )
                    Text(
                        text = stringResource(
                            if (rules.pageEnabled) R.string.assist_upkeep_page_on else R.string.assist_upkeep_page_off,
                        ),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                }
            }
        }

        if (overrides.isNotEmpty()) {
            Column(
                modifier = Modifier.fillMaxWidth().surfaceCard(12.dp).padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    text = stringResource(R.string.assist_upkeep_overrides),
                    style = MaterialTheme.typography.labelLarge,
                    color = colors.secondary,
                )
                for (rule in overrides) {
                    val kind = if (rule.scope is FfiUpkeepScope.Folder) RuleKind.Folder else RuleKind.Page
                    RulePicker(
                        title = rule.title,
                        kind = kind,
                        value = rule.on,
                        hint = stringResource(R.string.assist_upkeep_override_hint),
                        enabled = !rules.busy && rules.ready && !rules.loading,
                        onChoose = { save(rule.scope, it) },
                    )
                }
            }
        }

        Column(
            modifier = Modifier.fillMaxWidth().surfaceCard(12.dp).padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            if (rules.loading) {
                DelayedActivityMark(ActivityKind.Waiting, label = stringResource(R.string.assist_upkeep_loading_rules))
            }
            if (rules.busy) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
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
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) {
                        Text(stringResource(R.string.assist_stop))
                    }
                }
            } else if (config != null) {
                OutlinedButton(
                    onClick = { confirmRun = true },
                    enabled = rules.ready && !rules.loading && rules.rules.any { it.on },
                    modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                ) {
                    Text(stringResource(R.string.assist_upkeep_check))
                }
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
                    TextButton(
                        onClick = { loadFor(selectedId ?: pageId) },
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) {
                        Text(stringResource(R.string.assist_upkeep_reload))
                    }
                }
            }
        }

        if (suggestions.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    text = stringResource(R.string.assist_upkeep_suggestions),
                    style = MaterialTheme.typography.labelLarge,
                    color = colors.secondary,
                )
                for (edit in suggestions) {
                    AssistantEditRow(edit = edit, enabled = !rules.busy) { detail = it }
                    HorizontalDivider(color = colors.line)
                }
            }
        }

        rules.report?.let { report ->
            Column(
                modifier = Modifier.fillMaxWidth().surfaceCard(12.dp).padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = stringResource(R.string.assist_upkeep_last_check),
                    style = MaterialTheme.typography.labelLarge,
                    color = colors.secondary,
                )
                Row {
                    Text(
                        text = stringResource(R.string.assist_upkeep_checked),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        text = report.checked.toString(),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.ink,
                    )
                }
                Row {
                    Text(
                        text = stringResource(R.string.assist_upkeep_waiting),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                        modifier = Modifier.weight(1f),
                    )
                    Text(
                        text = report.waiting.toString(),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.ink,
                    )
                }
                for (notice in report.notices) {
                    Text(
                        text = notice,
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                }
            }
        }
        Spacer(Modifier.padding(vertical = 8.dp))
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
                        .imePadding(),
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
    hint: String? = null,
    onChoose: (Boolean?) -> Unit,
) {
    val colors = LocalBasaColors.current
    var open by remember { mutableStateOf(false) }
    val label = when (value) {
        null -> stringResource(R.string.assist_upkeep_inherit)
        true -> stringResource(R.string.assist_upkeep_on)
        false -> stringResource(R.string.assist_upkeep_off)
    }
    Column {
        Box {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .clickable(enabled = enabled, role = Role.Button) { open = true },
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(
                    imageVector = ImageVector.vectorResource(
                        if (kind == RuleKind.Folder) R.drawable.foundation_ic_folder else R.drawable.foundation_ic_doc,
                    ),
                    contentDescription = null,
                    tint = colors.secondary,
                    modifier = Modifier.size(20.dp),
                )
                Spacer(Modifier.width(10.dp))
                Text(
                    text = title,
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    text = label,
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
            DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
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
        if (hint != null) {
            Text(
                text = hint,
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
        }
    }
}
