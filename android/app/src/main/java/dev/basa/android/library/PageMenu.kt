package dev.basa.android.library

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.shell.Sheet
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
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
        MenuAction(stringResource(R.string.library_page_ask_assistant), R.drawable.foundation_ic_assistant) {
            onDismiss()
            workspace.askAssistant(pageId)
        }
    }
    MenuAction(
        label = stringResource(if (favorite) R.string.library_page_unpin else R.string.library_page_pin),
        icon = if (favorite) R.drawable.library_ic_star_off else R.drawable.library_ic_star,
    ) {
        onDismiss()
        workspace.pin(listOf(pageId), !favorite)
    }
    MenuDivider()
    MenuAction(stringResource(R.string.library_page_rename), R.drawable.library_ic_pencil) {
        onDismiss()
        navigator.show(Sheet.Rename(pageId))
    }
    MenuAction(stringResource(R.string.library_page_change_icon), R.drawable.library_ic_smile) {
        onDismiss()
        navigator.show(Sheet.Icon(pageId))
    }
    MenuAction(stringResource(R.string.library_cover_title), R.drawable.library_ic_image) {
        onDismiss()
        navigator.show(Sheet.Cover(pageId))
    }
    MenuAction(stringResource(R.string.library_page_duplicate), R.drawable.library_ic_copy) {
        onDismiss()
        workspace.duplicate(pageId)
    }
    MenuAction(stringResource(R.string.library_page_move), R.drawable.library_ic_folder_input) {
        onDismiss()
        navigator.show(Sheet.Move(listOf(pageId)))
    }
    if (inDrawer) {
        MenuAction(stringResource(R.string.library_page_move_up), R.drawable.library_ic_arrow_up, enabled = canMoveUp) {
            onDismiss()
            workspace.shift(pageId, -1)
        }
        MenuAction(stringResource(R.string.library_page_move_down), R.drawable.library_ic_arrow_down, enabled = canMoveDown) {
            onDismiss()
            workspace.shift(pageId, 1)
        }
    }
    MenuDivider()
    MenuAction(stringResource(R.string.library_page_new_subpage), R.drawable.foundation_ic_new_page) {
        onDismiss()
        workspace.newPage(pageId)
    }
    MenuGroup(stringResource(R.string.library_page_add_inside))
    MenuAction(stringResource(R.string.library_page_from_template), R.drawable.foundation_ic_templates) {
        onDismiss()
        navigator.show(Sheet.NewFromTemplate(pageId))
    }
    MenuAction(stringResource(R.string.library_page_database), R.drawable.foundation_ic_database) {
        onDismiss()
        workspace.newDatabase(pageId)
    }
    MenuAction(stringResource(R.string.library_page_folder_ellipsis), R.drawable.library_ic_folder_plus) {
        onDismiss()
        navigator.show(Sheet.NewFolder(pageId))
    }
    if (page.isFolder || page.kind == FfiPageKind.PAGE) {
        MenuGroup(stringResource(R.string.library_page_folder_menu))
        if (page.isFolder) {
            MenuAction(
                label = stringResource(R.string.library_page_show_only_folder),
                icon = R.drawable.library_ic_crosshair,
                enabled = workspace.focusedFolder != pageId,
            ) {
                onDismiss()
                workspace.focus(pageId)
            }
            MenuAction(stringResource(R.string.library_page_turn_into_page), R.drawable.foundation_ic_doc) {
                onDismiss()
                workspace.setFolder(pageId, false)
            }
        } else {
            MenuAction(stringResource(R.string.library_page_turn_into_folder), R.drawable.foundation_ic_folder) {
                onDismiss()
                workspace.setFolder(pageId, true)
            }
        }
    }
    MenuDivider()
    MenuAction(stringResource(R.string.library_page_backlinks), R.drawable.library_ic_link) {
        onDismiss()
        navigator.show(Sheet.Backlinks(pageId))
    }
    MenuAction(stringResource(R.string.library_page_show_in_graph), R.drawable.foundation_ic_graph) {
        onDismiss()
        navigator.go(Route.Graph(pageId))
    }
    MenuAction(stringResource(R.string.library_page_properties), R.drawable.library_ic_list) {
        onDismiss()
        workspace.act { navigator.show(Sheet.Properties(pageId)) }
    }
    if (page.hasFile) {
        MenuAction(stringResource(R.string.library_page_history), R.drawable.library_ic_history) {
            onDismiss()
            navigator.go(Route.History(pageId))
        }
    }
    MenuGroup(stringResource(R.string.library_page_copy_export))
    MenuAction(stringResource(R.string.library_page_copy_link), R.drawable.library_ic_link) {
        onDismiss()
        workspace.copyLink(pageId)
    }
    MenuAction(stringResource(R.string.library_page_copy_markdown), R.drawable.library_ic_clipboard) {
        onDismiss()
        workspace.copyMarkdown(pageId)
    }
    if (page.hasFile) {
        MenuAction(stringResource(R.string.library_page_export_markdown), R.drawable.library_ic_file_down) {
            onDismiss()
            navigator.show(Sheet.Export(pageId))
        }
    }
    if (isOpen) {
        MenuAction(stringResource(R.string.library_page_export_pdf), R.drawable.library_ic_file_pdf) {
            onDismiss()
            workspace.exportPdf(pageId)
        }
    }
    if (page.hasFile) {
        MenuAction(stringResource(R.string.library_page_save_as_template), R.drawable.library_ic_copy_plus) {
            onDismiss()
            workspace.saveAsTemplate(pageId)
        }
    }
    MenuDivider()
    MenuAction(
        label = stringResource(R.string.library_page_move_to_trash),
        icon = R.drawable.foundation_ic_trash,
        destructive = true,
    ) {
        onDismiss()
        navigator.show(Sheet.Trash(listOf(pageId)))
    }
}

@Composable
private fun MenuAction(
    label: String,
    @DrawableRes icon: Int,
    enabled: Boolean = true,
    destructive: Boolean = false,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val tint = when {
        !enabled -> colors.muted
        destructive -> colors.danger
        else -> colors.ink
    }
    DropdownMenuItem(
        text = { Text(text = label, color = tint) },
        leadingIcon = {
            Icon(ImageVector.vectorResource(icon), contentDescription = null, tint = tint, modifier = Modifier.size(20.dp))
        },
        enabled = enabled,
        onClick = onClick,
    )
}

@Composable
private fun MenuDivider() {
    HorizontalDivider(modifier = Modifier.padding(vertical = Space.heading))
}

@Composable
private fun MenuGroup(title: String) {
    val colors = LocalBasaColors.current
    Text(
        text = title,
        style = MaterialTheme.typography.labelMedium,
        color = colors.secondary,
        modifier = Modifier.padding(horizontal = Space.inline, vertical = Space.heading),
    )
}
