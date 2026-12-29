package dev.basa.android.library

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.basa.android.R
import dev.basa.android.app.Workspace
import dev.basa.android.ui.ActivityKind
import dev.basa.android.ui.DelayedActivityMark
import dev.basa.android.ui.GlassButton
import dev.basa.android.ui.LocalBasaColors
import dev.basa.android.ui.Space
import dev.basa.android.ui.canvasBackground
import java.text.DateFormat
import java.util.Date
import java.util.Locale
import kotlinx.coroutines.CancellationException
import uniffi.basa_ffi.FfiDiffKind
import uniffi.basa_ffi.FfiPageDiff
import uniffi.basa_ffi.FfiRange

internal fun libraryDate(ms: ULong): String {
    val format = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.SHORT)
    return format.format(Date(ms.toLong()))
}

@Composable
fun RevisionDiff(
    diff: FfiPageDiff,
    snapshot: Boolean = false,
    heading: String? = null,
    detail: String? = null,
) {
    val colors = LocalBasaColors.current
    SelectionContainer {
        LazyColumn(
            modifier = Modifier.fillMaxSize().canvasBackground(),
            contentPadding = PaddingValues(top = Space.group, bottom = Space.end),
        ) {
            if (heading != null) {
                item(key = "heading") {
                    Text(
                        text = heading,
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = Space.screen)
                            .semantics { heading() },
                        style = MaterialTheme.typography.titleLarge,
                        fontWeight = FontWeight.Bold,
                        color = colors.ink,
                    )
                }
            }
            if (detail != null) {
                item(key = "detail") {
                    Text(
                        text = detail,
                        modifier = Modifier.fillMaxWidth().padding(start = Space.screen, end = Space.screen, top = Space.line),
                        style = MaterialTheme.typography.bodyMedium,
                        color = colors.secondary,
                    )
                }
            }
            if (diff.identical) {
                item(key = "identical") {
                    Column(
                        modifier = Modifier.fillMaxWidth().padding(horizontal = Space.screen, vertical = Space.section),
                        horizontalAlignment = Alignment.CenterHorizontally,
                        verticalArrangement = Arrangement.spacedBy(Space.group),
                    ) {
                        Icon(
                            imageVector = ImageVector.vectorResource(R.drawable.foundation_ic_doc),
                            contentDescription = null,
                            tint = colors.muted,
                            modifier = Modifier.size(32.dp),
                        )
                        Text(
                            text = stringResource(
                                if (snapshot) R.string.diff_empty_version else R.string.diff_no_differences,
                            ),
                            style = MaterialTheme.typography.titleMedium,
                            color = colors.ink,
                            textAlign = TextAlign.Center,
                        )
                    }
                }
            }
            diff.frontmatter.forEachIndexed { index, property ->
                item(key = "fm-$index") {
                    Column(Modifier.fillMaxWidth()) {
                        Text(
                            text = property.key,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = Space.screen, vertical = Space.heading)
                                .semantics { heading() },
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = colors.ink,
                        )
                        property.old?.let { line ->
                            DiffLineRow(line, FfiDiffKind.REMOVED, emptyList(), snapshot)
                        }
                        property.new?.let { line ->
                            DiffLineRow(line, FfiDiffKind.ADDED, emptyList(), snapshot)
                        }
                    }
                }
            }
            diff.hunks.forEachIndexed { hunkIndex, hunk ->
                val labelled = !snapshot && (
                    diff.hunks.size > 1 || hunk.oldStart > 1u || hunk.oldStart != hunk.newStart
                    )
                if (labelled) {
                    item(key = "hunk-$hunkIndex") {
                        val label = if (hunk.oldStart == hunk.newStart) {
                            stringResource(R.string.diff_line, hunk.oldStart.toInt())
                        } else {
                            stringResource(R.string.diff_line_range, hunk.oldStart.toInt(), hunk.newStart.toInt())
                        }
                        Text(
                            text = label,
                            modifier = Modifier.fillMaxWidth().padding(horizontal = Space.screen, vertical = Space.heading),
                            style = MaterialTheme.typography.labelMedium,
                            fontFamily = FontFamily.Monospace,
                            color = colors.secondary,
                        )
                    }
                }
                hunk.lines.forEachIndexed { lineIndex, line ->
                    item(key = "hunk-$hunkIndex-$lineIndex") {
                        DiffLineRow(line.text, line.kind, line.changed, snapshot)
                    }
                }
            }
        }
    }
}

@Composable
fun LoadRevisionDiff(
    workspace: Workspace,
    pageId: String,
    from: String?,
    to: String?,
    snapshot: Boolean = false,
    heading: String? = null,
    detail: String? = null,
    onLoaded: (Boolean) -> Unit,
) {
    val colors = LocalBasaColors.current
    var diff by remember { mutableStateOf<FfiPageDiff?>(null) }
    var failure by remember { mutableStateOf<String?>(null) }
    var retry by remember { mutableIntStateOf(0) }
    val loadedCallback by rememberUpdatedState(onLoaded)
    val generation = workspace.generation
    LaunchedEffect(pageId, from, to, snapshot, generation, retry) {
        loadedCallback(false)
        diff = null
        failure = null
        try {
            val value = workspace.perform { it.pageDiff(pageId, from, to) }
            diff = value
            loadedCallback(true)
        } catch (error: CancellationException) {
            throw error
        } catch (error: Throwable) {
            failure = workspace.message(error)
        }
    }
    val value = diff
    if (value != null) {
        RevisionDiff(value, snapshot = snapshot, heading = heading, detail = detail)
        return
    }
    val message = failure
    if (message != null) {
        Column(
            modifier = Modifier.fillMaxSize().canvasBackground().padding(Space.screen),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Space.group, Alignment.CenterVertically),
        ) {
            Text(
                text = stringResource(R.string.diff_unavailable),
                style = MaterialTheme.typography.titleLarge,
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
                GlassButton(stringResource(R.string.diff_reload), prominent = true) { retry++ }
            }
        }
    } else {
        Box(
            modifier = Modifier.fillMaxSize().canvasBackground(),
            contentAlignment = Alignment.Center,
        ) {
            DelayedActivityMark(ActivityKind.Waiting, stringResource(R.string.diff_loading))
        }
    }
}

@Composable
private fun DiffLineRow(text: String, kind: FfiDiffKind, changed: List<FfiRange>, snapshot: Boolean) {
    val colors = LocalBasaColors.current
    val edited = !snapshot && kind != FfiDiffKind.CONTEXT
    val tint = when (kind) {
        FfiDiffKind.ADDED -> colors.sage
        FfiDiffKind.REMOVED -> colors.danger
        FfiDiffKind.CONTEXT -> colors.line
    }
    val whitespace = edited && isWhitespaceOnly(text)
    val row = Modifier
        .fillMaxWidth()
        .then(if (edited) Modifier.background(tint.copy(alpha = 0.09f)) else Modifier)
        .then(
            if (edited) {
                Modifier.drawBehind {
                    drawRect(color = tint, topLeft = Offset.Zero, size = Size(4.dp.toPx(), size.height))
                }
            } else {
                Modifier
            },
        )
        .padding(horizontal = Space.screen, vertical = Space.line)
        .semantics(mergeDescendants = true) {}
    Row(modifier = row) {
        if (!snapshot) {
            val marker = when (kind) {
                FfiDiffKind.CONTEXT -> " "
                FfiDiffKind.ADDED -> "+"
                FfiDiffKind.REMOVED -> "−"
            }
            val spoken = when (kind) {
                FfiDiffKind.CONTEXT -> null
                FfiDiffKind.ADDED -> stringResource(R.string.diff_added_a11y)
                FfiDiffKind.REMOVED -> stringResource(R.string.diff_removed_a11y)
            }
            val markerModifier = Modifier.width(16.dp).then(
                if (spoken != null) {
                    Modifier.semantics { contentDescription = spoken }
                } else {
                    Modifier.clearAndSetSemantics {}
                },
            )
            Text(
                text = marker,
                modifier = markerModifier,
                fontFamily = FontFamily.Monospace,
                fontWeight = FontWeight.Bold,
                color = if (edited) tint else colors.secondary,
            )
        }
        val body = Modifier.weight(1f)
        when {
            whitespace -> Text(
                text = whitespaceDescription(text),
                modifier = body,
                style = MaterialTheme.typography.bodySmall,
                fontStyle = FontStyle.Italic,
                color = colors.secondary,
            )
            edited && changed.isNotEmpty() -> Text(
                text = highlighted(text, changed, tint),
                modifier = body,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.ink,
            )
            else -> Text(
                text = text,
                modifier = body,
                style = MaterialTheme.typography.bodyMedium,
                color = colors.ink,
            )
        }
    }
}

private fun highlighted(text: String, changed: List<FfiRange>, tint: Color): AnnotatedString =
    buildAnnotatedString {
        append(text)
        val style = SpanStyle(
            background = tint.copy(alpha = 0.24f),
            fontWeight = FontWeight.Medium,
        )
        for (range in changed) {
            val start = range.start.toInt().coerceIn(0, text.length)
            val end = range.end.toInt().coerceIn(start, text.length)
            if (start < end) addStyle(style, start, end)
        }
    }

private sealed interface WhitespaceRun {
    val count: Int

    data class Spaces(override val count: Int) : WhitespaceRun
    data class Tabs(override val count: Int) : WhitespaceRun
    data class Breaks(override val count: Int) : WhitespaceRun
    data class Other(override val count: Int, val codePoint: Int) : WhitespaceRun
}

private fun isWhitespaceCodePoint(cp: Int): Boolean =
    Character.isWhitespace(cp) || Character.isSpaceChar(cp) || cp == 0x0085

private fun isWhitespaceOnly(text: String): Boolean {
    var i = 0
    while (i < text.length) {
        val cp = text.codePointAt(i)
        if (!isWhitespaceCodePoint(cp)) return false
        i += Character.charCount(cp)
    }
    return true
}

private fun whitespaceRuns(text: String): List<WhitespaceRun> {
    val runs = ArrayList<WhitespaceRun>()
    var i = 0
    while (i < text.length) {
        val cp = text.codePointAt(i)
        i += Character.charCount(cp)
        if (cp == '\r'.code && i < text.length && text[i] == '\n') i++
        when {
            cp == ' '.code -> {
                val last = runs.lastOrNull()
                if (last is WhitespaceRun.Spaces) runs[runs.size - 1] = WhitespaceRun.Spaces(last.count + 1)
                else runs.add(WhitespaceRun.Spaces(1))
            }
            cp == '\t'.code -> {
                val last = runs.lastOrNull()
                if (last is WhitespaceRun.Tabs) runs[runs.size - 1] = WhitespaceRun.Tabs(last.count + 1)
                else runs.add(WhitespaceRun.Tabs(1))
            }
            cp == '\n'.code || cp == '\r'.code -> {
                val last = runs.lastOrNull()
                if (last is WhitespaceRun.Breaks) runs[runs.size - 1] = WhitespaceRun.Breaks(last.count + 1)
                else runs.add(WhitespaceRun.Breaks(1))
            }
            else -> {
                val last = runs.lastOrNull()
                if (last is WhitespaceRun.Other && last.codePoint == cp) {
                    runs[runs.size - 1] = WhitespaceRun.Other(last.count + 1, cp)
                } else {
                    runs.add(WhitespaceRun.Other(1, cp))
                }
            }
        }
    }
    return runs
}

@Composable
private fun whitespaceDescription(text: String): String {
    if (text.isEmpty()) return stringResource(R.string.diff_blank_line)
    val parts = ArrayList<String>()
    for (run in whitespaceRuns(text)) {
        val part = when (run) {
            is WhitespaceRun.Spaces -> pluralStringResource(R.plurals.diff_spaces, run.count, run.count)
            is WhitespaceRun.Tabs -> pluralStringResource(R.plurals.diff_tabs, run.count, run.count)
            is WhitespaceRun.Breaks -> pluralStringResource(R.plurals.diff_line_breaks, run.count, run.count)
            is WhitespaceRun.Other -> stringResource(
                R.string.diff_run,
                run.count,
                String.format(Locale.ROOT, "U+%04X", run.codePoint),
            )
        }
        parts.add(part)
    }
    return parts.joinToString(", ")
}
