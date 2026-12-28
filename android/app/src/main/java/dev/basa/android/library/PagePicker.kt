package dev.basa.android.library

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiPageKind
import uniffi.basa_ffi.FfiPageNode
import uniffi.basa_ffi.VaultException

/** A page tree entry reduced to what the pickers draw and filter. */
internal data class PickerPage(
    val id: String,
    val parentId: String?,
    val title: String,
    val path: String,
    val depth: Int,
    val kind: FfiPageKind,
    val isFolder: Boolean,
    val icon: String?,
)

internal fun FfiPageNode.toPickerPage(): PickerPage = PickerPage(
    id = id,
    parentId = parentId,
    title = title,
    path = path,
    depth = depth.toInt(),
    kind = kind,
    isFolder = isFolder,
    icon = icon,
)

internal fun titleMatches(title: String, term: String, locale: Locale = Locale.getDefault()): Boolean {
    if (term.isEmpty()) return true
    return title.lowercase(locale).contains(term.lowercase(locale))
}

internal fun pickPages(
    pages: List<PickerPage>,
    excluded: Set<String>,
    term: String,
    locale: Locale = Locale.getDefault(),
): List<PickerPage> = pages.filter { it.id !in excluded && titleMatches(it.title, term, locale) }

/** True when any moving page is a row of a database; the core refuses to move a row out of it. */
internal fun movingDatabaseRow(pages: List<PickerPage>, movingIds: Set<String>): Boolean {
    if (movingIds.isEmpty()) return false
    val byId = pages.associateBy { it.id }
    return movingIds.any { id ->
        val parentId = byId[id]?.parentId ?: return@any false
        byId[parentId]?.kind == FfiPageKind.DATABASE
    }
}

/**
 * Destinations for a move in tree preorder. A moving page's whole subtree is dropped before the title
 * filter runs, so a matching child inside a selected folder never becomes a destination.
 */
internal fun moveDestinations(
    pages: List<PickerPage>,
    movingIds: Set<String>,
    term: String,
    locale: Locale = Locale.getDefault(),
): List<PickerPage> {
    if (movingDatabaseRow(pages, movingIds)) return emptyList()
    val foldersOnly = pages.any { it.id in movingIds && it.isFolder }
    val result = ArrayList<PickerPage>()
    var excludedDepth: Int? = null
    for (node in pages) {
        if (excludedDepth != null) {
            if (node.depth > excludedDepth) continue
            excludedDepth = null
        }
        if (node.id in movingIds) {
            excludedDepth = node.depth
            continue
        }
        if (node.kind == FfiPageKind.CANVAS || node.kind == FfiPageKind.DATABASE) continue
        if (foldersOnly && !node.isFolder) continue
        if (!titleMatches(node.title, term, locale)) continue
        result.add(node)
    }
    return result
}

internal data class MoveParent(val known: Boolean, val id: String?)

/**
 * The parent the moving pages share, or an explicit one (including a known root). Mixed parents leave
 * every destination open, including Top level.
 */
internal fun moveParent(
    pages: List<PickerPage>,
    ids: List<String>,
    currentKnown: Boolean,
    current: String?,
): MoveParent {
    if (currentKnown) return MoveParent(known = true, id = current)
    if (ids.isEmpty()) return MoveParent(known = false, id = null)
    val byId = pages.associateBy { it.id }
    val parents = HashSet<String?>()
    for (id in ids) {
        parents.add(byId[id]?.parentId)
    }
    if (parents.size != 1) return MoveParent(known = false, id = null)
    return MoveParent(known = true, id = parents.first())
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PagePicker(
    workspace: Workspace,
    title: String,
    excluded: Set<String> = emptySet(),
    onChoose: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var query by rememberSaveable { mutableStateOf("") }
    val term = query.trim()
    val pages = remember(workspace.pages) { workspace.pages.map { it.toPickerPage() } }
    val filtered = remember(pages, excluded, term) { pickPages(pages, excluded, term) }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 24.dp).imePadding(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = title,
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = onDismiss) { Text(stringResource(R.string.library_cancel)) }
            }
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text(stringResource(R.string.library_picker_find)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            if (filtered.isEmpty()) {
                Box(
                    modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = stringResource(R.string.library_picker_no_matches),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                }
            } else {
                LazyColumn(modifier = Modifier.fillMaxWidth().heightIn(max = 380.dp)) {
                    items(filtered, key = { it.id }) { node ->
                        PickerRow(
                            node = node,
                            searching = term.isNotEmpty(),
                            onClick = {
                                onDismiss()
                                onChoose(node.id)
                            },
                        )
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun MovePages(
    workspace: Workspace,
    ids: List<String>,
    title: String? = null,
    currentKnown: Boolean = false,
    current: String? = null,
    onChoose: ((String?) -> Unit)? = null,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    var query by rememberSaveable { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var lastDestination by remember { mutableStateOf<String?>(null) }
    val term = query.trim()
    val pages = remember(workspace.pages) { workspace.pages.map { it.toPickerPage() } }
    val movingIds = remember(ids) { ids.toSet() }
    val rowLocked = remember(pages, movingIds) { movingDatabaseRow(pages, movingIds) }
    val destinations = remember(pages, movingIds, term) { moveDestinations(pages, movingIds, term) }
    val parent = remember(pages, ids, currentKnown, current) { moveParent(pages, ids, currentKnown, current) }
    val searching = term.isNotEmpty()
    val sheetTitle = title ?: if (ids.size > 1) {
        stringResource(R.string.library_move_title_many, ids.size)
    } else {
        stringResource(R.string.library_move_title)
    }

    val choose: (String?) -> Unit = { destination ->
        if (!busy) {
            if (onChoose != null) {
                onDismiss()
                onChoose(destination)
            } else {
                failure = null
                lastDestination = destination
                busy = true
                scope.launch {
                    try {
                        workspace.movePages(ids, destination)
                        onDismiss()
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        failure = workspace.message(error)
                        if (error !is VaultException.WriteRefused) workspace.report(error)
                    } finally {
                        busy = false
                    }
                }
            }
        }
    }

    ModalBottomSheet(
        onDismissRequest = { if (!busy) onDismiss() },
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 24.dp).imePadding(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = sheetTitle,
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                if (busy) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(20.dp),
                        strokeWidth = 2.dp,
                        color = colors.accent,
                    )
                }
                TextButton(onClick = onDismiss, enabled = !busy) { Text(stringResource(R.string.library_cancel)) }
            }
            OutlinedTextField(
                value = query,
                onValueChange = { query = it },
                placeholder = { Text(stringResource(R.string.library_move_find)) },
                singleLine = true,
                enabled = !busy,
                modifier = Modifier.fillMaxWidth(),
            )
            failure?.let { message ->
                Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = message,
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.danger,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(onClick = { choose(lastDestination) }, enabled = !busy) {
                        Text(stringResource(R.string.library_retry))
                    }
                }
            }
            LazyColumn(modifier = Modifier.fillMaxWidth().heightIn(max = 380.dp)) {
                if (rowLocked) {
                    item(key = "row-locked") {
                        Text(
                            text = stringResource(R.string.library_move_row_locked),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                            modifier = Modifier.padding(vertical = 16.dp),
                        )
                    }
                }
                if (!searching && !rowLocked) {
                    item(key = "top-level") {
                        val atRoot = parent.known && parent.id == null
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 48.dp)
                                .clickable(enabled = !busy && !atRoot) { choose(null) }
                                .padding(vertical = 12.dp)
                                .semantics { selected = atRoot },
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_home),
                                contentDescription = null,
                                tint = colors.secondary,
                                modifier = Modifier.size(24.dp),
                            )
                            Spacer(Modifier.size(12.dp))
                            Text(
                                text = stringResource(R.string.library_move_top_level),
                                style = MaterialTheme.typography.bodyLarge,
                                color = colors.ink,
                                modifier = Modifier.weight(1f),
                            )
                            if (atRoot) {
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                                    contentDescription = null,
                                    tint = colors.accent,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                        }
                    }
                }
                items(destinations, key = { it.id }) { node ->
                    val here = parent.known && parent.id == node.id
                    PickerRow(
                        node = node,
                        searching = searching,
                        checked = here,
                        disabled = here || busy,
                        onClick = { choose(node.id) },
                    )
                }
                if (destinations.isEmpty() && searching && !rowLocked) {
                    item(key = "no-matches") {
                        Box(
                            modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = stringResource(R.string.library_picker_no_matches),
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.secondary,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun PickerRow(
    node: PickerPage,
    searching: Boolean,
    checked: Boolean = false,
    disabled: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clickable(enabled = !disabled, onClick = onClick)
            .padding(vertical = 10.dp)
            .padding(start = if (searching) 0.dp else (minOf(node.depth, 4) * 12).dp)
            .semantics { selected = checked },
        verticalAlignment = Alignment.CenterVertically,
    ) {
        PageMark(icon = node.icon, kind = node.kind, isFolder = node.isFolder)
        Spacer(Modifier.size(12.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = node.title,
                style = MaterialTheme.typography.bodyLarge,
                color = if (disabled && !checked) colors.muted else colors.ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            if (searching && node.parentId != null) {
                Text(
                    text = node.path,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (checked) {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                contentDescription = null,
                tint = colors.accent,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}
