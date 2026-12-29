package dev.basa.android.assistant

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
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
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.settings.SettingsGroup
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiAssistantHistoryHit

/** Earlier conversations kept on this device, with local removal. */
@Composable
internal fun AssistantPast(session: AssistantSession, onResume: (String) -> Unit) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var confirming by remember { mutableStateOf<AssistantConversation?>(null) }
    var query by remember { mutableStateOf("") }
    val term = query.trim()
    // Null while a search runs, so that "no results" shows only once there is an answer.
    var matches by remember(term) { mutableStateOf<List<FfiAssistantHistoryHit>?>(null) }
    LaunchedEffect(term) {
        if (term.isEmpty()) return@LaunchedEffect
        delay(180L)
        matches = try {
            session.workspace.perform { it.assistantSearchHistory(term) }
        } catch (cancel: CancellationException) {
            throw cancel
        } catch (error: Throwable) {
            session.workspace.report(error)
            emptyList()
        }
    }
    val excerpts = matches.orEmpty().asReversed().associate { it.conversationId to it.excerpt }
    val earlier = session.earlier.filter { chat ->
        term.isEmpty() || chat.draft.contains(term, ignoreCase = true) || chat.id in excerpts
    }
    val failure = session.historyFailure
    val message = assistantFailureMessage(context, failure)

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(start = Space.screen, end = Space.screen, bottom = Space.end),
        verticalArrangement = Arrangement.spacedBy(Space.group),
    ) {
        if (session.earlier.isNotEmpty()) {
            GlassSearchField(
                value = query,
                onValueChange = { query = it },
                placeholder = stringResource(R.string.assist_history_search),
                clearLabel = stringResource(R.string.settings_clear_search),
            )
        }
        if (message != null) {
            Text(
                text = message,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.danger,
            )
            TextButton(onClick = { scope.launch { session.load() } }, contentPadding = PaddingValues()) {
                Text(stringResource(R.string.assist_retry))
            }
        }
        if (session.loading && session.earlier.isEmpty()) {
            DelayedActivityMark(ActivityKind.Waiting)
        } else if (session.earlier.isEmpty()) {
            ArtworkUnavailableView(
                title = stringResource(R.string.assist_past_empty),
                symbol = ImageVector.vectorResource(R.drawable.foundation_ic_assistant),
            )
        } else if (earlier.isEmpty()) {
            if (matches != null) {
                Text(
                    text = stringResource(R.string.assist_no_match),
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
        } else {
            SettingsGroup {
                for (conversation in earlier) {
                    ConversationRow(
                        conversation = conversation,
                        excerpt = excerpts[conversation.id],
                        onResume = {
                            session.resume(conversation.id)
                            onResume(conversation.id)
                        },
                        onForget = { confirming = conversation },
                    )
                }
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
    excerpt: String?,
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
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 56.dp)
            .clickable(role = Role.Button, onClick = onResume)
            .padding(horizontal = Space.card, vertical = Space.row),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
            Text(
                text = prompt ?: stringResource(R.string.assist_confirm_prompt_empty),
                style = MaterialTheme.typography.bodyLarge,
                color = colors.ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = line,
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
            if (excerpt != null) {
                Text(
                    text = excerpt,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
            }
        }
        TextButton(onClick = onForget, contentPadding = PaddingValues(start = Space.inline)) {
            Text(stringResource(R.string.assist_past_forget), color = colors.danger)
        }
    }
}
