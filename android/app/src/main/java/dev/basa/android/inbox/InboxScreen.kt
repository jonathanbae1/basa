package dev.basa.android.inbox

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.assistant.operationLabel
import dev.basa.android.library.libraryDate
import dev.basa.android.shell.LocalShellInsets
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.shell.underBars
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.SegmentedControl
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.feedback
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiAssistantEditState
import uniffi.basa_ffi.FfiAssistantOperation
import uniffi.basa_ffi.FfiAssistantOrigin
import uniffi.basa_ffi.FfiInboxState
import uniffi.basa_ffi.FfiReviewId

@Composable
fun InboxScreen(workspace: Workspace, navigator: Navigator) {
    ReviewList(workspace, navigator, route = null)
}

@Composable
fun RunScreen(workspace: Workspace, navigator: Navigator, runId: String) {
    ReviewList(workspace, navigator, route = runId)
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ReviewList(workspace: Workspace, navigator: Navigator, route: String?) {
    val colors = LocalBasaColors.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val syncState by workspace.sync.state.collectAsState()
    val inboxGeneration = syncState.inboxGeneration
    var filterName by rememberSaveable { mutableStateOf(ReviewFilter.All.routeName) }
    val filter = ReviewFilter.fromRoute(filterName) ?: ReviewFilter.All
    var busy by remember { mutableStateOf(false) }
    var refreshing by remember { mutableStateOf(false) }
    var retrying by remember { mutableStateOf(false) }
    var localGeneration by remember { mutableIntStateOf(0) }
    var selectedKey by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(inboxGeneration) {
        workspace.reloadInbox()
    }

    val items = remember(workspace.reviewFeed, route, localGeneration) {
        buildFeed(workspace.reviewFeed, route)
    }
    val reviewScope = remember(route) { parseScope(route) }
    val currentFilter = if (route == null) filter else when (reviewScope) {
        is ReviewScope.Page -> reviewScope.filter ?: filter
        else -> filter
    }
    val visible = if (route == null) items.filter { currentFilter.includes(it) } else items
    val unreadKeys = visible.filter { it.needsReview }.map { it.id }
    val failed = workspace.inboxFailure
    val ready = workspace.inboxReady

    fun mark(keys: List<FfiReviewId>, state: FfiInboxState) {
        if (busy || keys.isEmpty()) return
        busy = true
        scope.launch {
            try {
                markInbox(workspace, keys, state)
                view.feedback(Feedback.Selection)
                localGeneration++
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            } finally {
                busy = false
            }
        }
    }

    fun retryReload() {
        if (retrying) return
        retrying = true
        scope.launch {
            try {
                workspace.reloadInbox()
            } finally {
                retrying = false
            }
        }
    }

    fun pullRefresh() {
        if (refreshing) return
        refreshing = true
        scope.launch {
            try {
                workspace.sync.synchronize()
                workspace.reloadInbox()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            } finally {
                refreshing = false
            }
        }
    }

    val pull = rememberPullToRefreshState()
    PullToRefreshBox(
        isRefreshing = refreshing,
        onRefresh = { pullRefresh() },
        state = pull,
        modifier = Modifier.fillMaxSize(),
        indicator = {
            PullToRefreshDefaults.Indicator(
                state = pull,
                isRefreshing = refreshing,
                modifier = Modifier.align(Alignment.TopCenter).padding(top = LocalShellInsets.current.calculateTopPadding()),
            )
        },
    ) {
        // Flat rows parted by dividers, so the list brings no spacing of its own.
        LazyColumn(
            modifier = Modifier.fillMaxSize().canvasBackground(),
            contentPadding = underBars(
                PaddingValues(start = Space.screen, end = Space.screen, top = Space.heading, bottom = Space.end),
            ),
        ) {
            if (route != null) {
                when (reviewScope) {
                    is ReviewScope.Run -> item(key = "run-header") {
                        Text(
                            text = reviewScope.agent,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(bottom = Space.group)
                                .semantics { heading() },
                            style = MaterialTheme.typography.titleLarge,
                            fontWeight = FontWeight.Bold,
                            color = colors.ink,
                        )
                    }
                    is ReviewScope.Page -> item(key = "page-header") {
                        val page = workspace.page(reviewScope.pageId)
                        val title = visible.firstOrNull()?.let { it.title }
                            ?: page?.title?.takeIf { it.isNotBlank() }
                            ?: stringResource(R.string.inbox_page_unavailable)
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(bottom = Space.group),
                            horizontalArrangement = Arrangement.spacedBy(Space.inline),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                text = title,
                                modifier = Modifier.weight(1f).semantics { heading() },
                                style = MaterialTheme.typography.titleLarge,
                                fontWeight = FontWeight.Bold,
                                color = colors.ink,
                                maxLines = 3,
                                overflow = TextOverflow.Ellipsis,
                            )
                            if (page != null) {
                                // Pulled out so the icon, not its touch target, ends on the screen margin.
                                IconButton(
                                    onClick = { navigator.open(reviewScope.pageId) },
                                    modifier = Modifier.offset(x = (48.dp - 24.dp) / 2),
                                ) {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_doc),
                                        contentDescription = stringResource(R.string.inbox_open_page),
                                    )
                                }
                            }
                        }
                    }
                    ReviewScope.Invalid, ReviewScope.AllChanges -> Unit
                }
            } else {
                item(key = "filters") {
                    SegmentedControl(
                        options = ReviewFilter.entries.map { option ->
                            stringResource(
                                when (option) {
                                    ReviewFilter.All -> R.string.inbox_all
                                    ReviewFilter.Unread -> R.string.inbox_unread
                                    ReviewFilter.Cleared -> R.string.inbox_cleared
                                },
                            )
                        },
                        selected = filter.ordinal,
                        modifier = Modifier.padding(bottom = Space.group),
                    ) { index -> filterName = ReviewFilter.entries[index].routeName }
                }
            }

            when {
                retrying || (!ready && failed == null) -> item(key = "loading") {
                    DelayedActivityMark(
                        kind = ActivityKind.Waiting,
                        label = stringResource(R.string.inbox_loading),
                    )
                }
                failed != null -> item(key = "failure") {
                    InboxFailure(failed, ::retryReload)
                }
                visible.isEmpty() -> item(key = "empty") {
                    InboxEmpty(route == null && filter == ReviewFilter.All, currentFilter)
                }
                else -> {
                    if (route == null || unreadKeys.size > 1) {
                        item(key = "list-header") {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(Space.inline),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Box(Modifier.weight(1f)) {
                                    if (route == null) {
                                        Text(
                                            text = stringResource(R.string.inbox_last_seven_days),
                                            style = MaterialTheme.typography.bodyMedium,
                                            color = colors.secondary,
                                        )
                                    }
                                }
                                if (busy) {
                                    CircularProgressIndicator(
                                        modifier = Modifier.size(20.dp),
                                        strokeWidth = 2.dp,
                                        color = colors.accent,
                                    )
                                } else if (unreadKeys.size > 1) {
                                    // Plain text, so its 48 dp touch target adds no space around the row.
                                    Text(
                                        text = stringResource(R.string.inbox_keep_all, unreadKeys.size),
                                        style = MaterialTheme.typography.bodyMedium,
                                        fontWeight = FontWeight.Medium,
                                        color = colors.accent,
                                        modifier = Modifier.clickable(role = Role.Button) {
                                            mark(unreadKeys, FfiInboxState.READ)
                                        },
                                    )
                                }
                            }
                        }
                    }
                    if (route == null) {
                        val groups = groupByPage(visible)
                        itemsIndexed(groups, key = { _, group -> group.first.key }) { index, group ->
                            val single = group.items.size == 1
                            val detail = if (single) {
                                actionBy(group.first)
                            } else {
                                pluralStringResource(R.plurals.inbox_changes, group.items.size, group.items.size)
                            }
                            ReviewRow(
                                divided = index > 0,
                                title = group.first.title,
                                detail = detail,
                                date = libraryDate(group.first.row.tMs),
                                unread = group.unreadKeys.isNotEmpty(),
                                clearedBadge = false,
                                busy = busy,
                                onClick = {
                                    if (single) {
                                        selectedKey = group.first.key
                                    } else {
                                        navigator.go(Route.Run("${filter.routeName}:${group.pageId}"))
                                    }
                                },
                                actions = { close ->
                                    GroupOverflow(
                                        group = group,
                                        pageAvailable = workspace.page(group.pageId) != null,
                                        onMark = { keys, state ->
                                            close()
                                            mark(keys, state)
                                        },
                                        onOpenPage = {
                                            close()
                                            group.pageId?.let { navigator.open(it) }
                                        },
                                        close = close,
                                    )
                                },
                            )
                        }
                    } else {
                        val pageRoute = reviewScope is ReviewScope.Page
                        val runRoute = reviewScope is ReviewScope.Run
                        itemsIndexed(visible, key = { _, item -> item.key }) { index, item ->
                            val title = if (pageRoute) actionBy(item) else item.title
                            val detail = if (pageRoute) null else itemLabel(item)
                            ReviewRow(
                                divided = index > 0,
                                title = title,
                                detail = detail,
                                date = libraryDate(item.row.tMs),
                                unread = item.needsReview,
                                clearedBadge = runRoute && item.state == FfiInboxState.CLEARED,
                                busy = busy,
                                onClick = { selectedKey = item.key },
                                actions = { close ->
                                    val pageAvailable = workspace.page(item.row.pageId) != null
                                    if (pageAvailable) {
                                        DropdownMenuItem(
                                            text = { Text(stringResource(R.string.inbox_open_page)) },
                                            onClick = {
                                                close()
                                                item.row.pageId?.let { navigator.open(it) }
                                            },
                                        )
                                    }
                                    SingleActions(
                                        item = item,
                                        onMark = { keys, state ->
                                            close()
                                            mark(keys, state)
                                        },
                                        close = close,
                                    )
                                },
                            )
                        }
                    }
                }
            }
        }
    }

    val selectedItem = selectedKey?.let { key -> items.firstOrNull { it.key == key } }
    if (selectedItem != null) {
        ChangeReader(
            workspace = workspace,
            navigator = navigator,
            item = selectedItem,
            onDismiss = { selectedKey = null },
            onReviewed = { localGeneration++ },
        )
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ReviewRow(
    divided: Boolean,
    title: String,
    detail: String?,
    date: String,
    unread: Boolean,
    clearedBadge: Boolean,
    busy: Boolean,
    onClick: () -> Unit,
    actions: @Composable (close: () -> Unit) -> Unit,
) {
    val colors = LocalBasaColors.current
    var menuOpen by remember { mutableStateOf(false) }
    val unreadLabel = stringResource(R.string.inbox_unread)
    if (divided) {
        // Starts where the titles do, past the unread dot.
        HorizontalDivider(Modifier.padding(start = 8.dp + Space.inline), thickness = 0.5.dp, color = colors.line)
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(10.dp))
            .combinedClickable(
                enabled = !busy,
                role = Role.Button,
                onClick = onClick,
                onLongClick = { menuOpen = true },
            )
            .defaultMinSize(minHeight = 60.dp)
            .semantics {
                if (unread) stateDescription = unreadLabel
            }
            .padding(vertical = Space.row),
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(8.dp).background(if (unread) colors.accent else Color.Transparent, CircleShape))
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(Space.line),
        ) {
            Text(
                text = title,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = if (unread) FontWeight.SemiBold else FontWeight.Normal,
                color = colors.ink,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis,
            )
            if (detail != null) {
                Text(
                    text = detail,
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Text(
                text = date,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
            )
            if (clearedBadge) {
                Text(
                    text = stringResource(R.string.inbox_cleared),
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.secondary,
                )
            }
        }
        // Pulled out so the icon, not its touch target, ends on the screen margin.
        Box(Modifier.offset(x = (48.dp - 20.dp) / 2)) {
            IconButton(
                onClick = { menuOpen = true },
                enabled = !busy,
            ) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_more),
                    contentDescription = stringResource(R.string.foundation_accessibility_more),
                    tint = colors.secondary,
                    modifier = Modifier.size(20.dp),
                )
            }
            BasaDropdownMenu(expanded = menuOpen, onDismissRequest = { menuOpen = false }) {
                actions { menuOpen = false }
            }
        }
    }
}

@Composable
private fun GroupOverflow(
    group: ReviewGroup,
    pageAvailable: Boolean,
    onMark: (List<FfiReviewId>, FfiInboxState) -> Unit,
    onOpenPage: () -> Unit,
    close: () -> Unit,
) {
    if (pageAvailable) {
        DropdownMenuItem(
            text = { Text(stringResource(R.string.inbox_open_page)) },
            onClick = onOpenPage,
        )
    }
    if (group.items.size == 1) {
        SingleActions(group.first, onMark, close)
        return
    }
    DropdownMenuItem(
        text = { Text(stringResource(R.string.inbox_clear)) },
        onClick = { onMark(group.items.map { it.id }, FfiInboxState.CLEARED) },
    )
    DropdownMenuItem(
        text = { Text(stringResource(R.string.inbox_mark_unread)) },
        onClick = { onMark(group.items.map { it.id }, FfiInboxState.UNREAD) },
    )
    if (group.unreadKeys.isNotEmpty()) {
        val count = group.unreadKeys.size
        DropdownMenuItem(
            text = {
                Text(
                    if (count == 1) {
                        stringResource(R.string.inbox_keep)
                    } else {
                        stringResource(R.string.inbox_keep_all, count)
                    },
                )
            },
            onClick = {
                close()
                onMark(group.unreadKeys, FfiInboxState.READ)
            },
        )
    }
}

@Composable
private fun SingleActions(
    item: ReviewItem,
    onMark: (List<FfiReviewId>, FfiInboxState) -> Unit,
    close: () -> Unit,
) {
    if (item.row.action == null && item.row.change?.newRevision == null) return
    if (item.state != FfiInboxState.CLEARED) {
        DropdownMenuItem(
            text = { Text(stringResource(R.string.inbox_clear)) },
            onClick = {
                close()
                onMark(listOf(item.id), FfiInboxState.CLEARED)
            },
        )
    }
    if (item.needsReview) {
        DropdownMenuItem(
            text = { Text(stringResource(R.string.inbox_keep)) },
            onClick = {
                close()
                onMark(listOf(item.id), FfiInboxState.READ)
            },
        )
    } else {
        DropdownMenuItem(
            text = { Text(stringResource(R.string.inbox_mark_unread)) },
            onClick = {
                close()
                onMark(listOf(item.id), FfiInboxState.UNREAD)
            },
        )
    }
}

@Composable
private fun InboxFailure(message: String, onRetry: () -> Unit) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth().padding(vertical = Space.section),
        verticalArrangement = Arrangement.spacedBy(Space.group),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(
            verticalArrangement = Arrangement.spacedBy(Space.line),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                text = stringResource(R.string.inbox_load_failed),
                style = MaterialTheme.typography.titleMedium,
                color = colors.ink,
                textAlign = TextAlign.Center,
            )
            Text(
                text = message,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
                textAlign = TextAlign.Center,
            )
        }
        // The list is part of the screen the glass samples, so this button cannot sample it.
        CompositionLocalProvider(LocalGlassBackdrop provides null) {
            GlassButton(text = stringResource(R.string.inbox_reload), prominent = true, onClick = onRetry)
        }
    }
}

@Composable
private fun InboxEmpty(rootAll: Boolean, filter: ReviewFilter) {
    ArtworkUnavailableView(
        title = stringResource(
            when (filter) {
                ReviewFilter.Unread -> R.string.inbox_all_caught_up
                ReviewFilter.Cleared -> R.string.inbox_no_cleared
                ReviewFilter.All -> R.string.inbox_no_recent
            },
        ),
        symbol = ImageVector.vectorResource(R.drawable.foundation_ic_inbox),
        description = if (rootAll) stringResource(R.string.inbox_empty_detail) else null,
    )
}

@Composable
private fun actionBy(item: ReviewItem): String {
    val action = item.row.action ?: return stringResource(R.string.inbox_action_by, itemLabel(item), item.row.writer)
    val origin = if (action.origin == FfiAssistantOrigin.UPKEEP) R.string.assist_edit_upkeep else R.string.assist_edit_chat
    return itemLabel(item) + " · " + stringResource(origin)
}

@Composable
private fun itemLabel(item: ReviewItem): String {
    val action = item.row.action ?: return inboxActionLabel(actionOf(requireNotNull(item.row.change)))
    if (action.operation == FfiAssistantOperation.TRASH) {
        return stringResource(
            when (action.state) {
                FfiAssistantEditState.PROPOSED -> R.string.assist_op_trash
                FfiAssistantEditState.APPLIED -> R.string.assist_trashed
                FfiAssistantEditState.UNDONE -> R.string.assist_restored
            },
        )
    }
    val label = stringResource(operationLabel(action.operation))
    return if (action.summary.isBlank() || action.summary == label) label else "$label · ${action.summary}"
}

@Composable
internal fun inboxActionLabel(action: ReviewAction): String = when (action) {
    ReviewAction.Removed -> stringResource(R.string.inbox_action_removed)
    ReviewAction.Created -> stringResource(R.string.inbox_action_created)
    ReviewAction.Merged -> stringResource(R.string.inbox_action_merged)
    ReviewAction.Edited -> stringResource(R.string.inbox_action_edited)
}
