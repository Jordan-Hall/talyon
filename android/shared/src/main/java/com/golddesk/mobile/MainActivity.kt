package com.golddesk.mobile

import android.content.Intent
import android.os.Bundle
import com.golddesk.mobile.engine.EngineAlerts
import com.golddesk.mobile.ui.AppLinks
import com.golddesk.mobile.ui.AssistantLink
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.fragment.app.FragmentActivity
import com.golddesk.mobile.data.Reporter
import com.golddesk.mobile.ui.DeskApp
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.ui.GoldDeskTheme
import com.golddesk.mobile.ui.Palette

/**
 * Hosts the whole app.
 *
 * Extends FragmentActivity rather than ComponentActivity because BiometricPrompt
 * attaches to a FragmentActivity, and the account-wide panic control is gated
 * behind biometric confirmation.
 */
class MainActivity : FragmentActivity() {
    private var notificationPermissionResult: ((Boolean) -> Unit)? = null
    fun requestNotificationPermission(result: (Boolean) -> Unit) {
        if (androidx.core.app.NotificationManagerCompat.from(this).areNotificationsEnabled()) { result(true); return }
        if (android.os.Build.VERSION.SDK_INT < 33 || notificationPermissionResult != null) { result(false); return }
        notificationPermissionResult = result
        Prefs(this).newsAlertPermissionAsked = true
        try { androidx.core.app.ActivityCompat.requestPermissions(this, arrayOf(android.Manifest.permission.POST_NOTIFICATIONS), 7119) }
        catch (failure: Exception) { notificationPermissionResult = null; result(false) }
    }
    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == 7119) {
            val callback = notificationPermissionResult
            notificationPermissionResult = null
            callback?.invoke(androidx.core.app.NotificationManagerCompat.from(this).areNotificationsEnabled())
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        // First start under a new application id: take the old app's settings before anything reads them.
        com.golddesk.mobile.data.AppHandoff.importIfNeeded(applicationContext)
        super.onCreate(savedInstanceState)
        // The old app after the move hands over to the new one.
        if (com.golddesk.mobile.data.AppHandoff.openSuccessorInstead(this)) { finish(); return }
        if (savedInstanceState == null) com.golddesk.mobile.data.AppHandoff.askToRemoveLegacy(this)
        // Installed before any UI, so a crash on the first frame is still spooled
        // and previous crashes/ANRs are uploaded straight to the hub on next start.
        Reporter(applicationContext).apply {
            installCrashHandler()
            spoolFreezes()
            flushToHub()
        }
        enableEdgeToEdge()
        // Appearance is read once, before the first frame: the palette is
        // global so the chart's canvas sees the same choice as Compose does.
        Prefs(applicationContext).let {
            Palette.themeMode = it.themeMode
            Palette.colourBlind = it.colourBlind
            // One-click shipped off and the stored value outlives a change of
            // default, so an existing install keeps opening the ticket until
            // this flips it. Once only; a later "off" is respected.
            it.adoptOneClickDefault()
        }
        openFrom(intent)
        setContent {
            GoldDeskTheme {
                DeskApp(activity = this)
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        openFrom(intent)
    }

    /** A live-call reminder was tapped: DeskApp opens that call. Read once. */
    private fun openFrom(intent: Intent?) {
        val id = intent?.getLongExtra(EngineAlerts.EXTRA_LIVE_CALL, 0L) ?: 0L
        if (id != 0L) {
            AppLinks.liveCall.value = id
            intent?.removeExtra(EngineAlerts.EXTRA_LIVE_CALL)
        }
        val event = intent?.getLongExtra(EngineAlerts.EXTRA_EVENT, 0L) ?: 0L
        if (event != 0L) {
            AppLinks.event.value = event
            intent?.removeExtra(EngineAlerts.EXTRA_EVENT)
        }
        intent?.getStringExtra(EngineAlerts.EXTRA_SIGNAL)?.takeIf { it.isNotBlank() }?.let { id ->
            AppLinks.signal.value = id
            intent.removeExtra(EngineAlerts.EXTRA_SIGNAL)
        }
        intent?.getStringExtra(EngineAlerts.EXTRA_SCREEN)?.takeIf { it.isNotBlank() }?.let { name ->
            AppLinks.screen.value = name
            intent.removeExtra(EngineAlerts.EXTRA_SCREEN)
        }
        intent?.getStringExtra(EngineAlerts.EXTRA_STRATEGY)?.takeIf { it.isNotBlank() }?.let { id ->
            AppLinks.strategy.value = id
            AppLinks.screen.value = "strategies"
            intent.removeExtra(EngineAlerts.EXTRA_STRATEGY)
        }
        if (intent?.hasExtra(com.golddesk.mobile.engine.TradeActionIntent.EXTRA_ACTION) == true) {
            com.golddesk.mobile.engine.TradeActionIntent.parse(
                intent.getLongExtra(com.golddesk.mobile.engine.TradeActionIntent.EXTRA_TICKET, 0L),
                intent.getStringExtra(com.golddesk.mobile.engine.TradeActionIntent.EXTRA_SYMBOL),
                intent.getStringExtra(com.golddesk.mobile.engine.TradeActionIntent.EXTRA_ACTION),
            )?.let { AppLinks.tradeAction.value = it.copy(engineKey = intent.getStringExtra(com.golddesk.mobile.engine.TradeActionIntent.EXTRA_ENGINE_KEY).orEmpty()) }
            intent.removeExtra(com.golddesk.mobile.engine.TradeActionIntent.EXTRA_ACTION)
        }
        // The phone's assistant (App Actions, shortcuts.xml): words or a feature name. Read once.
        if (intent != null && (intent.hasExtra(AssistantLink.EXTRA_TEXT) || intent.hasExtra(AssistantLink.EXTRA_NAME) || intent.hasExtra(AssistantLink.EXTRA_FEATURE))) {
            when (val link = AssistantLink.from(intent.getStringExtra(AssistantLink.EXTRA_TEXT), intent.getStringExtra(AssistantLink.EXTRA_NAME), intent.getStringExtra(AssistantLink.EXTRA_FEATURE))) {
                is AssistantLink.Result.Ask -> AppLinks.assistant.value = link.words
                is AssistantLink.Result.Screen -> AppLinks.screen.value = link.name
                AssistantLink.Result.Nothing -> {}
            }
            intent.removeExtra(AssistantLink.EXTRA_TEXT); intent.removeExtra(AssistantLink.EXTRA_NAME); intent.removeExtra(AssistantLink.EXTRA_FEATURE)
        }
        intent?.getStringExtra(EngineAlerts.EXTRA_ALERT_SYMBOL)?.takeIf { it.isNotBlank() }?.let { symbol ->
            AppLinks.chartSymbol.value = symbol
            intent?.removeExtra(EngineAlerts.EXTRA_ALERT_SYMBOL)
        }
    }
}
