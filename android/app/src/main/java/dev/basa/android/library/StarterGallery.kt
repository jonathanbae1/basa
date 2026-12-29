package dev.basa.android.library

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredHeight
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.command
import dev.basa.android.app.newPageId
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.underBars
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.BasaTextField
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.surfaceCard
import java.util.TimeZone
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONObject
import uniffi.basa_ffi.FfiPageKind

@Composable
fun StarterGallery(workspace: Workspace, navigator: Navigator) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    var starters by remember { mutableStateOf<List<StarterEntry>?>(null) }
    var starterFailure by remember { mutableStateOf<String?>(null) }
    var starterRetry by remember { mutableIntStateOf(0) }
    var templates by remember { mutableStateOf<List<PersonalTemplate>?>(null) }
    var templateFailure by remember { mutableStateOf<String?>(null) }
    var templateRetry by remember { mutableIntStateOf(0) }
    var expanded by rememberSaveable { mutableStateOf(false) }
    var category by rememberSaveable { mutableStateOf<String?>(null) }
    var categoryMenu by remember { mutableStateOf(false) }
    var previewId by rememberSaveable { mutableStateOf<String?>(null) }
    var sheetOpen by rememberSaveable { mutableStateOf(false) }
    var sheetTemplateId by rememberSaveable { mutableStateOf<String?>(null) }

    LaunchedEffect(starterRetry) {
        starterFailure = null
        starters = null
        try {
            starters = starterCatalog(context)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            starterFailure = workspace.message(error)
        }
    }

    LaunchedEffect(workspace.generation, templateRetry) {
        templateFailure = null
        try {
            templates = workspace.perform { vault -> personalTemplates(vault) }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            templateFailure = workspace.message(error)
        }
    }

    LaunchedEffect(sheetOpen, sheetTemplateId, templates) {
        val id = sheetTemplateId
        val loaded = templates
        if (sheetOpen && id != null && loaded != null && loaded.none { it.id == id }) {
            sheetOpen = false
            sheetTemplateId = null
        }
    }

    LazyColumn(
        modifier = Modifier.fillMaxSize().canvasBackground(),
        contentPadding = underBars(PaddingValues(start = Space.screen, end = Space.screen, top = Space.heading, bottom = Space.end)),
    ) {
        item(key = "templates") {
            Column {
                val failure = templateFailure
                val loaded = templates
                when {
                    failure != null -> {
                        Text(
                            text = failure,
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                        )
                        TextButton(onClick = { templateRetry++ }, contentPadding = PaddingValues(0.dp)) {
                            Text(stringResource(R.string.library_starter_reload_templates))
                        }
                    }
                    loaded == null -> {
                        DelayedActivityMark(
                            kind = ActivityKind.Waiting,
                            label = stringResource(R.string.library_starter_loading_templates),
                        )
                    }
                    else -> {
                        if (loaded.isNotEmpty()) {
                            SectionLabel(stringResource(R.string.library_starter_your_templates))
                            val visible = if (expanded) loaded else loaded.take(3)
                            for (template in visible) {
                                val databaseTitle = template.databaseId?.let { id ->
                                    workspace.pages.firstOrNull { it.id == id }?.title?.takeIf { it.isNotBlank() }
                                        ?: context.getString(R.string.library_starter_database_unavailable)
                                }
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(Space.inline),
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .defaultMinSize(minHeight = 48.dp)
                                        .clickable(
                                            onClickLabel = context.getString(R.string.library_starter_create_hint),
                                        ) {
                                            sheetTemplateId = template.id
                                            sheetOpen = true
                                        }
                                        .padding(vertical = Space.row),
                                ) {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(
                                            if (template.databaseId == null) R.drawable.library_ic_copy else R.drawable.foundation_ic_database,
                                        ),
                                        contentDescription = null,
                                        tint = colors.secondary,
                                        modifier = Modifier.size(24.dp),
                                    )
                                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                                        Text(
                                            text = template.page.title.ifBlank {
                                                context.getString(R.string.library_starter_untitled_template)
                                            },
                                            style = MaterialTheme.typography.bodyLarge,
                                            color = colors.ink,
                                            maxLines = 2,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        if (databaseTitle != null) {
                                            Text(
                                                text = databaseTitle,
                                                style = MaterialTheme.typography.bodyMedium,
                                                color = colors.secondary,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                            )
                                        }
                                    }
                                    RowChevron()
                                }
                            }
                            if (loaded.size > 3) {
                                TextButton(onClick = { expanded = !expanded }, contentPadding = PaddingValues(0.dp)) {
                                    Text(
                                        if (expanded) {
                                            stringResource(R.string.library_starter_show_fewer)
                                        } else {
                                            stringResource(R.string.library_starter_show_all, loaded.size)
                                        },
                                    )
                                }
                            }
                        }
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.inline),
                            modifier = Modifier
                                .fillMaxWidth()
                                .defaultMinSize(minHeight = 48.dp)
                                .clickable {
                                    sheetTemplateId = null
                                    sheetOpen = true
                                },
                        ) {
                            Icon(
                                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_add),
                                contentDescription = null,
                                tint = colors.accent,
                                modifier = Modifier.size(24.dp),
                            )
                            Text(
                                text = stringResource(
                                    if (loaded.isEmpty()) R.string.library_starter_make_template else R.string.library_starter_new_template,
                                ),
                                style = MaterialTheme.typography.bodyLarge,
                                fontWeight = FontWeight.Medium,
                                color = colors.accent,
                            )
                        }
                    }
                }
            }
        }
        item(key = "divider") {
            HorizontalDivider(
                modifier = Modifier.padding(top = Space.group),
                thickness = 0.5.dp,
                color = colors.line,
            )
        }
        item(key = "collection") {
            val loaded = starters
            val failure = starterFailure
            Column(Modifier.padding(top = Space.group)) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.fillMaxWidth().padding(bottom = Space.heading),
                ) {
                    Text(
                        text = stringResource(R.string.library_starter_collection),
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.ink,
                        modifier = Modifier.weight(1f).semantics { heading() },
                    )
                    if (loaded != null) {
                        val categories = loaded.map { it.category }.distinct().sorted()
                        Box {
                            // Its touch target overflows the heading's line, so the gaps around the heading stay as they are.
                            TextButton(
                                onClick = { categoryMenu = true },
                                contentPadding = PaddingValues(0.dp),
                                modifier = Modifier.height(24.dp).requiredHeight(48.dp),
                            ) {
                                Text(
                                    text = category?.let { starterCategoryName(context, it) }
                                        ?: context.getString(R.string.library_starter_all_categories),
                                )
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.library_ic_expand_more),
                                    contentDescription = null,
                                    modifier = Modifier.offset(x = 18.dp * 6 / 24).size(18.dp),
                                )
                            }
                            BasaDropdownMenu(expanded = categoryMenu, onDismissRequest = { categoryMenu = false }) {
                                for (name in listOf(null) + categories) {
                                    DropdownMenuItem(
                                        text = {
                                            Text(
                                                name?.let { starterCategoryName(context, it) }
                                                    ?: stringResource(R.string.library_starter_all_categories),
                                            )
                                        },
                                        modifier = Modifier.semantics { selected = category == name },
                                        leadingIcon = {
                                            if (category == name) {
                                                Icon(
                                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                                                    contentDescription = null,
                                                    modifier = Modifier.size(20.dp),
                                                )
                                            } else {
                                                Spacer(Modifier.size(20.dp))
                                            }
                                        },
                                        onClick = {
                                            category = name
                                            categoryMenu = false
                                        },
                                    )
                                }
                            }
                        }
                    }
                }
                when {
                    failure != null -> {
                        Column(
                            modifier = Modifier.fillMaxWidth().padding(top = Space.section),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.spacedBy(Space.heading),
                        ) {
                            Text(
                                text = stringResource(R.string.library_starter_unavailable_title),
                                style = MaterialTheme.typography.titleMedium,
                                color = colors.ink,
                                textAlign = TextAlign.Center,
                            )
                            Text(
                                text = failure,
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.secondary,
                                textAlign = TextAlign.Center,
                            )
                            TextButton(onClick = { starterRetry++ }) {
                                Text(stringResource(R.string.library_starter_reload_collection))
                            }
                        }
                    }
                    loaded == null -> {
                        Box(Modifier.fillMaxWidth().padding(top = Space.section), contentAlignment = Alignment.Center) {
                            DelayedActivityMark(
                                kind = ActivityKind.Waiting,
                                label = stringResource(R.string.library_starter_loading_collection),
                            )
                        }
                    }
                    else -> {
                        val activeCategory = category?.takeIf { name -> loaded.any { it.category == name } }
                        val visible = loaded.filter { activeCategory == null || it.category == activeCategory }
                        for ((index, starter) in visible.withIndex()) {
                            Row(
                                verticalAlignment = Alignment.Top,
                                horizontalArrangement = Arrangement.spacedBy(Space.inline),
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable(
                                        onClickLabel = context.getString(
                                            R.string.library_starter_preview_hint,
                                            starter.name,
                                            starter.summary,
                                        ),
                                    ) { previewId = starter.id }
                                    .padding(vertical = Space.row),
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(STARTER_TILE)
                                        .background(colors.accent.copy(alpha = 0.09f), RoundedCornerShape(11.dp)),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(starter.iconRes),
                                        contentDescription = null,
                                        tint = colors.accent,
                                        modifier = Modifier.size(22.dp),
                                    )
                                }
                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        Text(
                                            text = starter.name,
                                            style = MaterialTheme.typography.titleMedium,
                                            fontWeight = FontWeight.SemiBold,
                                            color = colors.ink,
                                            modifier = Modifier.weight(1f),
                                        )
                                        RowChevron()
                                    }
                                    Text(
                                        text = starter.summary,
                                        style = MaterialTheme.typography.bodyMedium,
                                        color = colors.secondary,
                                    )
                                }
                            }
                            if (index != visible.lastIndex) {
                                HorizontalDivider(
                                    modifier = Modifier.padding(start = STARTER_TILE + Space.inline),
                                    thickness = 0.5.dp,
                                    color = colors.line,
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    previewId?.let { starterId ->
        StarterPreview(
            workspace = workspace,
            navigator = navigator,
            starterId = starterId,
            onDismiss = { previewId = null },
        )
    }

    val activeTemplate = sheetTemplateId?.let { id -> templates?.firstOrNull { it.id == id } }
    if (sheetOpen && (sheetTemplateId == null || activeTemplate != null)) {
        TemplateSheet(
            workspace = workspace,
            navigator = navigator,
            template = activeTemplate,
            onDismiss = {
                sheetOpen = false
                sheetTemplateId = null
            },
        )
    }
}

@Composable
private fun TemplateSheet(
    workspace: Workspace,
    navigator: Navigator,
    template: PersonalTemplate?,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val databases = workspace.pages.filter { it.kind == FfiPageKind.DATABASE && it.hasFile }
    var databaseId by rememberSaveable { mutableStateOf<String?>(null) }
    var sourceId by rememberSaveable { mutableStateOf<String?>(null) }
    var title by rememberSaveable { mutableStateOf("") }
    var query by rememberSaveable { mutableStateOf("") }
    var databaseMenu by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var discard by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }

    val name = title.trim()
    val dirty = name.isNotEmpty()
    HoldArrival(navigator, dirty = busy || dirty)

    val canSubmit = when {
        template != null -> template.databaseId == null || databases.any { it.id == template.databaseId }
        sourceId != null -> workspace.pages.any { it.id == sourceId && it.hasFile }
        else -> databaseId != null && name.isNotEmpty()
    }

    fun editTemplate() {
        val active = template ?: return
        if (busy) return
        if (name.isEmpty()) {
            onDismiss()
            navigator.open(active.id)
        } else {
            discard = true
        }
    }

    fun submit() {
        if (busy || !canSubmit) return
        val active = template
        val id = newPageId()
        val now = System.currentTimeMillis()
        val tzOffset = TimeZone.getDefault().getOffset(now) / 60_000
        val commandJson = when {
            active != null -> {
                val fields = JSONObject()
                    .put("id", id)
                    .put("templateId", active.id)
                    .put("parentId", active.databaseId ?: JSONObject.NULL)
                    .put("tzOffsetMinutes", tzOffset)
                if (name.isNotEmpty()) fields.put("title", name)
                command("page.createFromTemplate", fields)
            }
            sourceId != null -> {
                val fields = JSONObject()
                    .put("id", id)
                    .put("pageId", sourceId)
                if (databaseId != null) fields.put("templateFor", databaseId)
                command("page.saveAsTemplate", fields)
            }
            else -> {
                command(
                    "page.createTemplate",
                    JSONObject()
                        .put("id", id)
                        .put("templateFor", databaseId ?: JSONObject.NULL)
                        .put("title", name),
                )
            }
        }
        busy = true
        scope.launch {
            try {
                workspace.execute(listOf(commandJson))
                workspace.application.emitFeedback(Feedback.Success)
                busy = false
                onDismiss()
                navigator.open(id)
            } catch (error: CancellationException) {
                busy = false
                throw error
            } catch (error: Throwable) {
                busy = false
                failure = workspace.message(error)
            }
        }
    }

    BasaSheet(onClose = onDismiss, locked = busy, unsaved = dirty) { close ->
        SheetHeader(
            title = stringResource(
                if (template == null) R.string.library_starter_new_template_title else R.string.library_starter_use_template_title,
            ),
            closeLabel = stringResource(R.string.library_cancel),
            onClose = close,
            closeEnabled = !busy,
            confirm = stringResource(if (template == null) R.string.library_save else R.string.library_create),
            confirmEnabled = !busy && canSubmit,
            onConfirm = { submit() },
        )
        LazyColumn(
            modifier = Modifier.fillMaxWidth().weight(1f),
            contentPadding = PaddingValues(start = Space.screen, end = Space.screen, bottom = Space.end),
        ) {
            if (busy) {
                item(key = "busy") {
                    DelayedActivityMark(kind = ActivityKind.Transfer)
                }
            }
            if (template != null) {
                item(key = "template-fields") {
                    Column {
                        SectionLabel(
                            if (template.page.title.isBlank()) {
                                stringResource(R.string.library_starter_new_page)
                            } else {
                                stringResource(R.string.library_starter_new_page_from, template.page.title)
                            },
                        )
                        Column(
                            modifier = Modifier.fillMaxWidth().surfaceCard().padding(Space.card),
                            verticalArrangement = Arrangement.spacedBy(Space.row),
                        ) {
                            BasaTextField(
                                value = title,
                                onValueChange = { title = it },
                                enabled = !busy,
                                singleLine = true,
                                label = { Text(stringResource(R.string.library_starter_page_title)) },
                                placeholder = {
                                    if (template.page.title.isNotBlank()) Text(template.page.title)
                                },
                                modifier = Modifier.fillMaxWidth(),
                            )
                            if (template.databaseId != null) {
                                Row(horizontalArrangement = Arrangement.spacedBy(Space.inline)) {
                                    Text(
                                        text = stringResource(R.string.library_starter_database),
                                        style = MaterialTheme.typography.bodyLarge,
                                        color = colors.ink,
                                        modifier = Modifier.weight(1f),
                                    )
                                    Text(
                                        text = databases.firstOrNull { it.id == template.databaseId }?.title?.takeIf { it.isNotBlank() }
                                            ?: context.getString(R.string.library_starter_unavailable),
                                        style = MaterialTheme.typography.bodyLarge,
                                        color = colors.secondary,
                                    )
                                }
                            }
                        }
                    }
                }
                item(key = "template-edit") {
                    TextButton(
                        onClick = { editTemplate() },
                        enabled = !busy,
                        contentPadding = PaddingValues(0.dp),
                        modifier = Modifier.padding(top = Space.group),
                    ) {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.library_ic_pencil),
                            contentDescription = null,
                            modifier = Modifier.size(20.dp),
                        )
                        Spacer(Modifier.width(Space.inline))
                        Text(stringResource(R.string.library_starter_edit_template))
                    }
                }
            } else {
                item(key = "template-for") {
                    Column {
                        SectionLabel(stringResource(R.string.library_starter_template_for))
                        Column(Modifier.fillMaxWidth().surfaceCard().padding(horizontal = Space.card)) {
                            Box {
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(Space.inline),
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .defaultMinSize(minHeight = 48.dp)
                                        .clickable(enabled = !busy) { databaseMenu = true }
                                        .padding(vertical = Space.row),
                                ) {
                                    Text(
                                        text = databaseId?.let { id ->
                                            databases.firstOrNull { it.id == id }?.title?.takeIf { it.isNotBlank() }
                                                ?: context.getString(R.string.library_starter_unavailable)
                                        } ?: context.getString(R.string.library_starter_pages),
                                        style = MaterialTheme.typography.bodyLarge,
                                        color = colors.ink,
                                        modifier = Modifier.weight(1f),
                                    )
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.library_ic_expand_more),
                                        contentDescription = null,
                                        tint = colors.secondary,
                                        modifier = Modifier.size(18.dp),
                                    )
                                }
                                BasaDropdownMenu(
                                    expanded = databaseMenu,
                                    onDismissRequest = { databaseMenu = false },
                                ) {
                                    DropdownMenuItem(
                                        text = { Text(stringResource(R.string.library_starter_pages)) },
                                        onClick = {
                                            databaseId = null
                                            sourceId = null
                                            query = ""
                                            databaseMenu = false
                                        },
                                    )
                                    for (database in databases) {
                                        DropdownMenuItem(
                                            text = {
                                                Text(database.title.ifBlank { stringResource(R.string.library_untitled) })
                                            },
                                            onClick = {
                                                databaseId = database.id
                                                sourceId = null
                                                query = ""
                                                databaseMenu = false
                                            },
                                        )
                                    }
                                }
                            }
                            if (databaseId != null) {
                                HorizontalDivider(thickness = 0.5.dp, color = colors.line)
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .defaultMinSize(minHeight = 48.dp)
                                        .selectable(
                                            selected = sourceId == null,
                                            enabled = !busy,
                                            onClick = { sourceId = null },
                                        )
                                        .padding(vertical = Space.row),
                                ) {
                                    Text(
                                        text = stringResource(R.string.library_starter_blank_row),
                                        style = MaterialTheme.typography.bodyLarge,
                                        color = colors.ink,
                                        modifier = Modifier.weight(1f),
                                    )
                                    if (sourceId == null) {
                                        Icon(
                                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                                            contentDescription = null,
                                            tint = colors.accent,
                                            modifier = Modifier.size(20.dp),
                                        )
                                    }
                                }
                                if (sourceId == null) {
                                    BasaTextField(
                                        value = title,
                                        onValueChange = { title = it },
                                        enabled = !busy,
                                        singleLine = true,
                                        label = { Text(stringResource(R.string.library_starter_template_name)) },
                                        modifier = Modifier.fillMaxWidth().padding(bottom = Space.card),
                                    )
                                }
                            }
                        }
                        Text(
                            text = stringResource(R.string.library_starter_template_footer),
                            style = MaterialTheme.typography.bodySmall,
                            color = colors.secondary,
                            modifier = Modifier.padding(top = Space.heading),
                        )
                    }
                }
                item(key = "copy-section") {
                    SectionLabel(
                        stringResource(
                            if (databaseId == null) R.string.library_starter_copy_page else R.string.library_starter_copy_row,
                        ),
                        modifier = Modifier.padding(top = Space.section),
                    )
                }
                val templatesRoot = workspace.pages.firstOrNull {
                    it.kind == FfiPageKind.TEMPLATES && it.parentId == null
                }
                val sources = workspace.pages.filter { page ->
                    page.hasFile &&
                        page.kind == FfiPageKind.PAGE &&
                        (templatesRoot == null || page.parentId != templatesRoot.id) &&
                        (databaseId == null || page.parentId == databaseId) &&
                        (query.isEmpty() || page.title.contains(query, ignoreCase = true))
                }
                if (sources.isNotEmpty() || query.isNotEmpty()) {
                    item(key = "copy-search") {
                        GlassSearchField(
                            value = query,
                            onValueChange = {
                                if (!busy) {
                                    query = it
                                    sourceId = null
                                }
                            },
                            placeholder = stringResource(R.string.library_starter_find_page),
                            clearLabel = stringResource(R.string.library_files_clear_search),
                        )
                    }
                }
                if (sources.isEmpty()) {
                    item(key = "copy-empty") {
                        when {
                            query.isNotEmpty() -> {
                                Text(
                                    text = stringResource(R.string.library_starter_no_matches, query),
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = colors.secondary,
                                    modifier = Modifier.padding(top = Space.row),
                                )
                            }
                            databaseId != null -> {
                                Text(
                                    text = stringResource(R.string.library_starter_no_rows),
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = colors.secondary,
                                )
                            }
                            else -> {
                                Column(
                                    modifier = Modifier.fillMaxWidth(),
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                    verticalArrangement = Arrangement.spacedBy(Space.heading),
                                ) {
                                    Text(
                                        text = stringResource(R.string.library_starter_no_pages),
                                        style = MaterialTheme.typography.titleMedium,
                                        color = colors.ink,
                                        textAlign = TextAlign.Center,
                                    )
                                    Text(
                                        text = stringResource(R.string.library_starter_no_pages_description),
                                        style = MaterialTheme.typography.bodyMedium,
                                        color = colors.secondary,
                                        textAlign = TextAlign.Center,
                                    )
                                    TextButton(onClick = { if (!busy) onDismiss() }) {
                                        Text(stringResource(R.string.library_starter_browse_starters))
                                    }
                                }
                            }
                        }
                    }
                } else {
                    items(sources, key = { it.id }) { page ->
                        Row(
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.inline),
                            modifier = Modifier
                                .fillMaxWidth()
                                .defaultMinSize(minHeight = 48.dp)
                                .selectable(
                                    selected = sourceId == page.id,
                                    enabled = !busy,
                                    onClick = { sourceId = page.id },
                                )
                                .padding(vertical = Space.row),
                        ) {
                            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                                Text(
                                    text = page.title.ifBlank { stringResource(R.string.library_untitled) },
                                    style = MaterialTheme.typography.bodyLarge,
                                    color = colors.ink,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                if (page.parentId != null) {
                                    Text(
                                        text = page.path,
                                        style = MaterialTheme.typography.bodySmall,
                                        color = colors.secondary,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                            }
                            if (sourceId == page.id) {
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                                    contentDescription = null,
                                    tint = colors.accent,
                                    modifier = Modifier.size(20.dp),
                                )
                            }
                        }
                        HorizontalDivider(thickness = 0.5.dp, color = colors.line)
                    }
                }
            }
        }
    }

    if (discard) {
        AlertDialog(
            onDismissRequest = { discard = false },
            title = { Text(stringResource(R.string.library_starter_discard_title)) },
            confirmButton = {
                TextButton(onClick = {
                    discard = false
                    onDismiss()
                    if (template != null) navigator.open(template.id)
                }) {
                    Text(stringResource(R.string.library_starter_discard_action))
                }
            },
            dismissButton = {
                TextButton(onClick = { discard = false }) {
                    Text(stringResource(R.string.library_cancel))
                }
            },
        )
    }

    val problem = failure
    if (problem != null) {
        AlertDialog(
            onDismissRequest = { failure = null },
            title = {
                Text(
                    stringResource(
                        if (template == null) R.string.library_starter_save_failed else R.string.library_starter_create_failed,
                    ),
                )
            },
            text = { Text(problem) },
            confirmButton = {
                TextButton(onClick = { failure = null }) {
                    Text(stringResource(R.string.library_ok))
                }
            },
        )
    }
}

@Composable
private fun SectionLabel(text: String, modifier: Modifier = Modifier) {
    Text(
        text = text,
        style = MaterialTheme.typography.titleMedium,
        fontWeight = FontWeight.SemiBold,
        color = LocalBasaColors.current.ink,
        modifier = modifier.padding(bottom = Space.heading).semantics { heading() },
    )
}

@Composable
fun TemplatePicker(
    workspace: Workspace,
    navigator: Navigator,
    parentId: String?,
    fillId: String?,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    var templates by remember { mutableStateOf<List<PersonalTemplate>?>(null) }
    var starters by remember { mutableStateOf<List<StarterEntry>?>(null) }
    var loadFailure by remember { mutableStateOf<String?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }
    var retry by remember { mutableIntStateOf(0) }

    LaunchedEffect(retry) {
        loadFailure = null
        templates = null
        starters = null
        try {
            val personal = workspace.perform { vault -> personalTemplates(vault) }.filter { it.databaseId == null }
            val catalog = starterCatalog(context)
            templates = personal
            starters = catalog
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            loadFailure = workspace.message(error)
        }
    }

    fun runChoice(work: suspend () -> String?) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                val created = work()
                workspace.application.emitFeedback(Feedback.Success)
                busy = false
                onDismiss()
                if (created != null) navigator.open(created)
            } catch (error: CancellationException) {
                busy = false
                throw error
            } catch (error: Throwable) {
                busy = false
                failure = workspace.message(error)
            }
        }
    }

    BasaSheet(onClose = onDismiss, locked = busy) { close ->
        SheetHeader(
            title = stringResource(
                if (fillId == null) R.string.library_template_create_title else R.string.library_template_fill_title,
            ),
            closeLabel = stringResource(R.string.library_cancel),
            onClose = close,
            closeEnabled = !busy,
            trailing = if (busy) {
                { DelayedActivityMark(kind = ActivityKind.Transfer) }
            } else {
                null
            },
        )
        Box(Modifier.fillMaxWidth().weight(1f)) {
            val problem = loadFailure
            val personal = templates
            val catalog = starters
            when {
                problem != null -> {
                    Column(
                        modifier = Modifier.fillMaxSize().padding(Space.screen),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(Space.group, Alignment.CenterVertically),
                    ) {
                        Text(
                            text = problem,
                            style = MaterialTheme.typography.bodyLarge,
                            color = colors.secondary,
                            textAlign = TextAlign.Center,
                        )
                        GlassButton(stringResource(R.string.library_retry), prominent = true) { retry++ }
                    }
                }
                personal == null || catalog == null -> {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        DelayedActivityMark(
                            kind = ActivityKind.Waiting,
                            label = stringResource(R.string.library_loading),
                        )
                    }
                }
                else -> {
                    LazyColumn(
                        modifier = Modifier.fillMaxSize(),
                        contentPadding = PaddingValues(start = Space.screen, end = Space.screen, bottom = Space.end),
                        verticalArrangement = Arrangement.spacedBy(Space.section),
                    ) {
                        if (personal.isNotEmpty()) {
                            item(key = "personal") {
                                Column {
                                    SectionLabel(stringResource(R.string.library_template_templates_section))
                                    Column(Modifier.fillMaxWidth().surfaceCard().padding(horizontal = Space.card)) {
                                        for ((index, template) in personal.withIndex()) {
                                            PickerRow(
                                                title = template.page.title.ifBlank { stringResource(R.string.library_starter_untitled_template) },
                                                detail = null,
                                                enabled = !busy,
                                            ) {
                                                if (fillId != null) {
                                                    runChoice {
                                                        workspace.fillPage(fillId, JSONObject().put("templateId", template.id))
                                                        null
                                                    }
                                                } else {
                                                    runChoice {
                                                        val id = newPageId()
                                                        val now = System.currentTimeMillis()
                                                        val cmd = command(
                                                            "page.createFromTemplate",
                                                            JSONObject()
                                                                .put("id", id)
                                                                .put("templateId", template.id)
                                                                .put("parentId", parentId ?: JSONObject.NULL)
                                                                .put("tzOffsetMinutes", TimeZone.getDefault().getOffset(now) / 60_000),
                                                        )
                                                        workspace.execute(listOf(cmd))
                                                        id
                                                    }
                                                }
                                            }
                                            if (index != personal.lastIndex) HorizontalDivider(thickness = 0.5.dp, color = colors.line)
                                        }
                                    }
                                }
                            }
                        }
                        item(key = "starters") {
                            Column {
                                SectionLabel(stringResource(R.string.library_template_starters_section))
                                Column(Modifier.fillMaxWidth().surfaceCard().padding(horizontal = Space.card)) {
                                    for ((index, starter) in catalog.withIndex()) {
                                        PickerRow(
                                            title = starter.name,
                                            detail = starter.summary,
                                            enabled = !busy,
                                        ) {
                                            if (fillId != null) {
                                                runChoice {
                                                    val fields = starterFields(context, starter.id)
                                                    workspace.fillPage(fillId, fields)
                                                    null
                                                }
                                            } else {
                                                runChoice {
                                                    createStarter(workspace, context, starter.id, parentId)
                                                }
                                            }
                                        }
                                        if (index != catalog.lastIndex) HorizontalDivider(thickness = 0.5.dp, color = colors.line)
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    val problem = failure
    if (problem != null) {
        AlertDialog(
            onDismissRequest = { failure = null },
            title = { Text(stringResource(R.string.library_template_failed)) },
            text = { Text(problem) },
            confirmButton = {
                TextButton(onClick = { failure = null }) {
                    Text(stringResource(R.string.library_ok))
                }
            },
        )
    }
}

@Composable
private fun PickerRow(
    title: String,
    detail: String?,
    enabled: Boolean,
    onClick: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .defaultMinSize(minHeight = 48.dp)
            .clickable(enabled = enabled, onClick = onClick)
            .padding(vertical = Space.row),
        verticalArrangement = Arrangement.spacedBy(Space.line, Alignment.CenterVertically),
    ) {
        Text(
            text = title,
            style = MaterialTheme.typography.bodyLarge,
            color = if (enabled) colors.ink else colors.muted,
        )
        if (!detail.isNullOrEmpty()) {
            Text(
                text = detail,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.secondary,
            )
        }
    }
}

private val STARTER_TILE = 40.dp
