package dev.basa.android.library

import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator

@Composable fun TrashScreen(workspace: Workspace, navigator: Navigator) = Unit
@Composable fun TrashDialog(workspace: Workspace, navigator: Navigator, ids: List<String>, onDismiss: () -> Unit) = Unit
