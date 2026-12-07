package com.golddesk.mobile.ui

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.hub.HubAuthState
import com.golddesk.mobile.hub.HubRuntime

/**
 * MT5 accounts: the ones saved on this phone, which one is in use, and
 * adding another. First run is [OnboardingScreen]; this is the page after.
 */
@Composable
fun SetupScreen(prefs: Prefs, contentPadding: PaddingValues, onSaved: () -> Unit, session: CoreSession? = null, onHubAccount: (() -> Unit)? = null) {
    val context = androidx.compose.ui.platform.LocalContext.current
    val hubChanges by HubRuntime.changes.collectAsState()
    val hub = remember(hubChanges) { HubRuntime.session(context) }
    val signedIn = hub?.auth?.state?.collectAsState()?.value is HubAuthState.SignedIn
    Column(
        Modifier.fillMaxSize().padding(contentPadding).verticalScroll(rememberScrollState()).padding(horizontal = Space.xl, vertical = Space.m),
        verticalArrangement = Arrangement.spacedBy(Space.m),
    ) {
        Hint("The MT5 accounts on this phone. Every screen shows the one in use; switching disarms the one you leave.")
        ConnectionsPanel(prefs, session, onSaved, onSignIn = onHubAccount)
        if (hub != null && !signedIn && onHubAccount != null) {
            Gap(8)
            SettingsLink("${BuildConfig.BRAND_NAME} account", "Sign in or create one for signals and direct MT5 trading", onHubAccount)
        }
    }
}
