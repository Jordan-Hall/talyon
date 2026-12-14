package com.golddesk.mobile.hub

import android.content.SharedPreferences
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.chart.Drawing
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import java.util.UUID
import kotlin.coroutines.coroutineContext

/** One chart as the screens see it. */
data class SharedChartView(
    val chart: HubChart,
    val version: Long,
    val drawings: List<HubSharedDrawing>,
    val copying: Boolean,
    val mine: Boolean,
)

/**
 * Shared chart markup for one signed-in session: the charts this phone
 * holds, kept current from the stream, and my own chart's changes sent to the
 * hub a few at a time.
 *
 * Everything here runs off the main thread: network calls go through
 * [HubClient] on the IO dispatcher, and the state the screens read is a set
 * of flows. The tracker and the write queue are only touched under [lock],
 * and never across a suspension.
 */
class SharedCharts internal constructor(
    private val client: HubClient,
    private val prefs: SharedPreferences,
    private val signedInUser: () -> Long?,
    private val now: () -> Long = System::currentTimeMillis,
) {
    private val lock = Any()
    private val scope = com.golddesk.mobile.data.safeBackgroundScope("SharedCharts")
    private val tracker = MarkupTracker()
    private val queue = MarkupWriteQueue()
    private val wake = Channel<Unit>(Channel.CONFLATED)
    private var writer: Job? = null
    private var meId: Long? = null
    /**
     * Drawing ids the hub has taken for each of my charts, from its answers
     * rather than the stream's echo, so a line deleted or made private just
     * after it was sent is still taken off.
     */
    private val accepted = HashMap<Long, MutableSet<String>>()
    private val writeVersions = HashMap<Long, Long>()
    private var sendingChart: Long? = null
    /** So a lost connection or a busy minute is said once, not once per line. */
    private var lastQuietNoticeMs = 0L

    private val _gate = MutableStateFlow(ShareGate.OFF)
    /** What the brand lets me do now; everything is hidden until `/v1/me` has answered. */
    val gate: StateFlow<ShareGate> = _gate

    private val _views = MutableStateFlow<Map<Long, SharedChartView>>(emptyMap())
    val views: StateFlow<Map<Long, SharedChartView>> = _views

    private val _listed = MutableStateFlow<List<HubChart>>(emptyList())
    /** The last `GET /v1/charts` for the market on screen. */
    val listed: StateFlow<List<HubChart>> = _listed

    private val _hidden = MutableStateFlow(loadHidden())
    /** Charts from others I have hidden from my chart. */
    val hidden: StateFlow<Set<Long>> = _hidden

    private val _notices = MutableSharedFlow<String>(extraBufferCapacity = 8)
    /** Plain sentences for the chart screen: a copy that ended, a line that could not be shared. */
    val notices: SharedFlow<String> = _notices

    private var watching: String? = null

    // ---- reading ------------------------------------------------------------------

    /** Reads `/v1/me` again: the brand's switches and my provider flag. Quiet on failure; the last answer stands. */
    suspend fun refreshMe() {
        runCatching { client.meWithBrand() }.onSuccess { me ->
            synchronized(lock) { meId = me.user.id }
            _hidden.value = loadHidden()
            _gate.value = ShareGate.of(me)
            publish()
        }
    }

    /**
     * The market on screen changed: list its charts, fetch the ones from
     * others I have not hidden, and my own, and let go of charts for other
     * markets that I neither own nor copy.
     */
    suspend fun watch(symbol: String) {
        watching = symbol
        val list = client.charts(symbol)
        if (watching != symbol) return
        _listed.value = list
        val keep = list.map { it.id }.toSet()
        synchronized(lock) {
            for (s in tracker.all()) {
                if (s.chart.id !in keep && !s.copying && !isMine(s.chart)) tracker.drop(s.chart.id)
            }
            for (c in list) tracker.setChart(c)
        }
        publish()
        for (c in list) if (c.mine || c.copying || c.id !in _hidden.value) fetch(c.id)
    }

    /**
     * Every stream greeting: frames sent while this phone was away are gone,
     * so every chart held, and every chart I copy, is read again. The hub
     * remembers copies across restarts, so the list is where they come from.
     */
    fun onHello() {
        scope.launch {
            refreshMe()
            val all = runCatching { client.charts() }.getOrNull()
            val copied = all.orEmpty().filter { it.copying }.map { it.id }
            val held = synchronized(lock) { tracker.known() }
            (held + copied).forEach(::fetch)
            watching?.let { sym -> all?.let { list -> _listed.value = list.filter { SharedDrawings.sameSymbol(it.symbol, sym) } } }
        }
    }

    /** One chart frame from the stream. Returns at once; any fetch runs on its own. */
    fun onFrame(f: MarkupFrame) {
        val step = synchronized(lock) { tracker.onFrame(f) }
        handle(listOf(step))
    }

    private fun handle(steps: List<MarkupTracker.Step>) {
        var changed = false
        for (s in steps) when (s) {
            is MarkupTracker.Step.Applied -> changed = true
            is MarkupTracker.Step.Fetch -> fetch(s.chartId)
            is MarkupTracker.Step.Gone -> { changed = true; gone(s) }
            MarkupTracker.Step.Ignored -> {}
        }
        if (changed) publish()
    }

    /** Reads one chart whole. One read per chart at a time; frames that arrive meanwhile are replayed on top. */
    fun fetch(chartId: Long) {
        if (!synchronized(lock) { tracker.beginFetch(chartId) }) return
        scope.launch {
            try {
                val m = client.chart(chartId)
                handle(synchronized(lock) { tracker.install(m, mine = isMine(m.chart)) })
            } catch (e: CancellationException) {
                synchronized(lock) { tracker.fetchFailed(chartId, gone = false) }
                throw e
            } catch (e: Exception) {
                val notFound = e is HubError && e.code == 404
                handle(listOf(synchronized(lock) { tracker.fetchFailed(chartId, gone = notFound) }))
            }
        }
    }

    private fun gone(s: MarkupTracker.Step.Gone) {
        _listed.value = _listed.value.filter { it.id != s.chartId }
        if (!s.wasCopying) return
        val who = s.owner.ifBlank { "Someone" }
        _notices.tryEmit("$who stopped sharing a chart you were copying, so its lines have gone from your chart.")
        // The hub keeps the copy on record; let it go, quietly.
        scope.launch { runCatching { record(); client.stopCopying(s.chartId) } }
    }

    private fun isMine(c: HubChart): Boolean {
        val me = meId ?: signedInUser()
        return c.mine || (me != null && c.owner.id == me)
    }

    private fun publish() {
        val out = synchronized(lock) {
            tracker.all().associate { s ->
                s.chart.id to SharedChartView(s.chart, s.version, s.drawings.values.toList(), s.copying, isMine(s.chart))
            }
        }
        _views.value = out
    }

    /** My own chart for [symbol], when I have shared one. */
    fun myChart(symbol: String): HubChart? =
        _views.value.values.firstOrNull { it.mine && SharedDrawings.sameSymbol(it.chart.symbol, symbol) }?.chart
            ?: _listed.value.firstOrNull { SharedDrawings.sameSymbol(it.symbol, symbol) && isMine(it) }

    /** Others' charts for [symbol] to draw on mine: those I copy always, the rest unless hidden. */
    fun layers(symbol: String): List<SharedChartView> {
        if (!_gate.value.seesShared) return emptyList()
        val hidden = _hidden.value
        return _views.value.values
            .filter { !it.mine && SharedDrawings.sameSymbol(it.chart.symbol, symbol) && (it.copying || it.chart.id !in hidden) }
            .sortedBy { it.chart.owner.name.lowercase() }
    }

    fun setHidden(chartId: Long, hide: Boolean) {
        val next = if (hide) _hidden.value + chartId else _hidden.value - chartId
        _hidden.value = next
        prefs.edit().putStringSet(hiddenKey(), next.map { it.toString() }.toSet()).apply()
        if (!hide) fetch(chartId)
    }

    private fun hiddenKey() = "hidden_charts:${signedInUser() ?: 0}"
    private fun loadHidden(): Set<Long> =
        runCatching { prefs.getStringSet(hiddenKey(), emptySet()).orEmpty().mapNotNull { it.toLongOrNull() }.toSet() }.getOrDefault(emptySet())

    // ---- my chart -----------------------------------------------------------------

    /**
     * Shares my chart of [symbol] and sends every drawing on it that can be
     * shared. Returns how many drawings stay on this phone (kinds the hub
     * does not take, or kept private).
     */
    suspend fun share(symbol: String, timeframe: String, visibility: ChartVisibility, live: Boolean, drawings: List<Drawing>): Int {
        record()
        val chart = client.createChart(symbol, timeframe, visibility, live)
        synchronized(lock) {
            tracker.install(HubMarkup(chart.copy(mine = true), chart.version, emptyList(), copying = false), mine = true)
        }
        _listed.value = _listed.value.filter { it.id != chart.id } + chart.copy(mine = true)
        publish()
        var kept = 0
        for (d in drawings) {
            when (val o = SharedDrawings.outgoing(d)) {
                is Outgoing.Ready -> offer(MarkupWrite.Put(chart.id, o.id, o.wire))
                is Outgoing.NotShared -> kept++
            }
        }
        return kept
    }

    suspend fun setVisibility(chartId: Long, visibility: ChartVisibility, expectedVersion: Long) = changed(chartId) {
        client.updateChart(chartId, expectedVersion, visibility = visibility)
    }

    suspend fun setLive(chartId: Long, live: Boolean, expectedVersion: Long) = changed(chartId) {
        client.updateChart(chartId, expectedVersion, live = live)
    }

    suspend fun setSharing(chartId: Long, visibility: ChartVisibility, live: Boolean, expectedVersion: Long) = changed(chartId) {
        client.updateChart(chartId, expectedVersion, visibility = visibility, live = live)
    }

    private suspend fun changed(chartId: Long, call: suspend () -> HubChart) {
        record()
        val c = call().copy(mine = true)
        synchronized(lock) { tracker.setChart(c) }
        _listed.value = _listed.value.map { if (it.id == chartId) c.copy(drawingCount = it.drawingCount) else it }
        publish()
    }

    /** Deletes my shared chart for everyone. My drawings stay on this phone. */
    suspend fun stopSharing(chartId: Long, expectedVersion: Long) {
        record()
        client.deleteChart(chartId, expectedVersion)
        synchronized(lock) {
            tracker.drop(chartId)
            // Unsent changes to a chart that no longer exists would only fail.
            queue.dropChart(chartId); accepted.remove(chartId)
        }
        _listed.value = _listed.value.filter { it.id != chartId }
        publish()
    }

    /**
     * My drawing was added or changed on this phone. When my chart for its
     * market is shared, the change follows, debounced; a drawing that may not
     * be shared (or that I have just kept private) is taken off it instead.
     */
    fun localChanged(d: Drawing) {
        val chart = myChart(d.symbol) ?: return
        when (val o = SharedDrawings.outgoing(d)) {
            is Outgoing.Ready -> {
                // Locking a line changes nothing the hub keeps; an unchanged line costs no write.
                val same = synchronized(lock) {
                    queue.pending("${chart.id}/${o.id}") == null && tracker.get(chart.id)?.drawings?.get(o.id)?.wire() == o.wire
                }
                if (!same) offer(MarkupWrite.Put(chart.id, o.id, o.wire))
            }
            is Outgoing.NotShared -> {
                val id = SharedDrawings.hubId(d.id)
                if (onHub(chart.id, id, unread = false)) offer(MarkupWrite.Delete(chart.id, id))
            }
        }
    }

    fun localDeleted(symbol: String, localId: String) {
        val chart = myChart(symbol) ?: return
        val id = SharedDrawings.hubId(localId)
        if (onHub(chart.id, id, unread = true)) offer(MarkupWrite.Delete(chart.id, id))
    }

    /**
     * Whether the hub has, or is about to have, this drawing. [unread] is the
     * answer while my chart has not been read yet: a deleted line is taken
     * off in case it is there (a delete of nothing costs one write), a line
     * kept private is not.
     */
    private fun onHub(chartId: Long, id: String, unread: Boolean): Boolean = synchronized(lock) {
        val held = tracker.get(chartId)
        queue.pending("$chartId/$id") != null || accepted[chartId]?.contains(id) == true ||
            (if (held == null) unread else held.drawings.containsKey(id))
    }

    /**
     * My drawings for [symbol] have loaded on this phone: anything that
     * should be on my shared chart and is not (a change made while offline)
     * is sent. Nothing is deleted here: another phone of mine may have added
     * lines this one does not have.
     */
    suspend fun syncMine(symbol: String, drawings: List<Drawing>) {
        if (!_gate.value.canShare && _gate.value != ShareGate.OFF) return
        // The drawings can land before the list of charts has: read it first then.
        val chart = myChart(symbol) ?: run { runCatching { watch(symbol) }; myChart(symbol) } ?: return
        val m = runCatching { client.chart(chart.id) }.getOrElse { e ->
            if (e is HubError && e.code == 404) synchronized(lock) { tracker.drop(chart.id) }
            return
        }
        synchronized(lock) { tracker.install(m, mine = true) }
        publish()
        SharedDrawings.missing(drawings.filter { it.symbol == symbol }, m.drawings).forEach { offer(MarkupWrite.Put(chart.id, it.id, it.wire)) }
    }

    // ---- copies ---------------------------------------------------------------------

    /** Mirror someone's chart onto mine: drawn from the answer at once, kept current by the stream. */
    suspend fun copy(chartId: Long, expectedVersion: Long) {
        record()
        val m = client.copyChart(chartId, expectedVersion)
        handle(synchronized(lock) { tracker.install(m.copy(copying = true), mine = false) })
        if (chartId in _hidden.value) setHidden(chartId, hide = false)
        _listed.value = _listed.value.map { if (it.id == chartId) it.copy(copying = true) else it }
        publish()
    }

    /**
     * Stop mirroring. With [keep], the lines become my own drawings (new
     * ids, kept private so they are never shared on as mine) and are
     * returned for the chart to save; otherwise they go.
     */
    suspend fun stopCopying(chartId: Long, keep: Boolean): List<Drawing> {
        record()
        client.stopCopying(chartId)
        val held = synchronized(lock) {
            val s = tracker.get(chartId)
            tracker.setCopying(chartId, false)
            s
        }
        _listed.value = _listed.value.map { if (it.id == chartId) it.copy(copying = false) else it }
        publish()
        if (!keep || held == null) return emptyList()
        // Detached lines are mine, so the overlay of the same chart would draw them twice.
        setHidden(chartId, hide = true)
        return held.drawings.values.mapNotNull { SharedDrawings.incoming(it, held.chart.symbol) }
            .map { it.copy(id = UUID.randomUUID().toString(), locked = false, source = "copied", keepPrivate = true) }
    }

    // ---- follows ----------------------------------------------------------------------

    suspend fun follow(userId: Long) {
        record()
        client.follow(userId)
        // Their charts for followers are mine to see now.
        watching?.let { runCatching { watch(it) } }
    }

    suspend fun unfollow(userId: Long) {
        record()
        client.unfollow(userId)
        // The hub sends chart_gone for charts only followers could see; read the list again too.
        watching?.let { runCatching { watch(it) } }
    }

    // ---- sending ----------------------------------------------------------------------

    private fun record() = synchronized(lock) { queue.record(now()) }

    private fun offer(w: MarkupWrite) {
        synchronized(lock) {
            if (!queue.hasChart(w.chartId) && sendingChart != w.chartId) {
                val version = tracker.get(w.chartId)?.version ?: _listed.value.find { it.id == w.chartId }?.version
                if (version == null || version <= 0) { _notices.tryEmit("Read your chart before sharing changes."); return }
                writeVersions[w.chartId] = version
            }
            queue.offer(w, now())
            if (writer?.isActive != true) writer = scope.launch { writeLoop() }
        }
        wake.trySend(Unit)
    }

    private suspend fun writeLoop() {
        while (coroutineContext.isActive) {
            val t = now()
            val w = synchronized(lock) { queue.take(t)?.also { sendingChart = it.chartId } }
            if (w == null) {
                val at = synchronized(lock) { queue.nextAt(t) } ?: run { wake.receive(); null }
                if (at != null) withTimeoutOrNull((at - t).coerceAtLeast(1)) { wake.receive() }
                continue
            }
            send(w)
        }
    }

    private suspend fun send(w: MarkupWrite) {
        try {
            val expected = synchronized(lock) { writeVersions[w.chartId] } ?: error("Missing chart review version")
            val version = when (w) {
                is MarkupWrite.Put -> {
                    val saved = client.putChartDrawing(w.chartId, w.drawingId, w.wire, expected)
                    synchronized(lock) { accepted.getOrPut(w.chartId) { HashSet() }.add(w.drawingId) }
                    saved
                }
                is MarkupWrite.Delete -> {
                    val saved = client.deleteChartDrawing(w.chartId, w.drawingId, expected)
                    synchronized(lock) { accepted[w.chartId]?.remove(w.drawingId) }
                    saved
                }
            }
            synchronized(lock) { writeVersions[w.chartId] = version }
        } catch (e: CancellationException) {
            throw e
        } catch (e: HubError) {
            when {
                e.code == 409 -> {
                    synchronized(lock) { queue.dropChart(w.chartId); writeVersions.remove(w.chartId) }
                    _notices.tryEmit("Your chart changed on another device. Refresh it and review your local drawings before sharing again.")
                }
                e.code == 0 -> {
                    synchronized(lock) { queue.retry(w, now() + 15_000) }
                    quietNotice("Your chart changes will be shared when the connection is back.")
                }
                e.code == 429 -> {
                    synchronized(lock) { queue.retry(w, now() + 30_000) }
                    quietNotice("That was a lot of chart changes in one minute. The rest will be shared shortly.")
                }
                e.code in 500..599 -> synchronized(lock) { queue.retry(w, now() + 30_000) }
                // A line already gone from the hub is what a delete wanted.
                e.code == 404 && w is MarkupWrite.Delete -> synchronized(lock) { accepted[w.chartId]?.remove(w.drawingId) }
                e.code == 404 -> {
                    synchronized(lock) { tracker.drop(w.chartId) }
                    publish()
                    quietNotice("Your shared chart is no longer on the server. Share it again to show your lines.")
                }
                else -> _notices.tryEmit("A line was not shared: " + HubWords.error(e, BuildConfig.BRAND_NAME))
            }
        } catch (e: Exception) {
            synchronized(lock) { queue.dropChart(w.chartId); writeVersions.remove(w.chartId) }
            _notices.tryEmit("The chart change could not be confirmed. Refresh before sharing again.")
        } finally {
            synchronized(lock) { sendingChart = null }
        }
    }

    private fun quietNotice(text: String) {
        val t = now()
        if (t - lastQuietNoticeMs < 60_000) return
        lastQuietNoticeMs = t
        _notices.tryEmit(text)
    }

    /** Signed out: forget everything and stop sending. */
    fun clear() {
        scope.coroutineContext.cancelChildren()
        synchronized(lock) {
            tracker.clear(); queue.clear(); accepted.clear(); writeVersions.clear(); sendingChart = null; writer = null; meId = null
        }
        _gate.value = ShareGate.OFF
        _views.value = emptyMap()
        _listed.value = emptyList()
        watching = null
    }
}
