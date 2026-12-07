package com.golddesk.mobile.hub

import com.golddesk.mobile.data.CoreDeal
import com.golddesk.mobile.data.CoreEvent
import com.golddesk.mobile.data.CorePosition
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.DailyTargetState
import com.golddesk.mobile.ui.aggregateTrades
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class DeviceLogsTest {
    @get:Rule val tmp = TemporaryFolder()

    private var n = 0
    private fun log(kind: String = "order", message: String = "m") = DeviceLog("id-${n++}", 1_000L + n, "info", kind, message, account = 10000001, currency = "USD")
    private fun queue(maxRows: Int = 5000, maxBytes: Long = 4_000_000) =
        DeviceLogQueue(java.io.File(tmp.root, "logs.jsonl"), maxRows, maxBytes, clock = { 9_999L }, newId = { "marker-${n++}" })
    private fun ev(type: String, json: String) = CoreEvent(type, HubJson.parseToJsonElement(json).jsonObject)

    // ---- the queue ------------------------------------------------------------------------

    @Test
    fun rowsSurviveARestartAndLeaveOnlyWhenTheHubHasThem() {
        val q = queue()
        repeat(5) { q.add(log()) }
        val first = q.batch(rows = 3)
        assertEquals(listOf("id-0", "id-1", "id-2"), first.map { it.id })
        // Not taken yet: still there, also for a new queue on the same file.
        assertEquals(5, queue().size)
        q.remove(first.map { it.id }.toSet())
        val again = queue()
        assertEquals(2, again.size)
        assertEquals(listOf("id-3", "id-4"), again.batch().map { it.id })
    }

    @Test
    fun aFullQueueDropsTheOldestAndSaysHowMany() {
        val q = queue(maxRows = 10)
        repeat(11) { q.add(log()) }
        // A tenth of room made at once: 11 - 9 = 2 dropped.
        assertEquals(9, q.size)
        assertEquals(2, q.droppedCount)
        val batch = q.batch()
        assertEquals("logs_dropped", batch.first().kind)
        assertEquals("warning", batch.first().level)
        assertTrue(batch.first().message.startsWith("2 older"))
        assertEquals("id-2", batch[1].id)
        // The count survives a restart, and goes once the hub has the row.
        assertEquals(2, queue(maxRows = 10).droppedCount)
        q.remove(batch.map { it.id }.toSet())
        assertEquals(0, q.droppedCount)
        assertEquals(0, q.size)
        assertTrue(q.batch().isEmpty())
    }

    @Test
    fun theQueueIsBoundedByBytesToo() {
        val q = queue(maxBytes = 2_000)
        repeat(40) { q.add(log(message = "x".repeat(100))) }
        assertTrue(q.size < 40)
        assertTrue(q.droppedCount > 0)
        assertEquals(40, q.size + q.droppedCount)
    }

    @Test
    fun aBatchIsBoundedByRowsAndBytesButNeverEmpty() {
        val q = queue()
        repeat(300) { q.add(log()) }
        assertEquals(DeviceLogs.BATCH_ROWS, q.batch().size)
        q.add(log(message = "y".repeat(1_500)))
        assertEquals(1, queue().batch(rows = 500, maxBytes = 10).size)
    }

    @Test
    fun aRowTheHubRefusesIsCountedNotLost() {
        val q = queue()
        q.add(log()); q.add(log())
        q.reject("id-0")
        assertEquals(1, q.size)
        assertEquals(1, q.droppedCount)
        assertEquals("logs_dropped", q.batch().first().kind)
    }

    @Test
    fun turningLogsOffDeletesWhatWaited() {
        val q = queue()
        repeat(3) { q.add(log()) }
        q.clear()
        assertEquals(0, q.size)
        assertEquals(0, queue().size)
    }

    // ---- what becomes a row ---------------------------------------------------------------

    @Test
    fun aRefusedOrderIsAnErrorWithOnlyTheNamedFields() {
        val r = DeviceLogs.fromEvent(ev("mutation", """{"id":"m1","auto":true,
            "command":{"type":"market","symbol":"XAUUSD","volume":0.01,"sl":4380,"password":"secret","nested":{"token":"t"}},
            "result":{"ok":false,"retcode":10018,"error":"market closed"}}"""), 10000001, "USD", 5L, "e1")!!
        assertEquals("error", r.level)
        assertEquals("order_refused", r.kind)
        assertTrue(r.message, r.message.contains("market closed") && r.message.contains("10018"))
        val cmd = r.detail["command"]!!.jsonObject
        assertEquals(setOf("type", "symbol", "volume", "sl"), cmd.keys)
        assertFalse(r.detail.toString().contains("secret"))
        assertEquals(10000001L, r.account)
    }

    @Test
    fun aConfirmedAutoStopMoveIsLeftOutButAFailedOneIsKept() {
        val ok = ev("mutation", """{"auto":true,"command":{"type":"modify_position","ticket":5},"result":{"ok":true}}""")
        assertNull(DeviceLogs.fromEvent(ok, 1, "USD", 1))
        val failed = ev("mutation", """{"auto":true,"command":{"type":"modify_position","ticket":5},"result":{"ok":false,"error":"invalid_stops"}}""")
        assertEquals("order_refused", DeviceLogs.fromEvent(failed, 1, "USD", 1)!!.kind)
        val manual = ev("mutation", """{"auto":false,"command":{"type":"market","symbol":"BTCUSD"},"result":{"ok":true,"order":9}}""")
        assertEquals("order", DeviceLogs.fromEvent(manual, 1, "USD", 1)!!.kind)
    }

    @Test
    fun warningsTransportAndLeaseBecomeRowsAndTicksDoNot() {
        assertEquals("engine_warning", DeviceLogs.fromEvent(ev("warning", """{"message":"Daily loss stop reached"}"""), 1, "", 1)!!.kind)
        val down = DeviceLogs.fromEvent(ev("transport", """{"name":"native","up":false,"message":"timeout","token":"x"}"""), 1, "", 1)!!
        assertEquals("warning", down.level)
        assertEquals(setOf("name", "up", "message"), down.detail.keys)
        assertEquals("info", DeviceLogs.fromEvent(ev("transport", """{"name":"native","up":true}"""), 1, "", 1)!!.level)
        assertEquals("warning", DeviceLogs.fromEvent(ev("lease", """{"armed":false,"reason":"lease lost"}"""), 1, "", 1)!!.level)
        assertNull(DeviceLogs.fromEvent(ev("tick", """{"symbol":"XAUUSD"}"""), 1, "", 1))
    }

    @Test
    fun aTooBigDetailIsReplacedByItsSize() {
        val big = JsonObject(mapOf("x" to kotlinx.serialization.json.JsonPrimitive("z".repeat(9_000))))
        val b = DeviceLogs.bounded(big)
        assertEquals("true", b["truncated"]!!.jsonPrimitive.content)
        assertEquals(2000, DeviceLogs.clip("w".repeat(3000)).length)
    }

    @Test
    fun theSnapshotHasTheAccountAndEachOpenPosition() {
        val s = CoreState(login = 10000001, currency = "USD", balance = 1000.0, equity = 1012.5,
            positions = listOf(CorePosition(ticket = 7, symbol = "XAUUSD", side = "buy", volume = 0.02, priceOpen = 4390.0, sl = 4380.0, tp = 4410.0, profit = 12.5)))
        val r = DeviceLogs.snapshot(s, 1L, "s1")
        assertEquals("snapshot", r.kind)
        assertEquals("USD", r.currency)
        assertEquals(10000001L, r.account)
        val p = r.detail["positions"]!!.jsonArray.single().jsonObject
        assertEquals(setOf("ticket", "symbol", "side", "lots", "open", "sl", "tp", "profit"), p.keys)
        assertEquals("4380.0", p["sl"]!!.jsonPrimitive.content)
    }

    @Test
    fun aDailyTargetChangeIsARowAndNoChangeIsNot() {
        val a = DailyTargetState(day = "2026-11-20", targetPct = 2.0, hit = false, mode = "stop")
        assertNull(DeviceLogs.dailyTargetChange(a, a.copy(gainPct = 1.0), 1, "USD", 1))
        assertTrue(DeviceLogs.dailyTargetChange(a, a.copy(hit = true, gainPct = 2.1), 1, "USD", 1)!!.message.startsWith("Daily target hit"))
        assertTrue(DeviceLogs.dailyTargetChange(a, a.copy(day = "2026-11-21"), 1, "USD", 1)!!.message.contains("new day"))
        assertEquals("Daily target off", DeviceLogs.dailyTargetChange(a, null, 1, "USD", 1)!!.message)
        assertTrue(DeviceLogs.dailyTargetChange(null, a, 1, "USD", 1)!!.message.startsWith("Daily target on"))
        assertNull(DeviceLogs.dailyTargetChange(null, null, 1, "USD", 1))
    }

    @Test
    fun theBodyNamesTheDeviceAndCarriesNoSecrets() {
        val body = DeviceLogs.body(listOf(log()), "dev", "Pixel 8", "1.4.0")
        assertEquals(setOf("device", "logs"), body.keys)
        val row = body["logs"]!!.jsonArray.single().jsonObject
        assertEquals(setOf("id", "at_ms", "level", "kind", "message", "detail", "account", "currency"), row.keys)
    }

    // ---- closes: who closed it, and when the journal reads deals ------------------------

    private fun deal(pos: Long, entry: String, time: Long, comment: String = "") =
        CoreDeal(ticket = pos * 10 + time % 7, positionId = pos, symbol = "XAUUSD", side = if (entry == "in") "buy" else "sell", entry = entry, volume = 0.01, price = 4390.0, time = time, comment = comment)

    @Test
    fun aCloseSaysWhoOrWhatClosedIt() {
        val trades = aggregateTrades(listOf(
            deal(1, "in", 100), deal(1, "out", 200, "[sl 4380.00]"),
            deal(2, "in", 100), deal(2, "out", 300, "[tp 4410.00]"),
            deal(3, "in", 100), deal(3, "out", 400, "[so 12.3%/50.0%]"),
            deal(4, "in", 100), deal(4, "out", 500, "mobile"),
            deal(5, "in", 100), deal(5, "out", 600),
        )).associateBy { it.positionId }
        assertEquals("stop loss", DeviceLogs.closedBy(trades[1]!!))
        assertEquals("take profit", DeviceLogs.closedBy(trades[2]!!))
        assertEquals("stop out", DeviceLogs.closedBy(trades[3]!!))
        assertEquals("mobile", DeviceLogs.closedBy(trades[4]!!))
        assertTrue(DeviceLogs.closedBy(trades[5]!!).startsWith("not stated"))
        val row = DeviceLogs.closedTrade(trades[1]!!, 10000001, "USD", 1L, "c1")
        assertEquals("trade_closed", row.kind)
        assertEquals("stop loss", row.detail["closed_by"]!!.jsonPrimitive.content)
        // Each close is logged once.
        assertEquals(listOf(2L, 3L, 4L, 5L), DeviceLogs.freshCloses(trades.values.toList(), setOf(1L)).map { it.positionId })
    }

    @Test
    fun severalClosesMakeOneRunOnceQuiet() {
        val t = CloseSyncTrigger(start = 0, quietMs = 15_000, maxWaitMs = 60_000, everyMs = 1_800_000)
        assertFalse(t.due(10_000))
        t.closed(10_000); t.closed(20_000)
        assertFalse("still closing", t.due(30_000))
        assertTrue(t.due(35_000))
        t.ran(35_000)
        assertFalse(t.due(40_000))
    }

    @Test
    fun aRunOfClosesWaitsAtMostAMinute() {
        val t = CloseSyncTrigger(start = 0, quietMs = 15_000, maxWaitMs = 60_000, everyMs = 1_800_000)
        var now = 1_000L
        t.closed(now)
        while (now < 61_000) { now += 10_000; t.closed(now); if (now - 1_000 < 60_000) assertFalse(t.due(now)) }
        assertTrue(t.due(now))
    }

    @Test
    fun withNoCloseItStillRunsEveryHalfHour() {
        val t = CloseSyncTrigger(start = 0, everyMs = 1_800_000)
        assertFalse(t.due(1_799_000))
        assertTrue(t.due(1_800_000))
        t.ran(1_800_000)
        assertFalse(t.due(1_801_000))
        assertTrue(t.due(3_600_000))
    }

    // ---- why an account did or did not trade ------------------------------------------------

    @Test
    fun aSignalTheEngineIgnoredIsARowSayingWhichChannelAndWhy() {
        val r = com.golddesk.mobile.data.SignalRecord(15207, 1_795_434_406_258,
            com.golddesk.mobile.data.SourceMessage(channelId = -1073011000000001, channel = "ONYX — SIGNAL FORUM", messageId = 8787, text = "Gold buy 4060\nSL 4050\n" + "x".repeat(500)),
            HubJson.parseToJsonElement("""{"outcome":"ignored","reason":"ChannelOff"}""").jsonObject)
        val row = DeviceLogs.signalDecision(r, 10000003, "USD", 5_000L, id = "s1")
        assertEquals("signal", row.kind)
        assertEquals("ONYX — SIGNAL FORUM: ignored (ChannelOff)", row.message)
        assertEquals("ChannelOff", row.detail["reason"]!!.jsonPrimitive.content)
        assertEquals(DeviceLogs.SIGNAL_TEXT, row.detail["text"]!!.jsonPrimitive.content.length)
        assertEquals(10000003L, row.account)
    }

    @Test
    fun theSetupRowNamesEachChannelsModeAndEachStrategyAndNoSecret() {
        val settings = HubJson.decodeFromString(com.golddesk.mobile.data.CoreSettings.serializer(), """
            {"transport":{"kind":"native","login":10000003,"password":"hunter2"},
             "signal_channels":[{"id":1,"name":"ONYX","mode":"off"},{"id":2,"name":"TEAL","mode":"auto"}],
             "strategies":[{"id":"a","name":"BOS breakout","enabled":true,"symbols":["XAUUSD"],"timeframe":"H1"}]}""".trimIndent())
        val detail = DeviceLogs.setupDetail(settings, armed = false)
        val row = DeviceLogs.setup(detail, 10000003, "USD", 5_000L, id = "u1")
        assertEquals("setup", row.kind)
        assertEquals("warning", row.level)
        assertEquals("Not armed; 1 of 2 channels on; 1 strategies on", row.message)
        assertEquals("auto", row.detail["channels"]!!.jsonArray[1].jsonObject["mode"]!!.jsonPrimitive.content)
        assertFalse(row.detail.toString().contains("hunter2"))
    }
}
