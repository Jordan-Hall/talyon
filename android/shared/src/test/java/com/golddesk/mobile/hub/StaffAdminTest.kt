package com.golddesk.mobile.hub

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class StaffAdminTest {
    @Test
    fun serviceHealthReadsOnlyTheWindowAskedFor() {
        val raw = """{"status":{"services":[{"service":"desk","up":true,"detail":"ok","seen_ms":1000,"down_since_ms":null},
            {"service":"watcher","up":false,"detail":"no check-in","seen_ms":null,"down_since_ms":900}]},
            "speed":{"hours":24,"summaries":[{"kind":"signal","who":"all","count":3,"p50_ms":120,"p95_ms":300,"max_ms":400}]}}"""
        val report = Operations.parse(raw, 24)
        assertEquals("▲ 1 of 2 services are down", report.headline())
        assertEquals(120.0, report.summaries.single().medianMs, 0.0)
        assertThrows(StaffProblem::class.java) { Operations.parse(raw, 6) }
        assertThrows(StaffProblem::class.java) { Operations.parse(raw.replace("\"watcher\"", "\"desk\""), 24) }
        assertEquals("7 days", Operations.windowWords(168))
    }

    @Test
    fun aBrokerProfileFileSendsOnlyTheServersConnectionDetails() {
        val bundle = """{"address":"a.broker.example:443,b.broker.example:443","broker":"Vantage","profile":{"client_build":6182,"server_build":5830,"environment":"env",
            "account":{"login":42,"server":"Broker-Live","mode":"real"}}}"""
        val import = BrokerProfiles.read(bundle.toByteArray())
        assertEquals("Broker-Live", import.server)
        val sent = HubJson.parseToJsonElement(import.payload()).jsonObject
        assertEquals(setOf("server", "broker", "address", "client_build", "server_build", "environment"), sent.keys)
        assertFalse("no account login goes up", import.payload().contains("42,"))
        assertThrows(StaffProblem::class.java) { BrokerProfiles.read(bundle.replace("6182", "6183").toByteArray()) }
        assertThrows(StaffProblem::class.java) { BrokerProfiles.read(bundle.replace("a.broker.example:443,", "user@x:1,").toByteArray()) }
        val list = BrokerProfiles.list("""{"profiles":[{"server":"Broker-Live","broker":"Vantage","updated_ms":77,"updated_by":1}]}""")
        assertEquals("77", BrokerProfiles.expected(list, "Broker-Live"))
        assertEquals("absent", BrokerProfiles.expected(list, "Other-Demo"))
    }

    @Test
    fun platformBrandsAndChannelsAreReadAndWrittenStrictly() {
        val brands = Platform.brands("""{"tenants":[{"tenant":{"id":"tmt","name":"TMT","accent":"#E8C46A","status":"active","platform":false,"registration":"open"},
            "channels":[{"channel_id":-100,"name":"Gold","label":"VIP","access":"ib","live":true}]}]}""")
        assertEquals(-100L, brands.single().offers.single().channelId)
        assertEquals("an old ib offer reads as grant-only", "grant", brands.single().offers.single().access)
        assertThrows(StaffProblem::class.java) { Platform.newBrandBody("TMT", "Taylor", "#E8C46A") }
        assertThrows(StaffProblem::class.java) { Platform.newBrandBody("acme", "Acme", "gold") }
        assertEquals(setOf("id", "name", "accent"), HubJson.parseToJsonElement(Platform.newBrandBody("acme", " Acme ", "#112233")).jsonObject.keys)
        val offer = HubJson.parseToJsonElement(Platform.offerBody("Gold")).jsonObject
        assertEquals(setOf("access", "label"), offer.keys)
        assertEquals("grant", offer["access"]!!.jsonPrimitive.content)
        assertThrows(StaffProblem::class.java) { Platform.offerBody("x".repeat(81)) }
        assertThrows(StaffProblem::class.java) { Platform.firstUserBody("not an email", "", "owner") }
        val channel = Platform.channels("""{"channels":[{"id":-5,"name":"Delts","default_symbol":"xauusd","enabled":false,"dialect":{"buy_words":["buy"]}}]}""").single()
        val body = HubJson.parseToJsonElement(Platform.channelBody(channel)).jsonObject
        assertEquals("XAUUSD", body["default_symbol"]!!.jsonPrimitive.content)
        assertEquals(setOf("name", "default_symbol", "dialect", "enabled"), body.keys)
        val rows = HubJson.parseToJsonElement(Platform.importRows("""{"signal_channels":[{"id":-7,"name":"A"},{"id":-8,"default_symbol":"btcusd","dialect":{}}]}""")) as JsonArray
        assertEquals(setOf("id", "name", "default_symbol", "dialect"), rows[0].jsonObject.keys)
        assertEquals("XAUUSD", rows[0].jsonObject["default_symbol"]!!.jsonPrimitive.content)
        assertEquals("BTCUSD", rows[1].jsonObject["default_symbol"]!!.jsonPrimitive.content)
        assertThrows(StaffProblem::class.java) { Platform.importRows("""{"signal_channels":[{"id":-7},{"id":-7}]}""") }
    }

    @Test
    fun forumTopicsAreListedAsChannelsUnderTheirGroup() {
        val raw = """{"channels":[
            {"id":-1001112223334,"name":"Gold calls","default_symbol":"XAUUSD","enabled":true,"dialect":{},"parent_id":null,"topic_id":null,"topic":""},
            {"id":-1000191000000001,"name":"ONYX — ALPHA FORUM","default_symbol":"XAUUSD","enabled":false,"dialect":{},"parent_id":-1001000000001,"topic_id":19,"topic":"ONYX"},
            {"id":-1001000000001,"name":"General — ALPHA FORUM","default_symbol":"XAUUSD","enabled":true,"dialect":{},"parent_id":null,"topic_id":null,"topic":""},
            {"id":-1000171000000001,"name":"MAPLE — ALPHA FORUM","default_symbol":"XAUUSD","enabled":false,"dialect":{},"parent_id":-1001000000001,"topic_id":17,"topic":"MAPLE"},
            {"id":-77,"name":"Older hub","default_symbol":"XAUUSD","enabled":false,"dialect":{}}]}"""
        val all = Platform.channels(raw)
        val onyx = all.first { it.topicId == 19L }
        assertTrue(onyx.isTopic)
        assertEquals(-1001000000001L, onyx.parentId)
        assertEquals("ONYX", onyx.topic)
        assertFalse(all.first { it.id == -77L }.isTopic)
        assertEquals(listOf("General — ALPHA FORUM", "MAPLE — ALPHA FORUM", "ONYX — ALPHA FORUM", "Gold calls", "Older hub"), Platform.listed(all).map { it.name })
        assertEquals("Topic in ALPHA FORUM", Platform.topicOf(onyx, all))
        assertEquals("", Platform.topicOf(all.first { it.id == -1001000000001L }, all))
        // A topic whose group is not listed still says it is a topic.
        assertEquals("Forum topic", Platform.topicOf(onyx, all.filter { it.id != -1001000000001L }))
    }
}
