package dev.basa.android.shell

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.capture.CaptureQueue
import dev.basa.android.library.PageMenu
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassGroup
import dev.basa.android.ui.GlassGroupButton
import dev.basa.android.ui.GlassIconButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import dev.basa.android.ui.feedback
import dev.basa.android.ui.glass
import kotlinx.coroutines.CancellationException

/** Round glass buttons at the sides and the title between them. The screen scrolls under all of it. */
@Composable
fun ShellTopBar(workspace: Workspace, navigator: Navigator, modifier: Modifier = Modifier) {
    val route = navigator.route
    val pageRoute = route as? Route.Page
    Box(modifier.fillMaxWidth().statusBarsPadding().height(TopBarHeight)) {
        LeadingButton(workspace, navigator, pageRoute, Modifier.align(Alignment.CenterStart).padding(start = Space.screen - 2.dp))
        if (pageRoute != null) {
            PageTitle(workspace, pageRoute.pageId, Modifier.align(Alignment.Center).padding(horizontal = 124.dp))
            PageActions(workspace, navigator, pageRoute.pageId, Modifier.align(Alignment.CenterEnd).padding(end = Space.screen))
        } else {
            Text(
                text = routeTitle(workspace, route),
                modifier = Modifier.align(Alignment.Center).padding(horizontal = 76.dp).semantics { heading() },
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = LocalBasaColors.current.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val showCapture = when (route) {
                Route.Calendar, Route.Tasks, is Route.History, is Route.Run, is Route.Tag -> false
                is Route.Graph -> route.focus == null
                else -> true
            }
            if (showCapture) CaptureButton(workspace, navigator, Modifier.align(Alignment.CenterEnd).padding(end = Space.screen - 2.dp))
        }
    }
}

@Composable
private fun LeadingButton(workspace: Workspace, navigator: Navigator, page: Route.Page?, modifier: Modifier) {
    var menu by remember { mutableStateOf(false) }
    val back = navigator.canGoBack
    Box(modifier) {
        GlassIconButton(
            icon = if (back) R.drawable.foundation_ic_back else R.drawable.foundation_ic_menu,
            label = stringResource(
                if (back) R.string.foundation_accessibility_back else R.string.foundation_accessibility_menu,
            ),
            onLongClick = { menu = true },
            onClick = { if (back) navigator.back() else navigator.openDrawer() },
        )
        BasaDropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            if (navigator.route != Route.Home) {
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.foundation_drawer_home)) },
                    onClick = {
                        menu = false
                        navigator.go(Route.Home)
                    },
                )
            }
            if (navigator.canGoForward) {
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.foundation_drawer_forward)) },
                    onClick = {
                        menu = false
                        navigator.forward()
                    },
                )
            }
            if (page != null) {
                for (parent in workspace.ancestors(page.pageId)) {
                    DropdownMenuItem(
                        text = { Text(parent.title) },
                        onClick = {
                            menu = false
                            navigator.open(parent.id)
                        },
                    )
                }
            }
        }
    }
}

/** The page shows its own title. The bar repeats it once that has scrolled away. */
@Composable
private fun PageTitle(workspace: Workspace, pageId: String, modifier: Modifier) {
    val hidden = workspace.editorPageId == pageId && workspace.editor?.scroll?.titleHidden == true
    AnimatedVisibility(visible = hidden, modifier = modifier, enter = fadeIn(), exit = fadeOut()) {
        Box(
            modifier = Modifier
                .glass()
                .clickable { if (workspace.editorPageId == pageId) workspace.editor?.scrollToTop() }
                .height(44.dp)
                .padding(horizontal = 16.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = workspace.title(pageId),
                style = MaterialTheme.typography.titleSmall,
                fontWeight = FontWeight.SemiBold,
                color = LocalBasaColors.current.ink,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun PageActions(workspace: Workspace, navigator: Navigator, pageId: String, modifier: Modifier) {
    var menu by remember { mutableStateOf(false) }
    Box(modifier) {
        GlassGroup {
            if (workspace.page(pageId)?.isFolder == true) {
                val note = navigator.editingFolderNote
                GlassGroupButton(
                    icon = if (note) R.drawable.foundation_ic_folder else R.drawable.foundation_ic_doc,
                    label = stringResource(if (note) R.string.foundation_folder_overview else R.string.foundation_open_note),
                ) { navigator.editFolderNote(!note) }
            }
            GlassGroupButton(R.drawable.foundation_ic_share, stringResource(R.string.foundation_accessibility_share)) {
                workspace.shareText(pageId)
            }
            GlassGroupButton(R.drawable.foundation_ic_more, stringResource(R.string.foundation_accessibility_more)) {
                menu = true
            }
        }
        Box(Modifier.align(Alignment.BottomEnd)) {
            BasaDropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                PageMenu(
                    workspace = workspace,
                    navigator = navigator,
                    pageId = pageId,
                    isOpen = menu,
                    inDrawer = false,
                    onDismiss = { menu = false },
                )
            }
        }
    }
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

@Composable
fun CaptureButton(workspace: Workspace, navigator: Navigator, modifier: Modifier = Modifier) {
    val view = LocalView.current
    val keyboard = LocalSoftwareKeyboardController.current
    var menu by remember { mutableStateOf(false) }
    Box(modifier) {
        GlassIconButton(
            icon = R.drawable.foundation_ic_add,
            label = stringResource(R.string.foundation_accessibility_capture),
            onLongClick = { menu = true },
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
        )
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
