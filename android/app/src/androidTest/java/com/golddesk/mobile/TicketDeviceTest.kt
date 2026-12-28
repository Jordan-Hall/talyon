package com.golddesk.mobile

import android.accessibilityservice.AccessibilityServiceInfo
import android.graphics.Rect
import android.view.accessibility.AccessibilityWindowInfo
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
 * The order ticket's Buy or Sell and Cancel: whole, clear of the phone's buttons and the keyboard, and never moved by a
 * warning. Opens tickets only and sends nothing. Runs against examples/mobile_verification (`-e verificationUrl`), whose
 * engine says for itself that a 10 pip stop on Bitcoin is very close.
 */
@RunWith(AndroidJUnit4::class)
class TicketDeviceTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val device = UiDevice.getInstance(instrumentation)
    private val out = File(instrumentation.targetContext.getExternalFilesDir(null), "ticket").apply { mkdirs() }
    private val density = instrumentation.targetContext.resources.displayMetrics.density
    private val problems = LinkedHashSet<String>()

    private fun find(pattern: String): UiObject2? {
        val automation = instrumentation.uiAutomation
        if (android.os.Build.VERSION.SDK_INT >= 34) automation.clearCache() else automation.serviceInfo = automation.serviceInfo
        return device.findObject(By.text(Pattern.compile(pattern, Pattern.DOTALL)))
    }

    private fun capture(name: String) { find(".*"); device.takeScreenshot(File(out, "$name.png")); device.dumpWindowHierarchy(File(out, "$name.xml")) }

    private fun waitFor(pattern: String, seconds: Int = 25): UiObject2 {
        val deadline = System.currentTimeMillis() + seconds * 1_000L
        while (System.currentTimeMillis() < deadline) { runCatching { find(pattern) }.getOrNull()?.let { return it }; Thread.sleep(250) }
        capture("failure"); error("Not shown: $pattern")
    }

    private fun tap(pattern: String) = waitFor(pattern).visibleBounds.let { device.click(it.centerX(), it.centerY()) }

    private fun size(id: String) = instrumentation.targetContext.resources.run { getDimensionPixelSize(getIdentifier(id, "dimen", "android")) }

    /** Turns the phone and waits until the screen has turned: a slow emulator was measured while still the other way up. */
    private fun turn(sideways: Boolean) {
        if (sideways) device.setOrientationLeft() else device.setOrientationNatural()
        val deadline = System.currentTimeMillis() + 15_000
        while ((device.displayWidth > device.displayHeight) != sideways) {
            check(System.currentTimeMillis() < deadline) { "The screen did not turn" }
            Thread.sleep(200)
        }
        Thread.sleep(1_500)
    }

    /** Where the phone's own buttons or the keyboard begin. */
    private fun free(sideways: Boolean): Rect {
        val area = if (sideways) Rect(0, 0, device.displayWidth - size("navigation_bar_width"), device.displayHeight)
        else Rect(0, 0, device.displayWidth, device.displayHeight - size("navigation_bar_height"))
        keyboard()?.let { area.bottom = minOf(area.bottom, it.top) }
        return area
    }

    private fun keyboard(): Rect? {
        val a = instrumentation.uiAutomation
        a.serviceInfo = a.serviceInfo.apply { flags = flags or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS }
        return a.windows.firstOrNull { it.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD }?.let { w -> Rect().also(w::getBoundsInScreen) }?.takeIf { it.height() > 100 }
    }

    private val send = "[▲▼] (Buy now|Sell now|Place .*)"

    private fun button(pattern: String): Rect = generateSequence(waitFor(pattern)) { it.parent }.first { it.isClickable }.visibleBounds

    /** Checks both buttons where they now are, and returns where the one that sends is. */
    private fun check(what: String, sideways: Boolean): Rect {
        val area = free(sideways)
        val least = (48 * density).toInt() - 1
        val at = button(send)
        for ((name, b) in listOf("send" to at, "cancel" to button("Cancel"))) {
            if (!area.contains(b)) problems += "$what: $name $b is outside $area"
            if (b.height() < least) problems += "$what: $name is ${b.height()} px tall, needs $least"
        }
        return at
    }

    @Test fun theButtonsAreAlwaysWholeAndStayPut() = runBlocking<Unit> {
        val base = InstrumentationRegistry.getArguments().getString("verificationUrl")
        assumeTrue("Needs the simulated broker", base != null)
        val account = TradingAccount("verification", "Simulated verification", base!!, "local-verification-only",
            mtLogin = 1, mtServer = "Sim", connectionMode = ConnectionMode.REMOTE)
        val client = CoreClient(base, account.engineToken, account)
        val before = client.state()
        check(before.server == "Sim" && before.login == 1L && before.engine.transport == "sim") { "Simulated broker only" }
        val prefs = Prefs(instrumentation.targetContext)
        prefs.disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION
        prefs.accounts = listOf(account); prefs.useAccount(account.id); prefs.chartSymbol = "BTCUSD"
        prefs.quickTradeChangeRead(); prefs.oneClick = false
        // Off until it is asked for.
        prefs.chartShow = com.golddesk.mobile.chart.ChartShown.with(prefs.chartShow, "warn_tiny", true)
        client.arm(ArmAck(warningRead = true, realAccount = false))
        var warned = 0
        try {
            for (scale in (InstrumentationRegistry.getArguments().getString("scales") ?: "1.0,1.5,2.0").split(",")) for (sideways in listOf(false, true)) {
                val name = "${if (sideways) "landscape" else "portrait"}-$scale"
                device.executeShellCommand("settings put system font_scale $scale")
                turn(sideways = false)
                ActivityScenario.launch(MainActivity::class.java).use {
                    tap("Chart"); waitFor("[▲] Buy")
                    if (sideways) turn(sideways = true)
                    for (type in listOf("Now", "Limit", "Stop", "Stop limit")) {
                        tap(if (type == "Limit") "[▼] Sell" else "[▲] Buy")
                        waitFor(send); Thread.sleep(1_200)
                        if (type != "Now") { tap(type); waitFor("[▲▼] Place .*"); Thread.sleep(600) }
                        val at = check("$name $type", sideways)
                        if (type == "Now") {
                            // A stop much too close brings the warning; clearing it takes the warning away again.
                            reach { find("Stop and target in pips") }?.click(); Thread.sleep(600)
                            val shown = button(send)
                            // Each box's name is inside it.
                            fun stopBox() = device.findObjects(By.clazz(EditText::class.java)).firstOrNull { it.findObject(By.text("Stop")) != null }
                            checkNotNull(reach { find(".*"); stopBox() }) { "No stop box" }.text = "10"
                            Thread.sleep(2_500)
                            if (find("▲ Your stop.*") != null) warned++
                            capture("$name-warning")
                            val after = check("$name with the warning", sideways)
                            if (after != shown) problems += "$name: the warning moved the button from $shown to $after"
                            device.findObjects(By.clazz(EditText::class.java)).first().click(); Thread.sleep(2_000)
                            check("$name keyboard${if (keyboard() == null) " (none came)" else ""}", sideways); capture("$name-keyboard")
                            if (keyboard() != null) {
                                // Tapped where Buy will be, and where it was, while it is on its way: neither is a Buy.
                                val up = button(send); val box = device.findObjects(By.clazz(EditText::class.java)).first().visibleCenter
                                device.pressBack(); device.click(shown.centerX(), shown.centerY()); Thread.sleep(1_500)
                                if (find("Confirm .*") != null) { problems += "$name: a tap while the keyboard closed was a Buy"; tap("Back"); Thread.sleep(600) }
                                device.click(box.x, box.y); device.click(up.centerX(), up.centerY()); Thread.sleep(1_500)
                                if (find("Confirm .*") != null) { problems += "$name: a tap while the keyboard opened was a Buy"; tap("Back"); Thread.sleep(600) }
                                if (keyboard() != null) { device.pressBack(); Thread.sleep(1_500) }
                                // Standing still, it works.
                                tap(send); if (find("Confirm .*") == null) Thread.sleep(800)
                                if (find("Confirm .*") == null) problems += "$name: Buy did nothing once still" else { tap("Back"); Thread.sleep(600) }
                            }
                            reach { find("Partials") }?.click(); Thread.sleep(600)
                            reach {
                                val at = find("Take partials with this trade")?.visibleBounds ?: return@reach null
                                device.findObjects(By.checkable(true)).firstOrNull { it.visibleBounds.left > at.centerX() && kotlin.math.abs(it.visibleBounds.centerY() - at.centerY()) < 48 * density }
                            }?.click(); Thread.sleep(800)
                            if (reach { find("Close %|\\+ Add a partial") } == null) problems += "$name: partials did not open"
                            val open = check("$name partials", sideways); capture("$name-partials")
                            if (open != shown) problems += "$name: partials moved the button from $shown to $open"
                        } else capture("$name-${type.replace(' ', '-')}")
                        tap("Cancel"); Thread.sleep(1_200)
                        if (find(send) != null) problems += "$name $type: Cancel did not close the ticket"
                    }
                }
            }
        } finally {
            device.executeShellCommand("settings put system font_scale 1.0")
            device.setOrientationNatural(); device.unfreezeRotation()
        }
        assertTrue(problems.joinToString("\n"), problems.isEmpty())
        assertTrue("No warning was ever shown, so its effect was not tested", warned > 0)
        val after = client.state()
        assertEquals("Nothing was sent", before.positions.size to before.orders.size, after.positions.size to after.orders.size)
    }

    /** Scrolls the ticket's boxes until [look] finds something. */
    private fun reach(look: () -> UiObject2?): UiObject2? {
        repeat(14) {
            look()?.let { return it }
            val foot = button(send).top
            // Above the warning, which does not carry the boxes with it.
            device.swipe(device.displayWidth / 3, foot - (115 * density).toInt(), device.displayWidth / 3, foot - (185 * density).toInt(), 20)
            Thread.sleep(500)
        }
        return look()
    }
}
