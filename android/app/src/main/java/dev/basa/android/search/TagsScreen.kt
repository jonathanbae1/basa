package dev.basa.android.search

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.LocalShellInsets
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.shell.underBars
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.feedback
import java.text.NumberFormat
import kotlinx.coroutines.CancellationException
import uniffi.basa_ffi.FfiPageKind
import uniffi.basa_ffi.FfiPageRef
import uniffi.basa_ffi.FfiTag

@Composable
fun TagsScreen(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val view = LocalView.current
    var tags by remember { mutableStateOf<List<FfiTag>?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var filter by rememberSaveable { mutableStateOf("") }
    val fallback = stringResource(R.string.home_tags_failed)

    LaunchedEffect(workspace.workspaceId, workspace.generation, attempt) {
        try {
            val values = workspace.perform { it.tags() }
            tags = values
            failure = null
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            workspace.report(e)
            failure = workspace.message(e).takeIf { it.isNotBlank() } ?: fallback
        }
    }

    val tagIcon = ImageVector.vectorResource(R.drawable.foundation_ic_tag)
    val filtering = tags?.isNotEmpty() == true
    val insets = LocalShellInsets.current
    Column(
        Modifier
            .fillMaxSize()
            .canvasBackground()
            // The filter stays put below the top bar; without it the list scrolls under the bar.
            .padding(top = if (filtering) insets.calculateTopPadding() else 0.dp),
    ) {
        if (filtering) {
            TagFilterField(value = filter, onValueChange = { filter = it })
        }
        Box(Modifier.fillMaxSize()) {
            val current = tags
            val currentFailure = failure
            when {
                current == null && currentFailure != null -> Box(Modifier.padding(insets)) {
                    FailureState(
                        message = currentFailure,
                        onRetry = {
                            failure = null
                            attempt++
                        },
                    )
                }
                current == null -> Box(Modifier.fillMaxSize().padding(insets), contentAlignment = Alignment.Center) {
                    DelayedActivityMark()
                }
                else -> {
                    val matches = remember(current, filter) {
                        if (filter.isEmpty()) {
                            current
                        } else {
                            current.filter { "#${it.name}".contains(filter, ignoreCase = true) }
                        }
                    }
                    LazyColumn(
                        modifier = Modifier.fillMaxSize(),
                        contentPadding = underBars(PaddingValues(top = Space.heading, bottom = Space.end), top = !filtering),
                    ) {
                        if (currentFailure != null) {
                            item {
                                StaleRow(message = currentFailure, onRetry = { attempt++ })
                            }
                        }
                        when {
                            current.isEmpty() -> item {
                                ArtworkUnavailableView(
                                    title = stringResource(R.string.home_tags_no_tags),
                                    symbol = tagIcon,
                                    description = stringResource(R.string.home_tags_no_tags_hint),
                                )
                            }
                            matches.isEmpty() -> item {
                                ArtworkUnavailableView(title = stringResource(R.string.home_tags_no_matches), symbol = tagIcon)
                            }
                            else -> itemsIndexed(matches, key = { _, item -> item.name }) { index, item ->
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .heightIn(min = 48.dp)
                                        .clickable {
                                            view.feedback(Feedback.Selection)
                                            navigator.go(Route.Tag(item.name))
                                        }
                                        .padding(horizontal = Space.screen, vertical = Space.row),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(Space.inline),
                                ) {
                                    Text(
                                        text = "#",
                                        style = MaterialTheme.typography.titleMedium,
                                        fontWeight = FontWeight.SemiBold,
                                        color = colors.accent,
                                        textAlign = TextAlign.Center,
                                        modifier = Modifier.width(24.dp).clearAndSetSemantics {},
                                    )
                                    Text(
                                        text = item.name,
                                        style = MaterialTheme.typography.bodyLarge,
                                        fontWeight = FontWeight.Medium,
                                        color = colors.ink,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.weight(1f),
                                    )
                                    Text(
                                        text = countText(item.count),
                                        style = MaterialTheme.typography.bodyMedium,
                                        color = colors.secondary,
                                    )
                                    ResultChevron()
                                }
                                if (index != matches.lastIndex) ResultDivider()
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
fun TagScreen(workspace: Workspace, navigator: Navigator, tag: String) {
    val view = LocalView.current
    var pages by remember { mutableStateOf<List<FfiPageRef>?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    val fallback = stringResource(R.string.home_tag_failed)

    LaunchedEffect(tag) {
        pages = null
        failure = null
    }

    LaunchedEffect(workspace.workspaceId, tag, workspace.generation, attempt) {
        try {
            val values = workspace.perform { it.pagesWithTag(tag) }
            pages = values
            failure = null
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            workspace.report(e)
            failure = workspace.message(e).takeIf { it.isNotBlank() } ?: fallback
        }
    }

    val insets = LocalShellInsets.current
    val tagIcon = ImageVector.vectorResource(R.drawable.foundation_ic_tag)
    Box(Modifier.fillMaxSize().canvasBackground()) {
        val current = pages
        val currentFailure = failure
        when {
            current == null && currentFailure != null -> Box(Modifier.padding(insets)) {
                FailureState(
                    message = currentFailure,
                    onRetry = {
                        failure = null
                        attempt++
                    },
                )
            }
            current == null -> Box(Modifier.fillMaxSize().padding(insets), contentAlignment = Alignment.Center) {
                DelayedActivityMark()
            }
            else -> {
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = underBars(PaddingValues(top = Space.heading, bottom = Space.end)),
                ) {
                    if (currentFailure != null) {
                        item {
                            StaleRow(message = currentFailure, onRetry = { attempt++ })
                        }
                    }
                    if (current.isEmpty()) {
                        item {
                            ArtworkUnavailableView(title = stringResource(R.string.home_tags_empty), symbol = tagIcon)
                        }
                    } else {
                        itemsIndexed(current, key = { _, page -> page.id }) { index, page ->
                            val node = workspace.page(page.id)
                            SearchResult(
                                title = page.title,
                                icon = page.icon,
                                kind = node?.kind ?: FfiPageKind.PAGE,
                                isFolder = node?.isFolder == true,
                                path = page.path,
                                snippet = null,
                                onClick = {
                                    view.feedback(Feedback.Selection)
                                    navigator.open(page.id)
                                },
                            )
                            if (index != current.lastIndex) ResultDivider()
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun TagFilterField(value: String, onValueChange: (String) -> Unit) {
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    // The field lies in the screen's own content, so its glass must not sample the screen.
    CompositionLocalProvider(LocalGlassBackdrop provides null) {
        GlassSearchField(
            value = value,
            onValueChange = onValueChange,
            placeholder = stringResource(R.string.home_tags_filter_placeholder),
            modifier = Modifier.padding(start = Space.screen, end = Space.screen, top = Space.heading),
            clearLabel = stringResource(R.string.home_tags_clear_filter),
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                imeAction = ImeAction.Done,
            ),
            keyboardActions = KeyboardActions(onDone = {
                focusManager.clearFocus()
                keyboard?.hide()
            }),
        )
    }
}

@Composable
private fun countText(count: UInt): String {
    val locale = LocalConfiguration.current.locales[0]
    return remember(count, locale) { NumberFormat.getIntegerInstance(locale).format(count.toLong()) }
}
