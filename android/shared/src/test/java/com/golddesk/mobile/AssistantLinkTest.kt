package com.golddesk.mobile

import com.golddesk.mobile.ui.AssistantLink
import com.golddesk.mobile.ui.AssistantLink.Result
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AssistantLinkTest {
    @Test
    fun spokenWordsGoToTheReaderUnchanged() {
        assertEquals(Result.Ask("buy 0.02 lots of gold"), AssistantLink.from(null, "buy 0.02 lots of gold", null))
        assertEquals(Result.Ask("show my gold positions"), AssistantLink.from("show my gold positions", null, "chart"))
    }

    @Test
    fun wordsAreOneLineAndCapped() {
        assertEquals(Result.Ask("gold m15 add vwap"), AssistantLink.from(null, "  gold\n\tm15   add\u0000 vwap ", null))
        assertEquals(AssistantLink.MAX_WORDS, (AssistantLink.from("x".repeat(1000), null, null) as Result.Ask).words.length)
        assertNull(AssistantLink.clean("   \n "))
    }

    @Test
    fun readOnlyFeaturesBecomeWordsTheReaderKnows() {
        assertEquals(Result.Ask("show my positions"), AssistantLink.from(null, null, "Open Positions"))
        assertEquals(Result.Ask("show my trade history"), AssistantLink.from(null, null, "today's result"))
        assertEquals(Result.Ask("read the market"), AssistantLink.from(null, null, "Market notes"))
    }

    @Test
    fun screensOpenByName() {
        assertEquals(Result.Screen("today"), AssistantLink.from(null, null, "armed"))
        assertEquals(Result.Screen("chart"), AssistantLink.from(null, "", "Chart"))
    }

    @Test
    fun anythingElseDoesNothing() {
        assertEquals(Result.Nothing, AssistantLink.from(null, null, null))
        assertEquals(Result.Nothing, AssistantLink.from("", " ", "close everything"))
    }

    @Test
    fun noFeatureCarriesAnOrder() {
        // Orders only ever come as words, through the reader and the app's confirmation; no feature names one.
        for (f in listOf("buy", "sell", "close", "breakeven", "partial", "close all")) assertEquals(Result.Nothing, AssistantLink.from(null, null, f))
    }
}
