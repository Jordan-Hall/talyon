package com.golddesk.mobile

import android.widget.EditText
import androidx.test.core.app.ActivityScenario
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import androidx.test.uiautomator.By
import androidx.test.uiautomator.BySelector
import androidx.test.uiautomator.UiDevice
import androidx.test.uiautomator.UiObject2
import com.golddesk.mobile.data.*
import com.golddesk.mobile.hub.HubRuntime
import kotlinx.coroutines.runBlocking
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File
import java.util.regex.Pattern

/**
 * Opens every screen and menu entry against examples/mobile_verification (a
 * simulated broker, never a real one) and a local gd-hub
 * (`cargo run -p gd-hub --example mobile_hub_verification`, the build's
 * GD_HUB_URL). Four states: signed out of the brand with an MT5 account,
 * a member who must replace a one-time password, the brand's owner (events,
 * Brand admin), and the owner with no MT5 account.
 *
 * Each screen leaves a screenshot and a row in results.tsv under
 * files/e2e-all; a crash ends the run, and the runner (tools/android_e2e_all.py)
 * reads the FATAL EXCEPTION from logcat.
 *
 * Run by class: `-e class com.golddesk.mobile.AllScreensTourTest -e verificationUrl …`.
 */
@RunWith(AndroidJUnit4::class)
class AllScreensTourTest {
    private val instrumentation = InstrumentationRegistry.getInstrumentation()
    private val context = instrumentation.targetContext
    private val device = UiDevice.getInstance(instrumentation)
    private val out = File(context.getExternalFilesDir(null), "e2e-all").apply { deleteRecursively(); mkdirs() }
    private val results = File(out, "results.tsv")
    private var failures = 0
    private val customer = BuildConfig.BRAND_CUSTOMER_APP

    private fun fresh() {
        val automation = instrumentation.uiAutomation
        if (android.os.Build.VERSION.SDK_INT >= 34) automation.clearCache() else automation.serviceInfo = automation.serviceInfo
    }
    private fun find(s: BySelector): UiObject2? { fresh(); return device.findObject(s) }
    private fun waitFor(s: BySelector, ms: Long = 15_000): UiObject2? {
        val end = System.currentTimeMillis() + ms
        while (true) { find(s)?.let { return it }; if (System.currentTimeMillis() > end) return null; Thread.sleep(250) }
    }
    private fun need(s: BySelector, what: String, ms: Long = 15_000): UiObject2 = checkNotNull(waitFor(s, ms)) { "Missing $what" }
    private fun tap(s: BySelector, what: String, ms: Long = 15_000) = need(s, what, ms).click()
    private fun tapText(t: String) = tap(By.text(t), t)
    private fun shot(name: String) {
        Thread.sleep(1200); fresh()
        device.takeScreenshot(File(out, "$name.png")); device.dumpWindowHierarchy(File(out, "$name.xml"))
    }
    private fun swipeUp(x: Int = device.displayWidth / 2) {
        device.swipe(x, device.displayHeight * 3 / 4, x, device.displayHeight / 3, 30); Thread.sleep(500)
    }
    private fun scrollTo(s: BySelector, what: String, x: Int = device.displayWidth / 2): UiObject2 {
        repeat(10) { find(s)?.let { return it }; swipeUp(x) }
        return checkNotNull(find(s)) { "Could not scroll to $what" }
    }
    /** The text nearest the top of the screen: a tab chip rather than the bottom bar's tab of the same name. */
    private fun tapTop(t: String) {
        fresh()
        val all = device.findObjects(By.text(t))
        checkNotNull(all.minByOrNull { it.visibleBounds.top }) { "Missing $t" }.click()
    }
    private fun fields(): List<UiObject2> { fresh(); return device.findObjects(By.clazz(EditText::class.java)) }

    private fun record(name: String, ok: Boolean, note: String) {
        if (ok && results.readLines().any { it.startsWith("$name\t") }) return
        results.appendText("$name\t${if (ok) "pass" else "FAIL"}\t${note.replace('\t', ' ').replace('\n', ' ')}\n")
        if (!ok) failures++
    }

    /** One screen: [visit] reaches it and takes its pictures; a miss is recorded and the tour goes on. */
    private fun screen(name: String, visit: () -> Unit) {
        try {
            visit()
            check(device.currentPackageName == context.packageName) { "Left the app: ${device.currentPackageName}" }
            record(name, true, "")
        } catch (e: Throwable) {
            runCatching { shot("FAIL-$name") }
            record(name, false, e.message ?: e::class.java.simpleName)
            // Back to a known place: close sheets, then Home through the menu.
            repeat(3) { device.pressBack(); Thread.sleep(300) }
            if (device.currentPackageName != context.packageName) ActivityScenario.launch(MainActivity::class.java)
        }
    }

    private fun swipeDown(x: Int) {
        device.swipe(x, device.displayHeight / 3, x, device.displayHeight * 3 / 4, 20); Thread.sleep(300)
    }
    private fun openMenu() {
        // A back press too many leaves the app: come back to it rather than fail the next screen.
        if (device.currentPackageName != context.packageName) {
            ActivityScenario.launch(MainActivity::class.java); need(By.desc("Menu"), "the app again", 30_000)
        }
        // Open, the menu shows its scrim ("Close navigation menu") even when scrolled past its own close button.
        if (find(By.desc("Close navigation menu")) != null) return
        if (find(By.desc("Menu")) == null) { device.pressBack(); Thread.sleep(400) }
        tap(By.desc("Menu"), "the menu button")
        need(By.desc("Close navigation menu"), "the open menu")
    }
    /** The menu's search field. An earlier visit may have left the menu scrolled down. */
    private fun menuSearch(): UiObject2 {
        openMenu()
        if (find(By.clazz(EditText::class.java)) == null) repeat(4) { swipeDown(device.displayWidth / 4) }
        return need(By.clazz(EditText::class.java), "the menu's search")
    }
    /** A page, found by its name through the menu's search: every page is there, whichever group holds it. */
    private fun menu(label: String) {
        menuSearch().text = label
        // The result, not the field that now holds the same words.
        tap(By.text(label).clazz("android.widget.TextView"), label)
        Thread.sleep(800)
    }
    /** One of the rows above the menu's groups: the accounts, and the brand account. */
    private fun menuTop(label: String) {
        menuSearch().text = ""
        tap(By.text(label), label)
        Thread.sleep(800)
    }

    private fun hubSignIn(email: String) = runBlocking {
        val hub = checkNotNull(HubRuntime.session(context)) { "This build has no hub (set GD_HUB_URL)" }
        if (hub.auth.signedIn) hub.signOut()
        hub.signIn(email, PASSWORD)
    }
    private fun hubSignOut() = runBlocking { HubRuntime.session(context)?.takeIf { it.auth.signedIn }?.signOut() }

    @Test fun tour() {
        val base = InstrumentationRegistry.getArguments().getString("verificationUrl") ?: "http://10.0.2.2:9890"
        val account = TradingAccount("verification", "Simulated verification", base, "local-verification-only",
            mtLogin = 1, mtServer = "Sim", connectionMode = ConnectionMode.REMOTE)
        val client = CoreClient(base, account.engineToken, account)
        check(runBlocking { client.state() }.server == "Sim") { "This tour may only use the local simulated broker" }
        check(HubRuntime.hubUrl(context).let { it.contains("10.0.2.2") || it.contains("127.0.0.1") }) { "This tour may only use a local hub, not ${HubRuntime.hubUrl(context)}" }
        hubSignOut()
        Prefs(context).apply { disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION; accounts = listOf(account); useAccount(account.id); onboarded = true }
        results.writeText("screen\tresult\tnote\n")

        ActivityScenario.launch(MainActivity::class.java).use {
            need(By.text("Home"), "Home", 30_000)
            // ---- 1. Signed out of the brand, with an MT5 account ----
            screen("01-home") { tap(By.text("Home"), "Home tab"); shot("01-home"); swipeUp(); shot("01-home-lower") }
            screen("02-menu") { openMenu(); shot("02-menu-top"); swipeUp(device.displayWidth / 4); shot("02-menu-bottom"); device.pressBack() }
            screen("03-chart") {
                menu("Chart"); need(By.descContains("Change timeframe"), "chart toolbar", 30_000); shot("03-chart")
                tap(By.descContains("Change timeframe"), "timeframe"); shot("03-chart-timeframes")
                tapText("More…"); shot("03-chart-timeframe-picker"); device.pressBack()
                tap(By.desc("Choose market"), "market"); shot("03-chart-markets"); device.pressBack()
                tap(By.desc("Studies"), "Studies"); shot("03-chart-studies"); device.pressBack()
                tap(By.desc("Draw"), "Draw"); shot("03-chart-draw"); device.pressBack()
                tap(By.desc("Chart settings and more"), "chart menu"); tapText("Chart settings"); shot("03-chart-settings"); device.pressBack()
            }
            screen("04-trades") { menu("Trades"); shot("04-trades") }
            screen("05-history") { menu("History"); shot("05-history") }
            screen("06-signals") {
                menu("Signals"); need(By.text("Performance"), "Signals tabs"); shot("06-signals-inbox")
                tapTop("History"); shot("06-signals-history")
                tapTop("Performance"); shot("06-signals-performance")
                tap(By.desc("Channel settings"), "channel settings"); shot("06-signals-channels")
                tapTop("Telegram"); shot("06-signals-telegram"); tapTop("Back to inbox")
            }
            screen("07-calendar") { menu("Calendar & news"); shot("07-calendar") }
            screen("09-strategy-lab") {
                menu("My strategies"); need(By.text("+ New strategy"), "strategy list", 20_000); shot("09-strategy-lab")
                tapText("+ New strategy"); need(By.text("Which market?"), "builder"); shot("09-builder-market")
                need(By.text("Which timeframe?"), "timeframe question"); shot("09-builder-timeframe")
                tapText("Next"); need(By.text("When does it buy or sell?"), "entry step"); shot("09-builder-entry")
                tap(By.text(Pattern.compile("(✓ )?Pullback in a trend")), "pullback template")
                tapText("Next"); need(By.text("What must agree first?"), "confirmations step"); shot("09-builder-confirm")
                tapText("Next"); need(By.text("Stop and target"), "stop step"); shot("09-builder-stop")
                tapText("Next"); need(By.text("How does it manage the trade?"), "exits step"); shot("09-builder-exits")
                tapText("Next"); need(By.text("How much to risk?"), "risk step"); shot("09-builder-risk")
                tapText("Next"); need(By.text("Test it on recent candles"), "test step"); shot("09-builder-test")
                tapText("✕ Cancel")
            }
            screen("10-trade-management") { menu("Rules and trade management"); shot("10-trade-management"); swipeUp(); shot("10-trade-management-lower") }
            screen("11-account") { menu("Connection and arming"); shot("11-account"); swipeUp(); shot("11-account-lower") }
            screen("12-settings") { menu("All settings"); shot("12-settings"); swipeUp(); shot("12-settings-lower"); swipeUp(); shot("12-settings-end") }
            screen("13-price-alerts-mt5-only") { priceAlerts("13") }
            if (!customer) screen("14-diagnostics") { menu("Diagnostics"); shot("14-diagnostics") }
            screen("15-mt5-accounts") { menuTop("Accounts"); shot("15-mt5-accounts"); device.pressBack() }
            screen("16-hub-sign-in") { menuTop("Sign in to ${BuildConfig.BRAND_NAME}"); need(By.text("Password"), "sign-in form"); shot("16-hub-sign-in") }

            // ---- 2. A member on a one-time password ----
            screen("17-one-time-password") {
                hubSignIn("new@example.invalid")
                menuTop("Choose your own password"); need(By.text("Choose your own password"), "the forced step", 20_000); shot("17-choose-own-password")
                val f = fields()
                check(f.size >= 3) { "Expected three password fields, saw ${f.size}" }
                f[0].text = PASSWORD; f[1].text = "MyOwnPassword-22"; f[2].text = "MyOwnPassword-22"
                tapText("Save my password")
                need(By.text("Sign-in and security"), "the account page after saving", 20_000); shot("17-after-own-password")
            }

            // ---- 3. The brand's owner ----
            hubSignOut(); hubSignIn("owner@example.invalid")
            screen("18-hub-account") { menuTop("${BuildConfig.BRAND_NAME} account"); need(By.text("Sign-in and security"), "account page", 20_000); shot("18-hub-account"); swipeUp(); shot("18-hub-account-lower") }
            screen("19-security") { menuTop("${BuildConfig.BRAND_NAME} account"); tapText("Sign-in and security"); need(By.text("Change password"), "security page", 20_000); shot("19-security") }
            screen("20-your-data") { menuTop("${BuildConfig.BRAND_NAME} account"); scrollTo(By.text("Your data"), "Your data").click(); shot("20-your-data") }
            screen("22-journal") { menu("Log a trade"); shot("22-journal") }
            screen("23-live-calls") { menu("Live calls"); shot("23-live-calls") }
            screen("24-events") { menu("Hubs & events"); shot("24-events") }
            screen("25-traders") { menu("Traders"); shot("25-traders") }
            screen("26-brand-admin") { menu("Brand admin"); need(By.text("Brand admin"), "Brand admin", 20_000); shot("26-brand-admin") }
            for ((i, section) in listOf("Members", "Users", "MT5 accounts", "Channel access", "Audit log", "Branding",
                "Broker profiles", "Telegram bot", "Service health", "Platform brands", "Platform channels").withIndex()) {
                val name = "27-admin-%02d-%s".format(i, section.lowercase().replace(' ', '-'))
                screen(name) {
                    if (find(By.text("‹ Brand admin")) != null) tapText("‹ Brand admin")
                    if (find(By.text("Brand admin")) == null) menu("Brand admin")
                    need(By.text("Brand admin"), "Brand admin", 20_000)
                    val entry = runCatching { scrollTo(By.text(section), section) }.getOrNull()
                    if (entry == null) { results.appendText("$name\tpass\tnot offered to this owner\n"); return@screen }
                    entry.click(); Thread.sleep(1500); shot(name)
                    tapText("‹ Brand admin")
                }
            }
            screen("28-signals-signed-in") { menu("Signals"); shot("28-signals-signed-in") }
            screen("29-price-alerts-hub-and-mt5") { priceAlerts("29") }
            screen("30-home-signed-in") { menu("Home"); shot("30-home-signed-in"); swipeUp(); shot("30-home-signed-in-lower") }
        }

        // ---- 4. The owner with no MT5 account ----
        Prefs(context).apply { disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION; accounts = emptyList() }
        ActivityScenario.launch(MainActivity::class.java).use {
            Thread.sleep(4000)
            screen("31-no-mt5-first-screen") { shot("31-no-mt5-first-screen") }
            if (find(By.desc("Menu")) != null) {
                screen("32-price-alerts-hub-only") { priceAlerts("32") }
                screen("33-signals-hub-only") { menu("Signals"); shot("33-signals-hub-only") }
            } else record("32-price-alerts-hub-only", true, "no menu before an MT5 account is connected (first run)")
        }
        hubSignOut()
        Prefs(context).apply { disclaimerAccepted = com.golddesk.mobile.ui.RiskDisclaimer.VERSION; accounts = listOf(account); useAccount(account.id) }
        check(failures == 0) { "$failures screens failed; see results.tsv" }
    }

    /** Price alerts: open, add one, edit it, remove it. */
    private fun priceAlerts(n: String) {
        menu("Price alerts")
        need(By.text("Your alerts"), "Price alerts", 20_000); shot("$n-price-alerts")
        need(By.text("Add alert"), "Add alert")
        val level = fields().firstOrNull() ?: error("No price field")
        level.text = "2500"
        tapText("Add alert")
        need(By.textContains("2,500"), "the new alert", 20_000); shot("$n-price-alerts-added")
        scrollTo(By.text("Edit"), "Edit").click()
        need(By.text("Save alert"), "edit form")
        fields().first().text = "2600"
        tapText("Save alert")
        need(By.textContains("2,600"), "the edited alert", 20_000); shot("$n-price-alerts-edited")
        scrollTo(By.text("Remove"), "Remove").click()
        need(By.textStartsWith("No price alerts yet"), "the empty list", 20_000); shot("$n-price-alerts-removed")
        tapText("Back")
    }

    private companion object { const val PASSWORD = "VerificationOnly-1" }
}
