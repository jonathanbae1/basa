package dev.basa.android.library

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TextField
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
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
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.command
import dev.basa.android.app.newPageId
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.CanvasList
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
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

    CanvasList {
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
                        TextButton(onClick = { templateRetry++ }) {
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
                            Text(
                                text = stringResource(R.string.library_starter_your_templates),
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.SemiBold,
                                color = colors.ink,
                                modifier = Modifier.padding(top = 4.dp, bottom = 4.dp).semantics { heading() },
                            )
                            val visible = if (expanded) loaded else loaded.take(3)
                            for (template in visible) {
                                val databaseTitle = template.databaseId?.let { id ->
                                    workspace.pages.firstOrNull { it.id == id }?.title?.takeIf { it.isNotBlank() }
                                        ?: context.getString(R.string.library_starter_database_unavailable)
                                }
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .defaultMinSize(minHeight = 48.dp)
                                        .clickable(
                                            onClickLabel = context.getString(R.string.library_starter_create_hint),
                                        ) {
                                            sheetTemplateId = template.id
                                            sheetOpen = true
                                        }
                                        .padding(vertical = 6.dp),
                                ) {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(
                                            if (template.databaseId == null) R.drawable.foundation_ic_doc else R.drawable.foundation_ic_database,
                                        ),
                                        contentDescription = null,
                                        tint = colors.secondary,
                                        modifier = Modifier.size(24.dp),
                                    )
                                    Spacer(Modifier.width(12.dp))
                                    Column(Modifier.weight(1f)) {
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
                                                style = MaterialTheme.typography.bodySmall,
                                                color = colors.secondary,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                            )
                                        }
                                    }
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.library_ic_chevron_right),
                                        contentDescription = null,
                                        tint = colors.muted,
                                        modifier = Modifier.size(18.dp),
                                    )
                                }
                            }
                            if (loaded.size > 3) {
                                TextButton(onClick = { expanded = !expanded }) {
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
                            modifier = Modifier
                                .fillMaxWidth()
                                .defaultMinSize(minHeight = 48.dp)
                                .clickable {
                                    sheetTemplateId = null
                                    sheetOpen = true
                                }
                                .padding(vertical = 4.dp),
                        ) {
                            Icon(
                                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_add),
                                contentDescription = null,
                                tint = colors.accent,
                                modifier = Modifier.size(22.dp),
                            )
                            Spacer(Modifier.width(10.dp))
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
                modifier = Modifier.padding(vertical = 8.dp),
                color = colors.line,
            )
        }
        item(key = "collection") {
            val loaded = starters
            val failure = starterFailure
            Column {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text(
                        text = stringResource(R.string.library_starter_collection),
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.SemiBold,
                        color = colors.ink,
                        modifier = Modifier.weight(1f).semantics { heading() },
                    )
                    if (loaded != null) {
                        val categories = loaded.map { it.category }.distinct().sorted()
                        Box {
                            TextButton(onClick = { categoryMenu = true }) {
                                Text(
                                    text = category?.let { starterCategoryName(context, it) }
                                        ?: context.getString(R.string.library_starter_all_categories),
                                )
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.library_ic_expand_more),
                                    contentDescription = null,
                                    modifier = Modifier.size(18.dp),
                                )
                            }
                            DropdownMenu(expanded = categoryMenu, onDismissRequest = { categoryMenu = false }) {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.library_starter_all_categories)) },
                                    onClick = {
                                        category = null
                                        categoryMenu = false
                                    },
                                )
                                for (name in categories) {
                                    DropdownMenuItem(
                                        text = { Text(starterCategoryName(context, name)) },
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
                        Column(Modifier.fillMaxWidth().padding(vertical = 16.dp)) {
                            Text(
                                text = stringResource(R.string.library_starter_unavailable_title),
                                style = MaterialTheme.typography.titleMedium,
                                color = colors.ink,
                                textAlign = TextAlign.Center,
                                modifier = Modifier.fillMaxWidth(),
                            )
                            Text(
                                text = failure,
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.secondary,
                                textAlign = TextAlign.Center,
                                modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
                            )
                            Box(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
                                TextButton(onClick = { starterRetry++ }) {
                                    Text(stringResource(R.string.library_starter_reload_collection))
                                }
                            }
                        }
                    }
                    loaded == null -> {
                        Box(Modifier.fillMaxWidth().padding(vertical = 20.dp), contentAlignment = Alignment.Center) {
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
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable(
                                        onClickLabel = context.getString(
                                            R.string.library_starter_preview_hint,
                                            starter.name,
                                            starter.summary,
                                        ),
                                    ) { previewId = starter.id }
                                    .padding(vertical = 12.dp),
                            ) {
                                Box(
                                    modifier = Modifier
                                        .size(40.dp)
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
                                Spacer(Modifier.width(12.dp))
                                Column(Modifier.weight(1f)) {
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        Text(
                                            text = starter.name,
                                            style = MaterialTheme.typography.titleMedium,
                                            fontWeight = FontWeight.Medium,
                                            color = colors.ink,
                                            modifier = Modifier.weight(1f),
                                        )
                                        Icon(
                                            imageVector = ImageVector.vectorResource(R.drawable.library_ic_chevron_right),
                                            contentDescription = null,
                                            tint = colors.muted,
                                            modifier = Modifier.size(18.dp),
                                        )
                                    }
                                    Text(
                                        text = starter.summary,
                                        style = MaterialTheme.typography.bodyMedium,
                                        color = colors.secondary,
                                        modifier = Modifier.padding(top = 4.dp),
                                    )
                                }
                            }
                            if (index != visible.lastIndex) {
                                HorizontalDivider(color = colors.line)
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

@OptIn(ExperimentalMaterial3Api::class)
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
    var editAfterDiscard by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }

    val name = title.trim()
    val dirty = name.isNotEmpty()
    HoldArrival(navigator, dirty = busy || dirty)

    val canSubmit = when {
        template != null -> template.databaseId == null || databases.any { it.id == template.databaseId }
        sourceId != null -> workspace.pages.any { it.id == sourceId && it.hasFile }
        else -> databaseId != null && name.isNotEmpty()
    }

    fun cancel() {
        if (busy) return
        if (!dirty) {
            onDismiss()
        } else {
            editAfterDiscard = false
            discard = true
        }
    }

    fun editTemplate() {
        val active = template ?: return
        if (busy) return
        if (name.isEmpty()) {
            onDismiss()
            navigator.open(active.id)
        } else {
            editAfterDiscard = true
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

    Dialog(
        onDismissRequest = { if (!busy) cancel() },
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            dismissOnClickOutside = false,
            dismissOnBackPress = !busy,
        ),
    ) {
        Surface(modifier = Modifier.fillMaxSize(), color = colors.canvas) {
            Scaffold(
                containerColor = colors.canvas,
                topBar = {
                    TopAppBar(
                        colors = TopAppBarDefaults.topAppBarColors(
                            containerColor = colors.toolbar,
                            titleContentColor = colors.ink,
                            navigationIconContentColor = colors.ink,
                            actionIconContentColor = colors.ink,
                        ),
                        navigationIcon = {
                            TextButton(onClick = { cancel() }, enabled = !busy) {
                                Text(stringResource(R.string.library_cancel))
                            }
                        },
                        title = {
                            Text(
                                text = stringResource(
                                    if (template == null) {
                                        R.string.library_starter_new_template_title
                                    } else {
                                        R.string.library_starter_use_template_title
                                    },
                                ),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        },
                        actions = {
                            if (busy) {
                                Box(Modifier.padding(horizontal = 12.dp)) {
                                    DelayedActivityMark(kind = ActivityKind.Transfer)
                                }
                            } else {
                                TextButton(onClick = { submit() }, enabled = canSubmit) {
                                    Text(
                                        stringResource(
                                            if (template == null) R.string.library_save else R.string.library_create,
                                        ),
                                    )
                                }
                            }
                        },
                    )
                },
            ) { padding ->
                CanvasList(modifier = Modifier.padding(padding)) {
                    if (template != null) {
                        item(key = "template-heading") {
                            SectionLabel(
                                if (template.page.title.isBlank()) {
                                    stringResource(R.string.library_starter_new_page)
                                } else {
                                    stringResource(R.string.library_starter_new_page_from, template.page.title)
                                },
                            )
                        }
                        item(key = "template-title") {
                            TextField(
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
                        }
                        if (template.databaseId != null) {
                            item(key = "template-database") {
                                Row(Modifier.fillMaxWidth().padding(vertical = 4.dp)) {
                                    Text(
                                        text = stringResource(R.string.library_starter_database),
                                        style = MaterialTheme.typography.bodyMedium,
                                        color = colors.secondary,
                                        modifier = Modifier.weight(1f),
                                    )
                                    Text(
                                        text = databases.firstOrNull { it.id == template.databaseId }?.title?.takeIf { it.isNotBlank() }
                                            ?: context.getString(R.string.library_starter_unavailable),
                                        style = MaterialTheme.typography.bodyMedium,
                                        color = if (databases.any { it.id == template.databaseId }) colors.ink else colors.secondary,
                                    )
                                }
                            }
                        }
                        item(key = "template-edit") {
                            TextButton(onClick = { editTemplate() }, enabled = !busy) {
                                Text(stringResource(R.string.library_starter_edit_template))
                            }
                        }
                    } else {
                        item(key = "template-for") {
                            Column {
                                SectionLabel(stringResource(R.string.library_starter_template_for))
                                Box {
                                    TextButton(
                                        onClick = { databaseMenu = true },
                                        enabled = !busy,
                                    ) {
                                        Text(
                                            text = databaseId?.let { id ->
                                                databases.firstOrNull { it.id == id }?.title?.takeIf { it.isNotBlank() }
                                                    ?: context.getString(R.string.library_starter_unavailable)
                                            } ?: context.getString(R.string.library_starter_pages),
                                        )
                                        Icon(
                                            imageVector = ImageVector.vectorResource(R.drawable.library_ic_expand_more),
                                            contentDescription = null,
                                            modifier = Modifier.size(18.dp),
                                        )
                                    }
                                    DropdownMenu(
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
                                            .padding(vertical = 6.dp),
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
                                        TextField(
                                            value = title,
                                            onValueChange = { title = it },
                                            enabled = !busy,
                                            singleLine = true,
                                            label = { Text(stringResource(R.string.library_starter_template_name)) },
                                            modifier = Modifier.fillMaxWidth().padding(top = 6.dp),
                                        )
                                    }
                                }
                                Text(
                                    text = stringResource(R.string.library_starter_template_footer),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.secondary,
                                    modifier = Modifier.padding(top = 6.dp),
                                )
                            }
                        }
                        item(key = "copy-section") {
                            Column {
                                HorizontalDivider(color = colors.line, modifier = Modifier.padding(vertical = 8.dp))
                                SectionLabel(
                                    stringResource(
                                        if (databaseId == null) {
                                            R.string.library_starter_copy_page
                                        } else {
                                            R.string.library_starter_copy_row
                                        },
                                    ),
                                )
                            }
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
                                TextField(
                                    value = query,
                                    onValueChange = {
                                        query = it
                                        sourceId = null
                                    },
                                    enabled = !busy,
                                    singleLine = true,
                                    label = { Text(stringResource(R.string.library_starter_find_page)) },
                                    modifier = Modifier.fillMaxWidth(),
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
                                            modifier = Modifier.padding(vertical = 12.dp),
                                        )
                                    }
                                    databaseId != null -> {
                                        Text(
                                            text = stringResource(R.string.library_starter_no_rows),
                                            style = MaterialTheme.typography.bodyMedium,
                                            color = colors.secondary,
                                            modifier = Modifier.padding(vertical = 12.dp),
                                        )
                                    }
                                    else -> {
                                        Column(
                                            modifier = Modifier.fillMaxWidth().padding(vertical = 12.dp),
                                            horizontalAlignment = Alignment.CenterHorizontally,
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
                                                modifier = Modifier.padding(top = 4.dp),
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
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .defaultMinSize(minHeight = 48.dp)
                                        .selectable(
                                            selected = sourceId == page.id,
                                            enabled = !busy,
                                            onClick = { sourceId = page.id },
                                        )
                                        .padding(vertical = 6.dp),
                                ) {
                                    Column(Modifier.weight(1f)) {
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
                            }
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
                        val open = editAfterDiscard
                        editAfterDiscard = false
                        onDismiss()
                        if (open && template != null) navigator.open(template.id)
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
}

@Composable
private fun SectionLabel(text: String) {
    Text(
        text = text,
        style = MaterialTheme.typography.titleSmall,
        fontWeight = FontWeight.SemiBold,
        color = LocalBasaColors.current.ink,
        modifier = Modifier.padding(vertical = 4.dp).semantics { heading() },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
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

    Dialog(
        onDismissRequest = { if (!busy) onDismiss() },
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            dismissOnClickOutside = false,
            dismissOnBackPress = !busy,
        ),
    ) {
        Surface(modifier = Modifier.fillMaxSize(), color = colors.canvas) {
            Scaffold(
                containerColor = colors.canvas,
                topBar = {
                    TopAppBar(
                        colors = TopAppBarDefaults.topAppBarColors(
                            containerColor = colors.toolbar,
                            titleContentColor = colors.ink,
                            navigationIconContentColor = colors.ink,
                            actionIconContentColor = colors.ink,
                        ),
                        navigationIcon = {
                            TextButton(onClick = { if (!busy) onDismiss() }, enabled = !busy) {
                                Text(stringResource(R.string.library_cancel))
                            }
                        },
                        title = {
                            Text(
                                text = stringResource(
                                    if (fillId == null) R.string.library_template_create_title else R.string.library_template_fill_title,
                                ),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        },
                        actions = {
                            if (busy) {
                                Box(Modifier.padding(horizontal = 12.dp)) {
                                    DelayedActivityMark(kind = ActivityKind.Transfer)
                                }
                            }
                        },
                    )
                },
            ) { padding ->
                Box(Modifier.fillMaxSize().padding(padding)) {
                    val problem = loadFailure
                    val personal = templates
                    val catalog = starters
                    when {
                        problem != null -> {
                            Column(
                                modifier = Modifier.fillMaxSize().padding(24.dp),
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.Center,
                            ) {
                                Text(
                                    text = problem,
                                    style = MaterialTheme.typography.bodyLarge,
                                    color = colors.secondary,
                                    textAlign = TextAlign.Center,
                                )
                                Button(
                                    onClick = { retry++ },
                                    modifier = Modifier.padding(top = 16.dp),
                                ) {
                                    Text(stringResource(R.string.library_retry))
                                }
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
                            CanvasList {
                                if (personal.isNotEmpty()) {
                                    item(key = "personal-header") {
                                        SectionLabel(stringResource(R.string.library_template_templates_section))
                                    }
                                    items(personal, key = { it.id }) { template ->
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
                                    }
                                }
                                item(key = "starters-header") {
                                    SectionLabel(stringResource(R.string.library_template_starters_section))
                                }
                                items(catalog, key = { it.id }) { starter ->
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
            .padding(vertical = 8.dp),
    ) {
        Text(
            text = title,
            style = MaterialTheme.typography.bodyLarge,
            color = if (enabled) colors.ink else colors.muted,
        )
        if (!detail.isNullOrEmpty()) {
            Text(
                text = detail,
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
                modifier = Modifier.padding(top = 3.dp),
            )
        }
    }
}
