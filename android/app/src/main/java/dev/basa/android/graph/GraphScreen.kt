package dev.basa.android.graph

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.home.HOME_GRAPH_DEPTH
import dev.basa.android.home.HOME_GRAPH_HIERARCHY
import dev.basa.android.home.HOME_GRAPH_ORPHANS
import dev.basa.android.home.HOME_GRAPH_TAGS
import dev.basa.android.home.homePreferences
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PixelField
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.feedback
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

    Column(Modifier.fillMaxSize().canvasBackground()) {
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
                onClear = { query = "" },
            )
        }
        Box(Modifier.fillMaxSize()) {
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
                current.nodes.isEmpty() -> GraphEmpty()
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
                        modifier = Modifier.fillMaxSize(),
                    )
                    Column(
                        modifier = Modifier.align(Alignment.BottomEnd).padding(end = 8.dp, bottom = 96.dp),
                        verticalArrangement = Arrangement.Center,
                    ) {
                        Surface(shape = RoundedCornerShape(24.dp), color = colors.card, tonalElevation = 2.dp) {
                            Column {
                                GraphIconButton(Glyph.Plus, stringResource(R.string.home_graph_zoom_in)) {
                                    viewport.zoom(1.25)
                                }
                                GraphIconButton(Glyph.Minus, stringResource(R.string.home_graph_zoom_out)) {
                                    viewport.zoom(0.8)
                                }
                            }
                        }
                    }
                    val selected = current.node(selectedId)
                    if (selected != null) {
                        NodeCard(
                            node = selected,
                            focus = focus,
                            onScope = { pageId -> navigator.go(Route.Graph(pageId)) },
                            onOpen = { openNode(selected, navigator) },
                            modifier = Modifier.align(Alignment.BottomCenter),
                        )
                    }
                }
            }
            val stale = failure
            if (current != null && stale != null) {
                Surface(
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .fillMaxWidth()
                        .padding(horizontal = 12.dp, vertical = 4.dp),
                    shape = RoundedCornerShape(12.dp),
                    color = colors.elevated,
                    tonalElevation = 3.dp,
                ) {
                    Row(
                        modifier = Modifier.padding(start = 12.dp, end = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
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
        modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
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
                contentPadding = PaddingValues(horizontal = 8.dp),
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
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
        }
        GraphIconButton(
            glyph = if (searching) Glyph.Close else Glyph.Search,
            label = stringResource(if (searching) R.string.home_graph_close_search else R.string.home_graph_find_page),
            onClick = onToggleSearch,
        )
        GraphIconButton(Glyph.Fit, stringResource(R.string.home_graph_fit), onClick = onFit)
        Box {
            GraphIconButton(Glyph.Filter, stringResource(R.string.home_graph_filter)) { filterOpen = true }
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
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
                    )
                    for (d in 1..4) {
                        DropdownMenuItem(
                            text = { Text(d.toString()) },
                            onClick = { onDepth(d) },
                            modifier = Modifier.semantics { selected = depth == d },
                            trailingIcon = {
                                if (depth == d) {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                                        contentDescription = null,
                                        tint = colors.accent,
                                    )
                                }
                            },
                        )
                    }
                }
            }
        }
        GraphIconButton(
            glyph = if (listMode) Glyph.Graph else Glyph.List,
            label = stringResource(if (listMode) R.string.home_graph_canvas else R.string.home_graph_list),
            onClick = onToggleList,
        )
    }
}

@Composable
private fun FilterToggle(label: String, checked: Boolean, onToggle: (Boolean) -> Unit) {
    DropdownMenuItem(
        text = { Text(label) },
        onClick = { onToggle(!checked) },
        leadingIcon = { Checkbox(checked = checked, onCheckedChange = null) },
    )
}

@Composable
private fun GraphSearchField(
    value: String,
    onValueChange: (String) -> Unit,
    onSubmit: () -> Unit,
    onClear: () -> Unit,
) {
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    OutlinedTextField(
        value = value,
        onValueChange = onValueChange,
        placeholder = {
            Text(
                text = stringResource(R.string.home_graph_find_page),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        },
        singleLine = true,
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
        trailingIcon = if (value.isNotEmpty()) {
            {
                GraphIconButton(
                    glyph = Glyph.Close,
                    label = stringResource(R.string.home_search_clear),
                    onClick = onClear,
                )
            }
        } else {
            null
        },
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
    )
}

@Composable
private fun GraphEmpty() {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxSize().padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center,
    ) {
        PixelField(symbol = null, modifier = Modifier.fillMaxWidth())
        Spacer(Modifier.height(16.dp))
        Text(
            text = stringResource(R.string.home_graph_empty_title),
            style = MaterialTheme.typography.titleLarge,
            color = colors.ink,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(8.dp))
        Text(
            text = stringResource(R.string.home_graph_empty_description),
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
            textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun NodeCard(
    node: GraphScene.Node,
    focus: String?,
    onScope: (String) -> Unit,
    onOpen: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalBasaColors.current
    Surface(
        modifier = modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp),
        shape = RoundedCornerShape(20.dp),
        color = colors.card,
        tonalElevation = 3.dp,
        shadowElevation = 4.dp,
    ) {
        Row(
            modifier = Modifier.padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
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
                GraphIconButton(
                    glyph = Glyph.Target,
                    label = stringResource(R.string.home_graph_scope),
                    onClick = { onScope(pageId) },
                )
            }
            Button(onClick = onOpen, modifier = Modifier.heightIn(min = 48.dp)) {
                Text(stringResource(R.string.home_graph_open))
            }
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
    LazyColumn(modifier = modifier.canvasBackground(), contentPadding = PaddingValues(bottom = 24.dp)) {
        items(scene.nodes, key = { it.id }) { node ->
            Column {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 56.dp)
                        .padding(horizontal = 16.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(Modifier.weight(1f)) {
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
                            modifier = Modifier.heightIn(min = 48.dp),
                        ) {
                            Text(stringResource(R.string.home_graph_focus))
                        }
                    }
                    TextButton(
                        onClick = { openNode(node, navigator) },
                        modifier = Modifier.heightIn(min = 48.dp),
                    ) {
                        Text(stringResource(R.string.home_graph_open))
                    }
                }
                HorizontalDivider(color = colors.line)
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

private enum class Glyph { Search, Close, Fit, Filter, List, Graph, Plus, Minus, Target }

@Composable
private fun GraphIconButton(
    glyph: Glyph,
    label: String,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    IconButton(
        onClick = onClick,
        modifier = Modifier.size(48.dp).semantics { contentDescription = label },
    ) {
        Canvas(Modifier.size(24.dp)) {
            drawGlyph(glyph, colors.ink)
        }
    }
}

private fun DrawScope.drawGlyph(glyph: Glyph, color: Color) {
    val u = size.minDimension / 24f
    val width = 2f * u
    fun line(x1: Float, y1: Float, x2: Float, y2: Float) {
        drawLine(color, Offset(x1 * u, y1 * u), Offset(x2 * u, y2 * u), strokeWidth = width, cap = StrokeCap.Round)
    }
    when (glyph) {
        Glyph.Search -> {
            drawCircle(
                color = color,
                radius = 6.5f * u,
                center = Offset(10.5f * u, 10.5f * u),
                style = Stroke(width = width),
            )
            line(15.2f, 15.2f, 20f, 20f)
        }
        Glyph.Close -> {
            line(6f, 6f, 18f, 18f)
            line(18f, 6f, 6f, 18f)
        }
        Glyph.Fit -> {
            line(4f, 9f, 4f, 4f)
            line(4f, 4f, 9f, 4f)
            line(15f, 4f, 20f, 4f)
            line(20f, 4f, 20f, 9f)
            line(20f, 15f, 20f, 20f)
            line(20f, 20f, 15f, 20f)
            line(9f, 20f, 4f, 20f)
            line(4f, 20f, 4f, 15f)
        }
        Glyph.Filter -> {
            line(4f, 7f, 20f, 7f)
            drawCircle(color, radius = 2.4f * u, center = Offset(9f * u, 7f * u))
            line(4f, 12f, 20f, 12f)
            drawCircle(color, radius = 2.4f * u, center = Offset(15f * u, 12f * u))
            line(4f, 17f, 20f, 17f)
            drawCircle(color, radius = 2.4f * u, center = Offset(7f * u, 17f * u))
        }
        Glyph.List -> {
            drawCircle(color, radius = 1.6f * u, center = Offset(5f * u, 6f * u))
            line(9f, 6f, 20f, 6f)
            drawCircle(color, radius = 1.6f * u, center = Offset(5f * u, 12f * u))
            line(9f, 12f, 20f, 12f)
            drawCircle(color, radius = 1.6f * u, center = Offset(5f * u, 18f * u))
            line(9f, 18f, 20f, 18f)
        }
        Glyph.Graph -> {
            val a = Offset(6f * u, 17f * u)
            val b = Offset(12f * u, 7f * u)
            val c = Offset(18f * u, 15f * u)
            drawLine(color, a, b, strokeWidth = width, cap = StrokeCap.Round)
            drawLine(color, b, c, strokeWidth = width, cap = StrokeCap.Round)
            drawLine(color, a, c, strokeWidth = width, cap = StrokeCap.Round)
            drawCircle(color, radius = 2.2f * u, center = a)
            drawCircle(color, radius = 2.2f * u, center = b)
            drawCircle(color, radius = 2.2f * u, center = c)
        }
        Glyph.Plus -> {
            line(12f, 5f, 12f, 19f)
            line(5f, 12f, 19f, 12f)
        }
        Glyph.Minus -> line(5f, 12f, 19f, 12f)
        Glyph.Target -> {
            drawCircle(
                color = color,
                radius = 5f * u,
                center = Offset(12f * u, 12f * u),
                style = Stroke(width = width),
            )
            drawCircle(color, radius = 1.4f * u, center = Offset(12f * u, 12f * u))
            line(12f, 2.5f, 12f, 6f)
            line(12f, 18f, 12f, 21.5f)
            line(2.5f, 12f, 6f, 12f)
            line(18f, 12f, 21.5f, 12f)
        }
    }
}
