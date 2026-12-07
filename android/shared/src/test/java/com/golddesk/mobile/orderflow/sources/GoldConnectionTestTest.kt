package com.golddesk.mobile.orderflow.sources

import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** "Test connection" and the brand route check, with sources that never touch a network. */
class GoldConnectionTestTest {
    private val contract = GoldContract(GoldRoot.GC, 2026, 12)
    private val creds = GoldCredentials(GoldProvider.DXFEED, mapOf("endpoint" to "wss://x", "token" to "t"))

    private class Source(private val body: suspend kotlinx.coroutines.flow.FlowCollector<GoldMsg>.() -> Unit) : GoldSource {
        override val provider = GoldProvider.DXFEED
        override val status: StateFlow<GoldStatus> = MutableStateFlow(GoldStatus.Idle)
        var disconnected = false
        override fun connect(credentials: GoldCredentials, contract: GoldContract): Flow<GoldMsg> = flow { body() }
        override fun resnapshot() {}
        override fun disconnect() { disconnected = true }
    }

    @Test fun quoteAndDepthIsASuccess() = runBlocking {
        val s = Source {
            emit(GoldMsg.Quote(1, 2650.3, 2650.4))
            emit(GoldMsg.Snapshot(1, listOf(GoldLevel(26503, 2)), listOf(GoldLevel(26504, 1))))
            awaitCancellation()
        }
        val r = GoldConnectionTest.run(s, creds, contract, timeoutMs = 2_000)
        assertTrue(r.words, r is GoldConnectionTest.Result.Ok)
        assertTrue(r.words.contains("December 2026 (GCZ6)") && r.words.contains("2,650.3") && r.words.startsWith("✓"))
        assertTrue(s.disconnected)
    }

    @Test fun quotesWithoutDepthSaySoPlainly() = runBlocking {
        val s = Source { emit(GoldMsg.Quote(1, 2650.3, 2650.4)); awaitCancellation() }
        val r = GoldConnectionTest.run(s, creds, contract, timeoutMs = 200)
        assertTrue(r is GoldConnectionTest.Result.Partial)
        assertTrue(r.words.contains("no market depth"))
    }

    @Test fun aRefusalIsShownAsTheProviderSaidIt() = runBlocking {
        val s = Source { throw GoldSourceException("dxFeed did not accept your token.", fatal = true) }
        val r = GoldConnectionTest.run(s, creds, contract)
        assertEquals(GoldConnectionTest.Result.Failed("✗ dxFeed did not accept your token."), r)
    }

    @Test fun missingFieldsAndUnsupportedProvidersNeverConnect() = runBlocking {
        val s = Source { error("must not connect") }
        val r = GoldConnectionTest.run(s, GoldCredentials(GoldProvider.DXFEED, mapOf("endpoint" to "wss://x")), contract)
        assertEquals(GoldConnectionTest.Result.Failed("✗ Enter your token first."), r)
        val rithmic = GoldConnectionTest.run(s, GoldCredentials(GoldProvider.RITHMIC, emptyMap()), contract)
        assertTrue(rithmic.words.contains("conformance"))
        assertFalse(GoldProvider.RITHMIC.usable || GoldProvider.CQG.usable || GoldProvider.BARCHART.usable)
        assertTrue(GoldProvider.DXFEED.usable && GoldProvider.DATABENTO.usable)
    }

    @Test fun brandRouteOnlyWhenTheHubListsGold() {
        assertTrue(BrandGold.listsGold("""{"enabled":true,"symbols":[{"sym":"BTCUSD"},{"sym":"XAUUSD","source":"COMEX gold futures order flow"}]}"""))
        assertFalse(BrandGold.listsGold("""{"enabled":true,"symbols":[{"sym":"BTCUSD"}]}"""))
        assertFalse(BrandGold.listsGold("""{"enabled":false,"symbols":[{"sym":"XAUUSD"}]}"""))
        assertFalse(BrandGold.listsGold("nope"))
    }
}
