package dev.basa.android.shell

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
fun WorkspaceSwitcher(workspace: Workspace, navigator: Navigator) {
    val application = workspace.application
    val colors = LocalBasaColors.current
    val workspaces = application.workspaces
    var busy by remember { mutableStateOf(false) }
    var creating by remember { mutableStateOf(false) }
    var name by remember { mutableStateOf("") }
    val draftKey = remember { UUID.randomUUID().toString() }
    val draftDirty = creating && name.isNotBlank()

    SideEffect { navigator.holdDraft(draftKey, draftDirty) }
    DisposableEffect(draftKey) {
        onDispose { navigator.releaseDraft(draftKey) }
    }

    fun create(asHub: Boolean) {
        if (busy) return
        val trimmed = name.trim()
        if (trimmed.isEmpty()) {
            workspace.report(IllegalStateException(application.getString(R.string.foundation_workspace_name_required)))
            return
        }
        busy = true
        application.processScope.launch {
            try {
                navigator.holdDraft(draftKey, false)
                val id = application.createWorkspace(trimmed)
                application.switchWorkspace(id)
                val target = application.workspace
                if (asHub) {
                    target?.navigator?.show(Sheet.Settings(SettingsSection.Hub))
                } else {
                    target?.navigator?.dismiss()
                }
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                navigator.holdDraft(draftKey, creating && name.isNotBlank())
                workspace.report(error)
            } finally {
                busy = false
            }
        }
    }

    BasaSheet(onClose = { navigator.dismiss() }, locked = busy, unsaved = draftDirty) { close ->
        SheetHeader(
            title = stringResource(R.string.foundation_workspace_switcher),
            closeLabel = stringResource(R.string.foundation_close),
            onClose = close,
            closeEnabled = !busy,
        )
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.screen).padding(bottom = Space.end),
            verticalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            for (info in workspaces) {
                val current = info.id == workspace.workspaceId
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clickable(enabled = !busy && !current) {
                            busy = true
                            application.processScope.launch {
                                try {
                                    navigator.holdDraft(draftKey, false)
                                    application.switchWorkspace(info.id)
                                    application.workspace?.navigator?.dismiss()
                                } catch (error: CancellationException) {
                                    throw error
                                } catch (error: Throwable) {
                                    navigator.holdDraft(draftKey, creating && name.isNotBlank())
                                    workspace.report(error)
                                } finally {
                                    busy = false
                                }
                            }
                        }
                        .padding(vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = info.name,
                        modifier = Modifier.weight(1f),
                        style = MaterialTheme.typography.bodyLarge,
                        fontWeight = if (current) FontWeight.SemiBold else FontWeight.Normal,
                        color = colors.ink,
                    )
                    if (current) {
                        Text(
                            text = stringResource(R.string.foundation_workspace_current),
                            style = MaterialTheme.typography.labelLarge,
                            color = colors.accent,
                        )
                    }
                }
            }
            Spacer(Modifier.height(8.dp))
            if (!creating) {
                OutlinedButton(
                    onClick = { creating = true },
                    enabled = !busy,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(stringResource(R.string.foundation_workspace_new))
                }
            } else {
                BasaTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text(stringResource(R.string.foundation_workspace_name)) },
                    singleLine = true,
                    enabled = !busy,
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Button(
                        onClick = { create(asHub = false) },
                        enabled = !busy && name.isNotBlank(),
                        modifier = Modifier.weight(1f),
                    ) {
                        Text(stringResource(R.string.foundation_workspace_create_local))
                    }
                    OutlinedButton(
                        onClick = { create(asHub = true) },
                        enabled = !busy && name.isNotBlank(),
                        modifier = Modifier.weight(1f),
                    ) {
                        Text(stringResource(R.string.foundation_workspace_create_hub))
                    }
                }
            }
        }
    }
}
