package com.golddesk.mobile.ui

import com.golddesk.mobile.hub.AdminSection
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.reflect.KClass

class AppMenuTest {
    private val everything = MenuFor(engine = true, hub = true, signedIn = true, sections = Sections(true, true, true, true),
        admin = AdminSection.entries, desk = true)
    private val markets = listOf("XAUUSDm" to "Gold", "BTCUSD" to "Bitcoin", "GER40" to "GER40")

    private fun titles(found: List<Found>) = found.map { when (it) { is Found.Market -> it.label; is Found.Page -> it.page.title; is Found.OneSetting -> it.setting.label } }

    /** Every screen the app has; a new one that is in neither list fails here. */
    @Test
    fun everyScreenHasAPlace() {
        val screens = Screen::class.java.classes.filter { Screen::class.java.isAssignableFrom(it) }.map { it.simpleName }.toSet()
        assertTrue("the list of screens was found", screens.size > 25)
        // Reached another way: first start, the old address of Accounts, and a market's own ticket (from Markets).
        val byOtherWays = setOf("Onboarding", "Setup", "Trade")
        val listed = AppMenu.PAGES.mapNotNull { it.screen?.let { s -> s::class.java.simpleName } }.toSet()
        assertEquals(emptySet<String>(), screens - listed - byOtherWays)
        // And each is in the menu, on the bar, or in a page's own More menu: never by search alone.
        val seen = (AppMenu.groups(everything).flatMap { it.second } + AppMenu.PAGES.filter { it.moreOn != null || it.part.isEmpty() && it.group == null })
            .mapNotNull { it.screen?.let { s -> s::class.java.simpleName } }.toSet() + "Journal"
        assertEquals(emptySet<String>(), screens - seen - byOtherWays)
    }

    @Test
    fun settingsPagesAndAdminSectionsAllOpenSomething() {
        fun parts(k: KClass<out Screen>) = AppMenu.PAGES.filter { it.screen != null && it.screen!!::class == k }.map { it.part }.toSet()
        assertEquals(emptySet<String>(), SettingsPage.entries.map { it.name }.toSet() - parts(Screen.Settings::class))
        // Service health has a screen of its own, Monitoring.
        assertEquals(setOf("Health"), AdminSection.entries.map { it.name }.toSet() - parts(Screen.HubAdmin::class))
        // A name that is not a page would open nothing.
        assertTrue(parts(Screen.Settings::class).all { p -> SettingsPage.entries.any { it.name == p } })
        assertTrue(parts(Screen.Signals::class).all { it in setOf("", "History", "Channels", "Telegram", "Traders", "Performance") })
    }

    @Test
    fun theSixGroupsAreInOrder() {
        assertEquals(listOf("Rules and non-negotiables", "Strategies", "Scripts and marketplace", "Learn and community", "Settings", "Admin"),
            AppMenu.groups(everything).map { it.first.title })
    }

    @Test
    fun adminIsByRole() {
        val member = everything.copy(admin = emptyList())
        assertFalse(AppMenu.groups(member).any { it.first == MenuGroup.ADMIN })
        assertTrue(titles(AppSearch.find("audit", member, markets)).isEmpty())
        val staff = everything.copy(admin = listOf(AdminSection.Members))
        assertEquals(listOf("Brand admin", "Members"), AppMenu.groups(staff).last().second.map { it.title })
        // A super admin has every section.
        assertEquals(AdminSection.entries.size + 1, AppMenu.groups(everything).last().second.size)
    }

    @Test
    fun aMemberSectionThatIsOffIsNotListed() {
        val off = everything.copy(sections = Sections.OFF)
        val learn = AppMenu.groups(off).first { it.first == MenuGroup.LEARN }.second.map { it.title }
        assertFalse("Live calls" in learn || "Hubs & events" in learn || "Traders" in learn)
        assertTrue("Training" in learn)
        assertTrue(AppSearch.find("log a trade", off, markets).isEmpty())
    }

    @Test
    fun signedOutWithNoAccountStillHasTheMenu() {
        val nobody = MenuFor()
        val shown = AppMenu.groups(nobody).flatMap { it.second }.map { it.title }
        assertTrue("Connect an MT5 account" in shown && "New paper account" in shown && "Training" in shown)
        assertFalse("Sign-in and security" in shown)
    }

    @Test
    fun moreOnThisPageHoldsEachPagesOwnExtras() {
        assertTrue(AppMenu.moreOn(Screen.Signals, everything).map { it.title }.containsAll(listOf("Channels", "Telegram", "Backtested traders", "Signal performance")))
        assertTrue(AppMenu.moreOn(Screen.Home, everything).map { it.title }.containsAll(listOf("Calendar & news", "Finish setting up", "Desk status")))
        assertTrue(AppMenu.moreOn(Screen.Chart, everything).map { it.title }.containsAll(listOf("Markets", "Price alerts", "AI Trading Desk")))
        assertFalse(AppMenu.moreOn(Screen.Home, everything.copy(desk = false)).any { it.title == "Desk status" })
    }

    /** The menu's one Settings row opens the front of Settings, so whatever is not there, or inside a page there, is lost. */
    @Test
    fun everySettingsPageIsOnTheFrontOfSettingsOrInsideOneThatIs() {
        val front = SettingsHome.GROUPS.flatMap { it.second }
        assertEquals("each once", front.size, front.toSet().size)
        val settings = AppMenu.PAGES.filter { it.group == MenuGroup.SETTINGS }.map { it.title }.toSet() - "All settings"
        assertEquals(emptySet<String>(), settings - front.toSet() - SettingsHome.INSIDE.keys)
        assertTrue(SettingsHome.INSIDE.values.all { it in front })
        for (t in front + SettingsHome.INSIDE.keys) SettingsIndex.page(t)
        // Signed out with no account there is no empty group, and the ways in are there.
        val nobody = SettingsHome.groups(MenuFor())
        assertTrue(nobody.all { it.second.isNotEmpty() })
        val accounts = nobody.first().second.single { it.title == "Accounts" }
        assertTrue(accounts.line, accounts.line.startsWith("Add MT5 or paper"))
        assertEquals("Accounts", SettingsHome.INSIDE["Connect an MT5 account"])
    }

    @Test
    fun buildAStrategyIsOnePlaceFoundByEveryWayIn() {
        for (q in listOf("own words", "paste pine", "tradingview", "build strategy")) assertTrue(q, "Build a strategy" in titles(AppSearch.find(q, everything, markets)))
        assertEquals(1, AppMenu.PAGES.count { it.screen == Screen.Strategies && it.part in setOf("Build", "Write", "Pine") })
    }

    @Test
    fun theBarHoldsOneToFiveTabs() {
        val five = listOf("home", "signals", "chart", "trades", "history")
        assertEquals(five, AppMenu.toggleTab(five, "quotes"))
        assertEquals(five - "history" + "quotes", AppMenu.toggleTab(AppMenu.toggleTab(five, "history"), "quotes"))
        assertEquals(listOf("home"), AppMenu.toggleTab(listOf("home"), "home"))
    }

    @Test
    fun searchFindsMarketsByEitherName() {
        assertEquals(Found.Market("XAUUSDm", "Gold"), AppSearch.find("gold", everything, markets).first())
        assertEquals(Found.Market("XAUUSDm", "Gold"), AppSearch.find("XAU", everything, markets).first())
        assertEquals(Found.Market("BTCUSD", "Bitcoin"), AppSearch.find("crypto", everything, markets).first())
    }

    @Test
    fun searchFindsPagesAndFeaturesByTheWordsPeopleUse() {
        fun first(q: String) = titles(AppSearch.find(q, everything, markets)).first()
        assertEquals("Price alerts", first("alerts"))
        assertEquals("Widgets", first("widget"))
        assertTrue("Rules and trade management" in titles(AppSearch.find("breakeven", everything, markets)))
        assertTrue("Account settings" in titles(AppSearch.find("app lock", everything, markets)))
        assertTrue("Order flow" in titles(AppSearch.find("footprint", everything, markets)))
        // Every word has to match, and blank or unknown words find nothing.
        assertTrue(AppSearch.find("breakeven zebra", everything, markets).isEmpty())
        assertTrue(AppSearch.find("  ", everything, markets).isEmpty())
    }

    @Test
    fun aNameThatStartsWithTheWordsComesFirst() {
        assertEquals("Chart", titles(AppSearch.find("chart", everything, markets)).first())
        assertEquals("Trades", titles(AppSearch.find("trades", everything, markets)).first())
    }

    @Test
    fun aPageStartIsTakenOnceAndDroppedOnLeaving() {
        PageStart.ask(Screen.Signals, "Telegram")
        assertNull(PageStart.take(Screen.Settings::class))
        assertEquals("Telegram", PageStart.take(Screen.Signals::class))
        assertNull(PageStart.take(Screen.Signals::class))
        PageStart.ask(Screen.Signals, "Telegram"); PageStart.leave(Screen.Home)
        assertNull(PageStart.take(Screen.Signals::class))
        // Opening a page's front asks for nothing inside it.
        PageStart.ask(Screen.Signals, ""); assertNull(PageStart.want)
    }
}
