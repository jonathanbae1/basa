package dev.basa.android.meetings

import java.security.MessageDigest

/** Stable anchor for a transcript turn: 1-based `mtN-` plus the first 8 SHA-256 bytes of its words. */
fun blockId(index: Int, text: String): String {
    val spoken = collapseWhitespace(text)
    val digest = MessageDigest.getInstance("SHA-256").digest(spoken.toByteArray(Charsets.UTF_8))
    val prefix = buildString(16) {
        for (index in 0 until 8) {
            val value = digest[index].toInt() and 0xff
            append("0123456789abcdef"[value ushr 4])
            append("0123456789abcdef"[value and 0x0f])
        }
    }
    return "mt${index + 1}-$prefix"
}

fun source(index: Int, line: Line): Source = Source(blockId(index, line.text), meetingClock(line.startFrame))
