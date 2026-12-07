package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Test
import java.io.IOException

/**
 * After the phone engine (re)starts, its broker link logs in a few seconds
 * after it answers. A history request that needs the broker in that window
 * fails ("transport: cancelled"); one the engine can serve from its own store
 * succeeds. The chart used to ask once, so the trading pane stayed empty and
 * drew only the live bars that came after, while a watched pane on a cached
 * market showed full history.
 */
class HistoryLoadsTest {
    private fun bars(n: Int) = List(n) { CoreBar(1_700_000_000L + it * 900L, 10.0, 11.0, 9.0, 10.0, 1.0) }

    /** An engine whose store has [cached] bars; anything more needs the broker link. */
    private class Engine(private val cached: Int, private val onBroker: Int) {
        val link = MutableStateFlow(false)
        var calls = 0
        fun bars(count: Int): List<CoreBar> {
            calls++
            if (count <= cached) return List(count) { CoreBar(it.toLong(), 1.0, 1.0, 1.0, 1.0, 0.0) }
            if (!link.value) throw IOException("transport: cancelled")
            return List(minOf(count, onBroker)) { CoreBar(it.toLong(), 1.0, 1.0, 1.0, 1.0, 0.0) }
        }
    }

    @Test
    fun aFailedLoadWhileTheBrokerLinkIsDownIsRetriedWhenItComesUp() = runBlocking {
        val engine = Engine(cached = 300, onBroker = 5000)
        val model = ChartModel(900)
        val errors = ArrayList<Throwable>()
        val job = launch {
            historyLoads(engine.link, want = 500, fetch = { engine.bars(500) }, onError = { errors += it })
                .collect { model.resetSeries(900, it) }
        }
        withTimeout(2_000) { while (engine.calls < 1) yield() }
        assertEquals(0, model.series.size)
        engine.link.value = true
        withTimeout(2_000) { while (model.series.size < 500) yield() }
        job.cancel()
        assertEquals(500, model.series.size)
        assertEquals(1, errors.size)
    }

    @Test
    fun aShortAnswerWhileTheLinkIsDownIsReplacedOnceItIsUp() = runBlocking {
        val link = MutableStateFlow(false)
        val got = ArrayList<Int>()
        val job = launch {
            historyLoads(link, want = 500, fetch = { bars(if (link.value) 500 else 3) }, onError = {}).collect { got += it.size }
        }
        withTimeout(2_000) { while (got.isEmpty()) yield() }
        link.value = true
        withTimeout(2_000) { while (got.size < 2) yield() }
        job.cancel()
        assertEquals(listOf(3, 500), got)
    }

    @Test
    fun aCompleteLoadIsNotRepeatedWhenTheLinkFlaps() = runBlocking {
        val engine = Engine(cached = 300, onBroker = 5000)
        engine.link.value = true
        val first = historyLoads(engine.link, want = 300, fetch = { engine.bars(300) }, onError = {})
        val job = launch { first.collect {} }
        withTimeout(2_000) { while (engine.calls < 1) yield() }
        engine.link.value = false; yield()
        engine.link.value = true; yield()
        job.cancel()
        assertEquals(1, engine.calls)
    }

    /** Seen on talyon2: the first request after the link reports up can still fail. */
    @Test
    fun aFailureWhileTheLinkIsUpIsRetried() = runBlocking {
        val link = MutableStateFlow(true)
        var calls = 0
        val errors = ArrayList<Throwable>()
        val loaded = withTimeout(2_000) {
            historyLoads(link, want = 500, fetch = { if (++calls < 3) throw IOException("transport: cancelled") else bars(500) },
                onError = { errors += it }, firstRetryMs = 10).first()
        }
        assertEquals(500, loaded.size)
        assertEquals(3, calls)
        assertEquals("one report per attempt, not one per retry", 1, errors.size)
    }

    @Test
    fun aCachedMarketLoadsWithoutWaitingForTheLink() = runBlocking {
        val engine = Engine(cached = 300, onBroker = 5000)
        val loaded = withTimeout(2_000) { historyLoads(engine.link, want = 300, fetch = { engine.bars(300) }, onError = {}).first() }
        assertEquals(300, loaded.size)
    }
}
