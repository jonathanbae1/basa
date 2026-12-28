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
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.Switch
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
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TaskPages(workspace: Workspace, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    var hidden by remember { mutableStateOf<Set<String>?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var workingId by remember { mutableStateOf<String?>(null) }
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)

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

    ModalBottomSheet(
        onDismissRequest = { onClose() },
        sheetState = sheetState,
        containerColor = LocalBasaColors.current.canvas,
    ) {
    Column(
        modifier = Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = stringResource(R.string.tasks_pages_title),
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = onClose) {
                Text(stringResource(R.string.tasks_done))
            }
        }
        Text(
            text = stringResource(R.string.tasks_pages_explain),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )

        val currentFailure = failure
        val currentHidden = hidden
        when {
            currentFailure != null -> {
                Column(
                    modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Text(
                        text = currentFailure,
                        color = MaterialTheme.colorScheme.error,
                        textAlign = TextAlign.Center,
                    )
                    TextButton(onClick = { attempt += 1 }) {
                        Text(stringResource(R.string.tasks_retry))
                    }
                }
            }
            currentHidden == null -> {
                Column(
                    modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    CircularProgressIndicator()
                    Text(stringResource(R.string.tasks_pages_loading))
                }
            }
            else -> {
                val rows = pageTaskRows(workspace.pages, currentHidden)
                if (rows.isEmpty()) {
                    Text(
                        text = stringResource(R.string.tasks_pages_empty),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                for (row in rows) {
                    val page = row.page
                    Column(modifier = Modifier.fillMaxWidth()) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 48.dp)
                                .padding(start = (minOf(page.depth.toInt(), 4) * 12).dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            PageMark(icon = page.icon, kind = page.kind, isFolder = page.isFolder)
                            Text(
                                text = page.title.ifEmpty { stringResource(R.string.tasks_untitled) },
                                modifier = Modifier.weight(1f),
                                style = MaterialTheme.typography.bodyLarge,
                            )
                            Switch(
                                checked = !row.off,
                                onCheckedChange = { checked -> setHidden(page.id, !checked) },
                                enabled = !row.disabled && workingId == null,
                            )
                        }
                        if (row.inherited) {
                            Text(
                                text = stringResource(R.string.tasks_page_inherited),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(start = (minOf(page.depth.toInt(), 4) * 12 + 32).dp),
                            )
                        }
                    }
                }
            }
        }
    }
    }
}
