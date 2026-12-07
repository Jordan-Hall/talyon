package com.golddesk.mobile.data

import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * The strategies this phone can run itself, in its own engine, on its own
 * closed candles: the desk's H1 breakout, for BTC and for gold.
 *
 * Parameters match gd-core's `rules::h1_breakout::Model::btc()` / `gold()`,
 * which match the desk's harness.env (`STRATEGY_ID_BTCUSD=h1_breakout_v1`).
 * Both start off; nothing trades until the owner turns one on.
 */
object LocalStrategies {
    const val KIND = "h1_breakout"

    enum class Preset(
        val id: String,
        val market: String,
        val title: String,
        /** What the owner reads before turning it on. */
        val note: String,
        /** Positive in the desk's replays; gold is not. */
        val proven: Boolean,
        val stopAtr: Double,
        val h4: String,
        val maxMomAtr: Double,
        val minStop: Double,
    ) {
        BTC("h1_breakout", "BTCUSD", "BTC H1 breakout",
            "Runs on this phone and trades real money: an H1 close beyond the last 12 hours' range, 1.5× ATR stop, 3R target, at the broker.",
            proven = false, stopAtr = 1.5, h4 = "not_against", maxMomAtr = 3.0, minStop = 65.0),
        GOLD("gold_breakout_h1", "XAUUSD", "Gold H1 breakout",
            "Unverified edge in out-of-sample testing. Off unless you choose otherwise; trades real money when on.",
            proven = false, stopAtr = 1.0, h4 = "with", maxMomAtr = 0.0, minStop = 3.5),
    }

    /** The preset as gd-core reads it, switched off. */
    fun strategy(p: Preset, brokerSymbol: String): Strategy = Strategy(
        id = p.id,
        name = p.title,
        enabled = false,
        symbols = listOf(brokerSymbol),
        timeframe = "H1",
        entry = Entry(kind = KIND, model = buildJsonObject {
            put("lookback", 12)
            put("stop_atr", p.stopAtr)
            put("h4", p.h4)
            put("max_mom_atr", p.maxMomAtr)
            put("max_bar_atr", 0.0)
            put("min_stop", p.minStop)
            put("max_spread_fraction", 0.10)
            // BTC trades every hour: a missing hour is re-read from the broker before deciding.
            put("continuous", p == Preset.BTC)
        }),
        withBiasOnly = false,
        riskPct = 1.0,
        stop = StopMode("atr", padAtr = null, multiple = p.stopAtr),
        tpR = 3.0,
        // BTC trades at weekends; the session is any hour, every day.
        session = Session(startMinute = 0, endMinute = 0, days = List(7) { true }),
        maxPositions = 1,
        cooldownBars = 0,
        dailyLossStop = 0.0,
    )

    fun isOn(p: Preset, strategies: List<Strategy>): Boolean =
        strategies.any { it.id == p.id && it.enabled && it.entry.kind == KIND }

    /**
     * "Close when the hourly trend turns against the trade": the owner's
     * choice, or the preset's default (on for BTC, as the desk runs it; off for gold).
     */
    fun h1AgainstOn(p: Preset, s: Strategy?): Boolean = s?.exitH1Against ?: (p == Preset.BTC)

    /**
     * [settings] with [p]'s risk per trade and hourly exit set.
     * A missing preset is added switched off; its switch and every other edit stay.
     */
    fun setOptions(settings: CoreSettings, p: Preset, brokerSymbol: String, riskPct: Double, h1Against: Boolean): CoreSettings {
        require(riskPct > 0 && riskPct <= 100) { "Risk per trade is more than 0% and at most 100%" }
        val existing = settings.strategies.firstOrNull { it.id == p.id }
        val next = (existing ?: strategy(p, brokerSymbol)).copy(riskPct = riskPct, exitH1Against = h1Against)
        val strategies = if (existing == null) settings.strategies + next
            else settings.strategies.map { if (it.id == p.id) next else it }
        return settings.copy(strategies = strategies)
    }

    /** The broker's name for the preset's market, or the plain name when it does not list it. */
    fun brokerSymbol(p: Preset, brokerSymbols: Collection<String>): String =
        BrandSymbols.resolve(p.market, brokerSymbols) ?: p.market

    /**
     * [settings] with [p] on or off. A missing preset is added (so installs
     * from before this existed get it too); one already there keeps the
     * owner's edits and only its switch changes. Turning it on also watches
     * its market, since the engine only streams prices for its own symbols.
     */
    fun set(settings: CoreSettings, p: Preset, brokerSymbol: String, on: Boolean): CoreSettings {
        val existing = settings.strategies.firstOrNull { it.id == p.id }
        val next = (existing ?: strategy(p, brokerSymbol)).copy(enabled = on)
        val strategies = if (existing == null) settings.strategies + next
            else settings.strategies.map { if (it.id == p.id) next else it }
        val symbols = if (on && next.symbols.any { it !in settings.symbols }) (settings.symbols + next.symbols).distinct() else settings.symbols
        return settings.copy(strategies = strategies, symbols = symbols)
    }
}
