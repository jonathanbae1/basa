package dev.basa.android.tasks

import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import uniffi.basa_ffi.FfiTodo

@Composable fun TodoEditor(workspace: Workspace, navigator: Navigator, original: FfiTodo, isNew: Boolean, onClose: () -> Unit) = Unit
@Composable fun NewPersonalTask(workspace: Workspace, navigator: Navigator, pageId: String, onClose: () -> Unit) = Unit
