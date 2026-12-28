package dev.basa.android.shell

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.Icon
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.folders.FolderOverview
import dev.basa.android.graph.GraphScreen
import dev.basa.android.home.DrawerContent
import dev.basa.android.home.HomeSections
import dev.basa.android.home.HomeScreen
import dev.basa.android.home.WorkspaceAppearanceSheet
import dev.basa.android.inbox.InboxScreen
import dev.basa.android.inbox.RunScreen
import dev.basa.android.library.FilesScreen
import dev.basa.android.library.HistoryScreen
import dev.basa.android.library.PageSheets
import dev.basa.android.library.StarterGallery
import dev.basa.android.library.TrashScreen
import dev.basa.android.meetings.MeetingBar
import dev.basa.android.meetings.MeetingSheet
import dev.basa.android.meetings.MeetingsScreen
import dev.basa.android.search.SearchScreen
import dev.basa.android.search.TagScreen
import dev.basa.android.search.TagsScreen
import dev.basa.android.settings.ConflictCopy
import dev.basa.android.settings.SettingsScreen
import dev.basa.android.tasks.NewPersonalTask
import dev.basa.android.tasks.TaskNotice
import dev.basa.android.tasks.TasksScreen
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.feedback
import kotlinx.coroutines.launch

@Composable
fun Shell(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val application = workspace.application
    val configuration = LocalConfiguration.current
    val drawerWidth = minOf(390.dp, (configuration.screenWidthDp.dp - 72.dp).coerceAtLeast(220.dp))
    val keyboard = LocalSoftwareKeyboardController.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    val drawerState = rememberDrawerState(if (navigator.drawerOpen) DrawerValue.Open else DrawerValue.Closed)

    LaunchedEffect(application, view) {
        application.feedbackEvents.collect { kind -> view.feedback(kind) }
    }
    LaunchedEffect(navigator.drawerOpen) {
        if (navigator.drawerOpen) {
            keyboard?.hide()
            if (!drawerState.isOpen) drawerState.open()
        } else if (!drawerState.isClosed) {
            drawerState.close()
        }
    }
    LaunchedEffect(drawerState) {
        snapshotFlow { drawerState.currentValue }.collect { value ->
            when (value) {
                DrawerValue.Open -> if (!navigator.drawerOpen) navigator.openDrawer()
                DrawerValue.Closed -> if (navigator.drawerOpen) navigator.closeDrawer()
            }
        }
    }

    BackHandler(enabled = navigator.sheet != null || navigator.drawerOpen || navigator.canGoBack) {
        navigator.back()
    }

    val density = LocalDensity.current
    val imeVisible = WindowInsets.ime.getBottom(density) > 0
    val route = navigator.route
    val showNavigation = route !is Route.Page && !imeVisible
    val meetingActive = workspace.meetings.phase.let { workspace.meetings.isActive }

    val stateHolder = rememberSaveableStateHolder()
    var knownKeys by remember { mutableStateOf<Set<String>>(emptySet()) }
    val visit = navigator.current
    val visitKeys = (Tab.values().flatMap { navigator.stack(it) } + visit).map { it.id }.toSet()
    LaunchedEffect(visitKeys) {
        (knownKeys - visitKeys).forEach { stateHolder.removeState(it) }
        knownKeys = visitKeys
    }

    ModalNavigationDrawer(
        drawerState = drawerState,
        gesturesEnabled = !navigator.navigating && navigator.sheet == null && route.isRootTab(),
        drawerContent = {
            ModalDrawerSheet(
                modifier = Modifier.width(drawerWidth),
                drawerContainerColor = colors.sidebar,
                drawerContentColor = colors.ink,
            ) {
                DrawerContent(workspace, navigator) { navigator.closeDrawer() }
            }
        },
    ) {
        Box(Modifier.fillMaxSize().background(colors.canvas)) {
            Scaffold(
                modifier = Modifier.fillMaxSize().imePadding(),
                containerColor = colors.canvas,
                topBar = { ShellTopBar(workspace, navigator) },
                bottomBar = {
                    if (!imeVisible && (showNavigation || meetingActive)) {
                        Column {
                            MeetingBar(workspace, navigator)
                            if (showNavigation) BottomTabs(workspace, navigator)
                        }
                    }
                },
            ) { padding ->
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(padding)
                        .consumeWindowInsets(padding),
                ) {
                    stateHolder.SaveableStateProvider(visit.id) {
                        ScreenContent(workspace, navigator, visit)
                    }
                    Box(Modifier.align(Alignment.BottomCenter).padding(bottom = 8.dp)) {
                        TaskNotice(workspace)
                    }
                    val notice = workspace.activeNotice
                    if (notice != null) {
                        Surface(
                            modifier = Modifier.align(Alignment.BottomCenter).padding(horizontal = 16.dp, vertical = 8.dp),
                            shape = RoundedCornerShape(12.dp),
                            color = colors.elevated,
                            tonalElevation = 3.dp,
                            shadowElevation = 6.dp,
                        ) {
                            Row(
                                modifier = Modifier.padding(horizontal = 16.dp, vertical = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    text = notice.message,
                                    modifier = Modifier.weight(1f, fill = false),
                                    color = colors.ink,
                                )
                                if (notice.actionLabel != null) {
                                    TextButton(onClick = {
                                        workspace.dismissNotice(notice.id)
                                        notice.onAction?.invoke()
                                    }) {
                                        Text(notice.actionLabel)
                                    }
                                }
                            }
                        }
                    }
                }
            }
            ModalSheetHost(workspace, navigator)
            workspace.errorMessage?.let { message ->
                AlertDialog(
                    onDismissRequest = { workspace.dismissError() },
                    confirmButton = {
                        TextButton(onClick = { workspace.dismissError() }) {
                            Text(stringResource(R.string.foundation_ok))
                        }
                    },
                    title = { Text(stringResource(R.string.foundation_app_name)) },
                    text = { Text(message) },
                )
            }
        }
    }
}

@Composable
private fun ScreenContent(workspace: Workspace, navigator: Navigator, visit: Visit) {
    when (val route = visit.route) {
        Route.Home -> HomeScreen(workspace, navigator)
        Route.Tasks -> TasksScreen(workspace, navigator)
        Route.Inbox -> InboxScreen(workspace, navigator)
        Route.Search -> SearchScreen(workspace, navigator)
        Route.Templates -> StarterGallery(workspace, navigator)
        Route.Trash -> TrashScreen(workspace, navigator)
        Route.Files -> FilesScreen(workspace, navigator)
        Route.Tags -> TagsScreen(workspace, navigator)
        Route.Calendar -> dev.basa.android.calendar.CalendarScreen(workspace, navigator)
        Route.Meetings -> MeetingsScreen(workspace, navigator)
        is Route.Graph -> GraphScreen(workspace, navigator, route.focus)
        is Route.Page -> {
            val page = workspace.page(route.pageId)
            val reveal = navigator.revealTask?.takeIf { it.pageId == route.pageId }
            val revealing = page?.isFolder == true && reveal != null
            // The page/folder choice belongs to this visit. A folder mark that arrives from sync must not
            // replace a live editor, and revealing a folder's task must not fall back to the overview when
            // the reveal completes. Only a guarded navigator transition changes the choice.
            var noteMode by remember(visit.id) {
                mutableStateOf(
                    page?.isFolder != true ||
                        navigator.editingFolderNote ||
                        revealing,
                )
            }
            var appliedReveal by remember(visit.id) { mutableStateOf(reveal) }
            LaunchedEffect(visit.id, reveal) {
                if (reveal != null && reveal != appliedReveal) {
                    appliedReveal = reveal
                    noteMode = true
                }
            }
            var appliedEditing by remember(visit.id) { mutableStateOf(navigator.editingFolderNote) }
            LaunchedEffect(visit.id, navigator.editingFolderNote) {
                if (navigator.editingFolderNote != appliedEditing) {
                    appliedEditing = navigator.editingFolderNote
                    noteMode = navigator.editingFolderNote
                }
            }
            LaunchedEffect(visit.id, page?.isFolder) {
                if (page != null && !page.isFolder && !noteMode) noteMode = true
            }
            if (noteMode) {
                dev.basa.android.editor.PageScreen(workspace, navigator, visit, route.pageId)
            } else {
                FolderOverview(workspace, navigator, route.pageId) { navigator.editFolderNote(true) }
            }
        }
        is Route.History -> HistoryScreen(workspace, navigator, route.pageId)
        is Route.Run -> RunScreen(workspace, navigator, route.runId)
        is Route.Tag -> TagScreen(workspace, navigator, route.tag)
    }
}

@Composable
private fun BottomTabs(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    NavigationBar(containerColor = colors.sidebar) {
        data class Item(val tab: Tab, val icon: Int, val label: Int)
        val items = listOf(
            Item(Tab.Home, R.drawable.foundation_ic_home, R.string.foundation_tab_home),
            Item(Tab.Tasks, R.drawable.foundation_ic_tasks, R.string.foundation_tab_tasks),
            Item(Tab.Inbox, R.drawable.foundation_ic_inbox, R.string.foundation_tab_inbox),
            Item(Tab.Search, R.drawable.foundation_ic_search, R.string.foundation_tab_search),
        )
        for (item in items) {
            val selected = navigator.tab == item.tab
            val label = stringResource(item.label)
            NavigationBarItem(
                selected = selected,
                onClick = { navigator.select(item.tab) },
                icon = {
                    val vector: ImageVector = ImageVector.vectorResource(item.icon)
                    if (item.tab == Tab.Inbox && workspace.inboxReady && workspace.unreadInbox > 0) {
                        BadgedBox(badge = { Badge { Text(workspace.unreadInbox.toString()) } }) {
                            Icon(vector, contentDescription = label)
                        }
                    } else {
                        Icon(vector, contentDescription = label)
                    }
                },
                label = { Text(label, maxLines = 1, overflow = TextOverflow.Ellipsis) },
            )
        }
    }
}

@Composable
private fun ModalSheetHost(workspace: Workspace, navigator: Navigator) {
    when (val sheet = navigator.sheet) {
        null -> Unit
        is Sheet.Settings -> SettingsScreen(workspace, navigator)
        Sheet.Workspaces -> WorkspaceSwitcher(workspace, navigator)
        is Sheet.Capture -> dev.basa.android.capture.CaptureSheet(workspace, navigator, sheet.id)
        Sheet.Assistant -> dev.basa.android.assistant.AssistantSheet(workspace, navigator)
        Sheet.Meeting -> MeetingSheet(workspace, navigator)
        is Sheet.Document -> dev.basa.android.editor.DocumentPreview(workspace, sheet.path) { navigator.dismiss() }
        is Sheet.ConflictCopy -> ConflictCopy(workspace, sheet.path) { navigator.dismiss() }
        is Sheet.NewPersonal -> NewPersonalTask(workspace, navigator, sheet.pageId) { navigator.dismiss() }
        Sheet.Appearance -> WorkspaceAppearanceSheet(workspace, navigator)
        Sheet.HomeSections -> HomeSections(workspace, navigator)
        else -> PageSheets(workspace, navigator, sheet)
    }
}
