package dev.basa.android.assistant

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.runtime.LaunchedEffect
import kotlinx.coroutines.delay
import uniffi.basa_ffi.FfiAssistantHistoryHit
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.ActivityKind
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** Earlier conversations kept on this device, with local removal. */
@Composable
internal fun AssistantPast(session: AssistantSession, onResume: (String) -> Unit) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var confirming by remember { mutableStateOf<AssistantConversation?>(null) }
    var query by remember { mutableStateOf("") }
    var matches by remember { mutableStateOf<List<FfiAssistantHistoryHit>>(emptyList()) }
    LaunchedEffect(query) {
        matches = emptyList()
        val term = query.trim()
        if (term.isEmpty()) return@LaunchedEffect
        delay(180L)
        try {
            matches = session.workspace.perform { it.assistantSearchHistory(term) }
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (error: Throwable) {
            session.workspace.report(error)
        }
    }
    val earlier = session.earlier.filter { chat -> query.isBlank() || chat.draft.contains(query.trim(), true) ||
        matches.any { it.conversationId == chat.id } }
    val failure = session.historyFailure
    val message = assistantFailureMessage(context, failure)

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        OutlinedTextField(value = query, onValueChange = { query = it }, singleLine = true,
            modifier = Modifier.fillMaxWidth(), label = { Text(stringResource(R.string.assist_history_search)) })
        if (message != null) {
            Text(
                text = message,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.danger,
            )
            TextButton(
                onClick = { scope.launch { session.load() } },
                modifier = Modifier.heightIn(min = 48.dp),
            ) {
                Text(stringResource(R.string.assist_retry))
            }
        }
        if (session.loading && session.earlier.isEmpty()) {
            DelayedActivityMark(ActivityKind.Waiting)
        } else if (earlier.isEmpty()) {
            Text(
                text = stringResource(if (query.isBlank()) R.string.assist_past_empty else R.string.assist_no_match),
                style = MaterialTheme.typography.bodyLarge,
                color = colors.secondary,
                modifier = Modifier.padding(vertical = 24.dp),
            )
        } else {
            for (conversation in earlier) {
                ConversationRow(
                    conversation = conversation,
                    onResume = {
                        session.resume(conversation.id)
                        onResume(conversation.id)
                    },
                    onForget = { confirming = conversation },
                )
                matches.firstOrNull { it.conversationId == conversation.id }?.let {
                    Text(it.excerpt, style = MaterialTheme.typography.bodySmall, color = colors.secondary)
                }
                HorizontalDivider(color = colors.line)
            }
        }
    }

    confirming?.let { target ->
        AssistDialog(
            title = stringResource(R.string.assist_past_forget_title),
            confirmLabel = stringResource(R.string.assist_past_forget_confirm),
            onConfirm = {
                confirming = null
                session.forget(target.id)
            },
            onDismiss = { confirming = null },
            destructive = true,
        ) {
            DisclosureText(stringResource(R.string.assist_past_forget_body))
        }
    }
}

@Composable
private fun ConversationRow(
    conversation: AssistantConversation,
    onResume: () -> Unit,
    onForget: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val prompt = conversation.draft.takeIf { it.isNotBlank() } ?: conversation.exchanges.firstOrNull()?.prompt
    val turns = stringResource(R.string.assist_past_turns, conversation.exchanges.size)
    val line = listOfNotNull(
        conversation.model.takeIf { it.isNotBlank() },
        turns,
        stringResource(R.string.assist_draft_label).takeIf { conversation.draft.isNotEmpty() },
        stringResource(R.string.assist_past_unsaved).takeIf { conversation.unsaved },
        stringResource(R.string.assist_past_foreign).takeIf { conversation.foreign },
    ).joinToString(" · ")
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .clickable(role = Role.Button, onClick = onResume)
            .padding(vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(
                text = prompt ?: stringResource(R.string.assist_confirm_prompt_empty),
                style = MaterialTheme.typography.bodyLarge,
                color = colors.ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            Spacer(Modifier.width(8.dp))
            TextButton(
                onClick = onForget,
                modifier = Modifier.heightIn(min = 48.dp),
            ) {
                Text(stringResource(R.string.assist_past_forget), color = colors.danger)
            }
        }
        Text(
            text = line,
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
        )
    }
}
