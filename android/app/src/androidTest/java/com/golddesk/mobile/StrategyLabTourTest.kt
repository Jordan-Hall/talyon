package com.golddesk.mobile

import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import com.golddesk.mobile.data.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.*
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.UUID
import java.util.regex.Pattern

/**
 * A screenshot tour of the Strategy lab against examples/mobile_verification
 * (never a broker): the list, a strategy's page, and each builder step. Run it
 * by class (`-e class com.golddesk.mobile.StrategyLabTourTest -e verificationUrl …`);
 * the e2e script runs OrderLifecycleTest only. The pictures land in
 * files/strategy-tour for a person to look at.
 */
@RunWith(AndroidJUnit4::class)
class StrategyLabTourTest {
    @Test fun tour() = runBlocking {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        val base = InstrumentationRegistry.getArguments().getString("verificationUrl") ?: "http://10.0.2.2:9890"
        val account = TradingAccount("verification", "Simulated verification", base, "local-verification-only",
            mtLogin = 1, mtServer = "Sim", connectionMode = ConnectionMode.REMOTE)
        val client = CoreClient(base, account.engineToken, account)
        check(client.state().server == "Sim") { "This tour may only change the local simulated broker" }
        Prefs(context).apply { disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION; accounts = listOf(account); useAccount(account.id) }

        // A strategy of your own, and the BTC preset on, each with a trade.
        val own = StrategyBuilder.toStrategy(StrategyBuilder.draft("pullback", "XAUUSD", "M15", "Gold")).copy(id = "stour01", enabled = true)
        val settings = client.settings()
        client.putSettingsPreservingChannels(StrategyBuilder.upsert(
            LocalStrategies.set(settings.copy(strategies = settings.strategies.filterNot { it.id == own.id }), LocalStrategies.Preset.BTC, "BTCUSD", true), own))
        client.arm(ArmAck(warningRead = true, realAccount = false))
        val run = "tour-${UUID.randomUUID()}"
        fun market(symbol: String, sl: Double, tp: Double, comment: String) = buildJsonObject {
            put("type", "market"); put("symbol", symbol); put("side", "buy"); put("volume", 0.02); put("sl", sl); put("tp", tp); put("comment", comment)
        }
        runCatching {
            val closed = client.mutate(market("XAUUSD", 1950.0, 2100.0, "st:${own.id}"), "$run-a").position
            if (closed != null) { delay(1500); client.mutate(buildJsonObject { put("type", "close_position"); put("ticket", closed) }, "$run-b") }
        }
        val open = runCatching { client.mutate(market("BTCUSD", 55_000.0, 70_000.0, "st:h1_breakout"), "$run-c").position }.getOrNull()

        val device = UiDevice.getInstance(instrumentation)
        val out = File(context.getExternalFilesDir(null), "strategy-tour").apply { deleteRecursively(); mkdirs() }
        fun fresh() {
            val automation = instrumentation.uiAutomation
            if (android.os.Build.VERSION.SDK_INT >= 34) automation.clearCache() else automation.serviceInfo = automation.serviceInfo
        }
        fun find(s: BySelector): UiObject2? { fresh(); return device.findObject(s) }
        fun waitFor(s: BySelector, ms: Long = 15_000): UiObject2? {
            val end = System.currentTimeMillis() + ms
            while (true) { find(s)?.let { return it }; if (System.currentTimeMillis() > end) return null; Thread.sleep(250) }
        }
        fun shot(name: String) { Thread.sleep(1200); fresh(); device.takeScreenshot(File(out, "$name.png")); device.dumpWindowHierarchy(File(out, "$name.xml")) }
        fun tap(s: BySelector, what: String) { val o = waitFor(s); if (o == null) shot("failure-$what"); checkNotNull(o) { "Missing $what" }.click() }
        fun tapText(t: String) = tap(By.text(t), t)
        fun scrollTo(s: BySelector, what: String) {
            repeat(8) { if (find(s) != null) return; device.swipe(device.displayWidth / 2, device.displayHeight * 3 / 4, device.displayWidth / 2, device.displayHeight / 3, 30); Thread.sleep(500) }
            checkNotNull(find(s)) { "Could not scroll to $what" }
        }

        try {
            ActivityScenario.launch(MainActivity::class.java).use {
                waitFor(By.text("Trades"), 30_000)
                tap(By.desc("Menu"), "Menu")
                checkNotNull(waitFor(By.clazz(android.widget.EditText::class.java))) { "Missing the menu's search" }.text = "My strategies"
                tap(By.text("My strategies").clazz("android.widget.TextView"), "My strategies")
                waitFor(By.text("BTC H1 breakout"), 20_000)
                delay(3000)
                shot("01-list")
                tapText("BTC H1 breakout")
                waitFor(By.text("Recent trades"))
                shot("02-detail-preset")
                scrollTo(By.text("Risk per trade"), "settings")
                shot("03-detail-preset-settings")
                tapText("Risk per trade")
                shot("04-detail-preset-risk-open")
                device.pressBack()
                tapText(own.name)
                waitFor(By.text("Recent trades"))
                delay(2500)
                shot("05-detail-own")
                scrollTo(By.text("Test it"), "Test it")
                tapText("Test it")
                waitFor(By.textContains("candles of"), 30_000)
                scrollTo(By.text("Settings"), "own settings")
                shot("06-detail-own-tested")
                scrollTo(By.text("Delete…"), "actions")
                shot("07-detail-own-actions")
                device.pressBack()
                tapText("+ New strategy")
                waitFor(By.text("Which market?"))
                shot("10-build-market")
                waitFor(By.text("Which timeframe?")); shot("11-build-timeframe")
                tapText("Next"); waitFor(By.text("When does it buy or sell?")); shot("12-build-entry")
                tap(By.text(Pattern.compile("(✓ )?Pullback in a trend")), "pullback template")
                shot("13-build-entry-chosen")
                tapText("Next"); waitFor(By.text("What must agree first?")); shot("13b-build-confirm")
                tapText("Next"); waitFor(By.text("Stop and target")); shot("14-build-stop")
                tapText("Next"); waitFor(By.text("How does it manage the trade?")); shot("14b-build-exits")
                tapText("Next"); waitFor(By.text("How much to risk?")); shot("15-build-risk")
                tapText("Next"); waitFor(By.text("Test it on recent candles")); shot("16-build-test")
                tapText("Test it")
                waitFor(By.text(Pattern.compile("Test again")), 30_000)
                shot("17-build-tested")
                // Auto asks once (real money); Alert and Off never ask.
                tapText("Auto")
                tapText("Save · Auto…")
                waitFor(By.text("Auto · real money"))
                shot("18-turn-on-sheet")
                tapText("Not now")
                tapText("✕ Cancel")
                // Off → Auto from the list goes through the same sheet.
                waitFor(By.text("BTC H1 breakout"))
                tap(By.desc("Gold H1 breakout Auto"), "gold auto")
                waitFor(By.text("Auto · real money"))
                shot("19-turn-on-gold")
                tapText("Not now")
            }
        } finally {
            if (open != null) runCatching { client.mutate(buildJsonObject { put("type", "close_position"); put("ticket", open) }, "$run-d") }
            runCatching { client.disarm() }
            runCatching {
                val now = client.settings()
                client.putSettingsPreservingChannels(StrategyBuilder.remove(LocalStrategies.set(now, LocalStrategies.Preset.BTC, "BTCUSD", false), own.id))
            }
        }
    }
}
