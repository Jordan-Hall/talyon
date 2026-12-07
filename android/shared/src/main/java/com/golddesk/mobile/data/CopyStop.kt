package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/**
 * "Stop copying at a loss" for one channel, as the member sets it: when what
 * the channel's trades made and lost since it was set (closed and open
 * together) reaches minus [amount], the engine stops taking its signals and,
 * with [closeTrades], closes its open trades. Off for every channel until
 * turned on. Saved through its own endpoint, never through the settings
 * document, so setting it starts a fresh count.
 */
@Serializable
data class CopyStopSetting(
    val enabled: Boolean = false,
    /** The loss, as a positive number: money, or per cent of the balance. */
    val amount: Double = 0.0,
    /** "money" or "pct_balance". */
    val unit: String = MONEY,
    @SerialName("close_trades") val closeTrades: Boolean = false,
) {
    val isPct: Boolean get() = unit == PCT

    /** What is wrong with it as typed, or null when the engine will take it. */
    fun problem(): String? {
        if (!enabled) return null
        if (amount.isNaN() || amount <= 0.0) return "Stop copying at a loss: type a loss above 0"
        if (isPct && amount > 100.0) return "Stop copying at a loss: at most 100% of the balance"
        return null
    }

    companion object {
        const val MONEY = "money"
        const val PCT = "pct_balance"
    }
}

/** One channel's copy stop and its count, as the engine reports it. */
@Serializable
data class CopyStopStatus(
    @SerialName("channel_id") val channelId: Long = 0,
    val name: String = "",
    @SerialName("copy_stop") val copyStop: CopyStopSetting = CopyStopSetting(),
    val currency: String = "",
    /** When the count started; null while it is off or not started yet. */
    @SerialName("since_ms") val sinceMs: Long? = null,
    /** The limit in money. */
    val limit: Double = 0.0,
    /** Closed plus open since [sinceMs]. */
    val total: Double = 0.0,
    @SerialName("paused_at_ms") val pausedAtMs: Long? = null,
    @SerialName("paused_loss") val pausedLoss: Double? = null,
    /** The engine's own words for why copying stopped. */
    val reason: String? = null,
) {
    val paused: Boolean get() = pausedAtMs != null
}

@Serializable
data class CopyStopList(val channels: List<CopyStopStatus> = emptyList())

/** The words the Trading rules sheet shows for a copy stop. */
object CopyStopWords {
    private val dayMonth = DateTimeFormatter.ofPattern("d MMM", Locale.UK)

    /** "14 Nov", for a time in ms. */
    fun day(ms: Long, zone: ZoneId = ZoneId.systemDefault()): String =
        dayMonth.format(Instant.ofEpochMilli(ms).atZone(zone))

    /** "£120.00": an amount said in a sentence, so without a sign. */
    fun amount(v: Double, currency: String): String = Money.format(Math.abs(v), currency)

    /** "−£20.00", "+£5.00", "£0.00": money signed, in the account's currency. */
    fun signed(v: Double, currency: String): String = Money.format(v, currency, signed = true)

    /** "Copying stopped: this channel lost 120.00 GBP since 14 Nov". */
    fun pausedLine(s: CopyStopStatus, zone: ZoneId = ZoneId.systemDefault()): String? {
        if (!s.paused) return null
        val loss = s.pausedLoss ?: s.total
        val since = s.sinceMs ?: s.pausedAtMs ?: return s.reason
        return "Copying stopped: this channel lost ${amount(loss, s.currency)} since ${day(since, zone)}"
    }

    /** "Stops copying after a loss of 120.00 GBP; its open trades keep their stops". */
    fun summary(c: CopyStopSetting, currency: String): String {
        if (!c.enabled) return "Off: this channel is copied whatever it loses"
        val limit = if (c.isPct) "${ChannelRules.fmt(c.amount)}% of the balance" else amount(c.amount, currency)
        val then = if (c.closeTrades) "its open trades are closed" else "its open trades keep their stops"
        return "Stops copying after a loss of $limit; $then"
    }

    /** "Since 14 Nov: −20.00 GBP of a 120.00 GBP limit". */
    fun progress(s: CopyStopStatus, zone: ZoneId = ZoneId.systemDefault()): String? {
        val since = s.sinceMs ?: return null
        if (!s.copyStop.enabled || s.paused) return null
        return "Since ${day(since, zone)}: ${signed(s.total, s.currency)} of a ${amount(s.limit, s.currency)} limit"
    }
}
