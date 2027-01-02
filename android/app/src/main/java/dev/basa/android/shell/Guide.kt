package dev.basa.android.shell

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space

private class GuideTopic(@DrawableRes val icon: Int, @StringRes val title: Int, @StringRes val body: Int)

private val GUIDE_TOPICS = listOf(
    GuideTopic(R.drawable.foundation_ic_home, R.string.foundation_tab_home, R.string.guide_home),
    GuideTopic(R.drawable.foundation_ic_tasks, R.string.foundation_tab_tasks, R.string.guide_tasks),
    GuideTopic(R.drawable.foundation_ic_meetings, R.string.home_drawer_meetings, R.string.guide_meetings),
    GuideTopic(R.drawable.foundation_ic_assistant, R.string.foundation_assistant, R.string.guide_assistant),
    GuideTopic(R.drawable.foundation_ic_inbox, R.string.foundation_tab_inbox, R.string.guide_inbox),
    GuideTopic(R.drawable.foundation_ic_sync, R.string.guide_sync_title, R.string.guide_sync),
)

/** What each part of the app is for: shown once after a fresh install, and again from Settings. */
@Composable
internal fun GuideSheet(navigator: Navigator) {
    val colors = LocalBasaColors.current
    BasaSheet(onClose = { navigator.dismiss() }) { close ->
        SheetHeader(
            title = stringResource(R.string.guide_title),
            closeLabel = stringResource(R.string.guide_close),
            onClose = close,
        )
        // Everything scrolls, so large text is never cut off.
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .weight(1f)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Space.screen, vertical = Space.group),
            verticalArrangement = Arrangement.spacedBy(Space.section),
        ) {
            Text(stringResource(R.string.guide_intro), style = MaterialTheme.typography.bodyLarge, color = colors.ink)
            for (topic in GUIDE_TOPICS) {
                Row(
                    modifier = Modifier.fillMaxWidth().semantics(mergeDescendants = true) {},
                    horizontalArrangement = Arrangement.spacedBy(Space.inline),
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(topic.icon),
                        contentDescription = null,
                        tint = colors.secondary,
                        modifier = Modifier.padding(top = 2.dp).size(22.dp),
                    )
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                        Text(
                            stringResource(topic.title),
                            modifier = Modifier.semantics { heading() },
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = colors.ink,
                        )
                        Text(stringResource(topic.body), style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
                    }
                }
            }
            GlassButton(
                text = stringResource(R.string.guide_start),
                modifier = Modifier.fillMaxWidth(),
                prominent = true,
                minHeight = 48.dp,
                onClick = close,
            )
        }
    }
}
