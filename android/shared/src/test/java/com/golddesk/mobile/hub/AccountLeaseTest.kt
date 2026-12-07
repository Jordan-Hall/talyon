package com.golddesk.mobile.hub

import com.golddesk.mobile.hub.AccountLease.Account
import com.golddesk.mobile.hub.AccountLease.Answer
import com.golddesk.mobile.hub.AccountLease.ArmDecision
import com.golddesk.mobile.hub.AccountLease.RenewDecision
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AccountLeaseTest {
    private val demo = Account(10000001, "Demo-Server")

    /** A hub that answers what the test says and records what it was asked. */
    private class FakeHub(var answer: Answer = Answer.Granted) : AccountLease.Hub {
        val calls = mutableListOf<String>()
        override suspend fun take(account: Account): Answer { calls += "take ${account.login}"; return answer }
        override suspend fun read(account: Account): Answer { calls += "read ${account.login}"; return answer }
        override suspend fun release(account: Account) { calls += "release ${account.login}" }
    }

    private class FakeEngine(var on: Account? = Account(0, "")) : AccountLease.Engine {
        var reads = 0
        var disarms = 0
        var disarmFails = false
        override suspend fun armedOn(): Account? { reads++; return on }
        override suspend fun disarm() {
            if (disarmFails) throw java.io.IOException("engine busy")
            disarms++
            on = Account(0, "")
        }
    }

    private class Told { val said = mutableListOf<Pair<String, String>>() }

    private fun keeper(hub: FakeHub, engine: FakeEngine, told: Told = Told()) =
        AccountLeaseKeeper(hub, engine) { title, text -> told.said += title to text }

    // ---- the rules ----------------------------------------------------------

    @Test
    fun anotherDeviceHoldingItStopsTheArmAndSaysWhere() {
        assertEquals(ArmDecision.Refuse("Armed on Pixel 7. Disarm it there first."), AccountLease.beforeArm(Answer.HeldElsewhere("Pixel 7")))
        assertEquals(ArmDecision.Refuse("Armed on another device. Disarm it there first."), AccountLease.beforeArm(Answer.HeldElsewhere(" ")))
    }

    @Test
    fun aHubThatCannotBeAskedWarnsAndAllows() {
        assertEquals(ArmDecision.Arm("Could not check whether another device is trading this account."), AccountLease.beforeArm(Answer.Unknown))
        assertEquals(
            "Could not check whether another device is trading this account. Armed. The desk now trades this account on its own.",
            AccountLease.armedWords(AccountLease.COULD_NOT_CHECK),
        )
    }

    @Test
    fun aGrantedLeaseAFreeAccountAndNoHubArmWithNoWarning() {
        for (a in listOf(Answer.Granted, Answer.Free, Answer.NoHub)) assertEquals(ArmDecision.Arm(null), AccountLease.beforeArm(a))
        assertEquals("Armed. The desk now trades this account on its own.", AccountLease.armedWords(null))
    }

    @Test
    fun onlyAnotherDeviceTakingTheLeaseDisarmsARenew() {
        val lost = AccountLease.onRenew(Answer.HeldElsewhere("Galaxy S24")) as RenewDecision.Disarm
        assertEquals("Account disarmed", lost.title)
        assertTrue(lost.message, lost.message.startsWith("This account is now armed on Galaxy S24"))
        for (a in listOf(Answer.Granted, Answer.Unknown, Answer.NoHub, Answer.Free)) assertEquals(RenewDecision.Keep, AccountLease.onRenew(a))
    }

    @Test
    fun theHubsAnswersAreRead() {
        assertEquals(Answer.Granted, AccountLease.taken("""{"granted":true,"lease":{"device_name":"Pixel 7","mine":true},"ttl_ms":180000}"""))
        assertEquals(Answer.HeldElsewhere("Pixel 7"), AccountLease.taken("""{"granted":false,"lease":{"device_name":"Pixel 7","mine":false}}"""))
        assertEquals(Answer.HeldElsewhere(""), AccountLease.taken("""{"granted":false}"""))
        // Anything else is not a refusal: it never stops a phone.
        assertEquals(Answer.Unknown, AccountLease.taken("""{"ok":true}"""))
        assertEquals(Answer.Unknown, AccountLease.taken("<html>502</html>"))
        assertEquals(Answer.Free, AccountLease.held("""{"lease":null,"now_ms":1}"""))
        assertEquals(Answer.Granted, AccountLease.held("""{"lease":{"device_name":"Pixel 7","mine":true}}"""))
        assertEquals(Answer.HeldElsewhere("the web app"), AccountLease.held("""{"lease":{"device_name":"the web app","mine":false}}"""))
        assertEquals(Answer.Unknown, AccountLease.held("{}"))
    }

    @Test
    fun theBodyCarriesTheLoginAndServerAndNeverAPassword() {
        val b = AccountLease.body(Account(10000001, " Demo-Server "), "phone-1a2b3c4d", "Pixel 7")
        assertEquals("""{"login":10000001,"server":"Demo-Server","device_id":"phone-1a2b3c4d","device_name":"Pixel 7"}""", b.toString())
        assertEquals(setOf("login", "server", "device_id"), AccountLease.body(demo, "phone-1a2b3c4d").keys)
    }

    @Test
    fun anArmedEngineWithNoAccountYetIsNotReadAsDisarmed() {
        assertEquals(demo, AccountLease.armedOn(true, 10000001, "Demo-Server"))
        assertNull(AccountLease.armedOn(true, 0, ""))
        assertNull(AccountLease.armedOn(true, 10000001, " "))
        assertFalse(AccountLease.armedOn(false, 10000001, "Demo-Server")!!.known)
        assertTrue(demo.same(Account(10000001, "demo-server ")))
        assertFalse(demo.same(Account(26162957, "Demo-Server")))
        assertEquals("Pixel 7", AccountLease.deviceName(" Pixel 7 "))
        assertEquals("an Android phone", AccountLease.deviceName(null))
    }

    // ---- the Arm button ------------------------------------------------------

    @Test
    fun thisPhonesEngineTakesTheLeaseAndADeskElsewhereOnlyReadsIt() = runBlocking {
        val hub = FakeHub(Answer.Granted)
        assertEquals(ArmDecision.Arm(null), AccountLease.checkBeforeArm(hub, demo, ownEngine = true))
        assertEquals(listOf("take 10000001"), hub.calls)
        val watching = FakeHub(Answer.HeldElsewhere("Pixel 7"))
        assertEquals(ArmDecision.Refuse("Armed on Pixel 7. Disarm it there first."), AccountLease.checkBeforeArm(watching, demo, ownEngine = false))
        assertEquals(listOf("read 10000001"), watching.calls)
        // The broker has not said which account this is: nothing to ask about.
        val early = FakeHub(Answer.HeldElsewhere("Pixel 7"))
        assertEquals(ArmDecision.Arm(null), AccountLease.checkBeforeArm(early, Account(0, ""), ownEngine = true))
        assertTrue(early.calls.isEmpty())
    }

    @Test
    fun aDisarmAskedOfTheLastArmingIsNotAskedOfTheNext() = runBlocking {
        val hub = FakeHub(Answer.DisarmAsked)
        assertEquals(ArmDecision.Arm(null), AccountLease.checkBeforeArm(hub, demo, ownEngine = true))
        assertEquals(listOf("take 10000001", "release 10000001", "take 10000001"), hub.calls)
    }

    @Test
    fun aDisarmFromAnotherAppIsDoneThenTheLeaseGivenUp() = runBlocking {
        assertEquals(Answer.DisarmAsked, AccountLease.taken("""{"granted":true,"disarm":true}"""))
        assertEquals(Answer.Granted, AccountLease.taken("""{"granted":true,"disarm":false}"""))
        val hub = FakeHub()
        val engine = FakeEngine(demo)
        val told = Told()
        val k = keeper(hub, engine, told)
        k.follow()
        hub.answer = Answer.DisarmAsked
        engine.disarmFails = true
        assertTrue(runCatching { k.renew() }.isFailure)
        // Not disarmed: the other app must keep seeing it armed.
        assertEquals(demo, k.holding)
        assertTrue(told.said.isEmpty())
        engine.disarmFails = false
        k.renew()
        assertEquals(1, engine.disarms)
        assertNull(k.holding)
        assertEquals("release 10000001", hub.calls.last())
        assertEquals(1, told.said.size)
    }

    @Test
    fun whatTradesForMeIsRead() {
        val list = AccountLease.armedList("""{"leases":[{"login":10000001,"server":"demo-server","device_name":"Pixel 7","mine":false,"disarming":true}],"now_ms":1}""")!!
        assertEquals(listOf(AccountLease.Armed(Account(10000001, "demo-server"), "Pixel 7", mine = false, disarming = true)), list)
        assertEquals("Pixel 7", list[0].where)
        assertNull(AccountLease.armedList("<html>"))
    }

    // ---- the keeper ----------------------------------------------------------

    @Test
    fun theHeartbeatNeverTouchesTheEngine() = runBlocking {
        val hub = FakeHub()
        val engine = FakeEngine(demo)
        val k = keeper(hub, engine)
        k.follow()
        assertEquals(demo, k.holding)
        val reads = engine.reads
        repeat(3) { k.renew() }
        assertEquals(reads, engine.reads)
        assertEquals(listOf("take 10000001", "take 10000001", "take 10000001", "take 10000001"), hub.calls)
    }

    @Test
    fun nothingIsRenewedWhileDisarmed() = runBlocking {
        val hub = FakeHub()
        val k = keeper(hub, FakeEngine())
        k.follow()
        k.renew()
        assertTrue(hub.calls.isEmpty())
        assertNull(k.holding)
    }

    @Test
    fun disarmingGivesTheLeaseUp() = runBlocking {
        val hub = FakeHub()
        val engine = FakeEngine(demo)
        val k = keeper(hub, engine)
        k.follow()
        engine.on = Account(0, "")
        k.follow()
        assertEquals(listOf("take 10000001", "release 10000001"), hub.calls)
        assertNull(k.holding)
        k.follow()
        assertEquals(2, hub.calls.size)
    }

    @Test
    fun anEngineThatDoesNotAnswerChangesNothing() = runBlocking {
        val hub = FakeHub()
        val engine = FakeEngine(demo)
        val k = keeper(hub, engine)
        k.follow()
        engine.on = null
        k.follow()
        assertEquals(demo, k.holding)
        assertEquals(listOf("take 10000001"), hub.calls)
    }

    @Test
    fun aRenewRefusedBecauseAnotherDeviceTookItDisarmsAndTellsTheUser() = runBlocking {
        val hub = FakeHub()
        val engine = FakeEngine(demo)
        val told = Told()
        val k = keeper(hub, engine, told)
        k.follow()
        hub.answer = Answer.HeldElsewhere("Galaxy S24")
        k.renew()
        assertEquals(1, engine.disarms)
        assertNull(k.holding)
        assertEquals(1, told.said.size)
        assertEquals("Account disarmed", told.said[0].first)
        assertTrue(told.said[0].second.contains("Galaxy S24"))
        // The other device's lease is left alone, and nothing more is asked.
        k.follow()
        k.renew()
        assertEquals(listOf("take 10000001", "take 10000001"), hub.calls)
    }

    @Test
    fun renewsThatMerelyFailKeepTradingAndKeepTrying() = runBlocking {
        val hub = FakeHub()
        val engine = FakeEngine(demo)
        val told = Told()
        val k = keeper(hub, engine, told)
        k.follow()
        hub.answer = Answer.Unknown
        repeat(5) { k.renew() }
        assertEquals(0, engine.disarms)
        assertEquals(demo, k.holding)
        assertTrue(told.said.isEmpty())
        assertEquals(6, hub.calls.size)
        // The hub is back and nobody took it: still this phone's.
        hub.answer = Answer.Granted
        k.renew()
        assertEquals(0, engine.disarms)
    }

    @Test
    fun armedWithTheHubOutOfReachItKeepsAskingAndYieldsIfAnotherDeviceGotThere() = runBlocking {
        val hub = FakeHub(Answer.Unknown)
        val engine = FakeEngine(demo)
        val told = Told()
        val k = keeper(hub, engine, told)
        k.follow()
        assertEquals(demo, k.holding)
        assertEquals(0, engine.disarms)
        hub.answer = Answer.HeldElsewhere("Pixel 7")
        k.renew()
        assertEquals(1, engine.disarms)
        assertEquals(1, told.said.size)
    }

    @Test
    fun armedAgainAfterARestartWhileAnotherDeviceHoldsItDisarms() = runBlocking {
        val hub = FakeHub(Answer.HeldElsewhere("Pixel 7"))
        val engine = FakeEngine(demo)
        val told = Told()
        val k = keeper(hub, engine, told)
        k.follow()
        assertEquals(1, engine.disarms)
        assertNull(k.holding)
        assertEquals(listOf("take 10000001"), hub.calls)
    }

    @Test
    fun aDisarmThatFailsIsTriedAgainAndToldOnce() = runBlocking {
        val hub = FakeHub()
        val engine = FakeEngine(demo)
        val told = Told()
        val k = keeper(hub, engine, told)
        k.follow()
        hub.answer = Answer.HeldElsewhere("Pixel 7")
        engine.disarmFails = true
        assertTrue(runCatching { k.renew() }.isFailure)
        assertTrue(told.said.isEmpty())
        engine.disarmFails = false
        k.follow()
        assertEquals(1, engine.disarms)
        assertEquals(1, told.said.size)
    }

    @Test
    fun aSwitchOfAccountFreesTheOldOneAndTakesTheNew() = runBlocking {
        val hub = FakeHub()
        val engine = FakeEngine(demo)
        val k = keeper(hub, engine)
        k.follow()
        engine.on = Account(10000003, "Live-Server")
        k.follow()
        assertEquals(listOf("take 10000001", "release 10000001", "take 10000003"), hub.calls)
        assertEquals(Account(10000003, "Live-Server"), k.holding)
    }

    @Test
    fun stoppingTheEngineGivesTheLeaseUp() = runBlocking {
        val hub = FakeHub()
        val k = keeper(hub, FakeEngine(demo))
        k.follow()
        k.giveUp()
        k.giveUp()
        assertEquals(listOf("take 10000001", "release 10000001"), hub.calls)
    }
}
