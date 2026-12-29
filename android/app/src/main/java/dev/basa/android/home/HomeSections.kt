package dev.basa.android.home

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.BasaSwitch
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.surfaceCard
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiWorkspaceSettings

internal var homePreviewLayout by mutableStateOf<HomeLayout?>(null)

@Composable
fun HomeSections(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val application = workspace.application
    val scope = rememberCoroutineScope()
    var base by remember { mutableStateOf(workspace.settings) }
    var draft by remember { mutableStateOf(resolveHome(base.home)) }
    var preview by remember { mutableStateOf<HomeTemplate?>(null) }
    var saving by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var expandedOptions by remember { mutableStateOf<HomeSection?>(null) }
    val settingsFailure = workspace.settingsFailure

    fun encoded(): List<String> = draft.encode()
    fun edited(currentBase: FfiWorkspaceSettings): FfiWorkspaceSettings {
        val encoded = draft.encode()
        return if (encoded != currentBase.home) currentBase.copy(home = encoded) else currentBase
    }
    val next = edited(base)
    val changed = next != base
    val invalid = !draft.valid()
    val dirty = saving || changed
    val previewLayout = preview?.let { draft.using(it) }
    SideEffect { homePreviewLayout = previewLayout ?: draft }
    DisposableEffect(Unit) {
        onDispose { homePreviewLayout = null }
    }

    fun reload() {
        base = workspace.settings
        draft = resolveHome(base.home)
        preview = null
        expandedOptions = null
    }

    fun save() {
        if (saving || settingsFailure != null || invalid) return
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

    val configuration = LocalConfiguration.current
    val fontScale = LocalDensity.current.fontScale
    val fold = when {
        fontScale >= 1.6f -> 1.45f
        fontScale >= 1.3f -> 1.2f
        else -> 1f
    }
    val twoColumns = configuration.screenWidthDp.dp >= 680.dp * fold
    val threeColumns = configuration.screenWidthDp.dp >= 870.dp * fold
    fun placeOf(section: HomeSection): HomePlace {
        val place = draft.options(section).place
        return when {
            !twoColumns -> HomePlace.FULL
            place == HomePlace.MIDDLE && !threeColumns -> HomePlace.FULL
            else -> place
        }
    }

    fun move(section: HomeSection, later: Boolean) {
        val target = draft.neighbour(section, later, ::placeOf) ?: return
        draft = draft.moved(section, target)
    }

    BasaSheet(onClose = { navigator.dismiss() }, locked = saving, unsaved = changed) { close ->
        SheetHeader(
            title = stringResource(R.string.home_customize_title),
            closeLabel = stringResource(R.string.home_cancel),
            onClose = close,
            closeEnabled = !saving,
            confirm = stringResource(R.string.home_save),
            confirmEnabled = !saving && changed && !invalid && settingsFailure == null,
            onConfirm = { save() },
        )
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Space.screen)
                .padding(bottom = Space.end),
        ) {
            Text(
                text = stringResource(R.string.home_customize_summary),
                modifier = Modifier.padding(top = Space.heading),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
            )
            Text(
                text = stringResource(R.string.home_customize_edit_hint),
                modifier = Modifier.padding(top = Space.heading),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
            if (settingsFailure != null) {
                Text(settingsFailure, Modifier.padding(top = Space.heading), color = colors.danger, style = MaterialTheme.typography.bodyMedium)
            }
            if (invalid) {
                Text(
                    stringResource(R.string.home_customize_invalid),
                    Modifier.padding(top = Space.heading),
                    color = colors.danger,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }

            SheetHeading(stringResource(R.string.home_customize_templates))
            val selectedTemplate = preview ?: draft.template
            Column(modifier = Modifier.fillMaxWidth().surfaceCard().clip(RoundedCornerShape(18.dp))) {
                for ((index, template) in HomeTemplate.values().withIndex()) {
                    if (index > 0) {
                        HorizontalDivider(modifier = Modifier.padding(start = Space.card), thickness = 0.5.dp, color = colors.line)
                    }
                    TemplateRow(
                        template = template,
                        selected = selectedTemplate == template,
                        enabled = !saving && settingsFailure == null,
                    ) { preview = template }
                }
            }
            if (preview != null && previewLayout != null) {
                val previewTemplate = preview ?: return@Column
                Column(
                    modifier = Modifier.fillMaxWidth().padding(top = Space.group).surfaceCard().padding(Space.card),
                    verticalArrangement = Arrangement.spacedBy(Space.heading),
                ) {
                    Text(
                        text = templateTitle(previewTemplate),
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.ink,
                    )
                    val visible = previewLayout.entries.filter { it.shown }
                    val visibleTitles = visible.map { sectionTitle(it.section) }
                    if (visibleTitles.isEmpty()) {
                        Text(stringResource(R.string.home_customize_all_hidden), style = MaterialTheme.typography.bodySmall, color = colors.secondary)
                    } else {
                        Text(
                            visibleTitles.joinToString(" · "),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                        )
                    }
                    Text(
                        text = stringResource(R.string.home_customize_preview_note),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                    )
                    Row(
                        modifier = Modifier.padding(top = Space.heading),
                        horizontalArrangement = Arrangement.spacedBy(Space.section),
                    ) {
                        TextLink(stringResource(R.string.home_customize_preview_cancel), enabled = !saving) { preview = null }
                        TextLink(stringResource(R.string.home_customize_preview_apply), enabled = !saving) {
                            draft = draft.using(previewTemplate)
                            preview = null
                            expandedOptions = null
                        }
                    }
                }
            }

            val visibleEntries = draft.entries.filter { it.shown }
            val hiddenEntries = draft.entries.filter { !it.shown }
            Text(
                text = stringResource(R.string.home_customize_hint),
                modifier = Modifier.padding(top = Space.section, bottom = Space.heading),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
            if (visibleEntries.isNotEmpty()) {
                Column(modifier = Modifier.fillMaxWidth().surfaceCard()) {
                    for ((index, entry) in visibleEntries.withIndex()) {
                        val section = entry.section
                        val title = sectionTitle(section)
                        val canUp = draft.neighbour(section, false, ::placeOf) != null
                        val canDown = draft.neighbour(section, true, ::placeOf) != null
                        val options = draft.options(section)
                        val hasOptions = section.limits.isNotEmpty() || section.isChart || section.hasMetric
                        val dragLabel = stringResource(R.string.home_customize_drag_section, title)
                        val hideLabel = stringResource(R.string.home_customize_hide_section, title)
                        if (index > 0) {
                            HorizontalDivider(modifier = Modifier.padding(start = SectionTextStart), thickness = 0.5.dp, color = colors.line)
                        }
                        Column(
                            modifier = Modifier.fillMaxWidth().padding(start = Space.line, end = Space.card, top = Space.row, bottom = Space.row),
                        ) {
                            Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                                Box(
                                    modifier = Modifier
                                        .size(48.dp)
                                        .semantics { contentDescription = dragLabel }
                                        .pointerInput(section) {
                                            var total = 0f
                                            val step = 44.dp.toPx()
                                            detectDragGestures(
                                                onDragStart = { total = 0f },
                                                onDragCancel = { total = 0f },
                                                onDragEnd = { total = 0f },
                                                onDrag = { change, dragAmount ->
                                                    change.consume()
                                                    total += dragAmount.y
                                                    while (total > step) {
                                                        move(section, true)
                                                        total -= step
                                                    }
                                                    while (total < -step) {
                                                        move(section, false)
                                                        total += step
                                                    }
                                                },
                                            )
                                        },
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_drag),
                                        contentDescription = null,
                                        tint = colors.secondary,
                                        modifier = Modifier.size(20.dp),
                                    )
                                }
                                Column(
                                    modifier = Modifier.weight(1f).padding(end = Space.inline),
                                    verticalArrangement = Arrangement.spacedBy(Space.line),
                                ) {
                                    Text(
                                        text = title,
                                        style = MaterialTheme.typography.bodyLarge,
                                        color = colors.ink,
                                        maxLines = 2,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        text = stringResource(sectionSummary(section)),
                                        style = MaterialTheme.typography.bodySmall,
                                        color = colors.secondary,
                                    )
                                    if (hasOptions) {
                                        TextLink(
                                            stringResource(R.string.home_customize_configure, title),
                                            Modifier.padding(top = Space.heading),
                                            enabled = !saving,
                                        ) { expandedOptions = if (expandedOptions == section) null else section }
                                    }
                                }
                                IconButton(onClick = { move(section, false) }, enabled = canUp && !saving, modifier = Modifier.size(44.dp)) {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                                        contentDescription = stringResource(R.string.home_customize_move_up, title),
                                        tint = if (canUp) colors.ink else colors.muted,
                                        modifier = Modifier.size(18.dp).rotate(90f),
                                    )
                                }
                                IconButton(onClick = { move(section, true) }, enabled = canDown && !saving, modifier = Modifier.size(44.dp)) {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                                        contentDescription = stringResource(R.string.home_customize_move_down, title),
                                        tint = if (canDown) colors.ink else colors.muted,
                                        modifier = Modifier.size(18.dp).rotate(-90f),
                                    )
                                }
                                BasaSwitch(
                                    checked = true,
                                    onCheckedChange = { if (!saving) draft = draft.withShown(section, false) },
                                    enabled = !saving && settingsFailure == null,
                                    modifier = Modifier.semantics { contentDescription = hideLabel },
                                )
                            }
                            if (hasOptions && expandedOptions == section) {
                                Box(modifier = Modifier.padding(start = SectionTextStart - Space.line, top = Space.row)) {
                                    OptionsEditor(
                                        section = section,
                                        options = options,
                                        enabled = !saving && settingsFailure == null,
                                    ) { nextOptions ->
                                        if (nextOptions != options) draft = draft.configured(section, nextOptions)
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if (hiddenEntries.isNotEmpty()) {
                SheetHeading(stringResource(R.string.home_customize_add))
                Row(
                    modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(Space.heading),
                ) {
                    for (entry in hiddenEntries) {
                        val title = sectionTitle(entry.section)
                        SelectableChip(
                            label = title,
                            selected = false,
                            enabled = !saving && settingsFailure == null,
                            onClick = {
                                draft = draft.withShown(entry.section, true)
                            },
                            contentDescription = stringResource(R.string.home_customize_add_section, title),
                        )
                    }
                }
            }

            val canReset = !saving && settingsFailure == null
            Text(
                text = stringResource(R.string.home_customize_reset),
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(top = Space.section)
                    .surfaceCard()
                    .clip(RoundedCornerShape(18.dp))
                    .clickable(enabled = canReset, role = Role.Button) {
                        draft = draft.reset()
                        preview = null
                        expandedOptions = null
                    }
                    .padding(Space.card),
                style = MaterialTheme.typography.bodyLarge,
                color = if (canReset) MaterialTheme.colorScheme.primary else colors.muted,
            )
        }
    }

    val failureMessage = failure
    if (failureMessage != null) {
        AlertDialog(
            onDismissRequest = { failure = null },
            confirmButton = {
                TextButton(onClick = { failure = null }) { Text(stringResource(R.string.home_ok)) }
            },
            title = { Text(stringResource(R.string.home_customize_failed_title)) },
            text = { Text(failureMessage) },
        )
    }
}

/** Where a section row's title starts in its card: after the drag handle. */
private val SectionTextStart = Space.line + 48.dp

/** The heading of a group on a sheet. */
@Composable
internal fun SheetHeading(title: String, top: Dp = Space.section) {
    Text(
        text = title,
        modifier = Modifier.padding(top = top, bottom = Space.heading).semantics { heading() },
        style = MaterialTheme.typography.titleMedium,
        fontWeight = FontWeight.SemiBold,
        color = LocalBasaColors.current.ink,
    )
}

@Composable
private fun TemplateRow(
    template: HomeTemplate,
    selected: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .selectable(selected = selected, enabled = enabled, role = Role.RadioButton, onClick = onClick)
            .padding(horizontal = Space.card, vertical = Space.row),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
            Text(
                text = templateTitle(template),
                style = MaterialTheme.typography.bodyLarge,
                color = colors.ink,
            )
            Text(
                text = templateHint(template),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
            )
            Text(
                text = templateTradeoff(template),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
        }
        Box(Modifier.size(20.dp)) {
            if (selected) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.size(20.dp),
                )
            }
        }
    }
}

@Composable
private fun templateTitle(template: HomeTemplate): String = when (template) {
    HomeTemplate.NOTEBOOK -> stringResource(R.string.home_customize_template_notebook)
    HomeTemplate.DESK -> stringResource(R.string.home_customize_template_desk)
    HomeTemplate.HORIZON -> stringResource(R.string.home_customize_template_horizon)
}

@Composable
private fun templateHint(template: HomeTemplate): String = when (template) {
    HomeTemplate.NOTEBOOK -> stringResource(R.string.home_customize_template_notebook_hint)
    HomeTemplate.DESK -> stringResource(R.string.home_customize_template_desk_hint)
    HomeTemplate.HORIZON -> stringResource(R.string.home_customize_template_horizon_hint)
}

@Composable
private fun templateTradeoff(template: HomeTemplate): String = when (template) {
    HomeTemplate.NOTEBOOK -> stringResource(R.string.home_customize_template_notebook_tradeoff)
    HomeTemplate.DESK -> stringResource(R.string.home_customize_template_desk_tradeoff)
    HomeTemplate.HORIZON -> stringResource(R.string.home_customize_template_horizon_tradeoff)
}

@Composable
private fun sectionTitle(section: HomeSection): String = stringResource(
    when (section) {
        HomeSection.CONTINUE -> R.string.home_section_continue
        HomeSection.TODAY -> R.string.home_section_today
        HomeSection.WEEK -> R.string.home_section_week
        HomeSection.UPCOMING -> R.string.home_section_upcoming
        HomeSection.PINNED -> R.string.home_section_pinned
        HomeSection.TASKS -> R.string.home_section_tasks
        HomeSection.PAGES -> R.string.home_section_pages
        HomeSection.ACTIVITY -> R.string.home_section_activity
        HomeSection.ON_THIS_DAY -> R.string.home_section_on_this_day
        HomeSection.BALANCE -> R.string.home_section_balance
        HomeSection.DAILY -> R.string.home_section_daily
        HomeSection.BRIEF -> R.string.home_section_brief
        HomeSection.RHYTHM -> R.string.home_section_rhythm
        HomeSection.FOCUS -> R.string.home_section_focus
        HomeSection.OUTLOOK -> R.string.home_section_outlook
        HomeSection.BOARD -> R.string.home_section_board
    },
)

internal fun sectionSummary(section: HomeSection): Int = when (section) {
    HomeSection.CONTINUE -> R.string.home_section_continue_summary
    HomeSection.TODAY -> R.string.home_section_today_summary
    HomeSection.WEEK -> R.string.home_section_week_summary
    HomeSection.UPCOMING -> R.string.home_section_upcoming_summary
    HomeSection.PINNED -> R.string.home_section_pinned_summary
    HomeSection.TASKS -> R.string.home_section_tasks_summary
    HomeSection.PAGES -> R.string.home_section_pages_summary
    HomeSection.ACTIVITY -> R.string.home_section_activity_summary
    HomeSection.ON_THIS_DAY -> R.string.home_section_on_this_day_summary
    HomeSection.BALANCE -> R.string.home_section_balance_summary
    HomeSection.DAILY -> R.string.home_section_daily_summary
    HomeSection.BRIEF -> R.string.home_section_brief_summary
    HomeSection.RHYTHM -> R.string.home_section_rhythm_summary
    HomeSection.FOCUS -> R.string.home_section_focus_summary
    HomeSection.OUTLOOK -> R.string.home_section_outlook_summary
    HomeSection.BOARD -> R.string.home_section_board_summary
}

@Composable
private fun OptionsEditor(
    section: HomeSection,
    options: HomeOptions,
    enabled: Boolean,
    onChoose: (HomeOptions) -> Unit,
) {
    Column(modifier = Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.row)) {
        OptionGroup(
            label = stringResource(R.string.home_customize_place),
            choices = listOf(
                stringResource(R.string.home_customize_place_left) to HomeOptions(HomePlace.LEFT, options.limit, options.bars, options.metric),
                stringResource(R.string.home_customize_place_right) to HomeOptions(HomePlace.RIGHT, options.limit, options.bars, options.metric),
                stringResource(R.string.home_customize_place_middle) to HomeOptions(HomePlace.MIDDLE, options.limit, options.bars, options.metric),
                stringResource(R.string.home_customize_place_full) to HomeOptions(HomePlace.FULL, options.limit, options.bars, options.metric),
            ),
            selected = options,
            enabled = enabled,
            onChoose = onChoose,
        )
        if (section.limits.isNotEmpty()) {
            OptionGroup(
                label = stringResource(R.string.home_customize_lines),
                choices = section.limits.map { limit ->
                    limit.toString() to HomeOptions(options.place, limit, options.bars, options.metric)
                },
                selected = options,
                enabled = enabled,
                onChoose = onChoose,
            )
        }
        if (section.hasMetric) {
            OptionGroup(
                label = stringResource(R.string.home_customize_metric),
                choices = listOf(
                    stringResource(R.string.home_customize_metric_changed) to HomeOptions(options.place, options.limit, options.bars, HomeMetric.EDITED),
                    stringResource(R.string.home_customize_metric_created) to HomeOptions(options.place, options.limit, options.bars, HomeMetric.CREATED),
                    stringResource(R.string.home_customize_metric_notes) to HomeOptions(options.place, options.limit, options.bars, HomeMetric.NOTES),
                ),
                selected = options,
                enabled = enabled,
                onChoose = onChoose,
            )
        }
        if (section.isChart) {
            OptionGroup(
                label = stringResource(R.string.home_customize_chart),
                choices = listOf(
                    stringResource(R.string.home_customize_chart_blocks) to HomeOptions(options.place, options.limit, false, options.metric),
                    stringResource(R.string.home_customize_chart_bars) to HomeOptions(options.place, options.limit, true, options.metric),
                ),
                selected = options,
                enabled = enabled,
                onChoose = onChoose,
            )
        }
    }
}

@Composable
private fun OptionGroup(
    label: String,
    choices: List<Pair<String, HomeOptions>>,
    selected: HomeOptions,
    enabled: Boolean,
    onChoose: (HomeOptions) -> Unit,
) {
    val colors = LocalBasaColors.current
    Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
        Text(label, style = MaterialTheme.typography.labelSmall, color = colors.secondary)
        Row(
            modifier = Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
            horizontalArrangement = Arrangement.spacedBy(Space.heading),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            for ((choiceLabel, choice) in choices) {
                SelectableChip(
                    label = choiceLabel,
                    selected = choice == selected,
                    enabled = enabled,
                    onClick = { onChoose(choice) },
                )
            }
        }
    }
}

@Composable
private fun SelectableChip(
    label: String,
    selected: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
    contentDescription: String? = null,
) {
    val colors = LocalBasaColors.current
    val shape = RoundedCornerShape(24.dp)
    val modifier = Modifier
        .heightIn(min = 48.dp)
        .clip(shape)
        .background(if (selected) colors.accent.copy(alpha = 0.16f) else colors.ink.copy(alpha = 0.06f))
        .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
        .padding(horizontal = Space.card, vertical = Space.heading)
    val semantic = if (contentDescription != null) {
        Modifier.semantics { this.contentDescription = contentDescription }
    } else Modifier
    Box(modifier.then(semantic), contentAlignment = Alignment.Center) {
        Text(
            text = label,
            style = MaterialTheme.typography.labelMedium,
            color = if (selected) colors.accent else colors.ink,
            maxLines = 1,
        )
    }
}
