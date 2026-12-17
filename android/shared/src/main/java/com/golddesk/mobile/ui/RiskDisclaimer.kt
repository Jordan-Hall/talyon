package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp

/**
 * The risk and liability disclaimer, word for word the same as the web
 * (web/src/legal/disclaimer.ts) and iOS (RiskDisclaimer.swift). Change all
 * three together and bump [VERSION] so everyone is asked to accept it again.
 */
object RiskDisclaimer {
    const val VERSION = 1
    const val TITLE = "Use at your own risk"

    fun paragraphs(brand: String): List<String> = listOf(
        "$brand is software provided \"as is\" and \"as available\", without any warranty of any kind, express or implied, including that it is accurate, reliable, available, fit for any purpose or free of errors.",
        "Trading leveraged products such as CFDs, forex, metals, indices and crypto carries a high risk of losing money quickly. You can lose all of the money in your account. Only trade with money you can afford to lose.",
        "The software can contain bugs, faults and delays, including in automatic trading, signal copying, strategies, protections (stop loss, take profit, breakeven, trailing, close in profit, loss limits), prices, charts and the connection to your broker. Orders can be placed, changed, closed or missed in ways you did not intend, and protections can fail to act.",
        "Signals, strategies, backtests, statistics and everything else shown are not financial advice or a recommendation. Signals come from third-party providers. Past and simulated results do not guarantee future results.",
        "You alone are responsible for every trade on your account, whether you placed it or a signal, strategy or the software placed it, and for checking your positions with your broker.",
        "To the fullest extent permitted by law, $brand, its owners, white-label partners, signal providers and developers accept no liability for any loss or damage of any kind, including trading losses and lost profits, and including losses caused by bugs, errors, outages, delays, wrong data, or the software acting or failing to act, however caused and even if told it could happen. Nothing here limits liability that cannot be limited by law.",
        "By using $brand you confirm that you have read, understood and accept this.",
    )

    fun accepted(storedVersion: Int): Boolean = storedVersion >= VERSION
}

/** Full screen, cannot be skipped: the app opens only after the disclaimer is accepted. */
@Composable
fun RiskDisclaimerGate(brand: String, onAccept: () -> Unit) {
    var ticked by remember { mutableStateOf(false) }
    Surface(Modifier.fillMaxSize()) {
        Column(
            Modifier.fillMaxSize().safeDrawingPadding().verticalScroll(rememberScrollState()).padding(24.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            RiskDisclaimerText(brand)
            Row(verticalAlignment = Alignment.CenterVertically) {
                Checkbox(checked = ticked, onCheckedChange = { ticked = it })
                Text("I have read and accept this. I use $brand at my own risk.", fontWeight = FontWeight.SemiBold)
            }
            Button(onClick = onAccept, enabled = ticked, modifier = Modifier.fillMaxWidth()) { Text("Accept and continue") }
        }
    }
}

@Composable
fun RiskDisclaimerText(brand: String) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(RiskDisclaimer.TITLE.uppercase(), style = MaterialTheme.typography.headlineSmall, color = MaterialTheme.colorScheme.error, fontWeight = FontWeight.Bold)
        RiskDisclaimer.paragraphs(brand).forEach { Text(it, style = MaterialTheme.typography.bodyMedium) }
    }
}
