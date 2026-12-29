package dev.basa.android.capture

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.Space
import uniffi.basa_ffi.FfiPageNode

/**
 * Searchable page list shared by capture destinations, assistant context and upkeep rules.
 * [selected] marks every chosen row; with [allowRoot] an empty selection means the top level.
 */
@Composable
internal fun PagePicker(w: Workspace, selected: Set<String>, allowRoot: Boolean, onPick: (String?) -> Unit) {
    var query by rememberSaveable { mutableStateOf("") }
    val term = query.trim()
    val pages = remember(w.pages, term) {
        if (term.isEmpty()) w.pages
        else w.pages.filter { it.title.contains(term, ignoreCase = true) || it.path.contains(term, ignoreCase = true) }
    }
    Column(Modifier.fillMaxSize()) {
        // The hosts differ, and some are content that the bars' glass samples: the field must not sample that.
        CompositionLocalProvider(LocalGlassBackdrop provides null) {
            GlassSearchField(
                value = query,
                onValueChange = { query = it },
                placeholder = stringResource(R.string.assist_search_pages),
                clearLabel = stringResource(R.string.meetings_clear_search),
                modifier = Modifier.padding(horizontal = Space.screen).padding(bottom = Space.group),
            )
        }
        LazyColumn(
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(start = Space.screen, end = Space.screen, bottom = Space.end),
        ) {
            if (allowRoot && term.isEmpty()) {
                item(key = "\u0000root") {
                    RootRow(
                        checked = selected.isEmpty(),
                        modifier = Modifier.padding(bottom = Space.group),
                        onClick = { onPick(null) },
                    )
                }
            }
            itemsIndexed(pages, key = { _, node -> node.id }) { index, node ->
                PickerRow(
                    checked = node.id in selected,
                    indentDp = if (term.isEmpty()) minOf(node.depth.toInt(), 4) * 12 else 0,
                    modifier = Modifier.groupedRow(first = index == 0, last = index == pages.lastIndex),
                    onClick = { onPick(node.id) },
                ) {
                    PageStock(node, showPath = term.isNotEmpty())
                }
            }
            if (pages.isEmpty() && term.isNotEmpty()) {
                item(key = "\u0000empty") {
                    Text(
                        text = stringResource(R.string.assist_no_matching_pages),
                        style = MaterialTheme.typography.bodyMedium,
                        color = LocalBasaColors.current.secondary,
                        modifier = Modifier.padding(top = Space.section),
                    )
                }
            }
        }
    }
}

/** One row of a card that a lazy list builds row by row: rounded at the card's ends, divided in between. */
@Composable
internal fun Modifier.groupedRow(first: Boolean, last: Boolean): Modifier {
    val colors = LocalBasaColors.current
    val top = if (first) CardRadius else 0.dp
    val bottom = if (last) CardRadius else 0.dp
    return clip(RoundedCornerShape(topStart = top, topEnd = top, bottomEnd = bottom, bottomStart = bottom))
        .background(colors.card)
        .drawBehind {
            if (first) return@drawBehind
            val width = 0.5.dp.toPx()
            drawLine(colors.line, Offset(Space.card.toPx(), width / 2), Offset(size.width, width / 2), width)
        }
}

private val CardRadius = 18.dp

/** The choice of no page at all, as its own card. */
@Composable
internal fun RootRow(checked: Boolean, onClick: () -> Unit, modifier: Modifier = Modifier) {
    PickerRow(
        checked = checked,
        indentDp = 0,
        modifier = modifier.groupedRow(first = true, last = true),
        onClick = onClick,
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_home),
            contentDescription = null,
            tint = LocalBasaColors.current.secondary,
            modifier = Modifier.size(24.dp),
        )
        Text(
            text = stringResource(R.string.assist_top_level),
            style = MaterialTheme.typography.bodyLarge,
            color = LocalBasaColors.current.ink,
            modifier = Modifier.padding(start = Space.inline),
        )
    }
}

@Composable
internal fun PickerRow(
    checked: Boolean,
    indentDp: Int,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
    content: @Composable () -> Unit,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .semantics { selected = checked }
            .heightIn(min = 48.dp)
            .padding(start = Space.card + indentDp.dp, end = Space.card, top = Space.row, bottom = Space.row),
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) { content() }
        if (checked) {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                contentDescription = stringResource(R.string.assist_selected),
                tint = colors.accent,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}

@Composable
internal fun PageStock(node: FfiPageNode, showPath: Boolean, modifier: Modifier = Modifier) {
    val colors = LocalBasaColors.current
    Row(modifier = modifier, verticalAlignment = Alignment.CenterVertically) {
        PageMark(icon = node.icon, kind = node.kind, isFolder = node.isFolder)
        Column(Modifier.weight(1f).padding(start = Space.inline), verticalArrangement = Arrangement.spacedBy(Space.line)) {
            Text(
                text = node.title,
                style = MaterialTheme.typography.bodyLarge,
                color = colors.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            if (showPath && node.parentId != null) {
                Text(
                    text = node.path,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}
