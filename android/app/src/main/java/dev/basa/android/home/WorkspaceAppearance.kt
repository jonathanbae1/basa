package dev.basa.android.home

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.library.IconPicker
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.Space
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.surfaceCard
import dev.basa.android.ui.workspaceAccent
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiWorkspaceSettings

private data class AccentChoice(val id: String, val label: Int, val preview: String)

private val accentChoices = listOf(
    AccentChoice("automatic", R.string.home_appearance_automatic, "automatic"),
    AccentChoice("sage", R.string.home_appearance_color_sage, "sage"),
    AccentChoice("ember", R.string.home_appearance_color_ember, "ember"),
    AccentChoice("ocean", R.string.home_appearance_color_ocean, "ocean"),
    AccentChoice("aqua", R.string.home_appearance_color_aqua, "aqua"),
    AccentChoice("violet", R.string.home_appearance_color_violet, "violet"),
    AccentChoice("forest", R.string.home_appearance_color_forest, "forest"),
    AccentChoice("rose", R.string.home_appearance_color_rose, "rose"),
    AccentChoice("amber", R.string.home_appearance_color_amber, "amber"),
    AccentChoice("graphite", R.string.home_appearance_color_graphite, "graphite"),
)

@Composable
fun WorkspaceAppearanceSheet(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val application = workspace.application
    val scope = rememberCoroutineScope()
    var base by remember { mutableStateOf(workspace.settings) }
    var name by remember { mutableStateOf(base.name ?: "") }
    var icon by remember { mutableStateOf(base.icon) }
    var color by remember { mutableStateOf(base.color) }
    var choosingIcon by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    val settingsFailure = workspace.settingsFailure

    fun edited(currentBase: FfiWorkspaceSettings): FfiWorkspaceSettings {
        var next = currentBase
        val title = name.trim()
        if (title.isNotEmpty() && title != currentBase.name) next = next.copy(name = title)
        if (icon != currentBase.icon) next = next.copy(icon = icon)
        if (color != currentBase.color) next = next.copy(color = color)
        return next
    }
    fun reload() {
        base = workspace.settings
        name = base.name ?: ""
        icon = base.icon
        color = base.color
        choosingIcon = false
    }
    val next = edited(base)
    val changed = next != base
    val dirty = saving || changed

    fun save() {
        if (saving || settingsFailure != null) return
        val currentBase = base
        val target = edited(currentBase)
        if (target == currentBase) return
        saving = true
        scope.launch {
            try {
                workspace.storeSettings(currentBase, target)
                application.emitFeedback(Feedback.Success)
                navigator.dismiss()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                application.emitFeedback(Feedback.Error)
                failure = workspace.message(error)
                if (workspace.settings != currentBase) reload()
            } finally {
                saving = false
            }
        }
    }

    HoldArrival(navigator, dirty = dirty)

    BasaSheet(onClose = { navigator.dismiss() }, locked = saving, unsaved = changed) { close ->
        SheetHeader(
            title = stringResource(R.string.home_appearance_title),
            closeLabel = stringResource(R.string.home_cancel),
            onClose = close,
            closeEnabled = !saving,
            confirm = stringResource(R.string.home_save),
            confirmEnabled = !saving && changed && settingsFailure == null,
            onConfirm = { save() },
        )
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Space.screen)
                .padding(bottom = Space.end),
        ) {
            if (settingsFailure != null) {
                Text(settingsFailure, Modifier.padding(top = Space.heading), color = colors.danger, style = MaterialTheme.typography.bodyMedium)
            }
            val nameLabel = stringResource(R.string.home_appearance_name)
            SheetHeading(nameLabel, top = Space.heading)
            BasaTextField(
                value = name,
                onValueChange = { name = it },
                placeholder = { Text(stringResource(R.string.home_appearance_name_hint)) },
                singleLine = true,
                enabled = !saving && settingsFailure == null,
                modifier = Modifier.fillMaxWidth().semantics { contentDescription = nameLabel },
            )
            SheetHeading(stringResource(R.string.home_appearance_icon))
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 52.dp)
                    .surfaceCard()
                    .clip(RoundedCornerShape(18.dp))
                    .clickable(enabled = !saving && settingsFailure == null, role = Role.Button) { choosingIcon = true }
                    .padding(horizontal = Space.card, vertical = Space.row),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.inline),
            ) {
                Text(
                    text = stringResource(R.string.home_appearance_icon),
                    modifier = Modifier.weight(1f),
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                )
                Text(
                    text = if (!icon.isNullOrEmpty()) icon ?: "" else stringResource(R.string.home_appearance_icon_default),
                    style = MaterialTheme.typography.bodyLarge,
                    color = if (!icon.isNullOrEmpty()) colors.ink else colors.secondary,
                )
            }
            SheetHeading(stringResource(R.string.home_appearance_color))
            // A swatch cell already holds 8 dp around its circle, which makes up the rest of the card's padding.
            Column(modifier = Modifier.fillMaxWidth().surfaceCard().padding(Space.heading)) {
                val chosenColor = color ?: "automatic"
                for (row in accentChoices.chunked(5)) {
                    Row(modifier = Modifier.fillMaxWidth()) {
                        for (choice in row) {
                            val selected = chosenColor == choice.id
                            val label = stringResource(choice.label)
                            val tint = if (choice.preview == "automatic") colors.secondary else workspaceAccent(choice.preview)
                            Box(
                                modifier = Modifier
                                    .weight(1f)
                                    .heightIn(min = 52.dp)
                                    .semantics {
                                        contentDescription = label
                                        this.selected = selected
                                    }
                                    .clickable(enabled = !saving && settingsFailure == null, role = Role.RadioButton) {
                                        color = if (choice.id == "automatic") "automatic" else choice.id
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(32.dp)
                                        .clip(CircleShape)
                                        .background(tint),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    if (selected) {
                                        Icon(
                                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                                            contentDescription = null,
                                            tint = colors.canvas,
                                            modifier = Modifier.size(18.dp),
                                        )
                                    }
                                }
                            }
                        }
                        val fill = 5 - row.size
                        repeat(fill) { Spacer(Modifier.weight(1f)) }
                    }
                }
            }
        }
    }

    if (choosingIcon) {
        IconPicker(
            current = icon?.takeIf { it.isNotEmpty() },
            onChoose = { picked ->
                icon = picked ?: ""
                choosingIcon = false
            },
            onDismiss = { choosingIcon = false },
        )
    }

    val failureMessage = failure
    if (failureMessage != null) {
        AlertDialog(
            onDismissRequest = { failure = null },
            confirmButton = { TextButton(onClick = { failure = null }) { Text(stringResource(R.string.home_ok)) } },
            title = { Text(stringResource(R.string.home_appearance_failed_title)) },
            text = { Text(failureMessage) },
        )
    }
}
