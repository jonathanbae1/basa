package dev.basa.android.home

import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import uniffi.basa_ffi.FfiPageNode

@Composable fun HomeScreen(workspace: Workspace, navigator: Navigator) = Unit
@Composable fun HomePageRow(workspace: Workspace, navigator: Navigator, page: FfiPageNode, detail: String? = null) = Unit
