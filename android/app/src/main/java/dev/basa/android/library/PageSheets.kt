package dev.basa.android.library

import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Sheet

@Composable fun PageSheets(workspace: Workspace, navigator: Navigator, sheet: Sheet) = Unit
@Composable fun IconPicker(current: String?, onChoose: (String?) -> Unit, onDismiss: () -> Unit) = Unit
