package dev.basa.android.library

import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator

@Composable fun PageMenu(workspace: Workspace, navigator: Navigator, pageId: String, isOpen: Boolean = false, inDrawer: Boolean = false, onDismiss: () -> Unit = {}) = Unit
