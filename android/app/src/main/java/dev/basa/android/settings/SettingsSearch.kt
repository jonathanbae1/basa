package dev.basa.android.settings

import java.text.Normalizer
import java.util.Locale

private val latinCombiningAccents = Regex("[\\u0300-\\u036F]+")
private val whitespace = Regex("\\s+")

/**
 * Every whitespace-separated term of [query] must appear in at least one of [words].
 * Accents and case are ignored so "cafe" matches "Café" and Korean control names match their NFD form.
 */
fun matchesSetting(query: String, words: List<String>): Boolean {
    val terms = normalize(query).trim().split(whitespace).filter { it.isNotEmpty() }
    if (terms.isEmpty()) return true
    val haystack = words.map(::normalize)
    return terms.all { term -> haystack.any { it.contains(term) } }
}

private fun normalize(text: String): String =
    Normalizer.normalize(text, Normalizer.Form.NFD)
        .replace(latinCombiningAccents, "")
        .lowercase(Locale.ROOT)
