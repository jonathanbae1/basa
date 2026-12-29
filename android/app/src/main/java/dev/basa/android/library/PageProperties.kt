package dev.basa.android.library

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.command
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.BasaSwitch
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.surfaceCard
import java.text.DateFormat
import java.util.Date
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

internal data class PropertyField(val key: String, val name: String, val value: String)

internal data class PagePropertyDetails(
    val path: String,
    val createdMs: Double?,
    val updatedMs: Double?,
    val tags: List<String>,
    val fields: List<PropertyField>,
    val revision: String?,
    val hideTasks: Boolean,
)

internal fun parsePageProperties(
    mirrorJson: String,
    pageId: String,
    yes: String,
    no: String,
): PagePropertyDetails? {
    val pages = JSONArray(mirrorJson)
    var page: JSONObject? = null
    for (index in 0 until pages.length()) {
        val item = pages.optJSONObject(index) ?: continue
        if (item.optString("id") == pageId) {
            page = item
            break
        }
    }
    val found = page ?: return null
    if (found.isNull("path")) return null
    val path = found.opt("path") as? String ?: return null

    val parentId = if (found.isNull("parent")) null else found.optString("parent").takeIf { it.isNotEmpty() }
    val database = parentId?.let { id ->
        (0 until pages.length()).asSequence()
            .mapNotNull { pages.optJSONObject(it) }
            .firstOrNull { it.optString("id") == id }
            ?.optJSONObject("database")
    }
    val schema = database?.optJSONArray("properties")
    val definitions = HashMap<String, JSONObject>()
    if (schema != null) {
        for (index in 0 until schema.length()) {
            val definition = schema.optJSONObject(index) ?: continue
            val id = definition.optString("id")
            if (id.isNotEmpty()) definitions[id] = definition
        }
    }

    val fields = ArrayList<PropertyField>()
    found.optJSONObject("properties")?.let { values ->
        val keys = values.keys().asSequence().toList().sorted()
        for (key in keys) {
            if (values.isNull(key)) continue
            val raw = values.opt(key) ?: continue
            val definition = definitions[key]
            val name = definition?.optString("name")?.takeIf { it.isNotEmpty() } ?: key
            val options = definition?.optJSONArray("options")
            fields.add(PropertyField(key, name, displayPropertyValue(raw, options, yes, no)))
        }
    }

    val tags = ArrayList<String>()
    found.optJSONArray("tags")?.let { array ->
        for (index in 0 until array.length()) {
            (array.opt(index) as? String)?.let { tags.add(it) }
        }
    }

    val created = (found.opt("createdAt") as? Number)?.toDouble()?.takeIf { it.isFinite() }
    val updated = (found.opt("updatedAt") as? Number)?.toDouble()?.takeIf { it.isFinite() }
    val revision = found.opt("revision") as? String
    val hideTasks = found.optBoolean("hideTasks", false)
    return PagePropertyDetails(path, created, updated, tags, fields, revision, hideTasks)
}

private fun displayPropertyValue(value: Any?, options: JSONArray?, yes: String, no: String): String = when (value) {
    null -> ""
    JSONObject.NULL -> JSONObject.NULL.toString()
    is Boolean -> if (value) yes else no
    is Number -> value.toString()
    is String -> optionLabel(value, options)
    is JSONArray -> (0 until value.length()).joinToString(", ") {
        displayPropertyValue(value.opt(it), options, yes, no)
    }
    is JSONObject -> value.keys().asSequence().toList().sorted().joinToString(", ") { key ->
        "$key: ${displayPropertyValue(value.opt(key), options, yes, no)}"
    }
    else -> value.toString()
}

private fun optionLabel(text: String, options: JSONArray?): String {
    if (options == null) return text
    for (index in 0 until options.length()) {
        val option = options.optJSONObject(index) ?: continue
        if (option.optString("id") == text) {
            return option.opt("name") as? String ?: text
        }
    }
    return text
}

private fun formatTimestamp(ms: Double): String =
    DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT).format(Date(ms.toLong()))

@Composable
fun PageProperties(
    workspace: Workspace,
    navigator: Navigator,
    pageId: String,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    var details by remember(pageId) { mutableStateOf<PagePropertyDetails?>(null) }
    var failure by remember(pageId) { mutableStateOf<String?>(null) }
    var saving by remember(pageId) { mutableStateOf(false) }
    var updateFailure by remember(pageId) { mutableStateOf<String?>(null) }
    var retryToken by remember(pageId) { mutableStateOf(0) }

    val yes = stringResource(R.string.library_properties_yes)
    val no = stringResource(R.string.library_properties_no)
    val missing = stringResource(R.string.library_properties_missing)
    val savingLabel = stringResource(R.string.library_properties_saving)

    val load: suspend () -> Unit = {
        failure = null
        try {
            workspace.flushEditor()
            val parsed = workspace.perform { parsePageProperties(it.mirrorJson(), pageId, yes, no) }
            if (parsed == null) {
                details = null
                failure = missing
            } else {
                details = parsed
                failure = null
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            details = null
            failure = workspace.message(error)
        }
    }

    LaunchedEffect(pageId, workspace.generation, retryToken) {
        load()
    }

    val updateVisibility: (Boolean, String) -> Unit = { show, revision ->
        if (!saving) {
            saving = true
            scope.launch {
                try {
                    workspace.execute(
                        listOf(command("page.setHideTasks", JSONObject().put("id", pageId).put("hide", !show))),
                        bases = mapOf(pageId to revision),
                    )
                    load()
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    updateFailure = workspace.message(error)
                } finally {
                    saving = false
                }
            }
        }
    }

    BasaSheet(onClose = onDismiss, locked = saving) { close ->
        SheetHeader(
            title = stringResource(R.string.library_properties_title),
            closeLabel = stringResource(R.string.library_done),
            onClose = close,
            closeEnabled = !saving,
            trailing = if (saving) {
                {
                    CircularProgressIndicator(
                        modifier = Modifier.size(20.dp).semantics { contentDescription = savingLabel },
                        strokeWidth = 2.dp,
                        color = colors.accent,
                    )
                }
            } else {
                null
            },
        )
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(start = Space.screen, end = Space.screen, bottom = Space.end)
                .imePadding(),
            verticalArrangement = Arrangement.spacedBy(Space.section),
        ) {
            val current = details
            when {
                current != null -> {
                    Section(stringResource(R.string.library_properties_section_page)) {
                        Readout(stringResource(R.string.library_properties_location), current.path)
                        current.createdMs?.let {
                            RowDivider()
                            Readout(stringResource(R.string.library_properties_created), formatTimestamp(it))
                        }
                        current.updatedMs?.let {
                            RowDivider()
                            Readout(stringResource(R.string.library_properties_edited), formatTimestamp(it))
                        }
                        if (current.tags.isNotEmpty()) {
                            RowDivider()
                            Readout(
                                stringResource(R.string.library_properties_tags),
                                current.tags.joinToString(" ") { "#$it" },
                            )
                        }
                    }
                    if (current.fields.isNotEmpty()) {
                        Section(stringResource(R.string.library_properties_section_properties)) {
                            for ((index, field) in current.fields.withIndex()) {
                                if (index > 0) RowDivider()
                                Readout(field.name, field.value)
                            }
                        }
                    }
                    if (current.revision != null) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .surfaceCard()
                                .padding(horizontal = Space.card),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(Space.inline),
                        ) {
                            Text(
                                text = stringResource(R.string.library_properties_show_in_tasks),
                                style = MaterialTheme.typography.bodyLarge,
                                color = colors.ink,
                                modifier = Modifier.weight(1f),
                            )
                            BasaSwitch(
                                checked = !current.hideTasks,
                                onCheckedChange = { show -> updateVisibility(show, current.revision) },
                                enabled = !saving,
                            )
                        }
                    }
                    FlatGlass {
                        GlassButton(
                            text = stringResource(R.string.library_properties_edit),
                            icon = R.drawable.library_ic_pencil,
                            enabled = !saving,
                            modifier = Modifier.fillMaxWidth(),
                        ) {
                            onDismiss()
                            workspace.act { workspace.revealProperties(pageId) }
                        }
                    }
                }
                failure != null -> {
                    Column(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(Space.group),
                    ) {
                        Text(
                            text = stringResource(R.string.library_properties_load_failed),
                            style = MaterialTheme.typography.titleMedium,
                            color = colors.ink,
                            textAlign = TextAlign.Center,
                        )
                        Text(
                            text = failure ?: "",
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                            textAlign = TextAlign.Center,
                        )
                        GlassButton(stringResource(R.string.library_retry), prominent = true) { retryToken += 1 }
                    }
                }
                else -> {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(vertical = Space.section),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(Space.group),
                    ) {
                        CircularProgressIndicator(color = colors.accent)
                        Text(
                            text = stringResource(R.string.library_properties_loading),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                        )
                    }
                }
            }
        }
    }

    updateFailure?.let { message ->
        AlertDialog(
            onDismissRequest = { updateFailure = null },
            title = { Text(stringResource(R.string.library_properties_update_failed)) },
            text = { Text(message) },
            confirmButton = {
                TextButton(onClick = {
                    updateFailure = null
                    retryToken += 1
                }) {
                    Text(stringResource(R.string.library_properties_reload))
                }
            },
            dismissButton = {
                TextButton(onClick = { updateFailure = null }) {
                    Text(stringResource(R.string.library_cancel))
                }
            },
        )
    }
}

@Composable
private fun Section(title: String, content: @Composable ColumnScope.() -> Unit) {
    val colors = LocalBasaColors.current
    Column(modifier = Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(Space.heading)) {
        Text(
            text = title,
            style = MaterialTheme.typography.titleMedium,
            fontWeight = FontWeight.SemiBold,
            color = colors.ink,
        )
        Column(Modifier.fillMaxWidth().surfaceCard().padding(horizontal = Space.card), content = content)
    }
}

@Composable
private fun RowDivider() {
    HorizontalDivider(thickness = 0.5.dp, color = LocalBasaColors.current.line)
}

@Composable
private fun Readout(label: String, value: String) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth().padding(vertical = Space.row),
        verticalArrangement = Arrangement.spacedBy(Space.line),
    ) {
        Text(
            text = label,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
        )
        SelectionContainer {
            Text(
                text = value,
                style = MaterialTheme.typography.bodyLarge,
                color = colors.ink,
            )
        }
    }
}
