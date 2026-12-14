package com.golddesk.mobile.orderflow.sources

import android.content.Context
import com.golddesk.mobile.orderflow.OrderFlowSettings
import android.content.SharedPreferences
import com.golddesk.mobile.hub.HubJson
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.time.LocalDate
import java.time.ZoneOffset
import java.util.Locale

/** Where gold order flow comes from. */
enum class GoldRoute(val id: String, val words: String) {
    /** [words] name gold; another market uses [CmeMarket.ownWords]. */
    OWN("own", "Your own data (COMEX futures)"),
    BRAND("brand", "Your brand's data"),
    BROKER("broker", BROKER_DEPTH_LABEL);

    companion object {
        fun byId(id: String?): GoldRoute = entries.firstOrNull { it.id == id } ?: OWN
    }
}

const val BROKER_DEPTH_LABEL = "Broker depth: this broker's own liquidity, not the whole market"

/** The member's gold choices. Nothing secret: keys live in [CredentialVault]. */
data class GoldPrefs(
    val route: GoldRoute = GoldRoute.OWN,
    val provider: GoldProvider? = null,
    val root: GoldRoot = GoldRoot.GC,
    /** Show external futures data on the chart independently of strategy signal consumption. */
    val chartDataEnabled: Boolean = true,
    /** Allow strategies to consume external futures signals (fail-closed; off by default). */
    val strategySignalsEnabled: Boolean = false,
) {
    val feedToggles: ExternalFeedToggles
        get() = ExternalFeedToggles(chartDataEnabled = chartDataEnabled, strategySignalsEnabled = strategySignalsEnabled)
}

class GoldSettings(context: Context) {
    private val prefs: SharedPreferences = context.applicationContext.getSharedPreferences("orderflow_gold", Context.MODE_PRIVATE)

    fun load(): GoldPrefs = GoldPrefs(
        route = GoldRoute.byId(prefs.getString("route", null)),
        provider = GoldProvider.byId(prefs.getString("provider", null)),
        root = GoldRoot.entries.firstOrNull { it.code == prefs.getString("root", null) } ?: GoldRoot.GC,
        chartDataEnabled = prefs.getBoolean("chart_data_enabled", true),
        strategySignalsEnabled = prefs.getBoolean("strategy_signals_enabled", false),
    )

    fun save(p: GoldPrefs) {
        prefs.edit()
            .putString("route", p.route.id)
            .putString("provider", p.provider?.id)
            .putString("root", p.root.code)
            .putBoolean("chart_data_enabled", p.chartDataEnabled)
            .putBoolean("strategy_signals_enabled", p.strategySignalsEnabled)
            .apply()
    }
}

/**
 * Broker depth through the app's native MT5 connection. The MT5 library can
 * subscribe to a broker's book (mt5-session `subscribe_depth`, command 52),
 * but the engine the app runs does not pass it to the app yet, and books with
 * orders in them have not been checked against a live broker. Off until both
 * are done (docs/ORDERFLOW_GOLD.md, MT5 broker depth).
 */
object BrokerDepth {
    const val AVAILABLE = false
}

/**
 * The phone-wide gold order flow: the vault, the saved choices, and one
 * runner for whatever the member saved. A new runner only when the provider,
 * the credentials or the contract month change; each market has its own.
 */
object GoldOrderFlow {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private val _changes = MutableStateFlow(0)
    /** Bumped whenever saved gold settings or credentials change. */
    val changes: StateFlow<Int> = _changes

    @Volatile private var vault: CredentialVault? = null
    private val runners = HashMap<CmeMarket, GoldOrderFlowRunner>()

    fun vault(context: Context): CredentialVault =
        vault ?: synchronized(this) { vault ?: CredentialVault.create(context).also { vault = it } }

    fun changed() { _changes.value = _changes.value + 1 }

    fun today(): LocalDate = LocalDate.now(ZoneOffset.UTC)

    /**
     * The runner for the saved settings, or null with nothing usable saved.
     * Reads the Keystore: call it off the main thread.
     */
    fun runner(context: Context, prefs: GoldPrefs, market: CmeMarket = CmeMarket.GOLD, today: LocalDate = today()): GoldOrderFlowRunner? {
        val p = prefs.provider?.takeIf { it.usable } ?: return drop()
        val creds = (vault(context).read(p) as? VaultRead.Found)?.credentials ?: return drop()
        val contract = market.active(prefs.root, today)
        // The chart's Quiet/Normal/Busy also tunes what the engine detects.
        val sensitivity = runCatching { OrderFlowSettings(context, true, market.takeIf { !it.gold }?.root).load().markLevel.sensitivityPct }.getOrNull()
        synchronized(this) {
            runners[market]?.let { r ->
                if (r.credentials == creds && r.contract == contract && r.sensitivityPct == sensitivity) return r
                scope.launch { r.stop() }
            }
            return GoldOrderFlowRunner(GoldSources.create(p), creds, contract, scope, sensitivityPct = sensitivity).also { runners[market] = it }
        }
    }

    private fun drop(): GoldOrderFlowRunner? {
        val old = synchronized(this) { runners.values.toList().also { runners.clear() } }
        for (r in old) scope.launch { r.stop() }
        return null
    }
}

/** "Test connection": connect, wait for the first quote and depth, and say plainly what happened. */
object GoldConnectionTest {
    sealed interface Result {
        val words: String
        data class Ok(override val words: String) : Result
        data class Partial(override val words: String) : Result
        data class Failed(override val words: String) : Result
    }

    suspend fun run(
        source: GoldSource,
        credentials: GoldCredentials,
        contract: GoldContract,
        timeoutMs: Long = 20_000,
        clock: () -> Long = System::currentTimeMillis,
    ): Result {
        credentials.provider.reason?.let { return Result.Failed("✗ $it") }
        credentials.missing()?.let { return Result.Failed("✗ Enter your ${it.label.lowercase(Locale.UK)} first.") }
        val market = contract.market
        fun price(v: Double) = market.price(v)
        val t0 = clock()
        var quote: GoldMsg.Quote? = null
        var book = false
        var trades = 0
        val finished = try {
            withTimeoutOrNull(timeoutMs) {
                source.connect(credentials, contract).first { m ->
                    when (m) {
                        is GoldMsg.Quote -> quote = m
                        is GoldMsg.Snapshot -> book = book || m.bids.isNotEmpty() || m.asks.isNotEmpty()
                        is GoldMsg.Diff -> book = true
                        is GoldMsg.Trade -> trades++
                        is GoldMsg.Reset -> {}
                    }
                    book && quote != null
                }
            } != null
        } catch (e: CancellationException) {
            throw e
        } catch (e: GoldSourceException) {
            return Result.Failed("✗ " + (e.message ?: "Your provider refused the connection."))
        } catch (e: Exception) {
            return Result.Failed("✗ Could not connect to ${credentials.provider.title}.")
        } finally {
            source.disconnect()
        }
        val q = quote
        val secs = String.format(Locale.UK, "%.1f", (clock() - t0) / 1000.0)
        return when {
            finished && q != null -> Result.Ok(
                "✓ Connected. ${contract.words}: bid ${price(q.bid)}, offer ${price(q.ask)}, with market depth. " +
                    "First data after $secs s.",
            )
            q != null -> Result.Partial(
                "▲ Connected and prices arrive (bid ${price(q.bid)}, offer ${price(q.ask)}), but no market depth came. " +
                    "Your subscription may not include ${market.exchange} depth (Level 2)${market.billed}, or the market may be closed.",
            )
            book || trades > 0 -> Result.Partial("▲ Connected and depth arrives, but no best bid and offer came yet. Try again in a moment.")
            else -> Result.Partial(
                "▲ Signed in, but no ${market.label} prices came in ${timeoutMs / 1000} seconds. The market may be closed " +
                    "(${market.exchange} ${market.label} trades Sunday to Friday, 6 pm to 5 pm New York time), or your subscription may not include ${market.exchange}${market.billed}.",
            )
        }
    }

}

/** The brand-licensed route: available when the hub's order flow lists gold. */
object BrandGold {
    const val SYMBOL = "XAUUSD"

    /** True when `GET /v1/orderflow` says order flow is on and lists XAUUSD. */
    fun listsGold(body: String): Boolean {
        val o = runCatching { HubJson.parseToJsonElement(body) }.getOrNull() as? JsonObject ?: return false
        if ((o["enabled"] as? JsonPrimitive)?.content != "true") return false
        val syms = o["symbols"] as? JsonArray ?: return false
        return syms.any { ((it as? JsonObject)?.get("sym") as? JsonPrimitive)?.content == SYMBOL }
    }
}
