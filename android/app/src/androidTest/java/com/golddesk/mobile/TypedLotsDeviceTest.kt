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
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.regex.Pattern

/**
 * A price typed as lots is refused on every screen that sends an order, and a size the old fault saved is not used.
 * Runs against examples/mobile_verification (`-e verificationUrl`), never a broker. Screenshots go to files/typed-lots.
 */
@RunWith(AndroidJUnit4::class)
class TypedLotsDeviceTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val device = UiDevice.getInstance(instrumentation)
    private val out = File(instrumentation.targetContext.getExternalFilesDir(null), "typed-lots").apply { mkdirs() }
    private val most = "The most you can enter is 100 lots"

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
    private suspend fun CoreClient.sizes() = state().positions.map { it.volume }
    private suspend fun CoreClient.oneMoreAt(lots: Double, before: Int) {
        repeat(60) { if (state().positions.size > before) return@repeat else Thread.sleep(250) }
        val now = sizes()
        assertEquals("one more trade", before + 1, now.size)
        assertEquals(lots, now.last(), 1e-9)
    }

    private suspend fun onATallScreen(run: suspend () -> Unit) {
        device.executeShellCommand("wm size 720x2300")
        try { run() } finally { device.executeShellCommand("wm size 720x1280") }
    }

    @Test fun aShortScreenShowsTheReasonUnderTheBox() = runBlocking<Unit> {
        val client = simulated()
        prefs.oneClick = false
        val before = client.sizes()
        ActivityScenario.launch(MainActivity::class.java).use {
            tap("Chart"); tap(".* Buy")
            type("Lots", "59990.29")
            waitFor("$most.")
            capture("1-ticket-short-screen")
        }
        assertEquals(before, client.sizes())
    }

    @Test fun theChartsTicketRefusesAPriceAndSendsAnOrdinarySize() = runBlocking<Unit> {
        val client = simulated()
        // Tall enough for the whole ticket: on a short screen its buttons are off the bottom, which is another fault.
        onATallScreen { theTicket(client) }
    }

    private suspend fun theTicket(client: CoreClient) {
        prefs.oneClick = false
        val before = client.sizes()
        ActivityScenario.launch(MainActivity::class.java).use {
            tap("Chart"); tap("▲ Buy|.* Buy")
            type("Lots", "59990.29")
            waitFor(".*$most.*")
            assertTrue("Buy is off", !canPress("▲ Buy now"))
            capture("1-ticket-refused")
            type("Lots", "0.015"); waitFor(".*steps of 0.01 lots.*"); assertTrue(!canPress("▲ Buy now"))
            type("Lots", ""); waitFor(".*Enter a size in lots.*"); assertTrue(!canPress("▲ Buy now"))
            assertEquals(before, client.sizes())
            type("Lots", "0,01")
            assertTrue("Buy is on", canPress("▲ Buy now"))
            capture("1-ticket-ordinary")
            tap("▲ Buy now"); tap("Send")
            client.oneMoreAt(0.01, before.size)
        }
    }

    @Test fun theFullPageTicketRefusesAPriceAndSendsAnOrdinarySize() = runBlocking<Unit> {
        val client = simulated()
        onATallScreen { theFullPage(client) }
    }

    private suspend fun theFullPage(client: CoreClient) {
        val before = client.sizes()
        ActivityScenario.launch(MainActivity::class.java).use {
            device.click(44 * device.displayWidth / 720, 123 * device.displayWidth / 720); Thread.sleep(1_000); tap("Markets"); tap("Trade")
            type("Volume \\(lots\\)", "59990.29")
            waitFor(".*$most.*")
            assertTrue("Review is off", !canPress("Review order.*"))
            capture("2-full-page-refused")
            assertEquals(before, client.sizes())
            type("Volume \\(lots\\)", "0.01")
            assertTrue("Review is on", canPress("Review order.*"))
            tap("Review order.*"); Thread.sleep(1_500)
            capture("2-full-page-ordinary")
            tap("Place buy.*|Buy 0.01 .*")
            client.oneMoreAt(0.01, before.size)
        }
    }

    @Test fun theTradeBarRefusesAPriceAndASavedMaximumSendsNothing() = runBlocking<Unit> {
        val client = simulated()
        prefs.oneClick = true
        // As 1.3.7 left it after a price was typed: the most the market allows, with no mark that it was chosen.
        prefs.saveQuickTrade("BTCUSD", QuickTradeDefaults(mode = "lots", lots = 100.0))
        val before = client.sizes()
        ActivityScenario.launch(MainActivity::class.java).use {
            tap("Chart")
            waitFor("Your saved size was 100 lots, the most this market allows. Set it again to use it.")
            capture("3-bar-saved-maximum")
            tap(".* Buy"); Thread.sleep(3_000)
            assertEquals("one-click sent nothing", before, client.sizes())
            tap("Set size"); tap("Type a size…")
            type("Lots", "59990.29")
            waitFor("$most.")
            assertTrue("Save is off", !canPress("Save size"))
            capture("3-bar-refused")
            // The maximum on purpose: kept, and one tap asks once before it goes.
            type("Lots", "100"); tap("Save size"); waitFor("100")
            tap(".* Buy"); waitFor("Buy 100 lots\\?")
            capture("3-bar-asks-once")
            assertEquals(before, client.sizes())
            tap("Not now")
            tap("100"); tap("Type a size…"); type("Lots", "0.01"); tap("Save size"); waitFor("0.01")
            tap(".* Buy")
            client.oneMoreAt(0.01, before.size)
            capture("3-bar-ordinary")
        }
    }

    @Test fun aSizeTenTimesTheUsualIsAskedAboutOnceMoreUnlessThatIsOff() = runBlocking<Unit> {
        val client = simulated()
        prefs.oneClick = true
        prefs.chartShow = com.golddesk.mobile.chart.ChartShown.with(prefs.chartShow, com.golddesk.mobile.chart.ChartShown.WARN_SIZE, true)
        val had = client.sizes().size
        repeat(5) { check(client.oneClick(CoreCommands.market("BTCUSD", true, 0.01, 0.0, 0.0, "chart")).ok) }
        prefs.saveQuickTrade("BTCUSD", QuickTradeDefaults(mode = "lots").withLots(0.3))
        repeat(40) { if (client.sizes().size < had + 5) Thread.sleep(250) }
        val before = client.sizes()
        ActivityScenario.launch(MainActivity::class.java).use {
            tap("Chart"); waitFor("0.3")
            tap(".* Buy"); waitFor("Send 0.3 lots\\?"); waitFor("0.3 lots is 30 times your usual size on this market, 0.01 lots.*")
            capture("4-unusual-size")
            tap("Go back"); Thread.sleep(2_000)
            assertEquals("nothing went", before, client.sizes())
            tap(".* Buy"); tap("Yes, send it")
            client.oneMoreAt(0.3, before.size)
            prefs.chartShow = com.golddesk.mobile.chart.ChartShown.with(prefs.chartShow, com.golddesk.mobile.chart.ChartShown.WARN_SIZE, false)
            tap(".* Buy")
            client.oneMoreAt(0.3, before.size + 1)
        }
    }
}
