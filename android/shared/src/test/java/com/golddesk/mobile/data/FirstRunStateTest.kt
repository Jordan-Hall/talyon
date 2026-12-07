package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FirstRunStateTest {
    @Test fun keepingItRunningIsOfferedOnlyAfterAConnect() {
        val s = FirstRunState()
        assertEquals(FirstRunStep.HOW_YOU_TRADE, s.next(FirstRunStep.CONNECT, connected = false))
        assertEquals(FirstRunStep.KEEP_RUNNING, s.next(FirstRunStep.CONNECT, connected = true))
        assertEquals(FirstRunStep.CONNECT, s.next(FirstRunStep.WELCOME, connected = false))
        assertNull(s.next(FirstRunStep.ASSISTANT, connected = true))
    }

    @Test fun theBrandAccountComesBeforeMt5OnBrandsWithOne() {
        val s = FirstRunState()
        assertEquals(FirstRunStep.ACCOUNT, s.next(FirstRunStep.WELCOME, connected = false, brand = true))
        assertEquals(FirstRunStep.CONNECT, s.next(FirstRunStep.ACCOUNT, connected = false, brand = true))
        assertEquals(FirstRunStep.ACCOUNT, s.steps(brand = true)[1])
        assertFalse(FirstRunStep.ACCOUNT in s.steps())
        assertFalse(FirstRunStep.ACCOUNT in s.steps(secondAccount = true, brand = true))
        assertFalse(s.skip(FirstRunStep.WELCOME).skip(FirstRunStep.CONNECT).skip(FirstRunStep.HOW_YOU_TRADE).skip(FirstRunStep.RULES)
            .skip(FirstRunStep.ASSISTANT).finished(connected = false, brand = true))
    }

    @Test fun aSecondAccountGoesThroughConnectAndRulesOnly() {
        val s = FirstRunState()
        assertEquals(listOf(FirstRunStep.CONNECT, FirstRunStep.RULES), s.steps(secondAccount = true))
        assertEquals(FirstRunStep.RULES, s.next(FirstRunStep.CONNECT, connected = true, secondAccount = true))
        assertNull(s.next(FirstRunStep.RULES, connected = true, secondAccount = true))
    }

    @Test fun skippingAndCompletingAreTracked() {
        var s = FirstRunState().skip(FirstRunStep.CONNECT)
        assertTrue(FirstRunStep.CONNECT in s.skipped)
        s = s.complete(FirstRunStep.CONNECT)
        assertTrue(FirstRunStep.CONNECT in s.done)
        assertFalse(FirstRunStep.CONNECT in s.skipped)
        assertEquals(s, s.skip(FirstRunStep.CONNECT))
    }

    @Test fun finishedMeansEveryOfferedStepIsDoneOrSkipped() {
        var s = FirstRunState()
        for (step in FirstRunState().steps().filter { it != FirstRunStep.KEEP_RUNNING }) {
            assertFalse(s.finished(connected = false))
            s = s.skip(step)
        }
        assertTrue(s.finished(connected = false))
        assertFalse(s.finished(connected = true))
        assertTrue(s.skip(FirstRunStep.KEEP_RUNNING).finished(connected = true))
    }

    @Test fun theChecklistShowsUntilEverythingIsDoneOrClosed() {
        val s = FirstRunState()
        assertEquals(4, s.todo(connected = false, keepRunning = false).size)
        assertTrue(s.showChecklist(connected = false, keepRunning = false))
        val all = s.withWays(setOf(TradeWay.COPY)).withRules()
        assertTrue(all.showChecklist(connected = true, keepRunning = false))
        assertEquals(listOf(SetupItem.KEEP_RUNNING), all.todo(connected = true, keepRunning = false))
        assertFalse(all.showChecklist(connected = true, keepRunning = true))
        assertFalse(s.dismiss().showChecklist(connected = false, keepRunning = false))
    }

    @Test fun keepingItRunningIsAlwaysOnTheChecklist() {
        val hand = FirstRunState().withWays(setOf(TradeWay.HAND))
        assertTrue(SetupItem.KEEP_RUNNING in hand.items())
        assertTrue(SetupItem.KEEP_RUNNING in hand.withWays(setOf(TradeWay.HAND, TradeWay.COPY)).items())
        assertTrue(SetupItem.KEEP_RUNNING in FirstRunState().items())
    }

    @Test fun addingRulesTicksTheStepAndTheItem() {
        val s = FirstRunState().skip(FirstRunStep.RULES).withRules()
        assertTrue(s.isDone(SetupItem.RULES, connected = false, keepRunning = false))
        assertTrue(FirstRunStep.RULES in s.done)
        assertFalse(FirstRunStep.RULES in s.skipped)
    }

    @Test fun itSurvivesBeingStoredAsText() {
        val s = FirstRunState().complete(FirstRunStep.CONNECT).skip(FirstRunStep.ASSISTANT)
            .withWays(setOf(TradeWay.COPY, TradeWay.HAND)).withRules().dismiss()
        assertEquals(s, FirstRunState.parse(s.serialise()))
        assertEquals(FirstRunState(), FirstRunState.parse(FirstRunState().serialise()))
        assertEquals(FirstRunState(), FirstRunState.parse(null))
        assertEquals(FirstRunState(), FirstRunState.parse("nonsense;done=bogus"))
    }

    @Test fun onlyAFreshInstallOpensTheGuideByItself() {
        assertTrue(FirstRunState.isFreshInstall(null, onboarded = false, accountCount = 0, deskConfigured = false))
        assertFalse(FirstRunState.isFreshInstall(null, onboarded = true, accountCount = 0, deskConfigured = false))
        assertFalse(FirstRunState.isFreshInstall(null, onboarded = false, accountCount = 1, deskConfigured = false))
        assertFalse(FirstRunState.isFreshInstall(null, onboarded = false, accountCount = 0, deskConfigured = true))
        assertFalse(FirstRunState.isFreshInstall(FirstRunState().serialise(), onboarded = false, accountCount = 0, deskConfigured = false))
    }

    @Test fun anExistingUserIsNeverSentThroughIt() {
        assertFalse(FirstRunState.opensOnLaunch(null, onboarded = true, accountCount = 2, deskConfigured = false))
        assertFalse(FirstRunState.opensOnLaunch(null, onboarded = false, accountCount = 0, deskConfigured = true))
    }

    @Test fun aGuideLeftBeforeConnectingOpensAgainUntilFinished() {
        val left = FirstRunState().complete(FirstRunStep.WELCOME).serialise()
        assertTrue(FirstRunState.opensOnLaunch(left, onboarded = false, accountCount = 0, deskConfigured = false))
        val all = FirstRunStep.entries.fold(FirstRunState()) { s, step -> s.skip(step) }.serialise()
        assertFalse(FirstRunState.opensOnLaunch(all, onboarded = false, accountCount = 0, deskConfigured = false))
        assertFalse(FirstRunState.opensOnLaunch(left, onboarded = false, accountCount = 1, deskConfigured = false))
    }
}
