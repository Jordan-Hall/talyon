package com.golddesk.mobile.engine

import com.golddesk.mobile.data.ConnectionMode
import com.golddesk.mobile.data.TradingAccount
import com.golddesk.mobile.engine.SeveralAccounts.Running
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SeveralAccountsTest {
    private fun account(id: String, name: String, login: Long, password: String = "pw") =
        TradingAccount(id, name, mtLogin = login, mtServer = "Vantage-Demo", mtPassword = password, connectionMode = ConnectionMode.WEBTERM)

    private val live = account("a-live", "Live USD", 10_000_003)
    private val demo = account("a-demo", "Demo GBP", 10_000_001)
    private val prop = account("a-prop", "Prop 1", 5_046_123)
    private val extra = account("a-extra", "Demo 4", 5_046_999)
    private val desk = TradingAccount("a-desk", "Laptop", engineUrl = "https://desk.example", engineToken = "t", connectionMode = ConnectionMode.REMOTE)
    private val all = listOf(live, demo, prop, extra, desk)

    private fun running(a: TradingAccount, armed: Boolean = false, connected: Boolean = true, onScreen: Boolean = false) =
        Running(a.storageKey, a.id, a.name, a.mtLogin, connected = connected, armed = armed, brokerUp = connected, onScreen = onScreen)

    @Test
    fun anAccountNotMeantToRunOrLoggedInToAgainMustBeArmedAgain() {
        val p = "require_fresh_arm_"
        val saved = setOf(p + live.storageKey, p + demo.storageKey, "require_fresh_arm", "paused")
        assertEquals(setOf(p + demo.storageKey), SeveralAccounts.mustArmAgain(saved, p, setOf(live.storageKey), null))
        assertEquals("a running account keeps its crash recovery", emptySet<String>(), SeveralAccounts.mustArmAgain(saved, p, setOf(live.storageKey, demo.storageKey), null))
        assertEquals(setOf(p + live.storageKey), SeveralAccounts.mustArmAgain(saved, p, setOf(live.storageKey, demo.storageKey), live.storageKey))
        assertEquals("the single engine's flags are never touched", emptySet<String>(), SeveralAccounts.mustArmAgain(setOf("require_fresh_arm", "paused"), p, emptySet(), live.storageKey))
    }

    @Test
    fun aNotificationOnlyActsOnTheAccountItWasRaisedFor() {
        assertTrue("setting off: as before", SeveralAccounts.mayAct("", ""))
        assertTrue(SeveralAccounts.mayAct(live.storageKey, live.storageKey))
        assertFalse(SeveralAccounts.mayAct(live.storageKey, demo.storageKey))
        assertFalse("raised before the setting was turned on", SeveralAccounts.mayAct("", demo.storageKey))
        assertFalse(SeveralAccounts.mayAct(live.storageKey, ""))
    }

    @Test
    fun everyAccountHasItsOwnDirectoryAndEngineId() {
        val root = java.nio.file.Files.createTempDirectory("several").toFile()
        val configs = listOf(live, demo, prop).mapIndexed { i, a -> com.golddesk.mobile.data.ConnectionConfig.host(a, root, "phone", "token-$i", false, requireFreshArm = true) }
        for (name in listOf("data_dir", "engine_id")) {
            val values = configs.map { it[name]?.toString() }
            assertFalse(name, null in values)
            assertEquals(name, 3, values.toSet().size)
        }
        root.deleteRecursively()
    }

    @Test
    fun withTheSettingOffOnlyTheAccountOnScreenRuns() {
        val plan = SeveralAccounts.plan(enabled = false, accounts = all, onScreen = live, keepRunning = setOf(demo.id, prop.id))
        assertEquals(listOf(live), plan.run)
        assertTrue(plan.overCap.isEmpty())
        // A desk elsewhere is not an engine on this phone.
        assertTrue(SeveralAccounts.plan(false, all, desk, emptySet()).run.isEmpty())
    }

    @Test
    fun withItOnTheAccountOnScreenAndThoseKeptRunningRunAndNoOthers() {
        val plan = SeveralAccounts.plan(true, all, onScreen = demo, keepRunning = setOf(live.id))
        assertEquals(listOf(demo, live), plan.run)
        // Keep running on the account on screen is not a second engine.
        assertEquals(listOf(demo), SeveralAccounts.plan(true, all, demo, setOf(demo.id)).run)
        // A desk, an unknown id and an account with no password are never started.
        val noPassword = account("a-nopw", "No password", 111, password = "")
        val odd = SeveralAccounts.plan(true, all + noPassword, live, setOf(desk.id, "gone", noPassword.id))
        assertEquals(listOf(live), odd.run)
        // The same login saved twice is one engine, not two on one ledger.
        val twin = live.copy(id = "a-live-2", name = "Live again")
        assertEquals(listOf(demo, live), SeveralAccounts.plan(true, all + twin, demo, setOf(live.id, twin.id)).run)
    }

    @Test
    fun noMoreThanTheCapEverRunAndTheAccountOnScreenIsNeverTheOneLeftOut() {
        assertEquals(3, SeveralAccounts.CAP)
        val plan = SeveralAccounts.plan(true, all, onScreen = extra, keepRunning = setOf(live.id, demo.id, prop.id))
        assertEquals(listOf(extra, live, demo), plan.run)
        assertEquals(listOf(prop), plan.overCap)
        // So the app refuses before it happens, and says why.
        val refused = SeveralAccounts.switchRefusal(all, extra, setOf(live.id, demo.id, prop.id))!!
        assertTrue(refused, "Demo 4 cannot be opened yet" in refused && "3 accounts can run at once" in refused && "Keep running" in refused)
        assertNull(SeveralAccounts.switchRefusal(all, prop, setOf(live.id, demo.id, prop.id)))
        assertNull(SeveralAccounts.switchRefusal(all, extra, setOf(live.id, demo.id)))
        assertNull("a desk is not an engine on this phone", SeveralAccounts.switchRefusal(all, desk, setOf(live.id, demo.id, prop.id)))
        assertEquals(SeveralAccounts.capMessage, SeveralAccounts.keepRunningRefusal(all, onScreen = extra, keepRunning = setOf(live.id, demo.id), id = prop.id))
        assertNull(SeveralAccounts.keepRunningRefusal(all, onScreen = live, keepRunning = setOf(live.id, demo.id), id = prop.id))
    }

    @Test
    fun onlyWhatChangedIsStoppedOrStarted() {
        val plan = SeveralAccounts.plan(true, all, onScreen = demo, keepRunning = setOf(live.id))
        val changes = SeveralAccounts.changes(runningKeys = setOf(live.storageKey, prop.storageKey), plan = plan)
        assertEquals("live keeps running untouched", setOf(prop.storageKey), changes.stop)
        assertEquals(listOf(demo), changes.start)
        val none = SeveralAccounts.changes(setOf(live.storageKey, demo.storageKey), plan)
        assertTrue(none.stop.isEmpty() && none.start.isEmpty())
    }

    @Test
    fun aNewPasswordIsADifferentEngineAndANicknameIsNot() {
        assertEquals(SeveralAccounts.identity(live), SeveralAccounts.identity(live.copy(id = "other", name = "Renamed")))
        assertNotEquals(SeveralAccounts.identity(live), SeveralAccounts.identity(live.copy(mtPassword = "new")))
        assertNotEquals(SeveralAccounts.identity(live), SeveralAccounts.identity(demo))
    }

    @Test
    fun aSessionIsOnlyBuiltOnTheChosenAccountsEngine() {
        assertTrue(SeveralAccounts.screenMatches(live.storageKey, live))
        assertFalse("the engine on screen is still the account being left", SeveralAccounts.screenMatches(live.storageKey, demo))
        assertFalse(SeveralAccounts.screenMatches(live.storageKey, null))
        assertTrue("the single engine has no key and is checked by login", SeveralAccounts.screenMatches("", demo))
    }

    @Test
    fun theArmConfirmationNamesTheAccountAndEveryOtherArmedOne() {
        assertEquals("Arm Live USD?", SeveralAccounts.armTitle("Live USD"))
        val engines = listOf(running(live), running(demo, armed = true), running(prop, armed = true))
        val others = SeveralAccounts.armed(engines, exceptKey = live.storageKey)
        assertEquals("Also armed: Demo GBP, Prop 1", SeveralAccounts.alsoArmed(others))
        val detail = SeveralAccounts.armDetail("Live USD", others)
        assertTrue(detail, "for Live USD" in detail && "Also armed: Demo GBP, Prop 1. They stay armed." in detail)
        val one = SeveralAccounts.armDetail("Live USD", others.take(1))
        assertTrue(one, "Also armed: Demo GBP. It stays armed." in one)
        assertNull(SeveralAccounts.alsoArmed(emptyList()))
        assertTrue("No other account is armed." in SeveralAccounts.armDetail("Live USD", emptyList()))
        // The account being armed is never listed as "also".
        assertTrue(SeveralAccounts.armed(listOf(running(live, armed = true)), exceptKey = live.storageKey).isEmpty())
    }

    @Test
    fun aSwitchSaysWhichAccountsStayArmed() {
        val engines = listOf(running(live, armed = true, onScreen = true), running(demo, armed = true), running(prop))
        // Leaving an armed account that keeps running: it is not disarmed, and the words say so loudly.
        val stays = SeveralAccounts.switchWords(leaving = live, to = prop, running = engines, keepRunning = setOf(live.id, demo.id))
        assertTrue(stays.warning, "Live USD stays armed and keeps trading on its own" in stays.warning)
        assertTrue(stays.warning, "Also armed: Demo GBP." in stays.warning)
        assertTrue(stays.warning, "Prop 1 is connected and not armed until you arm it." in stays.warning)
        assertEquals("Switch, Live USD stays armed", stays.action)
        assertTrue(stays.loud)
        // Switching to an account that is itself armed says that too.
        val toArmed = SeveralAccounts.switchWords(live, demo, engines, setOf(live.id, demo.id))
        assertTrue(toArmed.warning, "Demo GBP is already armed." in toArmed.warning)
        assertFalse("the target is not listed as also armed", "Also armed" in toArmed.warning)
    }

    @Test
    fun leavingAnAccountThatIsNotKeptRunningStillDisarmsItAndSaysSo() {
        val engines = listOf(running(live, armed = true, onScreen = true), running(demo, armed = true))
        val words = SeveralAccounts.switchWords(leaving = live, to = extra, running = engines, keepRunning = setOf(demo.id))
        assertTrue(words.warning, "Live USD is armed and is not kept running: switching stops and disarms it." in words.warning)
        assertTrue(words.warning, "Also armed: Demo GBP." in words.warning)
        assertTrue(words.warning, "Demo 4 starts disarmed until you arm it." in words.warning)
        assertEquals("Disarm Live USD and switch", words.action)
        assertTrue(words.loud)
        // Nothing armed anywhere: plain words, not a warning.
        val quiet = SeveralAccounts.switchWords(live, extra, listOf(running(live, onScreen = true)), emptySet())
        assertTrue(quiet.warning, quiet.warning.startsWith("This leaves Live USD, which is not kept running."))
        assertFalse(quiet.loud)
        // Left connected but not armed, while another is armed: still loud, because something trades.
        val background = SeveralAccounts.switchWords(prop, extra, listOf(running(prop, onScreen = true), running(demo, armed = true)), setOf(prop.id, demo.id))
        assertTrue(background.warning, "Prop 1 stays connected in the background, not armed. Also armed: Demo GBP." in background.warning)
        assertTrue(background.loud)
    }

    @Test
    fun switchingToADeskStopsEveryAccountOnThisPhoneAndNamesTheArmedOnes() {
        val engines = listOf(running(live, armed = true, onScreen = true), running(demo, armed = true), running(prop))
        val words = SeveralAccounts.switchWords(live, desk, engines, setOf(live.id, demo.id, prop.id))
        assertTrue(words.warning, "stops every account running on this phone and disarms Live USD, Demo GBP" in words.warning)
        assertEquals("Disarm Live USD, Demo GBP and switch", words.action)
        assertTrue(words.loud)
        assertFalse(SeveralAccounts.switchWords(live, desk, listOf(running(live, onScreen = true)), emptySet()).loud)
    }

    @Test
    fun afterASwitchTheAccountsStillArmedAreNamed() {
        val engines = listOf(running(live, armed = true), running(demo, armed = true), running(prop, onScreen = true))
        val keep = setOf(live.id, demo.id)
        assertEquals("Now showing Prop 1. It is not armed until you arm it. Still armed: Live USD, Demo GBP.", SeveralAccounts.switchedWords(prop, engines, all, keep))
        assertEquals("Now showing Live USD, which is armed. Still armed: Demo GBP.", SeveralAccounts.switchedWords(live, engines, all, keep))
        assertEquals("Now showing Prop 1. It is not armed until you arm it.", SeveralAccounts.switchedWords(prop, listOf(running(prop)), all, keep))
        // Live had no Keep running: the switch stopped and disarmed it, so it is not named as still armed.
        assertEquals("Now showing Prop 1. It is not armed until you arm it. Still armed: Demo GBP.", SeveralAccounts.switchedWords(prop, engines, all, setOf(demo.id)))
    }

    @Test
    fun theAccountOnScreenReadsArmedFromItsLiveSession() {
        val engines = listOf(running(live, onScreen = true), running(demo, armed = true))
        assertEquals(listOf(live.name, demo.name), SeveralAccounts.armed(SeveralAccounts.withScreen(engines, live.storageKey, true, live.mtLogin)).map { it.name })
        assertEquals(engines, SeveralAccounts.withScreen(engines, live.storageKey, null, live.mtLogin))
        // A session still on the account being left says nothing about the account now on screen.
        assertEquals(engines, SeveralAccounts.withScreen(engines, live.storageKey, true, demo.mtLogin))
        assertEquals(engines, SeveralAccounts.withScreen(engines, live.storageKey, true, 0))
        val armedDemo = listOf(running(live), running(demo, armed = true, onScreen = true))
        assertEquals("an armed account is not shown disarmed by another account's session", armedDemo, SeveralAccounts.withScreen(armedDemo, demo.storageKey, false, live.mtLogin))
        assertEquals("on screen · not armed", SeveralAccounts.pickerWords(engines, live))
        assertEquals("running · armed", SeveralAccounts.pickerWords(engines, demo))
        assertNull(SeveralAccounts.pickerWords(engines, prop))
    }

    @Test
    fun theNotificationHasALineForEveryAccountArmedOnesFirst() {
        val engines = listOf(
            running(prop).copy(money = "$5,000.00"),
            running(live, armed = true).copy(money = "$1,204.50 (+$12.30)", positions = 2),
            running(demo, armed = true).copy(money = "£980.00", positions = 1),
        )
        assertEquals(
            listOf("Live USD · armed · $1,204.50 (+$12.30) · 2 positions", "Demo GBP · armed · £980.00 · 1 position", "Prop 1 · not armed · $5,000.00"),
            SeveralAccounts.notificationLines(engines),
        )
        assertEquals("2 accounts armed: Live USD, Demo GBP", SeveralAccounts.notificationTitle(engines))
        assertEquals("Armed: Demo GBP", SeveralAccounts.notificationTitle(listOf(running(live), running(demo, armed = true))))
        assertEquals("2 accounts connected · none armed", SeveralAccounts.notificationTitle(listOf(running(live), running(demo))))
        assertEquals("Live USD · not armed", SeveralAccounts.notificationTitle(listOf(running(live))))
    }

    @Test
    fun oneAccountsNumbersNeverAppearUnderAnotherLogin() {
        val wrong = running(live, armed = true).copy(wrongAccount = true, money = "$99,999.00", positions = 4)
        val line = SeveralAccounts.line(wrong)
        assertEquals("Live USD · ARMED on another login. Disarm it", line)
        assertFalse(line, "99,999" in line)
        assertEquals("Live USD · not on this account. Log in again", SeveralAccounts.line(wrong.copy(armed = false)))
        // An armed engine on the wrong login is still counted as armed: Disarm all must reach it.
        assertEquals(listOf(wrong), SeveralAccounts.armed(listOf(wrong, running(demo))))
    }

    @Test
    fun anEngineThatStopsAnsweringStillReadsAsArmed() {
        val silent = running(live, armed = true, connected = false).copy(money = "$1.00")
        assertEquals("Live USD · armed · not answering", SeveralAccounts.line(silent))
        assertEquals("Demo GBP · connecting…", SeveralAccounts.line(running(demo, connected = false)))
        assertEquals("Demo GBP · not connected", SeveralAccounts.line(running(demo, connected = false).copy(error = "ledger: disk full")))
        assertEquals("Demo GBP · armed · broker link down", SeveralAccounts.line(running(demo, armed = true).copy(brokerUp = false)))
        val refused = running(demo).copy(
            brokerUp = false,
            error = "transport unavailable: login refused; check the account number, password and server (authentication rejected with status 1001)",
        )
        assertEquals("Demo GBP · not armed · broker login refused", SeveralAccounts.line(refused))
        assertEquals(
            "Demo GBP · not armed · broker link down",
            SeveralAccounts.line(running(demo).copy(brokerUp = false, error = "transport unavailable: cannot reach the broker")),
        )
        val switched = SeveralAccounts.switchWords(
            leaving = live,
            to = demo,
            running = listOf(running(live, armed = true, onScreen = true), refused),
            keepRunning = setOf(live.id, demo.id),
        )
        assertTrue(switched.warning, "Demo GBP could not log in to the broker: login refused" in switched.warning)
        assertFalse(switched.warning, "Demo GBP is connected" in switched.warning)
    }

    @Test
    fun disarmAllAndTheSettingSayWhichAccountsAreDisarmed() {
        val engines = listOf(running(live, armed = true), running(demo, armed = true), running(prop))
        assertTrue(SeveralAccounts.disarmAllWords(engines).startsWith("Disarmed Live USD, Demo GBP."))
        assertEquals("No account is armed.", SeveralAccounts.disarmAllWords(listOf(running(prop))))
        assertTrue("Live USD, Demo GBP will be disarmed" in SeveralAccounts.settingChangeWords(turningOn = false, running = engines))
        assertFalse("disarmed;" in SeveralAccounts.settingChangeWords(turningOn = true, running = listOf(running(prop))))
    }

    @Test
    fun aChannelMessageReachesEveryEngineButTheOneOnScreenOnceAndInOrder() {
        val boxes = listOf("live", "demo", "prop").associateWith { kotlinx.coroutines.channels.Channel<EngineService.Companion.BackgroundMessage>(8) }
        try {
            EngineService.inboxes.putAll(boxes)
            val messages = (1..2).map { n -> kotlinx.serialization.json.JsonObject(mapOf("message_id" to kotlinx.serialization.json.JsonPrimitive(n))) }
            messages.forEach { EngineService.toBackgroundEngines("live", it) }
            fun read(k: String) = generateSequence { boxes.getValue(k).tryReceive().getOrNull()?.message }.toList()
            assertEquals(emptyList<Any>(), read("live"))
            assertEquals(messages, read("demo"))
            assertEquals(messages, read("prop"))
        } finally {
            EngineService.inboxes.clear()
        }
    }
}
