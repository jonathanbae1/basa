package dev.basa.android.library

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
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
import androidx.compose.ui.semantics.Role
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
import dev.basa.android.editor.StarterCanvas
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.GlassIconButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.Space
import dev.basa.android.ui.surfaceCard
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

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

    // Not a BasaSheet: its drag to dismiss would take the preview's vertical scrolling.
    Dialog(
        onDismissRequest = { if (!creating) onDismiss() },
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            dismissOnClickOutside = false,
            dismissOnBackPress = !creating,
            decorFitsSystemWindows = false,
        ),
    ) {
        CompositionLocalProvider(LocalGlassBackdrop provides null) {
            Surface(
                modifier = Modifier.fillMaxSize().statusBarsPadding().padding(top = Space.heading),
                shape = RoundedCornerShape(topStart = 32.dp, topEnd = 32.dp),
                color = colors.canvas,
                contentColor = colors.ink,
            ) {
                Column {
                    Box(
                        Modifier.fillMaxWidth()
                            .padding(start = Space.screen - 2.dp, end = Space.screen, top = Space.group, bottom = Space.group),
                    ) {
                        Row(Modifier.align(Alignment.CenterStart)) {
                            GlassIconButton(
                                icon = R.drawable.foundation_ic_close,
                                label = stringResource(R.string.library_close),
                                enabled = !creating,
                            ) { if (!creating) onDismiss() }
                            if (info != null && selected != info.root && failure == null) {
                                GlassIconButton(
                                    icon = R.drawable.foundation_ic_back,
                                    label = stringResource(R.string.library_starter_back_to_start),
                                    enabled = !creating,
                                ) { if (!creating) selected = info.root }
                            }
                        }
                        val includedPages = stringResource(R.string.library_starter_included_pages)
                        // Room for the two buttons at the start, the same at the end.
                        Box(Modifier.align(Alignment.Center).padding(horizontal = 48.dp * 2)) {
                            Column(
                                modifier = Modifier
                                    .heightIn(min = 48.dp)
                                    .clickable(
                                        enabled = info != null && failure == null && !creating,
                                        role = Role.Button,
                                        onClickLabel = includedPages,
                                    ) { pagesMenu = true },
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.Center,
                            ) {
                                Text(
                                    text = displayName,
                                    style = MaterialTheme.typography.titleMedium,
                                    fontWeight = FontWeight.SemiBold,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.semantics { heading() },
                                )
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(Space.line),
                                ) {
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
                                        style = MaterialTheme.typography.bodySmall,
                                        color = colors.secondary,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.weight(1f, fill = false),
                                    )
                                    if (info != null && failure == null) {
                                        Icon(
                                            imageVector = ImageVector.vectorResource(R.drawable.library_ic_expand_more),
                                            contentDescription = includedPages,
                                            tint = colors.secondary,
                                            modifier = Modifier.size(16.dp),
                                        )
                                    }
                                }
                            }
                            if (info != null) {
                                BasaDropdownMenu(expanded = pagesMenu, onDismissRequest = { pagesMenu = false }) {
                                    Text(
                                        text = includedPages,
                                        style = MaterialTheme.typography.labelMedium,
                                        color = colors.secondary,
                                        modifier = Modifier.padding(horizontal = Space.inline, vertical = Space.heading),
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
                                                        modifier = Modifier.size(20.dp),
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
                        if (info != null) {
                            GlassButton(
                                text = stringResource(R.string.library_starter_create),
                                modifier = Modifier.align(Alignment.CenterEnd),
                                prominent = true,
                                enabled = canCreate,
                                onClick = ::create,
                            )
                        }
                    }
                    Box(Modifier.fillMaxWidth().weight(1f).navigationBarsPadding()) {
                        val problem = failure
                        if (problem != null) {
                            Column(
                                modifier = Modifier.fillMaxSize().padding(Space.screen),
                                horizontalAlignment = Alignment.CenterHorizontally,
                                verticalArrangement = Arrangement.spacedBy(Space.group, Alignment.CenterVertically),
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
                                )
                                GlassButton(stringResource(R.string.library_starter_reload_preview), prominent = true) { retry++ }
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
                                        Box(Modifier.surfaceCard().padding(Space.card)) {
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
