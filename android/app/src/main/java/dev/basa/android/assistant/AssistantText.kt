package dev.basa.android.assistant

import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle

/**
 * A model's answer as it is shown: headings, lists, emphasis and code. Links become inert text with their
 * address written out, because pages the model read may have told it where to point.
 */
internal fun assistantText(source: String): AnnotatedString = buildAnnotatedString {
    var inCode = false
    var first = true
    for (line in source.split('\n')) {
        val content = line.trimStart()
        if (content.startsWith("```")) {
            inCode = !inCode
            continue
        }
        if (!first) append('\n')
        first = false
        if (inCode) {
            withStyle(SpanStyle(fontFamily = FontFamily.Monospace)) { append(line) }
            continue
        }
        val indentLength = line.length - content.length
        val marks = content.takeWhile { it == '#' }.length
        if (marks in 1..6 && content.getOrNull(marks) == ' ') {
            withStyle(SpanStyle(fontWeight = FontWeight.SemiBold)) {
                appendInline(content.substring(marks + 1), 0)
            }
        } else if (content.startsWith("- ") || content.startsWith("* ")) {
            append(line.substring(0, indentLength))
            append("•  ")
            appendInline(content.substring(2), 0)
        } else {
            appendInline(line, 0)
        }
    }
}

private const val DEPTH_LIMIT = 8

private fun AnnotatedString.Builder.appendInline(text: String, depth: Int) {
    if (depth > DEPTH_LIMIT) {
        append(text)
        return
    }
    var i = 0
    val length = text.length
    while (i < length) {
        val c = text[i]
        when {
            c == '\\' && i + 1 < length && text[i + 1] in "\\`*_{}[]()#+-.!<>" -> {
                append(text[i + 1])
                i += 2
            }
            c == '`' -> {
                var ticks = 0
                while (i + ticks < length && text[i + ticks] == '`') ticks++
                val close = findTicks(text, i + ticks, ticks)
                if (close >= 0) {
                    var body = text.substring(i + ticks, close)
                    if (body.length >= 2 && body.startsWith(" ") && body.endsWith(" ") && body.isNotBlank()) {
                        body = body.substring(1, body.length - 1)
                    }
                    withStyle(SpanStyle(fontFamily = FontFamily.Monospace)) { append(body) }
                    i = close + ticks
                } else {
                    append(text, i, i + ticks)
                    i += ticks
                }
            }
            c == '*' || c == '_' -> {
                val pair = i + 1 < length && text[i + 1] == c
                val delimiter = if (pair) "$c$c" else c.toString()
                val start = i + delimiter.length
                val close = if (c == '*' || isWordBoundaryBefore(text, i)) {
                    findEmphasisClose(text, start, delimiter, c == '_')
                } else -1
                if (close > start) {
                    val style = if (pair) {
                        SpanStyle(fontWeight = FontWeight.Bold)
                    } else {
                        SpanStyle(fontStyle = FontStyle.Italic)
                    }
                    withStyle(style) { appendInline(text.substring(start, close), depth + 1) }
                    i = close + delimiter.length
                } else {
                    append(c)
                    i++
                }
            }
            c == '[' -> {
                val closeBracket = findUnescaped(text, ']', i + 1)
                if (closeBracket > i && closeBracket + 1 < length && text[closeBracket + 1] == '(') {
                    val closeParen = findLinkEnd(text, closeBracket + 2)
                    if (closeParen > closeBracket + 2) {
                        val label = text.substring(i + 1, closeBracket)
                        val target = linkTarget(text.substring(closeBracket + 2, closeParen))
                        if (label.isNotEmpty() && target.isNotEmpty()) {
                            val shown = buildAnnotatedString { appendInline(label, depth + 1) }
                            append(shown)
                            if (shown.text != target) {
                                append(" (")
                                append(target)
                                append(")")
                            }
                            i = closeParen + 1
                        } else {
                            append(c)
                            i++
                        }
                    } else {
                        append(c)
                        i++
                    }
                } else {
                    append(c)
                    i++
                }
            }
            c == '<' -> {
                val close = findAutolinkEnd(text, i + 1)
                if (close > i) {
                    val inner = text.substring(i + 1, close)
                    if (inner.startsWith("http://") || inner.startsWith("https://") || inner.startsWith("mailto:")) {
                        append(inner)
                        i = close + 1
                    } else {
                        append(c)
                        i++
                    }
                } else {
                    append(c)
                    i++
                }
            }
            else -> {
                append(c)
                i++
            }
        }
    }
}

private fun findTicks(text: String, from: Int, count: Int): Int {
    var i = from
    val n = text.length
    while (i < n) {
        if (text[i] == '`') {
            var run = 0
            while (i + run < n && text[i + run] == '`') run++
            if (run == count) return i
            i += run
        } else {
            i++
        }
    }
    return -1
}

private fun isWordBoundaryBefore(text: String, index: Int): Boolean =
    index == 0 || !text[index - 1].isLetterOrDigit()

private fun isWordBoundaryAfter(text: String, index: Int): Boolean =
    index >= text.length || !text[index].isLetterOrDigit()

private fun findEmphasisClose(text: String, from: Int, delimiter: String, underscore: Boolean): Int {
    val n = text.length
    if (from >= n || text[from].isWhitespace()) return -1
    var i = from
    while (i < n) {
        if (text[i] == '\\') {
            i += 2
            continue
        }
        if (text[i] == '`') {
            var ticks = 0
            while (i + ticks < n && text[i + ticks] == '`') ticks++
            val close = findTicks(text, i + ticks, ticks)
            i = if (close >= 0) close + ticks else i + ticks
            continue
        }
        if (text.startsWith(delimiter, i) && i > from && !text[i - 1].isWhitespace()) {
            if (!underscore || isWordBoundaryAfter(text, i + delimiter.length)) return i
        }
        i++
    }
    return -1
}

private fun findUnescaped(text: String, target: Char, from: Int): Int {
    var i = from
    val n = text.length
    var depth = 0
    while (i < n) {
        val c = text[i]
        if (c == '\\') {
            i += 2
            continue
        }
        if (c == '`') {
            var ticks = 0
            while (i + ticks < n && text[i + ticks] == '`') ticks++
            val close = findTicks(text, i + ticks, ticks)
            i = if (close >= 0) close + ticks else i + ticks
            continue
        }
        if (c == '[') depth++
        if (c == target) {
            if (depth == 0) return i
            depth--
        }
        i++
    }
    return -1
}

private fun findLinkEnd(text: String, from: Int): Int {
    val n = text.length
    var depth = 0
    var i = from
    while (i < n) {
        val c = text[i]
        if (c == '\\') {
            i += 2
            continue
        }
        if (c == '(') depth++
        if (c == ')') {
            if (depth == 0) return i
            depth--
        }
        if (c == '\n') return -1
        i++
    }
    return -1
}

private fun linkTarget(raw: String): String {
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) return ""
    if (trimmed.startsWith("<")) {
        val close = trimmed.indexOf('>')
        if (close > 1) return trimmed.substring(1, close).trim()
    }
    val space = trimmed.indexOfFirst { it.isWhitespace() }
    return if (space >= 0) trimmed.substring(0, space) else trimmed
}

private fun findAutolinkEnd(text: String, from: Int): Int {
    val n = text.length
    var i = from
    while (i < n) {
        val c = text[i]
        if (c == '>' && i > from) return i
        if (c.isWhitespace() || c == '<') return -1
        i++
    }
    return -1
}
