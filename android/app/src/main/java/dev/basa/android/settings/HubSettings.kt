package dev.basa.android.settings

import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace
import dev.basa.android.sync.HubState

@Composable fun SyncStatus(state: HubState) = Unit
@Composable fun HubSetup(workspace: Workspace, onDone: () -> Unit) = Unit
@Composable fun MeteredConsent(sizeBytes: ULong?, onConfirm: () -> Unit, onDismiss: () -> Unit) = Unit
