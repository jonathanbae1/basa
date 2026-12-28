package dev.basa.android.library

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.editor.StarterCanvas
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun StarterPreview(workspace: Workspace, navigator: Navigator, starterId: String, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val colors = LocalBasaColors.current
    val scope = rememberCoroutineScope()
    val displayName = remember(context, starterId) { starterDisplayName(context, starterId) }
    var snapshot by remember { mutableStateOf<StarterSnapshot?>(null) }
    var selected by remember { mutableStateOf("") }
    var renderedId by remember { mutableStateOf<String?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var creationFailure by remember { mutableStateOf<String?>(null) }
    var creating by remember { mutableStateOf(false) }
    var retry by remember { mutableIntStateOf(0) }
    var pagesMenu by remember { mutableStateOf(false) }

    LaunchedEffect(starterId, retry) {
        failure = null
        snapshot = null
        renderedId = null
        selected = ""
        try {
            val result = starterPreview(context, starterId)
            snapshot = result
            selected = result.root
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            failure = workspace.message(error)
        }
    }

    val info = snapshot
    val canCreate = info != null && selected.isNotEmpty() && renderedId == selected && failure == null && !creating

    fun create() {
        if (!canCreate) return
        creating = true
        scope.launch {
            try {
                val id = createStarter(workspace, context, starterId, null)
                workspace.application.emitFeedback(Feedback.Success)
                creating = false
                onDismiss()
                navigator.open(id)
            } catch (error: CancellationException) {
                creating = false
                throw error
            } catch (error: Throwable) {
                creating = false
                creationFailure = workspace.message(error)
            }
        }
    }

    Dialog(
        onDismissRequest = { if (!creating) onDismiss() },
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            dismissOnClickOutside = false,
            dismissOnBackPress = !creating,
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
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                IconButton(onClick = { if (!creating) onDismiss() }, enabled = !creating) {
                                    Icon(
                                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                                        contentDescription = stringResource(R.string.library_close),
                                    )
                                }
                                if (info != null && selected != info.root && failure == null) {
                                    IconButton(onClick = { if (!creating) selected = info.root }, enabled = !creating) {
                                        Icon(
                                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_back),
                                            contentDescription = stringResource(R.string.library_starter_back_to_start),
                                        )
                                    }
                                }
                            }
                        },
                        title = {
                            Column {
                                Text(
                                    text = displayName,
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                )
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text(
                                        text = if (info != null) {
                                            pluralStringResource(
                                                R.plurals.library_starter_preview_pages,
                                                info.pages.size,
                                                info.pages.size,
                                            )
                                        } else {
                                            stringResource(R.string.library_starter_preview_subtitle)
                                        },
                                        style = MaterialTheme.typography.labelMedium,
                                        color = colors.secondary,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    if (info != null && failure == null) {
                                        Box {
                                            IconButton(
                                                onClick = { pagesMenu = true },
                                                enabled = !creating,
                                                modifier = Modifier.size(36.dp),
                                            ) {
                                                Icon(
                                                    imageVector = ImageVector.vectorResource(R.drawable.library_ic_expand_more),
                                                    contentDescription = stringResource(R.string.library_starter_included_pages),
                                                    modifier = Modifier.size(18.dp),
                                                )
                                            }
                                            DropdownMenu(expanded = pagesMenu, onDismissRequest = { pagesMenu = false }) {
                                                Text(
                                                    text = stringResource(R.string.library_starter_included_pages),
                                                    style = MaterialTheme.typography.labelMedium,
                                                    color = colors.secondary,
                                                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                                                )
                                                for (page in info.pages) {
                                                    DropdownMenuItem(
                                                        text = {
                                                            Text(page.title.ifEmpty { stringResource(R.string.library_untitled) })
                                                        },
                                                        leadingIcon = {
                                                            if (selected == page.id) {
                                                                Icon(
                                                                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_check),
                                                                    contentDescription = stringResource(R.string.library_starter_selected),
                                                                )
                                                            } else {
                                                                PageMark(page.icon, page.kind, page.isFolder)
                                                            }
                                                        },
                                                        enabled = !creating,
                                                        onClick = {
                                                            selected = page.id
                                                            pagesMenu = false
                                                        },
                                                    )
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        },
                        actions = {
                            if (info != null) {
                                TextButton(onClick = ::create, enabled = canCreate) {
                                    Text(stringResource(R.string.library_starter_create))
                                }
                            }
                        },
                    )
                },
            ) { padding ->
                Box(Modifier.fillMaxSize().padding(padding)) {
                    val problem = failure
                    if (problem != null) {
                        Column(
                            modifier = Modifier.fillMaxSize().padding(24.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.Center,
                        ) {
                            Text(
                                text = stringResource(R.string.library_starter_preview_failed),
                                style = MaterialTheme.typography.titleLarge,
                                color = colors.ink,
                                textAlign = TextAlign.Center,
                            )
                            Text(
                                text = problem,
                                style = MaterialTheme.typography.bodyMedium,
                                color = colors.secondary,
                                textAlign = TextAlign.Center,
                                modifier = Modifier.padding(top = 8.dp),
                            )
                            Button(
                                onClick = { retry++ },
                                modifier = Modifier.padding(top = 16.dp),
                            ) {
                                Text(stringResource(R.string.library_starter_reload_preview))
                            }
                        }
                    } else if (info == null) {
                        Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            DelayedActivityMark(
                                kind = ActivityKind.Waiting,
                                label = stringResource(R.string.library_starter_preparing, displayName),
                            )
                        }
                    } else {
                        val stale = renderedId != selected
                        Box(Modifier.fillMaxSize()) {
                            val blocked = stale || creating
                            Box(
                                modifier = Modifier
                                    .fillMaxSize()
                                    .then(if (stale) Modifier.clearAndSetSemantics {} else Modifier)
                                    .pointerInput(blocked) {
                                        if (blocked) {
                                            awaitPointerEventScope {
                                                while (true) {
                                                    val event = awaitPointerEvent(PointerEventPass.Initial)
                                                    event.changes.forEach { it.consume() }
                                                }
                                            }
                                        }
                                    },
                            ) {
                                StarterCanvas(
                                    mirrorJson = info.mirror,
                                    loads = info.loads,
                                    selected = selected,
                                    onSelect = { id ->
                                        if (!creating && info.loads.containsKey(id)) selected = id
                                    },
                                    onRendered = { id ->
                                        if (id == selected && info.loads.containsKey(id)) renderedId = id
                                    },
                                    onFailure = { failure = it },
                                )
                            }
                            if (stale) {
                                Box(
                                    modifier = Modifier.fillMaxSize().background(colors.canvas),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    DelayedActivityMark(
                                        kind = ActivityKind.Waiting,
                                        label = stringResource(R.string.library_starter_opening_preview),
                                    )
                                }
                            }
                            if (creating) {
                                Box(
                                    modifier = Modifier.fillMaxSize().background(colors.canvas),
                                    contentAlignment = Alignment.Center,
                                ) {
                                    Surface(
                                        shape = RoundedCornerShape(16.dp),
                                        color = colors.elevated,
                                        tonalElevation = 3.dp,
                                    ) {
                                        Row(
                                            modifier = Modifier.padding(horizontal = 20.dp, vertical = 14.dp),
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                                        ) {
                                            DelayedActivityMark(
                                                kind = ActivityKind.Transfer,
                                                label = stringResource(R.string.library_starter_creating, displayName),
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

        val createError = creationFailure
        if (createError != null) {
            AlertDialog(
                onDismissRequest = { creationFailure = null },
                title = { Text(stringResource(R.string.library_starter_create_failed)) },
                text = { Text(createError) },
                confirmButton = {
                    TextButton(onClick = { creationFailure = null }) {
                        Text(stringResource(R.string.library_ok))
                    }
                },
            )
        }
    }
}
