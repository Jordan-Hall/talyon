package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SetupStepsTest {
    private val fresh = SetupFacts(connected = false, rules = 0, channelsOn = 0, strategiesOn = 0, armed = false)

    @Test
    fun fourStepsInOrderForSomeoneWhoCopies() {
        val lines = SetupSteps.lines(fresh, FirstRunState().withWays(setOf(TradeWay.COPY)))
        assertEquals(listOf(SetupTarget.CONNECT, SetupTarget.RULES, SetupTarget.CHANNELS, SetupTarget.ARM), lines.map { it.target })
        assertTrue(lines.none { it.done })
        assertEquals("Pick a channel to follow", lines[2].title)
        assertEquals("No real trade is placed until then", lines[3].detail)
    }

    @Test
    fun eachStepIsDoneFromTheEnginesState() {
        val f = fresh.copy(connected = true, rules = 3, channelsOn = 1, armed = false)
        val lines = SetupSteps.lines(f, FirstRunState())
        assertEquals(listOf("Account connected", "3 rules in force", "Following 1 channel", "Arm the account when you are ready"), lines.map { it.title })
        assertEquals(listOf(true, true, true, false), lines.map { it.done })
        assertTrue(SetupSteps.shows(lines, FirstRunState()))
        val all = SetupSteps.lines(f.copy(armed = true), FirstRunState())
        assertFalse("gone once everything is done", SetupSteps.shows(all, FirstRunState()))
    }

    @Test
    fun rulesComeFromTheEngineNotTheGuidesNote() {
        // The guide noted rules on this phone, but the engine now has none: not done.
        val noted = FirstRunState().withRules()
        assertFalse(SetupSteps.lines(fresh.copy(rules = 0), noted).first { it.target == SetupTarget.RULES }.done)
        assertEquals("1 rule in force", SetupSteps.lines(fresh.copy(rules = 1), FirstRunState()).first { it.target == SetupTarget.RULES }.title)
        // An engine that could not be asked falls back on the note.
        assertTrue(SetupSteps.lines(fresh.copy(rules = null), noted).first { it.target == SetupTarget.RULES }.done)
        assertFalse(SetupSteps.lines(fresh.copy(rules = null), FirstRunState()).first { it.target == SetupTarget.RULES }.done)
    }

    @Test
    fun theSourceStepFollowsHowTheyTrade() {
        val strategies = SetupSteps.lines(fresh, FirstRunState().withWays(setOf(TradeWay.STRATEGIES)))
        assertEquals(SetupTarget.STRATEGIES, strategies[2].target)
        assertEquals("Turn on a strategy", strategies[2].title)
        val hand = SetupSteps.lines(fresh, FirstRunState().withWays(setOf(TradeWay.HAND)))
        assertEquals(listOf(SetupTarget.CONNECT, SetupTarget.RULES, SetupTarget.ARM), hand.map { it.target })
        val both = SetupSteps.lines(fresh.copy(channelsOn = 2, strategiesOn = 1), FirstRunState().withWays(setOf(TradeWay.COPY, TradeWay.STRATEGIES)))
        assertEquals("Following 2 channels and 1 strategy", both[2].title)
    }

    @Test
    fun keepRunningOnlyWhereThePhoneHostsTheEngine() {
        val lines = SetupSteps.lines(fresh.copy(connected = true, needsKeepRunning = true), FirstRunState())
        assertEquals(SetupTarget.KEEP_RUNNING, lines[1].target)
        assertEquals(5, lines.size)
    }

    @Test
    fun closingHidesIt() {
        val lines = SetupSteps.lines(fresh, FirstRunState())
        assertFalse(SetupSteps.shows(lines, FirstRunState().dismiss()))
    }
}
