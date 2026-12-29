package dev.basa.android.folders

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.library.FlatGlass
import dev.basa.android.library.PageMenu
import dev.basa.android.library.RowChevron
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.Space
import dev.basa.android.ui.feedback
import dev.basa.android.ui.folderColor
import dev.basa.android.ui.surfaceCard
import uniffi.basa_ffi.FfiPageNode

/** The folder's descendants in preorder, with how many pages lie below each node. */
internal class FolderTree(val nodes: List<FfiPageNode>) {
    data class Line(val page: FfiPageNode, val level: Int, val below: Int) {
        val id: String get() = page.id
    }

    private val below: IntArray

    init {
        val counts = IntArray(nodes.size)
        val open = ArrayDeque<Int>()
        for (index in nodes.indices) {
            while (open.isNotEmpty() && nodes[open.last()].depth >= nodes[index].depth) {
                val last = open.removeLast()
                counts[last] = index - last - 1
            }
            open.addLast(index)
        }
        while (open.isNotEmpty()) {
            val last = open.removeLast()
            counts[last] = nodes.size - last - 1
        }
        below = counts
    }

    val size: Int get() = nodes.size
    val branchIds: Set<String>
        get() = nodes.indices.filter { below[it] > 0 }.map { nodes[it].id }.toSet()

    val hasChildren: Boolean get() = below.any { it > 0 }

    fun belowOf(id: String): Int {
        val index = nodes.indexOfFirst { it.id == id }
        return if (index < 0) 0 else below[index]
    }

    /** Top-level pages directly inside the folder. */
    val top: List<Line>
        get() = children(0, nodes.size, 0).map { it.second }

    /** The given top pages with everything below an expanded one. */
    fun lines(top: List<Line>, expanded: Set<String>): List<Line> {
        if (top.none { it.below > 0 && it.id in expanded }) return top
        val wanted = top.map { it.id }.toSet()
        val result = mutableListOf<Line>()
        fun add(from: Int, to: Int, level: Int) {
            for ((index, line) in children(from, to, level)) {
                if (level == 0 && line.page.id !in wanted) continue
                result.add(line)
                if (line.below > 0 && line.page.id in expanded) {
                    add(index + 1, index + 1 + line.below, level + 1)
                }
            }
        }
        add(0, nodes.size, 0)
        return result
    }

    private fun children(from: Int, to: Int, level: Int): List<Pair<Int, Line>> {
        val result = mutableListOf<Pair<Int, Line>>()
        var index = from
        while (index < to) {
            result.add(index to Line(nodes[index], level, below[index]))
            index += below[index] + 1
        }
        return result
    }

    /** All descendants whose title contains `term`, case-insensitively, in tree order. */
    fun search(term: String): List<FfiPageNode> {
        val trimmed = term.trim()
        if (trimmed.isEmpty()) return emptyList()
        return nodes.filter { it.title.contains(trimmed, ignoreCase = true) }
    }

    fun title(id: String?): String? = nodes.firstOrNull { it.id == id }?.title

    companion object {
        internal fun withFolderTitle(tree: FolderTree, folderId: String, folderTitle: String, parentId: String?): String? {
            if (parentId == folderId) return folderTitle
            return tree.title(parentId)
        }
    }
}

/** A section heading, with the section's one action on the same line. */
@Composable
internal fun FolderHeading(text: String, modifier: Modifier = Modifier, action: String? = null, onAction: () -> Unit = {}) {
    val colors = LocalBasaColors.current
    Row(
        modifier = modifier.fillMaxWidth().padding(top = Space.section, bottom = Space.heading),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        Text(
            text = text,
            color = colors.ink,
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            modifier = Modifier.weight(1f).semantics { heading() },
        )
        if (action != null) {
            // Its touch target overflows the heading's line, so the gaps around the heading stay as they are.
            TextButton(
                onClick = onAction,
                contentPadding = PaddingValues(0.dp),
                modifier = Modifier.height(24.dp).requiredHeight(48.dp),
            ) {
                Text(action)
            }
        }
    }
}

@Composable
internal fun FolderNote(title: String, text: String) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth().padding(top = Space.section),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.heading),
    ) {
        Text(
            title,
            color = colors.ink,
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            textAlign = TextAlign.Center,
        )
        Text(text, color = colors.secondary, style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
    }
}

@Composable
internal fun FolderCard(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .surfaceCard(cornerRadius = 14.dp)
            .padding(horizontal = Space.card),
        content = content,
    )
}

@Composable
internal fun FolderDivider() {
    // Every row of a folder card leads with a 24 dp mark: the divider starts where its text does.
    HorizontalDivider(
        modifier = Modifier.padding(start = 24.dp + Space.inline),
        thickness = 0.5.dp,
        color = LocalBasaColors.current.line,
    )
}

/** Opens a page and offers the Library page menu on long press. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun FolderPageLink(
    workspace: Workspace,
    navigator: Navigator,
    page: FfiPageNode,
    detail: String? = null,
    modifier: Modifier = Modifier,
) {
    val colors = LocalBasaColors.current
    val view = LocalView.current
    var menuOpen by remember(page.id) { mutableStateOf(false) }
    Box(modifier = modifier) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .combinedClickable(
                    onClick = {
                        view.feedback(Feedback.Selection)
                        navigator.open(page.id)
                    },
                    onLongClick = { menuOpen = true },
                )
                .padding(vertical = Space.row),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.inline),
        ) {
            PageMark(icon = page.icon, kind = page.kind, isFolder = page.isFolder)
            Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                Text(
                    text = page.title.ifEmpty { stringResource(R.string.home_folder_untitled) },
                    color = colors.ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                detail?.let {
                    Text(
                        text = it,
                        color = colors.secondary,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
        BasaDropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
            PageMenu(
                workspace = workspace,
                navigator = navigator,
                pageId = page.id,
                isOpen = menuOpen,
                inDrawer = false,
                onDismiss = { menuOpen = false },
            )
        }
    }
}

@Composable
internal fun FolderDisclosure(
    page: FfiPageNode,
    below: Int,
    expanded: Boolean,
    onToggle: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val view = LocalView.current
    val label = stringResource(
        if (expanded) R.string.home_folder_collapse_title else R.string.home_folder_expand_title,
        page.title.ifEmpty { stringResource(R.string.home_folder_untitled) },
    )
    val count = pluralStringResource(R.plurals.home_folder_plural_pages, below, below)
    Row(
        modifier = Modifier
            .defaultMinSize(minWidth = 48.dp, minHeight = 48.dp)
            .semantics {
                contentDescription = label
                stateDescription = count
            }
            .clickable {
                view.feedback(Feedback.Selection)
                onToggle()
            }
            .padding(start = Space.inline),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.heading, Alignment.End),
    ) {
        Text(below.toString(), color = colors.secondary, style = MaterialTheme.typography.bodyMedium)
        RowChevron(Modifier.rotate(if (expanded) 90f else 0f))
    }
}

@Composable
internal fun FolderTreeRow(
    workspace: Workspace,
    navigator: Navigator,
    line: FolderTree.Line,
    expanded: Set<String>,
    onExpanded: (Set<String>) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(start = (minOf(line.level, 6) * 20).dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        FolderPageLink(
            workspace = workspace,
            navigator = navigator,
            page = line.page,
            modifier = Modifier.weight(1f),
        )
        if (line.below > 0) {
            val open = line.page.id in expanded
            FolderDisclosure(
                page = line.page,
                below = line.below,
                expanded = open,
                onToggle = {
                    onExpanded(
                        if (open) expanded - line.page.id else expanded + line.page.id,
                    )
                },
            )
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun FolderCardItem(
    workspace: Workspace,
    navigator: Navigator,
    line: FolderTree.Line,
    childLayouts: Map<String, FolderLayout>,
    modifier: Modifier = Modifier,
) {
    val colors = LocalBasaColors.current
    val view = LocalView.current
    val page = line.page
    val layout = childLayouts[page.id] ?: FolderLayout()
    val coverArt: FolderArt? = when (val cover = layout.cover) {
        is FolderCover.Drawn -> cover.art
        FolderCover.Automatic -> FolderArt.automatic(page.id)
        FolderCover.Hidden -> null
    }
    val ground = folderColor(folderPaletteIndex(page.id))
    val shape = RoundedCornerShape(14.dp)
    var menuOpen by remember(page.id) { mutableStateOf(false) }
    Box {
        Column(
            modifier = modifier
                .surfaceCard(cornerRadius = 14.dp)
                .clip(shape)
                .combinedClickable(
                    onClick = {
                        view.feedback(Feedback.Selection)
                        navigator.open(page.id)
                    },
                    onLongClick = { menuOpen = true },
                ),
        ) {
            if (coverArt != null) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(ground.copy(alpha = if (colors.dark) 0.08f else 0.12f)),
                ) {
                    FolderCoverView(folderId = page.id, art = coverArt, height = 46.dp)
                }
            }
            Column(
                modifier = Modifier.padding(Space.card),
                verticalArrangement = Arrangement.spacedBy(Space.line),
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.inline),
                ) {
                    if (page.isFolder && page.icon.isNullOrEmpty()) {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_folder),
                            contentDescription = null,
                            tint = ground,
                            modifier = Modifier.size(18.dp),
                        )
                    } else {
                        PageMark(icon = page.icon, kind = page.kind, isFolder = page.isFolder)
                    }
                    Text(
                        text = page.title.ifEmpty { stringResource(R.string.home_folder_untitled) },
                        color = colors.ink,
                        fontWeight = FontWeight.Medium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Text(
                    text = if (line.below == 0) {
                        stringResource(R.string.home_folder_card_empty)
                    } else {
                        pluralStringResource(R.plurals.home_folder_plural_pages, line.below, line.below)
                    },
                    color = colors.secondary,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
        BasaDropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
            PageMenu(
                workspace = workspace,
                navigator = navigator,
                pageId = page.id,
                isOpen = menuOpen,
                inDrawer = false,
                onDismiss = { menuOpen = false },
            )
        }
    }
}

@Composable
private fun CardGrid(
    lines: List<FolderTree.Line>,
    workspace: Workspace,
    navigator: Navigator,
    childLayouts: Map<String, FolderLayout>,
) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.group)) {
        for (row in lines.chunked(2)) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.group)) {
                for (line in row) {
                    FolderCardItem(
                        workspace = workspace,
                        navigator = navigator,
                        line = line,
                        childLayouts = childLayouts,
                        modifier = Modifier.weight(1f),
                    )
                }
                if (row.size == 1) Spacer(Modifier.weight(1f))
            }
        }
    }
}

/** The pages section on the Overview tab. */
@Composable
internal fun FolderPagesPreview(
    workspace: Workspace,
    navigator: Navigator,
    tree: FolderTree,
    layout: FolderLayout,
    childLayouts: Map<String, FolderLayout>,
    expanded: Set<String>,
    onExpanded: (Set<String>) -> Unit,
    onShowAllPages: () -> Unit,
) {
    val top = tree.top
    val cards = top.filter { it.page.isFolder || (layout.cards && it.below > 0) }
    val rest = top.filter { !(it.page.isFolder || (layout.cards && it.below > 0)) }
    val hidden = cards.size > PAGE_LIMIT || rest.size > PAGE_LIMIT
    val showAll = if (hidden) stringResource(R.string.home_folder_show_all_pages, tree.size) else null
    if (cards.isNotEmpty()) {
        FolderHeading(
            text = stringResource(
                if (cards.all { it.page.isFolder }) R.string.home_folder_folders else R.string.home_folder_folders_and_pages,
            ),
            action = showAll.takeIf { rest.isEmpty() },
            onAction = onShowAllPages,
        )
        CardGrid(
            lines = cards.take(PAGE_LIMIT),
            workspace = workspace,
            navigator = navigator,
            childLayouts = childLayouts,
        )
    }
    if (rest.isNotEmpty()) {
        FolderHeading(stringResource(R.string.home_folder_pages), action = showAll, onAction = onShowAllPages)
        FolderCard {
            val lines = tree.lines(rest.take(PAGE_LIMIT), expanded)
            for ((index, line) in lines.withIndex()) {
                FolderTreeRow(
                    workspace = workspace,
                    navigator = navigator,
                    line = line,
                    expanded = expanded,
                    onExpanded = onExpanded,
                )
                if (index != lines.lastIndex) FolderDivider()
            }
        }
    }
}

private const val PAGE_LIMIT = 12
private const val SEARCH_FROM = 6

@Composable
private fun FolderSearchField(query: String, onQueryChange: (String) -> Unit) {
    val keyboard = LocalSoftwareKeyboardController.current
    FlatGlass {
        GlassSearchField(
            value = query,
            onValueChange = onQueryChange,
            placeholder = stringResource(R.string.home_folder_search_hint),
            clearLabel = stringResource(R.string.home_folder_clear_search),
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                imeAction = ImeAction.Search,
            ),
            keyboardActions = KeyboardActions(onSearch = { keyboard?.hide() }),
        )
    }
}

/** The Pages tab: search, expand/collapse all, branch cards when chosen, and the complete tree. */
@OptIn(ExperimentalLayoutApi::class)
internal fun LazyListScope.folderPagesTab(
    workspace: Workspace,
    navigator: Navigator,
    folderId: String,
    folderTitle: String,
    tree: FolderTree,
    layout: FolderLayout,
    childLayouts: Map<String, FolderLayout>,
    expanded: Set<String>,
    onExpanded: (Set<String>) -> Unit,
    query: String,
    onQueryChange: (String) -> Unit,
    onNewPage: () -> Unit,
    onNewFolder: () -> Unit,
) {
    val searchable = tree.size >= SEARCH_FROM
    val term = query.trim()
    if (searchable) {
        item(key = "folder-search") {
            Box(Modifier.padding(top = Space.group)) {
                FolderSearchField(query, onQueryChange)
            }
        }
    }
    if (tree.size == 0) {
        item(key = "folder-empty-pages") {
            FolderNote(
                title = stringResource(R.string.home_folder_no_pages_title),
                text = stringResource(R.string.home_folder_no_pages_body),
            )
        }
        return
    }
    if (searchable && term.isNotEmpty()) {
        val found = tree.search(term)
        if (found.isEmpty()) {
            item(key = "folder-no-match") {
                FolderNote(
                    title = stringResource(R.string.home_folder_no_matching_pages),
                    text = stringResource(R.string.home_folder_no_matching_pages_body),
                )
            }
        } else {
            item(key = "folder-matches") {
                FolderCard(modifier = Modifier.padding(top = Space.group)) {
                    for ((index, page) in found.withIndex()) {
                        FolderPageLink(
                            workspace = workspace,
                            navigator = navigator,
                            page = page,
                            detail = FolderTree.withFolderTitle(tree, folderId, folderTitle, page.parentId),
                        )
                        if (index != found.lastIndex) FolderDivider()
                    }
                }
            }
        }
        return
    }
    item(key = "folder-pages-actions") {
        FlowRow(
            modifier = Modifier.fillMaxWidth().padding(top = Space.heading),
            horizontalArrangement = Arrangement.spacedBy(Space.group, Alignment.End),
        ) {
            if (tree.hasChildren) {
                val anyExpanded = expanded.any { it in tree.branchIds }
                TextButton(
                    onClick = { onExpanded(if (anyExpanded) emptySet() else tree.branchIds) },
                    contentPadding = PaddingValues(0.dp),
                ) {
                    Text(
                        stringResource(
                            if (anyExpanded) R.string.home_folder_collapse_all else R.string.home_folder_expand_all,
                        ),
                    )
                }
            }
            Spacer(Modifier.weight(1f))
            TextButton(onClick = onNewPage, contentPadding = PaddingValues(0.dp)) {
                Text(stringResource(R.string.home_folder_new_page))
            }
            TextButton(onClick = onNewFolder, contentPadding = PaddingValues(0.dp)) {
                Text(stringResource(R.string.home_folder_new_folder))
            }
        }
    }
    val top = tree.top
    var rest = top
    if (layout.cards) {
        val cards = top.filter { it.below > 0 }
        rest = top.filter { it.below == 0 }
        for ((index, row) in cards.chunked(2).withIndex()) {
            item(key = "folder-cards-$index-${row.first().id}") {
                Row(
                    modifier = Modifier.fillMaxWidth().padding(top = Space.group),
                    horizontalArrangement = Arrangement.spacedBy(Space.group),
                ) {
                    for (line in row) {
                        FolderCardItem(
                            workspace = workspace,
                            navigator = navigator,
                            line = line,
                            childLayouts = childLayouts,
                            modifier = Modifier.weight(1f),
                        )
                    }
                    if (row.size == 1) Spacer(Modifier.weight(1f))
                }
            }
        }
    }
    val lines = tree.lines(rest, expanded)
    if (lines.size <= 100) {
        item(key = "folder-tree") {
            FolderCard(modifier = Modifier.padding(top = Space.group)) {
                for ((index, line) in lines.withIndex()) {
                    FolderTreeRow(
                        workspace = workspace,
                        navigator = navigator,
                        line = line,
                        expanded = expanded,
                        onExpanded = onExpanded,
                    )
                    if (index != lines.lastIndex) FolderDivider()
                }
            }
        }
    } else {
        items(lines.size, key = { "folder-tree-${lines[it].page.id}" }) { index ->
            val line = lines[index]
            FolderTreeRow(
                workspace = workspace,
                navigator = navigator,
                line = line,
                expanded = expanded,
                onExpanded = onExpanded,
                modifier = Modifier
                    .background(LocalBasaColors.current.card)
                    .heightIn(min = 48.dp)
                    .padding(horizontal = Space.card),
            )
            if (index != lines.lastIndex) FolderDivider()
        }
    }
}
