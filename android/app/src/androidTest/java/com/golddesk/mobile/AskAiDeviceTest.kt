package com.golddesk.mobile

import android.util.Log
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.engine.EdgeAiEngine
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith

/** Ask AI on a phone, through the real native core and the bundled models. Nothing is placed and no account is needed. */
@RunWith(AndroidJUnit4::class)
class AskAiDeviceTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext
    private val now = System.currentTimeMillis() / 1000L / 900L * 900L

    private fun bars(from: Double, lastOpen: Long) = (0 until 240).map { i ->
        val p = from * (1 + 0.004 * kotlin.math.sin(i / 9.0))
        EdgeAiEngine.BarInput(lastOpen - (239 - i) * 900L, p, p * 1.001, p * 0.999, p * 1.0003, 12.0)
    }

    private fun ask(words: String, priceAgeSec: Long? = 2L, account: CoreState? = null) = runBlocking {
        EdgeAiEngine.routeOnDevice(context, "BTCUSD", "M15", bars(90_000.0, now), words, 500.0, 480.0, priceAgeSec, account)
            .also { Log.i("AskAi", "$words | ${it.intent} | ${it.action} | ${it.answer} | ${it.chartActions.size} lines") }
    }

    @Test fun everyKindOfQuestionIsAnsweredByTheNativeCore() {
        val asked = mapOf(
            "Mark support and resistance" to "Above", "mark sport and resistance" to "Above", "What lot size fits my account?" to "Risk at most",
            "Should I buy bitcoin right now?" to "can't tell you to buy or sell", "Where should I enter?" to "can't tell you to buy or sell",
            "Where should I put my stop loss?" to "ordinary movement", "How's bitcoin doing?" to "last 20", "What's the price?" to "newest",
            "What's the trend?" to "20-candle average", "What is a spread?" to "gap between", "Is there any news?" to "calendar",
            "I lost three in a row, what now?" to "your own limits", "Which of your strategies works best?" to "None of our models",
            "tell me a joke" to "I can't answer",
        )
        val replies = asked.map { (words, part) ->
            val v = ask(words)
            assertTrue("$words: ${v.answer}", part in v.answer)
            assertEquals(words, "WAIT", v.action)
            for (call in listOf("Verified", "bias", "lean", "WAIT")) assertFalse("$words: ${v.answer}", call in v.answer)
            v.answer
        }
        // Only the misheard question repeats another's answer.
        assertEquals(asked.size - 1, replies.toSet().size)
        assertTrue(ask("Mark support and resistance").chartActions.size > 3)
    }

    @Test fun aTradeIsAnsweredFromTheAccountAndOldPricesSayTheirAge() {
        val account = CoreState(currency = "USD", equity = 500.0, positions = listOf(
            CorePosition(ticket = 1, symbol = "BTCUSD", side = "buy", volume = 0.01, priceOpen = 89_000.0, sl = 88_000.0, tp = 95_000.0, profit = 10.0)))
        val live = ask("Should I close my trade?", account = account).answer
        for (part in listOf("Your buy on BTCUSD from 89,000.00 is at 10.00 USD", "The decision is yours")) assertTrue(live, part in live)
        val old = ask("Should I close my trade?", 43_200L, account).answer
        assertTrue(old, "about 12 hours ago" in old && "was at 10.00 USD" in old)
        for (words in listOf("What's the price?", "What's the trend?", "Mark support and resistance")) assertTrue("about 12 hours ago" in ask(words, 43_200L).answer)
    }
}
