package com.golddesk.mobile.hub

import android.content.Context
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.ui.ChannelRef
import com.golddesk.mobile.ui.Trade
import com.golddesk.mobile.ui.TradeOrigin
import com.golddesk.mobile.ui.aggregateTrades
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull

/**
 * The phone's closed trades into the member's hub journal
 * (`POST /v1/me/journal/sync`). Pure, so the batching and the idempotent keys
 * are tested; [JournalSyncer] runs it in the background.
 *
 * The hub keys an entry by (member, account, ticket), and the ticket here is
 * the MT5 position id: a position closed in parts is one entry whose numbers
 * are updated, never a second one. Only what changed since the last sync that
 * went through is sent, so a History refresh with nothing new sends nothing.
 */
object JournalSync {
    /** The hub's limit per request. */
    const val BATCH = 500
    /** The hub's limit of deals per trade. */
    const val MAX_DEALS = 200
    private const val COMMENT_MAX = 200
    /** 2000-01-01 in seconds: the hub refuses a time before it. */
    private const val EARLIEST = 946_684_800L
    private const val ORIGIN_MAX = 60

    /** Where a trade came from, as the journal shows it: the channel's name, "auto", "manual", or blank. */
    fun origin(comment: String, channels: List<ChannelRef>): String = when (TradeOrigin.sourceOf(comment, channels)) {
        TradeOrigin.SIGNALS -> TradeOrigin.channelOf(comment, channels)?.name.orEmpty()
        TradeOrigin.AUTO -> "auto"
        TradeOrigin.MANUAL -> "manual"
        else -> ""
    }

    /**
     * Plain text as the hub accepts it: no control or text-reordering
     * characters, trimmed, at most [max] characters. One bad comment would
     * otherwise refuse the whole batch.
     */
    fun clean(text: String, max: Int): String =
        text.filterNot { it.isISOControl() || it in BIDI || it.category == CharCategory.FORMAT }.trim().take(max).trim()

    private val BIDI = setOf('؜', '‎', '‏', '‪', '‫', '‬', '‭', '‮', '⁦', '⁧', '⁨', '⁩')

    /**
     * One closed position as the hub takes it. Times go from the ledger's
     * seconds to milliseconds. The stop and target are the last ones seen on
     * the open position ([levels]); a trade closed by its stop or target
     * gives that level from the closing deal.
     */
    fun toSync(t: Trade, channels: List<ChannelRef>, levels: Map<Long, TradeLevels.Level> = emptyMap()): SyncTrade? {
        if (t.positionId <= 0 || t.symbol.isBlank() || t.openTime <= 0) return null
        val side = t.side.lowercase()
        if (side != "buy" && side != "sell") return null
        return SyncTrade(
            ticket = t.positionId,
            symbol = t.symbol.trim().uppercase(),
            side = side,
            lots = t.volume,
            openPrice = t.entry.takeIf { it.isFinite() && it > 0 },
            closePrice = t.exit.takeIf { it.isFinite() && it > 0 },
            openedMs = t.openTime * 1000,
            closedMs = t.closeTime.takeIf { it > 0 }?.times(1000),
            profit = round2(t.profit + t.swap + t.commission),
            comment = clean(t.openComment, COMMENT_MAX),
            origin = clean(origin(t.openComment, channels), ORIGIN_MAX),
            deals = deals(t),
            openComment = clean(t.openComment, COMMENT_MAX),
            stopLoss = (t.closeLevel.takeIf { t.closeReason == "sl" } ?: levels[t.positionId]?.sl)?.takeIf { it.isFinite() && it > 0 },
            takeProfit = (t.closeLevel.takeIf { t.closeReason == "tp" } ?: levels[t.positionId]?.tp)?.takeIf { it.isFinite() && it > 0 },
        )
    }

    /**
     * The position's deals for replay, oldest first: every opening deal is
     * `in`, the last closing one `out`, closing ones before it `partial`.
     * Over [MAX_DEALS], the first ones and the final close are kept.
     */
    fun deals(t: Trade): List<SyncDeal> {
        val rows = t.deals.filter { it.time >= EARLIEST && it.price.isFinite() && it.price > 0 && it.volume.isFinite() && it.volume >= 0 }.sortedBy { it.time }
        val closing = setOf("out", "in_out", "out_by")
        val lastOut = rows.indexOfLast { it.entry in closing }
        val all = rows.mapIndexedNotNull { i, d ->
            val type = when {
                d.entry == "in" -> "in"
                d.entry in closing -> if (i == lastOut) "out" else "partial"
                else -> return@mapIndexedNotNull null
            }
            SyncDeal(d.time * 1000, d.volume.coerceAtMost(10_000.0), d.price, type, clean(d.comment, COMMENT_MAX))
        }
        return if (all.size <= MAX_DEALS) all else all.take(MAX_DEALS - 1) + all.last()
    }

    private fun round2(v: Double) = Math.round(v * 100.0) / 100.0

    /** What makes a trade "changed": the numbers the hub keeps up to date. */
    fun fingerprint(t: SyncTrade): String =
        listOf(t.symbol, t.side, t.lots, t.openPrice, t.closePrice, t.openedMs, t.closedMs, t.profit, t.comment, t.origin, t.openComment, t.stopLoss, t.takeProfit,
            t.deals?.joinToString(";") { "${it.timeMs},${it.volume},${it.price},${it.type},${it.comment}" }).joinToString("|")

    /** The trades whose numbers differ from what was last sent for their ticket. */
    fun changed(trades: List<SyncTrade>, sent: Map<Long, String>): List<SyncTrade> =
        trades.distinctBy { it.ticket }.filter { sent[it.ticket] != fingerprint(it) }

    /** At most [BATCH] a request, oldest first so a cut-off run resumes where it stopped. */
    fun batches(trades: List<SyncTrade>, size: Int = BATCH): List<List<SyncTrade>> =
        trades.sortedWith(compareBy({ it.closedMs ?: it.openedMs }, { it.ticket })).chunked(size.coerceIn(1, BATCH))

    /** The sent-fingerprints store, one line per ticket. */
    fun encodeSent(sent: Map<Long, String>): String = sent.entries.joinToString("\n") { "${it.key}\t${it.value}" }

    fun decodeSent(text: String?): Map<Long, String> =
        text.orEmpty().lineSequence().mapNotNull { line ->
            val tab = line.indexOf('\t')
            if (tab <= 0) null else line.substring(0, tab).toLongOrNull()?.let { it to line.substring(tab + 1) }
        }.toMap()
}

/**
 * Runs [JournalSync] off the screen: after every History refresh and once
 * when the app starts. Never awaited by the UI and never under a lock the UI
 * holds; one run at a time, in the process's own scope so leaving a screen
 * does not cut it off. Quiet on failure: the next refresh tries again, and a
 * brand with the journal off (404) is left alone for a while.
 */
object JournalSyncer {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val running = Mutex()
    @Volatile private var offUntilMs = 0L
    @Volatile private var switchCheckedMs = 0L
    @Volatile private var switchOn = false

    private fun prefs(context: Context) = context.applicationContext.getSharedPreferences("gd-journal-sync", Context.MODE_PRIVATE)

    /** Deals History already loaded: nothing is fetched from the broker for this. */
    fun offer(context: Context, login: Long, deals: List<com.golddesk.mobile.data.CoreDeal>, channels: List<ChannelRef>) {
        if (login <= 0 || deals.isEmpty()) return
        val app = context.applicationContext
        scope.launch { runCatching { push(app, login, aggregateTrades(deals), channels) } }
    }

    /**
     * On app start: read the last 90 days from the engine once, bounded, and
     * sync them. Broker history can take tens of seconds; nothing waits on it.
     */
    fun onStart(context: Context, engine: CoreClient, login: Long) {
        if (login <= 0) return
        val app = context.applicationContext
        scope.launch {
            runCatching {
                if (!enabled(app)) return@runCatching
                val now = System.currentTimeMillis() / 1000
                val deals = withTimeoutOrNull(90_000) { engine.deals(now - 90 * 86_400, now + 60) } ?: return@runCatching
                val channels = runCatching { engine.signals().channels.map { ChannelRef(it.id, it.name) } }.getOrDefault(emptyList())
                push(app, login, aggregateTrades(deals), channels)
            }
        }
    }

    @Volatile private var recentRunning = false

    /** Whether a [recent] run is going: the trigger waits for it rather than starting a second. */
    val busy: Boolean get() = recentRunning

    /**
     * After trades closed (by MT5, the broker's stop or target, or this app),
     * and every half hour from the engine service: the last [days] days of
     * deals from the engine, so a trade closed outside the app reaches the
     * journal as MT5 has it. [onTrades] sees the trades first (the device log
     * of each close). Broker history can take tens of seconds; nothing waits on it.
     */
    fun recent(context: Context, engine: CoreClient, days: Int = 3, onTrades: (login: Long, trades: List<Trade>) -> Unit = { _, _ -> }) {
        if (recentRunning) return
        recentRunning = true
        val app = context.applicationContext
        scope.launch {
            try {
                runCatching {
                    val login = withTimeoutOrNull(10_000) { engine.state().login }?.takeIf { it > 0 } ?: return@runCatching
                    val now = System.currentTimeMillis() / 1000
                    val deals = withTimeoutOrNull(90_000) { engine.deals(now - days * 86_400L, now + 60) } ?: return@runCatching
                    val trades = aggregateTrades(deals)
                    runCatching { onTrades(login, trades) }
                    if (!enabled(app)) return@runCatching
                    val channels = runCatching { withTimeoutOrNull(10_000) { engine.signals().channels.map { ChannelRef(it.id, it.name) } } }.getOrNull().orEmpty()
                    push(app, login, trades, channels)
                }
            } finally {
                recentRunning = false
            }
        }
    }

    /** Whether the brand has the journal on, read from `/v1/me` at most every ten minutes. */
    private suspend fun enabled(context: Context): Boolean {
        val hub = HubRuntime.session(context)?.takeIf { it.auth.signedIn } ?: return false
        val now = System.currentTimeMillis()
        if (now < offUntilMs) return false
        if (now - switchCheckedMs > 10 * 60_000L) {
            switchOn = runCatching { hub.client.meWithBrand().tenant?.switches?.journal == true }.getOrDefault(switchOn)
            switchCheckedMs = now
        }
        return switchOn
    }

    private suspend fun push(context: Context, login: Long, trades: List<Trade>, channels: List<ChannelRef>) {
        if (!enabled(context)) return
        val hub = HubRuntime.session(context) ?: return
        val user = (hub.auth.state.value as? HubAuthState.SignedIn)?.userId ?: return
        running.withLock {
            val key = "sent:$user@${hub.baseUrl}:$login"
            val prefs = prefs(context)
            val sent = JournalSync.decodeSent(prefs.getString(key, null)).toMutableMap()
            val levels = TradeLevels.read(context, login)
            val currency = TradeLevels.currency(context, login)
            val todo = JournalSync.changed(trades.mapNotNull { JournalSync.toSync(it, channels, levels) }, sent)
            if (todo.isEmpty()) return
            val api = Community(hub.client)
            for (batch in JournalSync.batches(todo)) {
                try {
                    api.sync(login, batch, currency)
                } catch (e: HubError) {
                    // Switched off since: stay quiet for ten minutes.
                    if (e.code == 404) { offUntilMs = System.currentTimeMillis() + 10 * 60_000L; switchOn = false }
                    break
                }
                for (t in batch) sent[t.ticket] = JournalSync.fingerprint(t)
                prefs.edit().putString(key, JournalSync.encodeSent(sent)).apply()
            }
        }
    }
}

/**
 * The last stop and target seen on each open position, per account, so a
 * closed trade goes to the journal with them: the broker's history of deals
 * does not keep them. Fed from the engine's state every minute; bounded to
 * the newest [MAX] positions an account.
 */
object TradeLevels {
    const val MAX = 2000
    private val SEP_ROW = 10.toChar().toString()
    private val SEP_COL = 9.toChar().toString()

    data class Level(val sl: Double, val tp: Double)

    fun encode(m: Map<Long, Level>): String = m.entries.joinToString(SEP_ROW) { "${it.key}$SEP_COL${it.value.sl}$SEP_COL${it.value.tp}" }

    fun decode(text: String?): LinkedHashMap<Long, Level> {
        val out = LinkedHashMap<Long, Level>()
        for (line in text.orEmpty().lineSequence()) {
            val p = line.split(SEP_COL)
            val ticket = p.getOrNull(0)?.toLongOrNull() ?: continue
            out[ticket] = Level(p.getOrNull(1)?.toDoubleOrNull() ?: 0.0, p.getOrNull(2)?.toDoubleOrNull() ?: 0.0)
        }
        return out
    }

    /** [known] with the positions' levels now, newest last; null when nothing changed. */
    fun merge(known: LinkedHashMap<Long, Level>, positions: List<com.golddesk.mobile.data.CorePosition>): LinkedHashMap<Long, Level>? {
        var changed = false
        for (p in positions) {
            if (p.ticket <= 0 || (p.sl <= 0 && p.tp <= 0)) continue
            val l = Level(p.sl, p.tp)
            if (known[p.ticket] == l) continue
            known.remove(p.ticket)
            known[p.ticket] = l
            changed = true
        }
        while (known.size > MAX) { known.remove(known.keys.first()); changed = true }
        return if (changed) known else null
    }

    private fun prefs(context: Context) = context.applicationContext.getSharedPreferences("gd-trade-levels", Context.MODE_PRIVATE)

    fun record(context: Context, s: com.golddesk.mobile.data.CoreState) {
        if (s.login <= 0) return
        val sp = prefs(context)
        val e = sp.edit()
        var write = false
        merge(decode(sp.getString("levels:${s.login}", null)), s.positions)?.let { e.putString("levels:${s.login}", encode(it)); write = true }
        if (s.currency.isNotBlank() && sp.getString("currency:${s.login}", null) != s.currency) { e.putString("currency:${s.login}", s.currency); write = true }
        if (write) e.apply()
    }

    fun read(context: Context, login: Long): Map<Long, Level> = decode(prefs(context).getString("levels:$login", null))

    fun currency(context: Context, login: Long): String = prefs(context).getString("currency:$login", null).orEmpty()
}

/**
 * When to read recent deals for the journal: once closes have been quiet for
 * [quietMs] (several closes make one run), at most [maxWaitMs] after the
 * first, and otherwise every [everyMs] so a close the app missed is matched.
 */
class CloseSyncTrigger(start: Long, val quietMs: Long = 15_000, val maxWaitMs: Long = 60_000, val everyMs: Long = 30 * 60_000L) {
    private var firstClose: Long? = null
    private var lastClose = 0L
    private var lastRun = start

    @Synchronized fun closed(now: Long) {
        if (firstClose == null) firstClose = now
        lastClose = now
    }

    @Synchronized fun due(now: Long): Boolean {
        val first = firstClose
        return if (first != null) now - lastClose >= quietMs || now - first >= maxWaitMs else now - lastRun >= everyMs
    }

    @Synchronized fun ran(now: Long) {
        firstClose = null
        lastRun = now
    }
}
