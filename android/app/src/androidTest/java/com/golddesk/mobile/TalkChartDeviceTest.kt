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

    /** The simulated account with one open buy on BTCUSD, or the test is skipped. */
    private suspend fun simulatedTrade(): CoreClient {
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
        return client
    }

    /** At every text size and both ways up: nothing over the X that closes a trade, and no label over another. */
    @Test fun nothingCoversTheCloseButton() = runBlocking<Unit> {
        val client = simulatedTrade()
        val entry = client.state().positions.first { it.symbol == "BTCUSD" }.priceOpen
        // A line at the entry itself, which used to run through its label.
        val line = com.golddesk.mobile.chart.Drawing(id = "ai-entry-check", symbol = "BTCUSD", kind = com.golddesk.mobile.chart.DrawKind.HLine,
            points = listOf(com.golddesk.mobile.chart.Pt(System.currentTimeMillis() / 1000, entry)), color = 0xFFD9A441L, source = "ai", keepPrivate = true)
        client.putDrawing(line.toCore())
        val problems = java.util.Collections.synchronizedSet(LinkedHashSet<String>())
        val seen = java.util.Collections.synchronizedSet(LinkedHashSet<String>())
        var setting = ""
        com.golddesk.mobile.chart.ChartLabels.onFrame = { labels ->
            for (l in labels) seen += "$setting ${l.kind}"
            for ((i, a) in labels.withIndex()) for (b in labels.drop(i + 1)) {
                // An X is part of its own trade's label.
                val own = setOf(a.kind, b.kind) == setOf("trade", "close") && maxOf(a.box.right, b.box.right) == minOf(a.box.right, b.box.right) && a.box.top == b.box.top
                if (!own && a.box.touches(b.box)) problems += "$setting: ${a.kind} over ${b.kind}"
            }
        }
        try {
            for (upright in listOf(true, false)) for (scale in listOf("1.0", "1.5", "2.0")) {
                setting = "${if (upright) "portrait" else "landscape"} $scale"
                device.executeShellCommand("settings put system font_scale $scale")
                if (upright) device.setOrientationNatural() else device.setOrientationLeft()
                ActivityScenario.launch(MainActivity::class.java).use {
                    // On its side the chart has no tabs: the page is opened upright and turned.
                    if (!upright) { device.setOrientationNatural(); Thread.sleep(1_500) }
                    tap("Chart")
                    waitFor("AI|1 on the chart.*|\\d+ on the chart.*|Nothing added.*")
                    if (!upright) device.setOrientationLeft()
                    // Long enough for the price to swing across the entry and back.
                    Thread.sleep(16_000)
                    capture("labels-${setting.replace(' ', '-')}")
                }
                assertTrue("$setting: no close button was drawn. Saw $seen", "$setting close" in seen)
            }
        } finally {
            com.golddesk.mobile.chart.ChartLabels.onFrame = null
            device.executeShellCommand("settings put system font_scale 1.0")
            device.setOrientationNatural()
            device.unfreezeRotation()
            runCatching { client.deleteDrawing(line.id) }
        }
        assertTrue(problems.joinToString("\n"), problems.isEmpty())
        assertTrue("The trade is still open", client.state().positions.any { it.symbol == "BTCUSD" })
    }

    private fun turn(sideways: Boolean) {
        if (sideways) device.setOrientationLeft() else device.setOrientationNatural()
        Thread.sleep(2_500)
    }

    /** On its side at 2x text: listening is readable, and no sheet runs under the phone's side buttons. */
    @Test fun sidewaysAtLargeTextNothingRunsUnderTheButtons() = runBlocking<Unit> {
        simulatedTrade()
        try {
            device.executeShellCommand("settings put system font_scale 2.0")
            turn(false)
            ActivityScenario.launch(MainActivity::class.java).use {
                tap("Chart"); waitFor("AI"); turn(true)
                // The words are gone at this size, so these are found by what they say aloud.
                fun press(spoken: String) = device.wait(androidx.test.uiautomator.Until.findObject(By.desc(spoken)), 15_000)!!.visibleBounds.let { device.click(it.centerX(), it.centerY()) }
                press("Talk to the AI")
                Thread.sleep(1_200); capture("sideways-talk")
                // Nobody spoke: it closes by itself, or its files are still on their way.
                Thread.sleep(9_000)
                press("Ask the AI")
                val ask = waitFor("Ask")
                val edge = device.displayWidth - instrumentation.targetContext.resources.getDimensionPixelSize(
                    instrumentation.targetContext.resources.getIdentifier("navigation_bar_width", "dimen", "android"))
                capture("sideways-sheet")
                assertTrue("Ask ends at ${ask.visibleBounds.right}, the buttons start at $edge", ask.visibleBounds.right <= edge)
            }
        } finally {
            device.executeShellCommand("settings put system font_scale 1.0")
            turn(false); device.unfreezeRotation()
        }
    }

    /** Needs `-e slowOrders true`: a broker that takes some seconds to answer. Turning the phone meanwhile sends nothing twice. */
    @Test fun turningThePhoneWhileAnOrderIsSentSendsItOnce() = runBlocking<Unit> {
        assumeTrue(InstrumentationRegistry.getArguments().getString("slowOrders") == "true")
        val client = simulatedTrade()
        val prefs = Prefs(instrumentation.targetContext)
        val was = prefs.oneClick
        prefs.oneClick = true
        prefs.quickTradeChangeRead()
        try {
            turn(false)
            ActivityScenario.launch(MainActivity::class.java).use {
                tap("Chart"); waitFor("AI"); Thread.sleep(3_000)
                val before = client.state().positions.size
                tap(".* Buy")
                waitFor("Placing trade.*", 3)
                for (sideways in listOf(true, false)) {
                    turn(sideways)
                    assertTrue("Forgot the order after turning", find("Placing trade.*") != null)
                    // A second tap while it is on its way.
                    tap(".* Buy")
                }
                capture("order-turned")
                Thread.sleep(14_000)
                capture("order-done")
                assertTrue("Sent ${client.state().positions.size - before} orders", client.state().positions.size == before + 1)
                assertTrue("Still says it is sending", find("Placing trade.*") == null)
            }
        } finally {
            prefs.oneClick = was
            turn(false); device.unfreezeRotation()
        }
    }

    @Test fun theChartKeepsItsLabelsAndAskAiAnswersFromTheTrade() = runBlocking<Unit> {
        val client = simulatedTrade()
        ActivityScenario.launch(MainActivity::class.java).use {
            tap("Chart")
            val ai = waitFor("AI").let { word -> generateSequence(word) { it.parent }.first { it.isClickable }.visibleBounds }
            val least = 48 * instrumentation.targetContext.resources.displayMetrics.density - 1
            assertTrue("AI is ${ai.width()} by ${ai.height()} px, needs $least", ai.width() >= least && ai.height() >= least)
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

    /** The likely range on the real chart, on the ticket and in Ask AI. Needs a build with the range switched on; skipped without. */
    @Test fun theLikelyRangeSitsUnderEverythingAndATicketOnlyTells() = runBlocking<Unit> {
        val base = InstrumentationRegistry.getArguments().getString("verificationUrl")
        assumeTrue("Needs the simulated broker", base != null)
        val account = TradingAccount("verification", "Simulated verification", base!!, "local-verification-only", mtLogin = 1, mtServer = "Sim", connectionMode = ConnectionMode.REMOTE)
        val client = CoreClient(base, account.engineToken, account)
        check(client.state().engine.transport == "sim") { "Simulated broker only" }
        val told = client.priceRange("BTCUSD")
        assumeTrue("The range is switched off", told?.on == true)
        val prefs = Prefs(instrumentation.targetContext)
        prefs.disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION
        prefs.accounts = listOf(account)
        prefs.useAccount(account.id)
        prefs.chartSymbol = "BTCUSD"
        prefs.oneClick = false
        prefs.chartShow = listOf("range", "warn_range").fold(prefs.chartShow) { raw, key -> com.golddesk.mobile.chart.ChartShown.with(raw, key, true) }
        client.arm(ArmAck(warningRead = true, realAccount = false))
        ActivityScenario.launch(MainActivity::class.java).use {
            tap("Chart")
            waitFor("AI")
            Thread.sleep(5_000)
            capture("range")
            tap("AI")
            waitFor("Ask about the trend.*")
            for ((i, question) in listOf("How far could it move today?", "is a stop 60 away too close").withIndex()) {
                val box = device.findObject(By.clazz(EditText::class.java)) ?: error("No question box")
                box.text = question
                tap("Ask")
                waitFor(listOf(".*open, BTCUSD is likely to end within.*|Price has just moved further.*", ".*not a safe place for a stop.*|Your stop is 60.00 away.*")[i])
                capture("range-answer$i")
            }
            device.pressBack()
            Thread.sleep(1_000)
            // The ticket tells about a close stop and still lets the order go.
            waitFor("▲ Buy|Buy").let { device.click(it.visibleBounds.centerX(), it.visibleBounds.centerY()) }
            Thread.sleep(2_500)
            capture("ticket-open")
            // Lots, then Stop in pips, then Target.
            device.findObjects(By.clazz(EditText::class.java))[1].text = "20"
            waitFor("▲ Your stop is closer than where price usually ends up after 1 hour.*")
            capture("ticket-stop")
            check(waitFor(".*Buy now").isEnabled) { "A warning never holds an order back" }
        }
    }
}
