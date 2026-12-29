package dev.basa.android.search

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.home.PageTree
import dev.basa.android.home.TextLink
import dev.basa.android.library.PageMenu
import dev.basa.android.shell.LocalShellInsets
import dev.basa.android.shell.Navigator
import dev.basa.android.shell.underBars
import dev.basa.android.ui.ArtworkUnavailableView
import dev.basa.android.ui.BasaDropdownMenu
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.FailureState
import dev.basa.android.ui.Feedback
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.GlassSearchField
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.LocalGlassBackdrop
import dev.basa.android.ui.PageMark
import dev.basa.android.ui.Space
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

    val insets = LocalShellInsets.current
    Column(Modifier.fillMaxSize().canvasBackground().padding(top = insets.calculateTopPadding())) {
        Row(
            modifier = Modifier.fillMaxWidth().padding(start = Space.screen, end = Space.screen, top = Space.heading),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(Space.inline),
        ) {
            // The field lies in the screen's own content, so its glass must not sample the screen.
            CompositionLocalProvider(LocalGlassBackdrop provides null) {
                GlassSearchField(
                    value = query,
                    onValueChange = {
                        navigator.searchQuery = it
                        // Clearing keeps the person typing.
                        if (it.isEmpty()) focusRequester.requestFocus()
                    },
                    placeholder = stringResource(R.string.home_search_placeholder),
                    modifier = Modifier.weight(1f),
                    fieldModifier = Modifier
                        .focusRequester(focusRequester)
                        .onFocusChanged { focused = it.isFocused },
                    clearLabel = stringResource(R.string.home_search_clear),
                    keyboardOptions = KeyboardOptions(
                        capitalization = KeyboardCapitalization.None,
                        autoCorrectEnabled = false,
                        imeAction = ImeAction.Search,
                    ),
                    keyboardActions = KeyboardActions(onSearch = { dismissKeyboard() }),
                )
                if (focused) {
                    GlassButton(
                        text = stringResource(R.string.home_search_done),
                        minHeight = 48.dp,
                        onClick = { dismissKeyboard() },
                    )
                }
            }
        }
        if (folder != null) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = 48.dp)
                    .clickable(onClickLabel = stringResource(R.string.home_search_only_in_hint)) {
                        workspace.focus(null)
                    }
                    .padding(horizontal = Space.screen),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(Space.inline),
            ) {
                Box(Modifier.size(24.dp), contentAlignment = Alignment.Center) {
                    Icon(
                        imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_close),
                        contentDescription = null,
                        tint = colors.accent,
                        modifier = Modifier.size(20.dp),
                    )
                }
                Text(
                    text = stringResource(R.string.home_search_only_in, folder.title),
                    style = MaterialTheme.typography.labelLarge,
                    color = colors.accent,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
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
                    Box(Modifier.padding(bottom = insets.calculateBottomPadding())) {
                        ArtworkUnavailableView(
                            title = stringResource(R.string.home_search_empty_title),
                            symbol = searchIcon,
                            description = stringResource(R.string.home_search_empty_description),
                        )
                    }
                } else {
                    LazyColumn(
                        state = listState,
                        modifier = Modifier.fillMaxSize(),
                        contentPadding = underBars(PaddingValues(bottom = Space.end), top = false),
                    ) {
                        item {
                            Text(
                                text = stringResource(R.string.home_search_recent_heading),
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.SemiBold,
                                color = colors.ink,
                                modifier = Modifier
                                    .padding(start = Space.screen, end = Space.screen, top = Space.section, bottom = Space.heading)
                                    .semantics { heading() },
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
                                    chevron = false,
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
                            if (index != recentPages.lastIndex) ResultDivider()
                        }
                    }
                }
            } else if (currentHits != null) {
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = underBars(PaddingValues(bottom = Space.end), top = false),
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
                                modifier = Modifier.padding(start = Space.screen, end = Space.screen, top = Space.group, bottom = Space.heading),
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
                            if (index != currentHits.lastIndex) ResultDivider()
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
                Box(Modifier.padding(bottom = insets.calculateBottomPadding())) {
                    FailureState(
                        message = currentFailure,
                        onRetry = { attempt++ },
                    )
                }
            } else {
                Box(
                    Modifier.fillMaxSize().padding(bottom = insets.calculateBottomPadding()),
                    contentAlignment = Alignment.Center,
                ) {
                    DelayedActivityMark()
                }
            }
        }
    }
}

/** A result's title starts after the 24 dp mark. */
private val ResultTextStart = Space.screen + 24.dp + Space.inline

@Composable
internal fun ResultDivider() {
    HorizontalDivider(
        modifier = Modifier.padding(start = ResultTextStart, end = Space.screen),
        thickness = 0.5.dp,
        color = LocalBasaColors.current.line,
    )
}

/** The mark of a row that leads somewhere, centred on the first line of its title. */
@Composable
internal fun ResultChevron() {
    Box(Modifier.size(width = 16.dp, height = 24.dp), contentAlignment = Alignment.Center) {
        Icon(
            imageVector = ImageVector.vectorResource(R.drawable.library_ic_chevron_right),
            contentDescription = null,
            tint = LocalBasaColors.current.muted,
            modifier = Modifier.size(16.dp),
        )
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
    chevron: Boolean = true,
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
            .padding(horizontal = Space.screen, vertical = Space.row),
        verticalAlignment = Alignment.Top,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        PageMark(icon = icon, kind = kind, isFolder = isFolder)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(Space.line)) {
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
                Text(
                    text = path.joinToString(" › "),
                    style = MaterialTheme.typography.bodySmall,
                    color = colors.muted,
                    maxLines = 1,
                    overflow = TextOverflow.StartEllipsis,
                )
            }
        }
        if (chevron) ResultChevron()
    }
}

@Composable
internal fun StaleRow(message: String, onRetry: () -> Unit, modifier: Modifier = Modifier) {
    val colors = LocalBasaColors.current
    Row(
        modifier = modifier.fillMaxWidth().padding(horizontal = Space.screen, vertical = Space.row),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(Space.inline),
    ) {
        Text(
            text = message,
            style = MaterialTheme.typography.bodySmall,
            color = colors.danger,
            modifier = Modifier.weight(1f),
        )
        TextLink(stringResource(R.string.home_retry), onClick = onRetry)
    }
}
