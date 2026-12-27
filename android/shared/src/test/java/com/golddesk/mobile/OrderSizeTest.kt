package com.golddesk.mobile

import com.golddesk.mobile.data.CoreSpec
import com.golddesk.mobile.data.OrderSize
import com.golddesk.mobile.data.QuickTradeDefaults
import com.golddesk.mobile.data.QuickTradeStore
import com.golddesk.mobile.data.Sizing
import com.golddesk.mobile.data.quickTradePlan
import com.golddesk.mobile.paper.MemoryPrefs
import com.golddesk.mobile.ui.canStep
import com.golddesk.mobile.ui.lotsAfter
import com.golddesk.mobile.ui.stepped
import com.golddesk.mobile.ui.typedSizeProblem
import com.golddesk.mobile.ui.withSize
import com.golddesk.mobile.widget.TapAgain
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** A size is sent as it was set, or refused with the reason. A price typed as lots once became the largest order there is. */
class OrderSizeTest {
    private val btc = CoreSpec(symbol = "BTCUSD", digits = 2, point = 0.01, tickSize = 0.01, tickValue = 0.01, volumeMin = 0.01, volumeStep = 0.01, volumeMax = 100.0)

    private fun typed(text: String, spec: CoreSpec = btc) = OrderSize.problem(OrderSize.typed(text), spec)

    @Test
    fun whatIsTypedIsKeptOrRefused() {
        assertEquals("The most you can enter is 100 lots", typed("59990.29"))
        assertEquals("The most you can enter is 100 lots", typed("100.01"))
        assertEquals("The least you can enter is 0.01 lots", typed("0.009"))
        assertEquals("The size must go up in steps of 0.01 lots", typed("0.015"))
        assertEquals("Enter a size in lots", typed(""))
        assertEquals("Enter a size in lots", typed("0"))
        for (bad in listOf("-1", "abc", "1.2.3", "59,990.29", "NaN", "Infinity")) assertEquals(bad, "The size isn’t a number", typed(bad))
        for (good in listOf("0,1", "0.1", "0.10", "0.01", "100", "100.00", "0.07", "0.29", "0.3", "1.13", "99.99")) assertNull(good, typed(good))
        // An extra zero in front of the end is another size. In range it is what was typed; past the maximum it is refused.
        assertEquals(1.0, OrderSize.typed("1.00"), 0.0)
        assertEquals("The most you can enter is 100 lots", typed("1000"))
    }

    @Test
    fun otherSteps() {
        val index = btc.copy(volumeMin = 0.1, volumeStep = 0.1, volumeMax = 250.0)
        assertEquals("The least you can enter is 0.1 lots", typed("0.01", index))
        assertEquals("The size must go up in steps of 0.1 lots", typed("0.15", index))
        assertNull(typed("0.7", index)); assertNull(typed("250", index))
        val whole = btc.copy(volumeMin = 1.0, volumeStep = 1.0, volumeMax = 500.0)
        assertEquals("The least you can enter is 1 lot", typed("0.5", whole))
        assertEquals("The size must go up in steps of 1 lot", typed("1.5", whole))
        val fine = btc.copy(volumeMin = 0.001, volumeStep = 0.001)
        assertNull(typed("0.015", fine))
    }

    @Test
    fun aMarketNotDescribedYetHasNoGuessedMaximum() {
        assertNull(typed("250", OrderSize.undescribed("NEWMKT")))
        assertEquals("Enter a size in lots", typed("", OrderSize.undescribed("NEWMKT")))
        assertTrue(!OrderSize.limitsKnown(OrderSize.undescribed("NEWMKT")))
    }

    @Test
    fun oneClickRefusesWhatTheTicketRefuses() {
        fun plan(d: QuickTradeDefaults, equity: Double = 1000.0) = quickTradePlan(d, btc, equity, 60_000.0, true, attachProtection = false, currency = "USD")
        val price = plan(QuickTradeDefaults(mode = "lots", lots = 59990.29))
        assertEquals("The most you can enter is 100 lots", price.error)
        assertEquals(0.0, price.volume, 0.0)
        assertEquals("The size must go up in steps of 0.01 lots", plan(QuickTradeDefaults(mode = "lots", lots = 0.015)).error)
        assertEquals("The least you can enter is 0.01 lots", plan(QuickTradeDefaults(mode = "lots", lots = 0.001)).error)
        assertNull(plan(QuickTradeDefaults(mode = "lots", lots = 0.01)).error)
        assertEquals(100.0, plan(QuickTradeDefaults(mode = "lots").withLots(100.0)).volume, 0.0)
        // 50 dollars of Bitcoin a lot: 10,000 at risk is 200 lots.
        val cash = plan(QuickTradeDefaults(mode = "cash", riskCash = 10_000.0))
        assertEquals("That risk works out at 200 lots. The most you can enter is 100 lots", cash.error)
        assertEquals("That risk is too small. The smallest size, 0.01 lots, would risk $0.50", plan(QuickTradeDefaults(mode = "cash", riskCash = 0.4)).error)
        assertEquals(0.1, plan(QuickTradeDefaults(mode = "cash", riskCash = 5.0)).volume, 1e-12)
        assertNotNull(quickTradePlan(QuickTradeDefaults(lots = 0.01), null, 1000.0, 60_000.0, true, false).error)
    }

    @Test
    fun theBarsSizeBoxSavesOnlyWhatCanBeSent() {
        assertEquals("The most you can enter is 100 lots", typedSizeProblem("lots", "59990.29", btc))
        assertEquals("Enter a size in lots", typedSizeProblem("lots", "", btc))
        assertNull(typedSizeProblem("lots", "0,1", btc))
        assertNull(typedSizeProblem("lots", "250", null))
        assertEquals("The most you can risk is 100%", typedSizeProblem("percent", "59990.29", btc))
        assertNull(typedSizeProblem("percent", "0,5", btc))
        assertEquals("Enter how much to risk", typedSizeProblem("cash", "", btc))
        assertEquals(0.02, withSize(QuickTradeDefaults(mode = "percent"), 0.02).riskPct, 0.0)
        assertEquals(0.4, withSize(QuickTradeDefaults(mode = "cash"), 0.4).riskCash, 0.0)
    }

    /** The way out of a trade does not come through these checks, and its sums are as they were. */
    @Test
    fun closingPartOfATradeIsUntouched() {
        assertEquals(0.02, Sizing.roundVolume(btc, 0.05 / 2), 1e-12)
        assertEquals(0.01, Sizing.roundVolume(btc, 0.015), 1e-12)
        assertEquals(0.01, Sizing.roundVolume(btc, 0.005), 1e-12)
        // A trade over what one new order may be can still be halved, the largest order at a time.
        assertEquals(75.0, Sizing.roundVolume(btc, 150.0 / 2), 1e-9)
        assertEquals(100.0, Sizing.roundVolume(btc, 300.0 / 2), 1e-9)
        assertEquals(listOf(0.01, 0.02), Sizing.splitOptions(btc, 0.03).map { Math.round(it * 100) / 100.0 })
    }

    // ---- sizes the old fault may have saved ----

    private val cleared = "Your saved size was 100 lots, the most this market allows. Set it again to use it"
    private fun quick(d: QuickTradeDefaults, spec: CoreSpec = btc) = quickTradePlan(d, spec, 1000.0, 60_000.0, true, attachProtection = false)

    /** A phone as 1.3.7 leaves it: sizes without the mark this version puts on them. */
    private fun before(vararg saved: Pair<String, String>) = MemoryPrefs().apply { held.putAll(saved) }
    private fun global(p: MemoryPrefs) = QuickTradeStore.read(p, "GLOBAL", QuickTradeDefaults())
    private fun own(p: MemoryPrefs) = QuickTradeStore.read(p, "BTCUSD", global(p))

    @Test
    fun theTradeBarsSavedMaximumIsNotUsedUntilItIsSetAgain() {
        val p = before("quick_trade_BTCUSD_mode" to "lots", "quick_trade_BTCUSD_lots" to "100.0")
        assertEquals(cleared, quick(own(p)).error)
        assertEquals(0.0, quick(own(p)).volume, 0.0)
        assertEquals(cleared, quick(own(p).forMarket(btc)).error)
        // Set again on purpose, it is accepted, and stays so.
        QuickTradeStore.save(p, "BTCUSD", withSize(own(p).forMarket(btc), 100.0))
        assertEquals(100.0, quick(own(p)).volume, 0.0)
        // One tap may send it only once the trader has said so, for this market and this size.
        assertTrue(OrderSize.isMost(100.0, btc)); assertTrue(!OrderSize.isMost(99.99, btc))
        assertTrue(!QuickTradeStore.mostOk(p, "BTCUSD", 100.0))
        QuickTradeStore.allowMost(p, "BTCUSD", 100.0)
        assertTrue(QuickTradeStore.mostOk(p, "BTCUSD", 100.0))
        assertTrue(!QuickTradeStore.mostOk(p, "BTCUSD", 200.0)); assertTrue(!QuickTradeStore.mostOk(p, "XAUUSD", 100.0))
    }

    @Test
    fun theSizeForEveryMarketIsCheckedOnEachMarket() {
        val p = before("quick_trade_GLOBAL_mode" to "lots", "quick_trade_GLOBAL_lots" to "20.0")
        assertEquals(20.0, quick(own(p)).volume, 0.0)
        assertEquals("Your saved size was 20 lots, the most this market allows. Set it again to use it", quick(own(p), btc.copy(volumeMax = 20.0)).error)
        // The oldest place of all.
        val old = QuickTradeStore.read(before(), "GLOBAL", QuickTradeDefaults(lots = 100.0))
        assertEquals(cleared, quick(old).error)
    }

    @Test
    fun aLargeSizeSavedOnAnotherAccountIsNotTrustedHere() {
        val p = before("quick_trade_BTCUSD_mode" to "lots", "quick_trade_BTCUSD_lots" to "100.0")
        assertEquals("Your saved size was 100 lots. Set it again to use it", quick(own(p), btc.copy(volumeMax = 250.0)).error)
        assertTrue(quickTradePlan(own(p), null, 1000.0, 60_000.0, true, false).error!!.contains("Set it again"))
    }

    @Test
    fun ordinarySavedSizesAndEverythingElseStayAsTheyWere() {
        val p = before("quick_trade_BTCUSD_mode" to "lots", "quick_trade_BTCUSD_lots" to "0.05", "quick_trade_BTCUSD_sl" to "30.0")
        assertEquals(0.05, quick(own(p)).volume, 0.0)
        assertEquals(30.0, own(p).stopDistance, 0.0)
        assertEquals(own(p), own(p).forMarket(btc))
    }

    @Test
    fun savingARiskNeverMakesAClearedSizeOneToUse() {
        val p = before("quick_trade_BTCUSD_mode" to "percent", "quick_trade_BTCUSD_lots" to "100.0", "quick_trade_BTCUSD_risk_pct" to "0.5")
        // Sizing by risk still works while the lots are not to be used.
        val shown = own(p).forMarket(btc)
        assertTrue(shown.valid); assertNull(shown.clearedWords(btc)); assertEquals(0.1, quick(shown).volume, 1e-12)
        QuickTradeStore.save(p, "BTCUSD", withSize(shown, 1.0))
        assertEquals(1.0, own(p).riskPct, 0.0)
        assertEquals(cleared, quick(own(p).copy(mode = "lots")).error)
    }

    @Test
    fun aClearedSizeStartsAgainFromTheSmallestWithPlus() {
        val shown = QuickTradeDefaults(mode = "lots", lots = 100.0).forMarket(btc)
        assertTrue(!canStep(shown, -1, 0.01, 0.01, 100.0))
        val next = stepped(shown, 1, 0.01, 0.01, 100.0)
        assertEquals(0.01, quick(next).volume, 0.0)
        assertEquals(0.01, lotsAfter(0.0, 1, btc), 0.0); assertEquals(100.0, lotsAfter(100.0, 1, btc), 0.0)
        assertEquals(0.01, lotsAfter(0.01, -1, btc), 0.0); assertEquals(0.1, lotsAfter(0.0, 1, btc.copy(volumeMin = 0.1)), 0.0)
    }

    @Test
    fun theWidgetSendsOnlyASizeItsSettingsOffer() {
        val d = QuickTradeDefaults()
        for (lots in listOf(0.01, 0.02, 0.05, 0.10)) assertEquals(lots, quick(TapAgain.sizedBy(d, lots)).volume, 0.0)
        assertEquals(cleared, quick(TapAgain.sizedBy(d, 100.0)).error)
        assertEquals("The most you can enter is 100 lots", quick(TapAgain.sizedBy(d, 59990.29)).error)
    }
}
