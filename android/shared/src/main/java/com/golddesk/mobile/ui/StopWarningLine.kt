package com.golddesk.mobile.ui

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import com.golddesk.mobile.chart.ChartShown
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.StopWarnings

/**
 * One quiet line on an order ticket when its stop may not hold. [distance] is how far away the stop is in price, null for none.
 * It only tells: the ticket works the same with it or without it.
 */
@Composable
internal fun StopWarningLine(session: CoreSession, symbol: String, distance: Double?) {
    val context = LocalContext.current.applicationContext
    val off = remember { ChartShown.off(Prefs(context).chartShow) }
    var text by remember(symbol) { mutableStateOf<String?>(null) }
    // A market order's distance moves by a hair with every price, which started the wait again each time and showed nothing.
    val about = distance?.let(::aboutDistance)
    LaunchedEffect(session, symbol, about) {
        // Typing a price asks once, after the last figure.
        kotlinx.coroutines.delay(400)
        text = if (session.connected && session.paper == null) StopWarnings.first(session.client.stopWarnings(symbol, about), off)?.text else null
    }
    text?.let { Text("▲ $it", style = MaterialTheme.typography.bodySmall, color = WarnAmber, modifier = Modifier.testTag("stop-warning")) }
}

/** [d] to two figures: 19.98 and 20.03 are the same question. */
internal fun aboutDistance(d: Double): Double? {
    if (!d.isFinite() || d <= 0.0) return null
    return java.math.BigDecimal(d).round(java.math.MathContext(2)).toDouble()
}
