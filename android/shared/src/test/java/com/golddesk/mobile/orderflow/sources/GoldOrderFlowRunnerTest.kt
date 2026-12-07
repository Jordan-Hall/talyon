package com.golddesk.mobile.orderflow.sources

import com.golddesk.mobile.hub.HubJson
import com.golddesk.mobile.orderflow.OrderFlowSessionPort
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.Collections

/** One scripted connection: what it sends, then how it ends. */
private typealias Script = suspend kotlinx.coroutines.flow.FlowCollector<GoldMsg>.() -> Unit

class GoldOrderFlowRunnerTest {
    private val contract = GoldContract(GoldRoot.GC, 2026, 12)
    private val creds = GoldCredentials(GoldProvider.DXFEED, mapOf("endpoint" to "wss://x", "token" to "t"))

    private class FakeSession(private val answer: (String) -> String = { OK }) : OrderFlowSessionPort {
        val pushes: MutableList<String> = Collections.synchronizedList(ArrayList())
        @Volatile var closed = false
        override suspend fun meta(): String = META
        override suspend fun push(msgJson: String): String { pushes.add(msgJson); return answer(msgJson) }
        override suspend fun advance(nowMs: Long): String = OK
        override suspend fun close() { closed = true }

        /** What each push was: snapshot, diff, trade or reset. */
        fun kinds(): List<String> = synchronized(pushes) {
            pushes.map { p -> listOf("snapshot", "diff", "trade", "reset").first { HubJson.parseToJsonElement(p).jsonObject.containsKey(it) } }
        }
    }

    /** One scripted connection per collection. */
    private class ScriptedSource(vararg val scripts: Script) : GoldSource {
        override val provider = GoldProvider.DXFEED
        override val status: StateFlow<GoldStatus> = MutableStateFlow(GoldStatus.Idle)
        @Volatile var connects = 0
        @Volatile var resnapshots = 0
        override fun connect(credentials: GoldCredentials, contract: GoldContract): Flow<GoldMsg> = flow {
            val i = connects++
            scripts[i.coerceAtMost(scripts.size - 1)](this)
        }
        override fun resnapshot() { resnapshots++ }
        override fun disconnect() {}
    }

    private val snapshot = GoldMsg.Snapshot(1, listOf(GoldLevel(26500, 5)), listOf(GoldLevel(26501, 4)))

    @Test fun aDroppedConnectionResetsTheBookThenConnectsAgain() = runBlocking {
        val session = FakeSession()
        val source = ScriptedSource(
            {
                emit(snapshot)
                emit(GoldMsg.Quote(2, 2650.0, 2650.1))
                emit(GoldMsg.Trade(3, 26501, 2, true, 3))
                throw GoldSourceException("lost")
            },
            {
                emit(snapshot)
                throw GoldSourceException("Your token was refused.", fatal = true)
            },
        )
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val runner = GoldOrderFlowRunner(
            source, creds, contract, scope,
            openSession = { cfg -> assertTrue(cfg.contains("\"comex_gold\"") && cfg.contains("\"GCZ6\"")); session },
            clock = { 100L }, tickMs = 60_000, backoffMs = listOf(0),
        )
        runner.start()
        val why = withTimeout(5_000) { runner.stopped.first { it != null } }
        runner.stop()
        scope.cancel()

        assertEquals("Your token was refused.", why)
        // Quotes never reach the engine; every lost connection is followed by a reset.
        assertEquals(listOf("snapshot", "trade", "reset", "snapshot", "reset"), session.kinds())
        assertEquals("""{"venue":0,"t":100,"reset":true}""", session.pushes[2])
        assertEquals(2, source.connects)
        assertEquals(1, runner.reconnects)
        assertTrue(session.closed)
        val info = runner.store.info.value
        assertNotNull(info.meta)
        assertEquals("COMEX gold futures order flow", info.meta?.source)
        assertTrue("held but not live", info.disconnected && !info.live)
        assertEquals(null, runner.quote.value)
    }

    @Test fun theEngineAskingForASnapshotAsksTheSource() {
        val source = ScriptedSource({})
        val runner = GoldOrderFlowRunner(source, creds, contract, CoroutineScope(Dispatchers.Unconfined), openSession = { FakeSession() })
        runner.handle("""{"ok":true,"frames":[],"resync":[]}""")
        assertEquals(0, source.resnapshots)
        runner.handle("""{"ok":true,"frames":[],"resync":[0]}""")
        assertEquals(1, source.resnapshots)
        runner.handle("""{"ok":false,"error":"bad"}""")
        assertEquals(1, runner.engineErrors)
    }

    @Test fun framesGoIntoTheStore() {
        val runner = GoldOrderFlowRunner(ScriptedSource({}), creds, contract, CoroutineScope(Dispatchers.Unconfined), openSession = { FakeSession() })
        runner.handle("""{"ok":true,"frames":[$META,
            {"type":"orderflow","v":1,"sym":"GCZ6","k":"dom","t":1,"tick":1,"bb":26500,"ba":26501,
             "r":[[26501,0,4,0,0,0,0],[26500,5,0,0,0,0,0]]}],"resync":[]}""")
        assertEquals(26500L, runner.store.dom.value?.bb)
        assertEquals(2650.05, runner.store.mid()!!, 1e-9)
    }

    companion object {
        const val OK = """{"ok":true,"frames":[],"resync":[]}"""
        const val META = """{"type":"orderflow","v":1,"sym":"GCZ6","k":"meta","source":"COMEX gold futures order flow","pd":1,"qd":0,"lot":1,"heat_ms":1000,"bar_ms":60000,"venues":[{"id":0,"label":"COMEX"}]}"""
    }
}
