package dev.basa.android.library

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.underBars
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.BasaSheet
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.SegmentedControl
import dev.basa.android.ui.SheetHeader
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.feedback
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.basa_ffi.FfiVersion
import uniffi.basa_ffi.FfiVersionSource

@Composable
fun HistoryScreen(workspace: Workspace, navigator: Navigator, pageId: String) {
    var versions by remember(pageId) { mutableStateOf<List<FfiVersion>?>(null) }
    var failure by remember(pageId) { mutableStateOf<String?>(null) }
    var selected by remember(pageId) { mutableStateOf<FfiVersion?>(null) }
    var reload by remember(pageId) { mutableIntStateOf(0) }
    val colors = LocalBasaColors.current
    val generation = workspace.generation

    LaunchedEffect(pageId, generation, reload) {
        failure = null
        try {
            val list = workspace.perform { it.pageVersions(pageId) }
            versions = list
            val current = selected
            if (current != null && list.none { it.revision == current.revision }) selected = null
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            versions = null
            failure = workspace.message(error)
        }
    }

    val page = workspace.page(pageId)
    LazyColumn(
        modifier = Modifier.fillMaxSize().canvasBackground(),
        contentPadding = underBars(PaddingValues(start = Space.screen, end = Space.screen, top = Space.heading, bottom = Space.end)),
    ) {
        if (page != null) {
            item(key = "title") {
                Text(
                    text = page.title.takeIf { it.isNotBlank() } ?: stringResource(R.string.library_untitled),
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(bottom = Space.heading)
                        .semantics { heading() },
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.Bold,
                    color = colors.ink,
                )
            }
        }
        val failed = failure
        val list = versions
        when {
            failed != null -> item(key = "failure") {
                HistoryFailure(failed) { reload++ }
            }
            list == null -> item(key = "loading") {
                Box(Modifier.fillMaxWidth().padding(top = Space.section), contentAlignment = Alignment.Center) {
                    DelayedActivityMark(
                        kind = ActivityKind.Waiting,
                        label = stringResource(R.string.history_loading),
                    )
                }
            }
            list.isEmpty() -> item(key = "empty") {
                ArtworkUnavailableView(
                    title = stringResource(R.string.history_empty),
                    symbol = ImageVector.vectorResource(R.drawable.library_ic_history),
                )
            }
            else -> items(list, key = { it.revision }) { version ->
                VersionRow(version) { selected = version }
                HorizontalDivider(
                    modifier = Modifier.padding(start = VERSION_MARK + Space.inline),
                    thickness = 0.5.dp,
                    color = colors.line,
                )
            }
        }
    }

    val chosen = selected
    if (chosen != null) {
        val currentRevision = versions?.firstOrNull { it.source == FfiVersionSource.CURRENT }?.revision
        VersionReader(
            workspace = workspace,
            navigator = navigator,
            pageId = pageId,
            version = chosen,
            currentRevision = currentRevision,
            onStale = { reload++ },
            onDismiss = { selected = null },
        )
    }
}

@Composable
private fun HistoryFailure(message: String, onRetry: () -> Unit) {
    val colors = LocalBasaColors.current
    Column(
        modifier = Modifier.fillMaxWidth().padding(top = Space.section),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(Space.heading),
    ) {
        Text(
            text = stringResource(R.string.history_load_failed),
            style = MaterialTheme.typography.titleMedium,
            color = colors.ink,
            textAlign = TextAlign.Center,
        )
        Text(
            text = message,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
            textAlign = TextAlign.Center,
        )
        FlatGlass {
            GlassButton(stringResource(R.string.history_reload), prominent = true, onClick = onRetry)
        }
    }
}

@Composable
private fun VersionRow(version: FfiVersion, onOpen: () -> Unit) {
    val colors = LocalBasaColors.current
    val current = version.source == FfiVersionSource.CURRENT
    val headline = if (current) stringResource(R.string.history_current_version) else libraryDate(version.tMs)
    val description = versionDescription(version)
    val hint = stringResource(
        if (current) R.string.history_hint_read else R.string.history_hint_compare,
    )
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(
                onClickLabel = hint,
                role = androidx.compose.ui.semantics.Role.Button,
                onClick = onOpen,
            )
            .defaultMinSize(minHeight = 52.dp)
            .padding(vertical = Space.row),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        VersionMark(current)
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(Space.line),
        ) {
            Text(
                text = headline,
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = colors.ink,
            )
            if (description.isNotEmpty()) {
                Text(
                    text = description,
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                )
            }
        }
        RowChevron()
    }
}

@Composable
private fun VersionMark(current: Boolean) {
    val colors = LocalBasaColors.current
    Canvas(modifier = Modifier.size(VERSION_MARK).clearAndSetSemantics {}) {
        val tint = if (current) colors.accent else colors.secondary
        val stroke = 1.8.dp.toPx()
        if (current) {
            drawCircle(tint)
            val path = Path().apply {
                moveTo(size.width * 0.28f, size.height * 0.52f)
                lineTo(size.width * 0.44f, size.height * 0.68f)
                lineTo(size.width * 0.72f, size.height * 0.36f)
            }
            drawPath(
                path = path,
                color = colors.canvas,
                style = Stroke(width = stroke, cap = StrokeCap.Round, join = StrokeJoin.Round),
            )
        } else {
            drawCircle(
                color = tint,
                radius = size.minDimension / 2f - stroke / 2f,
                style = Stroke(width = stroke),
            )
            drawLine(
                color = tint,
                start = Offset(size.width / 2f, size.height / 2f),
                end = Offset(size.width / 2f, size.height * 0.26f),
                strokeWidth = stroke,
                cap = StrokeCap.Round,
            )
            drawLine(
                color = tint,
                start = Offset(size.width / 2f, size.height / 2f),
                end = Offset(size.width * 0.72f, size.height * 0.56f),
                strokeWidth = stroke,
                cap = StrokeCap.Round,
            )
        }
    }
}

@Composable
private fun versionDescription(version: FfiVersion): String {
    val author = when (version.writer) {
        "app" -> stringResource(R.string.history_you)
        else -> version.writer
    }
    val sourceLabel = if (version.source == FfiVersionSource.SNAPSHOT) {
        stringResource(R.string.history_snapshot)
    } else {
        kindLabel(version.kind)
    }
    val first = if (version.source == FfiVersionSource.CURRENT) libraryDate(version.tMs) else sourceLabel
    return listOf(first, author).filter { it.isNotEmpty() }.joinToString(" · ")
}

@Composable
private fun kindLabel(kind: String): String = when (kind) {
    "applied" -> stringResource(R.string.history_kind_applied)
    "merged" -> stringResource(R.string.history_kind_merged)
    "created" -> stringResource(R.string.history_kind_created)
    "direct" -> stringResource(R.string.history_kind_direct)
    "snapshot" -> stringResource(R.string.history_snapshot)
    else -> kind
}

private val VERSION_MARK = 22.dp

@Composable
private fun VersionReader(
    workspace: Workspace,
    navigator: Navigator,
    pageId: String,
    version: FfiVersion,
    currentRevision: String?,
    onStale: () -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val view = LocalView.current
    val scope = rememberCoroutineScope()
    var full by remember(version.revision) { mutableStateOf(false) }
    var loaded by remember(version.revision) { mutableStateOf(false) }
    var restoring by remember(version.revision) { mutableStateOf(false) }
    var confirm by remember(version.revision) { mutableStateOf(false) }
    var failure by remember(version.revision) { mutableStateOf<String?>(null) }
    var knownCurrent by remember(version.revision) { mutableStateOf(currentRevision) }
    var rereview by remember(version.revision) { mutableIntStateOf(0) }
    val staleMessage = stringResource(R.string.history_changed_rereview)
    val pageTitle = workspace.page(pageId)?.title?.takeIf { it.isNotBlank() }
        ?: stringResource(R.string.library_untitled)
    val current = version.source == FfiVersionSource.CURRENT
    val snapshot = full || current

    fun restore() {
        if (restoring) return
        restoring = true
        failure = null
        scope.launch {
            try {
                val latest = workspace.perform { it.pageVersions(pageId) }
                val latestCurrent = latest.firstOrNull { it.source == FfiVersionSource.CURRENT }?.revision
                val reviewed = knownCurrent
                if (reviewed == null || (latestCurrent != null && latestCurrent != reviewed)) {
                    if (latestCurrent != null) knownCurrent = latestCurrent
                    loaded = false
                    rereview++
                    restoring = false
                    failure = staleMessage
                    onStale()
                    return@launch
                }
                workspace.pageAction {
                    workspace.perform { it.restoreVersionIfCurrent(pageId, version.revision, reviewed) }
                }
                view.feedback(Feedback.Success)
                workspace.refresh()
                restoring = false
                onDismiss()
                navigator.open(pageId)
            } catch (error: CancellationException) {
                restoring = false
                throw error
            } catch (error: Throwable) {
                restoring = false
                failure = workspace.message(error)
            }
        }
    }

    BasaSheet(onClose = onDismiss, locked = restoring) { close ->
        SheetHeader(
            title = pageTitle,
            closeLabel = stringResource(R.string.library_close),
            onClose = close,
            closeEnabled = !restoring,
            confirm = if (current) null else stringResource(R.string.history_restore),
            confirmEnabled = loaded && !restoring,
            onConfirm = { confirm = true },
        )
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.screen),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Space.heading),
        ) {
            Text(
                text = if (current) stringResource(R.string.history_current_version) else libraryDate(version.tMs),
                style = MaterialTheme.typography.bodySmall,
                color = colors.secondary,
            )
            if (restoring) {
                Text(
                    text = stringResource(R.string.history_restoring),
                    style = MaterialTheme.typography.labelLarge,
                    color = colors.secondary,
                )
            }
            if (!current) {
                SegmentedControl(
                    options = listOf(
                        stringResource(R.string.history_changes_since),
                        stringResource(R.string.history_full_version),
                    ),
                    selected = if (full) 1 else 0,
                ) {
                    if (!restoring && full != (it == 1)) {
                        loaded = false
                        full = it == 1
                    }
                }
            }
        }
        Box(modifier = Modifier.weight(1f).fillMaxWidth()) {
            key(rereview) {
                LoadRevisionDiff(
                    workspace = workspace,
                    pageId = pageId,
                    from = if (snapshot) null else version.revision,
                    to = if (snapshot) version.revision else null,
                    snapshot = snapshot,
                    onLoaded = { loaded = it },
                )
            }
        }
    }

    if (confirm) {
        AlertDialog(
            onDismissRequest = { confirm = false },
            title = { Text(stringResource(R.string.history_restore_confirm_title)) },
            text = {
                Text(
                    stringResource(
                        R.string.history_restore_confirm_message,
                        pageTitle,
                        libraryDate(version.tMs),
                    ),
                )
            },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirm = false
                        restore()
                    },
                ) {
                    Text(
                        text = stringResource(R.string.history_restore_confirm_action),
                        color = colors.danger,
                    )
                }
            },
            dismissButton = {
                TextButton(onClick = { confirm = false }) {
                    Text(stringResource(R.string.library_cancel))
                }
            },
        )
    }

    val message = failure
    if (message != null) {
        AlertDialog(
            onDismissRequest = { failure = null },
            title = { Text(stringResource(R.string.history_restore_failed)) },
            text = { Text(message) },
            confirmButton = {
                TextButton(onClick = { failure = null }) {
                    Text(stringResource(R.string.foundation_ok))
                }
            },
        )
    }
}
