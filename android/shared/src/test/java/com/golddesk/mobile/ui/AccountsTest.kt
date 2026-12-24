package com.golddesk.mobile.ui

import android.content.SharedPreferences
import com.golddesk.mobile.data.TradingAccount
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AccountsTest {
    /** Just enough of the phone's settings store for the paper accounts. */
    private class Memory : SharedPreferences {
        val held = HashMap<String, Any?>()
        override fun getAll(): MutableMap<String, *> = held
        override fun getString(k: String?, d: String?) = held[k] as String? ?: d
        override fun getStringSet(k: String?, d: MutableSet<String>?) = d
        override fun getInt(k: String?, d: Int) = held[k] as Int? ?: d
        override fun getLong(k: String?, d: Long) = held[k] as Long? ?: d
        override fun getFloat(k: String?, d: Float) = d
        override fun getBoolean(k: String?, d: Boolean) = held[k] as Boolean? ?: d
        override fun contains(k: String?) = k in held
        override fun registerOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener?) {}
        override fun unregisterOnSharedPreferenceChangeListener(l: SharedPreferences.OnSharedPreferenceChangeListener?) {}
        override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
            override fun putString(k: String, v: String?) = also { held[k] = v }
            override fun putStringSet(k: String, v: MutableSet<String>?) = this
            override fun putInt(k: String, v: Int) = also { held[k] = v }
            override fun putLong(k: String, v: Long) = also { held[k] = v }
            override fun putFloat(k: String, v: Float) = this
            override fun putBoolean(k: String, v: Boolean) = also { held[k] = v }
            override fun remove(k: String) = also { held.remove(k) }
            override fun clear() = also { held.clear() }
            override fun commit() = true
            override fun apply() {}
        }
    }

    private val gold = listOf(PaperSymbolUi("XAUUSD", 4000.0, 4000.2, 100.0, System.currentTimeMillis()))

    @Test
    fun theChipSaysTheStateInWordsAndShape() {
        assertEquals("● Armed", AccountWords.chip("Demo", true, connected = true, armed = true).state)
        assertEquals("○ Disarmed", AccountWords.chip("Demo", true, connected = true, armed = false).state)
        // A lost connection is never shown as armed, whatever was last heard.
        assertEquals("◆ Not connected", AccountWords.chip("Demo", true, connected = false, armed = true).state)
        assertEquals(
            "◆ Login failed",
            AccountWords.chip("Demo", true, connected = true, armed = false, brokerError = "transport unavailable: login refused (status 1001)").state,
        )
        assertEquals(
            "◆ Broker down",
            AccountWords.chip("Demo", true, connected = true, armed = false, brokerError = "cannot reach the broker").state,
        )
        assertEquals(
            "● Armed",
            AccountWords.chip("Demo", true, connected = true, armed = true, brokerError = "cannot reach the broker").state,
        )
        assertEquals("No account", AccountWords.chip(null, false, connected = false, armed = false).name)
        assertTrue(AccountWords.chip("Demo", true, connected = true, armed = true).spoken.contains("armed"))
        // On the Paper desk it names the paper account and never says armed.
        val paper = AccountWords.chip("Live", true, connected = true, armed = true, paper = "Paper 10k")
        assertEquals("Paper 10k", paper.name); assertFalse(paper.spoken.contains("armed"))
    }

    @Test
    fun anAccountIsRealMoneyUnlessSomethingSaysOtherwise() {
        fun account(server: String) = TradingAccount("a", "A", mtLogin = 1, mtServer = server)
        assertEquals("Demo", AccountWords.kind(account("Broker-Demo")))
        assertEquals("Real money", AccountWords.kind(account("Broker-Live 3")))
        assertEquals("Real money", AccountWords.kind(account("")))
        // The broker's own answer beats the server's name, and silence is real money.
        assertEquals("Real money", AccountWords.kind(account("Broker-Demo"), "real", answered = true))
        assertEquals("Demo", AccountWords.kind(account("Broker-Live"), "demo", answered = true))
        assertEquals("Real money", AccountWords.kind(account("Broker-Demo"), null, answered = true))
    }

    @Test
    fun armingIsRefusedWhileTheEngineIsOnAnotherAccount() {
        assertTrue(ArmWords.wrongAccount(chosen = 5, engine = 6))
        assertFalse(ArmWords.wrongAccount(chosen = 5, engine = 5))
        assertFalse(ArmWords.wrongAccount(chosen = 5, engine = 0))
        assertFalse(ArmWords.wrongAccount(chosen = 0, engine = 6))
    }

    @Test
    fun aPaperFormSaysWhatIsWrong() {
        assertNull(PaperForm().problem())
        assertNull(PaperForm(balance = "100,000").problem())
        assertEquals("Give it a name.", PaperForm(name = " ").problem())
        for (b in listOf("", "99", "10000001", "abc", "NaN")) assertNotNull(b, PaperForm(balance = b).problem())
        for (l in listOf("0", "2001", "1.5", "")) assertNotNull(l, PaperForm(leverage = l).problem())
        for (d in listOf("-1", "51", "x")) assertNotNull(d, PaperForm(daily = d).problem())
        assertNotNull(PaperForm(total = "91").problem())
        // Limits are the trader's choice: empty is none.
        assertEquals(0.0, PaperForm(daily = "", total = " ").totalValue, 0.0)
    }

    @Test
    fun noLimitIsAddedUnlessItIsAskedFor() {
        val first = AnonymousPaperStore(Memory()).list(gold).single()
        assertEquals(listOf(0.0, 0.0, 0.0), listOf(first.dailyDdLimitPct, first.maxDdLimitPct, first.profitTargetPct))
        assertEquals("0.0%, no limit", PaperWords.used(first.dailyDdPct, first.dailyDdLimitPct))
        assertEquals("None", PaperWords.target(first))
        val prop = PaperForm().preset(PaperForm.PRESETS[1])
        assertEquals(listOf(100_000.0, 5.0, 10.0, 10.0), listOf(prop.balanceValue, prop.dailyValue, prop.totalValue, prop.targetValue))
        assertNull(prop.problem())
    }

    @Test
    fun aPaperAccountIsMadeChangedResetAndRemoved() {
        val memory = Memory(); val store = AnonymousPaperStore(memory)
        val made = store.create(PaperForm(name = "Prop", balance = "50000", currency = "GBP", leverage = "30", daily = "4"), gold).last()
        assertEquals("GBP", made.currency); assertEquals(30, made.leverage); assertEquals(50_000.0, made.equity, 0.0); assertEquals(4.0, made.dailyDdLimitPct, 0.0)
        // Kept across a restart.
        assertEquals(2, AnonymousPaperStore(memory).list(gold).size)
        assertEquals(PaperForm(made.id, "Prop", "50000", "GBP", "30", "4", "", ""), PaperForm.of(made))
        val left = store.remove(made.id, gold)
        assertEquals(listOf(1L), left.map { it.id })
        // The last one stays.
        assertTrue(runCatching { store.remove(1L, gold) }.isFailure)
        assertEquals(1, store.list(gold).size)
    }

    @Test
    fun onlyANewBalanceOrCurrencyStartsTheAccountAgain() {
        val store = AnonymousPaperStore(Memory())
        store.placeOrder(1L, "XAUUSD", "buy", 0.5, 3990.0, 4020.0, gold)
        val open = store.list(gold).single()
        assertEquals(1, open.positions.size)
        val renamed = PaperForm.of(open).copy(name = "Mine", leverage = "200", total = "8")
        assertFalse(renamed.restarts(open))
        val after = store.edit(1L, renamed, gold).single()
        assertEquals("Mine", after.name); assertEquals(200, after.leverage); assertEquals(8.0, after.maxDdLimitPct, 0.0)
        assertEquals("its trade is left alone", 1, after.positions.size)
        val bigger = PaperForm.of(after).copy(balance = "20000")
        assertTrue(bigger.restarts(after))
        val again = store.edit(1L, bigger, gold).single()
        assertEquals(20_000.0, again.balance, 0.0); assertTrue(again.positions.isEmpty()); assertEquals("active", again.status)
    }

    @Test
    fun aPaperTradeNeedsNoStopOrTarget() {
        val plain = PaperLogic.order(true, 4000.0, "", "", null, "0.29")
        assertEquals(PaperLogic.Order(0.0, 0.0, 0.29, 0.0), plain)
        assertEquals(PaperLogic.Order(4008.0, 3984.0, 0.0, 0.5), PaperLogic.order(false, 4000.0, "8", "16", 0.5, ""))
        // Only sizing by risk needs a stop; what is half typed is never read as none.
        for (bad in listOf<() -> Any>({ PaperLogic.order(true, 4000.0, "", "", 0.5, "") }, { PaperLogic.order(true, 4000.0, "x", "", null, "0.1") },
            { PaperLogic.order(true, 4000.0, "", "", null, "") }, { PaperLogic.order(true, 4000.0, "5000", "", null, "0.1") })) assertTrue(runCatching(bad).isFailure)

        val store = AnonymousPaperStore(Memory())
        val open = store.placeOrder(1L, "XAUUSD", "buy", plain.riskPct, plain.sl, plain.tp, gold, plain.volume).single().positions.single()
        assertEquals(0.29, open.volume, 1e-9); assertEquals("None", PaperLogic.level(open.sl))
        val closed = store.closePosition(1L, open.id, 100.0, "Closed", gold).single()
        assertTrue(closed.positions.isEmpty())
        assertEquals("no stop, so no risk to count in", 0.0, PaperLogic.rMultiple(true, 4000.0, 4010.0, 0.0), 0.0)
        assertEquals(2.0, PaperLogic.rMultiple(true, 4000.0, 4010.0, 3995.0), 0.0)
    }

    @Test
    fun thereAreTenAtMost() {
        val store = AnonymousPaperStore(Memory())
        repeat(PaperForm.MOST - 1) { store.create(PaperForm(name = "P$it"), gold) }
        assertEquals(PaperForm.FULL, runCatching { store.create(PaperForm(), gold) }.exceptionOrNull()?.message)
    }

    @Test
    fun aLimitThatIsHitIsSaidInWords() {
        val a = PaperForm.fresh(1L, PaperForm())
        assertTrue(PaperWords.status(a.copy(status = "breached")).startsWith("▲ Limit hit"))
        assertTrue(PaperWords.status(a.copy(status = "passed")).startsWith("✓ Passed"))
        assertEquals("1.2% of 5%", PaperWords.used(1.2, 5.0))
        assertEquals("▼ −0.50%", PaperWords.change(-0.5))
        assertEquals("▲ +2.00%", PaperWords.change(2.0))
    }
}
