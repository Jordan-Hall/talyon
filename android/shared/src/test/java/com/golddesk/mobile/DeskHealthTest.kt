package com.golddesk.mobile

import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.CoreTick
import com.golddesk.mobile.data.EngineStatus
import com.golddesk.mobile.ui.IssueAction
import com.golddesk.mobile.ui.Tone
import com.golddesk.mobile.ui.checkAgainWords
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import com.golddesk.mobile.ui.deskIssues
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class DeskHealthTest {
    private val now = 1_000_000_000L
    private fun state(
        armed: Boolean = true,
        up: Boolean = true,
        positions: List<CorePosition> = emptyList(),
        uncertain: List<String> = emptyList(),
        brokerError: String? = null,
    ) = CoreState(login = 1, engine = EngineStatus(armed = armed, transportUp = up, uncertain = uncertain, brokerError = brokerError), positions = positions)
    private fun gold(sl: Double = 2300.0) = CorePosition(ticket = 7, symbol = "XAUUSD", sl = sl)
    private val fresh = mapOf("XAUUSD" to CoreTick("XAUUSD", now - 1_000, 2350.0, 2350.3))

    @Test
    fun aHealthyArmedDeskHasNothingToSay() {
        assertEquals(emptyList<Any>(), deskIssues(true, true, state(positions = listOf(gold())), fresh, now))
    }

    @Test
    fun noEngineIsAnAlarm() {
        val issues = deskIssues(false, false, null, emptyMap(), now)
        assertEquals(Tone.ALARM, issues.single().tone)
    }

    @Test
    fun aTradeWithoutAStopNeverCoversDisarmed() {
        val issues = deskIssues(true, true, state(armed = false, positions = listOf(gold(sl = 0.0))), emptyMap(), now)
        assertEquals("Disarmed with trades open", issues.first().title)
        assertTrue(issues.any { it.title.startsWith("No stop") })
    }

    @Test
    fun brokerDownOutranksEverythingElse() {
        val issues = deskIssues(true, true, state(armed = false, up = false, positions = listOf(gold(sl = 0.0))), emptyMap(), now)
        assertEquals("Broker link down", issues.first().title)
        assertTrue(issues.any { it.title.startsWith("No stop") })
        assertTrue(issues.any { it.title == "Disarmed with trades open" && it.tone == Tone.CAUTION })
        // Both are put right in Accounts, so a tap opens it.
        assertEquals(setOf("Broker link down", "Disarmed with trades open"), issues.filter { it.opensAccounts }.map { it.title }.toSet())
    }

    @Test
    fun aRefusedBrokerLoginNamesTheRefusalInsteadOfGenericLinkDown() {
        val refused = deskIssues(
            true,
            true,
            state(
                armed = false,
                up = false,
                brokerError = "transport unavailable: login refused; check the account number, password and server (authentication rejected with status 1001)",
            ),
            emptyMap(),
            now,
        ).first()
        assertEquals(Tone.ALARM, refused.tone)
        assertEquals("Broker login refused", refused.title)
        assertTrue(refused.detail, "status 1001" in refused.detail && "transport unavailable:" !in refused.detail)
        assertTrue(refused.opensAccounts)

        val unreachable = deskIssues(
            true,
            true,
            state(armed = false, up = false, brokerError = "transport unavailable: cannot reach the broker"),
            emptyMap(),
            now,
        ).first()
        assertEquals("Broker link down", unreachable.title)
        assertTrue(unreachable.detail, "cannot reach the broker" in unreachable.detail)
    }

    @Test
    fun aStalePriceIsOnlyRaisedWhereThereIsMoneyOnIt() {
        val old = mapOf("XAUUSD" to CoreTick("XAUUSD", now - 3_600_000, 1.0, 1.0), "BTCUSD" to CoreTick("BTCUSD", now - 9_000_000, 1.0, 1.0))
        val issues = deskIssues(true, true, state(positions = listOf(gold())), old, now) { if (it == "XAUUSD") "Gold" else it }
        assertEquals(listOf("Gold price 60 min old"), issues.map { it.title })
    }

    /** 30 Nov: the daily close raised a warning that could not be closed. */
    @Test
    fun aRoutineCloseIsAQuietNoticeThatCanBeClosed() {
        fun at(iso: String, sym: String): com.golddesk.mobile.ui.DeskIssue {
            val ms = java.time.Instant.parse(iso).toEpochMilli()
            val old = mapOf(sym to CoreTick(sym, ms - 600_000, 1.0, 1.0))
            return deskIssues(true, true, state(positions = listOf(CorePosition(ticket = 7, symbol = sym, sl = 1.0))), old, ms).single()
        }
        val shut = at("2026-11-30T22:10:00Z", "NAS100")
        assertEquals(Tone.OK, shut.tone)
        assertTrue(shut.title, shut.title.startsWith("NAS100 closed until "))
        assertTrue(shut.closeKey!!.endsWith("2026-11-30T23:00:00Z"))
        // Trading hours, and a market that never shuts: a real warning, closable until a new price.
        val stale = at("2026-11-30T15:00:00Z", "NAS100")
        assertEquals(Tone.CAUTION, stale.tone)
        assertTrue(stale.closeKey != null)
        assertEquals(Tone.CAUTION, at("2026-11-28T12:00:00Z", "BTCUSD").tone)
        // FX has no daily break, and opens an hour before gold on Sunday.
        assertEquals(Tone.CAUTION, at("2026-11-30T22:10:00Z", "GBPCAD").tone)
        assertTrue(at("2026-11-28T12:00:00Z", "GBPCAD.r").closeKey!!.endsWith("2026-11-29T22:00:00Z"))
        assertEquals(Tone.OK, at("2026-11-27T22:30:00Z", "XAUUSD").tone)
        // Just reopened: a moment for the first price.
        assertEquals(Tone.OK, at("2026-11-30T23:01:00Z", "NAS100").tone)
        assertEquals(Tone.CAUTION, at("2026-11-30T23:03:00Z", "NAS100").tone)
    }

    @Test
    fun aRealFaultCannotBeClosed() {
        val issues = deskIssues(true, true, state(armed = false, up = false, positions = listOf(gold(sl = 0.0))), fresh, now)
        assertTrue(issues.isNotEmpty() && issues.all { it.closeKey == null })
    }

    @Test
    fun disarmedWithNothingOpenIsQuiet() {
        assertEquals(Tone.OK, deskIssues(true, true, state(armed = false), emptyMap(), now).single().tone)
    }

    @Test
    fun unconfirmedCommandsAreCounted() {
        val issues = deskIssues(true, true, state(uncertain = listOf("a-trail-1", "b-close-2")), emptyMap(), now)
        assertEquals("2 commands not confirmed", issues.single().title)
    }

    /** 11 Nov: the owner could only wait. The banner now asks the broker again on a tap. */
    @Test
    fun anUnconfirmedCommandOffersCheckAgain() {
        val issue = deskIssues(true, true, state(uncertain = listOf("manual:abc")), emptyMap(), now).single()
        assertEquals(IssueAction.CHECK_AGAIN, issue.action)
        assertEquals("Check again", issue.action!!.label)
        assertEquals("Checking…", issue.action!!.busyLabel)
    }

    @Test
    fun otherIssuesOfferNoCheckAgain() {
        assertTrue(deskIssues(true, true, state(armed = false, up = false), emptyMap(), now).all { it.action == null })
        // Settled: the banner and its button are gone by themselves.
        assertTrue(deskIssues(true, true, state(), emptyMap(), now).isEmpty())
        assertNull(deskIssues(true, true, state(armed = false), emptyMap(), now).single().action)
    }

    @Test
    fun checkAgainSaysWhetherAnythingSettled() {
        val settled = checkAgainWords(buildJsonObject { put("core_resolved", 1); put("journal_resolved", 1) })
        assertTrue(settled, settled.startsWith("Settled"))
        val waiting = checkAgainWords(buildJsonObject { put("core_resolved", 0); put("journal_resolved", 0) })
        assertTrue(waiting, waiting.startsWith("Still waiting") && waiting.contains("10 minutes"))
        // An engine that answers in another shape is still waiting, never "settled".
        assertTrue(checkAgainWords(buildJsonObject { }).startsWith("Still waiting"))
    }
}
