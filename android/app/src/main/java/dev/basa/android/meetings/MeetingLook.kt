package dev.basa.android.meetings

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import dev.basa.android.ui.surfaceCard

/** The scrolling body of a meeting sheet. The header above it already leaves its gap. */
@Composable
internal fun SheetBody(spacing: Dp = Space.group, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = Space.screen)
            .padding(bottom = Space.end),
        verticalArrangement = Arrangement.spacedBy(spacing),
        content = content,
    )
}

/** A card of rows. Each row brings its own space above and below. */
@Composable
internal fun MeetingCard(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(modifier = modifier.fillMaxWidth().surfaceCard().padding(horizontal = Space.card), content = content)
}

/** A card of text and controls that are not rows. */
@Composable
internal fun MeetingBlock(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = modifier.fillMaxWidth().surfaceCard().padding(Space.card),
        verticalArrangement = Arrangement.spacedBy(Space.row),
        content = content,
    )
}

@Composable
internal fun RowDivider(modifier: Modifier = Modifier) {
    HorizontalDivider(modifier = modifier, thickness = 0.5.dp, color = LocalBasaColors.current.line)
}

@Composable
internal fun SectionTitle(text: String, modifier: Modifier = Modifier) {
    Text(
        text = text,
        style = MaterialTheme.typography.titleMedium,
        fontWeight = FontWeight.SemiBold,
        color = LocalBasaColors.current.ink,
        modifier = modifier.semantics { heading() },
    )
}

/** The explanation under a group. */
@Composable
internal fun Footnote(text: String, modifier: Modifier = Modifier) {
    Text(
        text = text,
        style = MaterialTheme.typography.bodySmall,
        color = LocalBasaColors.current.secondary,
        modifier = modifier,
    )
}

/** A row of a card that does something when tapped. */
@Composable
internal fun ActionRow(text: String, color: Color = LocalBasaColors.current.accent, onClick: () -> Unit) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = 48.dp)
            .padding(vertical = Space.row),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text = text, style = MaterialTheme.typography.bodyLarge, color = color)
    }
}

/** A row that opens a chooser: what is being set, what it is set to, and "Change". */
@Composable
internal fun ChangeRow(title: String, value: String? = null, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .heightIn(min = 48.dp)
            .padding(vertical = Space.row),
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
            Text(text = title, style = MaterialTheme.typography.bodyLarge, color = colors.ink)
            if (value != null) {
                Text(text = value, style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
            }
        }
        Text(
            text = stringResource(R.string.meetings_setup_change),
            style = MaterialTheme.typography.bodyMedium,
            color = colors.accent,
        )
    }
}
