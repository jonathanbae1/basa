package dev.basa.android.search

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.Route
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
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

    Column(Modifier.fillMaxSize().canvasBackground()) {
        val current = tags
        if (current != null && current.isNotEmpty()) {
            TagFilterField(
                value = filter,
                onValueChange = { filter = it },
                onClear = { filter = "" },
            )
        }
        Box(Modifier.fillMaxSize()) {
            val currentFailure = failure
            when {
                current == null && currentFailure != null -> FailureState(
                    message = currentFailure,
                    onRetry = {
                        failure = null
                        attempt++
                    },
                )
                current == null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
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
                        contentPadding = PaddingValues(bottom = 24.dp),
                    ) {
                        if (currentFailure != null) {
                            item {
                                StaleRow(message = currentFailure, onRetry = { attempt++ })
                            }
                        }
                        when {
                            current.isEmpty() -> item {
                                SearchMessage(stringResource(R.string.home_tags_no_tags))
                            }
                            matches.isEmpty() -> item {
                                SearchMessage(stringResource(R.string.home_tags_no_matches))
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
                                        .padding(horizontal = 16.dp, vertical = 12.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                ) {
                                    Text(
                                        text = "#",
                                        style = MaterialTheme.typography.titleMedium,
                                        fontWeight = FontWeight.SemiBold,
                                        color = colors.accent,
                                        modifier = Modifier.width(24.dp).clearAndSetSemantics {},
                                    )
                                    Spacer(Modifier.width(12.dp))
                                    Text(
                                        text = item.name,
                                        style = MaterialTheme.typography.bodyLarge,
                                        fontWeight = FontWeight.Medium,
                                        color = colors.ink,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.weight(1f),
                                    )
                                    Spacer(Modifier.width(8.dp))
                                    Text(
                                        text = countText(item.count),
                                        style = MaterialTheme.typography.bodyMedium,
                                        color = colors.secondary,
                                    )
                                }
                                if (index != matches.lastIndex) {
                                    HorizontalDivider(
                                        modifier = Modifier.padding(start = 52.dp),
                                        color = colors.line,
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

@Composable
fun TagScreen(workspace: Workspace, navigator: Navigator, tag: String) {
    val colors = LocalBasaColors.current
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

    Box(Modifier.fillMaxSize().canvasBackground()) {
        val current = pages
        val currentFailure = failure
        when {
            current == null && currentFailure != null -> FailureState(
                message = currentFailure,
                onRetry = {
                    failure = null
                    attempt++
                },
            )
            current == null -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                DelayedActivityMark()
            }
            else -> {
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(bottom = 24.dp),
                ) {
                    if (currentFailure != null) {
                        item {
                            StaleRow(message = currentFailure, onRetry = { attempt++ })
                        }
                    }
                    if (current.isEmpty()) {
                        item {
                            SearchMessage(stringResource(R.string.home_tags_empty))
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
                            if (index != current.lastIndex) {
                                HorizontalDivider(
                                    modifier = Modifier.padding(start = 52.dp),
                                    color = colors.line,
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
private fun TagFilterField(
    value: String,
    onValueChange: (String) -> Unit,
    onClear: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    OutlinedTextField(
        value = value,
        onValueChange = onValueChange,
        placeholder = {
            Text(
                text = stringResource(R.string.home_tags_filter_placeholder),
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        },
        singleLine = true,
        keyboardOptions = KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
            imeAction = ImeAction.Done,
        ),
        keyboardActions = KeyboardActions(onDone = {
            focusManager.clearFocus()
            keyboard?.hide()
        }),
        leadingIcon = {
            Icon(
                imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_search),
                contentDescription = null,
                tint = colors.secondary,
            )
        },
        trailingIcon = if (value.isNotEmpty()) {
            {
                IconButton(onClick = onClear, modifier = Modifier.size(48.dp)) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                        contentDescription = stringResource(R.string.home_tags_clear_filter),
                        tint = colors.secondary,
                    )
                }
            }
        } else {
            null
        },
        modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
    )
}

@Composable
private fun countText(count: UInt): String {
    val locale = LocalConfiguration.current.locales[0]
    return remember(count, locale) { NumberFormat.getIntegerInstance(locale).format(count.toLong()) }
}
