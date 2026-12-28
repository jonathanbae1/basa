package dev.basa.android.library

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.CanvasList
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.feedback
import dev.basa.android.ui.surfaceCard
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
    CanvasList {
        if (page != null) {
            item(key = "title") {
                Text(
                    text = page.title.takeIf { it.isNotBlank() } ?: stringResource(R.string.library_untitled),
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(vertical = 4.dp)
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
                Box(Modifier.fillMaxWidth().padding(vertical = 16.dp)) {
                    DelayedActivityMark(
                        kind = ActivityKind.Waiting,
                        label = stringResource(R.string.history_loading),
                    )
                }
            }
            list.isEmpty() -> item(key = "empty") {
                Column(
                    modifier = Modifier.fillMaxWidth().padding(32.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_journal),
                        contentDescription = null,
                        tint = colors.muted,
                        modifier = Modifier.size(32.dp),
                    )
                    Spacer(Modifier.height(12.dp))
                    Text(
                        text = stringResource(R.string.history_empty),
                        style = MaterialTheme.typography.titleMedium,
                        color = colors.ink,
                        textAlign = TextAlign.Center,
                    )
                }
            }
            else -> items(list, key = { it.revision }) { version ->
                VersionRow(version) { selected = version }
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
        modifier = Modifier.fillMaxWidth().padding(32.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            text = stringResource(R.string.history_load_failed),
            style = MaterialTheme.typography.titleMedium,
            color = colors.ink,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(8.dp))
        Text(
            text = message,
            style = MaterialTheme.typography.bodyMedium,
            color = colors.secondary,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(16.dp))
        Button(onClick = onRetry) {
            Text(stringResource(R.string.history_reload))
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
            .surfaceCard()
            .clickable(
                onClickLabel = hint,
                role = androidx.compose.ui.semantics.Role.Button,
                onClick = onOpen,
            )
            .defaultMinSize(minHeight = 52.dp)
            .padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        VersionMark(current)
        Spacer(Modifier.width(14.dp))
        Column(
            modifier = Modifier.weight(1f),
            verticalArrangement = Arrangement.spacedBy(4.dp),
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
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.secondary,
                )
            }
        }
        Spacer(Modifier.width(8.dp))
        Text(
            text = "›",
            modifier = Modifier.clearAndSetSemantics {},
            style = MaterialTheme.typography.titleMedium,
            color = colors.muted,
        )
    }
}

@Composable
private fun VersionMark(current: Boolean) {
    val colors = LocalBasaColors.current
    Canvas(modifier = Modifier.size(22.dp).clearAndSetSemantics {}) {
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

@OptIn(ExperimentalMaterial3Api::class)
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

    Dialog(
        onDismissRequest = { if (!restoring) onDismiss() },
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            dismissOnClickOutside = false,
            dismissOnBackPress = !restoring,
            decorFitsSystemWindows = false,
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
                            IconButton(
                                onClick = { if (!restoring) onDismiss() },
                                enabled = !restoring,
                            ) {
                                Icon(
                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                                    contentDescription = stringResource(R.string.library_close),
                                )
                            }
                        },
                        title = {
                            Column {
                                Text(
                                    text = pageTitle,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.SemiBold,
                                )
                                Text(
                                    text = if (current) {
                                        stringResource(R.string.history_current_version)
                                    } else {
                                        libraryDate(version.tMs)
                                    },
                                    style = MaterialTheme.typography.labelMedium,
                                    color = colors.secondary,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        },
                        actions = {
                            if (!current) {
                                if (restoring) {
                                    Text(
                                        text = stringResource(R.string.history_restoring),
                                        modifier = Modifier.padding(horizontal = 12.dp),
                                        style = MaterialTheme.typography.labelLarge,
                                        color = colors.secondary,
                                    )
                                } else {
                                    TextButton(
                                        onClick = { confirm = true },
                                        enabled = loaded,
                                    ) {
                                        Text(stringResource(R.string.history_restore))
                                    }
                                }
                            }
                        },
                    )
                },
            ) { padding ->
                Column(modifier = Modifier.fillMaxSize().padding(padding)) {
                    if (!current) {
                        SingleChoiceSegmentedButtonRow(
                            modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                        ) {
                            SegmentedButton(
                                selected = !full,
                                onClick = {
                                    loaded = false
                                    full = false
                                },
                                enabled = !restoring,
                                shape = SegmentedButtonDefaults.itemShape(index = 0, count = 2),
                            ) {
                                Text(stringResource(R.string.history_changes_since))
                            }
                            SegmentedButton(
                                selected = full,
                                onClick = {
                                    loaded = false
                                    full = true
                                },
                                enabled = !restoring,
                                shape = SegmentedButtonDefaults.itemShape(index = 1, count = 2),
                            ) {
                                Text(stringResource(R.string.history_full_version))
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
