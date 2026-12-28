package dev.basa.android.library

import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace
import uniffi.basa_ffi.FfiPageDiff

@Composable fun RevisionDiff(diff: FfiPageDiff, snapshot: Boolean = false, heading: String? = null, detail: String? = null) = Unit
@Composable fun LoadRevisionDiff(workspace: Workspace, pageId: String, from: String?, to: String?, snapshot: Boolean = false, heading: String? = null, detail: String? = null, onLoaded: (Boolean) -> Unit) = Unit
