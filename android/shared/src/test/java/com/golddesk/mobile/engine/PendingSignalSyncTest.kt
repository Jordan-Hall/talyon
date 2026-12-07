package com.golddesk.mobile.engine

import com.golddesk.mobile.data.CoreLeg
import com.golddesk.mobile.data.CorePending
import com.golddesk.mobile.data.CorePlan
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PendingSignalSyncTest {
    private fun pending(
        id: String,
        symbol: String = "XAUUSD",
        side: String = "buy",
        entry: Double = 2650.0,
        stop: Double = 2640.0,
        targets: List<Double> = listOf(2670.0),
        riskCash: Double = 25.0,
        opposite: List<Long> = emptyList(),
    ) = CorePending(
        id = id,
        channelId = 1001L,
        channel = "Alpha Desks",
        messageId = 42L,
        plan = CorePlan(
            symbol = symbol,
            side = side,
            legs = listOf(CoreLeg(entry = entry, volume = 0.02)),
            stop = stop,
            targets = targets,
            riskCash = riskCash,
        ),
        opposite = opposite,
    )

    @Test
    fun reconcileNotifiesMissedPendingSignalsExactlyOnce() {
        val tracker = PendingSignalTracker()
        val p1 = pending("sig-1-10")
        val p2 = pending("sig-1-11", side = "sell")

        // First poll discovers two pending signals whose SSE events were missed.
        val first = tracker.reconcile(listOf(p1, p2))
        assertEquals(listOf("sig-1-10", "sig-1-11"), first.toNotify.map { it.id })
        assertTrue(first.toCancel.isEmpty())

        // Second poll with the same pending signals does not re-notify.
        val second = tracker.reconcile(listOf(p1, p2))
        assertTrue(second.toNotify.isEmpty())
        assertTrue(second.toCancel.isEmpty())
    }

    @Test
    fun claimPreventsDuplicateBetweenLiveStreamAndReconcile() {
        val tracker = PendingSignalTracker()
        val p1 = pending("sig-1-20")

        // Live SSE event claims first -> true; second claim (e.g. DeskApp) -> false.
        assertTrue(tracker.claim("sig-1-20"))
        assertFalse(tracker.claim("sig-1-20"))

        // Subsequent reconcile sees p1 already claimed -> no duplicate notification.
        val plan = tracker.reconcile(listOf(p1))
        assertTrue(plan.toNotify.isEmpty())
        assertTrue(plan.toCancel.isEmpty())
    }

    @Test
    fun aSignalArrivingDuringAFetchIsNotCancelledByTheOlderList() {
        val tracker = PendingSignalTracker()
        val since = tracker.mark()
        // While the pending list is being fetched, the live stream claims a new signal.
        assertTrue(tracker.claim("sig-1-50"))
        // The list was read before it arrived, so it is missing: keep it.
        val plan = tracker.reconcile(emptyList(), since)
        assertTrue(plan.toCancel.isEmpty())
        // A list fetched after it, still without it, means it resolved.
        val later = tracker.reconcile(emptyList(), tracker.mark())
        assertEquals(listOf("sig-1-50"), later.toCancel)
    }

    @Test
    fun resolvedOrExpiredSignalsAreCancelledAndNeverReNotified() {
        val tracker = PendingSignalTracker()
        val p1 = pending("sig-1-30")
        val p2 = pending("sig-1-31")

        tracker.reconcile(listOf(p1, p2))

        // p1 was approved/expired on the engine -> reconcile cancels p1's notification.
        val after = tracker.reconcile(listOf(p2))
        assertTrue(after.toNotify.isEmpty())
        assertEquals(listOf("sig-1-30"), after.toCancel)

        // Even if a stale response briefly includes p1 again, it does not re-notify.
        val stale = tracker.reconcile(listOf(p1, p2))
        assertTrue(stale.toNotify.isEmpty())
    }

    @Test
    fun persistedNotifiedIdsSurviveRestartWithoutReBuzzingOldSignals() {
        val firstSession = PendingSignalTracker()
        val p1 = pending("sig-1-40")
        firstSession.reconcile(listOf(p1))

        val restored = PendingSignalTracker(initialNotified = firstSession.snapshotNotified())
        val p2 = pending("sig-1-41")
        val plan = restored.reconcile(listOf(p1, p2))
        assertEquals(listOf("sig-1-41"), plan.toNotify.map { it.id })
    }

    @Test
    fun markResolvedRemovesFromActiveAndBlocksStaleReNotify() {
        val tracker = PendingSignalTracker()
        assertTrue(tracker.claim("sig-1-50"))
        tracker.markResolved("sig-1-50")
        assertFalse(tracker.claim("sig-1-50"))
        val plan = tracker.reconcile(emptyList())
        assertTrue(plan.toCancel.isEmpty())
    }

    @Test
    fun trimsOldIdsWhilePreservingCurrentlyActivePending() {
        val tracker = PendingSignalTracker(maxStored = 3)
        tracker.claim("old-1")
        tracker.markResolved("old-1")
        tracker.claim("old-2")
        tracker.markResolved("old-2")
        tracker.claim("active-1")
        tracker.claim("active-2")
        tracker.claim("active-3")
        val snap = tracker.snapshotNotified().toSet()
        assertTrue("active-1" in snap)
        assertTrue("active-2" in snap)
        assertTrue("active-3" in snap)
        assertTrue(snap.size <= 3)
    }

    @Test
    fun headlineAndSummaryFormatCleanly() {
        val p = pending("sig-1-60", symbol = "XAUUSD", side = "buy", entry = 2650.0, stop = 2640.0, targets = listOf(2670.0), opposite = listOf(99L))
        assertEquals("Gold buy", PendingSignalTracker.headlineFor(p))
        val summary = PendingSignalTracker.summaryFor(p)
        assertTrue(summary.contains("BUY XAUUSD @ 2650.00"))
        assertTrue(summary.contains("Stop 2640.00"))
        assertTrue(summary.contains("Target 2670.00"))
        assertTrue(summary.contains("closes 1 opposite open trade first"))
    }
}
