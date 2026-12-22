package com.golddesk.mobile.ui

import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CompanyFacts
import com.golddesk.mobile.data.CompanyValue
import com.golddesk.mobile.data.MarketInfo
import com.golddesk.mobile.data.MarketInfoWords
import com.golddesk.mobile.hub.HubClient
import kotlinx.coroutines.CancellationException

/**
 * Market data: for a company's shares, what it sells and earns, what the
 * price is asking for that, and its latest announcements; for any market, a
 * way to today's news.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun MarketInfoSheet(hub: HubClient?, symbol: String, label: String, price: Double, onDismiss: () -> Unit) {
    val context = LocalContext.current
    var info by remember(symbol) { mutableStateOf<MarketInfo?>(null) }
    LaunchedEffect(symbol, hub) {
        if (hub != null) info = try { hub.marketInfo(symbol) } catch (e: CancellationException) { throw e } catch (e: Exception) { MarketInfo("unavailable") }
    }
    val company = info?.company
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl).testTag("market-info"),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            Text(company?.name ?: marketName(label), style = MaterialTheme.typography.headlineSmall)
            when {
                hub == null -> Hint("Sign in under Account to see company figures.")
                info == null -> Hint("Getting the figures\u2026")
                company == null -> Hint(MarketInfoWords.missing(info!!.state))
                else -> CompanySections(company, price) { open(context, it) }
            }
            SectionTitle("News")
            for ((words, url) in MarketInfoWords.newsLinks(company, marketName(label))) SettingsLink(words, "Opens in your browser", onClick = { open(context, url) })
            if (company != null) Hint(MarketInfoWords.SOURCE)
        }
    }
}

@Composable
private fun CompanySections(company: CompanyFacts, price: Double, open: (String) -> Unit) {
    val value = remember(company, price) { CompanyValue(company, price) }
    if (company.industry.isNotBlank()) Hint(company.industry)
    SectionTitle("Is it expensive?")
    Surface(color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f), shape = RoundedCornerShape(10.dp), modifier = Modifier.fillMaxWidth()) {
        Column(Modifier.padding(Space.m), verticalArrangement = Arrangement.spacedBy(Space.s)) {
            for (line in value.reading()) Text(line, style = MaterialTheme.typography.bodyLarge)
        }
    }
    val figures = value.figures()
    if (figures.isNotEmpty()) SectionTitle("The figures")
    for (f in figures) Column(Modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text(f.name, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
            Text(f.value, style = MaterialTheme.typography.titleMedium)
        }
        Text(f.meaning, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
    if (company.years.isNotEmpty()) {
        SectionTitle("Year by year")
        for (y in company.years.asReversed()) KeyValue(
            "Year to ${y.to}",
            listOfNotNull(
                y.revenue?.let { "sales " + MarketInfoWords.money(it) },
                y.profit?.let { (if (it < 0) "loss " else "profit ") + MarketInfoWords.money(kotlin.math.abs(it)) },
            ).joinToString(", "),
        )
    }
    if (company.announcements.isNotEmpty()) {
        SectionTitle("Company announcements")
        for (a in company.announcements) SettingsLink(a.title, a.date, onClick = { open(a.url) })
    }
}

/** Opens a web page in the browser; only https addresses. */
private fun open(context: Context, url: String) {
    if (!url.startsWith("https://")) return
    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
}
