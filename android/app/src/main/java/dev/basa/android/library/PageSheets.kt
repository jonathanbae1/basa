package dev.basa.android.library

import android.content.ContentResolver
import android.net.Uri
import android.provider.OpenableColumns
import android.icu.lang.UCharacter
import android.icu.lang.UProperty
import android.icu.text.BreakIterator
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.app.command
import dev.basa.android.app.newPageId
import dev.basa.android.editor.storeAttachment
import dev.basa.android.shell.HoldArrival
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Sheet
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.coverGradient
import java.io.IOException
import java.util.Locale
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.FfiBacklink
import uniffi.basa_ffi.FfiMention
import uniffi.basa_ffi.FfiPageKind
import uniffi.basa_ffi.VaultException

@Composable
fun PageSheets(workspace: Workspace, navigator: Navigator, sheet: Sheet) {
    when (sheet) {
        is Sheet.Move -> MovePages(workspace, sheet.ids, onDismiss = { navigator.dismiss() })
        is Sheet.Icon -> IconPicker(
            current = workspace.page(sheet.pageId)?.icon,
            onChoose = { workspace.setIcon(sheet.pageId, it) },
            onDismiss = { navigator.dismiss() },
        )
        is Sheet.Cover -> CoverSheet(workspace, sheet.pageId) { navigator.dismiss() }
        is Sheet.Properties -> PageProperties(workspace, navigator, sheet.pageId) { navigator.dismiss() }
        is Sheet.Backlinks -> BacklinksSheet(workspace, navigator, sheet.pageId) { navigator.dismiss() }
        is Sheet.NewFromTemplate -> TemplatePicker(workspace, navigator, sheet.parentId, null) { navigator.dismiss() }
        is Sheet.Fill -> TemplatePicker(workspace, navigator, null, sheet.pageId) { navigator.dismiss() }
        is Sheet.Rename -> RenameDialog(workspace, navigator, sheet.pageId) { navigator.dismiss() }
        is Sheet.NewFolder -> NewFolderDialog(workspace, navigator, sheet.parentId) { navigator.dismiss() }
        is Sheet.Trash -> TrashDialog(workspace, navigator, sheet.ids) { navigator.dismiss() }
        is Sheet.Export -> ExportSheet(workspace, navigator, sheet.pageId) { navigator.dismiss() }
        else -> Unit
    }
}

@Composable
private fun RenameDialog(
    workspace: Workspace,
    navigator: Navigator,
    pageId: String,
    onDismiss: () -> Unit,
) {
    val initial = remember(pageId) { workspace.page(pageId)?.title.orEmpty() }
    NameDialog(
        workspace = workspace,
        navigator = navigator,
        title = stringResource(R.string.library_page_rename_title),
        initial = initial,
        fieldLabel = stringResource(R.string.library_page_title),
        confirmLabel = stringResource(R.string.library_save),
        explanation = null,
        locked = false,
        onDismiss = onDismiss,
        submit = { title ->
            workspace.execute(listOf(command("page.rename", JSONObject().put("id", pageId).put("title", title))))
            onDismiss()
        },
    )
}

@Composable
private fun NewFolderDialog(
    workspace: Workspace,
    navigator: Navigator,
    parentId: String?,
    onDismiss: () -> Unit,
) {
    var createdId by remember(parentId) { mutableStateOf<String?>(null) }
    NameDialog(
        workspace = workspace,
        navigator = navigator,
        title = stringResource(R.string.library_page_new_folder_title),
        initial = "",
        fieldLabel = stringResource(R.string.library_page_name),
        confirmLabel = stringResource(R.string.library_create),
        explanation = stringResource(R.string.library_page_folder_explain),
        locked = createdId != null,
        onDismiss = onDismiss,
        submit = { title ->
            val existing = createdId
            if (existing != null) {
                workspace.execute(
                    listOf(command("page.setFolder", JSONObject().put("id", existing).put("folder", true))),
                )
                createdId = null
                onDismiss()
                navigator.open(existing)
            } else {
                val fresh = newPageId()
                try {
                    workspace.execute(
                        listOf(
                            command(
                                "page.create",
                                JSONObject()
                                    .put("id", fresh)
                                    .put("parentId", parentId ?: JSONObject.NULL)
                                    .put("title", title),
                            ),
                            command("page.setFolder", JSONObject().put("id", fresh).put("folder", true)),
                        ),
                    )
                    onDismiss()
                    navigator.open(fresh)
                } catch (error: Throwable) {
                    if (error is CancellationException) throw error
                    // The page may have landed before the conversion failed; retry only the conversion.
                    if (workspace.page(fresh) != null) createdId = fresh
                    throw error
                }
            }
        },
    )
}

@Composable
private fun NameDialog(
    workspace: Workspace,
    navigator: Navigator,
    title: String,
    initial: String,
    fieldLabel: String,
    confirmLabel: String,
    explanation: String?,
    locked: Boolean,
    onDismiss: () -> Unit,
    submit: suspend (String) -> Unit,
) {
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    var text by rememberSaveable(initial) { mutableStateOf(initial) }
    var saving by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    val trimmed = text.trim()
    val dirty = trimmed != initial.trim() && text.isNotEmpty()
    HoldArrival(navigator, dirty = saving || dirty)

    AlertDialog(
        onDismissRequest = { if (!saving) onDismiss() },
        title = { Text(title) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                OutlinedTextField(
                    value = text,
                    onValueChange = {
                        text = it
                        if (failure != null) failure = null
                    },
                    label = { Text(fieldLabel) },
                    singleLine = true,
                    enabled = !saving && !locked,
                    modifier = Modifier.fillMaxWidth(),
                )
                if (explanation != null) {
                    Text(
                        text = explanation,
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                }
                failure?.let { message ->
                    Text(
                        text = message,
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.danger,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    if (!saving && trimmed.isNotEmpty()) {
                        saving = true
                        failure = null
                        scope.launch {
                            try {
                                submit(trimmed)
                            } catch (error: CancellationException) {
                                throw error
                            } catch (error: Throwable) {
                                failure = workspace.message(error)
                            } finally {
                                saving = false
                            }
                        }
                    }
                },
                enabled = !saving && trimmed.isNotEmpty(),
            ) {
                Text(if (failure != null) stringResource(R.string.library_retry) else confirmLabel)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss, enabled = !saving) {
                Text(stringResource(R.string.library_cancel))
            }
        },
    )
}

private data class CoverAttempt(val cover: String?)

private fun attachmentName(resolver: ContentResolver, uri: Uri): String {
    try {
        resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
            if (cursor.moveToFirst()) {
                val index = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (index >= 0) {
                    cursor.getString(index)?.takeIf { it.isNotBlank() }?.let { return it }
                }
            }
        }
    } catch (_: Exception) {
        // Only the stored file's name is affected; the core applies its own safe name rules.
    }
    return "cover"
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CoverSheet(
    workspace: Workspace,
    pageId: String,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val context = LocalContext.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val scope = rememberCoroutineScope()
    var loaded by remember(pageId) { mutableStateOf(false) }
    var current by remember(pageId) { mutableStateOf<String?>(null) }
    var loadFailure by remember(pageId) { mutableStateOf<String?>(null) }
    var failure by remember(pageId) { mutableStateOf<String?>(null) }
    var busy by remember(pageId) { mutableStateOf(false) }
    var pendingAttempt by remember(pageId) { mutableStateOf<CoverAttempt?>(null) }
    var pendingStoreUri by remember(pageId) { mutableStateOf<Uri?>(null) }
    var retryToken by remember(pageId) { mutableStateOf(0) }

    val missing = stringResource(R.string.library_properties_missing)
    val storeFailed = stringResource(R.string.library_cover_store_failed)

    val load: suspend () -> Unit = {
        loadFailure = null
        try {
            workspace.flushEditor()
            val found: Pair<Boolean, String?> = workspace.perform {
                val pages = JSONArray(it.mirrorJson())
                var exists = false
                var cover: String? = null
                for (index in 0 until pages.length()) {
                    val node = pages.optJSONObject(index) ?: continue
                    if (node.optString("id") == pageId) {
                        exists = true
                        cover = if (node.isNull("cover")) {
                            null
                        } else {
                            node.optString("cover").takeIf { value -> value.isNotEmpty() }
                        }
                        break
                    }
                }
                exists to cover
            }
            if (found.first) {
                current = found.second
                loaded = true
                loadFailure = null
            } else {
                loaded = false
                loadFailure = missing
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            loaded = false
            loadFailure = workspace.message(error)
        }
    }

    LaunchedEffect(pageId, workspace.generation, retryToken) {
        load()
    }

    suspend fun storeImage(uri: Uri): String {
        val resolver = context.contentResolver
        val name = withContext(Dispatchers.IO) { attachmentName(resolver, uri) }
        val bytes = withContext(Dispatchers.IO) {
            resolver.openInputStream(uri)?.use { it.readBytes() } ?: throw IOException("The image could not be read.")
        }
        val meta = workspace.storeAttachment(name, bytes)
        return meta.optString("id").takeIf { it.isNotEmpty() }
            ?: throw IOException("The image could not be stored.")
    }

    fun attempt(cover: String?) {
        if (busy) return
        busy = true
        failure = null
        pendingAttempt = null
        pendingStoreUri = null
        scope.launch {
            try {
                workspace.execute(
                    listOf(command("page.setCover", JSONObject().put("id", pageId).put("cover", cover ?: JSONObject.NULL))),
                )
                workspace.application.emitFeedback(Feedback.Selection)
                onDismiss()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                pendingAttempt = CoverAttempt(cover)
                failure = workspace.message(error)
                if (error !is VaultException.WriteRefused) workspace.report(error)
            } finally {
                busy = false
            }
        }
    }

    fun storeAndAssign(uri: Uri) {
        if (busy) return
        busy = true
        failure = null
        pendingAttempt = null
        pendingStoreUri = null
        scope.launch {
            val stored = try {
                storeImage(uri)
            } catch (error: CancellationException) {
                busy = false
                throw error
            } catch (_: Throwable) {
                pendingStoreUri = uri
                failure = storeFailed
                busy = false
                return@launch
            }
            try {
                workspace.execute(
                    listOf(command("page.setCover", JSONObject().put("id", pageId).put("cover", stored))),
                )
                workspace.application.emitFeedback(Feedback.Selection)
                onDismiss()
            } catch (error: CancellationException) {
                busy = false
                throw error
            } catch (error: Throwable) {
                pendingAttempt = CoverAttempt(stored)
                failure = workspace.message(error)
                if (error !is VaultException.WriteRefused) workspace.report(error)
            } finally {
                busy = false
            }
        }
    }

    val picker = rememberLauncherForActivityResult(ActivityResultContracts.GetContent()) { uri ->
        if (uri != null) storeAndAssign(uri)
    }

    ModalBottomSheet(
        onDismissRequest = { if (!busy) onDismiss() },
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(bottom = 24.dp)
                .imePadding(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = stringResource(R.string.library_cover_title),
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                if (busy) {
                    CircularProgressIndicator(
                        modifier = Modifier.size(20.dp),
                        strokeWidth = 2.dp,
                        color = colors.accent,
                    )
                }
                TextButton(onClick = onDismiss, enabled = !busy) {
                    Text(stringResource(R.string.library_cancel))
                }
            }

            when {
                loadFailure != null -> {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(vertical = 16.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            text = loadFailure ?: "",
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.danger,
                        )
                        Button(onClick = { retryToken += 1 }) {
                            Text(stringResource(R.string.library_retry))
                        }
                    }
                }
                !loaded -> {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        CircularProgressIndicator(color = colors.accent)
                        Text(
                            text = stringResource(R.string.library_loading),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                        )
                    }
                }
                else -> {
                    for (row in (1..12).chunked(4)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            for (n in row) {
                                val value = "gradient-$n"
                                val chosen = current == value
                                val shape = RoundedCornerShape(12.dp)
                                val label = stringResource(R.string.library_cover_gradient, n)
                                Box(
                                    modifier = Modifier
                                        .size(56.dp)
                                        .clip(shape)
                                        .background(coverGradient(n), shape)
                                        .then(
                                            if (chosen) Modifier.border(3.dp, colors.accent, shape) else Modifier,
                                        )
                                        .clickable(enabled = !busy, role = Role.Button) { attempt(value) }
                                        .semantics {
                                            contentDescription = label
                                            selected = chosen
                                        },
                                    contentAlignment = Alignment.Center,
                                ) {
                                    if (chosen) {
                                        Box(
                                            modifier = Modifier.size(24.dp).background(colors.card, CircleShape),
                                            contentAlignment = Alignment.Center,
                                        ) {
                                            Icon(
                                                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                                                contentDescription = null,
                                                tint = colors.ink,
                                                modifier = Modifier.size(16.dp),
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }

                    val imageChosen = !current.isNullOrEmpty() && !current.orEmpty().startsWith("gradient-")
                    OutlinedButton(
                        onClick = { picker.launch("image/*") },
                        enabled = !busy,
                        modifier = Modifier
                            .fillMaxWidth()
                            .semantics { selected = imageChosen },
                    ) {
                        if (imageChosen) {
                            Icon(
                                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                                contentDescription = null,
                                modifier = Modifier.size(18.dp),
                            )
                            Spacer(Modifier.size(8.dp))
                        }
                        Text(stringResource(R.string.library_cover_choose_image))
                    }

                    if (!current.isNullOrEmpty()) {
                        val removeLabel = stringResource(R.string.library_cover_remove_semantics)
                        TextButton(
                            onClick = { attempt(null) },
                            enabled = !busy,
                            colors = ButtonDefaults.textButtonColors(contentColor = colors.danger),
                            modifier = Modifier.semantics { contentDescription = removeLabel },
                        ) {
                            Text(stringResource(R.string.library_cover_remove))
                        }
                    }
                }
            }

            failure?.let { message ->
                Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = message,
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.danger,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(
                        onClick = {
                            val uri = pendingStoreUri
                            val pending = pendingAttempt
                            if (uri != null) {
                                storeAndAssign(uri)
                            } else if (pending != null) {
                                attempt(pending.cover)
                            }
                        },
                        enabled = !busy,
                    ) {
                        Text(stringResource(R.string.library_retry))
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun BacklinksSheet(
    workspace: Workspace,
    navigator: Navigator,
    pageId: String,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var links by remember(pageId) { mutableStateOf<List<FfiBacklink>?>(null) }
    var mentions by remember(pageId) { mutableStateOf<List<FfiMention>>(emptyList()) }
    var failure by remember(pageId) { mutableStateOf<String?>(null) }
    var retryToken by remember(pageId) { mutableStateOf(0) }

    val load: suspend () -> Unit = {
        failure = null
        try {
            workspace.flushEditor()
            val result = workspace.perform { handle ->
                handle.backlinks(pageId) to handle.unlinkedMentions(pageId, 100u)
            }
            links = result.first
            mentions = result.second
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            links = null
            mentions = emptyList()
            failure = workspace.message(error)
        }
    }

    LaunchedEffect(pageId, workspace.generation, retryToken) {
        load()
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 24.dp).imePadding(),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = stringResource(R.string.library_backlinks_title),
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = onDismiss) { Text(stringResource(R.string.library_done)) }
            }
            val loadedLinks = links
            when {
                failure != null -> {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(vertical = 16.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            text = stringResource(R.string.library_backlinks_failed),
                            style = MaterialTheme.typography.titleMedium,
                            color = colors.ink,
                        )
                        Text(
                            text = failure ?: "",
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                        )
                        Button(onClick = { retryToken += 1 }) {
                            Text(stringResource(R.string.library_retry))
                        }
                    }
                }
                loadedLinks == null -> {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(vertical = 24.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        CircularProgressIndicator(color = colors.accent)
                        Text(
                            text = stringResource(R.string.library_backlinks_loading),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                        )
                    }
                }
                else -> {
                    LazyColumn(modifier = Modifier.fillMaxWidth().heightIn(max = 460.dp)) {
                        item(key = "linked-header") {
                            BacklinksSectionLabel(stringResource(R.string.library_backlinks_linked_from))
                        }
                        if (loadedLinks.isEmpty()) {
                            item(key = "linked-empty") {
                                Text(
                                    text = stringResource(R.string.library_backlinks_none),
                                    style = MaterialTheme.typography.bodyMedium,
                                    color = colors.secondary,
                                    modifier = Modifier.padding(vertical = 8.dp),
                                )
                            }
                        }
                        items(loadedLinks, key = { "link-${it.sourceId}" }) { link ->
                            BacklinkRow(
                                icon = link.icon,
                                title = link.title,
                                texts = link.contexts.take(3),
                                onTap = {
                                    onDismiss()
                                    navigator.open(link.sourceId)
                                },
                            )
                        }
                        if (mentions.isNotEmpty()) {
                            item(key = "mentions-header") {
                                BacklinksSectionLabel(stringResource(R.string.library_backlinks_mentions))
                            }
                            items(mentions, key = { "mention-${it.sourceId}" }) { mention ->
                                BacklinkRow(
                                    icon = mention.icon,
                                    title = mention.title,
                                    texts = listOf(mention.snippet),
                                    onTap = {
                                        onDismiss()
                                        navigator.open(mention.sourceId)
                                    },
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun BacklinksSectionLabel(title: String) {
    val colors = LocalBasaColors.current
    Text(
        text = title,
        style = MaterialTheme.typography.titleSmall,
        fontWeight = FontWeight.SemiBold,
        color = colors.secondary,
        modifier = Modifier.padding(top = 10.dp, bottom = 4.dp),
    )
}

@Composable
private fun BacklinkRow(
    icon: String?,
    title: String,
    texts: List<String>,
    onTap: () -> Unit,
) {
    val colors = LocalBasaColors.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .clickable(onClick = onTap)
            .padding(vertical = 10.dp)
            .semantics(mergeDescendants = true) {},
        verticalAlignment = Alignment.Top,
    ) {
        PageMark(icon = icon, kind = FfiPageKind.PAGE, isFolder = false)
        Spacer(Modifier.size(12.dp))
        Column(modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
            Text(
                text = title,
                style = MaterialTheme.typography.bodyLarge,
                color = colors.ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            for (text in texts) {
                Text(
                    text = text,
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

private const val ICON_SUGGESTIONS =
    "📄📝📓📚🗂📁📌⭐️❤️🔥💡🎯✅📅⏰📈💰🧾🏠🏢✈️🗺🍽🍎☕️🏃💪🧘🎵🎬🎮📷🎨🧪🔬💻⚙️🔧🔒🌱🌍☀️🌙🎁🎉👤👥💬📞📦🚀"

private fun graphemeClusters(text: String): List<String> {
    val iterator = BreakIterator.getCharacterInstance(Locale.ROOT)
    iterator.setText(text)
    val result = ArrayList<String>()
    var start = iterator.first()
    var end = iterator.next()
    while (end != BreakIterator.DONE) {
        result.add(text.substring(start, end))
        start = end
        end = iterator.next()
    }
    return result
}

private fun firstEmoji(text: String): String? {
    for (cluster in graphemeClusters(text)) {
        val codePoints = cluster.codePoints().toArray()
        if (codePoints.isEmpty()) continue
        if (codePoints.none { UCharacter.hasBinaryProperty(it, UProperty.EMOJI) }) continue
        val firstIsEmoji = UCharacter.hasBinaryProperty(codePoints[0], UProperty.EMOJI)
        val presents = UCharacter.hasBinaryProperty(codePoints[0], UProperty.EMOJI_PRESENTATION)
        if (firstIsEmoji && (presents || codePoints.size > 1)) return cluster
    }
    return null
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun IconPicker(
    current: String?,
    onChoose: (String?) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    var field by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(TextFieldValue("")) }
    val suggestions = remember { graphemeClusters(ICON_SUGGESTIONS) }
    val previewLabel = if (current.isNullOrEmpty()) {
        stringResource(R.string.library_icon_none)
    } else {
        stringResource(R.string.library_icon_current, current)
    }

    val pick: (String?) -> Unit = { emoji ->
        onChoose(emoji)
        onDismiss()
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 20.dp)
                .padding(bottom = 24.dp)
                .imePadding(),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = stringResource(R.string.library_icon_title),
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                if (!current.isNullOrEmpty()) {
                    TextButton(
                        onClick = { pick(null) },
                        colors = ButtonDefaults.textButtonColors(contentColor = colors.danger),
                    ) {
                        Text(stringResource(R.string.library_icon_remove))
                    }
                }
                TextButton(onClick = onDismiss) {
                    Text(stringResource(R.string.library_cancel))
                }
            }
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                Box(
                    modifier = Modifier.size(56.dp).semantics { contentDescription = previewLabel },
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = if (current.isNullOrEmpty()) "\u2013" else current,
                        style = MaterialTheme.typography.headlineMedium,
                        color = colors.ink,
                    )
                }
                OutlinedTextField(
                    value = field,
                    onValueChange = { next ->
                        val composition = next.composition
                        val committed = composition == null || composition.start == composition.end
                        if (committed) {
                            field = TextFieldValue("")
                            firstEmoji(next.text)?.let(pick)
                        } else {
                            field = next
                        }
                    },
                    placeholder = { Text(stringResource(R.string.library_icon_type_any)) },
                    singleLine = true,
                    modifier = Modifier.weight(1f),
                )
            }
            BoxWithConstraints(modifier = Modifier.fillMaxWidth()) {
                val columns = ((maxWidth + 6.dp) / 62.dp).toInt().coerceAtLeast(1)
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (row in suggestions.chunked(columns)) {
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            for (emoji in row) {
                                val label = stringResource(R.string.library_icon_choose, emoji)
                                TextButton(
                                    onClick = { pick(emoji) },
                                    contentPadding = PaddingValues(0.dp),
                                    modifier = Modifier.size(56.dp).semantics { contentDescription = label },
                                ) {
                                    Text(
                                        text = emoji,
                                        style = MaterialTheme.typography.titleLarge,
                                    )
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
