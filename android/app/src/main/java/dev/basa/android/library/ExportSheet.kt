package dev.basa.android.library

import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.editor.FileExchange
import dev.basa.android.editor.exportFileIdentifier
import dev.basa.android.editor.resolveExportFile
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

private const val TEXT_SHARE_LIMIT_BYTES = 200_000

@Composable
fun ExportSheet(workspace: Workspace, navigator: Navigator, pageId: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val page = workspace.page(pageId)
    var busy by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var oversize by remember { mutableStateOf(false) }
    var pendingSaveId by rememberSaveable { mutableStateOf<String?>(null) }
    var pendingSaveMime by rememberSaveable { mutableStateOf<String?>(null) }

    fun clearPendingSave() {
        pendingSaveId = null
        pendingSaveMime = null
    }

    fun finishSave(destination: Uri?) {
        val identifier = pendingSaveId
        val source = identifier?.let { resolveExportFile(context, it) }
        clearPendingSave()
        if (destination == null) {
            busy = false
            return
        }
        if (source == null) {
            busy = false
            workspace.report(IOException(context.getString(R.string.library_export_missing)))
            return
        }
        scope.launch {
            try {
                FileExchange.saveCopy(context, source, destination)
                workspace.application.emitFeedback(Feedback.Success)
                workspace.notice(context.getString(R.string.library_export_copy_saved))
                busy = false
                onDismiss()
            } catch (error: CancellationException) {
                busy = false
                throw error
            } catch (error: Throwable) {
                busy = false
                workspace.report(error)
            }
        }
    }

    val markdownLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("text/markdown"),
    ) { uri -> finishSave(uri) }
    val zipLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.CreateDocument("application/zip"),
    ) { uri -> finishSave(uri) }

    fun run(work: suspend () -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                work()
            } catch (error: CancellationException) {
                busy = false
                throw error
            } catch (error: Throwable) {
                busy = false
                workspace.report(error)
            }
        }
    }

    fun shareText() {
        val title = workspace.title(pageId)
        run {
            val body = workspace.pageAction { workspace.perform { it.pageMarkdown(pageId) } }
            val text = if (body.isEmpty()) title else "$title\n\n$body"
            if (text.toByteArray(Charsets.UTF_8).size > TEXT_SHARE_LIMIT_BYTES) {
                oversize = true
                busy = false
            } else {
                withContext(Dispatchers.Main.immediate) { FileExchange.shareText(context, text) }
                workspace.application.emitFeedback(Feedback.Success)
                busy = false
                onDismiss()
            }
        }
    }

    fun shareMarkdown() {
        run {
            val file = workspace.pageAction { FileExchange.exportMarkdown(workspace, pageId) }
            withContext(Dispatchers.Main.immediate) { FileExchange.shareFile(context, file) }
            workspace.application.emitFeedback(Feedback.Success)
            busy = false
            onDismiss()
        }
    }

    fun saveMarkdownCopy() {
        run {
            val file = workspace.pageAction { FileExchange.exportMarkdown(workspace, pageId) }
            val identifier = exportFileIdentifier(context, file)
            if (identifier == null) {
                workspace.report(IOException(context.getString(R.string.library_export_missing)))
                busy = false
                return@run
            }
            withContext(Dispatchers.Main.immediate) {
                pendingSaveId = identifier
                if (file.name.endsWith(".zip", ignoreCase = true)) {
                    pendingSaveMime = "application/zip"
                    zipLauncher.launch(file.name)
                } else {
                    pendingSaveMime = "text/markdown"
                    markdownLauncher.launch(file.name)
                }
            }
        }
    }

    fun exportPdf() {
        run {
            withContext(Dispatchers.Main.immediate) {
                workspace.printPage(pageId, workspace.title(pageId))
            }
            workspace.application.emitFeedback(Feedback.Success)
            busy = false
            onDismiss()
        }
    }

    Dialog(
        onDismissRequest = { if (!busy) onDismiss() },
        properties = DialogProperties(dismissOnBackPress = !busy, dismissOnClickOutside = !busy),
    ) {
        Surface(
            shape = RoundedCornerShape(20.dp),
            color = colors.elevated,
            tonalElevation = 3.dp,
            shadowElevation = 6.dp,
        ) {
            Column(Modifier.padding(horizontal = 20.dp, vertical = 16.dp)) {
                Text(
                    text = stringResource(R.string.library_export_title),
                    style = MaterialTheme.typography.titleLarge,
                    fontWeight = FontWeight.SemiBold,
                    color = colors.ink,
                    modifier = Modifier.padding(bottom = 8.dp),
                )
                if (page == null) {
                    Text(
                        text = stringResource(R.string.library_page_missing),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                        modifier = Modifier.padding(vertical = 12.dp),
                    )
                } else {
                    val pdfAvailable = (navigator.route as? Route.Page)?.pageId == pageId && workspace.editorPageId == pageId
                    ExportOption(
                        title = stringResource(R.string.library_export_share_text),
                        detail = stringResource(R.string.library_export_share_text_detail),
                        enabled = !busy,
                        onClick = { shareText() },
                    )
                    ExportOption(
                        title = stringResource(R.string.library_export_share_markdown),
                        detail = stringResource(R.string.library_export_share_markdown_detail),
                        enabled = !busy,
                        onClick = { shareMarkdown() },
                    )
                    ExportOption(
                        title = stringResource(R.string.library_export_save_copy),
                        detail = stringResource(R.string.library_export_save_copy_detail),
                        enabled = !busy,
                        onClick = { saveMarkdownCopy() },
                    )
                    ExportOption(
                        title = stringResource(R.string.library_export_pdf),
                        detail = if (pdfAvailable) {
                            stringResource(R.string.library_export_pdf_detail)
                        } else {
                            stringResource(R.string.library_export_pdf_unavailable)
                        },
                        enabled = !busy && pdfAvailable,
                        onClick = { exportPdf() },
                    )
                    if (busy) {
                        Row(
                            modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            DelayedActivityMark(kind = ActivityKind.Transfer)
                        }
                    }
                }
                Row(
                    modifier = Modifier.fillMaxWidth().padding(top = 8.dp),
                    horizontalArrangement = Arrangement.End,
                ) {
                    TextButton(onClick = { if (!busy) onDismiss() }, enabled = !busy) {
                        Text(stringResource(R.string.library_close))
                    }
                }
            }
        }

        if (oversize) {
            AlertDialog(
                onDismissRequest = { oversize = false },
                title = { Text(stringResource(R.string.library_export_oversize_title)) },
                text = { Text(stringResource(R.string.library_export_oversize_message)) },
                confirmButton = {
                    TextButton(onClick = {
                        oversize = false
                        shareMarkdown()
                    }) {
                        Text(stringResource(R.string.library_export_oversize_action))
                    }
                },
                dismissButton = {
                    TextButton(onClick = { oversize = false }) {
                        Text(stringResource(R.string.library_cancel))
                    }
                },
            )
        }
    }
}

@Composable
private fun ExportOption(
    title: String,
    detail: String,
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
            fontWeight = FontWeight.Medium,
            color = if (enabled) colors.ink else colors.muted,
        )
        Text(
            text = detail,
            style = MaterialTheme.typography.bodySmall,
            color = colors.secondary,
            modifier = Modifier.padding(top = 2.dp),
        )
    }
}
