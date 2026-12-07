package com.golddesk.mobile.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.hub.HubRuntime
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import java.util.Locale

private val MarketJson = Json { ignoreUnknownKeys = true; isLenient = true }

/**
 * Mobile Pine Script & Strategy Marketplace:
 * - Search, Category, Kind (All / Strategies / Indicators), Sort (Trending / Top Rated / Verified / Installed)
 * - Unforgeable server-verified Backtest & Non-Repainting Badges
 * - Open-Source, Protected IP (run without exposing source), Paid, and Free Trial tiers
 * - 1-tap Boost, Start Trial, Install on Chart, or Open in Pine Studio
 */
@Composable
fun MarketplaceScreen(
    contentPadding: PaddingValues,
    onBack: (() -> Unit)? = null,
    onOpenInStudio: (String) -> Unit,
    onError: (Throwable) -> Unit,
    onInfo: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val hub = remember { HubRuntime.session(context) }

    var query by remember { mutableStateOf("") }
    var category by remember { mutableStateOf("All") }
    var kind by remember { mutableStateOf("all") }
    var sort by remember { mutableStateOf("trending") }
    var verifiedOnly by remember { mutableStateOf(false) }
    var loading by remember { mutableStateOf(false) }
    var items by remember { mutableStateOf<List<JsonObject>>(emptyList()) }
    var tick by remember { mutableStateOf(0) }

    LaunchedEffect(query, category, kind, sort, verifiedOnly, tick) {
        val client = hub?.takeIf { it.auth.signedIn }?.client ?: return@LaunchedEffect
        loading = true
        try {
            val raw = client.marketplaceScripts(query, category, kind, sort, verifiedOnly)
            items = MarketJson.parseToJsonElement(raw).jsonObject["scripts"]?.jsonArray?.map { it.jsonObject }.orEmpty()
        } catch (e: CancellationException) { throw e } catch (e: Exception) {
            onError(e)
        } finally { loading = false }
    }

    Column(Modifier.fillMaxSize().padding(contentPadding)) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            if (onBack != null) TextButton(onClick = onBack) { Text("‹ Back") }
            Text("Script Marketplace", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
            TextButton(onClick = { onOpenInStudio("") }) { Text("+ Pine Studio") }
        }
        if (loading) LinearProgressIndicator(Modifier.fillMaxWidth())

        Column(
            Modifier.weight(1f).verticalScroll(rememberScrollState()).padding(horizontal = 12.dp, vertical = 6.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (hub?.auth?.signedIn != true) {
                WorkspaceCard {
                    Text("Sign in to browse the marketplace", style = MaterialTheme.typography.titleSmall)
                    Hint("Sign in to your brand account to browse, boost, verify, and install Pine strategies & indicators. You can still write and backtest Pine scripts offline in Pine Studio.")
                    Button(onClick = { onOpenInStudio("") }, modifier = Modifier.fillMaxWidth()) { Text("Open Pine Studio offline") }
                }
                return@Column
            }

            OutlinedTextField(
                value = query,
                onValueChange = { query = it.take(60) },
                placeholder = { Text("Search strategies & indicators…") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((k, lbl) in listOf("all" to "All", "strategy" to "Strategies", "indicator" to "Indicators")) {
                    FilterChip(selected = kind == k, onClick = { kind = k }, label = { Text(lbl) })
                }
                FilterChip(selected = verifiedOnly, onClick = { verifiedOnly = !verifiedOnly }, label = { Text("● Verified only") })
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for ((k, lbl) in listOf("trending" to "Trending", "top_rated" to "Top rated", "verified" to "Verified", "most_installed" to "Most installed", "newest" to "Newest")) {
                    FilterChip(selected = sort == k, onClick = { sort = k }, label = { Text(lbl) })
                }
            }
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (cat in listOf("All", "Trend", "Momentum", "Volatility", "Orderflow", "Smart Money", "Scalping")) {
                    FilterChip(selected = category == cat, onClick = { category = cat }, label = { Text(cat) })
                }
            }

            if (items.isEmpty() && !loading) {
                Hint("No marketplace scripts match your filters yet. Publish your first Pine script from Pine Studio!")
            }

            val client = hub.client
            for (s in items) {
                val id = s["id"]?.jsonPrimitive?.longOrNull ?: continue
                val name = s["name"]?.jsonPrimitive?.content ?: "Script"
                val desc = s["description"]?.jsonPrimitive?.content ?: ""
                val owner = s["owner"]?.jsonObject?.get("name")?.jsonPrimitive?.content ?: ""
                val lang = s["language"]?.jsonPrimitive?.content ?: "pine"
                val sKind = s["kind"]?.jsonPrimitive?.content ?: "indicator"
                val tier = s["access_tier"]?.jsonPrimitive?.content ?: "open"
                val boosts = s["boosts"]?.jsonPrimitive?.intOrNull ?: 0
                val rating = s["avg_rating"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                val installs = s["install_count"]?.jsonPrimitive?.intOrNull ?: 0
                val installed = s["installed"]?.jsonPrimitive?.booleanOrNull ?: false
                val entitled = s["entitled"]?.jsonPrimitive?.booleanOrNull ?: true
                val canRead = s["can_read_source"]?.jsonPrimitive?.booleanOrNull ?: true
                val trialDays = s["trial_days"]?.jsonPrimitive?.intOrNull ?: 0
                val badge = s["verified_backtest"]?.takeIf { it is JsonObject }?.jsonObject

                WorkspaceCard {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text(name, style = MaterialTheme.typography.titleSmall, fontWeight = FontWeight.SemiBold)
                            Text("by $owner · ${lang.uppercase()} $sKind · ${tier.replace('_', ' ')}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                        Text("★ ${String.format(Locale.UK, "%.1f", rating)} ($boosts)", style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.primary)
                    }
                    if (desc.isNotBlank()) Text(desc, style = MaterialTheme.typography.bodySmall)

                    if (badge != null) {
                        val pf = badge["profit_factor"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val dd = badge["max_drawdown_pct"]?.jsonPrimitive?.doubleOrNull ?: 0.0
                        val nonRepaint = badge["non_repainting"]?.jsonPrimitive?.booleanOrNull ?: false
                        val sym = badge["symbol"]?.jsonPrimitive?.content ?: ""
                        val tfStr = badge["tf"]?.jsonPrimitive?.content ?: ""
                        Surface(Modifier.fillMaxWidth(), shape = RoundedCornerShape(6.dp), color = ProfitGreen.copy(alpha = 0.14f)) {
                            Text(
                                "● Verified $sym $tfStr · PF ${String.format(Locale.UK, "%.2f", pf)} · DD ${String.format(Locale.UK, "%.1f%%", dd)}" +
                                    if (nonRepaint) " · Non-repainting" else " · Repaint warning",
                                style = MaterialTheme.typography.labelSmall,
                                color = if (nonRepaint) ProfitGreen else WarnAmber,
                                modifier = Modifier.padding(8.dp),
                            )
                        }
                    }

                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (!entitled && trialDays > 0) {
                            Button(onClick = {
                                scope.launch {
                                    runCatching { client.startScriptTrial(id) }
                                        .onSuccess { onInfo("Started $trialDays-day free trial"); tick++ }
                                        .onFailure(onError)
                                }
                            }) { Text("Start $trialDays-day trial") }
                        } else {
                            Button(onClick = {
                                scope.launch {
                                    runCatching { if (installed) client.uninstallScript(id) else client.installScript(id) }
                                        .onSuccess { onInfo(if (installed) "Removed from charts" else "Installed on charts"); tick++ }
                                        .onFailure(onError)
                                }
                            }) { Text(if (installed) "Installed ✓" else "Install ($installs)") }
                        }
                        OutlinedButton(onClick = {
                            scope.launch {
                                runCatching { client.boostScript(id, 5) }
                                    .onSuccess { onInfo("Boosted $name"); tick++ }
                                    .onFailure(onError)
                            }
                        }) { Text("▲ Boost") }
                        if (canRead) {
                            TextButton(onClick = {
                                scope.launch {
                                    runCatching {
                                        val detail = MarketJson.parseToJsonElement(client.scriptDetail(id)).jsonObject
                                        detail["source"]?.jsonPrimitive?.content.orEmpty()
                                    }.onSuccess { src -> if (src.isNotBlank()) onOpenInStudio(src) }.onFailure(onError)
                                }
                            }) { Text("Open code") }
                        }
                    }
                }
            }
        }
    }
}
