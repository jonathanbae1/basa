package dev.basa.android.home

import java.util.Locale
import uniffi.basa_ffi.FfiPageNode

/**
 * The order and visibility of pages in preorder, with a page's subtree as a contiguous slice.
 */
internal class PageTree(val pages: List<FfiPageNode>) {
    private val indexById: Map<String, Int> = HashMap<String, Int>(pages.size).apply {
        for (index in pages.indices) putIfAbsent(pages[index].id, index)
    }

    fun ancestors(id: String): List<FfiPageNode> {
        val index = indexById[id] ?: return emptyList()
        var parent = pages[index].parentId
        if (parent == null) return emptyList()
        val result = ArrayList<FfiPageNode>()
        for (i in index - 1 downTo 0) {
            if (parent == null) break
            val candidate = pages[i]
            if (candidate.id == parent) {
                result.add(candidate)
                parent = candidate.parentId
            }
        }
        result.reverse()
        return result
    }

    fun descendants(id: String): List<FfiPageNode> {
        val index = indexById[id] ?: return emptyList()
        val depth = pages[index].depth
        var end = index + 1
        while (end < pages.size && pages[end].depth > depth) end++
        return if (end == index + 1) emptyList() else pages.subList(index + 1, end)
    }

    /** How many pages lie below this one in its subtree. */
    fun below(id: String): Int {
        val index = indexById[id] ?: return 0
        val depth = pages[index].depth
        var end = index + 1
        while (end < pages.size && pages[end].depth > depth) end++
        return end - index - 1
    }

    fun hasChildren(id: String): Boolean {
        val index = indexById[id] ?: return false
        return index + 1 < pages.size && pages[index + 1].depth > pages[index].depth
    }

    fun ordered(ids: List<String>): List<FfiPageNode> {
        if (ids.isEmpty()) return emptyList()
        val byId = HashMap<String, FfiPageNode>(ids.size)
        val wanted = ids.toSet()
        for (node in pages) if (node.id in wanted) byId.putIfAbsent(node.id, node)
        return ids.mapNotNull { byId[it] }
    }

    /** The same tree with every sibling group sorted by title, keeping ties in tree order. */
    fun alphabetical(): List<FfiPageNode> {
        if (pages.isEmpty()) return emptyList()
        val top = pages.first().depth
        val ids = pages.mapTo(HashSet()) { it.id }
        val children = HashMap<String, MutableList<FfiPageNode>>()
        val roots = ArrayList<FfiPageNode>()
        for (node in pages) {
            val parent = node.parentId
            if (node.depth > top && parent != null && parent in ids) {
                children.getOrPut(parent) { ArrayList() }.add(node)
            } else {
                roots.add(node)
            }
        }
        val comparator = Comparator<FfiPageNode> { a, b -> naturalTitle(a.title, b.title) }
        fun sorted(nodes: List<FfiPageNode>, out: MutableList<FfiPageNode>) {
            val ordered = nodes.sortedWith(comparator)
            for (node in ordered) {
                out.add(node)
                val kids = children[node.id]
                if (kids != null) sorted(kids, out)
            }
        }
        val out = ArrayList<FfiPageNode>(pages.size)
        sorted(roots, out)
        return out
    }

    /** Ancestor titles from the root to the parent, joined for display. */
    fun pathOf(id: String): String = ancestors(id).joinToString(" / ") { it.title }

    fun parentTitle(id: String): String = pages.getOrNull(indexById[id] ?: -1)?.parentId?.let { parent ->
        pages.getOrNull(indexById[parent] ?: -1)?.title
    }.orEmpty()

    companion object {
        internal fun naturalTitle(a: String, b: String): Int {
            val ta = a.trim()
            val tb = b.trim()
            val locale = Locale.getDefault()
            val ca = naturalParts(ta.lowercase(locale))
            val cb = naturalParts(tb.lowercase(locale))
            val count = minOf(ca.size, cb.size)
            for (i in 0 until count) {
                val x = ca[i]
                val y = cb[i]
                val cmp = if (x.firstOrNull()?.isDigit() == true && y.firstOrNull()?.isDigit() == true) {
                    val nx = x.trimStart('0')
                    val ny = y.trimStart('0')
                    if (nx.length != ny.length) nx.length.compareTo(ny.length)
                    else nx.compareTo(ny).let { if (it != 0) it else x.length.compareTo(y.length) }
                } else {
                    x.compareTo(y)
                }
                if (cmp != 0) return if (cmp < 0) -1 else 1
            }
            val lengthCmp = ca.size.compareTo(cb.size)
            if (lengthCmp != 0) return if (lengthCmp < 0) -1 else 1
            val caseCmp = ta.compareTo(tb)
            if (caseCmp != 0) return if (caseCmp < 0) -1 else 1
            return 0
        }

        private fun naturalParts(s: String): List<String> {
            val parts = ArrayList<String>()
            var i = 0
            while (i < s.length) {
                var j = i + 1
                val digit = s[i].isDigit()
                while (j < s.length && s[j].isDigit() == digit) j++
                parts.add(s.substring(i, j))
                i = j
            }
            return parts
        }
    }
}
