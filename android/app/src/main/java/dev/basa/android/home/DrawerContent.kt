package dev.basa.android.home

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.boundsInRoot
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.library.PageMenu
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.shell.Sheet
import dev.basa.android.shell.Tab
import dev.basa.android.ui.BasaMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.workspaceAccent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiPageNode

private data class DrawerBranch(val page: FfiPageNode, val hasChildren: Boolean)

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun DrawerContent(workspace: Workspace, navigator: Navigator, close: () -> Unit) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val prefs = remember(context) { homePreferences(context) }
    val scope = rememberCoroutineScope()
    val listState = rememberLazyListState()
    var expanded by rememberSaveable(
        workspace.stateKey,
        stateSaver = listSaver(
            save = { it.toList() },
            restore = { it.toSet() },
        ),
    ) { mutableStateOf(emptySet<String>()) }
    var alphabetical by remember { mutableStateOf(prefs.getBoolean(HOME_DRAWER_ALPHABETICAL, false)) }
    var chosen by remember { mutableStateOf<Set<String>?>(null) }
    var pagesMenu by remember { mutableStateOf(false) }
    var dragSource by remember { mutableStateOf<String?>(null) }
    var dragTarget by remember { mutableStateOf<String?>(null) }
    val rowBounds = remember { HashMap<String, Rect>() }
    val syncState by workspace.sync.state.collectAsState()

    LaunchedEffect(workspace.focusedFolder) {
        val folder = workspace.focusedFolder
        if (folder != null) expanded = expanded + folder
    }
    LaunchedEffect(workspace.pages, workspace.focusedFolder) {
        val folder = workspace.focusedFolder
        if (folder != null && workspace.page(folder)?.isFolder != true) workspace.focus(null)
    }

    val baseTree = remember(workspace.pages) { PageTree(workspace.pages) }
    val focused = workspace.focusedFolder?.let { workspace.page(it) }?.takeIf { it.isFolder }
    val treePages = remember(workspace.pages, focused?.id, alphabetical) {
        val pages = if (focused != null) listOf(focused) + baseTree.descendants(focused.id) else workspace.pages
        if (alphabetical) PageTree(pages).alphabetical() else pages
    }
    val branches = remember(treePages, expanded) {
        val result = ArrayList<DrawerBranch>()
        var visibleDepth = treePages.firstOrNull()?.depth ?: 0u
        for ((index, page) in treePages.withIndex()) {
            if (page.depth > visibleDepth) continue
            val hasChildren = index + 1 < treePages.size && treePages[index + 1].depth > page.depth
            result.add(DrawerBranch(page, hasChildren))
            visibleDepth = page.depth + if (page.id in expanded) 1u else 0u
        }
        result
    }
    val favorites = remember(workspace.pages, workspace.favorites) {
        PageTree(workspace.pages).ordered(workspace.favorites)
    }
    val topDepth = treePages.firstOrNull()?.depth ?: 0u
    val showCollapseAll = branches.any { it.hasChildren && it.page.id in expanded }
    val surviving = workspace.pages.map { it.id }.filter { id -> chosen?.contains(id) == true }

    fun navigate(route: Route) {
        close()
        if (workspace.navigator.route != route) {
            workspace.application.emitFeedback(Feedback.Selection)
            navigator.go(route)
        }
    }

    fun toggleBranch(page: FfiPageNode, open: Boolean) {
        workspace.application.emitFeedback(Feedback.Selection)
        expanded = if (open) {
            expanded - page.id - baseTree.descendants(page.id).map { it.id }
        } else {
            expanded + page.id
        }
    }

    fun validDrop(source: String, target: String): Boolean {
        if (source == target) return false
        if (workspace.page(source) == null || workspace.page(target) == null) return false
        return workspace.descendants(source).none { it.id == target }
    }

    fun drop(source: String, target: String) {
        if (!validDrop(source, target)) return
        scope.launch {
            try {
                workspace.movePages(listOf(source), target)
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            }
        }
    }

    val favoritesCount = favorites.size
    val treeStartIndex = 5 + if (favorites.isNotEmpty()) 1 + favoritesCount else 0
    LaunchedEffect(navigator.drawerOpen) {
        if (!navigator.drawerOpen) return@LaunchedEffect
        val route = workspace.navigator.route
        if (route !is Route.Page) return@LaunchedEffect
        val targetId = workspace.ancestors(route.pageId).firstOrNull { it.id !in expanded }?.id ?: route.pageId
        val offset = branches.indexOfFirst { it.page.id == targetId }
        if (offset >= 0) {
            val treeOffset = treeStartIndex + 1 + if (focused != null) 1 else 0
            listState.scrollToItem((treeOffset + offset).coerceAtLeast(0))
        }
    }

    Column(modifier = Modifier.fillMaxSize().background(colors.sidebar)) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            val icon = workspace.settings.icon?.takeIf { it.isNotEmpty() }
            Box(
                modifier = Modifier
                    .size(48.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .clickable(onClickLabel = stringResource(R.string.home_drawer_workspace_hint)) {
                        close()
                        navigator.show(Sheet.Appearance)
                    },
                contentAlignment = Alignment.Center,
            ) {
                if (icon != null) {
                    val accent = workspaceAccent(workspace.settings.color)
                    Box(
                        modifier = Modifier
                            .size(30.dp)
                            .clip(RoundedCornerShape(7.dp))
                            .background(accent.copy(alpha = 0.18f)),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(icon, style = MaterialTheme.typography.titleMedium)
                    }
                } else {
                    BasaMark(30.dp)
                }
            }
            Row(
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = 48.dp)
                    .clip(RoundedCornerShape(10.dp))
                    .clickable(onClickLabel = stringResource(R.string.foundation_workspace_switcher)) {
                        close()
                        navigator.show(Sheet.Workspaces)
                    },
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Text(
                    text = workspace.settings.name?.takeIf { it.isNotEmpty() }
                        ?: stringResource(R.string.foundation_workspace_default_name),
                    modifier = Modifier.weight(1f),
                    style = MaterialTheme.typography.titleMedium,
                    fontWeight = FontWeight.Bold,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.library_ic_expand_more),
                    contentDescription = null,
                    tint = colors.secondary,
                    modifier = Modifier.size(20.dp),
                )
            }
        }

        Box(modifier = Modifier.weight(1f).fillMaxWidth()) {
            LazyColumn(
                state = listState,
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(horizontal = 8.dp, vertical = 6.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                item(key = "today") {
                    DrawerNavRow(
                        title = stringResource(R.string.home_drawer_today),
                        icon = R.drawable.foundation_ic_sun,
                        selected = false,
                    ) {
                        close()
                        workspace.application.emitFeedback(Feedback.Selection)
                        workspace.today()
                    }
                }
                item(key = "calendar") {
                    DrawerNavRow(
                        title = stringResource(R.string.home_drawer_calendar),
                        icon = R.drawable.foundation_ic_calendar,
                        selected = workspace.navigator.route == Route.Calendar,
                    ) { navigate(Route.Calendar) }
                }
                item(key = "meetings") {
                    DrawerNavRow(
                        title = stringResource(R.string.home_drawer_meetings),
                        icon = R.drawable.foundation_ic_meetings,
                        selected = workspace.navigator.route == Route.Meetings,
                    ) { navigate(Route.Meetings) }
                }
                item(key = "assistant") {
                    DrawerNavRow(
                        title = stringResource(R.string.home_drawer_assistant),
                        icon = R.drawable.foundation_ic_assistant,
                        selected = false,
                    ) {
                        close()
                        workspace.application.emitFeedback(Feedback.Selection)
                        workspace.askAssistant(null)
                    }
                }
                item(key = "templates") {
                    DrawerNavRow(
                        title = stringResource(R.string.home_drawer_templates),
                        icon = R.drawable.foundation_ic_starters,
                        selected = workspace.navigator.route == Route.Templates,
                    ) { navigate(Route.Templates) }
                }
                if (favorites.isNotEmpty()) {
                    item(key = "favorites_heading") {
                        DrawerHeading(stringResource(R.string.home_drawer_favorites))
                    }
                    items(favorites, key = { "favorite.${it.id}" }) { page ->
                        DrawerPageRow(
                            workspace = workspace,
                            navigator = navigator,
                            page = page,
                            rowKey = "favorite.${page.id}",
                            selected = workspace.navigator.route == Route.Page(page.id),
                            chosen = chosen,
                            onToggleChosen = { id ->
                                chosen = chosen?.let { set -> if (id in set) set - id else set + id } ?: setOf(id)
                            },
                            onOpen = {
                                close()
                                if (workspace.navigator.route != Route.Page(page.id)) {
                                    workspace.application.emitFeedback(Feedback.Selection)
                                    navigator.open(page.id)
                                }
                            },
                            onSelect = { chosen = setOf(page.id) },
                            onBounds = { rect -> rowBounds[page.id] = rect },
                            rowCenter = { id -> rowBounds[id]?.center?.y ?: 0f },
                            dragSource = dragSource,
                            dragTarget = dragTarget,
                            onDragStart = {
                                dragSource = page.id
                                dragTarget = null
                            },
                            onDragMove = { centerY ->
                                val target = rowBounds.entries.firstOrNull { (id, rect) ->
                                    id != page.id && centerY in rect.top..rect.bottom
                                }?.key
                                dragTarget = target?.takeIf { validDrop(page.id, it) }
                            },
                            onDragEnd = {
                                val target = dragTarget
                                dragSource = null
                                dragTarget = null
                                if (target != null) drop(page.id, target)
                            },
                            onDragCancel = {
                                dragSource = null
                                dragTarget = null
                            },
                          )
                    }
                }
                item(key = "pages_heading") {
                    Row(
                        modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(top = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = stringResource(R.string.home_drawer_pages),
                            modifier = Modifier.weight(1f).padding(start = 22.dp),
                            style = MaterialTheme.typography.labelMedium,
                            fontWeight = FontWeight.SemiBold,
                            color = colors.secondary,
                        )
                        if (showCollapseAll) {
                            TextButton(onClick = {
                                workspace.application.emitFeedback(Feedback.Selection)
                                expanded = emptySet()
                            }) {
                                Text(stringResource(R.string.home_drawer_collapse_all), style = MaterialTheme.typography.labelMedium)
                            }
                        }
                        Box {
                            IconButton(
                                onClick = { pagesMenu = true },
                                modifier = Modifier.size(48.dp),
                            ) {
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_more),
                                    contentDescription = stringResource(R.string.home_drawer_pages_actions),
                                    tint = colors.secondary,
                                )
                            }
                            BasaDropdownMenu(expanded = pagesMenu, onDismissRequest = { pagesMenu = false }) {
                                PagesMenuItem(R.string.home_drawer_new_page) {
                                    pagesMenu = false
                                    close()
                                    workspace.newPage(workspace.focusedFolder)
                                }
                                PagesMenuItem(R.string.home_drawer_new_folder) {
                                    pagesMenu = false
                                    close()
                                    navigator.show(Sheet.NewFolder(workspace.focusedFolder))
                                }
                                PagesMenuItem(R.string.home_drawer_new_database) {
                                    pagesMenu = false
                                    close()
                                    workspace.newDatabase(workspace.focusedFolder)
                                }
                                PagesMenuItem(R.string.home_drawer_from_template) {
                                    pagesMenu = false
                                    close()
                                    navigator.show(Sheet.NewFromTemplate(workspace.focusedFolder))
                                }
                                HorizontalDivider()
                                PagesMenuItem(R.string.home_drawer_select_pages) {
                                    pagesMenu = false
                                    chosen = emptySet()
                                }
                                PagesMenuItem(R.string.home_drawer_expand_all) {
                                    pagesMenu = false
                                    expanded = treePages.mapNotNull { it.parentId }.toSet()
                                }
                                HorizontalDivider()
                                Text(
                                    text = stringResource(R.string.home_drawer_sort),
                                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
                                    style = MaterialTheme.typography.labelSmall,
                                    color = colors.muted,
                                )
                                PagesMenuItem(R.string.home_drawer_manual_order, checked = !alphabetical) {
                                    pagesMenu = false
                                    if (alphabetical) {
                                        alphabetical = false
                                        prefs.edit().putBoolean(HOME_DRAWER_ALPHABETICAL, false).apply()
                                    }
                                }
                                PagesMenuItem(R.string.home_drawer_by_title, checked = alphabetical) {
                                    pagesMenu = false
                                    if (!alphabetical) {
                                        alphabetical = true
                                        prefs.edit().putBoolean(HOME_DRAWER_ALPHABETICAL, true).apply()
                                    }
                                }
                            }
                        }
                    }
                }
                if (focused != null) {
                    item(key = "focus") {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 48.dp)
                                .clickable(onClickLabel = stringResource(R.string.home_drawer_unfocus_hint)) {
                                    workspace.application.emitFeedback(Feedback.Selection)
                                    workspace.focus(null)
                                }
                                .padding(start = 22.dp, end = 12.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            Icon(
                                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                                contentDescription = null,
                                tint = colors.accent,
                                modifier = Modifier.size(18.dp),
                            )
                            Text(
                                text = stringResource(R.string.home_drawer_only_in, focused.title),
                                modifier = Modifier.weight(1f),
                                style = MaterialTheme.typography.bodyMedium,
                                fontWeight = FontWeight.Medium,
                                color = colors.accent,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
                if (workspace.pages.isEmpty()) {
                    item(key = "pages_empty") {
                        Column(
                            modifier = Modifier.fillMaxWidth().padding(start = 22.dp, end = 12.dp, top = 8.dp, bottom = 8.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text(
                                text = stringResource(R.string.home_drawer_no_pages),
                                style = MaterialTheme.typography.bodyMedium,
                                fontWeight = FontWeight.Medium,
                                color = colors.secondary,
                            )
                            val hubUnconfigured = syncState.configuration == null &&
                                syncState.status != dev.basa.android.sync.HubStatus.LOADING
                            Text(
                                text = stringResource(
                                    if (hubUnconfigured) R.string.home_drawer_no_pages_hub_hint
                                    else R.string.home_drawer_no_pages_hint,
                                ),
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.secondary,
                            )
                        }
                    }
                } else {
                    items(branches, key = { "tree.${it.page.id}" }) { branch ->
                        val page = branch.page
                        DrawerBranchRow(
                            workspace = workspace,
                            navigator = navigator,
                            branch = branch,
                            depth = (page.depth - topDepth).toInt().coerceIn(0, 6),
                            open = page.id in expanded,
                            selected = workspace.navigator.route == Route.Page(page.id),
                            chosen = chosen,
                            onToggleBranch = { toggleBranch(page, !(page.id in expanded)) },
                            onToggleChosen = { id ->
                                chosen = chosen?.let { set -> if (id in set) set - id else set + id } ?: setOf(id)
                            },
                            onOpen = {
                                close()
                                if (workspace.navigator.route != Route.Page(page.id)) {
                                    workspace.application.emitFeedback(Feedback.Selection)
                                    navigator.open(page.id)
                                }
                            },
                            onSelect = { chosen = setOf(page.id) },
                            onBounds = { rect -> rowBounds[page.id] = rect },
                            rowCenter = { id -> rowBounds[id]?.center?.y ?: 0f },
                            dragTarget = dragTarget,
                            dragEnabled = chosen == null,
                            onDragStart = {
                                dragSource = page.id
                                dragTarget = null
                            },
                            onDragMove = { centerY ->
                                val target = rowBounds.entries.firstOrNull { (id, rect) ->
                                    id != page.id && centerY in rect.top..rect.bottom
                                }?.key
                                dragTarget = target?.takeIf { validDrop(page.id, it) }
                            },
                            onDragEnd = {
                                val target = dragTarget
                                dragSource = null
                                dragTarget = null
                                if (target != null) drop(page.id, target)
                            },
                            onDragCancel = {
                                dragSource = null
                                dragTarget = null
                            },
                        )
                    }
                }
                item(key = "library_heading") {
                    DrawerHeading(stringResource(R.string.home_drawer_library))
                }
                item(key = "tags") {
                    DrawerNavRow(
                        title = stringResource(R.string.home_drawer_tags),
                        icon = R.drawable.foundation_ic_tag,
                        selected = workspace.navigator.route == Route.Tags,
                    ) { navigate(Route.Tags) }
                }
                item(key = "graph") {
                    DrawerNavRow(
                        title = stringResource(R.string.home_drawer_graph),
                        icon = R.drawable.foundation_ic_graph,
                        selected = workspace.navigator.route == Route.Graph(null),
                    ) { navigate(Route.Graph(null)) }
                }
                item(key = "files") {
                    DrawerNavRow(
                        title = stringResource(R.string.home_drawer_files),
                        icon = R.drawable.foundation_ic_folder,
                        selected = workspace.navigator.route == Route.Files,
                    ) { navigate(Route.Files) }
                }
                item(key = "trash") {
                    DrawerNavRow(
                        title = stringResource(R.string.home_drawer_trash),
                        icon = R.drawable.foundation_ic_trash,
                        selected = workspace.navigator.route == Route.Trash,
                    ) { navigate(Route.Trash) }
                }
            }
        }

        HorizontalDivider(
            modifier = Modifier.padding(horizontal = 20.dp),
            color = colors.ink.copy(alpha = if (colors.dark) 0.12f else 0.08f),
        )
        val selection = chosen
        if (selection != null) {
            Row(
                modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = pluralStringResource(R.plurals.home_drawer_selected_count, surviving.size, surviving.size),
                    modifier = Modifier.padding(start = 14.dp).weight(1f),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
                val disabled = surviving.isEmpty() || workspace.working
                val moveLabel = stringResource(R.string.home_drawer_move)
                val favoriteLabel = stringResource(R.string.home_drawer_add_favorite)
                IconButton(
                    onClick = {
                        chosen = null
                        workspace.pin(surviving, true)
                    },
                    enabled = !disabled,
                    modifier = Modifier
                        .size(48.dp)
                        .semantics { contentDescription = favoriteLabel },
                ) {
                    StarIcon(if (disabled) colors.muted else colors.ink)
                }
                IconButton(
                    onClick = {
                        val roots = workspace.outermost(surviving)
                        chosen = null
                        if (roots.isNotEmpty()) navigator.show(Sheet.Move(roots))
                    },
                    enabled = !disabled,
                    modifier = Modifier.size(48.dp),
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_folder),
                        contentDescription = moveLabel,
                        tint = if (disabled) colors.muted else colors.ink,
                    )
                }
                IconButton(
                    onClick = {
                        val roots = workspace.outermost(surviving)
                        chosen = null
                        if (roots.isNotEmpty()) navigator.show(Sheet.Trash(roots))
                    },
                    enabled = !disabled,
                    modifier = Modifier.size(48.dp),
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                        contentDescription = stringResource(R.string.home_drawer_trash_action),
                        tint = if (disabled) colors.muted else colors.danger,
                    )
                }
                TextButton(onClick = { chosen = null }, modifier = Modifier.heightIn(min = 48.dp)) {
                    Text(stringResource(R.string.home_drawer_done), fontWeight = FontWeight.Medium)
                }
            }
        } else {
            val statusTitle = stringResource(dev.basa.android.sync.hubStatusLabel(syncState.status))
            val attention = syncState.problem != null ||
                syncState.status == dev.basa.android.sync.HubStatus.ATTENTION
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable {
                        close()
                        workspace.application.emitFeedback(Feedback.Selection)
                        navigator.show(Sheet.Settings())
                    }
                    .heightIn(min = 48.dp)
                    .padding(start = 22.dp, end = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_settings),
                    contentDescription = null,
                    tint = colors.secondary,
                    modifier = Modifier.size(24.dp),
                )
                Text(
                    text = stringResource(R.string.home_drawer_settings),
                    modifier = Modifier.weight(1f),
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = statusTitle,
                    modifier = Modifier.weight(1f),
                    style = MaterialTheme.typography.bodySmall,
                    color = if (attention) colors.danger else colors.secondary,
                    textAlign = TextAlign.End,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
private fun DrawerHeading(title: String) {
    val colors = LocalBasaColors.current
    Text(
        text = title,
        modifier = Modifier.fillMaxWidth().padding(start = 22.dp, top = 20.dp, bottom = 4.dp),
        style = MaterialTheme.typography.labelMedium,
        fontWeight = FontWeight.SemiBold,
        color = colors.secondary,
    )
}

@Composable
private fun DrawerNavRow(
    title: String,
    icon: Int,
    selected: Boolean,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val shape = RoundedCornerShape(12.dp)
    val background = if (selected) Modifier.background(colors.ink.copy(alpha = if (colors.dark) 0.095f else 0.055f), shape) else Modifier
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .then(background)
            .clickable(role = Role.Button, onClick = onClick)
            .padding(start = 22.dp, end = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(icon),
            contentDescription = null,
            tint = colors.secondary,
            modifier = Modifier.size(22.dp),
        )
        Text(
            text = title,
            style = MaterialTheme.typography.bodyLarge,
            fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Medium,
            color = colors.ink,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun PagesMenuItem(label: Int, checked: Boolean? = null, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    DropdownMenuItem(
        text = { Text(stringResource(label)) },
        onClick = onClick,
        trailingIcon = if (checked == true) {
            {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                    contentDescription = null,
                    tint = colors.accent,
                )
            }
        } else null,
    )
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun DrawerPageRow(
    workspace: Workspace,
    navigator: Navigator,
    page: FfiPageNode,
    rowKey: String,
    selected: Boolean,
    chosen: Set<String>?,
    onToggleChosen: (String) -> Unit,
    onOpen: () -> Unit,
    onSelect: () -> Unit,
    onBounds: (Rect) -> Unit,
    rowCenter: (String) -> Float,
    dragSource: String?,
    dragTarget: String?,
    onDragStart: () -> Unit,
    onDragMove: (Float) -> Unit,
    onDragEnd: () -> Unit,
    onDragCancel: () -> Unit,
) {
    val colors = LocalBasaColors.current
    var menu by remember { mutableStateOf(false) }
    val marked = chosen?.contains(page.id) == true
    val dragging = dragSource == page.id
    val dropping = dragTarget == page.id
    val shape = RoundedCornerShape(12.dp)
    val rowModifier = Modifier
        .fillMaxWidth()
        .heightIn(min = 48.dp)
        .then(
            when {
                dropping -> Modifier.background(colors.accent.copy(alpha = 0.16f), shape)
                selected -> Modifier.background(colors.ink.copy(alpha = if (colors.dark) 0.095f else 0.055f), shape)
                else -> Modifier
            },
        )
        .onGloballyPositioned { coordinates -> onBounds(coordinates.boundsInRoot()) }
    Box(modifier = rowModifier) {
        Row(
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Spacer(Modifier.width(48.dp))
            if (chosen != null) {
                Box(
                    modifier = Modifier
                        .size(24.dp)
                        .combinedClickable(onClick = { onToggleChosen(page.id) }),
                    contentAlignment = Alignment.Center,
                ) {
                    if (marked) {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                            contentDescription = null,
                            tint = colors.accent,
                            modifier = Modifier.size(20.dp),
                        )
                    } else {
                        Canvas(Modifier.size(18.dp)) {
                            drawCircle(color = colors.secondary, style = Stroke(width = 1.5.dp.toPx()))
                        }
                    }
                }
            } else {
                PageMark(icon = page.icon, kind = page.kind, isFolder = page.isFolder)
            }
            Row(
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = 48.dp)
                    .combinedClickable(
                        onClick = { if (chosen != null) onToggleChosen(page.id) else onOpen() },
                        onLongClick = if (chosen == null) ({ menu = true }) else null,
                    )
                    .padding(start = 10.dp, end = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = page.title,
                    style = MaterialTheme.typography.bodyLarge,
                    fontWeight = if (selected) FontWeight.Medium else FontWeight.Normal,
                    color = if (dragging) colors.muted else colors.ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (chosen == null) {
                val dragLabel = stringResource(R.string.home_drawer_drag_page, page.title)
                Box(
                    modifier = Modifier
                        .size(40.dp)
                        .semantics { contentDescription = dragLabel }
                        .pointerInput(page.id, rowKey) {
                            var startY = 0f
                            var total = 0f
                            detectDragGestures(
                                onDragStart = {
                                    startY = rowCenter(page.id)
                                    total = 0f
                                    onDragStart()
                                },
                                onDrag = { change, dragAmount ->
                                    change.consume()
                                    total += dragAmount.y
                                    onDragMove(startY + total)
                                },
                                onDragEnd = { onDragEnd() },
                                onDragCancel = { onDragCancel() },
                            )
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_menu),
                        contentDescription = null,
                        tint = colors.muted,
                        modifier = Modifier.size(16.dp),
                    )
                }
            }
        }
        BasaDropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            PageMenu(workspace, navigator, page.id, isOpen = menu, inDrawer = true, onDismiss = { menu = false })
            HorizontalDivider()
            DropdownMenuItem(
                text = { Text(stringResource(R.string.home_drawer_select)) },
                onClick = {
                    menu = false
                    onSelect()
                },
            )
        }
    }
}

@Composable
private fun DrawerBranchRow(
    workspace: Workspace,
    navigator: Navigator,
    branch: DrawerBranch,
    depth: Int,
    open: Boolean,
    selected: Boolean,
    chosen: Set<String>?,
    onToggleBranch: () -> Unit,
    onToggleChosen: (String) -> Unit,
    onOpen: () -> Unit,
    onSelect: () -> Unit,
    onBounds: (Rect) -> Unit,
    rowCenter: (String) -> Float,
    dragTarget: String?,
    dragEnabled: Boolean,
    onDragStart: () -> Unit,
    onDragMove: (Float) -> Unit,
    onDragEnd: () -> Unit,
    onDragCancel: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val page = branch.page
    var menu by remember { mutableStateOf(false) }
    val marked = chosen?.contains(page.id) == true
    val dropping = dragTarget == page.id
    val shape = RoundedCornerShape(12.dp)
    val rowModifier = Modifier
        .fillMaxWidth()
        .heightIn(min = 48.dp)
        .then(
            when {
                dropping -> Modifier.background(colors.accent.copy(alpha = 0.16f), shape)
                selected -> Modifier.background(colors.ink.copy(alpha = if (colors.dark) 0.095f else 0.055f), shape)
                else -> Modifier
            },
        )
        .onGloballyPositioned { coordinates -> onBounds(coordinates.boundsInRoot()) }
    Box(modifier = rowModifier) {
        Row(
            modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            if (depth > 0) {
                Box(modifier = Modifier.width((depth * 16).dp).height(48.dp)) {
                    val connector = colors.ink.copy(alpha = if (colors.dark) 0.14f else 0.085f)
                    Canvas(modifier = Modifier.fillMaxSize()) {
                        val step = 16.dp.toPx()
                        val xBase = 8.dp.toPx()
                        for (level in 0 until depth) {
                            drawLine(
                                color = connector,
                                start = Offset(xBase + level * step, 0f),
                                end = Offset(xBase + level * step, size.height),
                                strokeWidth = 1.dp.toPx(),
                            )
                        }
                    }
                }
            }
            if (branch.hasChildren) {
                val branchLabel = stringResource(
                    if (open) R.string.home_drawer_collapse else R.string.home_drawer_expand,
                    page.title,
                )
                val branchState = stringResource(
                    if (open) R.string.home_drawer_expanded else R.string.home_drawer_collapsed,
                )
                Box(
                    modifier = Modifier
                        .size(48.dp)
                        .clickable(role = Role.Button, onClick = onToggleBranch)
                        .semantics {
                            contentDescription = branchLabel
                            stateDescription = branchState
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Canvas(modifier = Modifier.size(14.dp).rotate(if (open) 90f else 0f)) {
                        val path = Path()
                        path.moveTo(size.width * 0.36f, size.height * 0.22f)
                        path.lineTo(size.width * 0.68f, size.height * 0.5f)
                        path.lineTo(size.width * 0.36f, size.height * 0.78f)
                        drawPath(path, colors.secondary, style = Stroke(width = 1.6.dp.toPx()))
                    }
                }
            } else {
                Spacer(Modifier.size(48.dp))
            }
            Row(
                modifier = Modifier
                    .weight(1f)
                    .heightIn(min = 48.dp)
                    .combinedClickable(
                        onClick = { if (chosen != null) onToggleChosen(page.id) else onOpen() },
                        onLongClick = if (chosen == null) ({ menu = true }) else null,
                    )
                    .padding(start = 4.dp, end = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                if (chosen != null) {
                    if (marked) {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                            contentDescription = null,
                            tint = colors.accent,
                            modifier = Modifier.size(20.dp),
                        )
                    } else {
                        Canvas(Modifier.size(18.dp)) {
                            drawCircle(color = colors.secondary, style = Stroke(width = 1.5.dp.toPx()))
                        }
                    }
                } else {
                    PageMark(icon = page.icon, kind = page.kind, isFolder = page.isFolder)
                }
                Text(
                    text = page.title,
                    modifier = Modifier.weight(1f),
                    style = MaterialTheme.typography.bodyLarge,
                    fontWeight = if (selected) FontWeight.Medium else FontWeight.Normal,
                    color = colors.ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (chosen == null && dragEnabled) {
                val dragLabel = stringResource(R.string.home_drawer_drag_page, page.title)
                Box(
                    modifier = Modifier
                        .size(40.dp)
                        .semantics { contentDescription = dragLabel }
                        .pointerInput(page.id) {
                            var startY = 0f
                            var total = 0f
                            detectDragGestures(
                                onDragStart = {
                                    startY = rowCenter(page.id)
                                    total = 0f
                                    onDragStart()
                                },
                                onDrag = { change, dragAmount ->
                                    change.consume()
                                    total += dragAmount.y
                                    onDragMove(startY + total)
                                },
                                onDragEnd = { onDragEnd() },
                                onDragCancel = { onDragCancel() },
                            )
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_menu),
                        contentDescription = null,
                        tint = colors.muted,
                        modifier = Modifier.size(16.dp),
                    )
                }
            }
        }
        BasaDropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            PageMenu(workspace, navigator, page.id, isOpen = menu, inDrawer = true, onDismiss = { menu = false })
            HorizontalDivider()
            DropdownMenuItem(
                text = { Text(stringResource(R.string.home_drawer_select)) },
                onClick = {
                    menu = false
                    onSelect()
                },
            )
        }
    }
}

@Composable
private fun StarIcon(tint: Color, size: androidx.compose.ui.unit.Dp = 22.dp) {
    Canvas(modifier = Modifier.size(size)) {
        val path = Path()
        val cx = this.size.width / 2f
        val cy = this.size.height / 2f
        val outer = this.size.minDimension * 0.46f
        val inner = outer * 0.45f
        for (i in 0 until 10) {
            val radius = if (i % 2 == 0) outer else inner
            val angle = Math.toRadians(-90.0 + i * 36.0)
            val x = cx + (kotlin.math.cos(angle) * radius).toFloat()
            val y = cy + (kotlin.math.sin(angle) * radius).toFloat()
            if (i == 0) path.moveTo(x, y) else path.lineTo(x, y)
        }
        path.close()
        drawPath(path, tint, style = Stroke(width = 1.6.dp.toPx()))
    }
}
