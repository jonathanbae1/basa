package dev.basa.android.graph

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.home.HOME_GRAPH_DEPTH
import dev.basa.android.home.HOME_GRAPH_HIERARCHY
import dev.basa.android.home.HOME_GRAPH_ORPHANS
import dev.basa.android.home.HOME_GRAPH_TAGS
import dev.basa.android.home.homePreferences
import dev.basa.android.library.FlatGlass
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.GlassGroup
import dev.basa.android.ui.GlassGroupButton
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.feedback
import dev.basa.android.ui.glass
import dev.basa.android.ui.glassSource
import dev.basa.android.ui.rememberGlassBackdrop
import kotlinx.coroutines.CancellationException
import uniffi.basa_ffi.FfiGraphOptions

@Composable
fun GraphScreen(workspace: Workspace, navigator: Navigator, focus: String? = null) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val view = LocalView.current
    val prefs = remember(context) { homePreferences(context) }
    var orphans by rememberSaveable { mutableStateOf(prefs.getBoolean(HOME_GRAPH_ORPHANS, true)) }
    var tags by rememberSaveable { mutableStateOf(prefs.getBoolean(HOME_GRAPH_TAGS, false)) }
    var hierarchy by rememberSaveable { mutableStateOf(prefs.getBoolean(HOME_GRAPH_HIERARCHY, false)) }
    var depth by rememberSaveable { mutableIntStateOf(prefs.getInt(HOME_GRAPH_DEPTH, 1).coerceIn(1, 4)) }
    var scene by remember { mutableStateOf<GraphScene?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var selectedId by rememberSaveable { mutableStateOf<String?>(null) }
    var searching by rememberSaveable { mutableStateOf(false) }
    var query by rememberSaveable { mutableStateOf("") }
    var listMode by rememberSaveable { mutableStateOf(false) }
    val viewport = rememberGraphViewport()
    val fallback = stringResource(R.string.home_graph_failed)

    LaunchedEffect(workspace.generation, focus, orphans, tags, hierarchy, depth, attempt) {
        val options = FfiGraphOptions(
            orphans = orphans,
            tags = tags,
            hierarchy = hierarchy,
            focus = focus,
            depth = depth.toUInt(),
        )
        try {
            val next = workspace.perform { buildScene(it.graph(options)) }
            scene = next
            failure = null
            if (selectedId != null && next.node(selectedId) == null) selectedId = null
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            workspace.report(e)
            failure = workspace.message(e).takeIf { it.isNotBlank() } ?: fallback
        }
    }

    val term = query.trim()
    val matchMask = remember(scene, term) { scene?.matchMask(term) }
    val current = scene

    val backdrop = rememberGlassBackdrop()

    Column(Modifier.fillMaxSize().canvasBackground()) {
        FlatGlass {
            GraphToolbar(
                focus = focus,
                focusTitle = focus?.let { workspace.title(it) },
                scene = current,
                searching = searching,
                onToggleSearch = {
                    searching = !searching
                    if (!searching) query = ""
                },
                onShowAll = { navigator.go(Route.Graph(null)) },
                onFit = { viewport.reset() },
                orphans = orphans,
                onOrphans = { value ->
                    orphans = value
                    prefs.edit().putBoolean(HOME_GRAPH_ORPHANS, value).apply()
                },
                tags = tags,
                onTags = { value ->
                    tags = value
                    prefs.edit().putBoolean(HOME_GRAPH_TAGS, value).apply()
                },
                hierarchy = hierarchy,
                onHierarchy = { value ->
                    hierarchy = value
                    prefs.edit().putBoolean(HOME_GRAPH_HIERARCHY, value).apply()
                },
                depth = depth,
                onDepth = { value ->
                    val next = value.coerceIn(1, 4)
                    depth = next
                    prefs.edit().putInt(HOME_GRAPH_DEPTH, next).apply()
                },
                listMode = listMode,
                onToggleList = { listMode = !listMode },
            )
            if (searching) {
                GraphSearchField(
                    value = query,
                    onValueChange = { query = it },
                    onSubmit = {
                        val active = current ?: return@GraphSearchField
                        val match = active.firstMatch(term)
                        if (match != null) {
                            selectedId = match.id
                            viewport.centerOn(active, match)
                            view.feedback(Feedback.Selection)
                        }
                    },
                )
            }
        }
        Box(Modifier.fillMaxSize().padding(top = Space.heading)) {
            when {
                current == null && failure != null -> FailureState(
                    message = failure ?: fallback,
                    onRetry = {
                        failure = null
                        attempt++
                    },
                )
                current == null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    DelayedActivityMark()
                }
                current.nodes.isEmpty() -> ArtworkUnavailableView(
                    title = stringResource(R.string.home_graph_empty_title),
                    symbol = ImageVector.vectorResource(R.drawable.foundation_ic_graph),
                    description = stringResource(R.string.home_graph_empty_description),
                )
                listMode -> GraphNodeList(
                    scene = current,
                    focus = focus,
                    navigator = navigator,
                    modifier = Modifier.fillMaxSize(),
                )
                else -> {
                    GraphCanvas(
                        scene = current,
                        selectedId = selectedId,
                        focusId = focus,
                        matchMask = matchMask,
                        termActive = term.isNotEmpty(),
                        viewport = viewport,
                        onSelect = { id ->
                            if (id != selectedId) view.feedback(Feedback.Selection)
                            selectedId = id
                        },
                        modifier = Modifier.fillMaxSize().glassSource(backdrop),
                    )
                    CompositionLocalProvider(LocalGlassBackdrop provides backdrop) {
                        Column(
                            modifier = Modifier
                                .align(Alignment.BottomCenter)
                                .fillMaxWidth()
                                .padding(start = Space.screen, end = Space.screen, bottom = Space.group),
                            horizontalAlignment = Alignment.End,
                            verticalArrangement = Arrangement.spacedBy(Space.group),
                        ) {
                            Column(Modifier.glass()) {
                                GlassGroupButton(R.drawable.foundation_ic_add, stringResource(R.string.home_graph_zoom_in)) {
                                    viewport.zoom(1.25)
                                }
                                GlassGroupButton(R.drawable.graph_ic_minus, stringResource(R.string.home_graph_zoom_out)) {
                                    viewport.zoom(0.8)
                                }
                            }
                            val selected = current.node(selectedId)
                            if (selected != null) {
                                NodeCard(
                                    node = selected,
                                    focus = focus,
                                    onScope = { pageId -> navigator.go(Route.Graph(pageId)) },
                                    onOpen = { openNode(selected, navigator) },
                                )
                            }
                        }
                    }
                }
            }
            val stale = failure
            if (current != null && stale != null) {
                FlatGlass {
                    Row(
                        modifier = Modifier
                            .align(Alignment.TopCenter)
                            .fillMaxWidth()
                            .padding(horizontal = Space.screen)
                            .glass(radius = 20.dp)
                            .padding(horizontal = Space.card),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(Space.inline),
                    ) {
                        Text(
                            text = stale,
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.danger,
                            modifier = Modifier.weight(1f),
                        )
                        TextButton(
                            onClick = {
                                failure = null
                                attempt++
                            },
                            contentPadding = PaddingValues(0.dp),
                            modifier = Modifier.heightIn(min = 48.dp),
                        ) {
                            Text(stringResource(R.string.home_retry))
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun GraphToolbar(
    focus: String?,
    focusTitle: String?,
    scene: GraphScene?,
    searching: Boolean,
    onToggleSearch: () -> Unit,
    onShowAll: () -> Unit,
    onFit: () -> Unit,
    orphans: Boolean,
    onOrphans: (Boolean) -> Unit,
    tags: Boolean,
    onTags: (Boolean) -> Unit,
    hierarchy: Boolean,
    onHierarchy: (Boolean) -> Unit,
    depth: Int,
    onDepth: (Int) -> Unit,
    listMode: Boolean,
    onToggleList: () -> Unit,
) {
    val colors = LocalBasaColors.current
    var filterOpen by remember { mutableStateOf(false) }
    Row(
        modifier = Modifier.fillMaxWidth().padding(start = Space.screen, end = Space.screen, top = Space.heading),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        if (focus != null) {
            Text(
                text = stringResource(R.string.home_graph_around, focusTitle.orEmpty()),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            TextButton(
                onClick = onShowAll,
                contentPadding = PaddingValues(0.dp),
                modifier = Modifier.heightIn(min = 48.dp),
            ) {
                Text(stringResource(R.string.home_graph_show_all))
            }
        } else {
            val summary = when {
                scene == null -> ""
                scene.tagCount > 0 -> stringResource(
                    R.string.home_graph_counts_with_tags,
                    scene.pageCount,
                    scene.tagCount,
                    scene.links.size,
                )
                else -> stringResource(R.string.home_graph_counts, scene.pageCount, scene.links.size)
            }
            Text(
                text = summary,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
        }
        GlassGroup {
            GlassGroupButton(
                icon = if (searching) R.drawable.foundation_ic_close else R.drawable.foundation_ic_search,
                label = stringResource(if (searching) R.string.home_graph_close_search else R.string.home_graph_find_page),
                onClick = onToggleSearch,
            )
            GlassGroupButton(R.drawable.graph_ic_fit, stringResource(R.string.home_graph_fit), onClick = onFit)
            Box {
                GlassGroupButton(R.drawable.graph_ic_filter, stringResource(R.string.home_graph_filter)) { filterOpen = true }
                BasaDropdownMenu(expanded = filterOpen, onDismissRequest = { filterOpen = false }) {
                    FilterToggle(stringResource(R.string.home_graph_orphans), orphans, onOrphans)
                    FilterToggle(stringResource(R.string.home_graph_tags), tags, onTags)
                    FilterToggle(stringResource(R.string.home_graph_hierarchy), hierarchy, onHierarchy)
                    if (focus != null) {
                        HorizontalDivider(color = colors.line)
                        Text(
                            text = stringResource(R.string.home_graph_distance),
                            style = MaterialTheme.typography.labelMedium,
                            color = colors.secondary,
                            modifier = Modifier.padding(horizontal = Space.inline, vertical = Space.heading),
                        )
                        for (d in 1..4) {
                            DropdownMenuItem(
                                text = { Text(d.toString()) },
                                onClick = { onDepth(d) },
                                modifier = Modifier.semantics { selected = depth == d },
                                leadingIcon = { MenuCheck(depth == d) },
                            )
                        }
                    }
                }
            }
            GlassGroupButton(
                icon = if (listMode) R.drawable.foundation_ic_graph else R.drawable.library_ic_list,
                label = stringResource(if (listMode) R.string.home_graph_canvas else R.string.home_graph_list),
                onClick = onToggleList,
            )
        }
    }
}

/** The leading slot of a menu item that is on or off: a check, or its empty width. */
@Composable
private fun MenuCheck(on: Boolean) {
    if (on) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
            contentDescription = null,
            modifier = Modifier.size(20.dp),
        )
    } else {
        Spacer(Modifier.size(20.dp))
    }
}

@Composable
private fun FilterToggle(label: String, checked: Boolean, onToggle: (Boolean) -> Unit) {
    DropdownMenuItem(
        text = { Text(label) },
        onClick = { onToggle(!checked) },
        modifier = Modifier.semantics { toggleableState = ToggleableState(checked) },
        leadingIcon = { MenuCheck(checked) },
    )
}

@Composable
private fun GraphSearchField(value: String, onValueChange: (String) -> Unit, onSubmit: () -> Unit) {
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    GlassSearchField(
        value = value,
        onValueChange = onValueChange,
        placeholder = stringResource(R.string.home_graph_find_page),
        clearLabel = stringResource(R.string.home_search_clear),
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
            imeAction = ImeAction.Search,
        ),
        keyboardActions = KeyboardActions(onSearch = {
            onSubmit()
            focusManager.clearFocus()
            keyboard?.hide()
        }),
        modifier = Modifier.padding(start = Space.screen, end = Space.screen, top = Space.heading),
    )
}

@Composable
private fun NodeCard(
    node: GraphScene.Node,
    focus: String?,
    onScope: (String) -> Unit,
    onOpen: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .glass(radius = 20.dp)
            .padding(start = Space.card, end = Space.row, top = Space.row, bottom = Space.row),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
            Text(
                text = node.label,
                style = MaterialTheme.typography.titleMedium,
                color = colors.ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = linkCountText(node.degree),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
        }
        val pageId = node.pageId
        if (pageId != null && pageId != focus) {
            IconButton(onClick = { onScope(pageId) }, modifier = Modifier.size(48.dp)) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.library_ic_crosshair),
                    contentDescription = stringResource(R.string.home_graph_scope),
                    tint = colors.ink,
                    modifier = Modifier.size(22.dp),
                )
            }
        }
        FlatGlass {
            GlassButton(stringResource(R.string.home_graph_open), prominent = true, onClick = onOpen)
        }
    }
}

@Composable
private fun GraphNodeList(
    scene: GraphScene,
    focus: String?,
    navigator: Navigator,
    modifier: Modifier = Modifier,
) {
    val colors = LocalBasaColors.current
    LazyColumn(
        modifier = modifier.canvasBackground(),
        contentPadding = PaddingValues(start = Space.screen, end = Space.screen, bottom = Space.end),
    ) {
        items(scene.nodes, key = { it.id }) { node ->
            Column {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 56.dp)
                        .padding(vertical = Space.row),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(Space.inline),
                ) {
                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                        Text(
                            text = node.label,
                            style = MaterialTheme.typography.bodyLarge,
                            fontWeight = FontWeight.Medium,
                            color = colors.ink,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = linkCountText(node.degree),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                        )
                    }
                    val pageId = node.pageId
                    if (pageId != null && pageId != focus) {
                        TextButton(
                            onClick = { navigator.go(Route.Graph(pageId)) },
                            contentPadding = PaddingValues(0.dp),
                            modifier = Modifier.heightIn(min = 48.dp),
                        ) {
                            Text(stringResource(R.string.home_graph_focus))
                        }
                    }
                    TextButton(
                        onClick = { openNode(node, navigator) },
                        contentPadding = PaddingValues(0.dp),
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) {
                        Text(stringResource(R.string.home_graph_open))
                    }
                }
                HorizontalDivider(thickness = 0.5.dp, color = colors.line)
            }
        }
    }
}

@Composable
private fun linkCountText(degree: UInt): String =
    if (degree == 1u) {
        stringResource(R.string.home_graph_link_one)
    } else {
        stringResource(R.string.home_graph_link_many, degree.toInt())
    }

private fun openNode(node: GraphScene.Node, navigator: Navigator) {
    val page = node.pageId
    if (page != null) {
        navigator.open(page)
    } else {
        navigator.go(Route.Tag(node.id.trimStart('#')))
    }
}
