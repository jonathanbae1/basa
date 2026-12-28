package dev.basa.android.tasks

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ReminderLedgerTest {
    private fun own(id: String, due: String?, reminder: Long) = ReminderTarget.Own(id, due, reminder)

    private fun page(pageId: String, index: Int, text: String, due: String, time: String) =
        ReminderTarget.Page(pageId, index.toUInt(), text, due, time)

    private fun mention(pageId: String, date: String, at: Long, id: String) =
        ReminderTarget.Mention(pageId, date, at, id)

    private fun occ(target: ReminderTarget, stamp: Long) = LiveOccurrence(target, stamp, "title-$stamp", "body-$stamp")

    private fun entry(target: ReminderTarget, stamp: Long, token: String = reminderToken("vault", target), mode: AlarmMode = AlarmMode.Exact) =
        LedgerEntry(token, target, stamp, mode)

    @Test
    fun delayedFireIsConsumedOnce() {
        val target = own("task", "2026-01-02", 1_000L)
        val armed = entry(target, 1_000L)
        val ledger = ReminderLedger(pending = listOf(armed))
        val personal = SideRead.of(listOf(occ(target, 1_000L)))

        val first = planReminders(
            ledger, "vault",
            page = SideRead.Unreadable, personal = personal, mentions = SideRead.Unreadable,
            now = 5_000L, exactAllowed = true,
        )
        assertEquals(listOf(armed.token), first.deliveries.map { it.entry.token })
        assertTrue(first.ledger.pending.isEmpty())
        assertEquals(listOf(armed.token), first.ledger.delivered.map { it.token })

        val second = planReminders(
            first.ledger, "vault",
            page = SideRead.Unreadable, personal = personal, mentions = SideRead.Unreadable,
            now = 6_000L, exactAllowed = true,
        )
        assertTrue(second.deliveries.isEmpty())
        assertEquals(listOf(armed.token), second.ledger.delivered.map { it.token })
        assertTrue(second.alarmsToCancel.isEmpty())
    }

    @Test
    fun staleRepeatActionIsRefused() {
        val old = own("repeat", "2026-01-02", 10_000L)
        val oldToken = reminderToken("vault", old)
        val advanced = own("repeat", "2026-01-03", 96_400_000L)
        val ledger = ReminderLedger(delivered = listOf(LedgerEntry(oldToken, old, 10_000L, AlarmMode.Exact)))
        val personal = SideRead.of(listOf(occ(advanced, 96_400_000L)))

        val plan = planReminders(
            ledger, "vault",
            page = SideRead.Unreadable, personal = personal, mentions = SideRead.Unreadable,
            now = 20_000L, exactAllowed = true,
        )
        assertTrue(plan.notificationsToCancel.contains(oldToken))
        assertTrue(plan.ledger.delivered.none { it.token == oldToken })
        assertTrue(plan.ledger.pending.none { it.token == oldToken })
        val next = plan.alarmsToSet.single()
        assertEquals(advanced, next.target)
        assertNotEquals(oldToken, next.token)
        assertEquals(next.token, reminderToken("vault", advanced))
        // The old occurrence's complete subject cannot match the advanced row.
        assertEquals(TargetMatch.None, matchOccurrence(old, personal.occurrences))
    }

    @Test
    fun unreadPersonalSchedulesAreRetainedWhilePagesReconcile() {
        val personalPendingTarget = own("unread", null, 5_000_000L)
        val personalDeliveredTarget = own("shown", "2026-01-02", 900_000L)
        val stalePage = page("p", 0, "Old task", "2026-01-02", "09:00")
        val newPage = page("p", 1, "New task", "2026-01-02", "10:00")
        val personalToken = reminderToken("vault", personalPendingTarget)
        val personalDeliveredToken = reminderToken("vault", personalDeliveredTarget)
        val pageToken = reminderToken("vault", stalePage)
        val ledger = ReminderLedger(
            pending = listOf(
                LedgerEntry(personalToken, personalPendingTarget, 5_000_000L, AlarmMode.Exact),
                LedgerEntry(pageToken, stalePage, 6_000_000L, AlarmMode.Exact),
            ),
            delivered = listOf(LedgerEntry(personalDeliveredToken, personalDeliveredTarget, 900_000L, AlarmMode.Exact)),
        )

        val plan = planReminders(
            ledger, "vault",
            page = SideRead.of(listOf(occ(newPage, 7_000_000L))),
            personal = SideRead.Unreadable,
            mentions = SideRead.Unreadable,
            now = 4_000_000L, exactAllowed = true,
        )
        assertTrue(plan.ledger.pending.any { it.token == personalToken && it.target == personalPendingTarget })
        assertTrue(plan.ledger.delivered.any { it.token == personalDeliveredToken && it.target == personalDeliveredTarget })
        assertTrue(plan.alarmsToCancel.contains(pageToken))
        assertTrue(plan.ledger.pending.none { it.token == pageToken })
        assertTrue(plan.ledger.pending.any { it.target == newPage })
        assertTrue(plan.alarmsToSet.any { it.target == newPage })

        // A due personal token is kept, not delivered, while its side cannot be read.
        val duePersonal = LedgerEntry(personalToken, own("due", "", 100L), 100L, AlarmMode.Exact)
        val unread = planReminders(
            ReminderLedger(pending = listOf(duePersonal)), "vault",
            page = SideRead.Unreadable, personal = SideRead.Unreadable, mentions = SideRead.Unreadable,
            now = 5_000L, exactAllowed = true,
        )
        assertTrue(unread.deliveries.isEmpty())
        assertTrue(unread.alarmsToCancel.isEmpty())
        assertEquals(listOf(duePersonal.target), unread.ledger.pending.map { it.target })
    }

    @Test
    fun movedPageMatchesOnlyWhenUnambiguous() {
        val moved = page("p", 0, "Buy milk", "2026-01-02", "09:00")
        val movedToken = reminderToken("vault", moved)
        val uniqueCurrent = page("p", 2, "Buy milk", "2026-01-02", "09:00")
        val uniquePlan = planReminders(
            ReminderLedger(pending = listOf(LedgerEntry(movedToken, moved, 10_000L, AlarmMode.Exact))),
            "vault",
            page = SideRead.of(listOf(occ(uniqueCurrent, 10_000L))),
            personal = SideRead.Unreadable, mentions = SideRead.Unreadable,
            now = 5_000L, exactAllowed = true,
        )
        assertTrue(uniquePlan.alarmsToCancel.isEmpty())
        assertTrue(uniquePlan.alarmsToSet.isEmpty())
        assertEquals(listOf(movedToken), uniquePlan.ledger.pending.map { it.token })
        assertEquals(uniqueCurrent, uniquePlan.ledger.pending.single().target)

        // Two identical tasks with neither at the old position cannot be told apart.
        val a = page("p", 1, "Buy milk", "2026-01-02", "09:00")
        val b = page("p", 2, "Buy milk", "2026-01-02", "09:00")
        val ambiguous = planReminders(
            ReminderLedger(pending = listOf(LedgerEntry(movedToken, moved, 10_000L, AlarmMode.Exact))),
            "vault",
            page = SideRead.of(listOf(occ(a, 10_000L), occ(b, 10_000L))),
            personal = SideRead.Unreadable, mentions = SideRead.Unreadable,
            now = 20_000L, exactAllowed = true,
        )
        assertTrue(ambiguous.deliveries.isEmpty())
        assertTrue(ambiguous.alarmsToCancel.contains(movedToken))
        assertTrue(ambiguous.ledger.pending.none { it.token == movedToken })
        assertTrue(matchOccurrence(moved, listOf(occ(a, 10_000L), occ(b, 10_000L))) is TargetMatch.Ambiguous)

        // A moved task that is due still delivers once, at its new position.
        val duePlan = planReminders(
            ReminderLedger(pending = listOf(LedgerEntry(movedToken, moved, 10_000L, AlarmMode.Exact))),
            "vault",
            page = SideRead.of(listOf(occ(uniqueCurrent, 10_000L))),
            personal = SideRead.Unreadable, mentions = SideRead.Unreadable,
            now = 20_000L, exactAllowed = true,
        )
        assertEquals(listOf(movedToken), duePlan.deliveries.map { it.entry.token })
        assertEquals(uniqueCurrent, duePlan.deliveries.single().entry.target)
    }

    @Test
    fun completedReminderIsNotRetargetedToAnIdenticalCheckbox() {
        val original = page("p", 1, "Pay rent", "2026-01-02", "09:00")
        val surviving = page("p", 2, "Pay rent", "2026-01-02", "09:00")
        val token = reminderToken("vault", original)
        val done = occ(original, 10_000L).copy(checked = true)
        val live = occ(surviving, 10_000L)

        // The original index is a completed row: no match, never the unchecked duplicate.
        assertEquals(TargetMatch.None, matchOccurrence(original, listOf(done, live)))

        val pending = planReminders(
            ReminderLedger(pending = listOf(LedgerEntry(token, original, 10_000L, AlarmMode.Exact))),
            "vault",
            page = SideRead.of(listOf(done, live)),
            personal = SideRead.Unreadable, mentions = SideRead.Unreadable,
            now = 20_000L, exactAllowed = true,
        )
        assertTrue(pending.deliveries.isEmpty())
        assertEquals(listOf(token), pending.alarmsToCancel)
        assertTrue(pending.ledger.pending.isEmpty())

        val delivered = planReminders(
            ReminderLedger(delivered = listOf(LedgerEntry(token, original, 10_000L, AlarmMode.Exact))),
            "vault",
            page = SideRead.of(listOf(done, live)),
            personal = SideRead.Unreadable, mentions = SideRead.Unreadable,
            now = 20_000L, exactAllowed = true,
        )
        assertEquals(listOf(token), delivered.notificationsToCancel)
        assertTrue(delivered.ledger.delivered.isEmpty())
        // The surviving duplicate is past due too, so it is not armed again or given the old token.
        assertTrue(delivered.alarmsToSet.none { it.token == token })
        assertTrue(delivered.alarmsToSet.none { it.target == surviving })

        // A moved task with a completed or second identical row has an ambiguous history.
        val moved = matchOccurrence(original, listOf(done.copy(target = page("p", 0, "Pay rent", "2026-01-02", "09:00")), live))
        assertTrue(moved is TargetMatch.Ambiguous)
        assertEquals(TargetMatch.None, matchOccurrence(original, listOf(live).map { it.copy(checked = true) }))
    }

    @Test
    fun newOccurrenceNeverReusesATokenRetainedForAMovedTask() {
        val movedFromZero = page("p", 0, "Buy milk", "2026-01-02", "09:00")
        val retainedToken = reminderToken("vault", movedFromZero)
        val movedToOne = page("p", 1, "Buy milk", "2026-01-02", "09:00")
        val reusedZero = page("p", 0, "Buy milk", "2026-01-02", "09:00")
        val ledger = ReminderLedger(
            pending = listOf(LedgerEntry(retainedToken, movedToOne, 10_000L, AlarmMode.Exact)),
        )
        val plan = planReminders(
            ledger, "vault",
            page = SideRead.of(listOf(occ(reusedZero, 10_000L), occ(movedToOne, 10_000L))),
            personal = SideRead.Unreadable, mentions = SideRead.Unreadable,
            now = 1_000L, exactAllowed = true,
        )
        assertEquals(2, plan.ledger.pending.size)
        assertEquals(2, plan.ledger.pending.map { it.token }.toSet().size)
        assertTrue(plan.ledger.pending.any { it.token == retainedToken && it.target == movedToOne })
        assertTrue(plan.ledger.pending.any { it.target == reusedZero && it.token != retainedToken })
        assertEquals(1, plan.alarmsToSet.size)
        assertTrue(plan.alarmsToSet.single().target == reusedZero)
        assertTrue(plan.alarmsToSet.single().token != retainedToken)
    }

    @Test
    fun futureWindowSortsAndCapsAtSixty() {
        val targets = (0 until 61).map { own("t$it", null, 10_000L + it * 1_000L) }
        val side = SideRead.of(targets.map { occ(it, it.reminder) })
        val plan = planReminders(
            ReminderLedger(), "vault",
            page = SideRead.Unreadable, personal = side, mentions = SideRead.Unreadable,
            now = 1_000L, exactAllowed = true, force = true,
        )
        assertEquals(60, plan.ledger.pending.size)
        assertEquals(60, plan.alarmsToSet.size)
        assertFalse(plan.ledger.pending.any { it.target == targets.last() })
        assertEquals(targets.take(60).map { it.reminder }, plan.ledger.pending.map { it.stamp })

        val unsorted = planReminders(
            ReminderLedger(), "vault",
            page = SideRead.Unreadable,
            personal = SideRead.of(listOf(occ(targets[2], 5_000L), occ(targets[1], 3_000L))),
            mentions = SideRead.Unreadable,
            now = 1_000L, exactAllowed = true,
        )
        assertEquals(listOf(3_000L, 5_000L), unsorted.ledger.pending.map { it.stamp })
    }

    @Test
    fun disableCancelsEverythingAndForceReRegisters() {
        val target = own("a", null, 50_000L)
        val token = reminderToken("vault", target)
        val ledger = ReminderLedger(
            pending = listOf(LedgerEntry(token, target, 50_000L, AlarmMode.Exact)),
            delivered = listOf(LedgerEntry("delivered-token", own("b", null, 1_000L), 1_000L, AlarmMode.Exact)),
        )
        val disabled = planReminders(
            ledger, "vault",
            page = SideRead.Unreadable, personal = SideRead.of(listOf(occ(target, 50_000L))), mentions = SideRead.Unreadable,
            now = 10_000L, exactAllowed = true, enabled = false,
        )
        assertTrue(disabled.ledger.pending.isEmpty())
        assertTrue(disabled.ledger.delivered.isEmpty())
        assertEquals(listOf(token), disabled.alarmsToCancel)
        assertEquals(listOf("delivered-token"), disabled.notificationsToCancel)
        assertTrue(disabled.alarmsToSet.isEmpty())
        assertTrue(disabled.deliveries.isEmpty())

        val quiet = planReminders(
            ledger, "vault",
            page = SideRead.Unreadable, personal = SideRead.of(listOf(occ(target, 50_000L))), mentions = SideRead.Unreadable,
            now = 10_000L, exactAllowed = true, force = false,
        )
        assertTrue(quiet.alarmsToSet.isEmpty())
        val forced = planReminders(
            ledger, "vault",
            page = SideRead.Unreadable, personal = SideRead.of(listOf(occ(target, 50_000L))), mentions = SideRead.Unreadable,
            now = 10_000L, exactAllowed = true, force = true,
        )
        assertEquals(listOf(token), forced.alarmsToSet.map { it.token })

        val approximate = planReminders(
            ledger, "vault",
            page = SideRead.Unreadable, personal = SideRead.of(listOf(occ(target, 50_000L))), mentions = SideRead.Unreadable,
            now = 10_000L, exactAllowed = false,
        )
        assertEquals(AlarmMode.Approx, approximate.alarmsToSet.single().mode)
        assertEquals(AlarmMode.Approx, approximate.ledger.pending.single().mode)
    }

    @Test
    fun dateMentionsFireWithoutTaskOptInWhileTasksAreCancelled() {
        val mentionTarget = mention("daily", "2026-01-02", 50_000L, "m1")
        val ownTarget = own("task", null, 60_000L)
        val pageTarget = page("p", 0, "Task", "2026-01-02", "09:00")
        val ledger = ReminderLedger(
            pending = listOf(LedgerEntry(reminderToken("vault", ownTarget), ownTarget, 60_000L, AlarmMode.Exact)),
            delivered = listOf(LedgerEntry("page-shown", pageTarget, 10_000L, AlarmMode.Exact)),
        )
        val plan = planReminders(
            ledger, "vault",
            page = SideRead.of(listOf(occ(pageTarget, 70_000L))),
            personal = SideRead.of(listOf(occ(ownTarget, 60_000L))),
            mentions = SideRead.of(listOf(occ(mentionTarget, 50_000L))),
            now = 10_000L, exactAllowed = true, enabled = false,
        )
        assertTrue(plan.ledger.pending.any { it.target == mentionTarget })
        assertTrue(plan.alarmsToSet.any { it.target == mentionTarget })
        assertTrue(plan.ledger.pending.none { it.target == ownTarget || it.target == pageTarget })
        assertEquals(listOf(reminderToken("vault", ownTarget)), plan.alarmsToCancel)
        assertEquals(listOf("page-shown"), plan.notificationsToCancel)

        val blocked = planReminders(
            ledger, "vault",
            page = SideRead.of(listOf(occ(pageTarget, 70_000L))),
            personal = SideRead.of(listOf(occ(ownTarget, 60_000L))),
            mentions = SideRead.of(listOf(occ(mentionTarget, 50_000L))),
            now = 10_000L, exactAllowed = true, enabled = true, allowed = false,
        )
        assertTrue(blocked.ledger.pending.isEmpty())
        assertTrue(blocked.ledger.delivered.isEmpty())
    }

    @Test
    fun ledgerCodecRoundTripsAndTokensStayOpaque() {
        val targets = listOf(
            own("own", null, 123_456L),
            own("dated", "2026-01-02", 789_000L),
            page("page", 4, "Secret note text", "2026-01-02", "09:30"),
            mention("daily", "2026-01-02", 1_700_000_000_000L, "mention-id"),
        )
        val ledger = ReminderLedger(
            pending = targets.mapIndexed { index, target -> LedgerEntry(reminderToken("vault", target), target, 1_000L + index, AlarmMode.Exact) },
            delivered = listOf(LedgerEntry("delivered-token", targets[2], 500L, AlarmMode.Approx)),
        )
        assertEquals(ledger, decodeLedger(encodeLedger(ledger)))
        assertEquals(ReminderLedger(), decodeLedger(null))
        assertEquals(ReminderLedger(), decodeLedger(""))

        val token = reminderToken("vault", targets[2])
        assertEquals(token, reminderToken("vault", targets[2]))
        assertNotEquals(token, reminderToken("other", targets[2]))
        assertNotEquals(token, reminderToken("vault", page("page", 5, "Secret note text", "2026-01-02", "09:30")))
        assertFalse(token.contains("Secret"))
        assertFalse(token.contains("page"))
        assertEquals(22, token.length)
    }
}
