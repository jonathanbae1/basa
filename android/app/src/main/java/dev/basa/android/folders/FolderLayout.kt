package dev.basa.android.folders

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SegmentedControl
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.surfaceCard

internal enum class FolderSection(val id: String) {
    Pages("pages"),
    Tasks("tasks"),
    Connections("connections"),
}

internal sealed interface FolderCover {
    data object Automatic : FolderCover
    data class Drawn(val art: FolderArt) : FolderCover
    data object Hidden : FolderCover
}

/**
 * A folder's saved overview settings: section order and visibility, whether the icon shows, the cover choice,
 * whether the cover runs across the top, and whether branches are cards. Unknown entries from newer versions are kept.
 */
internal data class FolderLayout(
    val sections: List<Pair<FolderSection, Boolean>> = FolderSection.entries.map { it to true },
    val icon: Boolean = true,
    val cover: FolderCover = FolderCover.Automatic,
    val wide: Boolean = false,
    val cards: Boolean = false,
    val unknown: List<String> = emptyList(),
) {
    val defaultSections: List<Pair<FolderSection, Boolean>> = FolderSection.entries.map { it to true }

    fun visibleSections(): List<FolderSection> = sections.filter { it.second }.map { it.first }

    fun hiddenSections(): List<FolderSection> = sections.filter { !it.second }.map { it.first }

    fun isShown(section: FolderSection): Boolean = sections.firstOrNull { it.first == section }?.second ?: true

    fun setCover(cover: FolderCover): FolderLayout = copy(
        cover = cover,
        unknown = unknown.filter { !it.startsWith("cover_") },
    )

    fun show(section: FolderSection, shown: Boolean): FolderLayout = copy(
        sections = sections.map { if (it.first == section) section to shown else it },
    )

    fun showAll(shown: Boolean): FolderLayout = copy(sections = sections.map { it.first to shown })

    private fun neighbour(section: FolderSection, step: Int): Pair<Int, Int>? {
        val from = sections.indexOfFirst { it.first == section }
        if (from < 0) return null
        var to = from
        while (true) {
            to += step
            val entry = sections.getOrNull(to) ?: return null
            if (entry.second) return from to to
        }
    }

    fun canMove(section: FolderSection, step: Int): Boolean = neighbour(section, step) != null

    fun shift(section: FolderSection, step: Int): FolderLayout {
        val (from, to) = neighbour(section, step) ?: return this
        val list = sections.toMutableList()
        val moved = list[from]
        list[from] = list[to]
        list[to] = moved
        return copy(sections = list)
    }

    fun isDefault(): Boolean = this.copy(unknown = emptyList()) == FolderLayout()

    fun reset(): FolderLayout = FolderLayout(unknown = unknown.filter { !it.startsWith("cover_") })

    fun encode(): List<String> {
        val list = mutableListOf<String>()
        if (sections != defaultSections) {
            for ((section, shown) in sections) {
                list.add((if (shown) "" else "-") + section.id)
            }
        }
        if (!icon) list.add("-icon")
        when (val choice = cover) {
            FolderCover.Automatic -> Unit
            is FolderCover.Drawn -> list.add(choice.art.layoutEntry())
            FolderCover.Hidden -> list.add("cover_none")
        }
        if (wide) list.add("header_wide")
        if (cards) list.add("pages_cards")
        list.addAll(unknown)
        return list
    }
}

internal fun resolveFolder(raw: List<String>): FolderLayout {
    var icon = true
    var cover: FolderCover = FolderCover.Automatic
    var wide = false
    var cards = false
    val order = mutableListOf<Pair<FolderSection, Boolean>>()
    val unknown = mutableListOf<String>()
    for (entry in raw) {
        val shown = !entry.startsWith("-")
        val id = if (shown) entry else entry.drop(1)
        val section = FolderSection.entries.firstOrNull { it.id == id }
        if (section != null) {
            if (order.none { it.first == section }) order.add(section to shown)
            continue
        }
        when {
            id == "icon" -> icon = shown
            id == "cover_none" -> cover = FolderCover.Hidden
            id == "header_wide" -> wide = true
            id == "pages_cards" -> cards = true
            else -> {
                val art = FolderArt.parseLayoutEntry(id)
                if (art != null) cover = FolderCover.Drawn(art) else unknown.add(entry)
            }
        }
    }
    for (section in FolderSection.entries) {
        if (order.none { it.first == section }) order.add(section to true)
    }
    return FolderLayout(order, icon, cover, wide, cards, unknown)
}

@Composable
internal fun folderSectionLabel(section: FolderSection): String = stringResource(
    when (section) {
        FolderSection.Pages -> R.string.home_folder_pages
        FolderSection.Tasks -> R.string.home_folder_tasks
        FolderSection.Connections -> R.string.home_folder_connections
    },
)

@Composable
internal fun FolderLayoutSheet(
    navigator: Navigator,
    folderId: String,
    before: List<String>,
    layout: FolderLayout,
    error: String?,
    conflictMessage: String?,
    saving: Boolean,
    pictureValue: String?,
    pictureAvailable: Boolean,
    pictureStatus: CoverStatus,
    downloadingPicture: Boolean,
    onDownloadPicture: () -> Unit,
    onChooseImage: () -> Unit,
    onAdjustPicture: () -> Unit,
    onRemovePicture: () -> Unit,
    onSave: (List<String>) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    var draft by remember(before, layout) { mutableStateOf(layout) }
    val modified = draft.encode() != before
    val pictureUnlocked = !modified && !saving
    HoldArrival(navigator, dirty = modified || saving)

    BasaSheet(onClose = onDismiss, locked = saving) { close ->
        SheetHeader(
            title = stringResource(R.string.home_folder_customize_title),
            closeLabel = stringResource(R.string.home_folder_cancel),
            onClose = close,
            closeEnabled = !saving,
            confirm = stringResource(if (saving) R.string.home_folder_picture_saving else R.string.home_folder_save),
            confirmEnabled = error == null && modified && !saving,
            onConfirm = { onSave(draft.encode()) },
        )
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = Space.screen, end = Space.screen, bottom = Space.end),
            verticalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            if (error != null) {
                Text(error, color = colors.danger, style = MaterialTheme.typography.bodyMedium)
            } else {
                Text(
                    text = stringResource(R.string.home_folder_summary),
                    color = colors.secondary,
                    style = MaterialTheme.typography.bodyMedium,
                )
                conflictMessage?.let {
                    Text(it, color = colors.danger, style = MaterialTheme.typography.bodySmall)
                }
                if (!draft.isDefault()) {
                    TextButton(onClick = { draft = draft.reset() }, enabled = !saving, contentPadding = PaddingValues(0.dp)) {
                        Text(stringResource(R.string.home_folder_reset))
                    }
                }
                LayoutSections(draft, enabled = !saving, onChange = { draft = it })
                LayoutChoiceRow(
                    label = stringResource(R.string.home_folder_icon),
                    options = listOf(
                        stringResource(R.string.home_folder_show) to draft.icon,
                        stringResource(R.string.home_folder_hide) to !draft.icon,
                    ),
                    enabled = !saving,
                    onChoose = { index -> draft = draft.copy(icon = index == 0) },
                )
                LayoutChoiceRow(
                    label = stringResource(R.string.home_folder_pages),
                    options = listOf(
                        stringResource(R.string.home_folder_list) to !draft.cards,
                        stringResource(R.string.home_folder_cards) to draft.cards,
                    ),
                    enabled = !saving,
                    onChoose = { index -> draft = draft.copy(cards = index == 1) },
                )
                if (draft.cover != FolderCover.Hidden) {
                    LayoutChoiceRow(
                        label = stringResource(R.string.home_folder_cover),
                        options = listOf(
                            stringResource(R.string.home_folder_cover_beside) to !draft.wide,
                            stringResource(R.string.home_folder_cover_across) to draft.wide,
                        ),
                        enabled = !saving,
                        onChoose = { index -> draft = draft.copy(wide = index == 1) },
                    )
                }
                DrawnCoverPicker(
                    folderId = folderId,
                    current = draft.cover,
                    onChoose = { draft = draft.setCover(it) },
                )
                PictureControls(
                    pictureValue = pictureValue,
                    pictureAvailable = pictureAvailable,
                    pictureStatus = pictureStatus,
                    downloadingPicture = downloadingPicture,
                    currentCover = draft.cover,
                    modified = modified,
                    enabled = pictureUnlocked,
                    onChooseImage = onChooseImage,
                    onAdjustPicture = onAdjustPicture,
                    onRemovePicture = onRemovePicture,
                    onDownloadPicture = onDownloadPicture,
                    onUsePagePicture = { draft = draft.setCover(FolderCover.Automatic) },
                )
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun LayoutSections(layout: FolderLayout, enabled: Boolean, onChange: (FolderLayout) -> Unit) {
    val colors = LocalBasaColors.current
    val visible = layout.sections.filter { it.second }
    val hidden = layout.hiddenSections()
    // The buttons' glyphs, not their touch targets, sit at the card's padding.
    val cardPadding = PaddingValues(start = Space.card, end = Space.card - (48.dp - 24.dp) / 2)
    Column(Modifier.fillMaxWidth().surfaceCard().padding(cardPadding)) {
        for ((index, entry) in visible.withIndex()) {
            val section = entry.first
            if (index > 0) FolderDivider()
            val label = folderSectionLabel(section)
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = label,
                    modifier = Modifier.weight(1f),
                    color = colors.ink,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                IconButton(
                    onClick = { onChange(layout.shift(section, -1)) },
                    enabled = enabled && layout.canMove(section, -1),
                    modifier = Modifier.size(48.dp),
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.library_ic_expand_more),
                        contentDescription = stringResource(R.string.home_folder_section_move_up, label),
                        modifier = Modifier.rotate(180f),
                    )
                }
                IconButton(
                    onClick = { onChange(layout.shift(section, 1)) },
                    enabled = enabled && layout.canMove(section, 1),
                    modifier = Modifier.size(48.dp),
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.library_ic_expand_more),
                        contentDescription = stringResource(R.string.home_folder_section_move_down, label),
                    )
                }
                IconButton(
                    onClick = { onChange(layout.show(section, false)) },
                    enabled = enabled,
                    modifier = Modifier.size(48.dp),
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_visibility_off),
                        contentDescription = stringResource(R.string.home_folder_section_hide, label),
                    )
                }
            }
        }
    }
    if (hidden.isNotEmpty()) {
        Text(
            text = stringResource(R.string.home_folder_add),
            color = colors.secondary,
            style = MaterialTheme.typography.bodyMedium,
        )
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.group)) {
            for (section in hidden) {
                val label = folderSectionLabel(section)
                TextButton(
                    onClick = { onChange(layout.show(section, true)) },
                    enabled = enabled,
                    contentPadding = PaddingValues(0.dp),
                ) {
                    Text(stringResource(R.string.home_folder_section_add, label))
                }
            }
        }
    }
}

@Composable
private fun LayoutChoiceRow(
    label: String,
    options: List<Pair<String, Boolean>>,
    enabled: Boolean,
    onChoose: (Int) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
        Text(
            text = label,
            color = LocalBasaColors.current.ink,
            style = MaterialTheme.typography.bodyLarge,
        )
        SegmentedControl(
            options = options.map { it.first },
            selected = options.indexOfFirst { it.second },
            modifier = Modifier.alpha(if (enabled) 1f else 0.45f),
        ) { if (enabled) onChoose(it) }
    }
}

@Composable
private fun PictureControls(
    pictureValue: String?,
    pictureAvailable: Boolean,
    pictureStatus: CoverStatus,
    downloadingPicture: Boolean,
    currentCover: FolderCover,
    modified: Boolean,
    enabled: Boolean,
    onChooseImage: () -> Unit,
    onAdjustPicture: () -> Unit,
    onRemovePicture: () -> Unit,
    onDownloadPicture: () -> Unit,
    onUsePagePicture: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
        Text(
            text = stringResource(R.string.home_folder_cover_description),
            color = colors.secondary,
            style = MaterialTheme.typography.bodySmall,
        )
        if (pictureValue != null) {
            val statusText = when (pictureStatus) {
                CoverStatus.Gradient -> stringResource(R.string.home_folder_cover_gradient)
                CoverStatus.Missing -> stringResource(R.string.home_folder_cover_missing)
                CoverStatus.Unreadable -> stringResource(R.string.home_folder_cover_unreadable)
                else -> null
            }
            if (statusText != null) {
                Text(statusText, color = colors.secondary, style = MaterialTheme.typography.bodySmall)
            }
        }
        if (modified) {
            Text(
                text = stringResource(R.string.home_folder_picture_requires_saved_layout),
                color = colors.secondary,
                style = MaterialTheme.typography.bodySmall,
            )
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(Space.group)) {
            TextButton(onClick = onChooseImage, enabled = enabled, contentPadding = PaddingValues(0.dp)) {
                Text(stringResource(R.string.home_folder_cover_choose_image))
            }
            if (pictureAvailable) {
                TextButton(onClick = onAdjustPicture, enabled = enabled, contentPadding = PaddingValues(0.dp)) {
                    Text(stringResource(R.string.home_folder_cover_adjust))
                }
            }
            if (pictureValue != null && currentCover != FolderCover.Automatic) {
                TextButton(onClick = onUsePagePicture, enabled = !modified, contentPadding = PaddingValues(0.dp)) {
                    Text(stringResource(R.string.home_folder_cover_use_page))
                }
            }
            if (pictureValue != null && pictureStatus == CoverStatus.Missing) {
                TextButton(
                    onClick = onDownloadPicture,
                    enabled = !downloadingPicture && enabled,
                    contentPadding = PaddingValues(0.dp),
                ) {
                    Text(
                        stringResource(
                            if (downloadingPicture) R.string.home_folder_cover_downloading else R.string.home_folder_cover_download,
                        ),
                    )
                }
            }
            if (pictureValue != null) {
                TextButton(
                    onClick = onRemovePicture,
                    enabled = enabled,
                    colors = ButtonDefaults.textButtonColors(contentColor = colors.danger),
                    contentPadding = PaddingValues(0.dp),
                ) {
                    Text(stringResource(R.string.home_folder_cover_remove_picture))
                }
            }
        }
    }
}
