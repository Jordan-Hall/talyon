package com.golddesk.mobile

import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import com.golddesk.mobile.data.*
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.UUID
import java.util.regex.Pattern

/** Merging trades through the screen, beside trades that must not move. Runs against examples/mobile_verification, never a broker. */
@RunWith(AndroidJUnit4::class)
class MergedTradesDeviceTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val device = UiDevice.getInstance(instrumentation)
    private val evidence = File(instrumentation.targetContext.getExternalFilesDir(null), "verification").apply { mkdirs() }

    // UiAutomation's node cache must be dropped before each read (see OrderLifecycleTest).
    private fun find(pattern: String): UiObject2? {
        val automation = instrumentation.uiAutomation
        if (android.os.Build.VERSION.SDK_INT >= 34) automation.clearCache() else automation.serviceInfo = automation.serviceInfo
        return device.findObject(By.text(Pattern.compile(pattern, Pattern.DOTALL)))
    }

    private fun capture(name: String) {
        find(".*")
        device.takeScreenshot(File(evidence, "merge-$name.png"))
        device.dumpWindowHierarchy(File(evidence, "merge-$name.xml"))
    }

    private fun tap(pattern: String, scroll: Boolean = false) {
        val deadline = System.currentTimeMillis() + 25_000
        var at: android.graphics.Rect? = null
        while (System.currentTimeMillis() < deadline) {
            val bounds = runCatching { find(pattern)?.visibleBounds }.getOrNull()
            // A sheet slides in: tap once the control has stopped moving.
            if (bounds != null && !bounds.isEmpty && bounds == at) {
                device.click(bounds.centerX(), bounds.centerY())
                return
            }
            at = bounds
            if (bounds == null && scroll) device.swipe(device.displayWidth / 2, device.displayHeight * 2 / 3, device.displayWidth / 2, device.displayHeight / 2, 20)
            Thread.sleep(400)
        }
        capture("failure")
        error("Missing control: $pattern")
    }

    private fun waitShown(pattern: String) {
        val deadline = System.currentTimeMillis() + 15_000
        while (find(pattern) == null) {
            if (System.currentTimeMillis() > deadline) { capture("failure"); error("Not shown: $pattern") }
            Thread.sleep(250)
        }
    }

    @Test fun aMergedGroupClosesAloneAndSplits() = runBlocking<Unit> {
        val base = InstrumentationRegistry.getArguments().getString("verificationUrl") ?: "http://10.0.2.2:9890"
        val account = TradingAccount("verification", "Simulated verification", base, "local-verification-only",
            mtLogin = 1, mtServer = "Sim", connectionMode = ConnectionMode.REMOTE)
        val client = CoreClient(base, account.engineToken, account)
        val before = client.state()
        check(before.server == "Sim" && before.login == 1L && before.engine.transport == "sim") { "Simulated broker only" }
        check(before.positions.isEmpty() && before.orders.isEmpty()) { "Use a flat verification account" }
        val prefs = Prefs(instrumentation.targetContext)
        prefs.disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION
        prefs.accounts = listOf(account)
        prefs.useAccount(account.id)
        val run = "merge-${UUID.randomUUID()}"
        suspend fun until(what: String, predicate: (CoreState) -> Boolean): CoreState {
            repeat(80) {
                val s = client.state()
                if (predicate(s)) return s
                delay(250)
            }
            capture("failure")
            val s = client.state()
            error("Did not happen: $what; ${s.positions}, groups ${s.tradeGroups}")
        }
        suspend fun buy(step: String, symbol: String, sl: Double, tp: Double, volume: Double = 0.02): Long {
            val r = client.mutate(buildJsonObject {
                put("type", "market"); put("symbol", symbol); put("side", "buy"); put("volume", volume)
                put("sl", sl); put("tp", tp); put("comment", "merge-test")
            }, "$run-$step")
            check(r.ok) { "$step was not accepted: $r" }
            return r.position ?: r.order ?: error("No ticket")
        }
        client.arm(ArmAck(warningRead = true, realAccount = false))
        try {
            val a = buy("a", "XAUUSD", 1980.0, 2020.0)
            val b = buy("b", "XAUUSD", 1980.0, 2020.0, 0.04)
            val sameMarket = buy("c", "XAUUSD", 1980.0, 2020.0)
            val otherMarket = buy("d", "BTCUSD", 59000.0, 61000.0)
            val mine = setOf(a, b)
            fun outside(s: CoreState) = s.positions.filter { it.ticket !in mine }.associate { it.ticket to it.volume }
            val others = outside(until("four open") { it.positions.size == 4 })
            assertEquals(setOf(sameMarket, otherMarket), others.keys)
            suspend fun mergeBoth(name: String) {
                // The button is above the first trade. A person scrolls back up to it, and so does this.
                repeat(8) { if (find("Merge trades") == null) { device.swipe(device.displayWidth / 2, device.displayHeight / 2, device.displayWidth / 2, device.displayHeight * 4 / 5, 20); Thread.sleep(400) } }
                val at = find("Merge trades")?.visibleBounds ?: run { capture("failure"); error("Merge trades cannot be reached") }
                assertTrue("Merge trades is whole on the screen: $at", at.height() > 0 && at.top > 0 && at.bottom < device.displayHeight * 9 / 10)
                capture("button-$name")
                tap("Merge trades")
                for (t in listOf(a, b)) tap("at .*#$t")
                waitShown("Merge 2")
                capture("picker")
                tap("Merge 2")
                until("merged") { s -> s.tradeGroups.singleOrNull()?.toSet() == mine }
            }
            ActivityScenario.launch(MainActivity::class.java).use {
                tap("Trades")
                mergeBoth("first")
                delay(1500); capture("group")
                tap("Close half", scroll = true)
                waitShown("Close half of 2 positions\\?")
                capture("half-question")
                tap("Close half")
                val halved = until("half closed") { s ->
                    s.positions.any { it.ticket == a && kotlin.math.abs(it.volume - 0.01) < 1e-8 } &&
                        s.positions.any { it.ticket == b && kotlin.math.abs(it.volume - 0.02) < 1e-8 }
                }
                assertEquals("The trades outside the group", others, outside(halved))
                tap("Split into separate trades", scroll = true)
                until("split") { it.tradeGroups.isEmpty() && it.positions.size == 4 }
                mergeBoth("again")
                tap("Close all \\(2\\)", scroll = true)
                tap("Close 2 positions")
                val after = until("group closed") { s -> s.positions.none { it.ticket in mine } }
                assertEquals("The trades outside the group", others, outside(after))
                capture("after")
                assertTrue(after.engine.uncertain.isEmpty())
                until("no group left") { it.tradeGroups.isEmpty() }
            }
        } finally {
            for (p in client.state().positions) client.mutate(buildJsonObject { put("type", "close_position"); put("ticket", p.ticket) }, "$run-end-${p.ticket}")
            client.disarm()
        }
    }
}
