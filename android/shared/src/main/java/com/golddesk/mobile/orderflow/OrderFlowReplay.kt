package com.golddesk.mobile.orderflow

import com.golddesk.mobile.hub.HubJson
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.jsonObject

/**
 * Past order flow from `/v1/orderflow/history`: the frames in the order the
 * hub sent them, the hub's `meta` (which history frames need to be drawn), and
 * whether the hub cut the answer short.
 */
class OrderFlowHistory(val meta: OfMeta?, val frames: List<OfFrame>, val truncated: Boolean) {
    companion object {
        /** What replay asks for: the ladder, status and the bar in progress are live only. */
        const val KINDS = "heat,trades,bar,mark,tape"

        fun parse(text: String): OrderFlowHistory {
            val root = HubJson.parseToJsonElement(text).jsonObject
            val meta = (root["meta"] as? JsonObject)?.let { OrderFlowFrames.parse(it) as? OfMeta }
            val frames = (root["frames"] as? JsonArray).orEmpty().mapNotNull { (it as? JsonObject)?.let(OrderFlowFrames::parse) }
            val truncated = (root["truncated"] as? JsonPrimitive)?.let { runCatching { it.boolean }.getOrNull() } ?: false
            return OrderFlowHistory(meta, frames, truncated)
        }
    }
}

/** A frame with the moment it belongs to. */
class ReplayItem(val t: Long, val frame: OfFrame)

/** Frames that fell due; [reset] means the screen's copy must be emptied first (a seek backwards), then these applied. */
class ReplayDue(val frames: List<OfFrame>, val reset: Boolean)

object OrderFlowReplayTimes {
    /** The moment a history frame belongs to, or null for a kind replay does not play. */
    fun timeOf(f: OfFrame): Long? = when (f) {
        is OfHeat -> f.t
        is OfTrades -> f.t
        is OfBar -> f.t
        is OfMark -> f.t
        is OfTape -> f.prints.firstOrNull()?.ms
        else -> null
    }

    fun items(frames: List<OfFrame>): List<ReplayItem> =
        frames.mapNotNull { f -> timeOf(f)?.let { ReplayItem(it, f) } }
}

/**
 * The replay's clock: virtual time runs from [startMs] to [endMs] at the
 * chosen speed while playing, and [due] hands out the frames the clock has
 * passed since the last call, each exactly once. Time is passed in, never
 * read, so it is the same on a phone and in a test.
 */
class OrderFlowReplayClock(items: List<ReplayItem>, val startMs: Long, val endMs: Long) {
    private val items: List<ReplayItem> = items.sortedBy { it.t }
    private var pos: Double = startMs.toDouble()
    private var lastNow = 0L
    private var cursor = 0
    private var resetPending = false

    var speed: Int = 1; private set
    var playing: Boolean = false; private set

    val isEmpty: Boolean get() = items.isEmpty()
    val positionMs: Long get() = pos.toLong()
    val finished: Boolean get() = pos >= endMs
    val fraction: Double get() = if (endMs <= startMs) 0.0 else ((pos - startMs) / (endMs - startMs)).coerceIn(0.0, 1.0)

    private fun advance(nowMs: Long) {
        if (playing) {
            val dt = (nowMs - lastNow).coerceAtLeast(0L)
            pos = minOf(endMs.toDouble(), pos + dt * speed)
            if (pos >= endMs) playing = false
        }
        lastNow = nowMs
    }

    /** Plays on; from the end, plays again from the start. */
    fun play(nowMs: Long) {
        if (finished) seekTo(startMs, nowMs)
        advance(nowMs)
        playing = true
    }

    fun pause(nowMs: Long) {
        advance(nowMs)
        playing = false
    }

    fun setSpeed(x: Int, nowMs: Long) {
        require(x in SPEEDS) { "Replay speed must be one of $SPEEDS" }
        advance(nowMs)
        speed = x
    }

    /** Jump to [timeMs] (kept inside the range). Going back makes the next [due] a reset. */
    fun seekTo(timeMs: Long, nowMs: Long) {
        advance(nowMs)
        val target = timeMs.coerceIn(startMs, maxOf(startMs, endMs))
        if (cursor > 0 && items[cursor - 1].t > target) {
            resetPending = true
            cursor = 0
        }
        pos = target.toDouble()
    }

    fun seekFraction(f: Double, nowMs: Long) {
        seekTo(startMs + ((endMs - startMs) * f.coerceIn(0.0, 1.0)).toLong(), nowMs)
    }

    /** The frames the clock has passed since the last call; none twice. */
    fun due(nowMs: Long): ReplayDue {
        advance(nowMs)
        val reset = resetPending
        resetPending = false
        val limit = pos.toLong()
        var out: ArrayList<OfFrame>? = null
        while (cursor < items.size && items[cursor].t <= limit) {
            if (out == null) out = ArrayList()
            out.add(items[cursor].frame)
            cursor++
        }
        return ReplayDue(out ?: emptyList(), reset)
    }

    companion object {
        val SPEEDS = listOf(1, 2, 5, 10)
    }
}

/** What the replay row shows. */
data class ReplayState(
    /** Views read the replay store while this is true. */
    val active: Boolean = false,
    val loading: Boolean = false,
    val playing: Boolean = false,
    val speed: Int = 1,
    val fraction: Double = 0.0,
    val rangeMin: Int = 15,
    val positionMs: Long = 0,
    /** Words for a problem or an empty answer, or null. */
    val note: String? = null,
)

/**
 * Plays history into a store of its own, so the live store is never touched.
 * It is itself the feed the views read while [ReplayState.active]; its prices
 * are lined up with the chart by the live feed's offset.
 */
class OrderFlowReplayController(
    private val live: OrderFlowFeed,
    private val fetch: suspend (fromMs: Long, toMs: Long, res: Int) -> OrderFlowHistory,
) : OrderFlowFeed {
    override val store = OrderFlowStore()
    override val align: OffsetAverager get() = live.align

    private val _state = MutableStateFlow(ReplayState())
    val state: StateFlow<ReplayState> = _state

    private var clock: OrderFlowReplayClock? = null
    private var meta: OfMeta? = null

    /** Loads the last [rangeMin] minutes ending at [nowMs] and starts playing from the beginning. Call from one thread (the screen's). */
    suspend fun start(rangeMin: Int, nowMs: Long) {
        _state.value = ReplayState(loading = true, speed = _state.value.speed, rangeMin = rangeMin)
        val from = nowMs - rangeMin * 60_000L
        val res = if (rangeMin <= 15) 1_000 else 5_000
        val h = try {
            fetch(from, nowMs, res)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            _state.value = ReplayState(speed = _state.value.speed, rangeMin = rangeMin, note = "Could not load past order flow. Try again.")
            return
        }
        val m = h.meta ?: live.store.latestMeta()
        val c = OrderFlowReplayClock(OrderFlowReplayTimes.items(h.frames), from, nowMs)
        if (m == null || c.isEmpty) {
            _state.value = ReplayState(speed = _state.value.speed, rangeMin = rangeMin, note = "No order flow was kept for that time.")
            return
        }
        meta = m
        c.setSpeed(_state.value.speed, nowMs)
        clock = c
        resetStore(m)
        c.play(nowMs)
        publish(active = true, rangeMin = rangeMin)
    }

    private fun resetStore(m: OfMeta) {
        store.accept(m)
        store.accept(OfBacklogEnd(m.sym))
    }

    /** Apply what has fallen due; call about 30 times a second while active. */
    fun tick(nowMs: Long) {
        val c = clock ?: return
        val d = c.due(nowMs)
        if (d.reset) meta?.let { resetStore(it) }
        for (f in d.frames) store.accept(f)
        publish()
    }

    fun togglePlay(nowMs: Long) {
        val c = clock ?: return
        if (c.playing) c.pause(nowMs) else c.play(nowMs)
        publish()
    }

    /** Next of 1x, 2x, 5x, 10x. */
    fun cycleSpeed(nowMs: Long) {
        val c = clock
        val cur = c?.speed ?: _state.value.speed
        val next = OrderFlowReplayClock.SPEEDS[(OrderFlowReplayClock.SPEEDS.indexOf(cur) + 1) % OrderFlowReplayClock.SPEEDS.size]
        c?.setSpeed(next, nowMs)
        _state.value = _state.value.copy(speed = next)
    }

    fun seek(fraction: Double, nowMs: Long) {
        val c = clock ?: return
        c.seekFraction(fraction, nowMs)
        tick(nowMs)
    }

    /** Back to live: the replay store is emptied, the live one was never touched. */
    fun stop() {
        clock = null
        meta = null
        store.clear()
        _state.value = ReplayState(speed = _state.value.speed, rangeMin = _state.value.rangeMin)
    }

    private fun publish(active: Boolean = _state.value.active, rangeMin: Int = _state.value.rangeMin) {
        val c = clock ?: return
        val s = _state.value
        val next = s.copy(active = active, loading = false, playing = c.playing, speed = c.speed, fraction = c.fraction, positionMs = c.positionMs, rangeMin = rangeMin, note = null)
        if (next != s) _state.value = next
    }
}
