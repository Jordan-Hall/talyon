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
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.regex.Pattern
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject

/**
 * An order that stopped half-way is said on opening the app and waits for a press, and a size is worked out only from
 * figures that are known. Runs against examples/mobile_verification (`-e verificationUrl`), never a broker.
 */
@RunWith(AndroidJUnit4::class)
class HalfPlacedDeviceTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val device = UiDevice.getInstance(instrumentation)
    private val out = File(instrumentation.targetContext.getExternalFilesDir(null), "half-placed").apply { mkdirs() }

    private fun fresh() {
        val automation = instrumentation.uiAutomation
        if (android.os.Build.VERSION.SDK_INT >= 34) automation.clearCache() else automation.serviceInfo = automation.serviceInfo
    }
    private fun find(pattern: String): UiObject2? { fresh(); return device.findObject(By.text(Pattern.compile(pattern, Pattern.DOTALL))) }
    private fun capture(name: String) {
        fresh()
        device.takeScreenshot(File(out, "$name.png"))
        device.dumpWindowHierarchy(File(out, "$name.xml"))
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
    private fun tap(pattern: String) { waitFor(pattern); Thread.sleep(700); waitFor(pattern).visibleBounds.let { device.click(it.centerX(), it.centerY()) } }

    /** Scrolls down until it shows. */
    private fun down(pattern: String) {
        waitFor("Your order on .*")
        repeat(6) { if (find(pattern) == null) { device.swipe(360, 800, 360, 400, 20); Thread.sleep(500) } }
    }
    private fun tapNamed(pattern: String) {
        val named = By.desc(Pattern.compile(pattern, Pattern.DOTALL))
        val deadline = System.currentTimeMillis() + 25_000
        while (System.currentTimeMillis() < deadline) {
            fresh()
            device.findObject(named)?.visibleBounds?.let { device.click(it.centerX(), it.centerY()); return }
            Thread.sleep(300)
        }
        capture("failure"); error("Not shown: $pattern")
    }

    /** The box under this label. */
    private fun type(label: String, text: String) {
        waitFor(label)
        fresh()
        val box = device.findObjects(By.clazz(EditText::class.java)).firstOrNull { b -> b.findObject(By.text(Pattern.compile(label))) != null } ?: error("No $label box")
        box.text = text
        Thread.sleep(1_500)
    }
    private fun canPress(pattern: String): Boolean {
        var at: UiObject2? = waitFor(pattern)
        while (at != null && !at.isClickable) at = at.parent
        return at?.isEnabled == true
    }

    private lateinit var prefs: Prefs
    private suspend fun simulated(): CoreClient {
        val base = InstrumentationRegistry.getArguments().getString("verificationUrl")
        assumeTrue("Needs the simulated broker", base != null)
        val account = TradingAccount("verification", "Simulated verification", base!!, "local-verification-only", mtLogin = 1, mtServer = "Sim", connectionMode = ConnectionMode.REMOTE)
        val client = CoreClient(base, account.engineToken, account)
        val state = client.state()
        check(state.server == "Sim" && state.login == 1L && state.engine.transport == "sim") { "Simulated broker only" }
        assertEquals(100.0, state.specs.getValue("BTCUSD").volumeMax, 0.0)
        prefs = Prefs(instrumentation.targetContext)
        prefs.disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION
        prefs.accounts = listOf(account)
        prefs.useAccount(account.id)
        prefs.chartSymbol = "BTCUSD"
        prefs.tradeBarPlace = "top"
        prefs.quickTradeProtection = false
        prefs.clearQuickTradeOverride("BTCUSD")
        client.arm(ArmAck(warningRead = true, realAccount = false))
        return client
    }

    /** Two halves, of which the second has its stop on the wrong side: it is refused, and the first is in. */
    private suspend fun CoreClient.halfPlaced(): Long {
        state().unfinished.forEach { cancelPlan(it.id) }
        val price = state().quotes.getValue("BTCUSD").bid
        fun leg(stop: Double) = CoreCommands.market("BTCUSD", true, 0.01, stop, 0.0, "half") to 0.0
        val a = placePlan(OrderPlans.request(listOf(leg(price * 0.98), leg(price * 1.02))))
        assertEquals("$a", 1, a.placed)
        assertTrue("$a", !a.ok && !a.unknown && a.stopped != null)
        return state().positions.maxOf { it.ticket }
    }

    @Test fun aHalfPlacedOrderIsSaidOnOpeningAndNothingGoesByItself() = runBlocking<Unit> {
        val client = simulated()
        val ticket = client.halfPlaced()
        val before = client.state().positions.size
        ActivityScenario.launch(MainActivity::class.java).use {
            waitFor("Your order on BTCUSD is only partly in place")
            waitFor("Buy 0.01 lots of BTCUSD is open \\(#$ticket\\), stop .*")
            waitFor("Buy 0.01 lots of BTCUSD at the market, stop .*: not done.*")
            capture("1-on-opening")
            Thread.sleep(6_000)
            assertEquals("nothing went by itself", before, client.state().positions.size)
            tap("Later"); tap("Home"); waitFor("Your order on BTCUSD is only partly in place")
            capture("2-on-home")
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            down("Leave it as it is"); tap("Leave it as it is")
            waitFor("Done. Nothing more is sent.*")
            Thread.sleep(1_500)
            assertTrue(client.state().unfinished.isEmpty())
            assertEquals("the open trade stays", before, client.state().positions.size)
        }
    }

    @Test fun oneSaysWhyItStillCannotBeFinished() = runBlocking<Unit> {
        val client = simulated()
        client.halfPlaced()
        val before = client.state().positions.size
        ActivityScenario.launch(MainActivity::class.java).use {
            down("Send the rest"); tap("Send the rest")
            waitFor("Still not finished: The price has passed its stop.*")
            capture("3-still-not")
            assertEquals(before, client.state().positions.size)
            assertEquals(1, client.state().unfinished.size)
        }
        client.state().unfinished.forEach { client.cancelPlan(it.id) }
    }

    @Test fun aSizeComesOnlyFromFiguresThatAreKnown() = runBlocking<Unit> {
        val client = simulated()
        client.state().unfinished.forEach { client.cancelPlan(it.id) }
        val before = client.state().positions.size
        // The sum in the native core, as the card asks for it.
        val form = SizeBoxes(equity = "5000", riskPct = "1", stopPips = "100", pipValue = "1").form(SizeBoxes.Terms(currency = "GBP", step = 0.01, least = 0.01, most = 100.0))
        val a = com.golddesk.mobile.engine.EdgeAiEngine.adviser(form)
        assertTrue(a.decision.sentence, a.decision.allowed)
        assertEquals(0.5, a.decision.numbers.getValue("lots"), 1e-9)
        assertTrue(a.decision.sentence, "$" !in a.decision.sentence)
        val none = com.golddesk.mobile.engine.EdgeAiEngine.adviser(SizeBoxes(equity = "5000").form(SizeBoxes.Terms()))
        assertEquals("MISSING", none.decision.verdict)
        assertNull(none.decision.numbers["lots"])
        assertTrue("${none.empty}", none.empty.containsAll(listOf("risk_pct", "stop_pips", "pip_value")))

        device.executeShellCommand("wm size 720x2300")
        try {
            ActivityScenario.launch(MainActivity::class.java).use {
                tap("Chart"); tap("AI"); tap("Sizing")
                waitFor("Work out a size for BTCUSD")
                capture("4-size-known")
                // The risk is theirs to say: none was saved, so none is filled in.
                type("Distance to the stop \\(pips\\)", "50")
                tap("Work it out"); waitFor("Fill in most to risk on this trade first.")
                capture("5-size-asks")
                type("Most to risk on this trade \\(%\\)", "1")
                tap("Work it out"); waitFor("The most you may use is .* lots.*")
                capture("6-size-answer")
                // The answer goes when a figure changes.
                type("Distance to the stop \\(pips\\)", "60")
                assertNull(find("The most you may use is.*"))
                tap("Work it out"); tap("Use on a buy ticket"); waitFor("▲ Buy now")
                Thread.sleep(3_000)
                // The price moves, and the stop with it: the size keeps the risk it was worked out for.
                waitFor(".*\\(60(\\.0)? pips\\), risk .*")
                capture("7-on-the-ticket")
            }
        } finally { device.executeShellCommand("wm size 720x1280") }
        assertEquals("nothing was sent", before, client.state().positions.size)
    }
}
