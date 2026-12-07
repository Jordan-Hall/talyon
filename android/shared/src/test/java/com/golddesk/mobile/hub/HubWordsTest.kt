package com.golddesk.mobile.hub

import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.add
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class HubWordsTest {
    private fun signal(name: String) = HubJson.decodeFromString(HubSignal.serializer(), fixture(name))
    private fun caps(name: String) = HubJson.decodeFromString(HubCapabilities.serializer(), fixture(name)).capabilities

    @Test
    fun aCallReadsLikeAWaitingDeskSignal() {
        val s = signal("signal_call.json")
        assertEquals("Buy Gold at 4390.00" to "Stop 4380.00 · TP1 4400.00, TP2 4410.00", HubWords.signal(s))
        assertEquals(true, HubWords.buy(s))
        assertEquals("JT Gold VIP · Cloud feed", HubWords.source(s, "Partner Brand"))
        assertEquals("JT Gold VIP" to "Buy Gold at 4390.00\nStop 4380.00 · TP1 4400.00, TP2 4410.00", HubWords.notification(s))
    }

    @Test
    fun anEditSaysSo() {
        val s = signal("signal_call.json").copy(edited = true)
        assertEquals("Edited: Buy Gold at 4390.00", HubWords.signal(s).first)
    }

    @Test
    fun callsWithoutAStopARangeOrADirectionSayWhatIsMissing() {
        val base = signal("signal_call.json")
        val c = base.call!!
        assertEquals("Stop —", "No stop given · TP1 4400.00, TP2 4410.00", HubWords.signal(base.copy(call = c.copy(stop = null))).second)
        assertEquals("Sell Gold at 4390.00–4385.00", HubWords.signal(base.copy(call = c.copy(side = "sell", entries = listOf(4390.0, 4385.0), entryIsRange = true))).first)
        assertEquals("Buy Gold at 4390.00, 3 entries", HubWords.signal(base.copy(call = c.copy(entries = listOf(4390.0, 4388.0, 4386.0)))).first)
        assertEquals("Buy Bitcoin at market", HubWords.signal(base.copy(call = c.copy(symbol = "BTCUSD", market = true))).first)
        assertEquals("Gold, direction not given", HubWords.signal(base.copy(call = c.copy(side = null))).first)
    }

    @Test
    fun managementNamesEachInstruction() {
        val s = signal("signal_management.json")
        assertEquals("JT Gold VIP changed a trade" to "Stop to 4385.00", HubWords.signal(s))
        fun a(type: String, block: kotlinx.serialization.json.JsonObjectBuilder.() -> Unit = {}) = HubWords.action(buildJsonObject { put("type", type); block() })
        assertEquals("Stop to breakeven", a("breakeven"))
        assertEquals("Close 50%", a("partial_close") { put("fraction", 0.5) })
        assertEquals("Close everything", a("close_all"))
        assertEquals("Stop to TP1", a("stop_to_target") { put("target", 1) })
        assertEquals("Close at 21:05", a("close_at") { put("hour", 21); put("minute", 5) })
        assertEquals("Targets 4400.00, 4410.00", a("set_targets") { putJsonArray("targets") { add(4400.0); add(4410.0) } })
        assertEquals("Cancel unfilled orders", a("cancel_pending"))
        assertEquals("Something new", a("something_new"))
    }

    @Test
    fun aCancelSaysWhatItCancels() {
        val s = signal("signal_management.json").copy(kind = "cancel", actions = emptyList())
        assertEquals("JT Gold VIP cancelled a signal" to "Cancel unfilled orders", HubWords.signal(s))
        // A kind this build does not know yet is still said plainly.
        assertEquals("JT Gold VIP posted a message" to "Move SL to 4385", HubWords.signal(s.copy(kind = "poll")))
        assertEquals("Close 33%", HubWords.action(buildJsonObject { put("type", "partial_close"); put("fraction", 1.0 / 3) }))
    }

    @Test
    fun accountsAreSaidByBrokerAndKind() {
        val listed = HubJson.decodeFromString(
            kotlinx.serialization.builtins.ListSerializer(HubAccount.serializer()),
            HubJson.parseToJsonElement(fixture("accounts.json")).let { (it as kotlinx.serialization.json.JsonObject)["accounts"].toString() },
        )
        assertEquals(listOf(51234567L, 51234999L), listed.map { it.login })
        assertEquals("Vantage · demo", HubWords.accountKind(listed[0]))
        assertEquals("Vantage · real money", HubWords.accountKind(listed[1]))
        // An older hub still sends the removed ib_* fields: they are ignored.
        val old = HubJson.decodeFromString(HubAccount.serializer(), """{"id":1,"login":5,"server":"S","mode":"contest","ib_state":"verified","ib_note":""}""")
        assertEquals("contest", HubWords.accountKind(old))
    }

    @Test
    fun theAdminAreaShowsOnlyWhatTheRoleHolds() {
        assertEquals(emptyList<AdminSection>(), AdminSection.visible(caps("capabilities_customer.json")))
        assertEquals(listOf(AdminSection.Members, AdminSection.Users, AdminSection.Accounts, AdminSection.Channels,
            AdminSection.Profiles), AdminSection.visible(caps("capabilities_staff.json")))
        assertEquals(listOf(AdminSection.Members, AdminSection.Users, AdminSection.Accounts, AdminSection.Channels,
            AdminSection.Audit, AdminSection.Branding, AdminSection.Profiles, AdminSection.TelegramBot),
            AdminSection.visible(caps("capabilities_owner.json")))
        assertEquals(listOf(AdminSection.Health, AdminSection.PlatformBrands, AdminSection.PlatformChannels),
            AdminSection.visible(listOf("channels.manage", "tenants.manage")))
        val staff = AdminPowers(caps("capabilities_staff.json").toSet())
        assertTrue(staff.grantChannels)
        assertFalse("staff cannot change roles", staff.changeRoles)
    }

    @Test
    fun theHubsOtherAnswersParse() {
        val page = HubJson.decodeFromString(HubSignalPage.serializer(), fixture("signals_page.json"))
        assertEquals(listOf(1L, 2L), page.events.map { it.id })
        assertEquals(2L, page.latestId)
        val push = HubJson.decodeFromString(HubPushConfig.serializer(), fixture("push_config.json"))
        assertEquals(87, push.webpush!!.vapidPublicKey.length)
        val brand = HubJson.decodeFromString(HubBrand.serializer(), fixture("tenant.json"))
        assertEquals("Partner Brand", brand.name)
        assertTrue(brand.signUpOpen)
        val t = HubJson.decodeFromString(HubTokens.serializer(), fixture("tokens.json"))
        assertEquals(900L, t.accessExpiresIn)
        val roles = HubJson.decodeFromString(
            kotlinx.serialization.builtins.ListSerializer(HubRole.serializer()),
            (HubJson.parseToJsonElement(fixture("admin_roles_staff.json")) as kotlinx.serialization.json.JsonObject)["roles"].toString(),
        )
        assertTrue(roles.any { it.key == "customer" && it.editableByYou })
        assertFalse(roles.single { it.key == "owner" }.editableByYou)
    }
}
