package com.golddesk.mobile.widget

import com.golddesk.mobile.data.CoreState
import java.util.Locale

/** What a tap on the chart widget's Buy or Sell does. */
sealed interface TapDecision {
    /** First tap: the button now reads "Tap again to buy 0.01" until [untilMs]. Nothing is sent. */
    data class Arm(val buy: Boolean, val untilMs: Long) : TapDecision
    /** Second tap on the same side inside the window: send the order. */
    data class Send(val buy: Boolean) : TapDecision
    /** Trading from the widget is off: the tap does nothing but say so. */
    data class Ignore(val reason: String) : TapDecision
}

/**
 * The chart widget's tap-again rule, free of Android types so it can be tested.
 *
 * A first tap only arms the button for [WINDOW_MS]. Only a second tap on the same side
 * within that window sends. The window is enforced here by the timestamps, not by a
 * redraw, so a late redraw can never turn a stale arm into an order. Any other tap
 * (the other side, or too late) arms afresh.
 */
object TapAgain {
    const val WINDOW_MS = 3_000L
    /** How long a refusal or result stays on the widget. */
    const val RESULT_MS = 10_000L
    const val OFF = "Trading from widgets is off. Turn it on in Settings > Widgets."

    /**
     * [armedBuy] is the armed side (null when nothing is armed) and [armedUntilMs] when the
     * arm runs out. [enabled] is the Settings switch, read at the moment of the tap.
     */
    fun onTap(enabled: Boolean, armedBuy: Boolean?, armedUntilMs: Long, buy: Boolean, nowMs: Long): TapDecision {
        if (!enabled) return TapDecision.Ignore(OFF)
        val live = armedBuy != null && nowMs <= armedUntilMs && nowMs >= armedUntilMs - WINDOW_MS
        return if (live && armedBuy == buy) TapDecision.Send(buy) else TapDecision.Arm(buy, nowMs + WINDOW_MS)
    }

    /** True when an arm made for [armedUntilMs] still holds at [nowMs], for drawing the button. */
    fun armed(armedUntilMs: Long, nowMs: Long): Boolean = armedUntilMs > 0 && nowMs <= armedUntilMs && nowMs >= armedUntilMs - WINDOW_MS

    fun lots(v: Double): String = String.format(Locale.UK, "%.2f", v)

    /** "Tap again to buy 0.01". */
    fun again(buy: Boolean, lots: Double): String = "Tap again to ${if (buy) "buy" else "sell"} ${lots(lots)}"

    /** The smallest size the widget sends, and the size it sends when set to less. */
    const val MIN_LOTS = 0.01

    /** The largest size Settings offers for the widget. Anything larger was not chosen there, so it is not trusted at a market's maximum. */
    private const val MOST_OFFERED = 0.10

    /** The quick-trade settings with the widget's own size. */
    fun sizedBy(d: com.golddesk.mobile.data.QuickTradeDefaults, lots: Double) = d.copy(mode = "lots", lots = lots, lotsSet = lots <= MOST_OFFERED, lotsWere = 0.0)

    fun validLots(v: Double): Double = if (v.isFinite() && v >= MIN_LOTS) Math.round(v * 100) / 100.0 else MIN_LOTS

    /**
     * Why an order cannot go now, from a fresh read of the engine: not connected, not armed,
     * no price or one older than 10 seconds, or no broker specification. Null when it can.
     */
    fun refusal(st: CoreState, symbol: String, nowMs: Long): String? {
        if (!st.engine.transportUp) return "Not connected to the broker. Open the app to reconnect."
        if (!st.engine.armed) return "The account is not armed. Arm it in the app first."
        val q = st.quotes[symbol] ?: return "No price for $symbol yet. Try again in a moment."
        if (!(q.bid.isFinite() && q.ask.isFinite() && q.bid > 0 && q.ask >= q.bid)) return "No price for $symbol yet. Try again in a moment."
        if (q.timeMs <= 0 || nowMs - q.timeMs !in -5_000L..10_000L) return "The price is older than 10 seconds. Try again when it moves."
        if (st.specs[symbol] == null) return "Waiting for the broker's details for $symbol. Try again in a moment."
        return null
    }

    /** Why the bar is greyed out from the saved snapshot alone, or null when it may be tapped. */
    fun barDisabled(s: WidgetSnapshot?, symbol: String): String? = when {
        s == null || !s.connected -> "Not connected"
        !s.armed -> "Account not armed"
        s.quotes[symbol] == null -> "No price yet"
        else -> null
    }
}
