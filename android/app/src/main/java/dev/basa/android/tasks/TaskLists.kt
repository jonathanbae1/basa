package dev.basa.android.tasks

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.OutlinedTextField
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
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.graphics.vector.rememberVectorPainter
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiPersonalTasks

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TaskLists(workspace: Workspace, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    var saving by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var nameDialog by remember { mutableStateOf<String?>(null) }
    var renaming by remember { mutableStateOf<String?>(null) }
    var nameInput by remember { mutableStateOf("") }
    var removing by remember { mutableStateOf<String?>(null) }
    var menuFor by remember { mutableStateOf<String?>(null) }

    val data = workspace.personal
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)

    fun save(before: FfiPersonalTasks, after: FfiPersonalTasks) {
        if (saving) return
        saving = true
        failure = null
        scope.launch {
            try {
                workspace.storePersonal(before, after)
                workspace.application.emitFeedback(Feedback.Success)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.application.emitFeedback(Feedback.Error)
                failure = workspace.message(error)
            } finally {
                saving = false
            }
        }
    }

    fun saveListOrder(from: String, to: Int) {
        val lists = workspace.personal.lists
        val index = lists.indexOf(from)
        if (index < 0) return
        val moved = lists.toMutableList()
        val item = moved.removeAt(index)
        moved.add(to.coerceIn(0, moved.size), item)
        save(FfiPersonalTasks(emptyList(), lists), FfiPersonalTasks(emptyList(), moved))
    }

    ModalBottomSheet(
        onDismissRequest = { if (!saving) onClose() },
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
                text = stringResource(R.string.tasks_lists_title),
                style = MaterialTheme.typography.titleLarge,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = onClose, enabled = !saving) {
                Text(stringResource(R.string.tasks_done))
            }
        }

        val personalFailure = workspace.personalFailure
        if (personalFailure != null) {
            Text(personalFailure, color = MaterialTheme.colorScheme.error)
            TextButton(
                onClick = { scope.launch { workspace.reloadShared() } },
                enabled = !saving,
            ) {
                Text(stringResource(R.string.tasks_retry))
            }
            return@Column
        }

        if (data.lists.isEmpty()) {
            Text(
                text = stringResource(R.string.tasks_lists_empty),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        for ((index, list) in data.lists.withIndex()) {
            val open = data.tasks.count { it.list == list && !it.done }
            Row(
                modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    modifier = Modifier
                        .weight(1f)
                        .heightIn(min = 48.dp)
                        .clickable(enabled = !saving) {
                            renaming = list
                            nameInput = list
                            nameDialog = list
                        },
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(list, style = MaterialTheme.typography.bodyLarge)
                    Text(
                        text = stringResource(R.string.tasks_list_open_count, open),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                Box {
                    IconButton(
                        onClick = { menuFor = if (menuFor == list) null else list },
                        enabled = !saving,
                        modifier = Modifier.semantics {
                            contentDescription = workspace.application.getString(R.string.tasks_more_actions)
                        },
                    ) {
                        Icon(
                            painter = rememberVectorPainter(ImageVector.vectorResource(R.drawable.foundation_ic_more)),
                            contentDescription = null,
                        )
                    }
                    DropdownMenu(expanded = menuFor == list, onDismissRequest = { menuFor = null }) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_list_rename)) },
                            onClick = {
                                renaming = list
                                nameInput = list
                                nameDialog = list
                                menuFor = null
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_move_up)) },
                            enabled = index > 0,
                            onClick = {
                                menuFor = null
                                saveListOrder(list, index - 1)
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_move_down)) },
                            enabled = index < data.lists.lastIndex,
                            onClick = {
                                menuFor = null
                                saveListOrder(list, index + 1)
                            },
                        )
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.tasks_list_remove)) },
                            onClick = {
                                removing = list
                                menuFor = null
                            },
                        )
                    }
                }
            }
            HorizontalDivider()
        }
        TextButton(
            onClick = {
                renaming = null
                nameInput = ""
                nameDialog = ""
            },
            enabled = !saving,
            modifier = Modifier.fillMaxWidth(),
        ) {
            Text(stringResource(R.string.tasks_list_create))
        }
        failure?.let { message ->
            Text(message, color = MaterialTheme.colorScheme.error)
        }
    }
    }

    val dialog = nameDialog
    if (dialog != null) {
        val entered = nameInput.trim()
        val original = renaming
        val duplicate = entered.isNotEmpty() && workspace.personal.lists.any { it == entered && it != original }
        AlertDialog(
            onDismissRequest = { nameDialog = null },
            title = { Text(stringResource(if (original == null) R.string.tasks_list_create else R.string.tasks_list_rename)) },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedTextField(
                        value = nameInput,
                        onValueChange = { nameInput = it },
                        label = { Text(stringResource(R.string.tasks_list_new_hint)) },
                        singleLine = true,
                        enabled = !saving,
                    )
                    if (entered.isEmpty() && nameInput.isNotEmpty()) {
                        Text(
                            text = stringResource(R.string.tasks_list_name_required),
                            color = MaterialTheme.colorScheme.error,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                    if (duplicate) {
                        Text(
                            text = stringResource(R.string.tasks_list_name_exists),
                            color = MaterialTheme.colorScheme.error,
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        val lists = workspace.personal.lists
                        val tasks = workspace.personal.tasks
                        val (before, after) = if (original == null) {
                            listSave(emptyList(), lists, emptyList(), lists + entered)
                        } else {
                            listRename(tasks, lists, original, entered)
                        }
                        nameDialog = null
                        save(before, after)
                    },
                    enabled = entered.isNotEmpty() && !duplicate && !saving,
                ) {
                    Text(stringResource(R.string.tasks_save))
                }
            },
            dismissButton = {
                TextButton(onClick = { nameDialog = null }, enabled = !saving) {
                    Text(stringResource(R.string.tasks_cancel))
                }
            },
        )
    }

    val remove = removing
    if (remove != null) {
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text(stringResource(R.string.tasks_list_remove_title)) },
            text = { Text(stringResource(R.string.tasks_list_remove_body, remove)) },
            confirmButton = {
                TextButton(
                    onClick = {
                        val lists = workspace.personal.lists
                        val tasks = workspace.personal.tasks
                        val (before, after) = listRemoval(tasks, lists, remove)
                        removing = null
                        save(before, after)
                    },
                    enabled = !saving,
                ) {
                    Text(stringResource(R.string.tasks_list_remove_move), color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { removing = null }, enabled = !saving) {
                    Text(stringResource(R.string.tasks_cancel))
                }
            },
        )
    }
}
