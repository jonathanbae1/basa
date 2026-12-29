package dev.basa.android.editor

/** A parsed `Range` request against a resource of a known size. */
internal sealed interface ByteRange {
    /** No usable range was asked for: serve the whole resource with 200. */
    data object Full : ByteRange

    /** The requested range cannot be served: answer 416 with `bytes * /size`. */
    data object Unsatisfiable : ByteRange

    /** The inclusive byte range to serve with 206. */
    data class Part(val start: Long, val end: Long) : ByteRange
}

/** Largest forward range slice served in one 206 answer. */
internal const val MAX_RANGE_BYTES: Long = 8L * 1024L * 1024L

/**
 * Parses one `bytes=a-b`, `bytes=a-` or `bytes=-n` range. Malformed, multi-range and unknown units are ignored so
 * the resource is served whole, as HTTP allows. A forward range stops 8 MiB after its start so a media seek never
 * reads an unbounded body; an open ended or suffix range clamps to the file.
 */
internal fun parseRange(header: String?, size: Long): ByteRange {
    val length = size.coerceAtLeast(0L)
    if (header == null || !header.startsWith("bytes=") || header.contains(',')) return ByteRange.Full
    val spec = header.substring("bytes=".length).trim()
    val dash = spec.indexOf('-')
    if (dash < 0 || spec.indexOf('-', dash + 1) >= 0) return ByteRange.Full
    val startText = spec.substring(0, dash)
    val endText = spec.substring(dash + 1)
    if (startText.isEmpty()) {
        if (endText.isEmpty()) return ByteRange.Unsatisfiable
        if (!endText.all { it in '0'..'9' }) return ByteRange.Full
        val suffix = endText.toLongOrNull() ?: return ByteRange.Full
        if (suffix <= 0L || length == 0L) return ByteRange.Unsatisfiable
        val start = maxOf(0L, length - suffix)
        return ByteRange.Part(start = start, end = length - 1L)
    }
    if (!startText.all { it in '0'..'9' }) return ByteRange.Full
    val start = startText.toLongOrNull() ?: return ByteRange.Full
    if (start < 0L) return ByteRange.Full
    val requestedEnd = if (endText.isEmpty()) {
        Long.MAX_VALUE
    } else {
        if (!endText.all { it in '0'..'9' }) return ByteRange.Full
        endText.toLongOrNull() ?: return ByteRange.Full
    }
    if (requestedEnd < start) return ByteRange.Full
    if (start >= length) return ByteRange.Unsatisfiable
    val capped = if (start > Long.MAX_VALUE - (MAX_RANGE_BYTES - 1L)) Long.MAX_VALUE else start + MAX_RANGE_BYTES - 1L
    val end = minOf(requestedEnd, length - 1L, capped)
    return ByteRange.Part(start = start, end = end)
}
