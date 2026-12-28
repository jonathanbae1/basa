package dev.basa.android.capture

import java.security.SecureRandom
import java.util.Base64

internal const val CAPTURE_ID_LENGTH = 16
internal const val CAPTURE_TITLE_GRAPHEMES = 64
internal const val CAPTURE_TITLE_BYTES = 160
internal const val CAPTURE_MAX_ATTACHMENT_BYTES = 100L * 1024L * 1024L
internal const val CAPTURE_MAX_PARTS = 200

private val captureIdPattern = Regex("^[A-Za-z0-9_-]{16}$")

internal fun validCaptureId(id: String): Boolean = captureIdPattern.matches(id)

/** Twelve secure random bytes, URL-safe Base64 without padding, as a page id. */
internal fun newCaptureId(random: SecureRandom = SecureRandom()): String {
    val bytes = ByteArray(12)
    random.nextBytes(bytes)
    return Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)
}

/**
 * The title seed for a capture: the first nonblank line, cut before it passes 64 grapheme
 * clusters or 160 UTF-8 bytes. The full line stays in the page body.
 */
internal fun captureTitle(text: String, fallback: String): String {
    val line = firstContentLine(text)
    if (line.isEmpty()) return fallback
    val out = StringBuilder()
    var clusters = 0
    var bytes = 0
    for (cluster in graphemeClusters(line)) {
        if (clusters == CAPTURE_TITLE_GRAPHEMES) break
        val size = utf8Bytes(cluster)
        if (bytes + size > CAPTURE_TITLE_BYTES) break
        out.append(cluster)
        clusters += 1
        bytes += size
    }
    return if (out.isEmpty()) fallback else out.toString()
}

private fun firstContentLine(text: String): String {
    var start = 0
    var index = 0
    while (index <= text.length) {
        val atEnd = index == text.length
        val newline = !atEnd && isNewline(text[index])
        if (atEnd || newline) {
            val line = text.substring(start, index).trim()
            if (line.isNotEmpty()) return line
            if (atEnd) break
            if (text[index] == '\r' && index + 1 < text.length && text[index + 1] == '\n') index += 1
            start = index + 1
        }
        index += 1
    }
    return ""
}

private fun isNewline(char: Char): Boolean =
    char == '\n' || char == '\r' || char == '\u0085' || char == '\u2028' || char == '\u2029'

private fun utf8Bytes(text: String): Int {
    var total = 0
    var index = 0
    while (index < text.length) {
        val cp = text.codePointAt(index)
        total += when {
            cp <= 0x7F -> 1
            cp <= 0x7FF -> 2
            cp <= 0xFFFF -> 3
            else -> 4
        }
        index += Character.charCount(cp)
    }
    return total
}

private enum class Grapheme { Other, CR, LF, Control, Extend, ZWJ, SpacingMark, Prepend, L, V, T, LV, LVT, Regional, Pictographic }

private fun graphemeClass(cp: Int): Grapheme = when {
    cp == '\r'.code -> Grapheme.CR
    cp == '\n'.code -> Grapheme.LF
    cp == 0x200D -> Grapheme.ZWJ
    cp == 0x200C -> Grapheme.Extend
    cp in 0x1F3FB..0x1F3FF -> Grapheme.Extend
    cp in 0xFE00..0xFE0F || cp in 0xE0100..0xE01EF || cp in 0xE0020..0xE007F -> Grapheme.Extend
    isPrepend(cp) -> Grapheme.Prepend
    isHangulL(cp) -> Grapheme.L
    isHangulV(cp) -> Grapheme.V
    isHangulT(cp) -> Grapheme.T
    isHangulSyllable(cp) -> if ((cp - 0xAC00) % 28 == 0) Grapheme.LV else Grapheme.LVT
    cp in 0x1F1E6..0x1F1FF -> Grapheme.Regional
    isExtendedPictographic(cp) -> Grapheme.Pictographic
    else -> when (Character.getType(cp)) {
        Character.NON_SPACING_MARK.toInt(), Character.ENCLOSING_MARK.toInt() -> Grapheme.Extend
        Character.COMBINING_SPACING_MARK.toInt() -> Grapheme.SpacingMark
        Character.CONTROL.toInt(), Character.FORMAT.toInt(), Character.SURROGATE.toInt(),
        Character.LINE_SEPARATOR.toInt(), Character.PARAGRAPH_SEPARATOR.toInt() -> Grapheme.Control
        else -> Grapheme.Other
    }
}

private fun isPrepend(cp: Int): Boolean =
    cp in 0x0600..0x0605 || cp == 0x06DD || cp == 0x070F || cp in 0x0890..0x0891 || cp == 0x08E2 ||
        cp == 0x0D4E || cp == 0x110BD || cp == 0x110CD || cp in 0x111C2..0x111C3 ||
        cp == 0x1193F || cp == 0x11941 || cp == 0x11A3A || cp in 0x11A84..0x11A89 ||
        cp == 0x11D46 || cp == 0x11F02

private fun isHangulL(cp: Int): Boolean = cp in 0x1100..0x115F || cp in 0xA960..0xA97C
private fun isHangulV(cp: Int): Boolean = cp in 0x1160..0x11A7 || cp in 0xD7B0..0xD7C6
private fun isHangulT(cp: Int): Boolean = cp in 0x11A8..0x11FF || cp in 0xD7CB..0xD7FB
private fun isHangulSyllable(cp: Int): Boolean = cp in 0xAC00..0xD7A3

private fun isExtendedPictographic(cp: Int): Boolean =
    cp == 0xA9 || cp == 0xAE || cp == 0x203C || cp == 0x2049 || cp == 0x2122 || cp == 0x2139 ||
        cp in 0x2194..0x2199 || cp == 0x21A9 || cp == 0x21AA || cp in 0x231A..0x231B ||
        cp == 0x2328 || cp == 0x2388 || cp == 0x23CF || cp in 0x23E9..0x23F3 || cp in 0x23F8..0x23FA ||
        cp == 0x24C2 || cp in 0x25AA..0x25AB || cp == 0x25B6 || cp == 0x25C0 || cp in 0x25FB..0x25FE ||
        cp in 0x2600..0x27BF || cp in 0x2934..0x2935 || cp in 0x2B05..0x2B07 ||
        cp in 0x2B1B..0x2B1C || cp == 0x2B50 || cp == 0x2B55 || cp == 0x3030 || cp == 0x303D ||
        cp == 0x3297 || cp == 0x3299 || cp in 0x1F000..0x1FAFF || cp in 0x1FC00..0x1FFFD

/** Extended grapheme clusters as Android's ICU character iterator splits them for titles. */
internal fun graphemeClusters(text: String): List<String> {
    if (text.isEmpty()) return emptyList()
    val codePoints = text.codePoints().toArray()
    val classes = codePoints.map { graphemeClass(it) }
    val starts = mutableListOf<Int>(0)
    var index = 0
    var regionalRun = 0
    var pictographicRun = false
    var previousWasZwjAfterPictographic = false
    while (index < codePoints.size) {
        val current = index
        val previous = current - 1
        if (current > 0) {
            val prevClass = classes[previous]
            val curClass = classes[current]
            val shouldBreak = when {
                prevClass == Grapheme.CR && curClass == Grapheme.LF -> false
                prevClass == Grapheme.Control || prevClass == Grapheme.CR || prevClass == Grapheme.LF -> true
                curClass == Grapheme.Control || curClass == Grapheme.CR || curClass == Grapheme.LF -> true
                prevClass == Grapheme.L && curClass in setOf(Grapheme.L, Grapheme.V, Grapheme.LV, Grapheme.LVT) -> false
                prevClass in setOf(Grapheme.LV, Grapheme.V) && curClass in setOf(Grapheme.V, Grapheme.T) -> false
                prevClass in setOf(Grapheme.LVT, Grapheme.T) && curClass == Grapheme.T -> false
                curClass == Grapheme.Extend || curClass == Grapheme.ZWJ -> false
                curClass == Grapheme.SpacingMark -> false
                prevClass == Grapheme.Prepend -> false
                previousWasZwjAfterPictographic && curClass == Grapheme.Pictographic -> false
                prevClass == Grapheme.Regional && curClass == Grapheme.Regional && regionalRun % 2 == 1 -> false
                else -> true
            }
            if (shouldBreak) starts.add(current)
        }
        val klass = classes[current]
        regionalRun = if (klass == Grapheme.Regional) regionalRun + 1 else 0
        previousWasZwjAfterPictographic = klass == Grapheme.ZWJ && pictographicRun
        pictographicRun = when (klass) {
            Grapheme.Pictographic -> true
            Grapheme.Extend -> pictographicRun
            else -> false
        }
        index += 1
    }
    val result = ArrayList<String>(starts.size)
    for (i in starts.indices) {
        val from = starts[i]
        val until = if (i + 1 < starts.size) starts[i + 1] else codePoints.size
        val builder = StringBuilder()
        for (cpIndex in from until until) builder.appendCodePoint(codePoints[cpIndex])
        result.add(builder.toString())
    }
    return result
}

internal enum class CaptureStatus { Draft, Ready, Delivered }

/** A staged file that belongs to a capture, in display order. */
internal data class CapturePart(
    val index: Int,
    val displayName: String,
    val bytes: Long,
    val totalBytes: Long?,
    val complete: Boolean,
    val problem: CaptureProblem?,
)

/**
 * The durable receipt for one capture. Immutable; the store atomically replaces the whole
 * record on every transition. A ready or delivered receipt keeps the same identity forever.
 */
internal data class CaptureReceipt(
    val id: String,
    val status: CaptureStatus,
    val incoming: Boolean,
    val task: Boolean,
    val originalText: String,
    val text: String,
    val parentId: String?,
    val vault: String?,
    val title: String?,
    val nowMs: Double?,
    val createdMs: Long,
    val parts: List<CapturePart>,
    val problem: CaptureProblem?,
)
