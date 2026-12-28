package dev.basa.android.folders

import android.content.ActivityNotFoundException
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.LocalBasaColors
import java.io.IOException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal data class TreeEntry(val documentId: String, val name: String, val mime: String, val directory: Boolean)

internal class TreeUnavailableException(message: String? = null) : Exception(message)

internal object TreeAccess {
    /**
     * Lists the immediate children of `parentDocumentId` inside the granted tree. Queries use the
     * tree-aware child URI and never turn a URI into a file path.
     */
    fun children(
        resolver: ContentResolver,
        treeUri: Uri,
        parentDocumentId: String = DocumentsContract.getTreeDocumentId(treeUri),
    ): List<TreeEntry> {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocumentId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE,
        )
        val entries = mutableListOf<TreeEntry>()
        try {
            val cursor = resolver.query(childrenUri, projection, null, null, null)
                ?: throw TreeUnavailableException("The folder listing is unavailable.")
            cursor.use {
                while (it.moveToNext()) {
                    val id = it.getString(0) ?: continue
                    val name = it.getString(1) ?: continue
                    val mime = it.getString(2) ?: ""
                    entries.add(
                        TreeEntry(
                            documentId = id,
                            name = name,
                            mime = mime,
                            directory = mime == DocumentsContract.Document.MIME_TYPE_DIR,
                        ),
                    )
                }
            }
        } catch (error: SecurityException) {
            throw TreeUnavailableException(error.message)
        } catch (error: IllegalArgumentException) {
            throw TreeUnavailableException(error.message)
        } catch (error: IOException) {
            throw TreeUnavailableException(error.message)
        }
        return entries.sortedWith(
            compareByDescending<TreeEntry> { it.directory }
                .thenBy { it.name.lowercase() }
                .thenBy { it.name },
        )
    }

    fun hasGit(resolver: ContentResolver, treeUri: Uri): Boolean =
        children(resolver, treeUri).any { it.name == ".git" }

    fun rootName(resolver: ContentResolver, treeUri: Uri): String {
        val documentId = DocumentsContract.getTreeDocumentId(treeUri)
        val documentUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, documentId)
        val projection = arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
        val displayName = try {
            resolver.query(documentUri, projection, null, null, null)?.use { cursor ->
                if (!cursor.moveToFirst()) return@use null
                val column = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
                if (column >= 0) cursor.getString(column) else null
            }
        } catch (error: SecurityException) {
            throw TreeUnavailableException(error.message)
        } catch (error: IllegalArgumentException) {
            throw TreeUnavailableException(error.message)
        } catch (error: IOException) {
            throw TreeUnavailableException(error.message)
        }
        displayName?.trim()?.takeIf(::validName)?.let { return it }
        val tail = documentId.substringAfterLast(':').ifEmpty { documentId.substringAfterLast('/') }
        tail.substringAfterLast('/').substringAfterLast('\\').trim().takeIf(::validName)?.let { return it }
        throw TreeUnavailableException("The folder name is unavailable.")
    }

    private fun validName(name: String): Boolean =
        name.isNotEmpty() && !name.contains('/') && !name.contains('\\') &&
            name.none { it.isISOControl() } && name != "." && name != ".."

    fun accessible(resolver: ContentResolver, treeUri: Uri): Boolean = try {
        children(resolver, treeUri)
        true
    } catch (error: TreeUnavailableException) {
        false
    } catch (error: SecurityException) {
        false
    } catch (error: IllegalArgumentException) {
        false
    }

    /** Persists read access for the granted tree and reports whether the grant was kept. */
    fun persist(resolver: ContentResolver, treeUri: Uri): Boolean = try {
        resolver.takePersistableUriPermission(treeUri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        true
    } catch (error: SecurityException) {
        false
    } catch (error: IllegalArgumentException) {
        false
    }

    fun release(resolver: ContentResolver, treeUri: Uri) {
        try {
            resolver.releasePersistableUriPermission(treeUri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        } catch (_: SecurityException) {
            // The grant is already gone.
        } catch (_: IllegalArgumentException) {
            // The URI was not granted by this app.
        }
    }

    /** Opens one document externally with temporary read permission only, never the whole tree. */
    fun openDocument(context: Context, treeUri: Uri, entry: TreeEntry): Boolean {
        val documentUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, entry.documentId)
        val intent = Intent(Intent.ACTION_VIEW)
            .setDataAndType(documentUri, entry.mime.ifBlank { "*/*" })
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        return try {
            context.startActivity(intent)
            true
        } catch (error: ActivityNotFoundException) {
            false
        } catch (error: SecurityException) {
            false
        }
    }
}

@Composable
internal fun rememberTreePicker(onPicked: (Uri?) -> Unit): () -> Unit {
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { uri ->
        onPicked(uri)
    }
    return remember(launcher) { { launcher.launch(null) } }
}

/** A read-only browser of a connected directory tree. Children are read on demand and never written. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun ConnectedBrowser(
    context: Context,
    title: String,
    treeUriString: String,
    onLocate: () -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val treeUri = remember(treeUriString) { Uri.parse(treeUriString) }
    val resolver = context.contentResolver
    val scope = rememberCoroutineScope()
    var path by remember { mutableStateOf(listOf<Pair<String, String>>()) }
    var entries by remember { mutableStateOf<List<TreeEntry>?>(null) }
    var failure by remember { mutableStateOf(false) }
    var reload by remember { mutableStateOf(0) }
    var openError by remember { mutableStateOf(false) }

    val parentId = path.lastOrNull()?.first ?: DocumentsContract.getTreeDocumentId(treeUri)
    LaunchedEffect(treeUriString, parentId, reload) {
        entries = null
        failure = false
        entries = try {
            withContext(Dispatchers.IO) { TreeAccess.children(resolver, treeUri, parentId) }
        } catch (error: CancellationException) {
            throw error
        } catch (error: TreeUnavailableException) {
            failure = true
            emptyList()
        } catch (error: SecurityException) {
            failure = true
            emptyList()
        } catch (error: IllegalArgumentException) {
            failure = true
            emptyList()
        }
    }

    ModalBottomSheet(
        onDismissRequest = onDismiss,
        sheetState = sheetState,
        containerColor = colors.canvas,
    ) {
        Column(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 24.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    text = title,
                    style = MaterialTheme.typography.titleLarge,
                    color = colors.ink,
                    modifier = Modifier.weight(1f),
                )
                TextButton(onClick = onDismiss) {
                    Text(stringResource(R.string.home_folder_done))
                }
            }
            Text(
                text = stringResource(R.string.home_folder_connection_browse_title),
                style = MaterialTheme.typography.labelLarge,
                color = colors.secondary,
            )
            if (path.isNotEmpty()) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    TextButton(onClick = { path = path.dropLast(1) }) {
                        Text(stringResource(R.string.home_folder_connection_back))
                    }
                    Text(
                        text = path.joinToString(" / ") { it.second },
                        color = colors.secondary,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            openError.let {
                if (it) {
                    Text(
                        text = stringResource(R.string.home_folder_connection_document_failed),
                        color = colors.danger,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                }
            }
            if (failure) {
                Text(
                    text = stringResource(R.string.home_folder_connection_browse_failed),
                    color = colors.danger,
                    style = MaterialTheme.typography.bodyMedium,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(onClick = { reload += 1 }) {
                        Text(stringResource(R.string.home_folder_retry))
                    }
                    OutlinedButton(onClick = onLocate) {
                        Text(stringResource(R.string.home_folder_connection_locate))
                    }
                }
            } else {
                val list = entries
                if (list == null) {
                    Text(
                        text = stringResource(R.string.home_folder_loading),
                        color = colors.secondary,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                } else if (list.isEmpty()) {
                    Text(
                        text = stringResource(R.string.home_folder_connection_browse_empty),
                        color = colors.secondary,
                        style = MaterialTheme.typography.bodyMedium,
                    )
                } else {
                    LazyColumn(
                        modifier = Modifier.fillMaxWidth().heightIn(max = 440.dp),
                        verticalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        items(list, key = { it.documentId }) { entry ->
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable(enabled = true) {
                                        openError = false
                                        if (entry.directory) {
                                            path = path + (entry.documentId to entry.name)
                                        } else {
                                            val opened = TreeAccess.openDocument(context, treeUri, entry)
                                            if (!opened) openError = true
                                        }
                                    }
                                    .padding(vertical = 12.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                androidx.compose.material3.Icon(
                                    imageVector = ImageVector.vectorResource(
                                        if (entry.directory) R.drawable.foundation_ic_folder else R.drawable.foundation_ic_doc,
                                    ),
                                    contentDescription = null,
                                    tint = colors.secondary,
                                )
                                Text(entry.name, color = colors.ink, maxLines = 2, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                }
            }
        }
    }
}
