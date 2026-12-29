package dev.basa.android.folders

import android.net.Uri
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.library.FlatGlass
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Sheet
import dev.basa.android.ui.CapsuleRadius
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PixelField
import dev.basa.android.ui.SegmentedControl
import dev.basa.android.ui.Space
import dev.basa.android.ui.feedback
import dev.basa.android.ui.folderColor
import dev.basa.android.ui.folderTones
import dev.basa.android.ui.surfaceCard
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import uniffi.basa_ffi.FfiPageNode
import uniffi.basa_ffi.VaultException

private enum class FolderMode { Overview, Pages, Tasks, Connections }

private const val HERO_HEIGHT = 132
private const val ROW_LIMIT = 5
private val SEGMENT_PADDING = 16.dp

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun FolderOverview(workspace: Workspace, navigator: Navigator, pageId: String, openAsPage: () -> Unit) {
    val folder = workspace.page(pageId) ?: return
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val resolver = context.contentResolver
    val density = LocalDensity.current

    val tree = remember(workspace.pages, pageId) { FolderTree(workspace.descendants(pageId)) }
    val insideIds = remember(tree, pageId) { tree.nodes.map { it.id }.toSet() + pageId }
    val folderTitle = folder.title.ifEmpty { stringResource(R.string.home_folder_untitled) }

    var layouts by remember(workspace.stateKey, pageId) { mutableStateOf<Map<String, FolderLayout>?>(null) }
    var layoutRaw by remember(workspace.stateKey, pageId) { mutableStateOf<Map<String, List<String>>>(emptyMap()) }
    var layoutErrors by remember(workspace.stateKey, pageId) { mutableStateOf<Map<String, String>>(emptyMap()) }
    var layoutsFailure by remember(workspace.stateKey, pageId) { mutableStateOf<String?>(null) }
    var layoutsStale by remember(workspace.stateKey, pageId) { mutableStateOf(false) }
    var layoutReload by remember { mutableIntStateOf(0) }

    var coverValue by remember(workspace.stateKey, pageId) { mutableStateOf<String?>(null) }
    var coverRevision by remember(workspace.stateKey, pageId) { mutableStateOf<String?>(null) }
    var coverLoaded by remember(workspace.stateKey, pageId) { mutableStateOf(false) }
    var coverToken by remember { mutableIntStateOf(0) }

    var connections by remember(workspace.stateKey, pageId) { mutableStateOf<List<FolderConnectionView>?>(null) }
    var connectionsError by remember(workspace.stateKey, pageId) { mutableStateOf<String?>(null) }
    var connectionsStale by remember(workspace.stateKey, pageId) { mutableStateOf(false) }
    var connectionsReload by remember { mutableIntStateOf(0) }
    var probes by remember(workspace.stateKey, pageId) { mutableStateOf<Map<String, Boolean>>(emptyMap()) }

    val connectionsFailureText = stringResource(R.string.home_folder_connections_failure)
    val layoutUnreadableText = stringResource(R.string.home_folder_layout_unreadable)
    val layoutConflictText = stringResource(R.string.home_folder_layout_conflict)

    var modeOrdinal by rememberSaveable(workspace.stateKey, pageId) { mutableIntStateOf(0) }
    val mode = FolderMode.entries.getOrElse(modeOrdinal) { FolderMode.Overview }
    var expandedList by rememberSaveable(workspace.stateKey, pageId) { mutableStateOf(listOf<String>()) }
    val expanded = remember(expandedList) { expandedList.toSet() }
    var query by rememberSaveable(workspace.stateKey, pageId) { mutableStateOf("") }
    var showsCompleted by rememberSaveable(workspace.stateKey, pageId) { mutableStateOf(false) }

    var showCustomize by remember { mutableStateOf(false) }
    var layoutSaving by remember { mutableStateOf(false) }
    var layoutConflict by remember { mutableStateOf<String?>(null) }
    var pictureStart by remember { mutableStateOf<PictureStart?>(null) }
    var showConnect by remember { mutableStateOf(false) }
    var browserKey by remember { mutableStateOf<String?>(null) }
    var confirmDisconnect by remember { mutableStateOf<FolderConnectionView?>(null) }
    var connectionsBusy by remember { mutableStateOf(false) }
    var pendingRelocate by remember { mutableStateOf<FolderConnectionView?>(null) }
    var downloadingPicture by remember { mutableStateOf(false) }
    var refreshing by remember { mutableStateOf(false) }

    val locater = rememberTreePicker { uri ->
        val target = pendingRelocate
        pendingRelocate = null
        if (uri != null && target != null) {
            scope.launch {
                val persisted = withContext(Dispatchers.IO) { TreeAccess.persist(resolver, uri) }
                if (!persisted) {
                    workspace.notice(context.getString(R.string.home_folder_connect_permission_failed))
                    return@launch
                }
                val inspected = withContext(Dispatchers.IO) {
                    try {
                        Triple(true, TreeAccess.hasGit(resolver, uri), TreeAccess.rootName(resolver, uri))
                    } catch (_: TreeUnavailableException) {
                        Triple(false, false, "")
                    } catch (_: SecurityException) {
                        Triple(false, false, "")
                    } catch (_: IllegalArgumentException) {
                        Triple(false, false, "")
                    }
                }
                val (ok, hasGit, _) = inspected
                if (!ok) {
                    releaseGrantIfUnused(context, uri.toString())
                    workspace.notice(context.getString(R.string.home_folder_connect_unreadable))
                    return@launch
                }
                if (target.kind == ConnectionKind.Repo && !hasGit) {
                    releaseGrantIfUnused(context, uri.toString())
                    workspace.notice(context.getString(R.string.home_folder_connect_kind_mismatch_dir))
                    return@launch
                }
                if (target.kind == ConnectionKind.Directory && hasGit) {
                    releaseGrantIfUnused(context, uri.toString())
                    workspace.notice(context.getString(R.string.home_folder_connect_kind_mismatch_repo))
                    return@launch
                }
                val current = connections.orEmpty()
                if (duplicateTree(current.filter { it.key != target.key }, uri.toString())) {
                    releaseGrantIfUnused(context, uri.toString())
                    workspace.notice(context.getString(R.string.home_folder_connect_duplicate))
                    return@launch
                }
                if (current.none { it.key == target.key }) {
                    releaseGrantIfUnused(context, uri.toString())
                    return@launch
                }
                try {
                    relocateConnection(workspace, pageId, target, uri.toString())
                    probes = probes - target.key
                    connectionsReload += 1
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: ConnectionFailure) {
                    workspace.notice(connectionErrorMessage(context, failure.error))
                } catch (_: Throwable) {
                    workspace.notice(connectionErrorMessage(context, ConnectionError.SaveFailed))
                }
            }
        }
    }

    LaunchedEffect(workspace.stateKey, pageId, workspace.generation, workspace.sharedGeneration, layoutReload) {
        val key = workspace.stateKey
        val children = workspace.pages.filter { it.parentId == pageId }.map { it.id }
        val ids = listOf(pageId) + children
        try {
            val result = workspace.perform { vault -> vault.folderLayouts(ids) }
            ensureActive()
            if (workspace.stateKey != key) return@LaunchedEffect
            val byId = result.associateBy { it.folderId }
            val nextLayouts = ids.associateWith { id -> resolveFolder(byId[id]?.sections ?: emptyList()) }
            val nextRaw = ids.associateWith { id -> byId[id]?.sections ?: emptyList() }
            val nextErrors = buildMap {
                for (record in result) {
                    record.error?.let { put(record.folderId, it) }
                }
            }
            layouts = nextLayouts
            layoutRaw = nextRaw
            layoutErrors = nextErrors
            layoutsFailure = null
            layoutsStale = false
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Throwable) {
            layoutsFailure = workspace.message(failure)
            layoutsStale = layouts != null
        }
    }

    LaunchedEffect(workspace.stateKey, pageId, workspace.generation, workspace.sharedGeneration, coverToken) {
        val key = workspace.stateKey
        try {
            val mirror = workspace.perform { vault -> vault.mirrorJson() }
            ensureActive()
            if (workspace.stateKey != key) return@LaunchedEffect
            val array = JSONArray(mirror)
            var found = false
            var next: String? = null
            var nextRevision: String? = null
            for (index in 0 until array.length()) {
                val item = array.optJSONObject(index) ?: continue
                if (item.optString("id") == pageId) {
                    found = true
                    if (!item.isNull("cover")) {
                        next = item.optString("cover").takeIf { it.isNotBlank() }
                    }
                    if (!item.isNull("revision")) {
                        nextRevision = item.optString("revision").takeIf { it.isNotBlank() }
                    }
                    break
                }
            }
            if (found) {
                coverValue = next
                coverRevision = nextRevision
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (failure: Throwable) {
            workspace.report(failure)
        } finally {
            coverLoaded = true
        }
    }

    LaunchedEffect(workspace.stateKey, pageId, workspace.sharedGeneration, workspace.generation, connectionsReload) {
        val key = workspace.stateKey
        try {
            val (views, local) = readFolderConnections(workspace, pageId)
            ensureActive()
            if (workspace.stateKey != key) return@LaunchedEffect
            connections = views
            connectionsError = null
            connectionsStale = false
            try {
                pruneOrphanBindings(workspace, pageId, views.filter { !it.localOnly }.map { it.record }, local)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Throwable) {
                workspace.notice(context.getString(R.string.home_folder_connections_failure))
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Throwable) {
            connectionsError = connectionsFailureText
            connectionsStale = connections != null
        }
    }

    LaunchedEffect(connections, workspace.stateKey, pageId) {
        val list = connections ?: return@LaunchedEffect
        val next = mutableMapOf<String, Boolean>()
        for (item in list) {
            if (item.kind == ConnectionKind.Web) continue
            val uri = item.treeUri ?: continue
            next[item.key] = withContext(Dispatchers.IO) {
                TreeAccess.accessible(resolver, Uri.parse(uri))
            }
        }
        probes = next
    }

    val coverPicture = rememberCoverPicture(
        workspace = workspace,
        coverPath = coverValue,
        generation = workspace.generation,
        sharedGeneration = workspace.sharedGeneration,
        reload = coverToken,
    )

    val personalForRows = if (workspace.personalFailure == null) workspace.personal else null
    val taskRows = remember(workspace.tasks, workspace.personal, workspace.personalFailure, insideIds) {
        folderTaskRows(workspace.tasks, personalForRows, insideIds)
    }
    val openTasks = remember(taskRows) { taskRows.filter { !it.done } }
    val doneTasks = remember(taskRows) { taskRows.filter { it.done } }

    val layout = layouts?.get(pageId)
    val childLayouts = layouts.orEmpty()
    val hasContent = tree.size > 0 || taskRows.isNotEmpty() || connections?.isNotEmpty() == true
    val currentCover = layout?.cover ?: FolderCover.Automatic

    val listState = rememberLazyListState()
    val titleEndDp = if (currentCover == FolderCover.Hidden) 56.dp else (HERO_HEIGHT + 72).dp
    LaunchedEffect(listState, pageId, titleEndDp) {
        val threshold = with(density) { titleEndDp.toPx() }
        snapshotFlow {
            listState.firstVisibleItemIndex > 0 ||
                (listState.firstVisibleItemIndex == 0 && listState.firstVisibleItemScrollOffset > threshold)
        }
            .distinctUntilChanged()
            .collect { passed -> navigator.titlePassed(pageId, passed) }
    }

    fun refresh() {
        if (refreshing) return
        refreshing = true
        scope.launch {
            try {
                if (workspace.sync.state.value.configuration != null) {
                    try {
                        workspace.sync.synchronize()
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (failure: Throwable) {
                        workspace.report(failure)
                    }
                }
                try {
                    workspace.refresh()
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (failure: Throwable) {
                    workspace.report(failure)
                }
            } finally {
                layoutReload += 1
                connectionsReload += 1
                coverToken += 1
                refreshing = false
            }
        }
    }

    fun disconnect(item: FolderConnectionView) {
        if (connectionsBusy) return
        connectionsBusy = true
        scope.launch {
            try {
                removeConnection(workspace, pageId, item)
                connectionsReload += 1
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (failure: ConnectionFailure) {
                workspace.notice(connectionErrorMessage(context, failure.error))
            } catch (_: Throwable) {
                workspace.notice(connectionErrorMessage(context, ConnectionError.RemovalFailed))
            } finally {
                connectionsBusy = false
            }
        }
    }

    fun openConnection(item: FolderConnectionView) {
        if (item.kind == ConnectionKind.Web) {
            val url = item.displayUrl
            if (url == null || !openWebsite(context, url)) {
                workspace.notice(context.getString(R.string.home_folder_connection_open_failed))
            }
            return
        }
        val uri = item.treeUri
        if (uri == null || probes[item.key] == false) {
            pendingRelocate = item
            locater()
        } else {
            browserKey = item.key
        }
    }

    fun startLocate(item: FolderConnectionView) {
        pendingRelocate = item
        locater()
    }

    val summary = folderSummary(
        pages = tree.size,
        openTasks = openTasks.size,
        connections = connections?.size ?: 0,
    )

    Box(Modifier.fillMaxSize().background(colors.canvas)) {
        PullToRefreshBox(
            isRefreshing = refreshing,
            onRefresh = { refresh() },
            modifier = Modifier.fillMaxSize(),
        ) {
            LazyColumn(
                state = listState,
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = Space.screen, end = Space.screen, top = Space.heading, bottom = Space.end),
            ) {
                item(key = "hero") {
                    FolderHero(
                        folder = folder,
                        pageId = pageId,
                        title = folderTitle,
                        summary = summary,
                        layout = layout,
                        coverPicture = coverPicture,
                        coverLoaded = coverLoaded,
                    )
                }
                item(key = "actions") {
                    FolderActions(
                        workspace = workspace,
                        navigator = navigator,
                        pageId = pageId,
                        hasFile = folder.hasFile,
                        focused = workspace.focusedFolder == pageId,
                        openAsPage = openAsPage,
                    )
                }
                if (layoutsStale && layoutsFailure != null) {
                    item(key = "layout-stale") {
                        FolderBanner(layoutsFailure!!, retry = { layoutReload += 1 })
                    }
                }
                if (connectionsError != null && (connections != null || hasContent)) {
                    item(key = "connections-stale") {
                        FolderBanner(connectionsError!!, retry = { connectionsReload += 1 })
                    }
                }
                if (workspace.tasksFailure != null) {
                    item(key = "tasks-failure-banner") {
                        FolderBanner(
                            stringResource(R.string.home_folder_tasks_failure),
                            retry = { scope.launch { workspace.refresh() } },
                        )
                    }
                }
                if (workspace.personalFailure != null) {
                    item(key = "personal-failure-banner") {
                        FolderBanner(
                            stringResource(R.string.home_folder_personal_failure),
                            retry = { scope.launch { workspace.refresh() } },
                        )
                    }
                }
                if (layouts == null) {
                    if (layoutsFailure != null) {
                        item(key = "layouts-failure") {
                            FailureState(layoutsFailure!!, onRetry = { layoutReload += 1 })
                        }
                    } else {
                        item(key = "layouts-loading") {
                            FolderLoading()
                        }
                    }
                } else if (connections == null && connectionsError == null && tree.size == 0 && taskRows.isEmpty()) {
                    item(key = "connections-loading") {
                        FolderLoading()
                    }
                } else if (connectionsError != null && connections == null && !hasContent) {
                    item(key = "connections-failure") {
                        FailureState(connectionsFailureText, onRetry = { connectionsReload += 1 })
                    }
                } else {
                    item(key = "customize-row") {
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(top = Space.heading),
                            horizontalArrangement = Arrangement.End,
                        ) {
                            TextButton(onClick = { showCustomize = true }, contentPadding = PaddingValues(0.dp)) {
                                Text(stringResource(R.string.home_folder_customize))
                            }
                        }
                    }
                    item(key = "tabs") {
                        FolderModeTabs(mode = mode, onMode = { modeOrdinal = it.ordinal })
                    }
                    when (mode) {
                        FolderMode.Overview -> {
                            val visible = layout?.visibleSections() ?: FolderSection.entries.toList()
                            if (!hasContent) {
                                item(key = "empty") {
                                    FolderEmptyState(workspace, pageId)
                                }
                            } else if (visible.isEmpty()) {
                                item(key = "overview-all-hidden") {
                                    Column(Modifier.fillMaxWidth()) {
                                        FolderNote(
                                            title = stringResource(R.string.home_folder_every_section_hidden),
                                            text = stringResource(R.string.home_folder_every_section_hidden_body),
                                        )
                                        TextButton(
                                            onClick = { showCustomize = true },
                                            modifier = Modifier.align(Alignment.CenterHorizontally),
                                        ) {
                                            Text(stringResource(R.string.home_folder_customize))
                                        }
                                    }
                                }
                            } else {
                                for (section in visible) {
                                    when (section) {
                                        FolderSection.Pages -> {
                                            item(key = "overview-pages") {
                                                FolderPagesPreview(
                                                    workspace = workspace,
                                                    navigator = navigator,
                                                    tree = tree,
                                                    layout = layout ?: FolderLayout(),
                                                    childLayouts = childLayouts,
                                                    expanded = expanded,
                                                    onExpanded = { expandedList = it.toList() },
                                                    onShowAllPages = { modeOrdinal = FolderMode.Pages.ordinal },
                                                )
                                            }
                                        }
                                        FolderSection.Tasks -> {
                                            if (openTasks.isNotEmpty()) {
                                                item(key = "overview-tasks-heading") {
                                                    FolderHeading(
                                                        text = stringResource(R.string.home_folder_open_tasks),
                                                        action = if (openTasks.size > ROW_LIMIT) {
                                                            stringResource(R.string.home_folder_all_tasks, openTasks.size)
                                                        } else {
                                                            null
                                                        },
                                                        onAction = {
                                                            showsCompleted = false
                                                            modeOrdinal = FolderMode.Tasks.ordinal
                                                        },
                                                    )
                                                }
                                                item(key = "overview-tasks-card") {
                                                    FolderCard {
                                                        val preview = openTasks.take(ROW_LIMIT)
                                                        for ((index, row) in preview.withIndex()) {
                                                            FolderTaskRowView(
                                                                workspace = workspace,
                                                                navigator = navigator,
                                                                row = row,
                                                            )
                                                            if (index != preview.lastIndex) FolderDivider()
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        FolderSection.Connections -> {
                                            val list = connections
                                            if (list == null && connectionsError == null) {
                                                item(key = "overview-connections-loading") {
                                                    FolderHeading(stringResource(R.string.home_folder_connections))
                                                    FolderLoading(compact = true)
                                                }
                                            } else if (!list.isNullOrEmpty()) {
                                                item(key = "overview-connections-heading") {
                                                    FolderHeading(
                                                        text = stringResource(R.string.home_folder_connections),
                                                        action = if (list.size > ROW_LIMIT) {
                                                            stringResource(R.string.home_folder_all_connections, list.size)
                                                        } else {
                                                            null
                                                        },
                                                        onAction = { modeOrdinal = FolderMode.Connections.ordinal },
                                                    )
                                                }
                                                item(key = "overview-connections-card") {
                                                    FolderCard {
                                                        val preview = list.take(ROW_LIMIT)
                                                        for ((index, item) in preview.withIndex()) {
                                                            FolderConnectionRow(
                                                                view = item,
                                                                probe = probes[item.key],
                                                                showActions = false,
                                                                onOpen = { openConnection(item) },
                                                                onLocate = { startLocate(item) },
                                                                onDisconnect = {},
                                                            )
                                                            if (index != preview.lastIndex) FolderDivider()
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        FolderMode.Pages -> {
                            folderPagesTab(
                                workspace = workspace,
                                navigator = navigator,
                                folderId = pageId,
                                folderTitle = folderTitle,
                                tree = tree,
                                layout = layout ?: FolderLayout(),
                                childLayouts = childLayouts,
                                expanded = expanded,
                                onExpanded = { expandedList = it.toList() },
                                query = query,
                                onQueryChange = { query = it },
                                onNewPage = {
                                    view.feedback(Feedback.Snap)
                                    workspace.newPage(pageId)
                                },
                                onNewFolder = { navigator.show(Sheet.NewFolder(pageId)) },
                            )
                        }
                        FolderMode.Tasks -> {
                            item(key = "tasks-header") {
                                FlowRow(
                                    modifier = Modifier.fillMaxWidth().padding(top = Space.group, bottom = Space.heading),
                                    horizontalArrangement = Arrangement.spacedBy(Space.heading),
                                ) {
                                    FolderChip(
                                        label = stringResource(R.string.home_folder_tasks_open),
                                        count = openTasks.size,
                                        selected = !showsCompleted,
                                    ) {
                                        if (showsCompleted) {
                                            view.feedback(Feedback.Selection)
                                            showsCompleted = false
                                        }
                                    }
                                    FolderChip(
                                        label = stringResource(R.string.home_folder_tasks_completed),
                                        count = doneTasks.size,
                                        selected = showsCompleted,
                                    ) {
                                        if (!showsCompleted) {
                                            view.feedback(Feedback.Selection)
                                            showsCompleted = true
                                        }
                                    }
                                    Spacer(Modifier.weight(1f))
                                    TextButton(
                                        onClick = { navigator.show(Sheet.NewPersonal(pageId)) },
                                        contentPadding = PaddingValues(0.dp),
                                    ) {
                                        Text(stringResource(R.string.home_folder_new_task))
                                    }
                                }
                            }
                            val tasksFailure = workspace.tasksFailure
                            val personalFailure = workspace.personalFailure
                            val shown = if (showsCompleted) doneTasks else openTasks
                            if (shown.isNotEmpty()) {
                                item(key = "tasks-card") {
                                    FolderCard {
                                        for ((index, row) in shown.withIndex()) {
                                            FolderTaskRowView(
                                                workspace = workspace,
                                                navigator = navigator,
                                                row = row,
                                            )
                                            if (index != shown.lastIndex) FolderDivider()
                                        }
                                    }
                                }
                            } else if (tasksFailure == null && personalFailure == null) {
                                item(key = "tasks-empty") {
                                    when {
                                        showsCompleted -> FolderNote(
                                            title = stringResource(R.string.home_folder_nothing_completed_title),
                                            text = stringResource(R.string.home_folder_nothing_completed_body),
                                        )
                                        taskRows.isEmpty() -> FolderNote(
                                            title = stringResource(R.string.home_folder_no_tasks_title),
                                            text = stringResource(R.string.home_folder_no_tasks_body),
                                        )
                                        else -> FolderNote(
                                            title = stringResource(R.string.home_folder_all_caught_up),
                                            text = stringResource(R.string.home_folder_all_caught_up_body),
                                        )
                                    }
                                }
                            }
                        }
                        FolderMode.Connections -> {
                            item(key = "connections-header") {
                                Row(
                                    modifier = Modifier.fillMaxWidth().padding(top = Space.group, bottom = Space.heading),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(Space.inline),
                                ) {
                                    Text(
                                        text = stringResource(R.string.home_folder_connect_description),
                                        color = colors.secondary,
                                        style = MaterialTheme.typography.bodySmall,
                                        modifier = Modifier.weight(1f),
                                    )
                                    TextButton(
                                        onClick = { showConnect = true },
                                        enabled = connections != null && !connectionsBusy,
                                        contentPadding = PaddingValues(0.dp),
                                    ) {
                                        Text(stringResource(R.string.home_folder_connect))
                                    }
                                }
                            }
                            val list = connections
                            if (list == null) {
                                if (connectionsError != null) {
                                    item(key = "connections-failure") {
                                        FailureState(connectionsFailureText, onRetry = { connectionsReload += 1 })
                                    }
                                } else {
                                    item(key = "connections-loading") { FolderLoading() }
                                }
                            } else if (list.isEmpty()) {
                                item(key = "connections-empty") {
                                    Column(Modifier.fillMaxWidth()) {
                                        FolderNote(
                                            title = stringResource(R.string.home_folder_connections_empty_title),
                                            text = stringResource(R.string.home_folder_connections_empty_body),
                                        )
                                    }
                                }
                            } else {
                                item(key = "connections-card") {
                                    FolderCard {
                                        for ((index, item) in list.withIndex()) {
                                            FolderConnectionRow(
                                                view = item,
                                                probe = probes[item.key],
                                                showActions = true,
                                                onOpen = { openConnection(item) },
                                                onLocate = { startLocate(item) },
                                                onDisconnect = { confirmDisconnect = item },
                                            )
                                            if (index != list.lastIndex) FolderDivider()
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if (showCustomize && layouts != null) {
            FolderLayoutSheet(
                navigator = navigator,
                folderId = pageId,
                before = layoutRaw[pageId] ?: emptyList(),
                layout = layouts?.get(pageId) ?: FolderLayout(),
                error = if (layoutErrors.containsKey(pageId)) layoutUnreadableText else null,
                conflictMessage = layoutConflict,
                saving = layoutSaving,
                pictureValue = coverValue,
                pictureAvailable = coverPicture is CoverPictureState.Ready,
                pictureStatus = coverPicture.status(),
                downloadingPicture = downloadingPicture,
                onDownloadPicture = {
                    val path = coverValue
                    if (path != null && !downloadingPicture) {
                        downloadingPicture = true
                        scope.launch {
                            try {
                                workspace.sync.download(path)
                                coverToken += 1
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Throwable) {
                                workspace.notice(context.getString(R.string.home_folder_cover_download_failed))
                            } finally {
                                downloadingPicture = false
                            }
                        }
                    }
                },
                onChooseImage = {
                    showCustomize = false
                    pictureStart = PictureStart.ChooseNew
                },
                onAdjustPicture = {
                    showCustomize = false
                    pictureStart = PictureStart.AdjustCurrent
                },
                onRemovePicture = {
                    showCustomize = false
                    pictureStart = PictureStart.Remove
                },
                onSave = { after ->
                    val before = layoutRaw[pageId] ?: emptyList()
                    if (!layoutSaving && after != before) {
                        layoutSaving = true
                        layoutConflict = null
                        scope.launch {
                            try {
                                workspace.pageAction {
                                    workspace.perform { vault -> vault.saveFolderLayout(pageId, before, after) }
                                }
                                workspace.reloadShared()
                                workspace.scheduleSync()
                                layoutSaving = false
                                showCustomize = false
                                layoutReload += 1
                            } catch (cancelled: CancellationException) {
                                layoutSaving = false
                                throw cancelled
                            } catch (failure: Throwable) {
                                layoutSaving = false
                                layoutConflict = if (failure is VaultException.WriteRefused) {
                                    layoutConflictText
                                } else {
                                    workspace.message(failure)
                                }
                                layoutReload += 1
                            }
                        }
                    }
                },
                onDismiss = {
                    showCustomize = false
                    layoutConflict = null
                },
            )
        }

        val start = pictureStart
        if (start != null) {
            PictureFrameSheet(
                workspace = workspace,
                navigator = navigator,
                folderId = pageId,
                hasFile = folder.hasFile,
                pageCover = coverValue,
                pageRevision = coverRevision,
                status = coverPicture.status(),
                start = start,
                onChanged = {
                    coverToken += 1
                    layoutReload += 1
                },
                onDismiss = { pictureStart = null },
            )
        }

        if (showConnect) {
            ConnectSheet(
                workspace = workspace,
                navigator = navigator,
                folderId = pageId,
                hasFile = folder.hasFile,
                existing = connections.orEmpty(),
                onChanged = { connectionsReload += 1 },
                onDismiss = { showConnect = false },
            )
        }

        val browserView = browserKey?.let { key -> connections?.firstOrNull { it.key == key } }
        LaunchedEffect(browserView, browserKey) {
            if (browserKey != null && (browserView == null || browserView.treeUri == null)) {
                browserKey = null
            }
        }
        if (browserView != null && browserView.treeUri != null) {
            ConnectedBrowser(
                context = context,
                title = browserView.record.name,
                treeUriString = browserView.treeUri,
                onLocate = {
                    browserKey = null
                    pendingRelocate = browserView
                    locater()
                },
                onDismiss = { browserKey = null },
            )
        }

        val pendingDisconnect = confirmDisconnect
        if (pendingDisconnect != null) {
            AlertDialog(
                onDismissRequest = { if (!connectionsBusy) confirmDisconnect = null },
                text = {
                    Text(
                        stringResource(
                            if (pendingDisconnect.localOnly) {
                                R.string.home_folder_connection_confirm_local
                            } else {
                                R.string.home_folder_connection_confirm_shared
                            },
                        ),
                    )
                },
                confirmButton = {
                    TextButton(
                        onClick = {
                            confirmDisconnect = null
                            disconnect(pendingDisconnect)
                        },
                        enabled = !connectionsBusy,
                    ) {
                        Text(
                            stringResource(R.string.home_folder_connection_disconnect),
                            color = colors.danger,
                        )
                    }
                },
                dismissButton = {
                    TextButton(onClick = { confirmDisconnect = null }, enabled = !connectionsBusy) {
                        Text(stringResource(R.string.home_folder_cancel))
                    }
                },
            )
        }
    }
}

@Composable
private fun folderSummary(pages: Int, openTasks: Int, connections: Int): String {
    val parts = mutableListOf<String>()
    parts.add(
        if (pages == 0) {
            stringResource(R.string.home_folder_empty_title)
        } else {
            pluralStringResource(R.plurals.home_folder_plural_pages, pages, pages)
        },
    )
    if (openTasks > 0) {
        parts.add(pluralStringResource(R.plurals.home_folder_plural_open_tasks, openTasks, openTasks))
    }
    if (connections > 0) {
        parts.add(pluralStringResource(R.plurals.home_folder_plural_connections, connections, connections))
    }
    return parts.joinToString(" · ")
}

@Composable
private fun FolderLoading(compact: Boolean = false) {
    Text(
        text = stringResource(R.string.home_folder_loading),
        color = LocalBasaColors.current.secondary,
        style = MaterialTheme.typography.bodyMedium,
        modifier = Modifier.padding(vertical = if (compact) Space.row else Space.section),
    )
}

@Composable
private fun FolderBanner(message: String, retry: () -> Unit) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier.fillMaxWidth().padding(top = Space.group),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        Text(
            text = message,
            color = colors.danger,
            style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.weight(1f),
        )
        TextButton(onClick = retry, contentPadding = PaddingValues(0.dp)) {
            Text(stringResource(R.string.home_folder_retry))
        }
    }
}

@Composable
private fun FolderHero(
    folder: FfiPageNode,
    pageId: String,
    title: String,
    summary: String,
    layout: FolderLayout?,
    coverPicture: CoverPictureState,
    coverLoaded: Boolean,
) {
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val wide = layout?.wide == true
        if (layout?.cover == FolderCover.Hidden) {
            HeroTitleRow(folder, pageId, title, summary, layout)
        } else if (wide || layout == null || maxWidth < 420.dp) {
            Column(verticalArrangement = Arrangement.spacedBy(Space.group)) {
                HeroCoverBox(pageId, layout, coverPicture, coverLoaded)
                HeroTitleRow(folder, pageId, title, summary, layout)
            }
        } else {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.inline),
            ) {
                HeroCoverBox(pageId, layout, coverPicture, coverLoaded, Modifier.weight(1f))
                Box(Modifier.weight(1f)) {
                    HeroTitleRow(folder, pageId, title, summary, layout)
                }
            }
        }
    }
}

@Composable
private fun HeroCoverBox(
    pageId: String,
    layout: FolderLayout?,
    coverPicture: CoverPictureState,
    coverLoaded: Boolean,
    modifier: Modifier = Modifier,
) {
    if (layout?.cover == FolderCover.Hidden) return
    val colors = LocalBasaColors.current
    val ground = folderColor(folderPaletteIndex(pageId)).copy(alpha = if (colors.dark) 0.08f else 0.12f)
    val shape = androidx.compose.foundation.shape.RoundedCornerShape(18.dp)
    Box(
        modifier = modifier
            .fillMaxWidth()
            .height(HERO_HEIGHT.dp)
            .clip(shape)
            .background(ground),
    ) {
        when (val cover = layout?.cover ?: FolderCover.Automatic) {
            FolderCover.Hidden -> Unit
            is FolderCover.Drawn -> FolderCoverView(
                folderId = pageId,
                art = cover.art,
                height = HERO_HEIGHT.dp,
            )
            FolderCover.Automatic -> when {
                coverPicture is CoverPictureState.Ready -> FolderCoverImage(
                    bitmap = coverPicture.bitmap,
                    modifier = Modifier.fillMaxSize(),
                )
                else -> FolderCoverView(
                    folderId = pageId,
                    art = FolderArt.automatic(pageId),
                    height = HERO_HEIGHT.dp,
                )
            }
        }
    }
}

@Composable
private fun HeroTitleRow(
    folder: FfiPageNode,
    pageId: String,
    title: String,
    summary: String,
    layout: FolderLayout?,
) {
    val colors = LocalBasaColors.current
    Row(
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        if (layout?.icon != false) {
            val icon = folder.icon
            if (!icon.isNullOrEmpty()) {
                Text(icon, style = MaterialTheme.typography.headlineMedium)
            } else {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_folder),
                    contentDescription = null,
                    tint = folderColor(folderPaletteIndex(pageId)),
                    modifier = Modifier.size(32.dp),
                )
            }
        }
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
            Text(
                text = title,
                color = colors.ink,
                style = MaterialTheme.typography.headlineSmall,
                fontWeight = FontWeight.Bold,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                text = summary,
                color = colors.secondary,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}

@Composable
private fun FolderActions(
    workspace: Workspace,
    navigator: Navigator,
    pageId: String,
    hasFile: Boolean,
    focused: Boolean,
    openAsPage: () -> Unit,
) {
    val view = LocalView.current
    val largeText = LocalDensity.current.fontScale >= 1.8f
    if (largeText) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(top = Space.group),
            verticalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            Row(horizontalArrangement = Arrangement.spacedBy(Space.group)) {
                FolderAction(
                    label = stringResource(R.string.home_folder_new_page),
                    icon = R.drawable.foundation_ic_new_page,
                    onClick = {
                        view.feedback(Feedback.Snap)
                        workspace.newPage(parentId = pageId)
                    },
                    modifier = Modifier.weight(1f),
                )
                FolderAction(
                    label = stringResource(R.string.home_folder_new_folder),
                    icon = R.drawable.library_ic_folder_plus,
                    onClick = {
                        view.feedback(Feedback.Selection)
                        navigator.show(Sheet.NewFolder(pageId))
                    },
                    modifier = Modifier.weight(1f),
                )
            }
            Row(horizontalArrangement = Arrangement.spacedBy(Space.group)) {
                FolderAction(
                    label = stringResource(if (focused) R.string.home_folder_exit_focus else R.string.home_folder_focus),
                    icon = if (focused) R.drawable.foundation_ic_close else R.drawable.library_ic_crosshair,
                    hint = stringResource(if (focused) R.string.home_folder_focus_hint_off else R.string.home_folder_focus_hint_on),
                    onClick = {
                        view.feedback(Feedback.Snap)
                        workspace.focus(if (focused) null else pageId)
                    },
                    modifier = Modifier.weight(1f),
                )
                FolderAction(
                    label = stringResource(if (hasFile) R.string.home_folder_open_page else R.string.home_folder_write_note),
                    icon = R.drawable.foundation_ic_doc,
                    onClick = {
                        view.feedback(Feedback.Selection)
                        openAsPage()
                    },
                    modifier = Modifier.weight(1f),
                )
            }
        }
    } else {
        Row(
            modifier = Modifier.fillMaxWidth().padding(top = Space.group),
            horizontalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            FolderAction(
                label = stringResource(R.string.home_folder_new_page),
                icon = R.drawable.foundation_ic_new_page,
                onClick = {
                    view.feedback(Feedback.Snap)
                    workspace.newPage(parentId = pageId)
                },
                modifier = Modifier.weight(1f),
            )
            FolderAction(
                label = stringResource(R.string.home_folder_new_folder),
                icon = R.drawable.library_ic_folder_plus,
                onClick = {
                    view.feedback(Feedback.Selection)
                    navigator.show(Sheet.NewFolder(pageId))
                },
                modifier = Modifier.weight(1f),
            )
            FolderAction(
                label = stringResource(if (focused) R.string.home_folder_exit_focus else R.string.home_folder_focus),
                icon = if (focused) R.drawable.foundation_ic_close else R.drawable.library_ic_crosshair,
                hint = stringResource(if (focused) R.string.home_folder_focus_hint_off else R.string.home_folder_focus_hint_on),
                onClick = {
                    view.feedback(Feedback.Snap)
                    workspace.focus(if (focused) null else pageId)
                },
                modifier = Modifier.weight(1f),
            )
            FolderAction(
                label = stringResource(if (hasFile) R.string.home_folder_open_page else R.string.home_folder_write_note),
                icon = R.drawable.foundation_ic_doc,
                onClick = {
                    view.feedback(Feedback.Selection)
                    openAsPage()
                },
                modifier = Modifier.weight(1f),
            )
        }
    }
}

@Composable
private fun FolderAction(
    label: String,
    icon: Int,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    hint: String = "",
) {
    val colors = LocalBasaColors.current
    Column(
        modifier = modifier
            .heightIn(min = 58.dp)
            .surfaceCard(cornerRadius = 14.dp)
            .clickable(onClick = onClick)
            .semantics {
                if (hint.isNotEmpty()) contentDescription = "$label. $hint"
            }
            .padding(horizontal = Space.line, vertical = Space.row),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.heading),
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(icon),
            contentDescription = null,
            tint = colors.accent,
            modifier = Modifier.size(22.dp),
        )
        Text(
            text = label,
            color = colors.ink,
            style = MaterialTheme.typography.labelMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun FolderModeTabs(mode: FolderMode, onMode: (FolderMode) -> Unit) {
    val labels = listOf(
        stringResource(R.string.home_folder_overview),
        stringResource(R.string.home_folder_pages),
        stringResource(R.string.home_folder_tasks),
        stringResource(R.string.home_folder_connections),
    )
    val measurer = rememberTextMeasurer()
    val style = MaterialTheme.typography.bodyMedium.copy(fontWeight = FontWeight.SemiBold)
    val widest = with(LocalDensity.current) { labels.maxOf { measurer.measure(it, style).size.width }.toDp() }
    BoxWithConstraints(Modifier.fillMaxWidth().padding(top = Space.group)) {
        // Where four equal segments would cut the longest label off, the control scrolls sideways instead.
        val width = maxOf(maxWidth, (widest + SEGMENT_PADDING) * labels.size)
        Box(Modifier.horizontalScroll(rememberScrollState())) {
            SegmentedControl(labels, mode.ordinal, Modifier.width(width)) { onMode(FolderMode.entries[it]) }
        }
    }
}

/** A filter of the Tasks tab: a capsule with its count. */
@Composable
private fun FolderChip(label: String, count: Int, selected: Boolean, onClick: () -> Unit) {
    val colors = LocalBasaColors.current
    val shape = androidx.compose.foundation.shape.RoundedCornerShape(CapsuleRadius)
    Box(
        modifier = Modifier
            .heightIn(min = 48.dp)
            .selectable(selected = selected, role = Role.Tab, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Row(
            modifier = Modifier
                .background(colors.ink.copy(alpha = if (selected) 0.10f else 0.04f), shape)
                .heightIn(min = 34.dp)
                .padding(horizontal = Space.row),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.heading),
        ) {
            Text(
                text = label,
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                color = colors.ink,
            )
            if (count > 0) {
                Text(count.toString(), style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
            }
        }
    }
}

@Composable
private fun FolderEmptyState(workspace: Workspace, pageId: String) {
    val colors = LocalBasaColors.current
    val view = LocalView.current
    Column(
        modifier = Modifier.fillMaxWidth().padding(top = Space.section),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.group),
    ) {
        PixelField(
            symbol = ImageVector.vectorResource(R.drawable.foundation_ic_folder),
            modifier = Modifier.fillMaxWidth(),
        )
        Text(
            text = stringResource(R.string.home_folder_empty_title),
            color = colors.ink,
            style = MaterialTheme.typography.headlineSmall,
            fontWeight = FontWeight.Bold,
        )
        Text(
            text = stringResource(R.string.home_folder_empty_body),
            color = colors.secondary,
            style = MaterialTheme.typography.bodyMedium,
            textAlign = TextAlign.Center,
        )
        FlatGlass {
            GlassButton(
                text = stringResource(R.string.home_folder_create_page),
                icon = R.drawable.foundation_ic_new_page,
                prominent = true,
                modifier = Modifier.fillMaxWidth(),
            ) {
                view.feedback(Feedback.Snap)
                workspace.newPage(parentId = pageId)
            }
        }
    }
}

@Composable
private fun FolderConnectionRow(
    view: FolderConnectionView,
    probe: Boolean?,
    showActions: Boolean,
    onOpen: () -> Unit,
    onLocate: () -> Unit,
    onDisconnect: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val kind = view.kind
    val missing = kind != ConnectionKind.Web && (view.treeUri == null || probe == false)
    val detail = when {
        missing -> stringResource(R.string.home_folder_connection_not_on_device)
        kind == ConnectionKind.Web && view.localOnly -> stringResource(R.string.home_folder_connection_device_only)
        kind == ConnectionKind.Web -> view.displayUrl.orEmpty()
        kind == ConnectionKind.Repo -> stringResource(R.string.home_folder_connect_kind_repository)
        else -> stringResource(R.string.home_folder_connect_kind_directory)
    }
    val icon = when (kind) {
        ConnectionKind.Web -> R.drawable.folders_ic_globe
        ConnectionKind.Repo -> R.drawable.folders_ic_code
        ConnectionKind.Directory -> R.drawable.foundation_ic_folder
    }
    Column(Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 52.dp)
                .clickable(onClick = onOpen)
                .padding(vertical = Space.row),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.inline),
        ) {
            Icon(
                imageVector = ImageVector.vectorResource(icon),
                contentDescription = null,
                tint = colors.secondary,
                modifier = Modifier.size(24.dp),
            )
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                Text(
                    text = view.record.name,
                    color = colors.ink,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(
                    text = detail,
                    color = if (missing) colors.danger else colors.secondary,
                    style = MaterialTheme.typography.bodySmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (kind == ConnectionKind.Web) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.folders_ic_external),
                    contentDescription = null,
                    tint = colors.muted,
                    modifier = Modifier.size(18.dp),
                )
            }
        }
        if (showActions) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(Space.group, Alignment.End),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (missing) {
                    TextButton(onClick = onLocate, contentPadding = PaddingValues(0.dp)) {
                        Text(
                            stringResource(
                                if (kind == ConnectionKind.Repo) {
                                    R.string.home_folder_connection_locate_repo
                                } else {
                                    R.string.home_folder_connection_locate_dir
                                },
                            ),
                        )
                    }
                }
                TextButton(onClick = onDisconnect, contentPadding = PaddingValues(0.dp)) {
                    Text(
                        stringResource(R.string.home_folder_connection_disconnect),
                        color = colors.danger,
                    )
                }
            }
        }
    }
}
