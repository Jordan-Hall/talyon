package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class AssistantPagesTest {
    private val order = AssistantReading.Action(AssistantAction.PrepareOrder(true, null, 0.02, 3940.0, null, null), "Buy gold 0.02 lots, stop 3940")
    private val unknown = AssistantReading.Unknown(AssistantModels.UNKNOWN_WORDS)

    @Test fun eachMainScreenNamesItsPage() {
        assertEquals(AssistantPage.TODAY, AssistantPages.of(Screen.Home))
        assertEquals(AssistantPage.CHART, AssistantPages.of(Screen.Chart))
        assertEquals(AssistantPage.TRADES, AssistantPages.of(Screen.Positions))
        assertEquals(AssistantPage.HISTORY, AssistantPages.of(Screen.History))
        assertEquals(AssistantPage.SIGNALS, AssistantPages.of(Screen.Signals))
        assertEquals(AssistantPage.STRATEGIES, AssistantPages.of(Screen.Strategies))
        assertEquals(AssistantPage.RULES, AssistantPages.of(Screen.Rules))
        assertEquals(AssistantPage.ALERTS, AssistantPages.of(Screen.Alerts))
        assertEquals(AssistantPage.CALENDAR, AssistantPages.of(Screen.Calendar))
        assertEquals(AssistantPage.OTHER, AssistantPages.of(Screen.Settings))
    }

    @Test fun onTradeManagementUnreadWordsGoToTheRulesFlowAsSaid() {
        val r = AssistantPages.route(AssistantPage.RULES, unknown, "  stop me after two losses in a row ")
        assertEquals(AssistantReading.Action(AssistantAction.StartRule("stop me after two losses in a row"), "Start a rule: stop me after two losses in a row"), r)
    }

    @Test fun anAddARuleReadingOnTradeManagementIsKept() {
        val start = AssistantReading.Action(AssistantAction.StartRule("never risk more than 1% a trade"), "Start a rule: never risk more than 1% a trade")
        assertSame(start, AssistantPages.route(AssistantPage.RULES, start, "add a rule never risk more than 1% a trade"))
    }

    @Test fun tooShortToBeARuleStaysUnread() {
        assertSame(unknown, AssistantPages.route(AssistantPage.RULES, unknown, "hm"))
    }

    @Test fun otherPagesLeaveUnreadWordsUnread() {
        for (page in AssistantPage.values().filter { it != AssistantPage.RULES }) {
            assertSame(page.name, unknown, AssistantPages.route(page, unknown, "stop me after two losses in a row"))
        }
    }

    @Test fun ordersAndQuestionsAreNeverRerouted() {
        val ask = AssistantReading.Ask("What size?", null)
        for (page in AssistantPage.values()) {
            assertSame(page.name, order, AssistantPages.route(page, order, "buy gold 0.02 lots stop 3940"))
            assertSame(page.name, ask, AssistantPages.route(page, ask, "buy gold stop 3940"))
        }
    }

    @Test fun theButtonIsOfferedOnMainScreensButNotTheChartOrSetUp() {
        for (s in listOf(Screen.Home, Screen.Positions, Screen.History, Screen.Signals, Screen.Strategies, Screen.Rules, Screen.Alerts, Screen.Calendar, Screen.Settings)) {
            assertTrue(s.toString(), AssistantPages.offeredOn(s))
        }
        assertFalse(AssistantPages.offeredOn(Screen.Chart))
        assertFalse(AssistantPages.offeredOn(Screen.Onboarding))
        assertFalse(AssistantPages.offeredOn(Screen.FirstRun()))
    }

    @Test fun theButtonHidesWhileAnythingIsOpenOverThePage() {
        fun shown(
            screen: Screen = Screen.Rules, supported: Boolean = true, engine: Boolean = true, open: Boolean = false,
            drawer: Boolean = false, focused: Boolean = true, keyboard: Boolean = false,
        ) = AssistantPages.buttonShown(screen, supported, engine, open, drawer, focused, keyboard)
        assertTrue(shown())
        assertFalse("engine cannot read requests", shown(supported = false))
        assertFalse("no engine", shown(engine = false))
        assertFalse("assistant open", shown(open = true))
        assertFalse("drawer open", shown(drawer = true))
        assertFalse("a sheet or dialog has the focus", shown(focused = false))
        assertFalse("keyboard up", shown(keyboard = true))
        assertFalse("chart", shown(screen = Screen.Chart))
    }

    @Test fun placeholdersAndHintsFollowThePage() {
        assertEquals(AssistantPages.DEFAULT_PLACEHOLDER, AssistantPages.placeholder(AssistantPage.TODAY))
        assertEquals(AssistantPages.DEFAULT_PLACEHOLDER, AssistantPages.placeholder(AssistantPage.CHART))
        assertEquals("Never risk more than 1% a trade", AssistantPages.placeholder(AssistantPage.RULES))
        assertTrue(AssistantPages.hint(AssistantPage.RULES)!!.contains("Add rules"))
        assertNull(AssistantPages.hint(AssistantPage.TODAY))
    }
}
