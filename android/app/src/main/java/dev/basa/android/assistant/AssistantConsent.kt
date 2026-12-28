package dev.basa.android.assistant

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.ui.Alignment
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.LocalBasaColors
import uniffi.basa_ffi.FfiAssistantConfig
import uniffi.basa_ffi.FfiAssistantOperation
import uniffi.basa_ffi.FfiAssistantRole
import uniffi.basa_ffi.FfiAssistantScope

/** A scrollable confirmation so long prompts, pages and disclosures can always be read in full. */
@Composable
internal fun AssistDialog(
    title: String,
    confirmLabel: String,
    onConfirm: () -> Unit,
    onDismiss: () -> Unit,
    confirmEnabled: Boolean = true,
    destructive: Boolean = false,
    dismissLabel: String? = null,
    dismissActionLabel: String? = null,
    dismissActionDestructive: Boolean = false,
    onDismissAction: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    val colors = LocalBasaColors.current
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column(
                modifier = Modifier
                    .heightIn(max = 420.dp)
                    .verticalScroll(rememberScrollState()),
            ) {
                content()
                if (onDismissAction != null && dismissActionLabel != null) {
                    TextButton(
                        onClick = onDismissAction,
                        modifier = Modifier.padding(top = 8.dp),
                    ) {
                        Text(
                            text = dismissActionLabel,
                            color = if (dismissActionDestructive) colors.danger else colors.accent,
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onConfirm, enabled = confirmEnabled) {
                Text(
                    text = confirmLabel,
                    color = if (destructive) colors.danger else colors.accent,
                )
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(dismissLabel ?: stringResource(R.string.assist_cancel))
            }
        },
    )
}

@Composable
internal fun DisclosureHeading(text: String) {
    Text(
        text = text,
        style = MaterialTheme.typography.labelLarge,
        color = LocalBasaColors.current.secondary,
        modifier = Modifier.padding(top = 10.dp, bottom = 2.dp),
    )
}

@Composable
internal fun DisclosureText(text: String) {
    Text(
        text = text,
        style = MaterialTheme.typography.bodyMedium,
        color = LocalBasaColors.current.ink,
        modifier = Modifier.padding(bottom = 4.dp),
    )
}

/** What a vault write may reach: the configured hub, or only this device until sync is enabled. */
@Composable
internal fun VaultWriteNotice(workspace: Workspace, mentionPartialFiles: Boolean = false) {
    val sync by workspace.sync.state.collectAsState()
    val hub = sync.configuration?.url
    DisclosureText(
        text = if (hub != null) {
            stringResource(R.string.assist_confirm_sync_hub, hub)
        } else {
            stringResource(R.string.assist_confirm_sync_device)
        },
    )
    if (mentionPartialFiles) {
        DisclosureText(stringResource(R.string.assist_confirm_sync_partial_files))
    }
}

/** Server and model, with the unencrypted warning when the base is plain HTTP. */
@Composable
internal fun transmissionNotice(config: FfiAssistantConfig): String {
    val notice = stringResource(R.string.assist_transmission_notice, config.baseUrl, config.model)
    val insecure = config.baseUrl.startsWith("http://", ignoreCase = true)
    return if (insecure) notice + "\n" + stringResource(R.string.assist_transmission_insecure) else notice
}

/** Whether a base address is plain HTTP, so callers can add the local-network warning. */
internal fun isInsecureBase(baseUrl: String): Boolean = baseUrl.startsWith("http://", ignoreCase = true)

/** Localized message for a failed assistant operation; core detail is shown after the label when present. */
internal fun assistantFailureMessage(context: android.content.Context, failure: AssistantFailure?): String? {
    if (failure == null) return null
    val base = context.getString(
        when (failure.kind) {
            AssistantFailureKind.CANCELLED -> R.string.assist_error_cancelled
            AssistantFailureKind.EDIT_NOT_FOUND -> R.string.assist_error_edit_not_found
            AssistantFailureKind.NOT_SET_UP -> R.string.assist_error_not_set_up
            AssistantFailureKind.PROVIDER -> R.string.assist_error_provider
            AssistantFailureKind.STALE -> R.string.assist_error_stale
            AssistantFailureKind.VAULT -> R.string.assist_error_vault
            AssistantFailureKind.STALE_CONFIG -> R.string.assist_error_stale_config
            AssistantFailureKind.MISSING_ROOT -> R.string.assist_error_missing_root
            AssistantFailureKind.NO_MODEL -> R.string.assist_error_no_model
            AssistantFailureKind.FOREIGN -> R.string.assist_error_foreign
            AssistantFailureKind.BUSY -> R.string.assist_error_busy
            AssistantFailureKind.REPLACE_NOT_ALLOWED -> R.string.assist_error_replace_not_allowed
            AssistantFailureKind.KEY_UNAVAILABLE -> R.string.assist_key_unavailable
            AssistantFailureKind.KEY_MISMATCH -> R.string.assist_error_key_mismatch
            AssistantFailureKind.KEY_RESTORE_FAILED -> R.string.assist_error_key_restore
            AssistantFailureKind.HISTORY_FAILED -> R.string.assist_error_history
            AssistantFailureKind.SAVE_FAILED -> R.string.assist_error_save
            AssistantFailureKind.GENERIC -> R.string.assist_error_generic
        },
    )
    val detail = failure.detail?.trim().orEmpty()
    return if (detail.isEmpty()) base else "$base\n$detail"
}

internal fun settingsProblemMessage(
    context: android.content.Context,
    problem: AssistantSettingsProblem,
    detail: String? = null,
): String {
    val base = context.getString(
        when (problem) {
            AssistantSettingsProblem.ADDRESS_INVALID -> R.string.assist_address_error
            AssistantSettingsProblem.HTTPS_REQUIRED -> R.string.assist_settings_error_https
            AssistantSettingsProblem.KEY_REQUIRES_HTTPS -> R.string.assist_settings_error_https
            AssistantSettingsProblem.INVALID_KEY -> R.string.assist_settings_error_invalid_key
            AssistantSettingsProblem.MISSING_KEY -> R.string.assist_settings_error_missing_key
            AssistantSettingsProblem.NO_MODEL -> R.string.assist_settings_error_no_model
            AssistantSettingsProblem.UNSUPPORTED_PROVIDER -> R.string.assist_settings_error_provider
            AssistantSettingsProblem.KEY_UNAVAILABLE -> R.string.assist_key_unavailable
            AssistantSettingsProblem.KEY_MISMATCH -> R.string.assist_error_key_mismatch
            AssistantSettingsProblem.KEY_RESTORE_FAILED -> R.string.assist_error_key_restore
            AssistantSettingsProblem.FAILED -> R.string.assist_error_generic
        },
    )
    val extra = detail?.trim().orEmpty()
    return if (extra.isEmpty()) base else "$base\n$extra"
}

internal fun settingsFailureMessage(context: android.content.Context, error: Throwable): String = when (error) {
    is AssistantSettingsException -> settingsProblemMessage(context, error.problem, error.detail)
    else -> {
        val raw = error.message
        if (raw.isNullOrBlank() || raw == "Unavailable" || raw == "Not open") {
            context.getString(R.string.assist_key_unavailable)
        } else {
            raw
        }
    }
}

internal fun endpointProblemMessage(context: android.content.Context, problem: AssistantEndpointProblem): String =
    context.getString(
        when (problem) {
            AssistantEndpointProblem.MISSING -> R.string.assist_endpoint_missing
            AssistantEndpointProblem.BAD_SCHEME -> R.string.assist_endpoint_bad_scheme
            AssistantEndpointProblem.USER_INFO -> R.string.assist_endpoint_user_info
            AssistantEndpointProblem.QUERY -> R.string.assist_endpoint_query
            AssistantEndpointProblem.FRAGMENT -> R.string.assist_endpoint_fragment
            AssistantEndpointProblem.CONTROL -> R.string.assist_endpoint_control
            AssistantEndpointProblem.BAD_HOST -> R.string.assist_endpoint_bad_host
            AssistantEndpointProblem.HTTP_NOT_LOCAL -> R.string.assist_endpoint_http_local
            AssistantEndpointProblem.KEY_ON_HTTP -> R.string.assist_endpoint_key_http
        },
    )

internal fun operationLabel(operation: FfiAssistantOperation): Int = when (operation) {
    FfiAssistantOperation.TEXT -> R.string.assist_op_text
    FfiAssistantOperation.CREATE -> R.string.assist_op_create
    FfiAssistantOperation.RENAME -> R.string.assist_op_rename
    FfiAssistantOperation.MOVE -> R.string.assist_op_move
    FfiAssistantOperation.PROPERTIES -> R.string.assist_op_properties
    FfiAssistantOperation.PERSONAL_TASK -> R.string.assist_op_personal_task
}

internal fun serviceTitle(service: AssistantService): Int = when (service) {
    AssistantService.OPEN_AI -> R.string.assist_service_openai_title
    AssistantService.CLAUDE -> R.string.assist_service_claude_title
    AssistantService.GEMINI -> R.string.assist_service_gemini_title
    AssistantService.OPEN_ROUTER -> R.string.assist_service_openrouter_title
    AssistantService.OLLAMA -> R.string.assist_service_ollama_title
    AssistantService.LM_STUDIO -> R.string.assist_service_lmstudio_title
    AssistantService.OTHER -> R.string.assist_service_other_title
}

internal fun serviceDetail(service: AssistantService): Int = when (service) {
    AssistantService.OPEN_AI -> R.string.assist_service_openai_detail
    AssistantService.CLAUDE -> R.string.assist_service_claude_detail
    AssistantService.GEMINI -> R.string.assist_service_gemini_detail
    AssistantService.OPEN_ROUTER -> R.string.assist_service_openrouter_detail
    AssistantService.OLLAMA, AssistantService.LM_STUDIO -> R.string.assist_service_local_detail
    AssistantService.OTHER -> R.string.assist_service_other_detail
}

/** Top bar shared by the assistant sheet and its child panels; the screen root owns window insets. */
@Composable
internal fun AssistantTopBar(
    title: String,
    subtitle: String? = null,
    onBack: (() -> Unit)? = null,
    backLabel: String? = null,
    enabled: Boolean = true,
    actions: @Composable RowScope.() -> Unit = {},
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 4.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (onBack != null) {
            IconButton(onClick = onBack, enabled = enabled, modifier = Modifier.size(48.dp)) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                    contentDescription = backLabel ?: stringResource(R.string.assist_back),
                )
            }
        } else {
            Spacer(Modifier.width(12.dp))
        }
        Column(Modifier.weight(1f).padding(horizontal = 4.dp)) {
            Text(
                text = title,
                style = MaterialTheme.typography.titleMedium,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (!subtitle.isNullOrBlank()) {
                Text(
                    text = subtitle,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically, content = actions)
    }
}

internal fun assistantDate(ms: ULong): String {
    val format = java.text.DateFormat.getDateTimeInstance(
        java.text.DateFormat.MEDIUM,
        java.text.DateFormat.SHORT,
    )
    return format.format(java.util.Date(ms.toLong()))
}

/** The confirmation shown before every assistant request, with the frozen preview it will send. */
@Composable
internal fun AssistantSendConsent(
    workspace: Workspace,
    sent: Sent,
    once: Boolean,
    hadCalendar: Boolean,
    hasSavedKey: Boolean?,
    onDismiss: () -> Unit,
    onConfirm: () -> Unit,
) {
    val activeBase = sent.config.baseUrl
    val activeModel = sent.config.model
    val service = AssistantService.matching(activeBase).first
    val confirmLabel = when {
        !sent.allowEdits -> stringResource(R.string.assist_send_read_only)
        sent.proposeOnly -> stringResource(R.string.assist_send_suggestions)
        else -> stringResource(R.string.assist_confirm_send)
    }
    AssistDialog(
        title = stringResource(R.string.assist_send_title),
        confirmLabel = confirmLabel,
        onConfirm = onConfirm,
        onDismiss = onDismiss,
    ) {
        DisclosureHeading(stringResource(R.string.assist_confirm_prompt))
        DisclosureText(sent.prompt.ifBlank { stringResource(R.string.assist_confirm_prompt_empty) })
        if (sent.replaceLast) {
            DisclosureText(stringResource(R.string.assist_replace_turn_body))
        }
        if (sent.history.isNotEmpty()) {
            DisclosureHeading(stringResource(R.string.assist_confirm_prior))
            for (turn in sent.history) {
                val role = stringResource(
                    if (turn.role == FfiAssistantRole.PERSON) {
                        R.string.assist_role_person
                    } else {
                        R.string.assist_role_assistant
                    },
                )
                DisclosureText(stringResource(R.string.assist_role_line, role, turn.text))
            }
        }
        if (sent.historyOmitted) {
            DisclosureText(stringResource(R.string.assist_confirm_history_omitted))
        }
        DisclosureHeading(stringResource(R.string.assist_confirm_scope))
        DisclosureText(
            stringResource(
                if (sent.scope == FfiAssistantScope.WORKSPACE) {
                    R.string.assist_confirm_scope_workspace
                } else {
                    R.string.assist_confirm_scope_provided
                },
            ),
        )
        val connected = sent.addedPageIds
        val roots = (listOfNotNull(sent.pageId) + connected).distinct()
        if (roots.isNotEmpty()) {
            DisclosureHeading(stringResource(R.string.assist_confirm_pages))
            for (rootId in roots) {
                val root = workspace.page(rootId)
                DisclosureText(root?.title ?: rootId)
                if (rootId in connected) {
                    val descendants = workspace.descendants(rootId).filter { it.id != rootId }
                    if (descendants.isNotEmpty()) {
                        val names = descendants.take(12).joinToString(", ") { it.title }
                        val suffix = if (descendants.size > 12) {
                            " " + stringResource(R.string.assist_confirm_more_pages, descendants.size - 12)
                        } else {
                            ""
                        }
                        DisclosureText("↳ $names$suffix")
                    }
                }
            }
        }
        if (!sent.selection.isNullOrEmpty()) {
            DisclosureHeading(stringResource(R.string.assist_confirm_context))
            DisclosureText(sent.selection)
        }
        if (hadCalendar || sent.events.isNotEmpty()) {
            DisclosureHeading(stringResource(R.string.assist_confirm_calendar))
            if (sent.events.isEmpty()) {
                DisclosureText(stringResource(R.string.assist_confirm_calendar_none))
            } else {
                DisclosureText(stringResource(R.string.assist_calendar_events, sent.events.size))
                for (event in sent.events) {
                    DisclosureText(
                        stringResource(
                            R.string.assist_calendar_row,
                            event.title,
                            event.start,
                            event.end,
                            event.calendar,
                        ),
                    )
                }
            }
        }
        DisclosureHeading(stringResource(R.string.assist_confirm_destination))
        DisclosureText(stringResource(R.string.assist_confirm_destination_line, activeBase, activeModel))
        if (hasSavedKey != null) {
            DisclosureHeading(stringResource(R.string.assist_confirm_key))
            DisclosureText(
                stringResource(
                    if (hasSavedKey) R.string.assist_confirm_key_saved else R.string.assist_confirm_key_none,
                ),
            )
        }
        DisclosureText(transmissionNotice(sent.config))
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
        if (isInsecureBase(activeBase)) {
            DisclosureText(stringResource(R.string.assist_confirm_lan))
        }
        DisclosureHeading(stringResource(R.string.assist_access))
        DisclosureText(
            stringResource(
                when {
                    !sent.allowEdits -> R.string.assist_confirm_access_answers
                    sent.proposeOnly -> R.string.assist_confirm_access_review
                    sent.scope == FfiAssistantScope.WORKSPACE -> R.string.assist_confirm_access_workspace_direct
                    once -> R.string.assist_confirm_access_direct_once
                    else -> R.string.assist_confirm_access_direct_chat
                },
            ),
        )
        if (sent.allowEdits && !sent.proposeOnly) {
            VaultWriteNotice(workspace)
        }
        DisclosureText(stringResource(R.string.assist_confirm_cost))
    }
}

/** Localizes the short status lines the core reports while a request runs. */
internal fun assistantProgressText(context: android.content.Context, raw: String?, fallbackRes: Int): String {
    val line = raw?.trim().orEmpty()
    if (line.isEmpty()) return context.getString(fallbackRes)
    return when {
        line == "Thinking" -> context.getString(R.string.assist_progress_thinking)
        line == "Saving" -> context.getString(R.string.assist_progress_saving)
        line.startsWith("Searching for ") ->
            context.getString(R.string.assist_progress_searching, line.removePrefix("Searching for ").trim())
        line.startsWith("Reading ") ->
            context.getString(R.string.assist_progress_reading, line.removePrefix("Reading ").trim())
        line.startsWith("Checking ") ->
            context.getString(R.string.assist_progress_checking, line.removePrefix("Checking ").trim())
        else -> line
    }
}
