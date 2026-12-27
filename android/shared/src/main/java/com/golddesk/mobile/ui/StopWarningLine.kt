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
    LaunchedEffect(session, symbol, distance) {
        // Typing a price asks once, after the last figure.
        kotlinx.coroutines.delay(400)
        text = if (session.connected && session.paper == null) StopWarnings.first(session.client.stopWarnings(symbol, distance), off)?.text else null
    }
    text?.let { Text("▲ $it", style = MaterialTheme.typography.bodySmall, color = WarnAmber, modifier = Modifier.testTag("stop-warning")) }
}
