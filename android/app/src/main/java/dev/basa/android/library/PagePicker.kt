package dev.basa.android.library

import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace

@Composable fun PagePicker(workspace: Workspace, title: String, excluded: Set<String> = emptySet(), onChoose: (String) -> Unit, onDismiss: () -> Unit) = Unit
@Composable fun MovePages(workspace: Workspace, ids: List<String>, title: String? = null, currentKnown: Boolean = false, current: String? = null, onChoose: ((String?) -> Unit)? = null, onDismiss: () -> Unit) = Unit
