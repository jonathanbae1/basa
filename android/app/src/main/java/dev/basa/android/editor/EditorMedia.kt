package dev.basa.android.editor

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import dev.basa.android.app.Workspace

@Composable fun rememberEditorServices(workspace: Workspace, visitId: String, onNotice: (String) -> Unit): EditorServices = error("Unavailable")
@Composable fun EditorMediaLayer(services: EditorServices, modifier: Modifier = Modifier) = Unit
