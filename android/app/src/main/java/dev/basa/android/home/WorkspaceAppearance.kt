package dev.basa.android.home

import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SheetValue
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.library.IconPicker
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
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

@OptIn(ExperimentalMaterial3Api::class)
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
    val sheetState = rememberModalBottomSheetState(
        skipPartiallyExpanded = true,
        confirmValueChange = { it != SheetValue.Hidden || !saving },
    )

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

    ModalBottomSheet(
        onDismissRequest = { if (!saving && navigator.canDismissSheet) navigator.dismiss() },
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = stringResource(R.string.home_appearance_title),
                    modifier = Modifier.weight(1f),
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.ink,
                )
                TextButton(onClick = { if (!saving && navigator.canDismissSheet) navigator.dismiss() }, enabled = !saving) {
                    Text(stringResource(R.string.home_cancel))
                }
                TextButton(onClick = { save() }, enabled = !saving && changed && settingsFailure == null) {
                    Text(stringResource(R.string.home_save), fontWeight = FontWeight.SemiBold)
                }
            }
            if (settingsFailure != null) {
                Text(settingsFailure, color = colors.danger, style = MaterialTheme.typography.bodyMedium)
            }
            OutlinedTextField(
                value = name,
                onValueChange = { name = it },
                label = { Text(stringResource(R.string.home_appearance_name)) },
                placeholder = { Text(stringResource(R.string.home_appearance_name_hint)) },
                singleLine = true,
                enabled = !saving && settingsFailure == null,
                modifier = Modifier.fillMaxWidth(),
            )
            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(
                    text = stringResource(R.string.home_appearance_icon),
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.ink,
                )
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(min = 52.dp)
                        .surfaceCard(12.dp)
                        .clickable(enabled = !saving && settingsFailure == null) { choosingIcon = true }
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Text(
                        text = if (!icon.isNullOrEmpty()) icon ?: "" else stringResource(R.string.home_appearance_icon_default),
                        style = MaterialTheme.typography.titleMedium,
                        color = if (!icon.isNullOrEmpty()) colors.ink else colors.secondary,
                    )
                    Spacer(Modifier.weight(1f))
                    Text(
                        text = stringResource(R.string.home_appearance_icon),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.muted,
                    )
                }
            }
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    text = stringResource(R.string.home_appearance_color),
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.ink,
                )
                val chosenColor = color ?: "automatic"
                for (row in accentChoices.chunked(5)) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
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
                                        .size(36.dp)
                                        .clip(CircleShape)
                                        .background(tint)
                                        .border(
                                            width = if (selected) 2.dp else 1.dp,
                                            color = if (selected) colors.ink else colors.line,
                                            shape = CircleShape,
                                        ),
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
            TextButton(onClick = { save() }, enabled = !saving && changed && settingsFailure == null, modifier = Modifier.fillMaxWidth()) {
                Text(stringResource(R.string.home_save), fontWeight = FontWeight.SemiBold)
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
