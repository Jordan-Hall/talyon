package com.golddesk.mobile

import com.golddesk.mobile.ui.ChannelRef
import com.golddesk.mobile.ui.TradeOrigin
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TradeOriginTest {
    // Sample channel names with the decorations channel_tag drops.
    private val channels = listOf(
        "TT signals", "ALPHA FORUM", "Elite Scalping", "Gold Calls",
        "Alpha Desks & Rooms 2:0", "Ox Pulses", "Brisk Trades 2:0", "Pro Signals 2:0",
        "A&Z East Sessions 2:0", "ZQ Band Trader",
    ).mapIndexed { i, n -> ChannelRef(-1000L - i, n) }

    @Test
    fun tagsMatchTheEngine() {
        assertEquals("TT signals", TradeOrigin.channelTag("TT signals"))
        assertEquals("Alpha Desks Rooms", TradeOrigin.channelTag("Alpha Desks & Rooms 2:0"))
        assertEquals("ZQ Band Trader", TradeOrigin.channelTag("ZQ Band Trader"))
        assertEquals("AZ East Sessions", TradeOrigin.channelTag("A&Z East Sessions 2:0"))
        assertEquals("Pro Signals 20", TradeOrigin.channelTag("Pro Signals 2:0"))
    }

    @Test
    fun noTwoChannelsShareATag() {
        val tags = channels.map { TradeOrigin.channelTag(it.name).lowercase() }
        for ((i, a) in tags.withIndex()) {
            assertTrue(a, a.count { it.isLetterOrDigit() } >= 4)
            for ((j, b) in tags.withIndex()) if (i != j) assertFalse("$a vs $b", a.startsWith(b) || b.startsWith(a))
        }
    }

    @Test
    fun aChannelTaggedCommentIsASignal() {
        assertEquals(TradeOrigin.SIGNALS, TradeOrigin.sourceOf("Alpha Desks Rooms 4203", channels))
        assertEquals("Alpha Desks & Rooms 2:0", TradeOrigin.channelOf("Alpha Desks Rooms 4203#8f2a", channels)?.name)
        assertEquals("TT signals", TradeOrigin.channelOf("TT signals 77", channels)?.name)
        assertEquals("Pro Signals 2:0", TradeOrigin.channelOf("Pro Signals 20 1234", channels)?.name)
        assertEquals("ALPHA FORUM", TradeOrigin.channelOf("ALPHA FORUM 981", channels)?.name)
    }

    @Test
    fun aCommentTheBrokerCutShortStillFindsItsChannel() {
        // MT5 keeps what fits and appends "#…": the message number is gone.
        assertEquals("Alpha Desks & Rooms 2:0", TradeOrigin.channelOf("Alpha Desks Roo#f8bcea04", channels)?.name)
        assertEquals(TradeOrigin.SIGNALS, TradeOrigin.sourceOf("Alpha Desks Roo#f8bcea04", channels))
    }

    @Test
    fun aBasketIdCommentFindsItsChannel() {
        assertEquals("TT signals", TradeOrigin.channelOf("bkt-1000-3", channels)?.name)
    }

    @Test
    fun unknownCommentsAreNotSignals() {
        for (c in listOf("[sl 2350.10]", "EA_Grid v2", "Scalper #3", "provider", "hedge", "SomeEA", "EA 12345", "Grid 12 x")) {
            assertEquals(c, TradeOrigin.OTHER, TradeOrigin.sourceOf(c, channels))
            assertNull(c, TradeOrigin.channelOf(c, channels))
            assertFalse(c, TradeOrigin.signalShaped(c))
        }
    }

    @Test
    fun aDeletedChannelsTradesShowAsTelegram() {
        val without = channels.filterNot { it.name.contains("Alpha Desks") }
        assertEquals(TradeOrigin.SIGNALS, TradeOrigin.sourceOf("Alpha Desks Rooms 4203", without))
        assertEquals(ChannelRef(0, TradeOrigin.TELEGRAM), TradeOrigin.channelOf("Alpha Desks Rooms 4203", without))
    }

    @Test
    fun aSignalShapedCommentWithNoKnownChannelIsATelegramSignal() {
        // Trades opened from a channel that has since gone still show.
        assertEquals(TradeOrigin.SIGNALS, TradeOrigin.sourceOf("Old Channel Name 4020#4", emptyList()))
        assertEquals(ChannelRef(0, "Telegram"), TradeOrigin.channelOf("Old Channel Name 4020#4", emptyList()))
        assertEquals(TradeOrigin.SIGNALS, TradeOrigin.sourceOf("bkt-1009999999999-12-leg0", emptyList()))
        assertEquals(ChannelRef(1009999999999L, "Telegram"), TradeOrigin.channelOf("bkt-1009999999999-12-leg0", emptyList()))
        // Strategy, by-hand and other comments are unchanged.
        assertEquals(TradeOrigin.AUTO, TradeOrigin.sourceOf("AUTO h1", emptyList()))
        assertEquals(TradeOrigin.MANUAL, TradeOrigin.sourceOf("mobile", emptyList()))
        assertEquals(TradeOrigin.MANUAL, TradeOrigin.sourceOf("", emptyList()))
        assertEquals(TradeOrigin.OTHER, TradeOrigin.sourceOf("SomeEA", emptyList()))
        for (c in listOf("AUTO 123", "mobile 5", "manual 12", "re-4411", "st:det1 5")) {
            assertNull(c, TradeOrigin.channelOf(c, emptyList()))
            assertFalse(c, TradeOrigin.signalShaped(c))
        }
    }

    @Test
    fun manualAndAutoAreRecognised() {
        for (c in listOf("", "mobile", "mobile:5d1c", "manual", "oneclick#12", "re-4411")) {
            assertEquals(c, TradeOrigin.MANUAL, TradeOrigin.sourceOf(c, channels))
        }
        for (c in listOf("AUTO m15_breakout_v1", "st:breakout", "st:det1#abcdefgh", "layer:1234:2", "Quality B: Breakout", "Template B: Range", "HTF trend pullback")) {
            assertEquals(c, TradeOrigin.AUTO, TradeOrigin.sourceOf(c, channels))
        }
    }
}
