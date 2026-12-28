package com.golddesk.mobile

import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import com.golddesk.mobile.data.*
import com.golddesk.mobile.engine.EngineNative
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.*
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.UUID

/** Runs on either branded APK against examples/mobile_verification, never a broker. */
@RunWith(AndroidJUnit4::class)
class OrderLifecycleTest {
    @Test fun bundledRustLoadsAndServesAccountAndHistory() = runBlocking {
        val context = InstrumentationRegistry.getInstrumentation().targetContext
        check(EngineNative.available()) { "This APK is missing its Rust library" }
        val directory = File(context.cacheDir, "rust-check-${UUID.randomUUID()}")
        val config = buildJsonObject {
            put("engine_id", "android-rust-verification")
            put("bind", "127.0.0.1:0")
            put("data_dir", directory.absolutePath)
            put("require_fresh_arm", true)
            putJsonObject("transport") { put("kind", "sim") }
        }
        val port = EngineNative.start(config.toString())
        try {
            val client = CoreClient("http://127.0.0.1:$port")
            repeat(40) { if (client.state().login == 0L) delay(100) }
            val state = client.state()
            assertEquals("Sim", state.server)
            assertEquals(10_000.0, state.balance, 0.001)
            assertFalse(state.engine.armed)
            assertEquals(501, client.bars("XAUUSD", "H4", 501).size)
            assertTrue(client.deals(0, System.currentTimeMillis() / 1000).isEmpty())
            assertEquals(501, EngineNative.chartStudy(DoubleArray(501) { 2000.0 + it }, 0, 20).size)
        } finally { EngineNative.stop() }
    }

    @Test fun ordersBalanceProfitAndHistoryReachTheAndroidApp() = runBlocking {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val context = instrumentation.targetContext
        if (android.os.Build.VERSION.SDK_INT >= 33) {
            instrumentation.uiAutomation.grantRuntimePermission(context.packageName, android.Manifest.permission.POST_NOTIFICATIONS)
        }
        val args = InstrumentationRegistry.getArguments()
        val base = args.getString("verificationUrl") ?: "http://10.0.2.2:9890"
        val account = TradingAccount("verification", "Simulated verification", base, "local-verification-only",
            mtLogin = 1, mtServer = "Sim", connectionMode = ConnectionMode.REMOTE)
        val client = CoreClient(base, account.engineToken, account)
        val before = client.state()
        check(before.server == "Sim" && before.login == 1L && before.engine.transport == "sim") {
            "This test may only mutate the local simulated broker"
        }
        check(before.positions.isEmpty() && before.orders.isEmpty()) { "Use a flat verification account" }
        val prefs = Prefs(context)
        prefs.disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION
        prefs.accounts = listOf(account)
        prefs.useAccount(account.id)
        prefs.historyRange = "today"
        prefs.historySource = "All"
        prefs.historySymbol = ""
        val device = UiDevice.getInstance(instrumentation)
        val evidence = File(context.getExternalFilesDir(null), "verification").apply { mkdirs() }
        // Compose sends content-change events only when an accessibility
        // service is listed, and the test's UiAutomation is not one
        // (services=0, 3 Oct). Nothing then expires UiAutomation's node cache,
        // so every read saw the screen as first read: "Positions · 0" with the
        // position on screen. Each read drops the cache first.
        fun fresh() {
            val automation = instrumentation.uiAutomation
            if (android.os.Build.VERSION.SDK_INT >= 34) automation.clearCache()
            else automation.serviceInfo = automation.serviceInfo
        }
        fun find(selector: BySelector): UiObject2? { fresh(); return device.findObject(selector) }
        fun waitFor(selector: BySelector, timeoutMs: Long = 15_000): UiObject2? {
            val deadline = System.currentTimeMillis() + timeoutMs
            while (true) {
                find(selector)?.let { return it }
                if (System.currentTimeMillis() > deadline) return null
                Thread.sleep(250)
            }
        }
        fun capture(name: String) {
            fresh()
            device.takeScreenshot(File(evidence, "$name.png"))
            device.dumpWindowHierarchy(File(evidence, "$name.xml"))
        }
        fun click(text: String) {
            val control = waitFor(By.text(text))
            if (control == null) capture("failure-missing-control")
            checkNotNull(control) { "Missing control: $text" }
            // A sheet slides in: tap once the control has stopped moving.
            var target: UiObject2 = control
            var at = target.visibleBounds
            for (i in 0 until 20) {
                Thread.sleep(400)
                val now = find(By.text(text)) ?: continue
                val bounds = now.visibleBounds
                val still = bounds == at
                target = now; at = bounds
                if (still) break
            }
            target.click()
        }
        // The app must catch up with the engine on its own; a debug build on
        // the emulator draws a frame every 1-2 s under load.
        fun shows(text: String, what: String) {
            val pattern = java.util.regex.Pattern.compile(text)
            if (waitFor(By.text(pattern)) == null) {
                capture("failure-stale-${what.replace(' ', '-')}")
                error("The app did not show $what within 15 s of the engine")
            }
        }
        val run = "android-${UUID.randomUUID()}"
        suspend fun stateWhere(predicate: (CoreState) -> Boolean): CoreState {
            repeat(60) {
                val s = client.state()
                if (predicate(s)) return s
                delay(250)
            }
            error("Expected account change did not arrive")
        }
        suspend fun send(step: String, command: JsonObject): BrokerResult {
            val result = client.mutate(command, "$run-$step")
            check(result.ok) { "$step was not accepted: $result" }
            return result
        }
        fun command(type: String, fields: JsonObjectBuilder.() -> Unit) = buildJsonObject {
            put("type", type); fields()
        }
        ActivityScenario.launch(MainActivity::class.java).use {
            val ready = waitFor(By.text("Trades"), 30_000) != null
            capture("00-launched")
            assertTrue("Trades tab appears", ready)
            checkNotNull(find(By.text("Trades"))).click()
            capture("01-empty-trades")
            client.arm(ArmAck(warningRead = true, realAccount = false))
            try {
                val buy = command("market") {
                    put("symbol", "XAUUSD"); put("side", "buy"); put("volume", 0.02)
                    put("sl", 1980.0); put("tp", 2020.0); put("comment", "android-test")
                }
                val opened = send("open", buy)
                val ticket = opened.position ?: opened.order ?: error("No position ticket")
                val withPosition = stateWhere { s -> s.positions.any { p -> p.ticket == ticket } }
                val replay = client.mutate(buy, "$run-open")
                assertEquals(opened.copy(price = null), replay.copy(price = null))
                assertEquals(requireNotNull(opened.price), requireNotNull(replay.price), 1e-8)
                assertEquals(1, client.state().positions.size)
                val positionShown = waitFor(By.textContains("XAUUSD")) != null
                if (!positionShown) capture("failure-position-missing")
                assertTrue("Position visible", positionShown)
                delay(1000); capture("02-position")
                val profitLabel = By.text(java.util.regex.Pattern.compile("[▲▼].* USD"))
                val displayedBefore = waitFor(profitLabel)?.text
                assertNotNull("Live P/L displayed in the app", displayedBefore)
                val firstProfit = withPosition.positions.single().profit
                stateWhere { s -> s.positions.singleOrNull()?.let { p -> kotlin.math.abs(p.profit - firstProfit) > 0.001 } == true }
                var displayChanged = false
                repeat(40) {
                    val current = find(profitLabel)?.text
                    if (current != null && current != displayedBefore) displayChanged = true
                    if (!displayChanged) delay(250)
                }
                assertTrue("Displayed live P/L changes with the price", displayChanged)
                send("modify", command("modify_position") { put("ticket", ticket); put("sl", 1985.0); put("tp", 2015.0) })
                stateWhere { s -> s.positions.any { p -> p.ticket == ticket && p.sl == 1985.0 && p.tp == 2015.0 } }
                shows(".*2015\\.00.*", "the new target")
                // The manage sheet, in both themes, for the design record.
                click("Manage")
                click("Move stop")
                waitFor(By.text("Save changes"))
                delay(1500); capture("02b-manage-sheet")
                com.golddesk.mobile.ui.Palette.themeMode = if (com.golddesk.mobile.ui.Palette.dark) "light" else "dark"
                delay(1500); capture("02c-manage-sheet-other-theme")
                find(By.text("Trailing stop"))?.click()
                delay(1500); capture("02d-manage-sheet-trailing")
                com.golddesk.mobile.ui.Palette.themeMode = "system"
                device.pressBack()
                delay(800)
                click("Manage")
                click("Partial")
                click("Confirm partial close")
                click("Done")
                stateWhere { s -> s.positions.any { p -> p.ticket == ticket && kotlin.math.abs(p.volume - 0.01) < 1e-8 } }
                shows("0\\.01 lots.*#$ticket", "the partly closed volume")
                capture("03-partial-close")
                click("Close…")
                click("Close 0.01 lots at market")
                click("Done")
                stateWhere { s -> s.positions.none { p -> p.ticket == ticket } }
                val pending = send("pending", command("pending") {
                    put("symbol", "XAUUSD"); put("kind", "buy_limit"); put("volume", 0.01)
                    put("price", 1975.0); put("sl", 1965.0); put("tp", 1990.0); put("comment", "android-test")
                }).order ?: error("No pending ticket")
                stateWhere { s -> s.orders.any { o -> o.ticket == pending } }
                send("move", command("modify_order") { put("ticket", pending); put("price", 1974.0); put("sl", 1964.0); put("tp", 1989.0) })
                stateWhere { s -> s.orders.any { o -> o.ticket == pending && o.price == 1974.0 } }
                assertTrue("Modified entry reaches the trade card", waitFor(By.text("1974.00")) != null)
                delay(1000); capture("04-pending-order")
                click("Cancel order")
                click("Cancel this order")
                click("Done")
                val flat = stateWhere { s -> s.positions.isEmpty() && s.orders.isEmpty() }
                val deals = client.deals(System.currentTimeMillis() / 1000 - 3600, System.currentTimeMillis() / 1000 + 60)
                    .filter { d -> d.positionId == ticket }
                assertEquals(2, deals.count { d -> d.entry == "out" })
                assertEquals(0.02, deals.filter { d -> d.entry == "out" }.sumOf { d -> d.volume }, 1e-8)
                assertEquals(before.balance + deals.sumOf { d -> d.profit + d.swap + d.commission }, flat.balance, 0.001)
                assertEquals(flat.balance, flat.equity, 0.001)
                assertTrue(flat.engine.uncertain.isEmpty())
                click("History")
                // One row for the trade, however many deals it took: its whole size, and money that matches the account.
                val historyRow = waitFor(By.text("▲ Buy Gold 0.02"))
                capture("05-history")
                // The redesign shows money with its sign and thousands: "$10,001.49".
                val displayedBalance = String.format(java.util.Locale.UK, "%,.2f", flat.balance)
                assertTrue("History displays the reconciled balance", waitFor(By.textContains(displayedBalance)) != null)
                checkNotNull(historyRow) { "Entry and both closes are visible in History" }
                // The row opens in place; low on the screen its details start
                // below the bottom edge, where only a scroll brings them in.
                checkNotNull(waitFor(By.text("▲ Buy Gold 0.02"))).click()
                var detailsOpen = waitFor(By.text("#$ticket"), 3_000) != null
                repeat(4) {
                    if (!detailsOpen) {
                        device.swipe(device.displayWidth / 2, device.displayHeight * 3 / 4, device.displayWidth / 2, device.displayHeight / 3, 20)
                        detailsOpen = waitFor(By.text("#$ticket"), 2_000) != null
                    }
                }
                if (!detailsOpen) capture("failure-history-details")
                assertTrue("History shows this exact position", detailsOpen)
                shows("3: opened once, closed in 2 parts", "the entry and both closes")
                capture("06-history-details")
                // The rulebook card. A rule added now starts at once and is free to
                // change for its first day, so taking it off is immediate. (The
                // 24-hour wait on an older rule is covered by gd-core's tests.)
                val read = client.readRulebook("Stop for the day after two losses in a row.")
                val book = client.addRule(read.rules.singleOrNull()?.rule ?: error("Expected one rule read: $read"))
                val rule = book.rules.singleOrNull() ?: error("Expected one rule in the book: $book")
                assertTrue("Nothing waiting before the removal", book.pending.isEmpty())
                // The control on the same line as [anchor]: every rule row and
                // the dialog have a "Remove".
                fun onLineOf(anchor: UiObject2, text: String): UiObject2? {
                    val line = anchor.visibleBounds
                    fresh()
                    return device.findObjects(By.text(text)).firstOrNull { it.visibleCenter.y in line.top..line.bottom }
                }
                checkNotNull(waitFor(By.desc("Menu"))) { "Missing control: Menu" }.click()
                // The page is found by name: the menu's search has every page, whichever group holds it.
                val page = "Rules and trade management"
                checkNotNull(waitFor(By.clazz(android.widget.EditText::class.java))) { "Missing control: the menu's search" }.text = page
                val entry = waitFor(By.text(page).clazz("android.widget.TextView"))
                if (entry == null) capture("failure-missing-control")
                checkNotNull(entry) { "Missing control: $page" }.click()
                val ruleLine = waitFor(By.text("✓ ${rule.text}"))
                if (ruleLine == null) capture("failure-rulebook-rule")
                checkNotNull(ruleLine) { "The rulebook card shows the rule: ${rule.text}" }
                shows("Free to change for (24 h 0 min|23 h \\d+ min) more", "the rule's age")
                delay(1000); capture("07-rulebook")
                val remove = onLineOf(ruleLine, "Remove")
                if (remove == null) capture("failure-rulebook-remove")
                checkNotNull(remove) { "Missing control: Remove on the rule" }.click()
                shows("Remove this rule now\\?", "the removal question")
                val keep = checkNotNull(waitFor(By.text("Keep it"))) { "Missing control: Keep it" }
                checkNotNull(onLineOf(keep, "Remove")) { "Missing control: Remove in the dialog" }.click()
                shows("None set yet\\.", "the rule taken off at once")
                val after = client.rulebook()
                assertTrue("The engine took the rule off at once: $after", after.rules.none { r -> r.id == rule.id } && after.pending.isEmpty())
                delay(1000); capture("08-rulebook-remove")
                File(evidence, "result.txt").writeText("PASS: market, replay, live P/L, modify, partial close, close, pending, move, cancel, balance, history, rulebook, rulebook removal\n")
            } finally {
                client.disarm()
            }
        }
    }
}
