package com.golddesk.mobile.ui

import android.content.Context
import com.golddesk.mobile.data.AccountInUse
import com.golddesk.mobile.data.CalendarView
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.hub.HubSession
import com.golddesk.mobile.hub.RuleSync
import com.golddesk.mobile.paper.HubPaperBook
import com.golddesk.mobile.paper.Keep
import com.golddesk.mobile.paper.Mt5Rules
import com.golddesk.mobile.paper.PaperDesk
import com.golddesk.mobile.paper.PaperMarketData
import com.golddesk.mobile.paper.PaperRules
import com.golddesk.mobile.paper.PhonePaperBook
import com.golddesk.mobile.paper.RuleSources
import kotlinx.coroutines.CancellationException
import kotlinx.serialization.json.JsonObject

/** The page works on a paper account: nothing it says is about a broker. */
internal val LocalOnPaper = androidx.compose.runtime.staticCompositionLocalOf { false }

/** Which account the trader chose to trade on, kept between starts: "mt5", or one paper account. */
internal object PaperInUse {
    private const val FILE = "gd_anon_paper_v1"
    private const val KEY = "account_in_use"
    private const val NAME = "account_in_use_name"
    const val WAIT = "An order is still on its way. Switch once it has been answered."

    private fun prefs(context: Context) = context.applicationContext.getSharedPreferences(FILE, Context.MODE_PRIVATE)
    fun read(context: Context): String = prefs(context).getString(KEY, null)?.takeIf { it.startsWith("paper-") } ?: AccountInUse.MT5
    fun name(context: Context): String = prefs(context).getString(NAME, null)?.ifBlank { null } ?: "Paper"

    fun keyOf(a: PaperAccountUi, onPhone: Boolean) = (if (onPhone) "paper-phone:" else "paper-hub:") + a.id
    fun idOf(key: String, onPhone: Boolean): Long? = key.takeIf { it.startsWith(if (onPhone) "paper-phone:" else "paper-hub:") }?.substringAfter(':')?.toLongOrNull()

    /** False while an order is out: then nothing changed. */
    fun use(context: Context, key: String, name: String = ""): Boolean {
        if (!AccountInUse.switchTo(key)) return false
        prefs(context).edit().putString(KEY, key).putString(NAME, name).apply()
        return true
    }
}

/** The paper accounts' desks, one for each account however many screens show it. */
internal object PaperDesks {
    /** The MT5 account's session, when there is one: for what a paper chart only reads. */
    @Volatile var mt5: CoreSession? = null
    /** Names the MT5 account whose rules hold here too; null when there is none. Until the app has said, its rules count as unread. */
    @Volatile var mt5Account: () -> String? = { "not known yet" }
    private val desks = mutableMapOf<String, PaperDesk>()

    /** An account that was removed leaves nothing for a later one with its number. */
    fun forget(context: Context, key: String) {
        context.applicationContext.getSharedPreferences("gd_paper_desk", Context.MODE_PRIVATE).edit().remove("standing:$key").remove("receipts:$key").apply()
    }

    private fun ready(): CoreClient? = mt5?.takeIf { it.connected }?.client

    /** Null when the account is kept on the hub and nobody is signed in to it. */
    @Synchronized
    fun of(context: Context, hub: HubSession?, signedIn: Boolean, key: String, name: String): PaperDesk? {
        val id = key.substringAfter(':').toLongOrNull() ?: return null
        val onHub = key.startsWith("paper-hub:")
        if (onHub && (hub == null || !signedIn)) return null
        val app = context.applicationContext
        return desks.getOrPut("$key@${System.identityHashCode(hub)}") {
            val prefs = app.getSharedPreferences("gd_paper_desk", Context.MODE_PRIVATE)
            // Written at once: an order's note has to outlive the app being closed the moment after.
            val keep = object : Keep {
                override fun get(key: String) = prefs.getString(key, null)
                override fun put(key: String, value: String?) { prefs.edit().putString(key, value).commit() }
            }
            suspend fun hubBars(symbol: String, tf: String, count: Int, before: Long?): List<CoreBar> {
                val h = hub?.client ?: return emptyList()
                suspend fun from(read: suspend () -> List<CoreBar>) = try { read() } catch (e: CancellationException) { throw e } catch (_: Exception) { emptyList() }
                if (hub.auth.signedIn) from { h.marketBars(symbol, tf, count, before) }.let { if (it.isNotEmpty()) return it }
                return from { h.publicMarketBars(symbol, tf, count, before) }
            }
            val market = object : PaperMarketData {
                override fun engine() = ready()
                override fun engineSymbols(): Collection<String> = mt5?.state?.specs?.keys.orEmpty()
                override suspend fun bars(symbol: String, tf: String, count: Int, before: Long?): List<CoreBar> {
                    hubBars(symbol, tf, count, before).let { if (it.isNotEmpty()) return it }
                    val theirs = com.golddesk.mobile.paper.PaperSymbols.match(symbol, engineSymbols()) ?: return emptyList()
                    return engine()?.bars(theirs, tf, count, before).orEmpty()
                }
            }
            val book = if (onHub) HubPaperBook(hub!!.client, id) else PhonePaperBook(AnonymousPaperStore(app.getSharedPreferences("gd_anon_paper_v1", Context.MODE_PRIVATE)), id) {
                PaperLogic.parsePublicQuotes((hub ?: error("no prices")).client.publicMarketQuotesJson())
            }
            val mine = Mt5Rules(keep, { mt5Account() }) {
                // An engine from before rules existed has none to keep.
                try { ready()?.let { RuleSync.engineBook(it.rawRulebookJson()).rules } } catch (e: CoreError) { if (e.code == 404) emptyList() else throw e }
            }
            val sources = object : RuleSources {
                override suspend fun mt5Rules(): List<JsonObject>? = mine.rules()
                override suspend fun calendar(): CalendarView? = ready()?.calendar()
                override suspend fun bars(symbol: String, tf: String, count: Int) = market.bars(symbol, tf, count, null)
            }
            PaperDesk(book, name, PaperRules(book, sources, keep), market, keep)
        }
    }
}
