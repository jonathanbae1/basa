package dev.basa.android.assistant

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.settings.SettingsGroup
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import dev.basa.android.ui.surfaceCard
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiAssistantContext
import uniffi.basa_ffi.FfiAssistantFact
import uniffi.basa_ffi.FfiAssistantFactSource
import uniffi.basa_ffi.FfiAssistantFiling

@Composable
internal fun FilingDisclosure(session: AssistantSession, all: Boolean, ready: (Boolean) -> Unit) {
    var preview by remember { mutableStateOf<List<FfiAssistantFiling>?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(session.current.id, session.workspace.generation, all) {
        ready(false)
        preview = null
        error = null
        try {
            val files = session.filingPreview(all)
            preview = files
            ready(files.isNotEmpty() && files.all { it.problem == null })
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (failure: Throwable) {
            error = session.workspace.message(failure)
        }
    }
    DisclosureHeading(stringResource(R.string.assist_preview_required))
    error?.let { DisclosureText(it) }
    if (preview?.isEmpty() == true) DisclosureText(stringResource(R.string.assist_no_preview))
    preview?.forEach { file ->
        DisclosureHeading(file.title)
        DisclosureText(file.problem ?: file.text)
    }
}

@Composable
internal fun ContextDisclosure(session: AssistantSession, sent: Sent, ready: (Boolean) -> Unit) {
    var context by remember(sent) { mutableStateOf<FfiAssistantContext?>(null) }
    var error by remember(sent) { mutableStateOf<String?>(null) }
    LaunchedEffect(sent) {
        try {
            val input = request(newExchangeId(), sent)
            context = session.workspace.perform { it.assistantContext(sent.config, input) }
            ready(true)
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (failure: Throwable) {
            error = session.workspace.message(failure)
        }
    }
    error?.let { DisclosureText(it) }
    context?.let { projection ->
        DisclosureText(stringResource(R.string.assist_scope_budget, projection.estimatedTokens.toLong(),
            projection.windowTokens.toLong(), projection.exchanges.toLong(), projection.leftOut.toLong()))
        projection.goal?.takeIf { it != sent.replyPrompt }?.let { DisclosureText(stringResource(R.string.assist_reply_chip, it)) }
        projection.earlier.forEach { DisclosureText(stringResource(R.string.assist_scope_earlier, it.excerpt)) }
        if (projection.facts.isNotEmpty()) DisclosureHeading(stringResource(R.string.assist_fact_heading))
        projection.facts.forEach { DisclosureText(it.value) }
    }
}

/** Who a saved fact is sent to, where it came from and what it needs. */
@Composable
private fun factAudience(fact: FfiAssistantFact): List<String> = listOfNotNull(
    stringResource(R.string.assist_fact_audience, fact.model),
    stringResource(
        when (fact.source) {
            is FfiAssistantFactSource.Exchange -> R.string.assist_fact_exchange
            is FfiAssistantFactSource.Page -> R.string.assist_fact_page
            else -> R.string.assist_fact_standalone
        },
    ),
    if (fact.needsWorkspace) stringResource(R.string.assist_fact_limit) else null,
)

@Composable
private fun FactAction(label: Int, enabled: Boolean, destructive: Boolean = false, onClick: () -> Unit) {
    TextButton(onClick = onClick, enabled = enabled, contentPadding = PaddingValues()) {
        if (destructive) Text(stringResource(label), color = LocalBasaColors.current.danger) else Text(stringResource(label))
    }
}

/** Facts the assistant may use across chats. With [from], only the form that saves one from that exchange. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun MemoryControls(session: AssistantSession, from: AssistantExchange? = null, onDone: () -> Unit = {}) {
    val workspace = session.workspace
    val chat = session.current
    val config = session.provider ?: return
    val account = session.accountGeneration
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    var facts by remember(chat.id) { mutableStateOf<List<FfiAssistantFact>>(emptyList()) }
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    var value by remember(from) { mutableStateOf(from?.answer.orEmpty()) }
    var editing by remember { mutableStateOf<FfiAssistantFact?>(null) }
    var preview by remember { mutableStateOf<FfiAssistantFact?>(null) }
    var forgetting by remember { mutableStateOf<FfiAssistantFact?>(null) }
    val enabled = !busy && !session.busy && !session.saving && !chat.foreign
    val source = if (from != null) FfiAssistantFactSource.Exchange(chat.id, from.id) else FfiAssistantFactSource.Typed

    suspend fun reload() {
        facts = workspace.perform { it.assistantFacts(config, account) }.filter { it.sameProvider }
    }
    fun action(block: suspend () -> Unit) {
        if (!enabled) return
        busy = true
        problem = null
        scope.launch {
            try {
                block()
            } catch (cancel: CancellationException) {
                throw cancel
            } catch (error: Throwable) {
                problem = workspace.message(error)
            } finally {
                busy = false
            }
        }
    }
    LaunchedEffect(chat.id, config, account) { if (from == null) action { reload() } }
    Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
        if (from == null) {
            Text(
                text = stringResource(R.string.assist_fact_heading),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = colors.ink,
                modifier = Modifier.semantics { heading() },
            )
        }
        problem?.let { Text(it, style = MaterialTheme.typography.bodyMedium, color = colors.danger) }
        BasaTextField(
            value = value,
            onValueChange = { value = it; preview = null },
            // On a dialog, which is as white as the field in the light theme, the field needs the edge of a card.
            modifier = Modifier.fillMaxWidth().then(if (from == null) Modifier else Modifier.surfaceCard(16.dp)),
            enabled = enabled,
            maxLines = 5,
            label = { Text(stringResource(if (from == null && editing == null) R.string.assist_fact_hint else R.string.assist_remember)) },
        )
        FactAction(R.string.assist_fact_preview, enabled = enabled && value.isNotBlank()) {
            action {
                val text = value.trim()
                preview = editing?.copy(value = text) ?: workspace.perform { it.assistantFactPreview(config, account, text, source) }
            }
        }
        if (facts.isNotEmpty()) {
            SettingsGroup {
                for (fact in facts) {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.card, vertical = Space.row),
                        verticalArrangement = Arrangement.spacedBy(Space.line),
                    ) {
                        Text(fact.value, style = MaterialTheme.typography.bodyLarge, color = colors.ink)
                        for (line in factAudience(fact)) {
                            Text(line, style = MaterialTheme.typography.bodySmall, color = colors.secondary)
                        }
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.card)) {
                            FactAction(if (fact.paused) R.string.assist_fact_resume else R.string.assist_fact_pause, enabled) {
                                action {
                                    workspace.perform { it.assistantPauseFact(fact.id, !fact.paused) }
                                    reload()
                                }
                            }
                            val ignored = fact.id in chat.excludedFacts
                            FactAction(
                                if (ignored) R.string.assist_fact_use else R.string.assist_fact_skip,
                                enabled = enabled && !fact.paused,
                            ) {
                                chat.excludedFacts = if (ignored) chat.excludedFacts - fact.id else chat.excludedFacts + fact.id
                            }
                            FactAction(R.string.assist_fact_edit, enabled) {
                                editing = fact
                                value = fact.value
                            }
                            FactAction(R.string.assist_fact_forget, enabled, destructive = true) { forgetting = fact }
                        }
                    }
                }
            }
        }
    }
    preview?.let { fact ->
        AssistDialog(
            title = stringResource(R.string.assist_fact_preview), confirmLabel = stringResource(R.string.assist_remember),
            confirmEnabled = enabled, onDismiss = { preview = null }, onConfirm = {
                val original = editing
                preview = null
                action {
                    workspace.perform { vault ->
                        if (original == null) vault.assistantRemember(config, account, fact.value, source)
                        else vault.assistantCorrectFact(original.id, fact.value, original.version)
                    }
                    editing = null
                    value = ""
                    if (from == null) reload() else onDone()
                }
            },
        ) {
            DisclosureText(fact.value)
            factAudience(fact).forEach { DisclosureText(it) }
        }
    }
    forgetting?.let { fact ->
        AssistDialog(
            title = stringResource(R.string.assist_fact_forget), confirmLabel = stringResource(R.string.assist_fact_forget),
            destructive = true, onDismiss = { forgetting = null }, onConfirm = {
                forgetting = null
                action {
                    workspace.perform { it.assistantForgetFact(fact.id) }
                    if (editing?.id == fact.id) { editing = null; value = "" }
                    reload()
                }
            },
        ) { DisclosureText(stringResource(R.string.assist_fact_forget_body)); DisclosureText(fact.value) }
    }
}
