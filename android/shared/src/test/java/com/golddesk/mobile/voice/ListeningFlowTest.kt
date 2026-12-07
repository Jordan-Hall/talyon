package com.golddesk.mobile.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ListeningFlowTest {
    private fun run(vararg events: MicEvent, from: MicPanel = MicPanel.Idle): MicPanel = events.fold(from, ListeningFlow::next)

    @Test fun listeningThenWordsFillsTheBox() {
        assertEquals(MicPanel.Listening(), run(MicEvent.Started))
        assertEquals(MicPanel.Listening("buy gold"), run(MicEvent.Started, MicEvent.Partial(" buy gold ")))
        assertEquals(MicPanel.Filled("buy gold 0.02 lots"), run(MicEvent.Started, MicEvent.Partial("buy gold"), MicEvent.Heard("buy gold 0.02 lots ")))
    }

    @Test fun theOfflineModelWorksOutTheWordsAfterTheMicCloses() {
        val closed = run(MicEvent.Started, MicEvent.Closed)
        assertEquals(MicPanel.Recognising, closed)
        assertTrue(closed.covers)
        // Late partial words do not bring the waves back.
        assertEquals(MicPanel.Recognising, ListeningFlow.next(closed, MicEvent.Partial("gold")))
        assertEquals(MicPanel.Filled("Gold M15"), ListeningFlow.next(closed, MicEvent.Heard("Gold M15")))
    }

    @Test fun problemsShowInThePanelUntilDismissed() {
        val p = run(MicEvent.Started, MicEvent.Closed, MicEvent.Failed(ListeningFlow.NOT_CAUGHT))
        assertEquals(MicPanel.Problem(ListeningFlow.NOT_CAUGHT), p)
        assertTrue(p.covers)
        assertEquals(MicPanel.Idle, ListeningFlow.next(p, MicEvent.Dismissed))
        assertEquals(MicPanel.Listening(), ListeningFlow.next(p, MicEvent.Started))
    }

    @Test fun aRefusedPermissionShowsBeforeTheMicEverOpened() {
        assertEquals(MicPanel.Problem("Allow the microphone"), run(MicEvent.Failed("Allow the microphone")))
    }

    @Test fun nothingHeardIsAProblemNotAnEmptyBox() {
        assertEquals(MicPanel.Problem(ListeningFlow.NOT_CAUGHT), run(MicEvent.Started, MicEvent.Heard("  ")))
    }

    @Test fun cancelGoesAtOnceAndLateWordsAreDropped() {
        assertEquals(MicPanel.Idle, run(MicEvent.Started, MicEvent.Cancelled))
        assertEquals(MicPanel.Idle, run(MicEvent.Started, MicEvent.Closed, MicEvent.Cancelled))
        assertEquals(MicPanel.Idle, run(MicEvent.Started, MicEvent.Cancelled, MicEvent.Heard("buy"), MicEvent.Partial("buy"), MicEvent.Closed))
    }

    @Test fun onlyListeningWorkingAndProblemsCoverTheBox() {
        assertFalse(MicPanel.Idle.covers)
        assertFalse(MicPanel.Filled("x").covers)
        assertTrue(MicPanel.Listening().covers)
        assertTrue(MicPanel.Recognising.covers)
        assertTrue(MicPanel.Problem("x").covers)
    }

    @Test fun dismissingWhileListeningChangesNothing() {
        assertEquals(MicPanel.Listening(), run(MicEvent.Started, MicEvent.Dismissed))
        assertEquals(MicPanel.Idle, run(MicEvent.Started, MicEvent.Heard("x"), MicEvent.Dismissed))
    }
}
