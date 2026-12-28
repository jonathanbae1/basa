package dev.basa.android.folders

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.basa_ffi.FfiFolderConnection

class FolderConnectionsTest {
    @Test
    fun webAddressesNormalizeLikeTheDesktop() {
        assertEquals(WebAddress("https://example.com/docs", "example.com"), normalizeWebAddress("example.com/docs"))
        assertEquals(WebAddress("https://www.example.org/a?x=1#y", "example.org"), normalizeWebAddress("https://www.example.org/a?x=1#y"))
        assertEquals(WebAddress("http://example.com:8080/x", "example.com"), normalizeWebAddress("http://example.com:8080/x"))
        assertEquals(WebAddress("https://example.com?a=1", "example.com"), normalizeWebAddress(" example.com?a=1 "))
        assertNull(normalizeWebAddress(""))
        assertNull(normalizeWebAddress("   "))
        assertNull(normalizeWebAddress("ftp://example.com"))
        assertNull(normalizeWebAddress("javascript:alert(1)"))
        assertNull(normalizeWebAddress("https://user@example.com"))
        assertNull(normalizeWebAddress("https://exa mple.com"))
        assertNull(normalizeWebAddress("https://"))
        assertNull(normalizeWebAddress("https://example.com/\nnext"))
    }

    @Test
    fun privateLinksNeverBecomeSharedRecords() {
        val private = normalizeWebAddress("https://example.com/doc?token=secret#part")!!
        assertTrue(isPrivateAddress(private.url))
        assertNull(sharedWebUrl(private))
        assertEquals("https://example.com/doc", baseWebAddress(private.url))
        assertFalse(isPrivateAddress(baseWebAddress(private.url)))
        val public = normalizeWebAddress("https://example.com/doc")!!
        assertEquals("https://example.com/doc", sharedWebUrl(public))
    }

    @Test
    fun bindingKeysIncludeWorkspaceFolderAndFullRecordIdentity() {
        val key = recordKey("ws", "folder", "id1", "repo", "Project", null)
        assertEquals(64, key.length)
        assertEquals(key, recordKey("ws", "folder", "id1", "repo", "Project", null))
        assertNotEquals(key, recordKey("other", "folder", "id1", "repo", "Project", null))
        assertNotEquals(key, recordKey("ws", "other", "id1", "repo", "Project", null))
        assertNotEquals(key, recordKey("ws", "folder", "id2", "repo", "Project", null))
        assertNotEquals(key, recordKey("ws", "folder", "id1", "directory", "Project", null))
        assertNotEquals(key, recordKey("ws", "folder", "id1", "repo", "Renamed", null))
        assertNotEquals(key, recordKey("ws", "folder", "id1", "web", "Project", "https://example.com"))
    }

    @Test
    fun duplicatesMatchNormalizedWebsiteAndLocalTree() {
        val sharedWeb = FfiFolderConnection("w1", "web", "example.com", "https://example.com/a")
        val views = mergeConnections("ws", "folder", listOf(sharedWeb), LocalConnectionState())
        assertTrue(duplicateWebsite(views, "https://example.com/a/"))
        assertTrue(duplicateWebsite(views, "https://example.com/a"))
        assertFalse(duplicateWebsite(views, "https://example.com/b"))
        assertFalse(duplicateWebsite(views, "https://other.example.com/a"))

        val repo = FfiFolderConnection("r1", "repo", "Project", null)
        val key = recordKey("ws", "folder", "r1", "repo", "Project", null)
        val local = LocalConnectionState(bindings = mapOf(bindingMapKey("folder", key) to "content://tree/primary%3AProject"))
        val treeViews = mergeConnections("ws", "folder", listOf(repo), local)
        assertEquals("content://tree/primary%3AProject", treeViews.single().treeUri)
        assertTrue(duplicateTree(treeViews, "content://tree/primary%3AProject/"))
        assertFalse(duplicateTree(treeViews, "content://tree/primary%3AOther"))
        // A record whose name changed loses its old binding rather than inheriting access.
        val renamed = mergeConnections("ws", "folder", listOf(FfiFolderConnection("r1", "repo", "Renamed", null)), local)
        assertNull(renamed.single().treeUri)
    }

    @Test
    fun localStateKeepsPrivateLinksAndBindings() {
        val state = LocalConnectionState(
            local = listOf(
                LocalConnectionRecord("folder", "id1", "web", "example.com", "https://example.com/a?token=1"),
            ),
            bindings = mapOf(bindingMapKey("folder", "key1") to "content://tree/primary%3AProject"),
        )
        val parsed = LocalConnectionState.parse(state.encode())
        assertEquals(state, parsed)

        val views = mergeConnections("ws", "folder", emptyList(), parsed)
        val single = views.single()
        assertTrue(single.localOnly)
        assertEquals("https://example.com/a?token=1", single.displayUrl)
        assertEquals("https://example.com/a?token=1", single.record.url)

        val empty = LocalConnectionState.parse("")
        assertEquals(LocalConnectionState(), empty)
    }

    @Test
    fun localTreeSortsSharedAndLocalByNameThenId() {
        val shared = listOf(
            FfiFolderConnection("b", "directory", "Beta", null),
            FfiFolderConnection("a", "web", "Alpha", "https://example.com"),
        )
        val local = LocalConnectionState(
            local = listOf(LocalConnectionRecord("folder", "c", "web", "Alpha2", "https://other.example.com?x=1")),
            bindings = emptyMap(),
        )
        val merged = mergeConnections("ws", "folder", shared, local)
        assertEquals(listOf("Alpha", "Alpha2", "Beta"), merged.map { it.record.name })
        assertEquals(listOf("a", "c", "b"), merged.map { it.record.id })
        assertTrue(merged[1].localOnly)
        assertFalse(merged[0].localOnly)
        assertEquals("web", merged[0].record.kind)
        assertNull(merged[2].displayUrl)
        // Merging again with a different workspace never reuses a binding.
        val otherWorkspace = mergeConnections("ws2", "folder", shared, LocalConnectionState(bindings = mapOf(bindingMapKey("folder", recordKey("ws", "folder", "a", "web", "Alpha", "https://example.com")) to "content://tree/1")))
        assertTrue(otherWorkspace.all { it.treeUri == null })
    }
}
