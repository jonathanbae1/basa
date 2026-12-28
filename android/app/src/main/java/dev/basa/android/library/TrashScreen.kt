package dev.basa.android.library

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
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
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.command
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.CanvasList
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.surfaceCard
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject
import uniffi.basa_ffi.FfiPageKind
import uniffi.basa_ffi.FfiTrashedPage

private sealed interface TrashDeletion {
    data class Page(val item: FfiTrashedPage) : TrashDeletion
    data object All : TrashDeletion
}

@Composable
fun TrashScreen(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    var items by remember { mutableStateOf<List<FfiTrashedPage>?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var deletion by remember { mutableStateOf<TrashDeletion?>(null) }
    var deletionSnapshot by remember { mutableStateOf<Set<FfiTrashedPage>>(emptySet()) }
    var retryToken by remember { mutableStateOf(0) }

    val load: suspend () -> Unit = {
        try {
            items = workspace.perform { it.trash() }
            failure = null
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            items = null
            failure = workspace.message(error)
        }
    }

    LaunchedEffect(workspace.generation, retryToken) {
        load()
    }

    LaunchedEffect(items) {
        val current = items ?: return@LaunchedEffect
        when (val active = deletion) {
            is TrashDeletion.Page -> {
                val now = current.firstOrNull { it.id == active.item.id }
                if (now != active.item) {
                    deletion = null
                    deletionSnapshot = emptySet()
                }
            }
            TrashDeletion.All -> {
                if (current.toSet() != deletionSnapshot) {
                    deletion = null
                    deletionSnapshot = emptySet()
                }
            }
            null -> Unit
        }
    }

    fun runCommand(command: JSONObject, destructive: Boolean) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                workspace.execute(listOf(command))
                workspace.application.emitFeedback(if (destructive) Feedback.Warning else Feedback.Success)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.application.emitFeedback(Feedback.Error)
                workspace.report(error)
            } finally {
                try {
                    // Emptying can stop partway, so the list is reread after any outcome.
                    items = workspace.perform { it.trash() }
                    failure = null
                } catch (error: CancellationException) {
                    busy = false
                    throw error
                } catch (error: Throwable) {
                    items = null
                    failure = workspace.message(error)
                }
                busy = false
            }
        }
    }

    val loaded = items
    when {
        failure != null -> {
            FailureState(
                message = stringResource(R.string.library_trash_load_failed) + "\n" + (failure ?: ""),
                onRetry = {
                    failure = null
                    retryToken += 1
                },
            )
        }
        loaded == null -> {
            Box(
                modifier = Modifier.fillMaxSize().canvasBackground(),
                contentAlignment = Alignment.Center,
            ) {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    CircularProgressIndicator(color = colors.accent)
                    Text(
                        text = stringResource(R.string.library_trash_loading),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                }
            }
        }
        loaded.isEmpty() -> {
            Box(modifier = Modifier.fillMaxSize().canvasBackground()) {
                ArtworkUnavailableView(
                    title = stringResource(R.string.library_trash_empty_title),
                    symbol = ImageVector.vectorResource(R.drawable.foundation_ic_doc),
                    description = stringResource(R.string.library_trash_empty_description),
                )
            }
        }
        else -> {
            CanvasList {
                items(loaded, key = { it.id }) { item ->
                    TrashRow(
                        item = item,
                        busy = busy,
                        onRestore = {
                            runCommand(
                                command("page.restore", JSONObject().put("id", item.id)),
                                destructive = false,
                            )
                        },
                        onDelete = {
                            if (!busy) {
                                deletion = TrashDeletion.Page(item)
                                deletionSnapshot = setOf(item)
                            }
                        },
                    )
                }
                item(key = "empty-trash") {
                    TextButton(
                        onClick = {
                            if (!busy) {
                                deletion = TrashDeletion.All
                                deletionSnapshot = loaded.toSet()
                            }
                        },
                        enabled = !busy,
                        colors = ButtonDefaults.textButtonColors(contentColor = colors.danger),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Text(stringResource(R.string.library_trash_empty_action))
                    }
                }
            }
        }
    }

    when (val target = deletion) {
        is TrashDeletion.Page -> {
            AlertDialog(
                onDismissRequest = { if (!busy) deletion = null },
                title = { Text(stringResource(R.string.library_trash_delete_one, target.item.title)) },
                text = { Text(stringResource(R.string.library_trash_delete_warning)) },
                confirmButton = {
                    TextButton(
                        onClick = {
                            if (!busy) {
                                deletion = null
                                deletionSnapshot = emptySet()
                                runCommand(
                                    command("page.deleteForever", JSONObject().put("id", target.item.id)),
                                    destructive = true,
                                )
                            }
                        },
                        enabled = !busy,
                        colors = ButtonDefaults.textButtonColors(contentColor = colors.danger),
                    ) {
                        Text(stringResource(R.string.library_trash_delete_permanently))
                    }
                },
                dismissButton = {
                    TextButton(onClick = { deletion = null }, enabled = !busy) {
                        Text(stringResource(R.string.library_cancel))
                    }
                },
            )
        }
        TrashDeletion.All -> {
            AlertDialog(
                onDismissRequest = { if (!busy) deletion = null },
                title = { Text(stringResource(R.string.library_trash_delete_all)) },
                text = { Text(stringResource(R.string.library_trash_delete_warning)) },
                confirmButton = {
                    TextButton(
                        onClick = {
                            if (!busy) {
                                deletion = null
                                deletionSnapshot = emptySet()
                                runCommand(command("trash.empty"), destructive = true)
                            }
                        },
                        enabled = !busy,
                        colors = ButtonDefaults.textButtonColors(contentColor = colors.danger),
                    ) {
                        Text(stringResource(R.string.library_trash_delete_permanently))
                    }
                },
                dismissButton = {
                    TextButton(onClick = { deletion = null }, enabled = !busy) {
                        Text(stringResource(R.string.library_cancel))
                    }
                },
            )
        }
        null -> Unit
    }
}

@Composable
private fun TrashRow(
    item: FfiTrashedPage,
    busy: Boolean,
    onRestore: () -> Unit,
    onDelete: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val deletedDate = remember(item.trashedAt) {
        DateFormat.getDateInstance(DateFormat.MEDIUM).format(Date(item.trashedAt.toLong()))
    }
    val deletedLabel = stringResource(R.string.library_trash_deleted_at, deletedDate)
    val restoresTo = stringResource(
        R.string.library_trash_restores_to,
        item.restoreTo ?: stringResource(R.string.library_trash_top_level),
    )
    val restoreDescription = stringResource(R.string.library_trash_restore_named, item.title)
    val deleteDescription = stringResource(R.string.library_trash_delete_named, item.title)

    Column(
        modifier = Modifier.fillMaxWidth().surfaceCard().padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(verticalAlignment = Alignment.Top) {
            PageMark(icon = item.icon, kind = FfiPageKind.PAGE, isFolder = false)
            Spacer(Modifier.size(12.dp))
            Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                Text(
                    text = item.title,
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = deletedLabel,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
                Text(
                    text = restoresTo,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            TextButton(
                onClick = onRestore,
                enabled = !busy,
                modifier = Modifier.weight(1f).semantics { contentDescription = restoreDescription },
            ) {
                Text(
                    text = stringResource(R.string.library_trash_restore),
                    textAlign = TextAlign.Center,
                )
            }
            TextButton(
                onClick = onDelete,
                enabled = !busy,
                colors = ButtonDefaults.textButtonColors(contentColor = colors.danger),
                modifier = Modifier.weight(1f).semantics { contentDescription = deleteDescription },
            ) {
                Text(
                    text = stringResource(R.string.library_trash_delete_permanently),
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

@Composable
fun TrashDialog(
    workspace: Workspace,
    navigator: Navigator,
    ids: List<String>,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val roots = workspace.outermost(ids)
    if (roots.isEmpty()) {
        LaunchedEffect(ids) { onDismiss() }
        return
    }
    val title = if (roots.size > 1) {
        stringResource(R.string.library_trash_confirm_many, roots.size)
    } else {
        val name = workspace.page(roots.first())?.title ?: stringResource(R.string.library_untitled)
        stringResource(R.string.library_trash_confirm_one, name)
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = { Text(stringResource(R.string.library_trash_confirm_message)) },
        confirmButton = {
            TextButton(
                onClick = {
                    onDismiss()
                    workspace.trash(roots)
                },
                colors = ButtonDefaults.textButtonColors(contentColor = colors.danger),
            ) {
                Text(stringResource(R.string.library_page_move_to_trash))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) {
                Text(stringResource(R.string.library_cancel))
            }
        },
    )
}
