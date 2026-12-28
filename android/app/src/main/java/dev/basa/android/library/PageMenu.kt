package dev.basa.android.library

import androidx.compose.foundation.layout.padding
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.shell.Sheet
import dev.basa.android.ui.LocalBasaColors
import uniffi.basa_ffi.FfiPageKind

@Composable
fun PageMenu(
    workspace: Workspace,
    navigator: Navigator,
    pageId: String,
    isOpen: Boolean = false,
    inDrawer: Boolean = false,
    onDismiss: () -> Unit = {},
) {
    val page = workspace.page(pageId) ?: return
    val favorite = pageId in workspace.favorites
    val siblings = workspace.pages.filter { it.parentId == page.parentId }
    val siblingIndex = siblings.indexOfFirst { it.id == pageId }
    val canMoveUp = siblingIndex > 0
    val canMoveDown = siblingIndex >= 0 && siblingIndex < siblings.lastIndex

    if (isOpen) {
        MenuAction(stringResource(R.string.library_page_ask_assistant)) {
            onDismiss()
            workspace.askAssistant(pageId)
        }
    }
    MenuAction(stringResource(if (favorite) R.string.library_page_unpin else R.string.library_page_pin)) {
        onDismiss()
        workspace.pin(listOf(pageId), !favorite)
    }
    MenuDivider()
    MenuAction(stringResource(R.string.library_page_rename)) {
        onDismiss()
        navigator.show(Sheet.Rename(pageId))
    }
    MenuAction(stringResource(R.string.library_page_change_icon)) {
        onDismiss()
        navigator.show(Sheet.Icon(pageId))
    }
    MenuAction(stringResource(R.string.library_cover_title)) {
        onDismiss()
        navigator.show(Sheet.Cover(pageId))
    }
    MenuAction(stringResource(R.string.library_page_duplicate)) {
        onDismiss()
        workspace.duplicate(pageId)
    }
    MenuAction(stringResource(R.string.library_page_move)) {
        onDismiss()
        navigator.show(Sheet.Move(listOf(pageId)))
    }
    if (inDrawer) {
        MenuAction(stringResource(R.string.library_page_move_up), enabled = canMoveUp) {
            onDismiss()
            workspace.shift(pageId, -1)
        }
        MenuAction(stringResource(R.string.library_page_move_down), enabled = canMoveDown) {
            onDismiss()
            workspace.shift(pageId, 1)
        }
    }
    MenuDivider()
    MenuAction(stringResource(R.string.library_page_new_subpage)) {
        onDismiss()
        workspace.newPage(pageId)
    }
    MenuGroup(stringResource(R.string.library_page_add_inside))
    MenuAction(stringResource(R.string.library_page_from_template)) {
        onDismiss()
        navigator.show(Sheet.NewFromTemplate(pageId))
    }
    MenuAction(stringResource(R.string.library_page_database)) {
        onDismiss()
        workspace.newDatabase(pageId)
    }
    MenuAction(stringResource(R.string.library_page_folder_ellipsis)) {
        onDismiss()
        navigator.show(Sheet.NewFolder(pageId))
    }
    if (page.isFolder || page.kind == FfiPageKind.PAGE) {
        MenuGroup(stringResource(R.string.library_page_folder_menu))
        if (page.isFolder) {
            MenuAction(
                label = stringResource(R.string.library_page_show_only_folder),
                enabled = workspace.focusedFolder != pageId,
            ) {
                onDismiss()
                workspace.focus(pageId)
            }
            MenuAction(stringResource(R.string.library_page_turn_into_page)) {
                onDismiss()
                workspace.setFolder(pageId, false)
            }
        } else {
            MenuAction(stringResource(R.string.library_page_turn_into_folder)) {
                onDismiss()
                workspace.setFolder(pageId, true)
            }
        }
    }
    MenuDivider()
    MenuAction(stringResource(R.string.library_page_backlinks)) {
        onDismiss()
        navigator.show(Sheet.Backlinks(pageId))
    }
    MenuAction(stringResource(R.string.library_page_show_in_graph)) {
        onDismiss()
        navigator.go(Route.Graph(pageId))
    }
    MenuAction(stringResource(R.string.library_page_properties)) {
        onDismiss()
        workspace.act { navigator.show(Sheet.Properties(pageId)) }
    }
    if (page.hasFile) {
        MenuAction(stringResource(R.string.library_page_history)) {
            onDismiss()
            navigator.go(Route.History(pageId))
        }
    }
    MenuGroup(stringResource(R.string.library_page_copy_export))
    MenuAction(stringResource(R.string.library_page_copy_link)) {
        onDismiss()
        workspace.copyLink(pageId)
    }
    MenuAction(stringResource(R.string.library_page_copy_markdown)) {
        onDismiss()
        workspace.copyMarkdown(pageId)
    }
    if (page.hasFile) {
        MenuAction(stringResource(R.string.library_page_export_markdown)) {
            onDismiss()
            navigator.show(Sheet.Export(pageId))
        }
    }
    if (isOpen) {
        MenuAction(stringResource(R.string.library_page_export_pdf)) {
            onDismiss()
            workspace.exportPdf(pageId)
        }
    }
    if (page.hasFile) {
        MenuAction(stringResource(R.string.library_page_save_as_template)) {
            onDismiss()
            workspace.saveAsTemplate(pageId)
        }
    }
    MenuDivider()
    MenuAction(
        label = stringResource(R.string.library_page_move_to_trash),
        destructive = true,
    ) {
        onDismiss()
        navigator.show(Sheet.Trash(listOf(pageId)))
    }
}

@Composable
private fun MenuAction(
    label: String,
    enabled: Boolean = true,
    destructive: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    DropdownMenuItem(
        text = {
            Text(
                text = label,
                color = when {
                    !enabled -> colors.muted
                    destructive -> colors.danger
                    else -> colors.ink
                },
            )
        },
        enabled = enabled,
        onClick = onClick,
    )
}

@Composable
private fun MenuDivider() {
    HorizontalDivider(modifier = Modifier.padding(vertical = 4.dp))
}

@Composable
private fun MenuGroup(title: String) {
    val colors = LocalBasaColors.current
    Text(
        text = title,
        style = MaterialTheme.typography.labelMedium,
        color = colors.secondary,
        modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
    )
}
