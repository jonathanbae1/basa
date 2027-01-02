package dev.basa.android.capture

import java.io.File
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class CaptureStoreTest {
    @get:Rule val temporary = TemporaryFolder()

    @Test fun pageNamesAreJudgedAsTheVaultJudgesThem() {
        for (name in listOf("a.md", "a.MD", "notes.m-d", "report.m_d", "board.can-vas")) assertTrue(name, isPageName(name))
        for (name in listOf("a.txt", ".md", "md", "a.md.", "a.mdx")) assertFalse(name, isPageName(name))
    }

    @Test fun titleUsesFirstNonblankLineAndFallback() {
        assertEquals("Note", captureTitle("  \n\t\n", "Note"))
        assertEquals("Task", captureTitle("", "Task"))
        assertEquals("Hello world", captureTitle("\n  Hello world  \nsecond", "Note"))
        assertEquals("first", captureTitle("first\r\nsecond", "Note"))
    }

    @Test fun titleStopsAt64GraphemeClusters() {
        val ascii = "a".repeat(100)
        assertEquals("a".repeat(64), captureTitle(ascii, "Note"))

        val precomposed = "\u00E9"
        assertEquals(precomposed.repeat(64), captureTitle(precomposed.repeat(65), "Note"))

        val combining = "e\u0301"
        val cutCombining = captureTitle(combining.repeat(64) + "x", "Note")
        assertEquals(combining.repeat(53), cutCombining)
        assertEquals('\u0301', cutCombining.last())

        val family = "\uD83D\uDC68\u200D\uD83D\uDC69\u200D\uD83D\uDC67\u200D\uD83D\uDC66"
        assertEquals(1, graphemeClusters(family).size)
        assertEquals(family.repeat(6), captureTitle(family.repeat(10), "Note"))
        assertEquals("a" + family + "b", captureTitle("a" + family + "b", "Note"))

        val flag = "\uD83C\uDDF0\uD83C\uDDF7"
        assertEquals(1, graphemeClusters(flag).size)
        assertEquals("a" + flag + "b", captureTitle("a" + flag + "b", "Note"))
    }

    @Test fun titleStopsAt160Utf8Bytes() {
        val hangul = "\uAC00".repeat(64)
        val title = captureTitle(hangul, "Note")
        assertEquals("\uAC00".repeat(53), title)
        assertTrue(title.toByteArray(Charsets.UTF_8).size <= 160)

        val emoji = "\uD83D\uDE00"
        assertEquals(emoji.repeat(40), captureTitle(emoji.repeat(41), "Note"))

        val exact = "\uAC00".repeat(52) + emoji
        assertEquals(160, exact.toByteArray(Charsets.UTF_8).size)
        assertEquals(exact, captureTitle(exact + "x", "Note"))
        assertEquals(exact, captureTitle(exact + "\uAC00", "Note"))
    }

    @Test fun interruptedTwoSlotDraftKeepsCompletedBytes() {
        val root = temporary.newFolder("captures")
        val store = CaptureStore(root)
        val id = "AAAAAAAAAAAAAAAA"
        val parts = listOf(
            CapturePart(0, "first.png", 0, 10, false, null),
            CapturePart(1, "second.pdf", 0, null, false, null),
        )
        val draft = receipt(id, CaptureStatus.Draft, parts)
        store.createDraft(draft)

        val completedBytes = ByteArray(10) { it.toByte() }
        val slotZero = store.slotFile(id, 0)
        slotZero.parentFile?.mkdirs()
        slotZero.writeBytes(completedBytes)
        val stalePart = store.partFile(id, 1, 7)
        stalePart.writeBytes(ByteArray(3))

        val scan = store.scan()
        assertTrue(scan.unreadable.isEmpty())
        assertEquals(1, scan.receipts.size)
        val recovered = scan.receipts.single()
        assertEquals(id, recovered.id)
        val first = recovered.parts.first { it.index == 0 }
        assertTrue(first.complete)
        assertEquals(10L, first.bytes)
        assertArrayEquals(completedBytes, slotZero.readBytes())
        val second = recovered.parts.first { it.index == 1 }
        assertFalse(second.complete)
        assertEquals(CaptureProblem.Interrupted, second.problem)
        assertFalse(stalePart.exists())

        val reloaded = store.readReconciled(id)
        assertEquals(recovered, reloaded)
        assertArrayEquals(completedBytes, slotZero.readBytes())
    }

    @Test fun scanKeepsPartOwnedByLiveCopy() {
        val root = temporary.newFolder("captures")
        val store = CaptureStore(root)
        val id = "AAAAAAAAAAAAAAAB"
        val parts = listOf(CapturePart(0, "slow.bin", 0, null, false, null))
        store.createDraft(receipt(id, CaptureStatus.Draft, parts))
        val active = store.partFile(id, 0, 9)
        active.writeBytes(ByteArray(4))
        val orphan = store.partFile(id, 0, 8)
        orphan.writeBytes(ByteArray(2))

        val scan = store.scan { it == active }
        assertTrue(active.exists())
        assertFalse(orphan.exists())
        assertEquals(1, scan.receipts.size)
    }

    @Test fun freezeRejectsManifestWithTooManyParts() {
        val root = temporary.newFolder("captures")
        val store = CaptureStore(root)
        val id = "AAAAAAAAAAAAAAAC"
        val parts = (0..CAPTURE_MAX_PARTS).map {
            CapturePart(it, "file-$it.txt", 0, 0, true, null)
        }
        store.createDraft(receipt(id, CaptureStatus.Draft, parts))
        val ready = receipt(id, CaptureStatus.Draft, parts).copy(
            status = CaptureStatus.Ready,
            vault = "vault-key",
            title = "Title",
            nowMs = 1_787_328_000_000.0,
        )
        val failed = runCatching { store.freeze(ready) }
        assertTrue(failed.isFailure)
    }

    @Test fun incompleteDraftIsNeverFrozenOrImported() {
        val root = temporary.newFolder("captures")
        val store = CaptureStore(root)
        val id = "BBBBBBBBBBBBBBBB"
        val parts = listOf(
            CapturePart(0, "one.txt", 0, 3, false, null),
            CapturePart(1, "two.txt", 0, 3, false, null),
        )
        store.createDraft(receipt(id, CaptureStatus.Draft, parts))
        store.slotFile(id, 0).apply { parentFile?.mkdirs(); writeBytes("one".toByteArray()) }

        val recovered = store.readReconciled(id)!!
        val incomplete = recovered.parts.first { it.index == 1 }
        assertEquals(CaptureProblem.Interrupted, incomplete.problem)
        val ready = recovered.copy(
            status = CaptureStatus.Ready,
            vault = "vault-key",
            title = "Title",
            nowMs = 1_787_328_000_000.0,
        )
        val failed = runCatching { store.freeze(ready) }
        assertTrue(failed.isFailure)
        assertTrue(store.scan().receipts.all { it.status == CaptureStatus.Draft })
    }

    @Test fun replayAfterDeliveryBeforeAckReusesTheSameId() {
        val root = temporary.newFolder("captures")
        val store = CaptureStore(root)
        val id = "CCCCCCCCCCCCCCCC"
        val bytes = "attachment".toByteArray()
        val parts = listOf(CapturePart(0, "note.txt", bytes.size.toLong(), bytes.size.toLong(), true, null))
        val finished = receipt(id, CaptureStatus.Draft, parts).copy(
            status = CaptureStatus.Ready,
            vault = "vault-key",
            title = "Title",
            nowMs = 1_787_328_000_000.0,
        )
        store.createDraft(receipt(id, CaptureStatus.Draft, parts))
        store.slotFile(id, 0).apply { parentFile?.mkdirs(); writeBytes(bytes) }
        store.freeze(finished)

        // Crash after the vault committed the page and before the ack was written: replay keeps the id.
        val beforeAck = store.scan().receipts.single()
        assertEquals(CaptureStatus.Ready, beforeAck.status)
        assertEquals(id, beforeAck.id)
        assertEquals("Title", beforeAck.title)
        assertEquals(1_787_328_000_000.0, beforeAck.nowMs!!, 0.0)
        assertArrayEquals(bytes, store.slotFile(id, 0).readBytes())
        assertEquals(id, store.scan().receipts.single().id)

        store.acknowledge(id)
        store.cleanup(id)
        val after = store.scan()
        assertTrue(after.receipts.isEmpty())
        assertTrue(after.delivered.isEmpty())
    }

    @Test fun ackThenCleanupNeverReimportsDeliveredReceipt() {
        val root = temporary.newFolder("captures")
        val store = CaptureStore(root)
        val id = "DDDDDDDDDDDDDDDD"
        val bytes = "attachment".toByteArray()
        val parts = listOf(
            CapturePart(0, "real.txt", bytes.size.toLong(), bytes.size.toLong(), true, null),
        )
        val ready = receipt(id, CaptureStatus.Draft, parts).copy(
            status = CaptureStatus.Ready,
            vault = "vault-key",
            title = "Title",
            nowMs = 1_787_328_000_000.0,
        )
        store.createDraft(receipt(id, CaptureStatus.Draft, parts))
        store.slotFile(id, 0).apply { parentFile?.mkdirs(); writeBytes(bytes) }
        store.freeze(ready)
        store.acknowledge(id)

        // Ack written, crash before cleanup: the delivered tombstone is never imported.
        val crashed = store.scan()
        assertTrue(crashed.receipts.isEmpty())
        assertEquals(1, crashed.delivered.size)
        assertEquals(id, crashed.delivered.single().id)
        assertTrue(store.cleanup(id))
        assertNull(store.readReconciled(id))
        val clean = store.scan()
        assertTrue(clean.receipts.isEmpty())
        assertTrue(clean.delivered.isEmpty())
        assertTrue(clean.unreadable.isEmpty())
        assertFalse(store.slotFile(id, 0).exists())

        // A ready record missing its staged file is retained and reported, not imported.
        val brokenId = "EEEEEEEEEEEEEEEE"
        store.createDraft(receipt(brokenId, CaptureStatus.Draft, parts))
        store.slotFile(brokenId, 0).apply { parentFile?.mkdirs(); writeBytes(bytes) }
        store.freeze(ready.copy(id = brokenId))
        assertTrue(store.slotFile(brokenId, 0).delete())
        val broken = store.scan()
        assertTrue(broken.receipts.none { it.id == brokenId })
        assertTrue(broken.unreadable.any { it.name == brokenId })
        assertNotNull(store.recordFile(brokenId).takeIf { it.isFile })
    }

    @Test fun unreadableRecordIsRetained() {
        val root = temporary.newFolder("captures")
        val store = CaptureStore(root)
        val id = "FFFFFFFFFFFFFFFF"
        val dir = File(root, id)
        dir.mkdirs()
        val record = store.recordFile(id)
        record.writeText("{not json")

        val scan = store.scan()
        assertTrue(scan.receipts.isEmpty())
        assertTrue(scan.unreadable.any { it.name == id })
        assertTrue(record.isFile)
        assertNull(store.readReconciled(id))
    }

    private fun receipt(id: String, status: CaptureStatus, parts: List<CapturePart>): CaptureReceipt {
        return CaptureReceipt(
            id = id,
            status = status,
            incoming = true,
            task = false,
            originalText = "body",
            text = "body",
            parentId = null,
            vault = null,
            title = null,
            nowMs = null,
            createdMs = 1_787_328_000_000L,
            parts = parts,
            problem = null,
        )
    }
}
