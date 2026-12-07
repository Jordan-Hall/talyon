package com.golddesk.mobile

import android.os.Bundle
import androidx.activity.compose.setContent
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.fragment.app.FragmentActivity
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.engine.EngineService
import com.golddesk.mobile.ui.GoldDeskTheme
import com.golddesk.mobile.ui.Palette
import com.golddesk.mobile.ui.LossRed
import com.golddesk.mobile.ui.ProfitGreen
import kotlinx.coroutines.delay
import java.util.Locale

/**
 * What the bubble opens: the account at a glance, and nothing else.
 *
 * This is the screen you read one-handed while a trade is moving and you are
 * in another app, so it answers one question -- where am I -- and offers only
 * the action you would want at that moment. Anything that needs thought lives
 * in the full app, one tap away.
 *
 * Deliberately read-only apart from opening the desk: closing a position from
 * a floating window over another app is too easy to do by accident.
 */
class BubbleActivity : FragmentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val prefs = Prefs(this)
        // The bubble can open without the main activity ever having run.
        Palette.themeMode = prefs.themeMode
        Palette.colourBlind = prefs.colourBlind
        setContent {
            GoldDeskTheme {
                Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
                    BubblePanel(prefs) { startActivity(packageManager.getLaunchIntentForPackage(packageName)) }
                }
            }
        }
    }
}

@Composable
private fun BubblePanel(prefs: Prefs, onOpenDesk: () -> Unit) {
    var equity by remember { mutableStateOf<String?>(null) }
    var balance by remember { mutableStateOf<String?>(null) }
    var openPnl by remember { mutableStateOf(0.0) }
    var positions by remember { mutableStateOf(0) }
    var armed by remember { mutableStateOf(false) }
    var error by remember { mutableStateOf<String?>(null) }

    LaunchedEffect(Unit) {
        while (true) {
            val engine = EngineService.phoneEngine.value
            val client = if (engine.running) CoreClient(engine.url, engine.token)
            else if (prefs.coreUrl.isNotBlank()) CoreClient(prefs.coreUrl, prefs.coreToken)
            else null
            if (client == null) {
                error = "No engine set up yet"
            } else {
                runCatching { client.state() }
                    .onSuccess { st ->
                        error = null
                        equity = com.golddesk.mobile.data.Money.format(st.equity, st.currency)
                        balance = String.format(Locale.UK, "%.2f", st.balance)
                        openPnl = st.positions.sumOf { it.profit }
                        positions = st.positions.size
                        armed = st.engine.armed
                    }
                    .onFailure { error = "Can't reach the engine" }
            }
            delay(5_000)
        }
    }

    Column(
        Modifier.fillMaxSize().padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        // Equity is the headline because it is what the account is worth
        // right now; balance and open P&L below show what it is made of, so
        // the two are never mistaken for things to add together.
        Text(equity ?: "—", style = MaterialTheme.typography.headlineMedium)
        Text(
            String.format(Locale.UK, "%s + %s%.2f open", balance ?: "—", if (openPnl >= 0) "+" else "", openPnl),
            style = MaterialTheme.typography.titleMedium,
            color = if (openPnl >= 0) ProfitGreen else LossRed,
        )
        Text(
            "$positions position${if (positions == 1) "" else "s"} · ${if (armed) "armed" else "not armed"}",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
        error?.let {
            Text(it, style = MaterialTheme.typography.bodySmall, color = LossRed)
        }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            OutlinedButton(onClick = onOpenDesk, modifier = Modifier.fillMaxWidth()) { Text("Open the desk") }
        }
    }
}
