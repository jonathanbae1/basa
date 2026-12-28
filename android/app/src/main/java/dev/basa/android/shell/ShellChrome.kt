package dev.basa.android.shell

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.size
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.capture.CaptureQueue
import dev.basa.android.library.PageMenu
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.feedback
import kotlinx.coroutines.CancellationException

@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
fun ShellTopBar(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val route = navigator.route
    val pageRoute = route as? Route.Page
    val page = pageRoute?.let { workspace.page(it.pageId) }
    val scroll = workspace.editor?.scroll
    val titleHidden = pageRoute != null && workspace.editorPageId == pageRoute.pageId && scroll?.titleHidden == true
    var leadingMenu by remember { mutableStateOf(false) }
    var pageMenu by remember { mutableStateOf(false) }

    TopAppBar(
        colors = TopAppBarDefaults.topAppBarColors(
            containerColor = colors.toolbar,
            titleContentColor = colors.ink,
            navigationIconContentColor = colors.ink,
            actionIconContentColor = colors.ink,
        ),
        navigationIcon = {
            Box {
                Box(
                    modifier = Modifier
                        .size(48.dp)
                        .combinedClickable(
                            onClick = {
                                if (navigator.canGoBack) navigator.back() else navigator.openDrawer()
                            },
                            onLongClick = { leadingMenu = true },
                        ),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(
                            if (navigator.canGoBack) R.drawable.foundation_ic_back else R.drawable.foundation_ic_menu,
                        ),
                        contentDescription = stringResource(
                            if (navigator.canGoBack) R.string.foundation_accessibility_back else R.string.foundation_accessibility_menu,
                        ),
                    )
                }
                BasaDropdownMenu(expanded = leadingMenu, onDismissRequest = { leadingMenu = false }) {
                    if (route != Route.Home) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.foundation_drawer_home)) },
                            onClick = {
                                leadingMenu = false
                                navigator.go(Route.Home)
                            },
                        )
                    }
                    if (navigator.canGoForward) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.foundation_drawer_forward)) },
                            onClick = {
                                leadingMenu = false
                                navigator.forward()
                            },
                        )
                    }
                    if (pageRoute != null) {
                        for (parent in workspace.ancestors(pageRoute.pageId)) {
                            DropdownMenuItem(
                                text = { Text(parent.title) },
                                onClick = {
                                    leadingMenu = false
                                    navigator.open(parent.id)
                                },
                            )
                        }
                    }
                }
            }
        },
        title = {
            if (pageRoute != null) {
                if (titleHidden) {
                    TextButton(onClick = {
                        if (workspace.editorPageId == pageRoute.pageId) workspace.editor?.scrollToTop()
                    }) {
                        Text(
                            text = workspace.title(pageRoute.pageId),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
            } else {
                Text(
                    text = routeTitle(workspace, route),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        },
        actions = {
            if (pageRoute != null) {
                if (page?.isFolder == true) {
                    IconButton(onClick = {
                        navigator.editFolderNote(!navigator.editingFolderNote)
                    }) {
                        Icon(
                            imageVector = ImageVector.vectorResource(
                                if (navigator.editingFolderNote) R.drawable.foundation_ic_folder else R.drawable.foundation_ic_doc,
                            ),
                            contentDescription = stringResource(
                                if (navigator.editingFolderNote) R.string.foundation_folder_overview else R.string.foundation_open_note,
                            ),
                        )
                    }
                }
                IconButton(onClick = { workspace.shareText(pageRoute.pageId) }) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_share),
                        contentDescription = stringResource(R.string.foundation_accessibility_share),
                    )
                }
                Box {
                    IconButton(onClick = { pageMenu = true }) {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_more),
                            contentDescription = stringResource(R.string.foundation_accessibility_more),
                        )
                    }
                    BasaDropdownMenu(expanded = pageMenu, onDismissRequest = { pageMenu = false }) {
                        PageMenu(
                            workspace = workspace,
                            navigator = navigator,
                            pageId = pageRoute.pageId,
                            isOpen = pageMenu,
                            inDrawer = false,
                            onDismiss = { pageMenu = false },
                        )
                    }
                }
            } else {
                val showCapture = when (route) {
                    Route.Calendar, Route.Tasks, is Route.History, is Route.Run, is Route.Tag -> false
                    is Route.Graph -> route.focus == null
                    else -> true
                }
                if (showCapture) CaptureButton(workspace, navigator)
            }
        },
    )
}

@Composable
private fun routeTitle(workspace: Workspace, route: Route): String = when (route) {
    Route.Home -> stringResource(R.string.foundation_route_home)
    Route.Tasks -> stringResource(R.string.foundation_route_tasks)
    Route.Inbox -> stringResource(R.string.foundation_route_inbox)
    Route.Search -> stringResource(R.string.foundation_route_search)
    Route.Templates -> stringResource(R.string.foundation_route_templates)
    Route.Trash -> stringResource(R.string.foundation_route_trash)
    Route.Files -> stringResource(R.string.foundation_route_files)
    Route.Tags -> stringResource(R.string.foundation_route_tags)
    Route.Calendar -> stringResource(R.string.foundation_route_calendar)
    Route.Meetings -> stringResource(R.string.foundation_route_meetings)
    is Route.Graph -> stringResource(R.string.foundation_route_graph)
    is Route.Page -> workspace.title(route.pageId)
    is Route.History -> stringResource(R.string.foundation_route_history)
    is Route.Run -> {
        val parts = route.runId.split(":", limit = 4)
        if (parts.size == 4 && parts[0] == "run") {
            stringResource(R.string.foundation_route_run)
        } else {
            stringResource(R.string.foundation_route_page_changes)
        }
    }
    is Route.Tag -> stringResource(R.string.foundation_route_tag, route.tag)
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun CaptureButton(workspace: Workspace, navigator: Navigator) {
    val view = LocalView.current
    val keyboard = LocalSoftwareKeyboardController.current
    var menu by remember { mutableStateOf(false) }
    Box {
        Box(
            modifier = Modifier
                .size(48.dp)
                .combinedClickable(
                    onClick = {
                        view.feedback(Feedback.Snap)
                        keyboard?.hide()
                        try {
                            val id = CaptureQueue.begin(false)
                            navigator.show(Sheet.Capture(id))
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Throwable) {
                            workspace.report(error)
                        }
                    },
                    onLongClick = { menu = true },
                ),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_add),
                contentDescription = stringResource(R.string.foundation_accessibility_capture),
            )
        }
        BasaDropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            DropdownMenuItem(
                text = { Text(stringResource(R.string.foundation_capture_new_page)) },
                onClick = {
                    menu = false
                    workspace.newPage()
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.foundation_capture_new_folder)) },
                onClick = {
                    menu = false
                    navigator.show(Sheet.NewFolder(workspace.focusedFolder))
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.foundation_capture_new_database)) },
                onClick = {
                    menu = false
                    workspace.newDatabase()
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.foundation_capture_from_template)) },
                onClick = {
                    menu = false
                    navigator.show(Sheet.NewFromTemplate(null))
                },
            )
            HorizontalDivider()
            DropdownMenuItem(
                text = { Text(stringResource(R.string.foundation_capture_record_meeting)) },
                onClick = {
                    menu = false
                    workspace.recordMeeting()
                },
            )
            DropdownMenuItem(
                text = { Text(stringResource(R.string.foundation_capture_ask_assistant)) },
                onClick = {
                    menu = false
                    workspace.askAssistant()
                },
            )
            HorizontalDivider()
            DropdownMenuItem(
                text = { Text(stringResource(R.string.foundation_capture_browse_starters)) },
                onClick = {
                    menu = false
                    navigator.go(Route.Templates)
                },
            )
        }
    }
}
