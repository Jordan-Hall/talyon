package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.calculateEndPadding
import androidx.compose.foundation.layout.calculateStartPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreSession

/** Only this is kept with a paper account; the rest of the rules page is the MT5 account's. */
private const val OWN_RULES = "Non-negotiables"
private const val ON_PAPER = "Rules of this kind that close trades are kept only while the app is open on this account."

/** Whether the paper account's side stays in view: only a setting it does not have moves to the MT5 account's. */
internal fun staysOnPaper(own: Boolean, want: String?): Boolean = own && (want == null || want == OWN_RULES)

/** Rules while a paper account is in use: its own, or the MT5 account's, which hold there too. */
@Composable
internal fun PaperRulesPage(paper: CoreSession, mt5: CoreSession?, paperName: String, mt5Name: String, padding: PaddingValues,
                            onError: (Throwable) -> Unit, onInfo: (String) -> Unit, onEngine: () -> Unit) {
    CompositionLocalProvider(LocalSettingsPage provides SettingsIndex.page("Rules and trade management")) {
        BothRules(paper, mt5, paperName, mt5Name, padding, onError, onInfo, onEngine)
    }
}

@Composable
private fun BothRules(paper: CoreSession, mt5: CoreSession?, paperName: String, mt5Name: String, padding: PaddingValues,
                      onError: (Throwable) -> Unit, onInfo: (String) -> Unit, onEngine: () -> Unit) {
    var own by rememberSaveable { mutableStateOf(true) }
    // A setting that was searched for may be on the MT5 account's side of the page.
    val want = wantedSetting()
    LaunchedEffect(want) { own = staysOnPaper(own, want?.label) }
    val sides = PaddingValues(start = padding.calculateStartPadding(LayoutDirection.Ltr), end = padding.calculateEndPadding(LayoutDirection.Ltr))
    Column(Modifier.fillMaxSize().padding(top = padding.calculateTopPadding())) {
        Column(Modifier.fillMaxWidth().padding(sides).padding(horizontal = 20.dp, vertical = 4.dp)) {
            Segments(listOf(true to paperName, false to "$mt5Name (MT5)"), own) { own = it }
        }
        val below = PaddingValues(start = sides.calculateStartPadding(LayoutDirection.Ltr), end = sides.calculateEndPadding(LayoutDirection.Ltr), bottom = padding.calculateBottomPadding())
        if (own) Column(Modifier.fillMaxSize().padding(below).verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, top = 4.dp, bottom = 16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Hint("Kept with $paperName and checked on every order there.")
            RulebookSection(paper, onError, onInfo)
            Hint(ON_PAPER)
        }
        else if (mt5 != null) RulesScreen(mt5, below, onError, onInfo) else NeedsEngine(below, onGo = onEngine)
    }
}

/** One paper account's own rules, from the Paper desk, whichever account is in use. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun PaperRulesSheet(name: String, desk: CoreClient?, onInfo: (String) -> Unit, onDone: () -> Unit) {
    val scope = rememberCoroutineScope()
    var said by remember { mutableStateOf<String?>(null) }
    val session = remember(desk) { desk?.let { CoreSession(it, scope, onInfo) } }
    ModalBottomSheet(onDismissRequest = onDone, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(start = 20.dp, end = 20.dp, bottom = 24.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Text("Rules of $name", style = MaterialTheme.typography.titleLarge)
            Hint("Checked on every order on this account. Your MT5 account's rules hold here too.")
            said?.let { Text(it, color = WarnAmber, style = MaterialTheme.typography.bodyMedium) }
            if (session == null) Text("This account can't be reached right now.", style = MaterialTheme.typography.bodyMedium)
            else RulebookSection(session, { e -> said = (e as? com.golddesk.mobile.data.CoreError)?.detail?.ifBlank { null } ?: e.message ?: "That did not work." }, { said = null; onInfo(it) })
            Hint(ON_PAPER)
        }
    }
}
