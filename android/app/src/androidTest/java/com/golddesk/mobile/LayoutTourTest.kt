package com.golddesk.mobile

import android.graphics.Rect
import android.widget.EditText
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import com.golddesk.mobile.data.*
import com.golddesk.mobile.ui.Palette
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.regex.Pattern

/** What the ticket's own test does not open. Runs against examples/mobile_verification, never a broker. Screenshots go to files/layout. */
@RunWith(AndroidJUnit4::class)
class LayoutTourTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val device = UiDevice.getInstance(instrumentation)
    private val out = File(instrumentation.targetContext.getExternalFilesDir(null), "layout").apply { mkdirs() }

    private fun fresh() {
        val a = instrumentation.uiAutomation
        if (android.os.Build.VERSION.SDK_INT >= 34) a.clearCache() else a.serviceInfo = a.serviceInfo
    }
    private fun find(pattern: String): UiObject2? { fresh(); return device.findObject(By.text(Pattern.compile(pattern, Pattern.DOTALL))) }
    private fun capture(name: String) { fresh(); device.takeScreenshot(File(out, "$name.png")); device.dumpWindowHierarchy(File(out, "$name.xml")) }
    private fun waitFor(pattern: String, seconds: Int = 25): UiObject2 {
        val end = System.currentTimeMillis() + seconds * 1_000L
        while (System.currentTimeMillis() < end) { runCatching { find(pattern) }.getOrNull()?.let { return it }; Thread.sleep(150) }
        capture("failure"); error("Not shown: $pattern")
    }
    private fun tap(pattern: String) { waitFor(pattern); Thread.sleep(700); waitFor(pattern).visibleBounds.let { device.click(it.centerX(), it.centerY()) } }
    private fun open(page: String) {
        fresh()
        (device.findObject(By.desc("Menu")) ?: error("No menu")).click(); Thread.sleep(1_000)
        fresh()
        (device.findObject(By.clazz(EditText::class.java)) ?: error("No menu search")).text = page
        Thread.sleep(800); fresh()
        (device.findObject(By.text(page).clazz("android.widget.TextView")) ?: error("No page $page")).click()
        Thread.sleep(2_500)
    }

    private lateinit var prefs: Prefs
    private suspend fun simulated(): CoreClient {
        val base = InstrumentationRegistry.getArguments().getString("verificationUrl")
        assumeTrue("Needs the simulated broker", base != null)
        val account = TradingAccount("verification", "Simulated verification", base!!, "local-verification-only", mtLogin = 1, mtServer = "Sim", connectionMode = ConnectionMode.REMOTE)
        val client = CoreClient(base, account.engineToken, account)
        check(client.state().let { it.server == "Sim" && it.login == 1L && it.engine.transport == "sim" }) { "Simulated broker only" }
        prefs = Prefs(instrumentation.targetContext)
        prefs.disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION
        prefs.accounts = listOf(account); prefs.useAccount(account.id); prefs.chartSymbol = "BTCUSD"
        prefs.quickTradeChangeRead(); prefs.oneClick = false
        client.arm(ArmAck(warningRead = true, realAccount = false))
        return client
    }

    /** Trades, Signals and the paper desk: no floating button over anything, and Ask AI in the page's own menu. */
    @Test fun askAiIsInTheMenuWhereOrdersAreSentOrClosed() = runBlocking<Unit> {
        val client = simulated()
        if (client.state().positions.isEmpty()) check(client.placeByHand(CoreCommands.market("BTCUSD", true, 0.01, 59_000.0, 61_000.0, "mobile")).ok)
        ActivityScenario.launch(MainActivity::class.java).use {
            // It floats on Home, so its absence elsewhere means something.
            fun floats(): Boolean { fresh(); return device.hasObject(By.desc("Ask AI")) }
            waitFor("Chart"); Thread.sleep(2_000)
            assertTrue("Home: Ask AI does not float, or has no name", floats())
            for (page in listOf("Trades", "Signals", "Paper practice")) {
                if (page == "Paper practice") open(page) else { tap(page); Thread.sleep(2_000) }
                capture("page-${page.replace(' ', '-')}")
                assertTrue("$page: Ask AI floats", !floats())
                fresh()
                (device.findObject(By.desc("More on this page")) ?: error("$page has no menu of its own")).click()
                tap("Ask AI"); waitFor("Ask about the trend.*")
                capture("asked-from-${page.replace(' ', '-')}")
                device.pressBack(); Thread.sleep(1_000)
                if (find("Ask about the trend.*") != null) { device.pressBack(); Thread.sleep(1_000) }
            }
        }
    }

    /** A quick tap on Buy with the keyboard standing still, up or down, is taken at once. */
    @Test fun aQuickTapOnBuyIsNotIgnored() = runBlocking<Unit> {
        val client = simulated()
        val before = client.state().positions.size
        ActivityScenario.launch(MainActivity::class.java).use {
            tap("Chart"); tap("▲ Buy")
            fun button(): Rect = generateSequence(waitFor("▲ Buy now")) { it.parent }.first { it.isClickable }.visibleBounds
            fun taken(what: String) {
                val b = button()
                device.click(b.centerX(), b.centerY())
                val began = System.currentTimeMillis()
                while (find("Confirm .*") == null) { if (System.currentTimeMillis() - began > 4_000) { capture("failure"); error("$what: the tap was ignored") } }
                android.util.Log.i("LayoutTour", "$what: asked after ${System.currentTimeMillis() - began} ms")
                tap("Back"); Thread.sleep(700)
            }
            waitFor("▲ Buy now"); Thread.sleep(500)
            repeat(3) { taken("keyboard down, tap ${it + 1}") }
            fresh(); device.findObjects(By.clazz(EditText::class.java)).first().click(); Thread.sleep(1_500)
            taken("keyboard up")
        }
        assertEquals("nothing was sent", before, client.state().positions.size)
    }

    /** The rows of choices on other pages, at ordinary and the largest text, and the ticket in the light theme. */
    @Test fun choicesElsewhereAndTheLightTheme() = runBlocking<Unit> {
        simulated()
        prefs.chartShow = com.golddesk.mobile.chart.ChartShown.with(prefs.chartShow, "warn_tiny", true)
        try {
            for (scale in listOf("1.0", "2.0")) {
                device.executeShellCommand("settings put system font_scale $scale"); Thread.sleep(1_000)
                ActivityScenario.launch(MainActivity::class.java).use {
                    waitFor("Chart"); Thread.sleep(1_500)
                    // Tall enough to see a whole page of them.
                    for (page in (InstrumentationRegistry.getArguments().getString("pages") ?: PAGES).split(",")) { open(page); capture("choices-${page.replace(' ', '-')}-$scale") }
                }
            }
            device.executeShellCommand("settings put system font_scale 1.0"); Thread.sleep(1_000)
            ActivityScenario.launch(MainActivity::class.java).use {
                Palette.themeMode = "light"
                tap("Chart"); Thread.sleep(1_500); tap("▲ Buy"); waitFor("▲ Buy now")
                fresh(); device.findObjects(By.clazz(EditText::class.java)).first { b -> b.findObject(By.text("Stop")) != null }.text = "10"
                waitFor("▲ Your stop is very close.*")
                capture("light-ticket-warning")
                fresh(); device.findObjects(By.clazz(EditText::class.java)).first { b -> b.findObject(By.text("Lots")) != null }.text = "59990.29"
                waitFor("The most you can enter is 100 lots."); capture("light-ticket-refused")
            }
        } finally {
            Palette.themeMode = "system"
            device.executeShellCommand("settings put system font_scale 1.0")
        }
    }

    private companion object { const val PAGES = "Appearance,Notifications,Widgets,Rules and trade management" }
}
