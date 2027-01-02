package dev.basa.android.library

import android.content.ContentResolver
import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.text.format.Formatter
import android.webkit.MimeTypeMap
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.pulltorefresh.PullToRefreshDefaults
import androidx.compose.material3.pulltorefresh.rememberPullToRefreshState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.contentDescription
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
import dev.basa.android.editor.attachment
import dev.basa.android.settings.MeteredConsent
import dev.basa.android.shell.LocalShellInsets
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Sheet
import dev.basa.android.shell.underBars
import dev.basa.android.sync.HubFailure
import dev.basa.android.sync.HubProblem
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SegmentedControl
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import java.io.IOException
import java.io.InputStream
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.text.Collator
import java.util.TimeZone
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import uniffi.basa_ffi.FfiLargeFile
import uniffi.basa_ffi.FfiPageRef
import uniffi.basa_ffi.FfiVaultFile

internal data class FileEntry(
    val path: String,
    val size: ULong,
    val links: List<FfiPageRef>,
    val local: Boolean,
    val removable: Boolean,
) {
    val name: String get() = path.substringAfterLast('/')
    val folder: String get() = path.substringBeforeLast('/', "")
}

internal enum class FileKind { Image, Video, Audio, Pdf, Archive, Text, Other }

internal fun joinFiles(large: List<FfiLargeFile>, disk: List<FfiVaultFile>, largeOnly: Boolean): List<FileEntry> {
    val local = disk.associateBy { it.path }
    val rows = ArrayList<FileEntry>(large.size + if (largeOnly) 0 else disk.size)
    for (file in large) {
        rows.add(
            FileEntry(
                path = file.path,
                size = file.size,
                links = local[file.path]?.linkedFrom.orEmpty(),
                local = file.downloaded,
                removable = file.downloaded,
            ),
        )
    }
    if (!largeOnly) {
        val managed = large.mapTo(HashSet()) { it.path }
        for (file in disk) {
            if (file.path in managed) continue
            rows.add(
                FileEntry(
                    path = file.path,
                    size = file.size,
                    links = file.linkedFrom,
                    local = true,
                    removable = false,
                ),
            )
        }
    }
    return rows
}

internal fun filterFiles(rows: List<FileEntry>, query: String): List<FileEntry> {
    val needle = query.trim()
    if (needle.isEmpty()) return rows
    return rows.filter { it.path.contains(needle, ignoreCase = true) }
}

internal fun sortFiles(rows: List<FileEntry>, bySize: Boolean): List<FileEntry> {
    val collator = Collator.getInstance().apply { strength = Collator.PRIMARY }
    return rows.sortedWith { a, b ->
        if (bySize && a.size != b.size) return@sortedWith b.size.compareTo(a.size)
        val byName = naturalCompare(a.name, b.name, collator)
        if (byName != 0) return@sortedWith byName
        naturalCompare(a.path, b.path, collator)
    }
}

internal fun naturalCompare(a: String, b: String, collator: Collator = Collator.getInstance()): Int {
    var i = 0
    var j = 0
    while (i < a.length && j < b.length) {
        val da = a[i].isDigit()
        val db = b[j].isDigit()
        if (da && db) {
            var iEnd = i
            while (iEnd < a.length && a[iEnd].isDigit()) iEnd++
            var jEnd = j
            while (jEnd < b.length && b[jEnd].isDigit()) jEnd++
            val digitsA = a.substring(i, iEnd).trimStart('0')
            val digitsB = b.substring(j, jEnd).trimStart('0')
            val cmp = if (digitsA.length != digitsB.length) {
                digitsA.length.compareTo(digitsB.length)
            } else {
                collator.compare(digitsA, digitsB)
            }
            if (cmp != 0) return cmp
            i = iEnd
            j = jEnd
        } else if (da != db) {
            val cmp = collator.compare(a[i].toString(), b[j].toString())
            if (cmp != 0) return cmp
            i += 1
            j += 1
        } else {
            var iEnd = i
            while (iEnd < a.length && !a[iEnd].isDigit()) iEnd++
            var jEnd = j
            while (jEnd < b.length && !b[jEnd].isDigit()) jEnd++
            val cmp = collator.compare(a.substring(i, iEnd), b.substring(j, jEnd))
            if (cmp != 0) return cmp
            i = iEnd
            j = jEnd
        }
    }
    return (a.length - i).compareTo(b.length - j)
}

internal fun fileKind(path: String): FileKind {
    val extension = path.substringAfterLast('.', "").lowercase()
    return when (extension) {
        "png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "heif", "svg" -> FileKind.Image
        "mp4", "mov", "mkv", "webm", "m4v", "avi", "3gp" -> FileKind.Video
        "mp3", "wav", "m4a", "aac", "ogg", "flac", "opus" -> FileKind.Audio
        "pdf" -> FileKind.Pdf
        "zip", "gz", "tgz", "tar", "rar", "7z" -> FileKind.Archive
        "md", "markdown", "txt", "json", "csv", "yaml", "yml", "xml", "html", "htm" -> FileKind.Text
        else -> FileKind.Other
    }
}

internal sealed interface ImportNameResult {
    data class Safe(val name: String) : ImportNameResult
    data class Invalid(val name: String) : ImportNameResult
}

internal fun validateImportName(rawName: String?): ImportNameResult? {
    if (rawName == null) return null
    val name = rawName.trim()
    if (name.isEmpty()) return null
    if (name.contains('/') || name.contains('\\') || name.contains('\u0000')) return ImportNameResult.Invalid(name)
    if (name == "." || name == ".." || name.startsWith(".")) return ImportNameResult.Invalid(name)
    return ImportNameResult.Safe(name)
}

internal fun generatedImportName(extension: String?): String {
    val base = "attachment-${newPageId().take(8)}"
    val clean = extension?.trim()?.trimStart('.').orEmpty().lowercase()
    return if (clean.isEmpty()) base else "$base.$clean"
}

internal fun isMarkdownName(name: String): Boolean {
    val lower = name.lowercase()
    return lower.endsWith(".md") || lower.endsWith(".markdown")
}

internal fun isCanvasName(name: String): Boolean = name.lowercase().endsWith(".canvas")

/** The core accepts only a lower-case `.md` path, whatever case or extension the picked file had. */
internal fun pageImportPath(name: String): String {
    val dot = name.lastIndexOf('.')
    return (if (dot > 0) name.substring(0, dot) else name) + ".md"
}

internal fun decodeStrictUtf8(bytes: ByteArray): String? = try {
    Charsets.UTF_8.newDecoder()
        .onMalformedInput(CodingErrorAction.REPORT)
        .onUnmappableCharacter(CodingErrorAction.REPORT)
        .decode(ByteBuffer.wrap(bytes))
        .toString()
} catch (_: CharacterCodingException) {
    null
}

private const val MAX_IMPORT_BYTES = 100L * 1024L * 1024L

internal class ImportLimitException : Exception()

internal fun readAttachmentBytes(
    stream: InputStream,
    declaredSize: Long?,
    limit: Long = MAX_IMPORT_BYTES,
): ByteArray {
    if (declaredSize != null && declaredSize > limit) throw ImportLimitException()
    var buffer = if (declaredSize != null && declaredSize > 0) {
        ByteArray(declaredSize.toInt().coerceAtMost(limit.toInt()))
    } else {
        ByteArray(minOf(8192L, limit).toInt())
    }
    var count = 0
    stream.use { input ->
        while (true) {
            if (count == buffer.size) {
                if (count.toLong() >= limit) {
                    if (input.read() != -1) throw ImportLimitException()
                    break
                }
                val nextSize = minOf(limit, maxOf(buffer.size * 2L, 8192L)).toInt()
                    .let { if (it <= buffer.size) buffer.size + 1 else it }
                buffer = buffer.copyOf(nextSize)
            }
            val read = input.read(buffer, count, buffer.size - count)
            if (read < 0) break
            count += read
        }
    }
    return if (count == buffer.size) buffer else buffer.copyOf(count)
}

private data class PickedMeta(val name: String?, val size: Long?)

private fun readPickedMeta(resolver: ContentResolver, uri: Uri): PickedMeta {
    var name: String? = null
    var size: Long? = null
    resolver.query(
        uri,
        arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE),
        null,
        null,
        null,
    )?.use { cursor ->
        if (cursor.moveToFirst()) {
            val nameIndex = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
            if (nameIndex >= 0 && !cursor.isNull(nameIndex)) name = cursor.getString(nameIndex)
            val sizeIndex = cursor.getColumnIndex(OpenableColumns.SIZE)
            if (sizeIndex >= 0 && !cursor.isNull(sizeIndex)) size = cursor.getLong(sizeIndex)
        }
    }
    return PickedMeta(name, size)
}

private fun generatedNameFor(context: Context, resolver: ContentResolver, uri: Uri): String {
    val extension = resolver.getType(uri)?.let { MimeTypeMap.getSingleton().getExtensionFromMimeType(it) }
    return generatedImportName(extension)
}

private enum class MdChoice { Page, Cancel }

private data class MdPromptData(val name: String)

private data class ImportOutcome(
    val imported: List<String>,
    val failed: List<String>,
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FilesScreen(workspace: Workspace, navigator: Navigator) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val prefs = remember(context) { context.applicationContext.getSharedPreferences("files", Context.MODE_PRIVATE) }
    val syncState by workspace.sync.state.collectAsState()
    val large = syncState.largeFiles
    var disk by remember { mutableStateOf<List<FfiVaultFile>?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var query by rememberSaveable { mutableStateOf("") }
    var largeOnly by rememberSaveable { mutableStateOf(false) }
    var bySize by remember { mutableStateOf(prefs.getBoolean("bySize", false)) }
    var sortMenu by remember { mutableStateOf(false) }
    var refreshing by remember { mutableStateOf(false) }
    var busyPath by remember { mutableStateOf<String?>(null) }
    var removing by remember { mutableStateOf<FileEntry?>(null) }
    var metered by remember { mutableStateOf<FileEntry?>(null) }
    var importing by remember { mutableStateOf(false) }
    var mdPrompt by remember { mutableStateOf<MdPromptData?>(null) }
    var mdDecision by remember { mutableStateOf<CompletableDeferred<MdChoice>?>(null) }
    var outcome by remember { mutableStateOf<ImportOutcome?>(null) }

    suspend fun reloadDisk() {
        failure = null
        try {
            disk = workspace.perform { it.listFiles() }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            disk = null
            failure = workspace.message(error)
        }
    }

    LaunchedEffect(workspace.generation) {
        reloadDisk()
    }

    fun download(file: FileEntry, allowMetered: Boolean) {
        if (busyPath != null) return
        busyPath = file.path
        scope.launch {
            try {
                workspace.sync.download(file.path, allowMetered)
                withContext(Dispatchers.IO) { workspace.attachment(file.path) }
                reloadDisk()
                navigator.show(Sheet.Document(file.path))
            } catch (error: CancellationException) {
                throw error
            } catch (error: HubFailure) {
                if (error.problem == HubProblem.METERED) {
                    metered = file
                } else {
                    workspace.report(error)
                }
            } catch (error: Throwable) {
                workspace.report(error)
            } finally {
                busyPath = null
            }
        }
    }

    fun evict(file: FileEntry) {
        if (busyPath != null) return
        busyPath = file.path
        scope.launch {
            try {
                workspace.sync.evict(file.path)
                workspace.application.emitFeedback(Feedback.Success)
                reloadDisk()
            } catch (error: CancellationException) {
                throw error
            } catch (error: Throwable) {
                workspace.report(error)
            } finally {
                busyPath = null
            }
        }
    }

    fun open(file: FileEntry) {
        if (busyPath != null) return
        if (file.local) {
            scope.launch {
                try {
                    withContext(Dispatchers.IO) { workspace.attachment(file.path) }
                    navigator.show(Sheet.Document(file.path))
                } catch (error: CancellationException) {
                    throw error
                } catch (error: Throwable) {
                    workspace.report(error)
                }
            }
        } else {
            download(file, false)
        }
    }

    fun finishMd(choice: MdChoice) {
        val decision = mdDecision
        mdDecision = null
        mdPrompt = null
        decision?.complete(choice)
    }

    suspend fun askMarkdown(name: String): MdChoice {
        val decision = CompletableDeferred<MdChoice>()
        withContext(Dispatchers.Main.immediate) {
            mdDecision = decision
            mdPrompt = MdPromptData(name)
        }
        try {
            return decision.await()
        } finally {
            withContext(NonCancellable + Dispatchers.Main.immediate) {
                if (mdDecision === decision) mdDecision = null
                mdPrompt = null
            }
        }
    }

    fun startImport(uris: List<Uri>) {
        if (importing) return
        importing = true
        scope.launch {
            val imported = ArrayList<String>()
            val failed = ArrayList<String>()
            var storedAny = false
            try {
                for (uri in uris) {
                    val label = uri.lastPathSegment?.substringAfterLast('/')?.takeIf { it.isNotBlank() }
                        ?: context.getString(R.string.library_untitled)
                    val meta = try {
                        withContext(Dispatchers.IO) { readPickedMeta(context.contentResolver, uri) }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        failed.add(context.getString(R.string.library_files_unreadable, label))
                        continue
                    }
                    val name = when (val validated = validateImportName(meta.name)) {
                        is ImportNameResult.Invalid -> {
                            failed.add(context.getString(R.string.library_files_invalid_name, validated.name))
                            continue
                        }
                        is ImportNameResult.Safe -> validated.name
                        null -> try {
                            withContext(Dispatchers.IO) {
                                generatedNameFor(context, context.contentResolver, uri)
                            }
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Throwable) {
                            failed.add(context.getString(R.string.library_files_unreadable, label))
                            continue
                        }
                    }
                    if (isCanvasName(name)) {
                        failed.add(context.getString(R.string.library_files_canvas_refused, name))
                        continue
                    }
                    if (meta.size != null && meta.size > MAX_IMPORT_BYTES) {
                        failed.add(context.getString(R.string.library_files_too_large, name))
                        continue
                    }
                    val bytes = try {
                        withContext(Dispatchers.IO) {
                            val stream = context.contentResolver.openInputStream(uri)
                                ?: throw IOException("No stream for the selected file")
                            readAttachmentBytes(stream, meta.size)
                        }
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: ImportLimitException) {
                        failed.add(context.getString(R.string.library_files_too_large, name))
                        continue
                    } catch (error: OutOfMemoryError) {
                        failed.add(context.getString(R.string.library_files_memory_failed, name))
                        continue
                    } catch (error: Throwable) {
                        failed.add(context.getString(R.string.library_files_unreadable, name))
                        continue
                    }
                    if (isMarkdownName(name)) {
                        if (askMarkdown(name) == MdChoice.Cancel) continue
                        val text = try {
                            decodeStrictUtf8(bytes)
                        } catch (_: OutOfMemoryError) {
                            failed.add(context.getString(R.string.library_files_memory_failed, name))
                            continue
                        }
                        if (text == null) {
                            failed.add(context.getString(R.string.library_files_utf8_failed, name))
                            continue
                        }
                        try {
                            val pageId = newPageId()
                            val now = System.currentTimeMillis()
                            val cmd = command(
                                "page.createFromFolder",
                                JSONObject()
                                    .put("id", pageId)
                                    .put("parentId", JSONObject.NULL)
                                    .put(
                                        "files",
                                        JSONArray().put(
                                            JSONObject()
                                                .put("path", pageImportPath(name))
                                                .put("text", text),
                                        ),
                                    )
                                    .put("literal", true)
                                    .put("tzOffsetMinutes", TimeZone.getDefault().getOffset(now) / 60_000),
                            )
                            workspace.execute(listOf(cmd))
                            imported.add(name)
                        } catch (error: CancellationException) {
                            throw error
                        } catch (error: Throwable) {
                            failed.add(
                                context.getString(
                                    R.string.library_files_import_page_failed,
                                    name,
                                    workspace.message(error),
                                ),
                            )
                        }
                        continue
                    }
                    try {
                        workspace.pageAction {
                            workspace.perform { it.storeFile(name, bytes) }
                        }
                        storedAny = true
                        imported.add(name)
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: OutOfMemoryError) {
                        failed.add(context.getString(R.string.library_files_memory_failed, name))
                    } catch (error: Throwable) {
                        failed.add(
                            context.getString(
                                R.string.library_files_import_failed,
                                name,
                                workspace.message(error),
                            ),
                        )
                    }
                }
                if (storedAny) workspace.scheduleSync()
                reloadDisk()
                if (imported.isNotEmpty() || failed.isNotEmpty()) {
                    outcome = ImportOutcome(imported.toList(), failed.toList())
                }
            } finally {
                importing = false
                mdPrompt = null
                val decision = mdDecision
                mdDecision = null
                decision?.cancel()
            }
        }
    }

    val addLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) startImport(uris)
    }

    val canEvict = syncState.catalogueConfirmed
    val rows = remember(disk, large, query, largeOnly, bySize, canEvict) {
        val joined = joinFiles(large, disk.orEmpty(), largeOnly).map { row ->
            if (row.removable && !canEvict) row.copy(removable = false) else row
        }
        sortFiles(filterFiles(joined, query), bySize = largeOnly || bySize)
    }

    val refreshState = rememberPullToRefreshState()
    val bars = LocalShellInsets.current
    PullToRefreshBox(
        isRefreshing = refreshing,
        state = refreshState,
        onRefresh = {
            if (!refreshing && !importing) {
                scope.launch {
                    refreshing = true
                    try {
                        workspace.sync.synchronize()
                        reloadDisk()
                    } catch (error: CancellationException) {
                        throw error
                    } catch (error: Throwable) {
                        workspace.report(error)
                    } finally {
                        refreshing = false
                    }
                }
            }
        },
        indicator = {
            PullToRefreshDefaults.Indicator(
                state = refreshState,
                isRefreshing = refreshing,
                modifier = Modifier.align(Alignment.TopCenter).padding(top = bars.calculateTopPadding()),
            )
        },
        modifier = Modifier.fillMaxSize(),
    ) {
        LazyColumn(
            modifier = Modifier.fillMaxSize().canvasBackground(),
            contentPadding = underBars(PaddingValues(start = Space.screen, end = Space.screen, top = Space.heading, bottom = Space.end)),
        ) {
            item(key = "header") {
                Column(verticalArrangement = Arrangement.spacedBy(Space.group)) {
                    FlatGlass {
                        GlassSearchField(
                            value = query,
                            onValueChange = { query = it },
                            placeholder = stringResource(R.string.library_files_search),
                            clearLabel = stringResource(R.string.library_files_clear_search),
                        )
                    }
                    // As tall as its text, so the gaps around it are the header's; the touch targets overflow it.
                    val textStyle = MaterialTheme.typography.bodyLarge
                    val textHeight = with(LocalDensity.current) { textStyle.lineHeight.toDp() }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.fillMaxWidth().height(textHeight),
                    ) {
                        TextButton(
                            onClick = { addLauncher.launch(arrayOf("*/*")) },
                            enabled = !importing,
                            contentPadding = PaddingValues(0.dp),
                            modifier = Modifier.alignByBaseline().requiredHeight(48.dp),
                        ) {
                            if (importing) {
                                DelayedActivityMark(
                                    kind = ActivityKind.Transfer,
                                    label = stringResource(R.string.library_files_adding),
                                )
                            } else {
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_add),
                                    contentDescription = null,
                                    modifier = Modifier.size(20.dp),
                                )
                                Spacer(Modifier.width(Space.inline))
                                Text(stringResource(R.string.library_files_add), style = textStyle)
                            }
                        }
                        Spacer(Modifier.weight(1f))
                        val sortLabel = stringResource(R.string.library_files_sort)
                        val sortValue = stringResource(
                            if (bySize) R.string.library_files_sort_size else R.string.library_files_sort_name,
                        )
                        Box(Modifier.alignByBaseline()) {
                            TextButton(
                                onClick = { sortMenu = true },
                                contentPadding = PaddingValues(0.dp),
                                modifier = Modifier
                                    .requiredHeight(48.dp)
                                    .semantics { contentDescription = "$sortLabel: $sortValue" },
                            ) {
                                Text(sortValue, style = textStyle)
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.library_ic_expand_more),
                                    contentDescription = null,
                                    modifier = Modifier.offset(x = 18.dp * 6 / 24).size(18.dp),
                                )
                            }
                            BasaDropdownMenu(expanded = sortMenu, onDismissRequest = { sortMenu = false }) {
                                for ((value, label) in listOf(
                                    false to R.string.library_files_sort_name,
                                    true to R.string.library_files_sort_size,
                                )) {
                                    DropdownMenuItem(
                                        text = { Text(stringResource(label)) },
                                        modifier = Modifier.semantics { selected = bySize == value },
                                        leadingIcon = {
                                            if (bySize == value) {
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
                                            bySize = value
                                            prefs.edit().putBoolean("bySize", value).apply()
                                            sortMenu = false
                                        },
                                    )
                                }
                            }
                        }
                    }
                    if (large.isNotEmpty() || largeOnly) {
                        SegmentedControl(
                            options = listOf(
                                stringResource(R.string.library_files_all),
                                stringResource(R.string.library_files_large),
                            ),
                            selected = if (largeOnly) 1 else 0,
                        ) { largeOnly = it == 1 }
                    }
                }
            }
            val problem = failure
            val loaded = disk
            if (problem != null) {
                item(key = "failure") {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(top = Space.section),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(Space.heading),
                    ) {
                        Text(
                            text = stringResource(R.string.library_files_load_failed),
                            style = MaterialTheme.typography.titleMedium,
                            color = colors.ink,
                            textAlign = TextAlign.Center,
                        )
                        Text(
                            text = problem,
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                            textAlign = TextAlign.Center,
                        )
                        FlatGlass {
                            GlassButton(stringResource(R.string.library_files_reload), prominent = true) {
                                scope.launch { reloadDisk() }
                            }
                        }
                    }
                }
            } else if (loaded == null) {
                item(key = "loading") {
                    Box(
                        modifier = Modifier.fillMaxWidth().padding(top = Space.section),
                        contentAlignment = Alignment.Center,
                    ) {
                        DelayedActivityMark(
                            kind = ActivityKind.Waiting,
                            label = stringResource(R.string.library_files_loading),
                        )
                    }
                }
            } else if (rows.isEmpty()) {
                item(key = "empty") {
                    val trimmed = query.trim()
                    if (trimmed.isNotEmpty()) {
                        Text(
                            text = stringResource(R.string.library_files_no_matches, trimmed),
                            style = MaterialTheme.typography.bodyLarge,
                            color = colors.secondary,
                            textAlign = TextAlign.Center,
                            modifier = Modifier.fillMaxWidth().padding(top = Space.section),
                        )
                    } else {
                        ArtworkUnavailableView(
                            title = stringResource(
                                if (largeOnly) R.string.library_files_empty_large else R.string.library_files_empty,
                            ),
                            symbol = ImageVector.vectorResource(R.drawable.foundation_ic_folder),
                            description = stringResource(R.string.library_files_empty_description),
                        )
                    }
                }
            } else {
                items(rows, key = { it.path }) { file ->
                    FileRow(
                        context = context,
                        file = file,
                        busyPath = busyPath,
                        onOpen = { open(file) },
                        onShare = { shareLocal(context, workspace, file) },
                        onOpenPage = { id ->
                            if (workspace.page(id) != null) navigator.open(id)
                        },
                        onRemove = { removing = file },
                    )
                }
            }
        }
    }

    removing?.let { file ->
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text(stringResource(R.string.library_files_remove_title)) },
            text = { Text(stringResource(R.string.library_files_remove_message, file.name)) },
            confirmButton = {
                TextButton(onClick = {
                    removing = null
                    evict(file)
                }) {
                    Text(stringResource(R.string.library_files_remove))
                }
            },
            dismissButton = {
                TextButton(onClick = { removing = null }) {
                    Text(stringResource(R.string.library_cancel))
                }
            },
        )
    }

    metered?.let { file ->
        MeteredConsent(
            sizeBytes = file.size,
            onConfirm = {
                metered = null
                download(file, true)
            },
            onDismiss = { metered = null },
        )
    }

    mdPrompt?.let { prompt ->
        AlertDialog(
            onDismissRequest = { finishMd(MdChoice.Cancel) },
            title = { Text(stringResource(R.string.library_files_import_page_title)) },
            text = {
                Column {
                    Text(stringResource(R.string.library_files_import_page_question, prompt.name))
                    Text(
                        text = stringResource(R.string.library_files_import_page_message),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                        modifier = Modifier.padding(top = Space.heading),
                    )
                }
            },
            confirmButton = {
                TextButton(onClick = { finishMd(MdChoice.Page) }) {
                    Text(stringResource(R.string.library_files_import_page_action))
                }
            },
            dismissButton = {
                TextButton(onClick = { finishMd(MdChoice.Cancel) }) {
                    Text(stringResource(R.string.library_cancel))
                }
            },
        )
    }

    outcome?.let { result ->
        AlertDialog(
            onDismissRequest = { outcome = null },
            title = { Text(stringResource(R.string.library_files_import_title)) },
            text = {
                Column(Modifier.verticalScroll(rememberScrollState())) {
                    if (result.imported.isNotEmpty()) {
                        Text(
                            text = pluralStringResource(R.plurals.library_files_import_done, result.imported.size, result.imported.size),
                            style = MaterialTheme.typography.bodyMedium,
                            fontWeight = FontWeight.Medium,
                            color = colors.ink,
                        )
                        for (name in result.imported) {
                            Text(
                                text = name,
                                style = MaterialTheme.typography.bodySmall,
                                color = colors.secondary,
                                modifier = Modifier.padding(top = Space.line),
                            )
                        }
                    } else if (result.failed.isNotEmpty()) {
                        Text(
                            text = stringResource(R.string.library_files_import_none),
                            style = MaterialTheme.typography.bodyMedium,
                            color = colors.secondary,
                        )
                    }
                    if (result.failed.isNotEmpty()) {
                        Column(
                            modifier = Modifier.padding(top = if (result.imported.isNotEmpty()) Space.group else 0.dp),
                            verticalArrangement = Arrangement.spacedBy(Space.line),
                        ) {
                            for (message in result.failed) {
                                Text(
                                    text = message,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = colors.ink,
                                )
                            }
                        }
                    }
                }
            },
            confirmButton = {
                TextButton(onClick = { outcome = null }) {
                    Text(stringResource(R.string.library_ok))
                }
            },
        )
    }
}

private fun shareLocal(context: Context, workspace: Workspace, file: FileEntry) {
    // The row's Share action hands a private copy of the local attachment to the system share sheet.
    val scope = workspace.scope
    scope.launch {
        try {
            val local = withContext(Dispatchers.IO) { workspace.attachment(file.path) }
            withContext(Dispatchers.Main.immediate) {
                dev.basa.android.editor.FileExchange.shareFile(context, local, null)
            }
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            workspace.report(error)
        }
    }
}

@Composable
private fun FileRow(
    context: Context,
    file: FileEntry,
    busyPath: String?,
    onOpen: () -> Unit,
    onShare: () -> Unit,
    onOpenPage: (String) -> Unit,
    onRemove: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val disabled = busyPath != null
    val busy = busyPath == file.path
    var menu by remember { mutableStateOf(false) }
    val sizeText = remember(context, file.size) { Formatter.formatShortFileSize(context, file.size.toLong()) }
    val iconRes = when (fileKind(file.path)) {
        FileKind.Image -> R.drawable.library_ic_file_image
        FileKind.Video -> R.drawable.library_ic_file_video
        FileKind.Audio -> R.drawable.library_ic_file_audio
        FileKind.Pdf -> R.drawable.library_ic_file_pdf
        FileKind.Archive -> R.drawable.library_ic_file_archive
        FileKind.Text, FileKind.Other -> R.drawable.foundation_ic_doc
    }
    Row(
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.fillMaxWidth().defaultMinSize(minHeight = 56.dp),
    ) {
        Row(
            verticalAlignment = Alignment.CenterVertically,
            modifier = Modifier
                .weight(1f)
                .clickable(
                    enabled = !disabled,
                    onClickLabel = stringResource(
                        if (file.local) R.string.library_files_preview_hint else R.string.library_files_download_preview_hint,
                    ),
                    onClick = onOpen,
                )
                .padding(vertical = Space.row),
        ) {
            Icon(
                imageVector = ImageVector.vectorResource(iconRes),
                contentDescription = null,
                tint = colors.secondary,
                modifier = Modifier.size(FILE_MARK),
            )
            Spacer(Modifier.width(Space.inline))
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
                Text(
                    text = file.name,
                    style = MaterialTheme.typography.bodyLarge,
                    color = colors.ink,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
                if (file.folder.isNotEmpty()) {
                    Text(
                        text = file.folder,
                        style = MaterialTheme.typography.bodySmall,
                        color = colors.secondary,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Text(
                    text = if (file.removable) {
                        stringResource(R.string.library_files_on_device, sizeText)
                    } else {
                        sizeText
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
            if (busy) {
                CircularProgressIndicator(
                    modifier = Modifier.size(22.dp),
                    strokeWidth = 2.dp,
                    color = colors.accent,
                )
            } else if (!file.local) {
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.library_ic_download),
                    contentDescription = stringResource(R.string.library_files_download),
                    tint = colors.accent,
                    modifier = Modifier.size(22.dp),
                )
            } else if (!file.removable && file.links.isEmpty()) {
                RowChevron()
            }
        }
        if (file.local || file.links.isNotEmpty() || file.removable) {
            // The glyph, not its touch target, sits on the screen's edge.
            Box(Modifier.offset(x = (48.dp - 24.dp) / 2)) {
                IconButton(onClick = { menu = true }, enabled = !disabled) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_more),
                        contentDescription = stringResource(R.string.library_files_actions, file.name),
                        tint = colors.ink,
                    )
                }
                BasaDropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    if (file.local) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.library_files_share)) },
                            leadingIcon = {
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_share),
                                    contentDescription = null,
                                    modifier = Modifier.size(20.dp),
                                )
                            },
                            onClick = {
                                menu = false
                                onShare()
                            },
                        )
                    }
                    if (file.links.isNotEmpty()) {
                        Text(
                            text = stringResource(R.string.library_files_linked_from),
                            style = MaterialTheme.typography.labelMedium,
                            color = colors.secondary,
                            modifier = Modifier.padding(horizontal = Space.inline, vertical = Space.heading),
                        )
                        for (link in file.links) {
                            DropdownMenuItem(
                                text = { Text(link.title.ifBlank { stringResource(R.string.library_untitled) }) },
                                leadingIcon = {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_doc),
                                        contentDescription = null,
                                        modifier = Modifier.size(20.dp),
                                    )
                                },
                                onClick = {
                                    menu = false
                                    onOpenPage(link.id)
                                },
                            )
                        }
                    }
                    if (file.removable) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.library_files_remove), color = colors.danger) },
                            leadingIcon = {
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.library_ic_cloud_off),
                                    contentDescription = null,
                                    tint = colors.danger,
                                    modifier = Modifier.size(20.dp),
                                )
                            },
                            onClick = {
                                menu = false
                                onRemove()
                            },
                        )
                    }
                }
            }
        }
    }
    HorizontalDivider(modifier = Modifier.padding(start = FILE_MARK + Space.inline), thickness = 0.5.dp, color = colors.line)
}

private val FILE_MARK = 26.dp
