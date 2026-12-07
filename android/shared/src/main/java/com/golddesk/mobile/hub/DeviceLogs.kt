package com.golddesk.mobile.hub

import com.golddesk.mobile.data.CoreEvent
import com.golddesk.mobile.data.CoreState
import com.golddesk.mobile.data.DailyTargetState
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.io.File
import java.util.UUID

/**
 * One row of what this phone saw, as `POST /v1/me/device-logs` takes it.
 * Never a password or a token: [detail] is built only from the named fields
 * below, never by copying an event or a setting whole.
 */
@Serializable
data class DeviceLog(
    val id: String,
    @SerialName("at_ms") val atMs: Long,
    /** info | warning | error */
    val level: String,
    /** A short slug: order, order_refused, engine_warning, transport, lease, position_opened, position_closed, daily_target, snapshot, logs_dropped. */
    val kind: String,
    val message: String = "",
    val detail: JsonObject = JsonObject(emptyMap()),
    /** The MT5 login the phone was on: the number only. */
    val account: Long = 0,
    val currency: String = "",
)

/**
 * The phone's logs for support: which engine events become a row, and the
 * hourly account snapshot. Pure, so the mapping is tested; [DeviceLogQueue]
 * keeps the rows until the hub has them.
 */
object DeviceLogs {
    const val MAX_MESSAGE = 2000
    const val MAX_DETAIL_BYTES = 8000
    /** Rows a request (the hub takes 200). */
    const val BATCH_ROWS = 100
    /** Bytes a request, well under the hub's 2 MB body limit. */
    const val BATCH_BYTES = 256_000
    /** Open positions in a snapshot. */
    const val SNAPSHOT_POSITIONS = 40
    const val SNAPSHOT_EVERY_MS = 3_600_000L

    /** The order fields a row may carry. */
    private val COMMAND_FIELDS = setOf("type", "symbol", "side", "volume", "price", "sl", "tp", "ticket", "position", "comment", "magic", "expiration")
    private val RESULT_FIELDS = setOf("ok", "retcode", "order", "deal", "position", "price", "error")

    private fun str(o: JsonObject?, k: String): String? =
        runCatching { (o?.get(k) as? JsonPrimitive)?.takeUnless { it is JsonNull }?.content }.getOrNull()

    private fun obj(o: JsonObject?, k: String): JsonObject? = o?.get(k) as? JsonObject

    /** Only the named fields, and only plain values. */
    private fun pick(o: JsonObject?, keep: Set<String>): JsonObject =
        JsonObject(o.orEmpty().filter { (k, v) -> k in keep && v is JsonPrimitive })

    fun clip(s: String): String = s.trim().take(MAX_MESSAGE)

    /** The detail as sent: replaced by a note of its size when too big. */
    fun bounded(detail: JsonObject): JsonObject {
        val n = detail.toString().toByteArray().size
        return if (n <= MAX_DETAIL_BYTES) detail else buildJsonObject { put("truncated", true); put("bytes", n) }
    }

    private fun row(level: String, kind: String, message: String, detail: JsonObject, account: Long, currency: String, now: Long, id: String) =
        DeviceLog(id, now, level, kind, clip(message), bounded(detail), account, currency)

    /**
     * The row for an engine event, or null for one support does not need
     * (ticks, bars, chart marks). A confirmed automatic stop move is left
     * out: trailing makes many, and the position itself is in the snapshot.
     * Every refusal is kept, also those the app keeps quiet about.
     */
    fun fromEvent(ev: CoreEvent, account: Long, currency: String, now: Long, id: String = UUID.randomUUID().toString()): DeviceLog? {
        val d = ev.data
        return when (ev.type) {
            "warning" -> row("warning", "engine_warning", str(d, "message").orEmpty(), JsonObject(emptyMap()), account, currency, now, id)
            "transport" -> {
                val up = (d["up"] as? JsonPrimitive)?.booleanOrNull
                val name = str(d, "name").orEmpty()
                row(if (up == false) "warning" else "info", "transport",
                    (if (up == false) "Broker link down" else "Broker link up") + (if (name.isNotBlank()) " ($name)" else "") +
                        str(d, "message").orEmpty().takeIf { it.isNotBlank() }?.let { ": $it" }.orEmpty(),
                    pick(d, setOf("name", "up", "message")), account, currency, now, id)
            }
            "lease" -> {
                val armed = (d["armed"] as? JsonPrimitive)?.booleanOrNull
                row(if (armed == false) "warning" else "info", "lease",
                    (if (armed == false) "Trading disarmed" else "Trading armed") + str(d, "reason").orEmpty().takeIf { it.isNotBlank() }?.let { ": $it" }.orEmpty(),
                    pick(d, setOf("armed", "reason")), account, currency, now, id)
            }
            "mutation" -> {
                val result = obj(d, "result")
                val command = obj(d, "command")
                val ok = str(result, "ok") == "true"
                val auto = str(d, "auto") == "true"
                if (ok && auto && str(command, "type") == "modify_position") return null
                val type = str(command, "type").orEmpty().ifBlank { "order" }
                val symbol = str(command, "symbol").orEmpty()
                val what = listOf(if (auto) "auto" else "", type.replace('_', ' '), symbol).filter { it.isNotBlank() }.joinToString(" ")
                val message = if (ok) "$what: done" else "$what: refused" + str(result, "error").orEmpty().takeIf { it.isNotBlank() }?.let { " ($it)" }.orEmpty() +
                    str(result, "retcode")?.let { " retcode $it" }.orEmpty()
                val detail = buildJsonObject {
                    str(d, "id")?.let { put("id", it) }
                    put("auto", auto)
                    put("command", pick(command, COMMAND_FIELDS))
                    put("result", pick(result, RESULT_FIELDS))
                }
                row(if (ok) "info" else "error", if (ok) "order" else "order_refused", message, detail, account, currency, now, id)
            }
            "position_opened", "position_closed" -> {
                val detail = pick(d, setOf("ticket", "symbol", "side", "volume", "price", "profit", "source", "sl", "tp"))
                val words = if (ev.type == "position_opened") "Opened" else "Closed"
                row("info", ev.type, listOf(words, str(d, "side").orEmpty(), str(d, "volume").orEmpty(), str(d, "symbol").orEmpty())
                    .filter { it.isNotBlank() }.joinToString(" ") + (str(d, "profit")?.takeIf { ev.type == "position_closed" }?.let { ", profit $it" }.orEmpty()),
                    detail, account, currency, now, id)
            }
            else -> null
        }
    }

    /** The account now: login, currency, balance, equity and the open positions. */
    fun snapshot(s: CoreState, now: Long, id: String = UUID.randomUUID().toString()): DeviceLog {
        val detail = buildJsonObject {
            put("login", s.login)
            put("server", s.server)
            put("mode", s.accountMode.orEmpty())
            put("currency", s.currency)
            put("balance", s.balance)
            put("equity", s.equity)
            put("margin", s.margin)
            put("open", s.positions.size)
            put("positions", buildJsonArray {
                for (p in s.positions.take(SNAPSHOT_POSITIONS)) add(buildJsonObject {
                    put("ticket", p.ticket); put("symbol", p.symbol); put("side", p.side); put("lots", p.volume)
                    put("open", p.priceOpen); put("sl", p.sl); put("tp", p.tp); put("profit", p.profit)
                })
            })
            s.dailyTarget?.let { put("daily_target", target(it)) }
            put("engine_armed", s.engine.armed)
        }
        val message = "Balance ${s.balance} ${s.currency}, equity ${s.equity}, ${s.positions.size} open"
        return row("info", "snapshot", message, detail, s.login, s.currency, now, id)
    }

    /** Characters of a signal's text a row keeps: enough to see what was posted. */
    const val SIGNAL_TEXT = 300

    /**
     * What the engine did with one post from a channel, traded or not and
     * why ("ignored: ChannelOff"): the rows that show why an account did not
     * trade, which nothing else on the phone records.
     */
    fun signalDecision(r: com.golddesk.mobile.data.SignalRecord, account: Long, currency: String, now: Long, id: String = UUID.randomUUID().toString()): DeviceLog {
        val outcome = str(r.result, "outcome").orEmpty()
        val reason = str(r.result, "reason").orEmpty()
        val detail = buildJsonObject {
            put("record", r.id)
            put("received_ms", r.receivedMs)
            put("channel_id", r.message.channelId)
            put("channel", r.message.channel)
            put("message_id", r.message.messageId)
            put("edited", r.message.edited)
            put("outcome", outcome)
            put("reason", reason)
            put("text", r.message.text.trim().take(SIGNAL_TEXT))
        }
        val level = if (outcome == "error" || outcome == "refused") "warning" else "info"
        return row(level, "signal", "${r.message.channel}: ${outcome.ifBlank { "handled" }}" + reason.takeIf { it.isNotBlank() }?.let { " ($it)" }.orEmpty(),
            detail, account, currency, now, id)
    }

    /**
     * How the phone is set to trade: armed or not, each channel's mode, each
     * strategy on or off. Names and switches only, never a password or token.
     */
    fun setupDetail(settings: com.golddesk.mobile.data.CoreSettings, armed: Boolean): JsonObject = buildJsonObject {
        put("armed", armed)
        put("channels", buildJsonArray {
            for (c in settings.signalChannels) add(buildJsonObject { put("id", c.id); put("name", c.name); put("mode", c.mode) })
        })
        put("strategies", buildJsonArray {
            for (st in settings.strategies) add(buildJsonObject {
                put("name", st.name); put("enabled", st.enabled); put("timeframe", st.timeframe)
                put("symbols", buildJsonArray { st.symbols.forEach { add(JsonPrimitive(it)) } })
            })
        })
    }

    fun setup(detail: JsonObject, account: Long, currency: String, now: Long, id: String = UUID.randomUUID().toString()): DeviceLog {
        val channels = (detail["channels"] as? JsonArray).orEmpty()
        val on = channels.count { (it as? JsonObject)?.let { c -> str(c, "mode") } in setOf("auto", "notify") }
        val strategies = (detail["strategies"] as? JsonArray).orEmpty().count { (it as? JsonObject)?.let { s -> str(s, "enabled") } == "true" }
        val armed = str(detail, "armed") == "true"
        val message = "${if (armed) "Armed" else "Not armed"}; $on of ${channels.size} channels on; $strategies strategies on"
        // Sent whole when it fits; a long channel list is cut to the switches that matter.
        val fits = detail.toString().toByteArray().size <= MAX_DETAIL_BYTES
        val sent = if (fits) detail else buildJsonObject {
            put("armed", armed)
            put("channels_on", JsonArray(channels.filter { (it as? JsonObject)?.let { c -> str(c, "mode") } != "off" }.take(60)))
            put("channels_total", channels.size)
            detail["strategies"]?.let { put("strategies", it) }
        }
        return row(if (armed) "info" else "warning", "setup", message, sent, account, currency, now, id)
    }

    private fun target(t: DailyTargetState) = buildJsonObject {
        put("day", t.day); put("start_equity", t.startEquity); put("gain_pct", t.gainPct)
        put("target_pct", t.targetPct); put("hit", t.hit); put("mode", t.mode)
    }

    private fun sameTarget(a: DailyTargetState?, b: DailyTargetState?) =
        a?.day == b?.day && a?.hit == b?.hit && a?.mode == b?.mode && a?.targetPct == b?.targetPct

    /**
     * A row when the daily target changed between two looks: a new day, hit,
     * a new target or mode, or the rule turned on or off. Null when the same.
     */
    fun dailyTargetChange(before: DailyTargetState?, now: DailyTargetState?, account: Long, currency: String, at: Long, id: String = UUID.randomUUID().toString()): DeviceLog? {
        if (sameTarget(before, now)) return null
        val message = when {
            now == null -> "Daily target off"
            before == null -> "Daily target on: ${now.targetPct}% (${now.mode})"
            now.hit && !before.hit -> "Daily target hit: ${now.gainPct}% of ${now.targetPct}% (${now.mode})"
            now.day != before.day -> "Daily target: new day ${now.day}"
            else -> "Daily target now ${now.targetPct}% (${now.mode})"
        }
        return row("info", "daily_target", message, now?.let(::target) ?: JsonObject(emptyMap()), account, currency, at, id)
    }

    /** Who or what closed a trade, from the broker's closing deals. */
    fun closedBy(t: com.golddesk.mobile.ui.Trade): String {
        val comments = t.deals.filter { it.entry == "out" || it.entry == "in_out" || it.entry == "out_by" }.map { it.comment.trim() }.filter { it.isNotBlank() }
        val lower = comments.map { it.lowercase() }
        return when {
            t.closeReason == "sl" -> "stop loss"
            t.closeReason == "tp" -> "take profit"
            lower.any { it.startsWith("[so") || it.contains("stop out") } -> "stop out"
            comments.isNotEmpty() -> comments.last()
            else -> "not stated (MT5, the app or the broker)"
        }
    }

    /** A row for one closed trade, as MT5's deals have it. */
    fun closedTrade(t: com.golddesk.mobile.ui.Trade, account: Long, currency: String, now: Long, id: String = UUID.randomUUID().toString()): DeviceLog {
        val by = closedBy(t)
        val detail = buildJsonObject {
            put("ticket", t.positionId); put("symbol", t.symbol); put("side", t.side); put("lots", t.volume)
            put("entry", t.entry); put("exit", t.exit); put("profit", t.profit + t.swap + t.commission)
            put("opened_s", t.openTime); put("closed_s", t.closeTime); put("closed_by", by)
            t.closeLevel?.let { put("close_level", it) }
            put("close_comments", buildJsonArray {
                t.deals.filter { it.entry != "in" }.map { it.comment.trim() }.filter { it.isNotBlank() }.take(10).forEach { add(JsonPrimitive(it.take(200))) }
            })
        }
        return row("info", "trade_closed", "Closed ${t.side} ${t.volume} ${t.symbol} (${t.positionId}) by $by", detail, account, currency, now, id)
    }

    /** The closed trades not logged yet, oldest first. */
    fun freshCloses(trades: List<com.golddesk.mobile.ui.Trade>, logged: Set<Long>): List<com.golddesk.mobile.ui.Trade> =
        trades.filter { it.closeTime > 0 && it.positionId > 0 && it.positionId !in logged }.sortedBy { it.closeTime }

    /** The request body for a batch. */
    fun body(rows: List<DeviceLog>, deviceId: String, model: String, appVersion: String): JsonObject = buildJsonObject {
        put("device", buildJsonObject { put("id", deviceId); put("model", model); put("app_version", appVersion) })
        put("logs", JsonArray(rows.map { HubJson.encodeToJsonElement(DeviceLog.serializer(), it) }))
    }
}

/**
 * The rows waiting for the hub, in a file so a restart or a day offline loses
 * none. Bounded: past [maxRows] rows or [maxBytes] the oldest go, and a row
 * saying how many went is sent in their place, so nothing goes unnoticed.
 * A row leaves only once the hub has taken it ([remove]).
 */
class DeviceLogQueue(
    private val file: File,
    val maxRows: Int = 5000,
    val maxBytes: Long = 4_000_000,
    private val clock: () -> Long = System::currentTimeMillis,
    private val newId: () -> String = { UUID.randomUUID().toString() },
) {
    private val json = Json { ignoreUnknownKeys = true; explicitNulls = false; encodeDefaults = true }
    private val meta = File(file.path + ".dropped")
    private val lock = Any()
    private var lines: ArrayDeque<String>? = null
    private var bytes = 0L
    /** Rows dropped and not yet told to the hub, and the id of the row that tells it. */
    private var dropped = 0
    private var markerId = ""
    private var markerSent = 0

    private fun load(): ArrayDeque<String> {
        lines?.let { return it }
        val out = ArrayDeque<String>()
        var bad = 0
        if (file.exists()) runCatching {
            file.forEachLine { l ->
                if (l.isBlank()) return@forEachLine
                if (runCatching { json.decodeFromString(DeviceLog.serializer(), l) }.isSuccess) out.addLast(l) else bad++
            }
        }
        meta.takeIf { it.exists() }?.readText()?.split(',')?.let { p ->
            dropped = p.getOrNull(0)?.trim()?.toIntOrNull() ?: 0
            markerId = p.getOrNull(1)?.trim().orEmpty()
        }
        lines = out
        bytes = out.sumOf { it.length + 1L }
        if (bad > 0) { dropped += bad; rewrite() }
        return out
    }

    private fun rewrite() {
        val l = lines ?: return
        file.parentFile?.mkdirs()
        val tmp = File(file.path + ".tmp")
        tmp.bufferedWriter().use { w -> l.forEach { w.write(it); w.write("\n") } }
        if (!tmp.renameTo(file)) { file.delete(); tmp.renameTo(file) }
        writeMeta()
    }

    private fun writeMeta() {
        if (dropped > 0) meta.writeText("$dropped,$markerId") else meta.delete()
    }

    fun add(log: DeviceLog) = synchronized(lock) {
        val l = load()
        val line = json.encodeToString(DeviceLog.serializer(), log)
        l.addLast(line)
        bytes += line.length + 1
        if (l.size > maxRows || bytes > maxBytes) {
            // Make room for a tenth more at once, so a phone long offline
            // rewrites the file now and then, not on every row.
            val rows = maxRows - maxRows / 10
            val size = maxBytes - maxBytes / 10
            var n = 0
            while (l.size > 1 && (l.size > rows || bytes > size)) { bytes -= l.removeFirst().length + 1; n++ }
            dropped += n
            if (markerId.isEmpty()) markerId = newId()
            rewrite()
        } else {
            file.parentFile?.mkdirs()
            file.appendText(line + "\n")
        }
    }

    val size: Int get() = synchronized(lock) { load().size }
    val droppedCount: Int get() = synchronized(lock) { load(); dropped }

    /**
     * The oldest rows, at most [rows] and about [maxBytes] of them (always at
     * least one), the row telling of dropped ones first.
     */
    fun batch(rows: Int = DeviceLogs.BATCH_ROWS, maxBytes: Int = DeviceLogs.BATCH_BYTES): List<DeviceLog> = synchronized(lock) {
        val l = load()
        val out = mutableListOf<DeviceLog>()
        var used = 0
        if (dropped > 0) {
            if (markerId.isEmpty()) markerId = newId()
            markerSent = dropped
            out += DeviceLog(markerId, clock(), "warning", "logs_dropped", "$dropped older log entries were dropped before they could be sent")
        }
        for (line in l) {
            if (out.size >= rows || (out.isNotEmpty() && used + line.length > maxBytes)) break
            json.decodeFromString(DeviceLog.serializer(), line).let { out += it; used += line.length }
        }
        out
    }

    /** The rows the hub has taken. */
    fun remove(ids: Set<String>) = synchronized(lock) {
        val l = load()
        if (markerId.isNotEmpty() && markerId in ids) {
            dropped = (dropped - markerSent).coerceAtLeast(0)
            markerSent = 0
            markerId = if (dropped > 0) newId() else ""
        }
        val before = l.size
        l.removeAll { line -> runCatching { json.decodeFromString(DeviceLog.serializer(), line).id in ids }.getOrDefault(false) }
        bytes = l.sumOf { it.length + 1L }
        if (l.size != before) rewrite() else writeMeta()
    }

    /** One row the hub refuses whatever is done: counted as dropped and told. */
    fun reject(id: String) = synchronized(lock) {
        val l = load()
        if (l.removeAll { line -> runCatching { json.decodeFromString(DeviceLog.serializer(), line).id == id }.getOrDefault(false) }) {
            dropped++
            if (markerId.isEmpty()) markerId = newId()
            bytes = l.sumOf { it.length + 1L }
            rewrite()
        }
    }

    /** Everything, when the member turns the logs off. */
    fun clear() = synchronized(lock) {
        lines = ArrayDeque()
        bytes = 0; dropped = 0; markerId = ""; markerSent = 0
        file.delete(); meta.delete()
    }
}
