package dev.basa.android.search

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiSearchHit

class SearchScreenTest {
    private fun hit(id: String) = FfiSearchHit(
        pageId = id,
        title = id,
        icon = null,
        path = emptyList(),
        score = 1.0,
        titleMatch = false,
        snippet = null,
    )

    @Test
    fun unscopedAsksForOneMoreAndKeepsCoreOrder() = runBlocking {
        val ranked = (0 until 50).map { hit("p$it") }
        val asked = mutableListOf<UInt>()
        val page = searchPage("q", requested = 40, treeSize = 50, scopeIds = null) { _, limit ->
            asked += limit
            ranked.take(limit.toInt())
        }
        assertEquals(listOf(41u), asked)
        assertEquals(40, page.hits.size)
        assertEquals("p0", page.hits.first().pageId)
        assertTrue(page.more)

        val exact = searchPage("q", requested = 40, treeSize = 40, scopeIds = null) { _, limit ->
            ranked.take(minOf(40, limit.toInt()))
        }
        assertEquals(40, exact.hits.size)
        assertFalse(exact.more)
    }

    @Test
    fun scopedFindsMatchRankedAfterMoreThanOneThousandOutsiders() = runBlocking {
        val ranked = (0 until 1500).map { hit("out$it") } + listOf(hit("in1"), hit("in2")) + (0 until 300).map { hit("tail$it") }
        val scope = setOf("in1", "in2")
        val asked = mutableListOf<Int>()
        val page = searchPage("q", requested = 40, treeSize = ranked.size, scopeIds = scope) { _, limit ->
            asked += limit.toInt()
            ranked.take(limit.toInt())
        }
        assertEquals(listOf(1000, 1802), asked)
        assertEquals(listOf("in1", "in2"), page.hits.map { it.pageId })
        assertFalse(page.more)
    }

    @Test
    fun scopedMoreIsBasedOnInScopeMatchesOnly() = runBlocking {
        // One outsider ranks before three in-scope matches; with requested = 2 there is more.
        val ranked = listOf(hit("out")) + listOf(hit("in1"), hit("in2"), hit("in3")) + (0 until 96).map { hit("tail$it") }
        val scope = setOf("in1", "in2", "in3")
        val page = searchPage("q", requested = 2, treeSize = ranked.size, scopeIds = scope) { _, limit ->
            ranked.take(limit.toInt())
        }
        assertEquals(listOf("in1", "in2"), page.hits.map { it.pageId })
        assertTrue(page.more)
    }

    @Test
    fun scopedDoublesOnlyUntilTheTreeIsExhausted() = runBlocking {
        val ranked = (0 until 500).map { hit("out$it") } + hit("in")
        val scope = setOf("in")
        val asked = mutableListOf<Int>()
        val page = searchPage("q", requested = 40, treeSize = ranked.size, scopeIds = scope) { _, limit ->
            asked += limit.toInt()
            ranked.take(limit.toInt())
        }
        // 1000 is bounded by the tree size of 501, so one full read finds the match.
        assertEquals(listOf(501), asked)
        assertEquals(listOf("in"), page.hits.map { it.pageId })
        assertFalse(page.more)
    }

    @Test
    fun scopedReadsTheWholeSmallTreeAndHandlesExhaustion() = runBlocking {
        val ranked = listOf(hit("a"), hit("in1"))
        var calls = 0
        val page = searchPage("q", requested = 40, treeSize = 2, scopeIds = setOf("in1")) { _, limit ->
            calls++
            ranked.take(limit.toInt())
        }
        assertEquals(1, calls)
        assertEquals(listOf("in1"), page.hits.map { it.pageId })
        assertFalse(page.more)
    }

    @Test
    fun scopedStopsWhenTheCoreReturnsFewerThanAsked() = runBlocking {
        val ranked = listOf(hit("out"), hit("in1"), hit("in2"))
        val asked = mutableListOf<Int>()
        val page = searchPage("q", requested = 1, treeSize = 5000, scopeIds = setOf("in1", "in2")) { _, limit ->
            asked += limit.toInt()
            ranked.take(limit.toInt())
        }
        // 1000 >= tree? no: cap is 5000, max(1000, 10) = 1000; core returns 3 < 1000, exhausted.
        assertEquals(listOf(1000), asked)
        assertEquals(listOf("in1"), page.hits.map { it.pageId })
        assertTrue(page.more)
    }

    @Test
    fun zeroRequestedDoesNotCallTheCore() = runBlocking {
        var calls = 0
        val page = searchPage("q", requested = 0, treeSize = 10, scopeIds = setOf("a")) { _, _ ->
            calls++
            emptyList()
        }
        assertEquals(0, calls)
        assertTrue(page.hits.isEmpty())
        assertFalse(page.more)
    }

    @Test
    fun emptyScopeResultDoesNotClaimMore() = runBlocking {
        val ranked = (0 until 20).map { hit("out$it") }
        val page = searchPage("q", requested = 40, treeSize = 20, scopeIds = setOf("missing")) { _, limit ->
            ranked.take(limit.toInt())
        }
        assertTrue(page.hits.isEmpty())
        assertFalse(page.more)
    }
}
