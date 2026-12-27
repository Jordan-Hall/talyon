package com.golddesk.mobile

import android.widget.EditText
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import com.golddesk.mobile.data.*
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.UUID
import java.util.regex.Pattern

/**
 * Talk and AI on the real chart, with one open trade. Runs against examples/mobile_verification (`-e verificationUrl`), never a broker.
 * Screenshots go to files/talk-chart, named after `-e shot`.
 */
@RunWith(AndroidJUnit4::class)
class TalkChartDeviceTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val device = UiDevice.getInstance(instrumentation)
    private val shot = InstrumentationRegistry.getArguments().getString("shot") ?: "chart"
    private val out = File(instrumentation.targetContext.getExternalFilesDir(null), "talk-chart").apply { mkdirs() }

    private fun find(pattern: String): UiObject2? {
        val automation = instrumentation.uiAutomation
        if (android.os.Build.VERSION.SDK_INT >= 34) automation.clearCache() else automation.serviceInfo = automation.serviceInfo
        return device.findObject(By.text(Pattern.compile(pattern, Pattern.DOTALL)))
    }

    private fun capture(name: String) {
        find(".*")
        device.takeScreenshot(File(out, "$shot-$name.png"))
        device.dumpWindowHierarchy(File(out, "$shot-$name.xml"))
    }

    private fun waitFor(pattern: String, seconds: Int = 25): UiObject2 {
        val deadline = System.currentTimeMillis() + seconds * 1_000L
        while (System.currentTimeMillis() < deadline) {
            runCatching { find(pattern) }.getOrNull()?.let { return it }
            Thread.sleep(300)
        }
        capture("failure")
        error("Not shown: $pattern")
    }

    private fun tap(pattern: String) = waitFor(pattern).visibleBounds.let { device.click(it.centerX(), it.centerY()) }

    @Test fun theChartKeepsItsLabelsAndAskAiAnswersFromTheTrade() = runBlocking<Unit> {
        val base = InstrumentationRegistry.getArguments().getString("verificationUrl")
        assumeTrue("Needs the simulated broker", base != null)
        val account = TradingAccount("verification", "Simulated verification", base!!, "local-verification-only",
            mtLogin = 1, mtServer = "Sim", connectionMode = ConnectionMode.REMOTE)
        val client = CoreClient(base, account.engineToken, account)
        val before = client.state()
        check(before.server == "Sim" && before.login == 1L && before.engine.transport == "sim") { "Simulated broker only" }
        val prefs = Prefs(instrumentation.targetContext)
        prefs.disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION
        prefs.accounts = listOf(account)
        prefs.useAccount(account.id)
        prefs.chartSymbol = "BTCUSD"
        client.arm(ArmAck(warningRead = true, realAccount = false))
        if (before.positions.none { it.symbol == "BTCUSD" }) check(client.mutate(buildJsonObject {
            put("type", "market"); put("symbol", "BTCUSD"); put("side", "buy"); put("volume", 0.01)
            put("sl", 59_000.0); put("tp", 61_000.0); put("comment", "talk-test")
        }, "talk-${UUID.randomUUID()}").ok)
        ActivityScenario.launch(MainActivity::class.java).use {
            tap("Chart")
            waitFor("AI")
            Thread.sleep(4_000)
            capture("chart")
            tap("AI")
            waitFor("Ask about the trend.*")
            capture("sheet")
            for ((i, question) in listOf("Should I close my trade?", "Mark support and resistance", "What size should I trade?").withIndex()) {
                val box = device.findObject(By.clazz(EditText::class.java)) ?: error("No question box")
                box.text = question
                tap("Ask")
                waitFor(listOf("Your buy on BTCUSD.*", ".*BTCUSD on 15-minute candles.*|.*enough 15-minute.*", "Risk at most.*|.*Risk at most.*")[i])
                capture("answer$i")
            }
        }
        assertTrue(client.state().positions.any { it.symbol == "BTCUSD" })
    }
}
