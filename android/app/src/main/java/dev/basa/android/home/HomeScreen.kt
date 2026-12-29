package dev.basa.android.home

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.State
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.calendar.Agenda
import dev.basa.android.calendar.DayItem
import dev.basa.android.calendar.DayItemRow
import dev.basa.android.library.PageMenu
import dev.basa.android.shell.LocalShellInsets
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.shell.SettingsSection
import dev.basa.android.shell.Sheet
import dev.basa.android.shell.Tab
import dev.basa.android.tasks.TaskFilter
import dev.basa.android.tasks.TaskItem
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.HomeSkyStamp
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.LocalReduceMotion
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.PixelField
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.surfaceCard
import java.time.DayOfWeek
import java.time.Duration
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import org.json.JSONObject
import uniffi.basa_ffi.FfiPageNode

private data class HomeClock(val date: LocalDate, val hour: Int, val zone: ZoneId)

private sealed interface HomeMirrorState {
    data object Loading : HomeMirrorState
    data class Failed(val message: String?) : HomeMirrorState
    data class Ready(val mirror: HomePageMirror) : HomeMirrorState
}

@Composable
fun HomeScreen(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val clock by rememberHomeClock()
    val today = clock.date
    val zone = clock.zone
    var agendaReload by remember { mutableStateOf(0) }
    var mirrorReload by remember { mutableStateOf(0) }
    val savedLayout = remember(workspace.settings.home) { resolveHome(workspace.settings.home) }
    val layout = homePreviewLayout ?: savedLayout

    val agendaState by produceState<HomeAgendaState>(
        HomeAgendaState.Loading,
        workspace.workspaceId, workspace.generation, workspace.sharedGeneration,
        workspace.calendar.generation, today, zone,
        workspace.tasks, workspace.personal.tasks, workspace.tasksFailure, workspace.personalFailure,
        agendaReload,
    ) {
        if (value !is HomeAgendaState.Ready) value = HomeAgendaState.Loading
        try {
            val next = dev.basa.android.calendar.agenda(workspace, today, today.plusDays(8))
            value = HomeAgendaState.Ready(next)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            value = HomeAgendaState.Failed(error.message)
        }
    }

    val mirrorState by produceState<HomeMirrorState>(
        HomeMirrorState.Loading,
        workspace.workspaceId, workspace.generation, workspace.sharedGeneration, today, zone, mirrorReload,
    ) {
        if (value !is HomeMirrorState.Ready) value = HomeMirrorState.Loading
        try {
            val mirror = workspace.perform { vault ->
                parseMirrorPages(vault.mirrorJson(), zone, today)
            }
            value = HomeMirrorState.Ready(mirror)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            value = HomeMirrorState.Failed(error.message)
        }
    }

    val tree = remember(workspace.pages) { PageTree(workspace.pages) }
    var showAllContinue by remember(workspace.stateKey) { mutableStateOf(false) }
    var showAllPinned by remember(workspace.stateKey) { mutableStateOf(false) }
    val pinnedVisible = layout.visible.contains(HomeSection.PINNED)
    val continueVisible = layout.visible.contains(HomeSection.CONTINUE)
    val favorites = remember(workspace.pages, workspace.favorites) { tree.ordered(workspace.favorites) }
    val pinnedLimit = layout.options(HomeSection.PINNED).limit
    val pinnedShown = if (pinnedVisible) (if (showAllPinned) favorites else favorites.take(pinnedLimit)) else emptyList()
    val recentAll = remember(workspace.pages, workspace.recent, workspace.favorites, pinnedVisible) {
        val exclude = if (pinnedVisible) workspace.favorites.toSet() else emptySet()
        tree.ordered(workspace.recent.filter { it !in exclude })
    }
    val continueLimit = layout.options(HomeSection.CONTINUE).limit
    val continueShown = if (continueVisible) (if (showAllContinue) recentAll else recentAll.take(continueLimit)) else emptyList()
    val shownIds = remember(pinnedShown, continueShown) {
        (pinnedShown.map { it.id } + continueShown.map { it.id }).toSet()
    }

    val templateMode = layout.template != null
    val dailyVisible = layout.visible.contains(HomeSection.DAILY)
    val excerptIds: List<String> = remember(layout, templateMode, dailyVisible, pinnedShown, continueShown, mirrorState, today) {
        buildSet {
            if (templateMode) {
                addAll(pinnedShown.map { it.id })
                continueShown.firstOrNull()?.let { add(it.id) }
            }
            if (dailyVisible) {
                val mirror = (mirrorState as? HomeMirrorState.Ready)?.mirror
                if (mirror != null) {
                    mirror.dailyNotes[today]?.let { add(it) }
                    mirror.dailyNotes[today.minusDays(1)]?.let { add(it) }
                }
            }
        }.sorted()
    }
    val excerpts by produceState<Map<String, String>>(
        emptyMap(),
        workspace.workspaceId, workspace.generation, workspace.sharedGeneration, excerptIds,
    ) {
        if (excerptIds.isEmpty()) {
            value = emptyMap()
            return@produceState
        }
        val files = excerptIds.mapNotNull { id ->
            val node = workspace.page(id)
            if (node != null && node.hasFile) id else null
        }
        if (files.isEmpty()) {
            value = emptyMap()
            return@produceState
        }
        var failed: Throwable? = null
        val loaded = workspace.perform { vault ->
            val result = HashMap<String, String>()
            for (id in files) {
                try {
                    val read = vault.readPage(id)
                    val text = docExcerpt(read.docJson)
                    if (!text.isNullOrEmpty()) result[id] = text
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    if (failed == null) failed = error
                }
            }
            result
        }
        failed?.let { workspace.report(it) }
        value = loaded
    }

    val openCounts = remember(workspace.tasks) { openTaskCounts(workspace.tasks) }
    val childCounts = remember(workspace.pages) { directChildCounts(workspace.pages) }
    val syncState by workspace.sync.state.collectAsState()
    val unpaired = syncState.configuration == null && syncState.status != dev.basa.android.sync.HubStatus.LOADING

    val ui = HomeUi(
        workspace = workspace,
        navigator = navigator,
        today = today,
        hour = clock.hour,
        nowMs = System.currentTimeMillis(),
        layout = layout,
        agendaState = agendaState,
        mirrorState = mirrorState,
        excerpts = excerpts,
        tree = tree,
        openCounts = openCounts,
        childCounts = childCounts,
        unpaired = unpaired,
        templateMode = templateMode,
        showAllContinue = showAllContinue,
        setShowAllContinue = { showAllContinue = it },
        showAllPinned = showAllPinned,
        setShowAllPinned = { showAllPinned = it },
        retryAgenda = { agendaReload++ },
        retryMirror = { mirrorReload++ },
        zone = zone,
    )

    if (workspace.pages.isEmpty()) {
        WelcomeHome(ui)
        return
    }

    val density = LocalDensity.current
    val fontScale = density.fontScale
    val scroll = rememberScrollState()

    BoxWithConstraints(modifier = Modifier.fillMaxSize().canvasBackground()) {
        val contentWidth = minOf(maxWidth, 1040.dp)
        val fold = when {
            fontScale >= 1.6f -> 1.45f
            fontScale >= 1.3f -> 1.2f
            else -> 1f
        }
        val twoColumns = contentWidth >= 680.dp * fold
        val threeColumns = contentWidth >= 870.dp * fold
        Column(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(scroll)
                .padding(LocalShellInsets.current),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Column(
                modifier = Modifier
                    .width(contentWidth)
                    .padding(horizontal = Space.screen)
                    .padding(bottom = Space.end),
            ) {
                HomeHeader(ui)
                if (!layout.visible.contains(HomeSection.DAILY)) {
                    TodayLink(ui)
                }
                HomeShortcuts(ui)
                if (layout.visible.isEmpty()) {
                    AllHidden(ui)
                }
                val bands = buildHomeBands(layout, twoColumns, threeColumns)
                for (band in bands) {
                    BandView(ui, band, twoColumns, threeColumns)
                }
                val other = workspace.pages.filter { it.parentId == null && it.id !in shownIds }
                if (other.isNotEmpty()) {
                    SectionHeading(
                        if (shownIds.isEmpty()) stringResource(R.string.home_top_level_pages)
                        else stringResource(R.string.home_other_pages),
                    )
                    HomeCard {
                        for ((index, page) in other.withIndex()) {
                            HomePageRow(workspace, navigator, page)
                            if (index != other.lastIndex) RowDivider(PageRowInset)
                        }
                    }
                }
                HorizontalDivider(
                    modifier = Modifier.padding(top = Space.section),
                    thickness = 0.5.dp,
                    color = colors.ink.copy(alpha = if (colors.dark) 0.09f else 0.06f),
                )
                ActionLink(
                    title = stringResource(R.string.home_browse_starters),
                    subtitle = stringResource(R.string.home_browse_starters_subtitle),
                    icon = R.drawable.foundation_ic_starters,
                ) {
                    navigator.go(Route.Templates)
                }
            }
        }
    }
}

private data class HomeUi(
    val workspace: Workspace,
    val navigator: Navigator,
    val today: LocalDate,
    val hour: Int,
    val nowMs: Long,
    val layout: HomeLayout,
    val agendaState: HomeAgendaState,
    val mirrorState: HomeMirrorState,
    val excerpts: Map<String, String>,
    val tree: PageTree,
    val openCounts: Map<String, Int>,
    val childCounts: Map<String, Int>,
    val unpaired: Boolean,
    val templateMode: Boolean,
    val showAllContinue: Boolean,
    val setShowAllContinue: (Boolean) -> Unit,
    val showAllPinned: Boolean,
    val setShowAllPinned: (Boolean) -> Unit,
    val retryAgenda: () -> Unit,
    val retryMirror: () -> Unit,
    val zone: ZoneId,
)

private data class HomeBandItem(val section: HomeSection, val options: HomeOptions, val place: HomePlace)

private data class HomeBand(val items: List<HomeBandItem>)

private fun buildHomeBands(layout: HomeLayout, twoColumns: Boolean, threeColumns: Boolean): List<HomeBand> {
    data class MutableBand(val left: MutableList<HomeBandItem> = ArrayList(), val middle: MutableList<HomeBandItem> = ArrayList(), val right: MutableList<HomeBandItem> = ArrayList())
    val bands = ArrayList<MutableBand>()
    var open = false
    for (entry in layout.entries) {
        if (!entry.shown) continue
        val options = layout.options(entry.section)
        val place = when {
            !twoColumns -> HomePlace.FULL
            options.place == HomePlace.MIDDLE && !threeColumns -> HomePlace.FULL
            else -> options.place
        }
        if (place == HomePlace.FULL || !open) bands.add(MutableBand())
        open = place != HomePlace.FULL
        val band = bands.last()
        val item = HomeBandItem(entry.section, options, place)
        when (place) {
            HomePlace.MIDDLE -> band.middle.add(item)
            HomePlace.RIGHT -> band.right.add(item)
            else -> band.left.add(item)
        }
    }
    for (band in bands) {
        if (band.left.isEmpty() && band.middle.isEmpty() && band.right.isNotEmpty()) {
            band.left.addAll(band.right)
            band.right.clear()
        }
    }
    return bands.map { band ->
        HomeBand(band.left + band.middle + band.right)
    }
}

@Composable
private fun BandView(ui: HomeUi, band: HomeBand, twoColumns: Boolean, threeColumns: Boolean) {
    if (band.items.isEmpty()) return
    val left = band.items.filter { it.place == HomePlace.FULL || it.place == HomePlace.LEFT }
    val middle = band.items.filter { it.place == HomePlace.MIDDLE }
    val right = band.items.filter { it.place == HomePlace.RIGHT }
    if (!twoColumns || (middle.isEmpty() && right.isEmpty())) {
        Column(modifier = Modifier.fillMaxWidth()) {
            for (item in band.items) SectionBlock(ui, item)
        }
        return
    }
    Row(
        modifier = Modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(Space.group),
        verticalAlignment = Alignment.Top,
    ) {
        if (left.isNotEmpty()) {
            Column(modifier = Modifier.weight(1.25f)) {
                for (item in left) SectionBlock(ui, item)
            }
        }
        if (middle.isNotEmpty()) {
            Column(modifier = Modifier.weight(1f)) {
                for (item in middle) SectionBlock(ui, item)
            }
        }
        if (right.isNotEmpty()) {
            Column(modifier = Modifier.weight(1f)) {
                for (item in right) SectionBlock(ui, item)
            }
        }
    }
}

@Composable
private fun SectionBlock(ui: HomeUi, item: HomeBandItem) {
    Column(modifier = Modifier.fillMaxWidth()) {
        HomeSectionContent(ui, item.section, item.options)
    }
}

@Composable
private fun HomeSectionContent(ui: HomeUi, section: HomeSection, options: HomeOptions) {
    when (section) {
        HomeSection.PINNED -> PinnedSection(ui, options)
        HomeSection.CONTINUE -> ContinueSection(ui, options)
        HomeSection.DAILY -> DailySection(ui)
        HomeSection.TODAY -> TodaySection(ui, options)
        HomeSection.UPCOMING -> UpcomingSection(ui, options)
        HomeSection.TASKS -> TasksSection(ui, options)
        HomeSection.ACTIVITY -> ActivitySection(ui)
        HomeSection.ON_THIS_DAY -> OnThisDaySection(ui)
        HomeSection.WEEK -> WeekSection(ui, options)
        HomeSection.BALANCE -> BalanceSection(ui, options)
        HomeSection.PAGES -> PagesSection(ui, options)
        HomeSection.RHYTHM -> RhythmSection(ui, options)
        HomeSection.FOCUS -> FocusSection(ui, options)
        HomeSection.OUTLOOK -> OutlookSection(ui, options)
        HomeSection.BRIEF -> BriefSection(ui, options)
        HomeSection.BOARD -> BoardSection(ui, options)
    }
}

@Composable
private fun rememberHomeClock(): State<HomeClock> = produceState(
    HomeClock(LocalDate.now(), LocalTime.now().hour, ZoneId.systemDefault()),
) {
    while (true) {
        val now = LocalDateTime.now()
        val zone = ZoneId.systemDefault()
        value = HomeClock(now.toLocalDate(), now.hour, zone)
        val nextMinute = now.truncatedTo(ChronoUnit.MINUTES).plusMinutes(1)
        val waitMs = Duration.between(now, nextMinute).toMillis().coerceAtLeast(250L)
        delay(waitMs)
    }
}

@Composable
private fun WelcomeHome(ui: HomeUi) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxSize().canvasBackground().verticalScroll(rememberScrollState())
            .padding(LocalShellInsets.current).padding(horizontal = Space.screen),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Column(modifier = Modifier.widthIn(max = 530.dp).fillMaxWidth().padding(top = Space.heading, bottom = Space.end)) {
            PixelField(modifier = Modifier.fillMaxWidth())
            Text(
                text = stringResource(R.string.home_welcome_title),
                modifier = Modifier.padding(top = Space.card).semantics { heading() },
                style = MaterialTheme.typography.headlineLarge,
                fontWeight = FontWeight.Bold,
                color = colors.ink,
            )
            Text(
                text = stringResource(R.string.home_welcome_body),
                modifier = Modifier.padding(top = Space.heading),
                style = MaterialTheme.typography.bodyLarge,
                color = colors.secondary,
            )
            Box(modifier = Modifier.padding(top = Space.section, bottom = Space.card)) {
                MainAction(stringResource(R.string.home_create_page), icon = R.drawable.foundation_ic_new_page) {
                    ui.workspace.newPage(null)
                }
            }
            ActionLink(
                title = stringResource(R.string.home_browse_starters),
                subtitle = stringResource(R.string.home_browse_starters_subtitle),
                icon = R.drawable.foundation_ic_starters,
            ) { ui.navigator.go(Route.Templates) }
            ActionLink(
                title = stringResource(R.string.home_today_note),
                subtitle = stringResource(R.string.home_today_note_subtitle),
                icon = R.drawable.foundation_ic_calendar,
            ) { ui.workspace.dailyNote(ui.today.toString()) }
            if (ui.unpaired) {
                ActionLink(
                    title = stringResource(R.string.home_connect_hub),
                    subtitle = stringResource(R.string.home_connect_hub_subtitle),
                    icon = R.drawable.foundation_ic_sync,
                ) { ui.navigator.show(Sheet.Settings(SettingsSection.Hub)) }
            }
        }
    }
}

/** The one filled button of a view. It lies in the screen's own content, so its glass must not sample the screen. */
@Composable
private fun MainAction(text: String, icon: Int? = null, onClick: () -> Unit) {
    CompositionLocalProvider(LocalGlassBackdrop provides null) {
        GlassButton(
            text = text,
            modifier = Modifier.fillMaxWidth(),
            icon = icon,
            prominent = true,
            minHeight = 48.dp,
            onClick = onClick,
        )
    }
}

@Composable
private fun HomeHeader(ui: HomeUi) {
    val colors = LocalBasaColors.current
    val pattern = stringResource(R.string.home_date_pattern)
    val date = remember(ui.today, pattern, Locale.getDefault()) {
        DateTimeFormatter.ofPattern(pattern, Locale.getDefault()).format(ui.today)
    }
    var menu by remember { mutableStateOf(false) }
    Row(
        modifier = Modifier.fillMaxWidth().padding(top = Space.heading, bottom = Space.group),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        HomeDate(date, Modifier.weight(1f).padding(end = Space.inline))
        HomeSkyStamp(ui.hour)
        Box(Modifier.offset(x = IconButtonOverhang)) {
            IconButton(
                onClick = { menu = true },
                modifier = Modifier.size(48.dp),
            ) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_more),
                    contentDescription = stringResource(R.string.home_actions),
                    tint = colors.secondary,
                )
            }
            BasaDropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.home_customize_home)) },
                    onClick = {
                        menu = false
                        ui.navigator.show(Sheet.HomeSections)
                    },
                )
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.home_workspace_appearance)) },
                    onClick = {
                        menu = false
                        ui.navigator.show(Sheet.Appearance)
                    },
                )
                HorizontalDivider()
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.home_record_meeting)) },
                    onClick = {
                        menu = false
                        ui.workspace.recordMeeting()
                    },
                )
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.home_ask_assistant)) },
                    onClick = {
                        menu = false
                        ui.workspace.askAssistant(null)
                    },
                )
            }
        }
    }
}

/** The day on one line, shrunk to three quarters at most; a date that still does not fit wraps and is never cut. */
@Composable
private fun HomeDate(date: String, modifier: Modifier = Modifier) {
    val style = MaterialTheme.typography.titleLarge.copy(fontWeight = FontWeight.Bold)
    val measurer = rememberTextMeasurer()
    BoxWithConstraints(modifier) {
        val room = constraints.maxWidth
        // Sizes are measured one by one because large accessibility text does not grow linearly with its size.
        val fitted = remember(date, style, measurer, room) {
            fun at(scale: Float) = style.copy(fontSize = style.fontSize * scale, lineHeight = style.lineHeight * scale)
            (20 downTo 15).asSequence()
                .map { at(it / 20f) }
                .firstOrNull { measurer.measure(date, it, softWrap = false, maxLines = 1).size.width <= room }
                ?: at(0.75f)
        }
        Text(date, modifier = Modifier.semantics { heading() }, style = fitted, color = LocalBasaColors.current.ink)
    }
}

@Composable
private fun HomeShortcuts(ui: HomeUi) {
    val colors = LocalBasaColors.current
    val openTasks = if (ui.workspace.tasksFailure == null && ui.workspace.personalFailure == null) {
        ui.workspace.personal.tasks.count { !it.done } + ui.workspace.tasks.count { !it.checked }
    } else null
    val unread = if (ui.workspace.inboxReady) ui.workspace.unreadInbox else null
    Row(
        modifier = Modifier.fillMaxWidth().height(IntrinsicSize.Min),
        horizontalArrangement = Arrangement.spacedBy(Space.group),
    ) {
        ShortcutTile(
            label = stringResource(R.string.home_recent_new_page),
            count = null,
            icon = R.drawable.foundation_ic_add,
            modifier = Modifier.weight(1f).fillMaxHeight(),
        ) { ui.workspace.newPage(null) }
        ShortcutTile(
            label = stringResource(R.string.home_tasks),
            count = openTasks,
            icon = R.drawable.foundation_ic_tasks,
            modifier = Modifier.weight(1f).fillMaxHeight(),
        ) { ui.navigator.showTasks(TaskFilter()) }
        ShortcutTile(
            label = stringResource(R.string.home_inbox),
            count = unread,
            icon = R.drawable.foundation_ic_inbox,
            modifier = Modifier.weight(1f).fillMaxHeight(),
        ) { ui.navigator.select(Tab.Inbox) }
    }
}

@Composable
private fun ShortcutTile(
    label: String,
    count: Int?,
    icon: Int,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Column(
        modifier = modifier
            .surfaceCard()
            .clip(RoundedCornerShape(18.dp))
            .clickable(role = Role.Button, onClick = onClick)
            .padding(Space.card),
        verticalArrangement = Arrangement.spacedBy(Space.heading),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.SpaceBetween,
        ) {
            Icon(
                imageVector = ImageVector.vectorResource(icon),
                contentDescription = null,
                tint = colors.secondary,
                modifier = Modifier.size(20.dp),
            )
            // Always laid out, so a tile without a count has its icon and label where the others do.
            Text(
                text = count?.toString().orEmpty(),
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = colors.ink,
            )
        }
        Text(label, style = MaterialTheme.typography.bodySmall, color = colors.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun TodayLink(ui: HomeUi) {
    ActionLink(
        title = stringResource(R.string.home_today_note),
        subtitle = stringResource(R.string.home_today_note_subtitle),
        icon = R.drawable.foundation_ic_journal,
        modifier = Modifier.padding(bottom = Space.group).surfaceCard().padding(horizontal = Space.card, vertical = CardEdge),
    ) { ui.workspace.dailyNote(ui.today.toString()) }
}

@Composable
private fun AllHidden(ui: HomeUi) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth().padding(top = Space.section).surfaceCard().padding(Space.card),
        verticalArrangement = Arrangement.spacedBy(Space.heading),
    ) {
        Text(
            text = stringResource(R.string.home_customize_all_hidden),
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            color = colors.ink,
        )
        Text(
            text = stringResource(R.string.home_customize_all_hidden_hint),
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
        )
        TextLink(stringResource(R.string.home_customize_home), Modifier.padding(top = Space.heading)) {
            ui.navigator.show(Sheet.HomeSections)
        }
    }
}

@Composable
private fun ActionLink(
    title: String,
    subtitle: String,
    icon: Int,
    modifier: Modifier = Modifier,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clip(RoundedCornerShape(10.dp))
            .clickable(role = Role.Button, onClick = onClick)
            .padding(vertical = Space.row),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        Box(Modifier.width(24.dp), contentAlignment = Alignment.Center) {
            Icon(
                imageVector = ImageVector.vectorResource(icon),
                contentDescription = null,
                tint = colors.secondary,
                modifier = Modifier.size(22.dp),
            )
        }
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
            Text(title, style = MaterialTheme.typography.bodyLarge, fontWeight = FontWeight.Medium, color = colors.ink)
            Text(subtitle, style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
        }
        ChevronRight(colors.muted)
    }
}

@Composable
private fun ChevronRight(tint: Color, size: Dp = 16.dp, expanded: Boolean? = null) {
    Canvas(modifier = Modifier.size(size)) {
        val path = Path()
        val stroke = size.toPx() * 0.12f
        if (expanded == null || expanded) {
            path.moveTo(this.size.width * 0.36f, this.size.height * 0.22f)
            path.lineTo(this.size.width * 0.68f, this.size.height * 0.5f)
            path.lineTo(this.size.width * 0.36f, this.size.height * 0.78f)
        } else {
            path.moveTo(this.size.width * 0.22f, this.size.height * 0.36f)
            path.lineTo(this.size.width * 0.5f, this.size.height * 0.68f)
            path.lineTo(this.size.width * 0.78f, this.size.height * 0.36f)
        }
        drawPath(path, tint, style = androidx.compose.ui.graphics.drawscope.Stroke(width = stroke))
    }
}

/** An action written as text. Its touch target reaches 48 dp without taking that room in the layout. */
@Composable
internal fun TextLink(label: String, modifier: Modifier = Modifier, enabled: Boolean = true, onClick: () -> Unit) {
    Text(
        text = label,
        modifier = Modifier.clickable(enabled = enabled, role = Role.Button, onClick = onClick).then(modifier),
        style = MaterialTheme.typography.labelLarge,
        color = if (enabled) MaterialTheme.colorScheme.primary else LocalBasaColors.current.muted,
    )
}

@Composable
private fun SectionHeading(
    title: String,
    actionLabel: String? = null,
    also: Pair<String, () -> Unit>? = null,
    onAction: (() -> Unit)? = null,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier.fillMaxWidth().padding(top = Space.section, bottom = Space.heading),
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        Text(
            text = title,
            modifier = Modifier.weight(1f).alignByBaseline().semantics { heading() },
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            color = colors.ink,
        )
        if (actionLabel != null && onAction != null) {
            TextLink(actionLabel, Modifier.alignByBaseline(), onClick = onAction)
        }
        if (also != null) {
            TextLink(also.first, Modifier.alignByBaseline(), onClick = also.second)
        }
    }
}

@Composable
private fun HomeCard(content: @Composable () -> Unit) {
    Column(modifier = Modifier.fillMaxWidth().surfaceCard().padding(horizontal = Space.card, vertical = CardEdge)) {
        content()
    }
}

/** What a card adds above and below its rows, which bring [Space.row] of their own. */
private val CardEdge = Space.card - Space.row

/** How far a 48 dp button reaches past its 24 dp icon on either side. */
private val IconButtonOverhang = 12.dp

/** How far a row's text starts from the edge of its card: the page mark, or the leading column of a day item. */
private val PageRowInset = 36.dp
private val DayRowInset = 44.dp

/** A hairline between two rows of a card, starting where their text does. */
@Composable
private fun RowDivider(inset: Dp = 0.dp, modifier: Modifier = Modifier) {
    HorizontalDivider(modifier = modifier.padding(start = inset), thickness = 0.5.dp, color = LocalBasaColors.current.line)
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun HomePageRow(workspace: Workspace, navigator: Navigator, page: FfiPageNode, detail: String? = null) {
    val colors = LocalBasaColors.current
    var menu by remember { mutableStateOf(false) }
    Box(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 48.dp)
                .combinedClickable(
                    onClick = { navigator.open(page.id) },
                    onLongClick = { menu = true },
                )
                .padding(vertical = Space.row),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.inline),
        ) {
            PageMark(icon = page.icon, kind = page.kind, isFolder = page.isFolder)
            Text(
                text = page.title,
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.bodyLarge,
                color = colors.ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            if (!detail.isNullOrEmpty()) {
                Text(
                    text = detail,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        BasaDropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            PageMenu(workspace, navigator, page.id, isOpen = menu, inDrawer = false, onDismiss = { menu = false })
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ShelfRow(
    ui: HomeUi,
    page: FfiPageNode,
    featured: Boolean = false,
) {
    val colors = LocalBasaColors.current
    var menu by remember { mutableStateOf(false) }
    val excerpt = ui.excerpts[page.id]
    val openTasks = ui.openCounts[page.id] ?: 0
    val children = ui.childCounts[page.id] ?: 0
    val path = ui.tree.pathOf(page.id)
    val updated = (ui.mirrorState as? HomeMirrorState.Ready)?.mirror?.updatedAt?.get(page.id)
    val descriptor = shelfDescriptor(excerpt, page, openTasks, children)
    val editLabel = updated?.let { relativeTimeParts(it, ui.nowMs) }?.let { stringResource(R.string.home_edited_relative, relativeLabel(it)) }
    val meta = listOfNotNull(path.takeIf { it.isNotEmpty() }, editLabel).joinToString(" · ")
    Box(modifier = Modifier.fillMaxWidth()) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 52.dp)
                .surfaceCard()
                .clip(RoundedCornerShape(18.dp))
                .combinedClickable(
                    onClick = { ui.navigator.open(page.id) },
                    onLongClick = { menu = true },
                )
                .padding(Space.card),
            horizontalArrangement = Arrangement.spacedBy(Space.inline),
        ) {
            PageMark(icon = page.icon, kind = page.kind, isFolder = page.isFolder)
            Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                Text(
                    text = page.title.ifBlank { stringResource(R.string.home_untitled) },
                    style = if (featured) MaterialTheme.typography.titleMedium else MaterialTheme.typography.bodyLarge,
                    fontWeight = if (featured) FontWeight.SemiBold else FontWeight.Medium,
                    color = colors.ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                // Two detail lines at most: the descriptor takes both when there is nothing to say below it.
                if (descriptor.isNotEmpty()) {
                    Text(
                        text = descriptor,
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                        maxLines = if (meta.isEmpty()) 2 else 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                if (meta.isNotEmpty()) {
                    Text(
                        text = meta,
                        style = MaterialTheme.typography.labelSmall,
                        color = colors.muted,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }
        BasaDropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
            PageMenu(ui.workspace, ui.navigator, page.id, isOpen = menu, inDrawer = false, onDismiss = { menu = false })
        }
    }
}

@Composable
private fun shelfDescriptor(excerpt: String?, page: FfiPageNode, openTasks: Int, children: Int): String {
    if (!excerpt.isNullOrEmpty()) return excerpt
    if (page.isFolder && children > 0) {
        return if (children == 1) stringResource(R.string.home_child_pages_one, children)
        else stringResource(R.string.home_child_pages_many, children)
    }
    if (openTasks > 0) {
        return if (openTasks == 1) stringResource(R.string.home_open_tasks_one)
        else stringResource(R.string.home_open_tasks_many, openTasks)
    }
    if (page.isFolder) return stringResource(R.string.home_empty_folder)
    return stringResource(R.string.home_page)
}

@Composable
private fun relativeLabel(relative: RelativeTime): String = when (relative) {
    RelativeTime.Now -> stringResource(R.string.home_relative_now)
    is RelativeTime.Minutes -> stringResource(R.string.home_relative_minutes, relative.count)
    is RelativeTime.Hours -> stringResource(R.string.home_relative_hours, relative.count)
    is RelativeTime.Days -> stringResource(R.string.home_relative_days, relative.count)
    is RelativeTime.Months -> stringResource(R.string.home_relative_months, relative.count)
}

@Composable
private fun ExpandToggle(label: String, modifier: Modifier = Modifier, onClick: () -> Unit) {
    TextLink(label, modifier.fillMaxWidth().padding(vertical = Space.row), onClick = onClick)
}

@Composable
private fun PinnedSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val pages = remember(ui.workspace.pages, ui.workspace.favorites) {
        PageTree(ui.workspace.pages).ordered(ui.workspace.favorites)
    }
    if (pages.isEmpty()) {
        if (!ui.templateMode) return
        SectionHeading(stringResource(R.string.home_section_pinned))
        HomeCard {
            Text(
                text = stringResource(R.string.home_pinned_empty),
                modifier = Modifier.padding(vertical = Space.row),
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
            )
        }
        return
    }
    val shown = if (ui.showAllPinned) pages else pages.take(options.limit)
    val toggleLabel = if (pages.size <= options.limit) null
    else if (ui.showAllPinned) stringResource(R.string.home_show_less)
    else stringResource(R.string.home_more_count, pages.size - options.limit)
    SectionHeading(stringResource(R.string.home_section_pinned))
    if (ui.templateMode) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.group)) {
            for (page in shown) ShelfRow(ui, page)
        }
        if (toggleLabel != null) {
            ExpandToggle(toggleLabel, Modifier.padding(horizontal = Space.card)) { ui.setShowAllPinned(!ui.showAllPinned) }
        }
    } else {
        HomeCard {
            for ((index, page) in shown.withIndex()) {
                val path = ui.tree.pathOf(page.id)
                HomePageRow(ui.workspace, ui.navigator, page, detail = path.takeIf { it.isNotEmpty() })
                if (index != shown.lastIndex) RowDivider(PageRowInset)
            }
            if (toggleLabel != null) {
                RowDivider(PageRowInset)
                ExpandToggle(toggleLabel, Modifier.padding(start = PageRowInset)) { ui.setShowAllPinned(!ui.showAllPinned) }
            }
        }
    }
}

@Composable
private fun ContinueSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val pinnedVisible = ui.layout.visible.contains(HomeSection.PINNED)
    val pages = remember(ui.workspace.pages, ui.workspace.recent, ui.workspace.favorites, pinnedVisible) {
        val exclude = if (pinnedVisible) ui.workspace.favorites.toSet() else emptySet()
        ui.tree.ordered(ui.workspace.recent.filter { it !in exclude })
    }
    if (pages.isEmpty()) {
        if (!ui.templateMode) return
        SectionHeading(stringResource(R.string.home_section_continue))
        HomeCard {
            Column(
                modifier = Modifier.padding(vertical = Space.row),
                verticalArrangement = Arrangement.spacedBy(Space.row),
            ) {
                Text(stringResource(R.string.home_recent_empty), style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
                Row(horizontalArrangement = Arrangement.spacedBy(Space.inline)) {
                    TextLink(stringResource(R.string.home_recent_new_page)) { ui.workspace.newPage(null) }
                    TextLink(stringResource(R.string.home_recent_starters)) { ui.navigator.go(Route.Templates) }
                }
            }
        }
        return
    }
    val shown = if (ui.showAllContinue) pages else pages.take(options.limit)
    val toggleLabel = if (pages.size <= options.limit) null
    else if (ui.showAllContinue) stringResource(R.string.home_show_less)
    else stringResource(R.string.home_more_count, pages.size - options.limit)
    SectionHeading(stringResource(R.string.home_section_continue))
    if (ui.templateMode) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.group)) {
            for ((index, page) in shown.withIndex()) ShelfRow(ui, page, featured = index == 0)
        }
        if (toggleLabel != null) {
            ExpandToggle(toggleLabel, Modifier.padding(horizontal = Space.card)) { ui.setShowAllContinue(!ui.showAllContinue) }
        }
    } else {
        HomeCard {
            for ((index, page) in shown.withIndex()) {
                HomePageRow(ui.workspace, ui.navigator, page, detail = ui.tree.pathOf(page.id).takeIf { it.isNotEmpty() })
                if (index != shown.lastIndex) RowDivider(PageRowInset)
            }
            if (toggleLabel != null) {
                RowDivider(PageRowInset)
                ExpandToggle(toggleLabel, Modifier.padding(start = PageRowInset)) { ui.setShowAllContinue(!ui.showAllContinue) }
            }
        }
    }
}

@Composable
private fun DailySection(ui: HomeUi) {
    val colors = LocalBasaColors.current
    val todayDate = ui.today
    val mirrorState = ui.mirrorState
    val yesterday = (mirrorState as? HomeMirrorState.Ready)?.mirror?.dailyNotes?.get(todayDate.minusDays(1))
        ?.let { ui.workspace.page(it) }
    SectionHeading(
        stringResource(R.string.home_section_daily),
        yesterday?.let { stringResource(R.string.home_daily_yesterday) },
    ) { yesterday?.let { ui.navigator.open(it.id) } }
    when (mirrorState) {
        HomeMirrorState.Loading -> HomeCard {
            Text(
                stringResource(R.string.home_loading_agenda),
                modifier = Modifier.padding(vertical = Space.row),
                color = colors.secondary,
            )
        }
        is HomeMirrorState.Failed -> HomeCard {
            Column(modifier = Modifier.padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                Text(stringResource(R.string.home_pages_read_failed), color = colors.danger)
                TextLink(stringResource(R.string.home_retry), onClick = ui.retryMirror)
            }
        }
        is HomeMirrorState.Ready -> {
            val mirror = mirrorState.mirror
            val todayPage = mirror.dailyNotes[todayDate]?.let { ui.workspace.page(it) }
            HomeCard {
                Column(
                    modifier = Modifier.fillMaxWidth().padding(vertical = Space.row),
                    verticalArrangement = Arrangement.spacedBy(Space.group),
                ) {
                    Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                        if (todayPage == null) {
                            Text(stringResource(R.string.home_daily_empty), style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
                        } else {
                            Text(
                                text = stringResource(R.string.home_daily_started),
                                modifier = Modifier.background(colors.accent.copy(alpha = 0.14f), RoundedCornerShape(6.dp))
                                    .padding(horizontal = Space.heading, vertical = Space.line),
                                style = MaterialTheme.typography.labelSmall,
                                color = colors.accent,
                            )
                            // The header already names today, so neither a date line nor a date for a title repeats it.
                            val parent = ui.tree.parentTitle(todayPage.id)
                            if (parent.isNotEmpty()) {
                                Text(parent, style = MaterialTheme.typography.bodySmall, color = colors.muted)
                            }
                            if (todayPage.title != todayDate.toString()) {
                                Text(
                                    text = todayPage.title.ifBlank { stringResource(R.string.home_untitled) },
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.SemiBold,
                                    color = colors.ink,
                                )
                            }
                            val counts = todayCountsLabel(ui)
                            if (counts.isNotEmpty()) {
                                Text(counts, style = MaterialTheme.typography.bodySmall, color = colors.secondary)
                            }
                            val excerpt = ui.excerpts[todayPage.id]
                            if (!excerpt.isNullOrEmpty()) {
                                Text(excerpt, style = MaterialTheme.typography.bodyMedium, color = colors.secondary, maxLines = 3, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                    if (todayPage == null) {
                        MainAction(stringResource(R.string.home_daily_create)) {
                            ui.workspace.dailyNote(todayDate.toString())
                        }
                    } else {
                        MainAction(stringResource(R.string.home_daily_open)) { ui.navigator.open(todayPage.id) }
                    }
                }
            }
        }
    }
}

@Composable
private fun todayCountsLabel(ui: HomeUi): String {
    val agenda = (ui.agendaState as? HomeAgendaState.Ready)?.agenda ?: return ""
    val items = agenda.items(ui.today)
    val events = items.count { it is DayItem.Event }
    val overdue = overdueTasks(ui.workspace, ui.today).size
    val dueToday = items.count { it is DayItem.Task && dayItemDue(it) == ui.today.toString() }
    val parts = ArrayList<String>()
    if (events > 0) parts.add(stringResource(R.string.home_today_counts_events, events))
    if (dueToday > 0) parts.add(stringResource(R.string.home_today_counts_due, dueToday))
    if (overdue > 0) parts.add(stringResource(R.string.home_today_counts_overdue, overdue))
    return parts.joinToString(" · ")
}

@Composable
private fun CalendarStateCard(ui: HomeUi, state: HomeAgendaState, content: @Composable (Agenda) -> Unit) {
    val colors = LocalBasaColors.current
    when (state) {
        HomeAgendaState.Loading -> HomeCard {
            Row(
                modifier = Modifier.fillMaxWidth().padding(vertical = Space.row),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.inline),
            ) {
                CircularProgressIndicator(modifier = Modifier.size(20.dp), strokeWidth = 2.dp)
                Text(stringResource(R.string.home_loading_agenda), color = colors.secondary)
            }
        }
        is HomeAgendaState.Failed -> HomeCard {
            Column(modifier = Modifier.padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                Text(state.message ?: stringResource(R.string.home_agenda_failed), color = colors.danger)
                TextLink(stringResource(R.string.home_retry), onClick = ui.retryAgenda)
            }
        }
        is HomeAgendaState.Ready -> content(state.agenda)
    }
}

@Composable
private fun CalendarFailureHint(ui: HomeUi, failure: String?, modifier: Modifier = Modifier) {
    if (failure == null) return
    val colors = LocalBasaColors.current
    Row(
        modifier = modifier.fillMaxWidth(),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        Text(
            text = failure,
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.bodySmall,
            color = colors.danger,
        )
        TextLink(stringResource(R.string.home_calendar)) { ui.navigator.showCalendar() }
    }
}

@Composable
private fun TaskPreview(
    ui: HomeUi,
    items: List<DayItem>,
    limit: Int = 5,
) {
    val colors = LocalBasaColors.current
    var expanded by remember(items.size) { mutableStateOf(false) }
    val shown = if (expanded) items else items.take(limit)
    Column {
        for ((index, item) in shown.withIndex()) {
            DayItemRow(ui.workspace, ui.navigator, item)
            if (index != shown.lastIndex) RowDivider(DayRowInset)
        }
        if (items.size > limit) {
            ExpandToggle(
                if (expanded) stringResource(R.string.home_show_less)
                else stringResource(R.string.home_more_count, items.size - limit),
                Modifier.padding(start = DayRowInset),
            ) { expanded = !expanded }
        }
    }
}

@Composable
private fun TodaySection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val state = ui.agendaState
    val title = stringResource(R.string.home_section_today)
    when (state) {
        HomeAgendaState.Loading -> {
            SectionHeading(title, stringResource(R.string.home_calendar)) { ui.navigator.showCalendar() }
            CalendarStateCard(ui, state) {}
        }
        is HomeAgendaState.Failed -> {
            SectionHeading(title, stringResource(R.string.home_calendar)) { ui.navigator.showCalendar() }
            CalendarStateCard(ui, state) {}
        }
        is HomeAgendaState.Ready -> {
            val agenda = state.agenda
            val overdue = overdueTasks(ui.workspace, ui.today).map { DayItem.Task(it) }
            val items = agenda.items(ui.today)
            if (overdue.isEmpty() && items.isEmpty() && !agenda.connected && agenda.failure == null) return
            val overdueLimit = ui.layout.explicitLimit(HomeSection.TODAY) ?: 5
            var expandedItems by remember(items.size, options.limit) { mutableStateOf(false) }
            val shownItems = if (expandedItems) items else items.take(options.limit)
            SectionHeading(title, stringResource(R.string.home_calendar)) { ui.navigator.showCalendar() }
            HomeCard {
                Column(modifier = Modifier.fillMaxWidth()) {
                    if (agenda.failure != null) {
                        Text(
                            text = agenda.failure ?: stringResource(R.string.home_calendar_unavailable),
                            modifier = Modifier.padding(vertical = Space.row),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                        )
                    } else if (!agenda.connected) {
                        Text(
                            text = stringResource(R.string.home_calendar_connect_hint),
                            modifier = Modifier.padding(vertical = Space.row),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                        )
                    }
                    if (overdue.isEmpty() && items.isEmpty()) {
                        Text(
                            text = stringResource(R.string.home_nothing_planned),
                            modifier = Modifier.padding(vertical = Space.row),
                            color = colors.secondary,
                        )
                    } else {
                        if (overdue.isNotEmpty()) {
                            Text(
                                text = stringResource(R.string.home_overdue),
                                modifier = Modifier.padding(top = Space.row),
                                style = MaterialTheme.typography.labelMedium,
                                fontWeight = FontWeight.SemiBold,
                                color = colors.danger,
                            )
                            TaskPreview(ui, overdue, limit = overdueLimit)
                            if (items.isNotEmpty()) RowDivider()
                        }
                        for ((index, item) in shownItems.withIndex()) {
                            DayItemRow(ui.workspace, ui.navigator, item)
                            if (index != shownItems.lastIndex) RowDivider(DayRowInset)
                        }
                        if (items.size > options.limit) {
                            ExpandToggle(
                                if (expandedItems) stringResource(R.string.home_show_less)
                                else stringResource(R.string.home_more_count, items.size - options.limit),
                                Modifier.padding(start = DayRowInset),
                            ) { expandedItems = !expandedItems }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun UpcomingSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val state = ui.agendaState
    val title = stringResource(R.string.home_section_upcoming)
    if (state !is HomeAgendaState.Ready) {
        SectionHeading(title, stringResource(R.string.home_calendar)) { ui.navigator.showCalendar() }
        CalendarStateCard(ui, state) {}
        return
    }
    val agenda = state.agenda
    val days = (1..7).map { ui.today.plusDays(it.toLong()) }.filter { agenda.items(it).isNotEmpty() }
    if (days.isEmpty()) return
    var expandedDays by remember(days, options.limit) { mutableStateOf(emptySet<LocalDate>()) }
    SectionHeading(title, stringResource(R.string.home_calendar)) { ui.navigator.showCalendar() }
    HomeCard {
        Column(modifier = Modifier.fillMaxWidth()) {
            CalendarFailureHint(ui, agenda.failure, Modifier.padding(vertical = Space.row))
            for ((dayIndex, day) in days.withIndex()) {
                if (dayIndex > 0) RowDivider()
                Row(
                    modifier = Modifier.fillMaxWidth().clickable { ui.navigator.showCalendar(day) }
                        .padding(top = Space.row, bottom = Space.line),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = dayLabel(day, ui.today),
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.secondary,
                    )
                }
                val items = agenda.items(day)
                val expanded = day in expandedDays
                val shown = if (expanded) items else items.take(options.limit)
                for ((index, item) in shown.withIndex()) {
                    DayItemRow(ui.workspace, ui.navigator, item)
                    if (index != shown.lastIndex) RowDivider(DayRowInset)
                }
                if (items.size > options.limit) {
                    ExpandToggle(
                        if (expanded) stringResource(R.string.home_show_less)
                        else stringResource(R.string.home_more_count, items.size - options.limit),
                        Modifier.padding(start = DayRowInset),
                    ) {
                        expandedDays = if (expanded) expandedDays - day else expandedDays + day
                    }
                }
            }
        }
    }
}

@Composable
private fun TasksSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val undated = remember(ui.workspace.tasks, ui.workspace.personal.tasks) { undatedTasks(ui.workspace) }
    val later = remember(ui.workspace.tasks, ui.workspace.personal.tasks, ui.today) { laterTasks(ui.workspace, ui.today) }
    val failure = ui.workspace.personalFailure ?: ui.workspace.tasksFailure
    if (undated.isEmpty() && later.isEmpty() && failure == null) return
    val previewLimit = ui.layout.explicitLimit(HomeSection.TASKS) ?: 5
    SectionHeading(stringResource(R.string.home_section_tasks), stringResource(R.string.home_all_tasks)) {
        ui.navigator.showTasks(TaskFilter())
    }
    HomeCard {
        Column(modifier = Modifier.fillMaxWidth()) {
            if (failure != null) {
                Text(failure, Modifier.padding(vertical = Space.row), color = colors.danger, style = MaterialTheme.typography.bodySmall)
            }
            if (undated.isNotEmpty()) {
                val items = undated.map { DayItem.Task(it) }
                TaskPreview(ui, items, limit = previewLimit)
            }
            if (later.isNotEmpty()) {
                if (undated.isNotEmpty()) RowDivider()
                Text(
                    text = stringResource(R.string.home_later),
                    modifier = Modifier.padding(top = Space.row, bottom = Space.line),
                    style = MaterialTheme.typography.labelMedium,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.secondary,
                )
                val items = later.map { DayItem.Task(it) }
                TaskPreview(ui, items, limit = previewLimit)
            }
        }
    }
}

@Composable
private fun ActivitySection(ui: HomeUi) {
    val colors = LocalBasaColors.current
    if (!ui.workspace.inboxReady) {
        if (ui.workspace.inboxFailure == null) return
    }
    val since = (ui.nowMs - 7L * 24 * 60 * 60 * 1000).coerceAtLeast(0L).toULong()
    val changes = remember(ui.workspace.agentChanges, ui.nowMs) {
        ui.workspace.agentChanges.filter { it.tMs >= since }.sortedByDescending { it.tMs }.take(3)
    }
    if (changes.isEmpty() && ui.workspace.inboxFailure == null) return
    SectionHeading(stringResource(R.string.home_section_activity), stringResource(R.string.home_inbox)) {
        ui.navigator.select(Tab.Inbox)
    }
    HomeCard {
        Column(modifier = Modifier.fillMaxWidth()) {
            if (ui.workspace.inboxFailure != null) {
                Text(ui.workspace.inboxFailure ?: "", color = colors.danger, style = MaterialTheme.typography.bodySmall, modifier = Modifier.padding(vertical = Space.row))
            }
            for ((index, change) in changes.withIndex()) {
                val relative = relativeTimeParts(change.tMs.toLong(), ui.nowMs)?.let { relativeLabel(it) } ?: ""
                Row(
                    modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { ui.navigator.select(Tab.Inbox) }.padding(vertical = Space.row),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                        Text(
                            text = change.title.ifEmpty { change.path },
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.ink,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = stringResource(R.string.home_activity_line, change.writer, relative),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                if (index != changes.lastIndex) RowDivider()
            }
        }
    }
}

@Composable
private fun OnThisDaySection(ui: HomeUi) {
    val colors = LocalBasaColors.current
    val mirrorState = ui.mirrorState
    if (mirrorState is HomeMirrorState.Failed) {
        SectionHeading(stringResource(R.string.home_section_on_this_day))
        HomeCard {
            Column(modifier = Modifier.padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                Text(stringResource(R.string.home_pages_read_failed), color = colors.danger)
                TextLink(stringResource(R.string.home_retry), onClick = ui.retryMirror)
            }
        }
        return
    }
    if (mirrorState === HomeMirrorState.Loading) return
    val mirror = (mirrorState as HomeMirrorState.Ready).mirror
    val earlier = remember(mirror, ui.today, ui.workspace.pages) {
        mirror.dailyNotes.entries
            .filter { it.key.monthValue == ui.today.monthValue && it.key.dayOfMonth == ui.today.dayOfMonth && it.key.isBefore(ui.today) }
            .sortedByDescending { it.key }
            .mapNotNull { entry -> ui.workspace.page(entry.value)?.let { entry.key to it } }
    }
    if (earlier.isEmpty()) return
    SectionHeading(stringResource(R.string.home_section_on_this_day))
    HomeCard {
        for ((index, pair) in earlier.withIndex()) {
            HomePageRow(ui.workspace, ui.navigator, pair.second, detail = pair.first.year.toString())
            if (index != earlier.lastIndex) RowDivider(PageRowInset)
        }
    }
}

@Composable
private fun WeekSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val state = ui.agendaState
    val title = stringResource(R.string.home_section_week)
    if (state !is HomeAgendaState.Ready) {
        SectionHeading(title)
        CalendarStateCard(ui, state) {}
        return
    }
    val tallies = weekTallies(ui.workspace, state.agenda, ui.today)
    SectionHeading(title)
    HomeCard {
        Column(modifier = Modifier.fillMaxWidth().padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.heading)) {
            CalendarFailureHint(ui, state.agenda.failure)
            if (tallies.all { it.total == 0 }) {
                Text(stringResource(R.string.home_week_empty), style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
            } else {
                val maxTotal = tallies.maxOf { it.total }.coerceAtLeast(1)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(Space.line),
                    verticalAlignment = Alignment.Bottom,
                ) {
                    for ((index, tally) in tallies.withIndex()) {
                        val day = ui.today.plusDays(index.toLong())
                        val label = weekDayLabel(day, tally, ui.today)
                        Column(
                            modifier = Modifier
                                .weight(1f)
                                .heightIn(min = 48.dp)
                                .clickable { ui.navigator.showCalendar(day) }
                                .semantics { contentDescription = label },
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(Space.line),
                        ) {
                            Box(
                                modifier = Modifier.fillMaxWidth().height(72.dp),
                                contentAlignment = Alignment.BottomCenter,
                            ) {
                                if (options.bars) {
                                    Column(
                                        modifier = Modifier.width(16.dp).height((72 * tally.total / maxTotal).coerceAtLeast(if (tally.total > 0) 6 else 0).dp),
                                        verticalArrangement = Arrangement.Bottom,
                                    ) {
                                        if (tally.overdue > 0) Box(Modifier.fillMaxWidth().weight(tally.overdue.toFloat()).background(colors.danger))
                                        if (tally.due > 0) Box(Modifier.fillMaxWidth().weight(tally.due.toFloat()).background(colors.warning))
                                        if (tally.events > 0) Box(Modifier.fillMaxWidth().weight(tally.events.toFloat()).background(colors.accent))
                                    }
                                } else {
                                    Column(
                                        modifier = Modifier.width(16.dp),
                                        verticalArrangement = Arrangement.spacedBy(Space.line),
                                        horizontalAlignment = Alignment.CenterHorizontally,
                                    ) {
                                        repeat(minOf(tally.overdue, 4)) { Box(Modifier.size(8.dp).background(colors.danger, RoundedCornerShape(2.dp))) }
                                        repeat(minOf(tally.due, 4)) { Box(Modifier.size(8.dp).background(colors.warning, RoundedCornerShape(2.dp))) }
                                        repeat(minOf(tally.events, 4)) { Box(Modifier.size(8.dp).background(colors.accent, RoundedCornerShape(2.dp))) }
                                    }
                                }
                            }
                            Text(
                                text = weekdayShort(day),
                                style = MaterialTheme.typography.labelSmall,
                                color = if (day == ui.today) colors.accent else colors.muted,
                                maxLines = 1,
                            )
                            Text(
                                text = day.dayOfMonth.toString(),
                                style = MaterialTheme.typography.labelMedium,
                                fontWeight = if (day == ui.today) FontWeight.Bold else FontWeight.Normal,
                                color = if (day == ui.today) colors.accent else colors.ink,
                            )
                            if (tally.total > 0) {
                                Text(
                                    text = tally.total.toString(),
                                    style = MaterialTheme.typography.labelSmall,
                                    color = colors.muted,
                                )
                            }
                        }
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(Space.inline), verticalAlignment = Alignment.CenterVertically) {
                    LegendDot(colors.accent, stringResource(R.string.home_week_events))
                    LegendDot(colors.warning, stringResource(R.string.home_week_due))
                    LegendDot(colors.danger, stringResource(R.string.home_week_overdue))
                }
            }
        }
    }
}

@Composable
private fun LegendDot(color: Color, label: String) {
    val colors = LocalBasaColors.current
    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.heading)) {
        Box(Modifier.size(8.dp).background(color, RoundedCornerShape(2.dp)))
        Text(label, style = MaterialTheme.typography.labelSmall, color = colors.secondary)
    }
}

@Composable
private fun BalanceSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val counts = remember(ui.workspace.tasks, ui.workspace.personal.tasks, ui.today) {
        balanceCounts(ui.workspace, ui.today)
    }
    val failure = ui.workspace.personalFailure ?: ui.workspace.tasksFailure
    val combine = ui.templateMode
    SectionHeading(stringResource(R.string.home_section_balance), stringResource(R.string.home_all_tasks)) {
        ui.navigator.showTasks(TaskFilter())
    }
    HomeCard {
        Column(modifier = Modifier.fillMaxWidth().padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.heading)) {
            if (failure != null) {
                Text(failure, color = colors.danger, style = MaterialTheme.typography.bodySmall)
            }
            if (counts.open == 0) {
                if (failure == null) {
                    Text(stringResource(R.string.home_balance_no_tasks), color = colors.secondary, style = MaterialTheme.typography.bodyMedium)
                }
            } else {
                val values = counts.groupValues(combine)
                val labels = if (combine) listOf(
                    stringResource(R.string.home_balance_overdue),
                    stringResource(R.string.home_balance_today),
                    stringResource(R.string.home_balance_next_days),
                    stringResource(R.string.home_balance_later),
                ) else listOf(
                    stringResource(R.string.home_balance_overdue),
                    stringResource(R.string.home_balance_today),
                    stringResource(R.string.home_balance_this_week),
                    stringResource(R.string.home_balance_later_only),
                    stringResource(R.string.home_balance_no_date),
                )
                val palette = listOf(colors.danger, colors.accent, colors.warning, colors.muted, colors.lineStrong)
                if (options.bars) {
                    Row(
                        modifier = Modifier.fillMaxWidth().height(12.dp).semantics { contentDescription = balanceLabel(labels, values) },
                        horizontalArrangement = Arrangement.spacedBy(Space.line),
                    ) {
                        for (i in values.indices) {
                            if (values[i] <= 0) continue
                            Box(
                                modifier = Modifier
                                    .weight(values[i].toFloat())
                                    .fillMaxSize()
                                    .background(palette[i], RoundedCornerShape(2.dp)),
                            )
                        }
                    }
                } else {
                    val unit = ((counts.open + 79) / 80).coerceAtLeast(1)
                    Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                        Row(
                            modifier = Modifier.fillMaxWidth().semantics { contentDescription = balanceLabel(labels, values) },
                            horizontalArrangement = Arrangement.spacedBy(Space.line),
                        ) {
                            for (i in values.indices) {
                                if (values[i] <= 0) continue
                                repeat((values[i] + unit - 1) / unit) {
                                    Box(Modifier.size(10.dp).background(palette[i], RoundedCornerShape(2.dp)))
                                }
                            }
                        }
                        if (unit > 1) {
                            Text(
                                text = stringResource(R.string.home_balance_each_square, unit),
                                style = MaterialTheme.typography.labelSmall,
                                color = colors.muted,
                            )
                        }
                    }
                }
                Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                    for (i in values.indices) {
                        if (values[i] <= 0) continue
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.heading)) {
                            Box(Modifier.size(8.dp).background(palette[i], RoundedCornerShape(2.dp)))
                            Text(labels[i], modifier = Modifier.weight(1f), style = MaterialTheme.typography.bodySmall, color = colors.secondary)
                            Text(values[i].toString(), style = MaterialTheme.typography.bodySmall, fontWeight = FontWeight.Medium, color = colors.ink)
                        }
                    }
                }
                if (combine) {
                    val dueThrough = ui.today.plusDays(6)
                    val dueCount = counts.open - counts.later - counts.undated
                    val through = formatDate(dueThrough, R.string.home_short_date_pattern)
                    Text(
                        text = stringResource(R.string.home_balance_summary, counts.open, dueCount, through),
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.muted,
                    )
                }
            }
        }
    }
}

private fun balanceLabel(labels: List<String>, values: List<Int>): String =
    labels.indices.filter { values[it] > 0 }.joinToString(", ") { "${labels[it]} ${values[it]}" }

@Composable
private fun PagesSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val metric = options.metric
    val title = when (metric) {
        HomeMetric.EDITED -> stringResource(R.string.home_pages_edited_title)
        HomeMetric.CREATED -> stringResource(R.string.home_pages_created_title)
        HomeMetric.NOTES -> stringResource(R.string.home_pages_notes_title)
    }
    SectionHeading(title)
    when (val state = ui.mirrorState) {
        HomeMirrorState.Loading -> HomeCard {
            Text(stringResource(R.string.home_loading_agenda), modifier = Modifier.padding(vertical = Space.row), color = colors.secondary)
        }
        is HomeMirrorState.Failed -> HomeCard {
            Column(modifier = Modifier.padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                Text(stringResource(R.string.home_pages_read_failed), color = colors.danger)
                TextLink(stringResource(R.string.home_retry), onClick = ui.retryMirror)
            }
        }
        is HomeMirrorState.Ready -> {
            val weekStart = (ui.agendaState as? HomeAgendaState.Ready)?.agenda?.weekStart ?: DayOfWeek.MONDAY
            HomeCard {
                BoxWithConstraints(modifier = Modifier.fillMaxWidth().padding(vertical = Space.row)) {
                    val roomDp = maxWidth.value
                    val span = pageChartSpan(roomDp, options.bars)
                    val window = pageWindow(state.mirror.counts(metric), ui.today, weekStart, span)
                    Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                        if (window.busiest == 0) {
                            Text(
                                text = stringResource(R.string.home_pages_no_activity, window.span),
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.secondary,
                            )
                        } else {
                            val summary = pagesSummary(metric, window)
                            Text(summary, style = MaterialTheme.typography.bodySmall, color = colors.secondary)
                            if (options.bars) {
                                PagesBars(window, metric, summary, ui.today)
                            } else {
                                PagesGrid(window, metric, summary)
                            }
                            if (!options.bars) {
                                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(Space.heading)) {
                                    Text(stringResource(R.string.home_pages_square_hint), style = MaterialTheme.typography.labelSmall, color = colors.muted)
                                    Spacer(Modifier.weight(1f))
                                    Text(stringResource(R.string.home_pages_less), style = MaterialTheme.typography.labelSmall, color = colors.muted)
                                    repeat(4) { level ->
                                        Box(
                                            Modifier.size(10.dp).background(
                                                if (level == 0) colors.ink.copy(alpha = if (colors.dark) 0.06f else 0.06f)
                                                else colors.accent.copy(alpha = 0.25f + (level - 1) * 0.25f),
                                                RoundedCornerShape(2.dp),
                                            ),
                                        )
                                    }
                                    Text(stringResource(R.string.home_pages_more), style = MaterialTheme.typography.labelSmall, color = colors.muted)
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun pagesSummary(metric: HomeMetric, window: HomePageWindow): String {
    val last7 = window.lastSeven
    val total = window.total
    val span = window.span
    return when (metric) {
        HomeMetric.EDITED -> stringResource(R.string.home_pages_summary_edited, last7, total, span)
        HomeMetric.CREATED -> stringResource(R.string.home_pages_summary_created, last7, total, span)
        HomeMetric.NOTES -> stringResource(R.string.home_pages_summary_notes, last7, total, span)
    }
}

@Composable
private fun pagesPhrase(metric: HomeMetric, count: Int): String = when (metric) {
    HomeMetric.NOTES -> if (count == 1) stringResource(R.string.home_pages_phrase_one_note) else stringResource(R.string.home_pages_phrase_many_notes, count)
    else -> if (count == 1) stringResource(R.string.home_pages_phrase_one_page) else stringResource(R.string.home_pages_phrase_many_pages, count)
}

@Composable
private fun PagesGrid(window: HomePageWindow, metric: HomeMetric, summary: String) {
    val colors = LocalBasaColors.current
    Row(modifier = Modifier.fillMaxWidth().height(104.dp)) {
        Column(modifier = Modifier.width(22.dp).fillMaxHeight()) {
            for (row in 0 until 7) {
                val day = window.first.plusDays(row.toLong())
                Box(modifier = Modifier.weight(1f), contentAlignment = Alignment.CenterStart) {
                    if (row == 0 || row == 2 || row == 4) {
                        Text(
                            text = weekdayShort(day),
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.muted,
                            maxLines = 1,
                        )
                    }
                }
            }
        }
        Canvas(
            modifier = Modifier
                .weight(1f)
                .fillMaxHeight()
                .semantics { contentDescription = summary },
        ) {
            val gap = 2.dp.toPx()
            val cellWidth = ((size.width - gap * (window.span - 1)) / window.span).coerceAtLeast(2.dp.toPx())
            val rowHeight = size.height / 7f
            val cell = minOf(cellWidth, rowHeight - gap * 2f).coerceAtLeast(1.dp.toPx())
            for (col in 0 until window.span) {
                for (row in 0 until 7) {
                    val index = col * 7 + row
                    val count = window.days.getOrElse(index) { 0 }
                    val level = pageLevel(count, window.busiest)
                    val color = if (level == 0) colors.ink.copy(alpha = if (colors.dark) 0.06f else 0.06f)
                    else colors.accent.copy(alpha = 0.25f + (level - 1) * 0.25f)
                    val x = col * (cellWidth + gap)
                    val y = row * rowHeight + (rowHeight - cell) / 2f
                    drawRoundRect(
                        color = color,
                        topLeft = Offset(x, y),
                        size = Size(cell, cell),
                        cornerRadius = CornerRadius(2.dp.toPx(), 2.dp.toPx()),
                    )
                }
            }
        }
    }
}

@Composable
private fun PagesBars(window: HomePageWindow, metric: HomeMetric, summary: String, today: LocalDate) {
    val colors = LocalBasaColors.current
    val maxWeek = window.weeks.maxOrNull()?.coerceAtLeast(1) ?: 1
    val firstLabel = formatDate(window.first, R.string.home_short_date_pattern)
    val lastDay = minOf(window.first.plusDays(window.span * 7L - 1), today)
    val lastLabel = formatDate(lastDay, R.string.home_short_date_pattern)
    Canvas(
        modifier = Modifier
            .fillMaxWidth()
            .height(96.dp)
            .semantics { contentDescription = summary },
    ) {
        val gap = 3.dp.toPx()
        val width = (size.width - gap * (window.span - 1)) / window.span
        for (col in 0 until window.span) {
            val count = window.weeks.getOrElse(col) { 0 }
            val barHeight = if (count == 0) 2.dp.toPx() else ((count.toFloat() / maxWeek) * size.height).coerceAtLeast(3.dp.toPx())
            val x = col * (width + gap)
            drawRoundRect(
                color = if (count == 0) colors.ink.copy(alpha = 0.06f) else colors.accent,
                topLeft = Offset(x, size.height - barHeight),
                size = Size(width, barHeight),
                cornerRadius = CornerRadius(2.dp.toPx(), 2.dp.toPx()),
            )
        }
    }
    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Text(firstLabel, style = MaterialTheme.typography.labelSmall, color = colors.muted)
        Text(lastLabel, style = MaterialTheme.typography.labelSmall, color = colors.muted)
    }
}

@Composable
private fun RhythmSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val metric = options.metric
    val state = ui.mirrorState
    SectionHeading(stringResource(R.string.home_rhythm_title))
    HomeCard {
        Column(modifier = Modifier.fillMaxWidth().padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.row)) {
            RhythmInboxRow(ui)
            RowDivider()
            when (state) {
                HomeMirrorState.Loading -> Text(stringResource(R.string.home_loading_agenda), color = colors.secondary)
                is HomeMirrorState.Failed -> Column(verticalArrangement = Arrangement.spacedBy(Space.heading)) {
                    Text(stringResource(R.string.home_pages_read_failed), color = colors.danger)
                    TextLink(stringResource(R.string.home_retry), onClick = ui.retryMirror)
                }
                is HomeMirrorState.Ready -> {
                    val weekStart = (ui.agendaState as? HomeAgendaState.Ready)?.agenda?.weekStart ?: DayOfWeek.MONDAY
                    val window = pageWindow(state.mirror.counts(metric), ui.today, weekStart, HOME_MIRROR_WEEKS)
                    if (window.lastSeven == 0) {
                        val empty = when (metric) {
                            HomeMetric.EDITED -> stringResource(R.string.home_rhythm_empty_edited)
                            HomeMetric.CREATED -> stringResource(R.string.home_rhythm_empty_created)
                            HomeMetric.NOTES -> stringResource(R.string.home_rhythm_empty_notes)
                        }
                        Text(empty, style = MaterialTheme.typography.bodyMedium, color = colors.secondary)
                    } else {
                        val summary = when (metric) {
                            HomeMetric.EDITED -> stringResource(R.string.home_rhythm_summary_edited, window.lastSeven, window.total, window.span)
                            HomeMetric.CREATED -> stringResource(R.string.home_rhythm_summary_created, window.lastSeven, window.total, window.span)
                            HomeMetric.NOTES -> stringResource(R.string.home_rhythm_summary_notes, window.lastSeven, window.total, window.span)
                        }
                        val maxDay = window.recent.maxOrNull()?.coerceAtLeast(1) ?: 1
                        Row(
                            modifier = Modifier.fillMaxWidth().semantics { contentDescription = summary },
                            horizontalArrangement = Arrangement.spacedBy(Space.line),
                            verticalAlignment = Alignment.Bottom,
                        ) {
                            for (index in 0 until 7) {
                                val day = ui.today.minusDays((6 - index).toLong())
                                val count = window.recent[index]
                                Column(
                                    modifier = Modifier.weight(1f),
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                    verticalArrangement = Arrangement.spacedBy(Space.line),
                                ) {
                                    Box(
                                        modifier = Modifier.fillMaxWidth().height(if (options.bars) 56.dp else 32.dp),
                                        contentAlignment = Alignment.BottomCenter,
                                    ) {
                                        if (options.bars) {
                                            Box(
                                                Modifier
                                                    .width(14.dp)
                                                    .height((56 * count / maxDay).coerceAtLeast(if (count > 0) 4 else 0).dp)
                                                    .background(if (count > 0) colors.accent else colors.ink.copy(alpha = 0.06f), RoundedCornerShape(2.dp)),
                                            )
                                        } else {
                                            val marks = if (count == 0) 0 else ((count + maxDay - 1) / maxDay).coerceAtLeast(1)
                                            Column(verticalArrangement = Arrangement.spacedBy(Space.line), horizontalAlignment = Alignment.CenterHorizontally) {
                                                repeat(marks.coerceAtMost(3)) {
                                                    Box(Modifier.size(7.dp).background(colors.accent, RoundedCornerShape(1.5.dp)))
                                                }
                                            }
                                        }
                                    }
                                    Text(weekdayShort(day), style = MaterialTheme.typography.labelSmall, color = colors.muted, maxLines = 1)
                                }
                            }
                        }
                        Text(summary, style = MaterialTheme.typography.bodySmall, color = colors.secondary)
                    }
                }
            }
        }
    }
}

@Composable
private fun RhythmInboxRow(ui: HomeUi) {
    val colors = LocalBasaColors.current
    val ready = ui.workspace.inboxReady
    val unread = ui.workspace.unreadInbox
    val latest = remember(ui.workspace.agentChanges) { ui.workspace.agentChanges.maxByOrNull { it.tMs } }
    val parts = ArrayList<String>()
    parts.add(stringResource(R.string.home_inbox))
    if (ready && latest != null) {
        parts.add(
            stringResource(
                R.string.home_rhythm_inbox_detail_change,
                latest.title.ifEmpty { latest.path.ifEmpty { stringResource(R.string.home_untitled) } },
                latest.writer,
            ),
        )
    } else if (ready) {
        parts.add(stringResource(R.string.home_rhythm_inbox_detail_none))
    }
    val label = if (ready) stringResource(R.string.home_rhythm_inbox_label, parts.getOrElse(0) { "" }, stringResource(R.string.home_rhythm_inbox_unread, unread), parts.getOrElse(1) { "" })
    else parts[0]
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable { ui.navigator.select(Tab.Inbox) }
            .semantics { contentDescription = label },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_inbox),
            contentDescription = null,
            tint = colors.secondary,
            modifier = Modifier.size(20.dp),
        )
        Text(
            text = if (ui.workspace.inboxFailure != null) stringResource(R.string.home_activity_failed)
            else if (ready) parts.joinToString(" · ") else stringResource(R.string.home_inbox),
            modifier = Modifier.weight(1f),
            style = MaterialTheme.typography.bodySmall,
            color = if (ui.workspace.inboxFailure != null) colors.danger else colors.ink,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
        )
        if (ready && unread > 0) {
            Text(
                text = unread.toString(),
                modifier = Modifier.background(colors.accent, RoundedCornerShape(8.dp))
                    .padding(horizontal = Space.heading, vertical = Space.line),
                style = MaterialTheme.typography.labelSmall,
                color = LocalBasaColors.current.canvas,
            )
        }
        ChevronRight(colors.muted)
    }
}

@Composable
private fun FocusSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val state = ui.agendaState
    val title = stringResource(R.string.home_focus_today)
    if (state !is HomeAgendaState.Ready) {
        SectionHeading(title)
        CalendarStateCard(ui, state) {}
        return
    }
    val (tasks, events) = focusParts(ui.workspace, state.agenda, ui.today)
    val tally = tallyOf(tasks + events, ui.today, ui.today)
    SectionHeading(
        title,
        stringResource(R.string.home_calendar),
        also = stringResource(R.string.home_all_tasks) to { ui.navigator.showTasks(TaskFilter()) },
    ) { ui.navigator.showCalendar(ui.today) }
    HomeCard {
        Column(modifier = Modifier.fillMaxWidth().padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.heading)) {
            CalendarFailureHint(ui, state.agenda.failure)
            if (tally.total > 0) {
                Text(tallyLabel(tally), style = MaterialTheme.typography.labelMedium, color = colors.secondary)
            }
            if (tasks.isEmpty() && events.isEmpty()) {
                Text(stringResource(R.string.home_brief_none), color = colors.secondary, style = MaterialTheme.typography.bodyMedium)
            } else {
                if (tasks.isNotEmpty()) {
                    val shown = tasks.take(options.limit)
                    for ((index, item) in shown.withIndex()) {
                        DayItemRow(ui.workspace, ui.navigator, item)
                        if (index != shown.lastIndex) RowDivider(DayRowInset)
                    }
                    val left = tasks.size - shown.size
                    if (left > 0) {
                        TextLink(stringResource(R.string.home_more_tasks, left), Modifier.fillMaxWidth().padding(start = DayRowInset)) {
                            ui.navigator.showTasks(TaskFilter())
                        }
                    }
                }
                if (tasks.isNotEmpty() && events.isNotEmpty()) RowDivider()
                if (events.isNotEmpty()) {
                    val shown = events.take(options.limit)
                    for ((index, item) in shown.withIndex()) {
                        DayItemRow(ui.workspace, ui.navigator, item)
                        if (index != shown.lastIndex) RowDivider(DayRowInset)
                    }
                    val left = events.size - shown.size
                    if (left > 0) {
                        TextLink(stringResource(R.string.home_more_events, left), Modifier.fillMaxWidth().padding(start = DayRowInset)) {
                            ui.navigator.showCalendar(ui.today)
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun tallyLabel(tally: HomeDayTally): String {
    val parts = ArrayList<String>()
    if (tally.overdue > 0) parts.add(stringResource(R.string.home_planner_overdue, tally.overdue))
    if (tally.due > 0) parts.add(stringResource(R.string.home_planner_due, tally.due))
    if (tally.events > 0) parts.add(stringResource(R.string.home_planner_events, tally.events))
    return parts.joinToString(" · ")
}

@Composable
private fun OutlookSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val state = ui.agendaState
    val title = stringResource(R.string.home_section_outlook)
    if (state !is HomeAgendaState.Ready) {
        SectionHeading(title)
        CalendarStateCard(ui, state) {}
        return
    }
    val agenda = state.agenda
    val tallies = weekTallies(ui.workspace, agenda, ui.today)
    val ahead = outlookAhead(ui.workspace, agenda, ui.today, ui.zone)
    SectionHeading(title, stringResource(R.string.home_calendar)) { ui.navigator.showCalendar() }
    HomeCard {
        Column(modifier = Modifier.fillMaxWidth().padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.heading)) {
            CalendarFailureHint(ui, agenda.failure)
            BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
                val wide = maxWidth >= 420.dp
                Row(
                    modifier = if (wide) Modifier.fillMaxWidth() else Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(Space.line),
                ) {
                    for ((index, tally) in tallies.withIndex()) {
                        val day = ui.today.plusDays(index.toLong())
                        val label = weekDayLabel(day, tally, ui.today)
                        val weight = if (wide) Modifier.weight(1f) else Modifier.width(56.dp)
                        Column(
                            modifier = weight
                                .heightIn(min = 48.dp)
                                .clip(RoundedCornerShape(12.dp))
                                .background(if (day == ui.today) colors.accent.copy(alpha = 0.10f) else Color.Transparent)
                                .clickable { ui.navigator.showCalendar(day) }
                                .semantics { contentDescription = label }
                                .padding(vertical = Space.heading, horizontal = Space.line),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(Space.line),
                        ) {
                            Text(
                                text = if (index == 0) stringResource(R.string.home_today) else weekdayShort(day),
                                style = MaterialTheme.typography.labelSmall,
                                color = if (day == ui.today) colors.accent else colors.muted,
                                maxLines = 1,
                            )
                            Text(
                                text = day.dayOfMonth.toString(),
                                style = MaterialTheme.typography.bodyMedium,
                                fontWeight = FontWeight.SemiBold,
                                color = if (day == ui.today) colors.accent else colors.ink,
                            )
                            if (tally.overdue > 0) TallyBadge(tally.overdue.toString(), colors.danger, colors.danger.copy(alpha = 0.12f))
                            if (tally.due > 0) TallyBadge(tally.due.toString(), colors.accent, colors.accent.copy(alpha = 0.14f))
                            if (tally.events > 0) TallyBadge(tally.events.toString(), colors.ink, colors.ink.copy(alpha = 0.08f))
                        }
                    }
                }
            }
            if (ahead.isNotEmpty()) {
                RowDivider()
                val shown = ahead.take(options.limit)
                Column(modifier = Modifier.fillMaxWidth()) {
                    for ((index, item) in shown.withIndex()) {
                        val day = dayOfItem(item, ui.today, ui.zone)
                        Text(
                            text = if (day == ui.today.plusDays(1)) stringResource(R.string.home_tomorrow) else dayLabel(day, ui.today),
                            modifier = Modifier.padding(top = if (index == 0) 0.dp else Space.row),
                            style = MaterialTheme.typography.labelSmall,
                            color = colors.muted,
                        )
                        DayItemRow(ui.workspace, ui.navigator, item)
                        if (index != shown.lastIndex) RowDivider(DayRowInset)
                    }
                }
                val left = ahead.size - shown.size
                if (left > 0) {
                    val nextDay = dayOfItem(ahead[shown.size], ui.today, ui.zone)
                    TextLink(stringResource(R.string.home_more_count, left), Modifier.fillMaxWidth().padding(start = DayRowInset)) {
                        ui.navigator.showCalendar(nextDay)
                    }
                }
            }
        }
    }
}

@Composable
private fun TallyBadge(text: String, ink: Color, ground: Color) {
    Text(
        text = text,
        modifier = Modifier.background(ground, RoundedCornerShape(4.dp)).padding(horizontal = Space.heading, vertical = Space.line),
        style = MaterialTheme.typography.labelSmall,
        color = ink,
        maxLines = 1,
    )
}

private fun dayOfItem(item: DayItem, today: LocalDate, zone: ZoneId): LocalDate = when (item) {
    is DayItem.Event -> agendaEventStartDay(item.start, item.allDay, zone).let { if (it.isBefore(today)) today else it }
    is DayItem.Task -> dayItemDue(item)?.let { runCatching { LocalDate.parse(it) }.getOrNull() } ?: today
    is DayItem.Page -> item.first
}

@Composable
private fun BriefSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val state = ui.agendaState
    val title = stringResource(R.string.home_section_brief)
    if (state !is HomeAgendaState.Ready) {
        SectionHeading(title)
        CalendarStateCard(ui, state) {}
        return
    }
    val agenda = state.agenda
    val todayItems = briefTasks(ui.workspace, agenda, ui.today, ui.today)
    val tomorrow = ui.today.plusDays(1)
    val tomorrowItems = briefTasks(ui.workspace, agenda, tomorrow, ui.today)
    val (first, second) = briefShare(options.limit, todayItems.size, tomorrowItems.size)
    SectionHeading(title, stringResource(R.string.home_calendar)) { ui.navigator.showCalendar(ui.today) }
    HomeCard {
        Column(modifier = Modifier.fillMaxWidth().padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.row)) {
            CalendarFailureHint(ui, agenda.failure)
            BriefGroup(ui, todayItems, first, ui.today, stringResource(R.string.home_today), stringResource(R.string.home_brief_none))
            RowDivider()
            BriefGroup(ui, tomorrowItems, second, tomorrow, stringResource(R.string.home_tomorrow), stringResource(R.string.home_brief_tomorrow_none))
        }
    }
}

@Composable
private fun BriefGroup(
    ui: HomeUi,
    items: List<DayItem>,
    limit: Int,
    day: LocalDate,
    title: String,
    emptyText: String,
) {
    val colors = LocalBasaColors.current
    Column(modifier = Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.line)) {
        Text(title, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.SemiBold, color = colors.secondary)
        if (items.isEmpty()) {
            Text(emptyText, style = MaterialTheme.typography.bodySmall, color = colors.muted)
        } else {
            val shown = items.take(limit)
            for ((index, item) in shown.withIndex()) {
                DayItemRow(ui.workspace, ui.navigator, item)
                if (index != shown.lastIndex) RowDivider(DayRowInset)
            }
            val left = items.size - shown.size
            if (left > 0) {
                TextLink(
                    stringResource(R.string.home_more_count, left),
                    Modifier.fillMaxWidth().padding(start = DayRowInset, top = Space.heading),
                ) { ui.navigator.showCalendar(day) }
            }
        }
    }
}

@Composable
private fun BoardSection(ui: HomeUi, options: HomeOptions) {
    val colors = LocalBasaColors.current
    val state = ui.agendaState
    val title = stringResource(R.string.home_section_board)
    if (state !is HomeAgendaState.Ready) {
        SectionHeading(title)
        CalendarStateCard(ui, state) {}
        return
    }
    val agenda = state.agenda
    val days = (0..6).map { ui.today.plusDays(it.toLong()) }
    val tallies = days.map { day -> tallyOf(plannerItemsForDay(ui.workspace, agenda, day, ui.today), day, ui.today) }
    val aggregate = tallies.fold(HomeDayTally()) { acc, t -> HomeDayTally(acc.events + t.events, acc.due + t.due, acc.overdue + t.overdue) }
    SectionHeading(title, stringResource(R.string.home_calendar)) { ui.navigator.showCalendar() }
    HomeCard {
        Column(modifier = Modifier.fillMaxWidth().padding(vertical = Space.row), verticalArrangement = Arrangement.spacedBy(Space.heading)) {
            CalendarFailureHint(ui, agenda.failure)
            if (aggregate.total > 0) {
                Text(tallyLabel(aggregate), style = MaterialTheme.typography.labelMedium, color = colors.secondary)
            }
            BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
                val columns = maxWidth >= 760.dp
                if (columns) {
                    Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(Space.group)) {
                        for ((index, day) in days.withIndex()) {
                            BoardDay(ui, options, day, tallies[index], Modifier.weight(1f))
                        }
                    }
                } else {
                    Column(modifier = Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.group)) {
                        for ((index, day) in days.withIndex()) {
                            if (index > 0) RowDivider()
                            BoardDay(ui, options, day, tallies[index], Modifier.fillMaxWidth())
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun BoardDay(ui: HomeUi, options: HomeOptions, day: LocalDate, tally: HomeDayTally, modifier: Modifier) {
    val colors = LocalBasaColors.current
    val agenda = (ui.agendaState as? HomeAgendaState.Ready)?.agenda ?: return
    val items = plannerItemsForDay(ui.workspace, agenda, day, ui.today)
    Column(modifier = modifier, verticalArrangement = Arrangement.spacedBy(Space.line)) {
        Row(
            modifier = Modifier.fillMaxWidth().clickable { ui.navigator.showCalendar(day) },
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = dayLabel(day, ui.today),
                modifier = Modifier.weight(1f),
                style = MaterialTheme.typography.labelMedium,
                fontWeight = FontWeight.SemiBold,
                color = if (day == ui.today) colors.accent else colors.ink,
            )
            if (tally.total > 0) {
                Text(
                    text = tallyLabel(tally),
                    style = MaterialTheme.typography.labelSmall,
                    color = colors.muted,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        if (items.isEmpty()) {
            Text(stringResource(R.string.home_board_clear), style = MaterialTheme.typography.bodySmall, color = colors.muted)
        } else {
            val shown = items.take(options.limit)
            for ((index, item) in shown.withIndex()) {
                DayItemRow(ui.workspace, ui.navigator, item)
                if (index != shown.lastIndex) RowDivider(DayRowInset)
            }
            val left = items.size - shown.size
            if (left > 0) {
                TextLink(
                    stringResource(R.string.home_more_count, left),
                    Modifier.fillMaxWidth().padding(start = DayRowInset, top = Space.heading),
                ) { ui.navigator.showCalendar(day) }
            }
        }
    }
}

@Composable
private fun dayLabel(day: LocalDate, today: LocalDate): String = when {
    day == today -> stringResource(R.string.home_today)
    day == today.plusDays(1) -> stringResource(R.string.home_tomorrow)
    day == today.minusDays(1) -> stringResource(R.string.home_yesterday)
    else -> formatDate(day, R.string.home_short_date_pattern)
}

@Composable
private fun weekDayLabel(day: LocalDate, tally: HomeDayTally, today: LocalDate): String {
    val date = formatDate(day, R.string.home_short_date_pattern)
    val parts = ArrayList<String>()
    if (tally.events > 0) parts.add(if (tally.events == 1) stringResource(R.string.home_week_day_event_one) else stringResource(R.string.home_week_day_events, tally.events))
    if (tally.due > 0) parts.add(stringResource(R.string.home_week_day_due, tally.due))
    if (tally.overdue > 0) parts.add(stringResource(R.string.home_week_day_overdue, tally.overdue))
    return if (parts.isEmpty()) date else stringResource(R.string.home_week_day_label, date, parts.joinToString(", "))
}

@Composable
private fun weekdayShort(day: LocalDate): String {
    val pattern = stringResource(R.string.home_weekday_short_pattern)
    return remember(day, pattern, Locale.getDefault()) {
        DateTimeFormatter.ofPattern(pattern, Locale.getDefault()).format(day)
    }
}

@Composable
private fun formatDate(day: LocalDate, patternRes: Int): String {
    val pattern = stringResource(patternRes)
    return remember(day, pattern, Locale.getDefault()) {
        DateTimeFormatter.ofPattern(pattern, Locale.getDefault()).format(day)
    }
}
