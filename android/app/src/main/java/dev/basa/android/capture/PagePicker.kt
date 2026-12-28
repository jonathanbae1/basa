package dev.basa.android.capture

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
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
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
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
        OutlinedTextField(
            value = query,
            onValueChange = { query = it },
            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            singleLine = true,
            placeholder = { Text(stringResource(R.string.assist_search_pages)) },
            leadingIcon = {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_search),
                    contentDescription = null,
                )
            },
        )
        LazyColumn(Modifier.fillMaxSize()) {
            if (allowRoot && term.isEmpty()) {
                item(key = "\u0000root") {
                    PickerRow(
                        checked = selected.isEmpty(),
                        indentDp = 0,
                        onClick = { onPick(null) },
                    ) {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_home),
                            contentDescription = null,
                            modifier = Modifier.size(20.dp),
                        )
                        Spacer(Modifier.width(8.dp))
                        Text(stringResource(R.string.assist_top_level), style = MaterialTheme.typography.bodyLarge)
                    }
                }
            }
            items(pages, key = { it.id }) { node ->
                PickerRow(
                    checked = node.id in selected,
                    indentDp = if (term.isEmpty()) minOf(node.depth.toInt(), 4) * 12 else 0,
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
                        modifier = Modifier.padding(horizontal = 20.dp, vertical = 16.dp),
                    )
                }
            }
        }
    }
}

@Composable
internal fun PickerRow(
    checked: Boolean,
    indentDp: Int,
    enabled: Boolean = true,
    onClick: () -> Unit,
    content: @Composable () -> Unit,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .semantics { selected = checked }
            .padding(start = 16.dp + indentDp.dp, end = 16.dp, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(Modifier.weight(1f), verticalAlignment = Alignment.CenterVertically) { content() }
        if (checked) {
            Spacer(Modifier.width(8.dp))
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
        Spacer(Modifier.width(8.dp))
        Column(Modifier.weight(1f)) {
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
