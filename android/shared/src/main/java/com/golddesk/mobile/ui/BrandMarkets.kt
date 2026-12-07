package com.golddesk.mobile.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import com.golddesk.mobile.data.BrandSymbols
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Markets

/**
 * This build's markets, named the way the connected broker names them. Every
 * symbol picker, filter and list goes through this, so a brand limited to a
 * few markets offers only those, and reads `DXY` wherever the broker says
 * `USDX`. Unrestricted builds get [Markets.ALL] and see no difference.
 */
@Composable
fun rememberMarkets(session: CoreSession?): Markets = rememberMarkets(session?.state?.specs?.keys)

@Composable
fun rememberMarkets(brokerSymbols: Collection<String>?): Markets {
    if (BrandSymbols.allowed.isEmpty()) return Markets.ALL
    return remember(brokerSymbols) { BrandSymbols.markets(brokerSymbols.orEmpty()) }
}

/**
 * Keeps an engine hosted on this phone watching every market this build shows.
 * The engine streams prices only for its own symbols, so a market that is only
 * ever a chart (the dollar index) still has to be on its list, under the name
 * this broker found for it. That name is known only once the broker's symbols
 * arrive, so this runs after connecting, not in the engine's start-up config;
 * the engine saves it, and every later start streams all three from the off.
 *
 * The price stream reads its symbols when it opens, so the first time a market
 * is added the engine restarts to pick it up, and only when it is not armed.
 * A remote desk is never edited from here.
 */
@Composable
fun WatchBrandMarkets(session: CoreSession?, phoneHosted: Boolean, onRestart: () -> Unit, onError: (Throwable) -> Unit) {
    val markets = rememberMarkets(session)
    LaunchedEffect(session, markets, phoneHosted) {
        val s = session ?: return@LaunchedEffect
        if (!phoneHosted || markets.symbols.isEmpty()) return@LaunchedEffect
        val current = runCatching { s.client.settings() }.getOrElse { return@LaunchedEffect }
        val next = BrandSymbols.watched(current, markets) ?: return@LaunchedEffect
        runCatching { s.client.putSettingsPreservingChannels(next) }
            .onSuccess { if (s.state?.engine?.armed != true) onRestart() }
            .onFailure(onError)
    }
}
