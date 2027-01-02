package dev.basa.android.shell

import android.content.Context
import android.view.accessibility.AccessibilityManager
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.core.snap
import androidx.compose.animation.core.tween
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imeAnimationTarget
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.width
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DismissibleDrawerSheet
import androidx.compose.material3.DismissibleNavigationDrawer
import androidx.compose.material3.DrawerState
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.NoticeMessage
import dev.basa.android.app.Workspace
import dev.basa.android.folders.FolderOverview
import dev.basa.android.graph.GraphScreen
import dev.basa.android.home.DrawerContent
import dev.basa.android.home.HomeScreen
import dev.basa.android.home.HomeSections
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
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.LocalReduceMotion
import dev.basa.android.ui.Space
import dev.basa.android.ui.feedback
import dev.basa.android.ui.glass
import dev.basa.android.ui.glassSource
import dev.basa.android.ui.rememberGlassBackdrop
import kotlinx.coroutines.launch

@OptIn(ExperimentalLayoutApi::class)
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
    val still = LocalReduceMotion.current
    // Where the keyboard is heading, so that the bars leave as it starts to open and return as it starts to close.
    val typing = WindowInsets.imeAnimationTarget.getBottom(density) > 0
    val route = navigator.route
    val pageScroll = (route as? Route.Page)?.let { open -> workspace.editor?.takeIf { it.pageId == open.pageId }?.scroll }
    val exploring = remember(view) {
        (view.context.getSystemService(Context.ACCESSIBILITY_SERVICE) as? AccessibilityManager)
            ?.isTouchExplorationEnabled == true
    }
    val meetingActive = workspace.meetings.phase.let { workspace.meetings.isActive }

    val stateHolder = rememberSaveableStateHolder()
    var knownKeys by remember { mutableStateOf<Set<String>>(emptySet()) }
    val visit = navigator.current
    val visitKeys = (Tab.values().flatMap { navigator.stack(it) } + visit).map { it.id }.toSet()
    LaunchedEffect(visitKeys) {
        (knownKeys - visitKeys).forEach { stateHolder.removeState(it) }
        knownKeys = visitKeys
    }

    val tabScroll = remember(density) { TabBarScroll(with(density) { 28.dp.toPx() }) }
    SideEffect { tabScroll.page = pageScroll.takeUnless { exploring } }
    LaunchedEffect(visit.id) { tabScroll.expand() }
    val backdrop = rememberGlassBackdrop()
    // The page's WebView is not recorded a second time for glass, so typing and scrolling cost what they did.
    val sampled = backdrop.takeIf { route !is Route.Page }
    val underBars = route.drawsUnderBars()

    DismissibleNavigationDrawer(
        modifier = Modifier.background(colors.sidebar),
        drawerState = drawerState,
        gesturesEnabled = !navigator.navigating && navigator.sheet == null && (route.isRootTab() || navigator.drawerOpen),
        drawerContent = {
            DismissibleDrawerSheet(
                modifier = Modifier.width(drawerWidth),
                drawerShape = RectangleShape,
                drawerContainerColor = colors.sidebar,
                drawerContentColor = colors.ink,
            ) {
                DrawerContent(workspace, navigator) { navigator.closeDrawer() }
            }
        },
    ) {
        CompositionLocalProvider(LocalGlassBackdrop provides sampled) {
            Box(Modifier.fillMaxSize().background(colors.canvas).imePadding()) {
                var meetingHeight by remember { mutableIntStateOf(0) }
                val bars = WindowInsets.systemBars.asPaddingValues()
                val insets = PaddingValues(
                    top = bars.calculateTopPadding() + TopBarHeight,
                    bottom = when {
                        typing -> 0.dp
                        else -> bars.calculateBottomPadding() + TabBarHeight + 14.dp + with(density) { meetingHeight.toDp() }
                    },
                )
                // Between the bars a screen has no room left to give them.
                CompositionLocalProvider(LocalShellInsets provides if (underBars) insets else PaddingValues(0.dp)) {
                    Box(
                        modifier = Modifier
                            .fillMaxSize()
                            .then(if (sampled != null) Modifier.glassSource(sampled) else Modifier)
                            .background(colors.canvas)
                            .then(if (exploring) Modifier else Modifier.nestedScroll(tabScroll))
                            .then(if (underBars) Modifier else Modifier.padding(insets))
                            .consumeWindowInsets(insets),
                    ) {
                        stateHolder.SaveableStateProvider(visit.id) {
                            ScreenContent(workspace, navigator, visit)
                        }
                    }
                }
                // The editor fades the page's own text at both edges.
                if (underBars && pageScroll == null) SoftEdges(insets)
                ShellTopBar(workspace, navigator, Modifier.align(Alignment.TopCenter))
                Column(Modifier.align(Alignment.BottomCenter)) {
                    TaskNotice(workspace)
                    workspace.activeNotice?.let { NoticeBar(workspace, it) }
                    AnimatedVisibility(
                        visible = !typing,
                        enter = if (still) fadeIn(snap()) else slideInVertically(tween(260)) { it } + fadeIn(tween(200)),
                        exit = if (still) fadeOut(snap()) else slideOutVertically(tween(140)) { it / 2 } + fadeOut(tween(110)),
                    ) {
                        Column {
                            Column(Modifier.onSizeChanged { meetingHeight = if (meetingActive) it.height else 0 }) {
                                MeetingBar(workspace, navigator)
                            }
                            TabBar(workspace, navigator, tabScroll)
                        }
                    }
                }
                DrawerScrim(drawerState, with(density) { drawerWidth.toPx() }) { navigator.closeDrawer() }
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

/** Text dissolves into the canvas under the bars instead of ending at a line. */
@Composable
private fun BoxScope.SoftEdges(insets: PaddingValues) {
    val canvas = LocalBasaColors.current.canvas
    Box(
        Modifier
            .align(Alignment.TopCenter)
            .fillMaxWidth()
            .height(insets.calculateTopPadding() + 12.dp)
            .background(Brush.verticalGradient(0f to canvas, 0.45f to canvas.copy(alpha = 0.88f), 1f to canvas.copy(alpha = 0f))),
    )
    Box(
        Modifier
            .align(Alignment.BottomCenter)
            .fillMaxWidth()
            .height(insets.calculateBottomPadding())
            .background(Brush.verticalGradient(0f to canvas.copy(alpha = 0f), 1f to canvas.copy(alpha = 0.92f))),
    )
}

/** Dims the screen beside the open drawer. A tap on it closes the drawer. */
@Composable
private fun BoxScope.DrawerScrim(state: DrawerState, width: Float, close: () -> Unit) {
    val label = stringResource(R.string.foundation_accessibility_close_menu)
    val line = LocalBasaColors.current.lineStrong
    fun progress(): Float {
        val offset = state.currentOffset
        return if (offset.isNaN()) (if (state.isOpen) 1f else 0f) else (1f + offset / width).coerceIn(0f, 1f)
    }
    Canvas(Modifier.matchParentSize()) {
        val shown = progress()
        if (shown > 0f) {
            drawRect(Color.Black.copy(alpha = 0.30f * shown))
            drawRect(line, size = Size(1.dp.toPx(), size.height))
        }
    }
    if (state.targetValue == DrawerValue.Open) {
        Box(
            Modifier
                .matchParentSize()
                .clickable(interactionSource = null, indication = null, onClickLabel = label, onClick = close)
                .semantics { contentDescription = label },
        )
    }
}

@Composable
private fun NoticeBar(workspace: Workspace, notice: NoticeMessage) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .padding(horizontal = Space.screen, vertical = Space.heading)
            .glass(radius = 24.dp)
            .heightIn(min = 48.dp)
            .padding(horizontal = Space.card),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(text = notice.message, modifier = Modifier.weight(1f, fill = false), color = colors.ink)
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
            LaunchedEffect(visit.id, reveal) {
                if (reveal != null) noteMode = true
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
private fun ModalSheetHost(workspace: Workspace, navigator: Navigator) {
    when (val sheet = navigator.sheet) {
        null -> Unit
        is Sheet.Settings -> SettingsScreen(workspace, navigator)
        Sheet.Workspaces -> WorkspaceSwitcher(workspace, navigator)
        Sheet.Guide -> GuideSheet(navigator)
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
