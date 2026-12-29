package dev.basa.android.meetings

import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Sheet
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ActivityMark
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import dev.basa.android.ui.glass
import dev.basa.android.ui.pressSwell

/** The meeting that goes on while its sheet is closed. Takes no room when there is none. */
@Composable
fun MeetingBar(workspace: Workspace, navigator: Navigator) {
    val session = workspace.meetings
    val phase = session.phase
    val recording by Recording.state.collectAsState()
    if (!session.isActive || navigator.sheet == Sheet.Meeting) {
        Box(Modifier.fillMaxWidth())
        return
    }
    val colors = LocalBasaColors.current
    val source = remember { MutableInteractionSource() }
    val title = when (phase) {
        MeetingPhase.Recording -> if (session.recordingPaused) {
            stringResource(R.string.meetings_bar_paused)
        } else {
            stringResource(R.string.meetings_bar_recording)
        }
        is MeetingPhase.Transcribing -> stringResource(
            R.string.meetings_bar_transcribing,
            (phase.progress.coerceIn(0f, 1f) * 100f).toInt(),
        )
        MeetingPhase.Summarizing -> stringResource(R.string.meetings_bar_summarizing)
        MeetingPhase.Review -> stringResource(R.string.meetings_bar_review)
        is MeetingPhase.Stuck -> stringResource(R.string.meetings_bar_stuck)
        is MeetingPhase.Pending -> stringResource(R.string.meetings_phase_recorded)
        MeetingPhase.Setup -> if (session.starting) stringResource(R.string.meetings_setup_starting) else ""
    }
    Box(
        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.screen, vertical = Space.heading),
        contentAlignment = Alignment.Center,
    ) {
        Row(
            modifier = Modifier
                .widthIn(max = 384.dp)
                .fillMaxWidth()
                .pressSwell(source, 1.03f)
                .glass()
                // The pause button brings its own space around the icon.
                .padding(start = Space.card, end = if (phase == MeetingPhase.Recording) Space.line else Space.card),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = 48.dp)
                    .clickable(interactionSource = source, indication = null) { navigator.show(Sheet.Meeting) }
                    .semantics { contentDescription = title },
                horizontalArrangement = Arrangement.spacedBy(Space.inline),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Box(Modifier.size(40.dp, 28.dp), contentAlignment = Alignment.Center) {
                    when (phase) {
                        MeetingPhase.Recording -> MeetingWave(
                            meter = Recording.meter,
                            paused = session.recordingPaused,
                            compact = true,
                            modifier = Modifier.size(40.dp, 28.dp),
                        )
                        is MeetingPhase.Transcribing -> ActivityMark(ActivityKind.Listening, Modifier.size(22.dp))
                        MeetingPhase.Summarizing -> ActivityMark(ActivityKind.Writing, Modifier.size(22.dp))
                        is MeetingPhase.Stuck -> Text(
                            text = "!",
                            style = MaterialTheme.typography.titleMedium,
                            color = colors.danger,
                        )
                        else -> Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                            contentDescription = null,
                            tint = colors.accent,
                            modifier = Modifier.size(20.dp),
                        )
                    }
                }
                Text(
                    text = title,
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                if (phase == MeetingPhase.Recording) {
                    Text(
                        text = meetingClock(recording.frames),
                        style = MaterialTheme.typography.bodyMedium.copy(fontFeatureSettings = "tnum"),
                        color = colors.secondary,
                    )
                }
            }
            if (phase == MeetingPhase.Recording) {
                val resumes = session.recordingPaused && session.agreed
                val label = when {
                    !session.recordingPaused -> stringResource(R.string.meetings_bar_pause)
                    resumes -> stringResource(R.string.meetings_bar_resume)
                    else -> stringResource(R.string.meetings_bar_open_to_resume)
                }
                IconButton(
                    onClick = {
                        if (!session.recordingPaused || resumes) session.togglePause()
                        else navigator.show(Sheet.Meeting)
                    },
                    modifier = Modifier.size(48.dp).semantics { contentDescription = label },
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(
                            if (session.recordingPaused) R.drawable.meetings_ic_play else R.drawable.meetings_ic_pause,
                        ),
                        contentDescription = null,
                        tint = colors.ink,
                    )
                }
            }
        }
    }
}
