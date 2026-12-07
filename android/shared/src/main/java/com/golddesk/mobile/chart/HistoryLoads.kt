package com.golddesk.mobile.chart

import com.golddesk.mobile.data.CoreBar
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged

/**
 * A chart's history, asked for again until the engine could really answer.
 *
 * After the engine (re)starts it answers before its broker link has logged in.
 * In that window it serves what its own store holds, and a request for more
 * than that fails ("transport: cancelled"). Asking once left the trading pane
 * empty, filled only by the live bars that followed, while a watched pane on a
 * market the store already held showed full history. The link also stays
 * unsteady for a second or two after it reports up: on talyon2 a request made
 * just after still failed about one time in four.
 *
 * So: ask straight away, and again each time [brokerReady] turns true, until
 * one answer counts. An answer counts when the link was up for it or it holds
 * all [want] bars; a short answer while the link was down is shown but
 * replaced. A failure while the link is up is retried after [firstRetryMs],
 * doubling to 15 s; a failure while it is down waits for it to come up. Emits
 * every answer; the first failure of each attempt goes to [onError].
 */
fun historyLoads(
    brokerReady: Flow<Boolean>,
    want: Int,
    fetch: suspend () -> List<CoreBar>,
    onError: (Throwable) -> Unit,
    firstRetryMs: Long = 1_000,
): Flow<List<CoreBar>> = channelFlow {
    var complete = false
    var asked = false
    brokerReady.distinctUntilChanged().collectLatest { ready ->
        if (complete || (asked && !ready)) return@collectLatest
        asked = true
        var wait = firstRetryMs
        var reported = false
        while (true) {
            val bars = try {
                fetch()
            } catch (t: Throwable) {
                if (t is CancellationException) throw t
                if (!reported) { onError(t); reported = true }
                if (!ready) return@collectLatest
                delay(wait)
                wait = (wait * 2).coerceAtMost(15_000)
                continue
            }
            complete = ready || bars.size >= want
            send(bars)
            return@collectLatest
        }
    }
}
