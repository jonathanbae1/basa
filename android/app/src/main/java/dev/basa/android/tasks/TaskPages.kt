package dev.basa.android.tasks

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.command
import dev.basa.android.ui.BasaSwitch
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

@Composable
fun TaskPages(workspace: Workspace, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    var hidden by remember { mutableStateOf<Set<String>?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var workingId by remember { mutableStateOf<String?>(null) }

    suspend fun loadHidden(): Result<Set<String>> {
        return try {
            Result.success(workspace.perform { vault -> hiddenFromMirror(vault.mirrorJson()) })
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            Result.failure(error)
        }
    }

    LaunchedEffect(attempt, workspace.generation) {
        failure = null
        val result = loadHidden()
        result.fold(
            onSuccess = { hidden = it },
            onFailure = {
                workspace.report(it)
                failure = workspace.message(it)
            },
        )
    }

    fun setHidden(pageId: String, hide: Boolean) {
        if (workingId != null) return
        workingId = pageId
        scope.launch {
            try {
                workspace.execute(
                    listOf(command("page.setHideTasks", JSONObject().put("id", pageId).put("hide", hide))),
                )
                hidden = (hidden ?: emptySet()).let { if (hide) it + pageId else it - pageId }
                workspace.application.emitFeedback(Feedback.Selection)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
                loadHidden().onSuccess { hidden = it }.onFailure { workspace.report(it) }
            } finally {
                workingId = null
            }
        }
    }

    BasaSheet(onClose = onClose) { close ->
        SheetHeader(
            title = stringResource(R.string.tasks_pages_title),
            closeLabel = stringResource(R.string.tasks_close),
            onClose = close,
        )
        val colors = LocalBasaColors.current
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = Space.screen, end = Space.screen, bottom = Space.end),
            verticalArrangement = Arrangement.spacedBy(Space.heading),
        ) {
            FormFooter(stringResource(R.string.tasks_pages_explain))

            val currentFailure = failure
            val currentHidden = hidden
            when {
                currentFailure != null -> {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(vertical = Space.section),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(Space.group),
                    ) {
                        Text(
                            text = currentFailure,
                            color = colors.danger,
                            textAlign = TextAlign.Center,
                        )
                        TextButton(onClick = { attempt += 1 }) {
                            Text(stringResource(R.string.tasks_retry))
                        }
                    }
                }
                currentHidden == null -> {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(vertical = Space.section),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(Space.group),
                    ) {
                        CircularProgressIndicator()
                        Text(stringResource(R.string.tasks_pages_loading), color = colors.secondary)
                    }
                }
                else -> {
                    val rows = pageTaskRows(workspace.pages, currentHidden)
                    if (rows.isEmpty()) {
                        FormFooter(stringResource(R.string.tasks_pages_empty))
                    } else {
                        FormCard {
                            for ((index, row) in rows.withIndex()) {
                                val page = row.page
                                val indent = (minOf(page.depth.toInt(), 4) * 12).dp
                                // Past the indent, the page mark and the gap after it.
                                val textStart = Space.card + indent + 24.dp + Space.inline
                                if (index > 0) FormDivider(textStart)
                                Column(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .heightIn(min = 48.dp)
                                        .padding(horizontal = Space.card, vertical = Space.row),
                                    verticalArrangement = Arrangement.spacedBy(Space.line, Alignment.CenterVertically),
                                ) {
                                    Row(
                                        modifier = Modifier.fillMaxWidth().padding(start = indent),
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.spacedBy(Space.inline),
                                    ) {
                                        PageMark(icon = page.icon, kind = page.kind, isFolder = page.isFolder)
                                        Text(
                                            text = page.title.ifEmpty { stringResource(R.string.tasks_untitled) },
                                            modifier = Modifier.weight(1f),
                                            style = MaterialTheme.typography.bodyLarge,
                                            color = colors.ink,
                                        )
                                        BasaSwitch(
                                            checked = !row.off,
                                            onCheckedChange = { checked -> setHidden(page.id, !checked) },
                                            enabled = !row.disabled && workingId == null,
                                        )
                                    }
                                    if (row.inherited) {
                                        Text(
                                            text = stringResource(R.string.tasks_page_inherited),
                                            style = MaterialTheme.typography.bodySmall,
                                            color = colors.secondary,
                                            modifier = Modifier.padding(start = textStart - Space.card),
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
