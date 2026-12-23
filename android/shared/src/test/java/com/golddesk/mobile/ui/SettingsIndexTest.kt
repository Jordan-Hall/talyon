package com.golddesk.mobile.ui

import com.golddesk.mobile.hub.AdminSection
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

class SettingsIndexTest {
    @Test fun aSettingOfTheMt5AccountLeavesThePaperSideOfTheRules() {
        assertTrue(staysOnPaper(true, null)); assertTrue(staysOnPaper(true, "Non-negotiables")); assertFalse(staysOnPaper(true, "Auto breakeven"))
        assertFalse(staysOnPaper(false, null)); assertFalse(staysOnPaper(false, "Non-negotiables"))
    }

    private val everything = MenuFor(engine = true, hub = true, signedIn = true, sections = Sections(true, true, true, true),
        admin = AdminSection.entries, desk = true)
    private val stranger = everything.copy(signedIn = false, admin = emptyList())
    private val noEngine = everything.copy(engine = false)

    private fun names(typed: String, who: MenuFor = everything) =
        SettingsIndex.find(typed, who).map { when (it) { is Found.OneSetting -> it.setting.label; is Found.Page -> it.page.title; is Found.Market -> error("no markets here") } }

    @After fun clear() = SettingAsked.ask(null)

    @Test
    fun everySettingIsOnAPageThatOpens() {
        assertTrue("the list was read", SettingsIndex.ALL.size > 80)
        for (s in SettingsIndex.ALL) {
            assertTrue(s.label, s.page in AppMenu.PAGES)
            assertTrue("${s.label} opens a screen", s.page.screen != null)
            if (s.page.screen == Screen.Settings) assertTrue(s.label, SettingsPage.entries.any { it.name == s.page.part })
            assertTrue("${s.label} can be reached by someone", s.shown(everything))
        }
        assertEquals("one name once on a page", emptyList<Any>(), SettingsIndex.ALL.groupBy { it.label to it.page.title }.filter { it.value.size > 1 }.keys.toList())
        // The pages a screen asks for by name are there once, and are the ones meant.
        assertEquals(Screen.Signals, SettingsIndex.page("Telegram").screen)
        assertEquals(Screen.Signals, SettingsIndex.page("Channels").screen)
        assertEquals(Screen.Positions, SettingsIndex.page("Account Guardian").screen)
        // Every page of Settings has a place in the list, for its own search.
        for (p in SettingsPage.entries) assertEquals(p.name, SettingsIndex.pageOf(p).part)
    }

    /** A renamed setting would be searched for by a name that is on no screen, and never be outlined. */
    @Test
    fun everyNameIsReallyOnAScreen() {
        val root = File("src/main/java/com/golddesk/mobile")
        assertTrue("run from the module's folder", root.isDirectory)
        val written = root.walkTopDown().filter { it.extension == "kt" && it.name !in setOf("SettingsIndex.kt", "AppMenu.kt") }.joinToString("\n") { it.readText() }
        fun onScreen(name: String) = Regex("\"" + Regex.escape(name) + "(?![\\p{L}\\p{N}])").containsMatchIn(written)
        val missing = SettingsIndex.ALL.flatMap { listOf(it.label) + it.within }.distinct().filterNot(::onScreen)
        assertEquals(emptyList<String>(), missing)
    }

    @Test
    fun otherWordsFindIt() {
        assertEquals("Two-step sign-in", names("2fa").first())
        assertTrue("Colour-blind palette" in names("colour blind"))
        assertTrue("Colour-blind palette" in names("color blind"))
        assertEquals("Auto breakeven", names("breakeven").first())
        assertEquals("Auto breakeven", names("break even").first())
        assertTrue("New paper account" in names("demo"))
        assertEquals("Theme", names("dark").first())
        assertEquals("Change password", names("password").first())
        assertTrue("Account Guardian" in names("ftmo"))
        assertTrue("Channels" in names("ask me"))
    }

    @Test
    fun theNameComesBeforeOtherWordsAndEveryWordHasToMatch() {
        assertEquals("Trailing stop", names("trail").first())
        assertTrue(names("trailing password").isEmpty())
        val both = SettingsIndex.find("daily target", everything).filterIsInstance<Found.OneSetting>().map { it.setting.page.title }
        assertEquals("the same name on two pages is told apart by its page", setOf("Trading settings", "Rules and trade management"), both.toSet())
    }

    @Test
    fun nothingFoundSaysSo() {
        assertTrue(names("zzqx").isEmpty())
        assertTrue(names("").isEmpty())
        assertTrue(names("  - ").isEmpty())
        assertEquals("No setting found for “zzqx”. Try a word such as password, theme or breakeven.", SettingsIndex.nothing(" zzqx "))
        // The words it suggests do find something, for anyone with an account.
        for (w in listOf("password", "theme", "breakeven")) assertTrue(w, names(w).isNotEmpty())
    }

    @Test
    fun onlyWhatThisMemberCanOpen() {
        assertFalse("Two-step sign-in" in names("2fa", stranger))
        assertFalse("Your data" in names("delete", stranger))
        assertFalse("Risk cap" in names("risk cap", noEngine))
        assertFalse("Auto breakeven" in names("breakeven", noEngine))
        assertFalse("Grid" in names("grid", noEngine))
        assertTrue("Theme" in names("dark", stranger.copy(engine = false, hub = false)))
    }

    @Test
    fun theMainSearchFindsTheSameSettings() {
        for (typed in listOf("2fa", "colour blind", "breakeven", "dark", "trailing", "hedging", "account", "chart", "trade", "stop", "risk")) {
            val here = SettingsIndex.find(typed, everything).filterIsInstance<Found.OneSetting>()
            val main = AppSearch.find(typed, everything, emptyList()).filterIsInstance<Found.OneSetting>()
            assertTrue(typed, here.isNotEmpty())
            assertEquals(typed, here, main)
        }
        // With no engine the switches inside are not there, but the way to them still is.
        assertTrue(AppSearch.find("hedging", noEngine, emptyList()).any { it is Found.OneSetting && it.setting.label == "Protections" })
        val many = (1..60).map { "MKT$it" to "Market $it" }
        assertEquals(AppSearch.MOST, AppSearch.find("market", everything, many).count { it is Found.Market })
        // Protections is one setting on Trading settings, not a second answer.
        assertEquals(1, AppSearch.find("protections", everything, emptyList()).count { it is Found.OneSetting && it.setting.label == "Protections" || it is Found.Page && it.page.title == "Protections" })
    }

    @Test
    fun aSettingIsKnownByItsWordsOnTheScreen() {
        assertTrue(SettingsIndex.isIt("App lock", "App lock (PIN & biometrics)"))
        assertTrue(SettingsIndex.isIt("Your computers' AI", "Your computers’ AI"))
        assertFalse(SettingsIndex.isIt("Chart", "Charts"))
        assertFalse(SettingsIndex.isIt("Charts", "Chart"))
    }

    @Test
    fun onlyTheFirstPlaceIsOutlinedAndOnlyOnce() {
        val a = SettingsIndex.ALL.first(); val b = SettingsIndex.ALL.last()
        assertFalse("nothing was asked for", SettingAsked.claim(a, "x"))
        SettingAsked.ask(a)
        assertFalse(SettingAsked.claim(b, "x"))
        assertTrue(SettingAsked.claim(a, "x"))
        assertTrue(SettingAsked.claim(a, "x"))
        assertFalse("a second place with the same name", SettingAsked.claim(a, "y"))
        SettingAsked.release("y")
        assertFalse("only its own place gives it up", SettingAsked.claim(a, "y"))
        SettingAsked.release("x")
        assertTrue("its place went away, so the next has it", SettingAsked.claim(a, "y"))
        SettingAsked.ask(b)
        SettingAsked.done(a)
        assertEquals("a finished one does not end the next", b, SettingAsked.want)
        assertFalse(SettingAsked.found)
        SettingAsked.done(b)
        assertEquals(null, SettingAsked.want)
    }
}
