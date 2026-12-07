package com.golddesk.mobile.orderflow.sources

import com.golddesk.mobile.orderflow.OrderFlowAlign
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.channelFlow
import kotlinx.coroutines.launch
import java.io.BufferedInputStream
import java.io.DataInputStream
import java.io.EOFException
import java.io.InputStream
import java.net.InetSocketAddress
import java.net.Socket
import java.net.UnknownHostException
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest

/**
 * Databento's live gateway (the "raw" live API): plain TCP to
 * `<dataset>.lsg.databento.com:13000`, a text sign-in where the key itself is
 * never sent (the phone answers a challenge with SHA-256 of
 * "challenge|key"), then binary DBN records. Layouts follow Databento's own
 * open-source clients (github.com/databento/databento-rs, src/live/protocol.rs;
 * github.com/databento/dbn, rust/dbn/src/record.rs). No WebSocket is offered,
 * so a browser cannot use it; a phone can.
 *
 * Schema: `mbp-10`. Every record carries the whole top ten levels each side
 * after the event, and trades come in the same stream with the aggressor's
 * side, so one subscription gives depth and trades.
 */
object DatabentoProtocol {
    const val DATASET = "GLBX.MDP3"
    const val PORT = 13_000
    const val SCHEMA = "mbp-10"

    const val RTYPE_MBP10: Int = 0x0A
    const val RTYPE_ERROR: Int = 0x15
    const val RTYPE_SYMBOL_MAPPING: Int = 0x16
    const val RTYPE_SYSTEM: Int = 0x17

    const val MBP10_BYTES = 368
    /** Databento's "no price" value. */
    const val UNDEF_PRICE = Long.MAX_VALUE

    fun host(dataset: String = DATASET): String = dataset.replace('.', '-').lowercase() + ".lsg.databento.com"

    /** `auth=<sha256 hex of "challenge|key">-<last five of key>|dataset=...|encoding=dbn|...` plus newline. */
    fun authReply(challenge: String, apiKey: String, dataset: String = DATASET, client: String = "Android/1"): String {
        val digest = MessageDigest.getInstance("SHA-256").digest("$challenge|$apiKey".toByteArray(Charsets.UTF_8))
        val hex = digest.joinToString("") { b -> val v = b.toInt() and 0xff; "${Character.forDigit(v shr 4, 16)}${Character.forDigit(v and 0xf, 16)}" }
        val bucket = apiKey.takeLast(5)
        return "auth=$hex-$bucket|dataset=$dataset|encoding=dbn|compression=none|ts_out=0|client=$client\n"
    }

    fun subscription(rawSymbol: String): String =
        "schema=$SCHEMA|stype_in=raw_symbol|symbols=$rawSymbol|snapshot=0|is_last=1\n"

    const val START = "start_session\n"

    /** `key=value|key=value` as a map. */
    fun fields(line: String): Map<String, String> =
        line.trim().split('|').mapNotNull { kv -> kv.indexOf('=').takeIf { it > 0 }?.let { kv.substring(0, it) to kv.substring(it + 1) } }.toMap()

    /** 1e-9 fixed price to tenths of a dollar, rounded; null for none. */
    fun tenths(px: Long): Long? {
        return units(px, 1)
    }

    /** 1e-9 fixed price to units of 10^-[decimals], rounded; null for none. */
    fun units(px: Long, decimals: Int): Long? {
        if (px == UNDEF_PRICE || px <= 0) return null
        var unit = 1L
        repeat(9 - decimals) { unit *= 10 }
        return Math.floorDiv(px + unit / 2, unit)
    }
}

/** One MBP-10 record as this app reads it. */
data class Mbp10(
    val tsEventNs: Long,
    val price: Long,
    val size: Long,
    val action: Char,
    val side: Char,
    val bids: List<GoldLevel>,
    val asks: List<GoldLevel>,
)

sealed interface DbnRecord {
    data class Book(val m: Mbp10) : DbnRecord
    data class Error(val text: String) : DbnRecord
    data class System(val text: String) : DbnRecord
    data object Other : DbnRecord
}

/** Reads DBN: the metadata header once, then length-prefixed little-endian records. */
class DbnReader(input: InputStream, private val decimals: Int = 1) {
    private val data = DataInputStream(if (input is BufferedInputStream) input else BufferedInputStream(input, 64 * 1024))
    private var headerRead = false

    /** The next record; throws [EOFException] at the end of the stream. */
    fun next(): DbnRecord {
        if (!headerRead) {
            val magic = ByteArray(3)
            data.readFully(magic)
            require(String(magic, Charsets.US_ASCII) == "DBN") { "not a DBN stream" }
            data.readUnsignedByte() // version
            val len = Integer.reverseBytes(data.readInt()).toLong() and 0xffffffffL
            require(len in 0..10_000_000) { "implausible DBN metadata" }
            data.readFully(ByteArray(len.toInt()))
            headerRead = true
        }
        val words = data.readUnsignedByte()
        require(words >= 4) { "implausible DBN record" }
        val rest = ByteArray(words * 4 - 1)
        data.readFully(rest)
        val b = ByteBuffer.allocate(words * 4).order(ByteOrder.LITTLE_ENDIAN)
        b.put(words.toByte()); b.put(rest); b.flip()
        return decode(b, decimals)
    }

    companion object {
        fun decode(b: ByteBuffer, decimals: Int = 1): DbnRecord {
            b.order(ByteOrder.LITTLE_ENDIAN)
            val rtype = b.get(1).toInt() and 0xff
            val size = b.limit()
            return when (rtype) {
                DatabentoProtocol.RTYPE_MBP10 -> {
                    if (size < DatabentoProtocol.MBP10_BYTES) return DbnRecord.Other
                    val bids = ArrayList<GoldLevel>(10)
                    val asks = ArrayList<GoldLevel>(10)
                    for (i in 0 until 10) {
                        val o = 48 + i * 32
                        val bp = DatabentoProtocol.units(b.getLong(o), decimals)
                        val ap = DatabentoProtocol.units(b.getLong(o + 8), decimals)
                        val bs = b.getInt(o + 16).toLong() and 0xffffffffL
                        val asz = b.getInt(o + 20).toLong() and 0xffffffffL
                        if (bp != null && bs > 0) bids.add(GoldLevel(bp, bs))
                        if (ap != null && asz > 0) asks.add(GoldLevel(ap, asz))
                    }
                    DbnRecord.Book(Mbp10(
                        tsEventNs = b.getLong(8),
                        price = DatabentoProtocol.units(b.getLong(16), decimals) ?: 0L,
                        size = b.getInt(24).toLong() and 0xffffffffL,
                        action = (b.get(28).toInt() and 0xff).toChar(),
                        side = (b.get(29).toInt() and 0xff).toChar(),
                        bids = bids, asks = asks,
                    ))
                }
                DatabentoProtocol.RTYPE_ERROR -> DbnRecord.Error(cString(b, 16))
                DatabentoProtocol.RTYPE_SYSTEM -> DbnRecord.System(cString(b, 16))
                else -> DbnRecord.Other
            }
        }

        private fun cString(b: ByteBuffer, from: Int): String {
            val sb = StringBuilder()
            var i = from
            while (i < b.limit()) {
                val c = b.get(i).toInt() and 0xff
                if (c == 0) break
                sb.append(c.toChar()); i++
            }
            return sb.toString()
        }
    }
}

/**
 * Top-ten books as engine messages: the first is a snapshot, then only the
 * levels that changed (size 0 for a level that left the top ten). A level
 * that falls below the tenth therefore looks pulled; the ladder shows ten
 * levels each side with this provider.
 */
class Mbp10Differ {
    private var bids: Map<Long, Long> = emptyMap()
    private var asks: Map<Long, Long> = emptyMap()
    private var have = false

    fun reset() = synchronized(this) { have = false; bids = emptyMap(); asks = emptyMap() }

    /** The book message for [m], or null when the top ten did not change. */
    fun book(m: Mbp10, t: Long): GoldMsg? = synchronized(this) {
        val nb = m.bids.associate { it.price to it.qty }
        val na = m.asks.associate { it.price to it.qty }
        if (!have) {
            have = true; bids = nb; asks = na
            return@synchronized GoldMsg.Snapshot(t, m.bids, m.asks)
        }
        val db = changes(bids, nb)
        val da = changes(asks, na)
        bids = nb; asks = na
        if (db.isEmpty() && da.isEmpty()) null else GoldMsg.Diff(t, db, da)
    }

    private fun changes(old: Map<Long, Long>, new: Map<Long, Long>): List<GoldLevel> {
        val out = ArrayList<GoldLevel>()
        for ((p, q) in new) if (old[p] != q) out.add(GoldLevel(p, q))
        for (p in old.keys) if (p !in new) out.add(GoldLevel(p, 0))
        return out.sortedBy { it.price }
    }

    companion object {
        /** A trade record as an engine trade; `B` a buying aggressor, `A` a selling one, `N` unknown (dropped). */
        fun trade(m: Mbp10, t: Long): GoldMsg.Trade? {
            if (m.action != 'T' || m.price <= 0 || m.size <= 0) return null
            val buy = when (m.side) { 'B' -> true; 'A' -> false; else -> return null }
            return GoldMsg.Trade(t, m.price, m.size, buy, if (m.tsEventNs > 0) m.tsEventNs / 1_000_000 else t)
        }
    }
}

/** Databento live, from this phone with the member's own key. */
class DatabentoSource(
    private val clock: () -> Long = System::currentTimeMillis,
    private val connectSocket: (String, Int) -> Socket = { host, port ->
        Socket().apply { connect(InetSocketAddress(host, port), 15_000); tcpNoDelay = true }
    },
    private val bufferSize: Int = 20_000,
) : GoldSource {
    override val provider = GoldProvider.DATABENTO
    private val _status = MutableStateFlow<GoldStatus>(GoldStatus.Idle)
    override val status: StateFlow<GoldStatus> = _status
    @Volatile private var socket: Socket? = null
    @Volatile private var differ: Mbp10Differ? = null

    override fun connect(credentials: GoldCredentials, contract: GoldContract): Flow<GoldMsg> = channelFlow {
        val key = credentials["api_key"].trim()
        if (key.length != 32 || !key.all { it.isLetterOrDigit() || it == '-' || it == '_' }) {
            val why = "A Databento API key is 32 characters. Check yours."
            _status.value = GoldStatus.Failed(why)
            throw GoldSourceException(why, fatal = true)
        }
        val d = Mbp10Differ()
        val mine = java.util.concurrent.atomic.AtomicReference<Socket?>(null)
        differ = d
        launch(Dispatchers.IO) {
            _status.value = GoldStatus.Connecting
            val s = try {
                connectSocket(DatabentoProtocol.host(), DatabentoProtocol.PORT)
            } catch (e: UnknownHostException) {
                fail("Could not reach Databento. Check that this phone is online.")
            } catch (e: Exception) {
                fail("Could not connect to Databento.")
            }
            mine.set(s)
            socket = s
            try {
                val input = BufferedInputStream(s.getInputStream(), 64 * 1024)
                val out = s.getOutputStream()
                _status.value = GoldStatus.SigningIn
                readLine(input) // greeting: lsg_version=...
                val cram = DatabentoProtocol.fields(readLine(input))["cram"] ?: fail("Databento did not ask this phone to sign in.")
                out.write(DatabentoProtocol.authReply(cram, key).toByteArray(Charsets.US_ASCII)); out.flush()
                val reply = DatabentoProtocol.fields(readLine(input))
                if (reply["success"] != "1") {
                    fail("Databento did not accept your key" + (reply["error"]?.let { ": " + it.take(200) } ?: "."), fatal = true)
                }
                _status.value = GoldStatus.Subscribing
                out.write(DatabentoProtocol.subscription(contract.engineSymbol).toByteArray(Charsets.US_ASCII))
                out.write(DatabentoProtocol.START.toByteArray(Charsets.US_ASCII)); out.flush()
                val decimals = contract.market.decimals
                val scale = OrderFlowAlign.scale(decimals)
                val reader = DbnReader(input, decimals)
                while (true) {
                    val r = reader.next()
                    val now = clock()
                    when (r) {
                        is DbnRecord.Book -> {
                            if (_status.value != GoldStatus.Live) _status.value = GoldStatus.Live
                            Mbp10Differ.trade(r.m, now)?.let { send(it) }
                            d.book(r.m, now)?.let { send(it) }
                            val bb = r.m.bids.firstOrNull()?.price
                            val ba = r.m.asks.firstOrNull()?.price
                            if (bb != null && ba != null && ba >= bb) send(GoldMsg.Quote(now, bb / scale, ba / scale))
                        }
                        is DbnRecord.Error -> fail("Databento reported: " + r.text.take(200), fatal = r.text.contains("entitle", ignoreCase = true) || r.text.contains("license", ignoreCase = true))
                        is DbnRecord.System, DbnRecord.Other -> {}
                    }
                }
            } catch (e: GoldSourceException) {
                throw e
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: EOFException) {
                fail("Databento closed the connection.")
            } catch (e: Exception) {
                fail("Lost the connection to Databento.")
            } finally {
                runCatching { s.close() }
            }
        }
        awaitClose {
            val own = mine.get()
            runCatching { own?.close() }
            if (socket === own) socket = null
            if (differ === d) differ = null
            if (_status.value !is GoldStatus.Failed) _status.value = GoldStatus.Idle
        }
    }.buffer(bufferSize)

    private fun fail(why: String, fatal: Boolean = false): Nothing {
        _status.value = GoldStatus.Failed(why)
        throw GoldSourceException(why, fatal)
    }

    /** Every record holds the whole top ten, so the next one goes as a snapshot. */
    override fun resnapshot() { differ?.reset() }

    override fun disconnect() { runCatching { socket?.close() } }

    private fun readLine(input: InputStream): String {
        val sb = StringBuilder()
        while (true) {
            val c = input.read()
            if (c < 0) throw EOFException()
            if (c == '\n'.code) return sb.toString()
            if (sb.length > 4096) throw GoldSourceException("Databento sent an unexpected reply.")
            sb.append(c.toChar())
        }
    }
}
