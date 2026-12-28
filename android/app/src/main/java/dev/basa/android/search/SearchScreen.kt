package dev.basa.android.search

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.home.PageTree
import dev.basa.android.library.PageMenu
import dev.basa.android.shell.Navigator
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.canvasBackground
import dev.basa.android.ui.feedback
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import uniffi.basa_ffi.FfiPageKind
import uniffi.basa_ffi.FfiSearchHit
import uniffi.basa_ffi.FfiSnippet

internal data class SearchPage(val hits: List<FfiSearchHit>, val more: Boolean)

/**
 * Searches with an optional folder scope applied before the page of results is cut.
 * The core only returns a ranked prefix, so a scoped search grows the prefix until
 * it has enough in-scope matches, the core runs out, or the whole tree was read.
 */
internal suspend fun searchPage(
    query: String,
    requested: Int,
    treeSize: Int,
    scopeIds: Set<String>?,
    search: suspend (String, UInt) -> List<FfiSearchHit>,
): SearchPage {
    if (requested <= 0) return SearchPage(emptyList(), false)
    if (scopeIds == null) {
        val all = search(query, (requested + 1).toUInt())
        return SearchPage(all.take(requested), all.size > requested)
    }
    val cap = maxOf(treeSize, 1)
    var fetch = maxOf(1000, requested * 10)
    if (fetch > cap) fetch = cap
    while (true) {
        val all = search(query, fetch.toUInt())
        val scoped = all.filter { it.pageId in scopeIds }
        if (all.size < fetch || fetch >= cap || scoped.size > requested) {
            return SearchPage(scoped.take(requested), scoped.size > requested)
        }
        val next = minOf(fetch * 2, cap)
        if (next <= fetch) {
            return SearchPage(scoped.take(requested), scoped.size > requested)
        }
        fetch = next
    }
}

@Composable
fun SearchScreen(workspace: Workspace, navigator: Navigator) {
    val colors = LocalBasaColors.current
    val view = LocalView.current
    val keyboard = LocalSoftwareKeyboardController.current
    val focusManager = LocalFocusManager.current
    val listState = rememberLazyListState()
    val query = navigator.searchQuery
    val term = query.trim()
    val folder = workspace.focusedFolder?.let { workspace.page(it) }
    val scopeKey = folder?.id
    var hits by remember { mutableStateOf<List<FfiSearchHit>?>(null) }
    var limit by rememberSaveable { mutableIntStateOf(40) }
    var more by remember { mutableStateOf(false) }
    var failure by remember { mutableStateOf<String?>(null) }
    var attempt by remember { mutableIntStateOf(0) }
    var focused by remember { mutableStateOf(false) }
    var menuPage by remember { mutableStateOf<String?>(null) }
    val focusRequester = remember { FocusRequester() }
    val fallback = stringResource(R.string.home_search_failed)
    val searchIcon = ImageVector.vectorResource(R.drawable.foundation_ic_search)
    val tree = remember(workspace.pages) { PageTree(workspace.pages) }
    val scopeIds = remember(tree, scopeKey) {
        val root = scopeKey
        if (root == null) {
            null
        } else {
            val ids = HashSet<String>()
            ids.add(root)
            tree.descendants(root).forEach { ids.add(it.id) }
            ids
        }
    }

    fun dismissKeyboard() {
        focusManager.clearFocus()
        keyboard?.hide()
        focused = false
    }

    LaunchedEffect(term, scopeKey) {
        hits = null
        limit = 40
        more = false
        failure = null
    }

    LaunchedEffect(term, workspace.generation, limit, scopeKey, attempt) {
        if (term.isEmpty()) {
            more = false
            return@LaunchedEffect
        }
        val count = limit
        failure = null
        try {
            if (hits == null) delay(120)
            val pages = workspace.pages
            val currentTree = PageTree(pages)
            val root = workspace.focusedFolder?.takeIf { workspace.page(it) != null }
            val inside = root?.let { id ->
                val ids = HashSet<String>()
                ids.add(id)
                currentTree.descendants(id).forEach { ids.add(it.id) }
                ids
            }
            val page = searchPage(
                query = term,
                requested = count,
                treeSize = pages.size,
                scopeIds = inside,
            ) { text, n -> workspace.perform { it.search(text, n) } }
            hits = page.hits
            more = page.more
        } catch (e: CancellationException) {
            throw e
        } catch (e: Throwable) {
            workspace.report(e)
            failure = workspace.message(e).takeIf { it.isNotBlank() } ?: fallback
        }
    }

    LaunchedEffect(listState.isScrollInProgress) {
        if (listState.isScrollInProgress) {
            focusManager.clearFocus()
            keyboard?.hide()
        }
    }

    Column(Modifier.fillMaxSize().canvasBackground()) {
        SearchField(
            value = query,
            onValueChange = { navigator.searchQuery = it },
            focused = focused,
            focusRequester = focusRequester,
            onFocusChanged = { focused = it },
            onClear = {
                navigator.searchQuery = ""
                focusRequester.requestFocus()
            },
            onDone = { dismissKeyboard() },
        )
        if (folder != null) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp)
                    .heightIn(min = 48.dp)
                    .clickable(onClickLabel = stringResource(R.string.home_search_only_in_hint)) {
                        workspace.focus(null)
                    }
                    .padding(vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = stringResource(R.string.home_search_only_in, folder.title),
                    style = MaterialTheme.typography.labelLarge,
                    color = colors.accent,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Icon(
                    imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                    contentDescription = null,
                    tint = colors.accent,
                    modifier = Modifier.size(20.dp),
                )
            }
        }
        Box(Modifier.fillMaxSize()) {
            val currentHits = hits
            val currentFailure = failure
            if (term.isEmpty()) {
                val recentPages = remember(workspace.pages, workspace.recent, scopeIds) {
                    val inside = scopeIds
                    workspace.recent.mapNotNull { id -> workspace.page(id) }
                        .filter { inside == null || it.id in inside }
                }
                if (recentPages.isEmpty()) {
                    ArtworkUnavailableView(
                        title = stringResource(R.string.home_search_empty_title),
                        symbol = searchIcon,
                        description = stringResource(R.string.home_search_empty_description),
                    )
                } else {
                    LazyColumn(
                        state = listState,
                        modifier = Modifier.fillMaxSize(),
                        contentPadding = PaddingValues(bottom = 24.dp),
                    ) {
                        item {
                            Text(
                                text = stringResource(R.string.home_search_recent_heading),
                                style = MaterialTheme.typography.titleSmall,
                                color = colors.secondary,
                                modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
                            )
                        }
                        itemsIndexed(recentPages, key = { _, page -> page.id }) { index, page ->
                            Box {
                                SearchResult(
                                    title = page.title,
                                    icon = page.icon,
                                    kind = page.kind,
                                    isFolder = page.isFolder,
                                    path = tree.ancestors(page.id).map { it.title },
                                    snippet = null,
                                    onClick = {
                                        view.feedback(Feedback.Selection)
                                        dismissKeyboard()
                                        navigator.open(page.id)
                                    },
                                    onLongClick = { menuPage = page.id },
                                    longClickLabel = stringResource(R.string.foundation_accessibility_more),
                                )
                                BasaDropdownMenu(
                                    expanded = menuPage == page.id,
                                    onDismissRequest = { if (menuPage == page.id) menuPage = null },
                                ) {
                                    PageMenu(
                                        workspace = workspace,
                                        navigator = navigator,
                                        pageId = page.id,
                                        isOpen = menuPage == page.id,
                                        onDismiss = { if (menuPage == page.id) menuPage = null },
                                    )
                                }
                            }
                            if (index != recentPages.lastIndex) {
                                HorizontalDivider(
                                    modifier = Modifier.padding(start = 52.dp),
                                    color = colors.line,
                                )
                            }
                        }
                    }
                }
            } else if (currentHits != null) {
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(bottom = 24.dp),
                ) {
                    if (currentFailure != null) {
                        item {
                            StaleRow(message = currentFailure, onRetry = { attempt++ })
                        }
                    }
                    if (currentHits.isEmpty()) {
                        item {
                            ArtworkUnavailableView(
                                title = stringResource(R.string.home_search_no_matches),
                                symbol = searchIcon,
                            )
                        }
                    } else {
                        item {
                            val countText = when {
                                more -> stringResource(R.string.home_search_match_more, currentHits.size)
                                currentHits.size == 1 -> stringResource(R.string.home_search_match_one)
                                else -> stringResource(R.string.home_search_match_many, currentHits.size)
                            }
                            Text(
                                text = countText,
                                style = MaterialTheme.typography.labelLarge,
                                color = colors.secondary,
                                modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 4.dp),
                            )
                        }
                        itemsIndexed(currentHits, key = { _, hit -> hit.pageId }) { index, hit ->
                            val page = workspace.page(hit.pageId)
                            SearchResult(
                                title = hit.title,
                                icon = hit.icon,
                                kind = page?.kind ?: FfiPageKind.PAGE,
                                isFolder = page?.isFolder == true,
                                path = hit.path,
                                snippet = hit.snippet,
                                onClick = {
                                    view.feedback(Feedback.Selection)
                                    dismissKeyboard()
                                    navigator.open(hit.pageId)
                                },
                            )
                            if (index != currentHits.lastIndex) {
                                HorizontalDivider(
                                    modifier = Modifier.padding(start = 52.dp),
                                    color = colors.line,
                                )
                            }
                        }
                        if (more) {
                            item {
                                TextButton(
                                    onClick = {
                                        view.feedback(Feedback.Selection)
                                        more = false
                                        limit += 40
                                    },
                                    modifier = Modifier.fillMaxWidth().heightIn(min = 48.dp),
                                ) {
                                    Text(stringResource(R.string.home_search_more))
                                }
                            }
                        }
                    }
                }
            } else if (currentFailure != null) {
                FailureState(
                    message = currentFailure,
                    onRetry = { attempt++ },
                )
            } else {
                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    DelayedActivityMark()
                }
            }
        }
    }
}

@Composable
private fun SearchField(
    value: String,
    onValueChange: (String) -> Unit,
    focused: Boolean,
    focusRequester: FocusRequester,
    onFocusChanged: (Boolean) -> Unit,
    onClear: () -> Unit,
    onDone: () -> Unit,
) {
    val colors = LocalBasaColors.current
    val focusManager = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(start = 16.dp, end = 8.dp, top = 8.dp, bottom = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        OutlinedTextField(
            value = value,
            onValueChange = onValueChange,
            placeholder = {
                Text(
                    text = stringResource(R.string.home_search_placeholder),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            },
            singleLine = true,
            keyboardOptions = KeyboardOptions(
                capitalization = KeyboardCapitalization.None,
                autoCorrectEnabled = false,
                imeAction = ImeAction.Search,
            ),
            keyboardActions = KeyboardActions(onSearch = {
                focusManager.clearFocus()
                keyboard?.hide()
                onDone()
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
                            contentDescription = stringResource(R.string.home_search_clear),
                            tint = colors.secondary,
                        )
                    }
                }
            } else {
                null
            },
            modifier = Modifier
                .weight(1f)
                .focusRequester(focusRequester)
                .onFocusChanged { onFocusChanged(it.isFocused) },
        )
        if (focused) {
            TextButton(onClick = onDone, modifier = Modifier.heightIn(min = 48.dp)) {
                Text(stringResource(R.string.home_search_done))
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun SearchResult(
    title: String,
    icon: String?,
    kind: FfiPageKind,
    isFolder: Boolean,
    path: List<String>,
    snippet: FfiSnippet?,
    onClick: () -> Unit,
    onLongClick: (() -> Unit)? = null,
    longClickLabel: String? = null,
) {
    val colors = LocalBasaColors.current
    val clickModifier = if (onLongClick != null) {
        Modifier.combinedClickable(
            onClick = onClick,
            onLongClick = onLongClick,
            onLongClickLabel = longClickLabel,
        )
    } else {
        Modifier.clickable(onClick = onClick)
    }
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .heightIn(min = 48.dp)
            .then(clickModifier)
            .padding(horizontal = 16.dp, vertical = 12.dp),
        verticalAlignment = Alignment.Top,
    ) {
        Box(Modifier.padding(top = 1.dp)) {
            PageMark(icon = icon, kind = kind, isFolder = isFolder)
        }
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(
                text = title,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight.Medium,
                color = colors.ink,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
            val body = snippet
            if (body != null && (body.before + body.matched + body.after).trim() != title) {
                Spacer(Modifier.height(4.dp))
                Text(
                    text = buildAnnotatedString {
                        append(body.before)
                        withStyle(SpanStyle(fontWeight = FontWeight.Bold, color = colors.ink)) {
                            append(body.matched)
                        }
                        append(body.after)
                    },
                    style = MaterialTheme.typography.bodyMedium,
                    color = colors.secondary,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (path.isNotEmpty()) {
                Spacer(Modifier.height(4.dp))
                Text(
                    text = path.joinToString(" › "),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.muted,
                    maxLines = 1,
                    overflow = TextOverflow.StartEllipsis,
                )
            }
        }
    }
}

@Composable
internal fun SearchMessage(text: String, modifier: Modifier = Modifier) {
    val colors = LocalBasaColors.current
    Text(
        text = text,
        style = MaterialTheme.typography.bodyLarge,
        color = colors.secondary,
        textAlign = TextAlign.Center,
        modifier = modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 32.dp),
    )
}

@Composable
internal fun StaleRow(message: String, onRetry: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalBasaColors.current
    Row(
        modifier = modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = message,
            style = MaterialTheme.typography.bodySmall,
            color = colors.danger,
            modifier = Modifier.weight(1f),
        )
        TextButton(onClick = onRetry, modifier = Modifier.heightIn(min = 48.dp)) {
            Text(stringResource(R.string.home_retry))
        }
    }
}
