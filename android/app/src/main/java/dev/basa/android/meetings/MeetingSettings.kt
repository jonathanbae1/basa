package dev.basa.android.meetings

import androidx.compose.runtime.Composable
import dev.basa.android.app.Workspace

@Composable fun MeetingSettings(workspace: Workspace, onBack: () -> Unit) = Unit
@Composable fun MeetingSettingsRow(workspace: Workspace, onOpen: () -> Unit) = Unit
suspend fun installedSpeechCount(workspace: Workspace): Int = error("Unavailable")
