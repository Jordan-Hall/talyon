package com.golddesk.mobile.hub

import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** The brand's per-channel trailing switch: who may set it, and what the hub is sent. */
class ChannelTrailingHubTest {
    private val server = MockWebServer()

    @Before fun up() = server.start()
    @After fun down() = server.shutdown()

    private fun json(body: String, code: Int = 200) = MockResponse().setResponseCode(code).setHeader("content-type", "application/json").setBody(body)

    private fun signedIn(): HubClient {
        val base = server.url("/").toString()
        val refresher = HubClient(base)
        val auth = HubAuth(MemoryTokenStore(), { refresher.refresh(it) })
        auth.accept(tokens("a1"), "tmt")
        return HubClient(base, auth)
    }

    @Test fun theSwitchIsAPutOfOneBoolean() = runBlocking {
        val client = signedIn()
        server.enqueue(json("""{"channel_id": -1001, "trailing_allowed": false}"""))
        client.setChannelTrailing(-1001, false)
        val put = server.takeRequest()
        assertEquals("PUT", put.method)
        assertEquals("/v1/admin/channels/-1001/trailing", put.path)
        assertEquals("Bearer a1", put.getHeader("Authorization"))
        val body = HubJson.parseToJsonElement(put.body.readUtf8()).jsonObject
        assertEquals(setOf("trailing_allowed"), body.keys)
        assertEquals("false", body["trailing_allowed"]!!.jsonPrimitive.content)
    }

    @Test fun theAdminListingCarriesThePolicyAndDefaultsToAllowed() = runBlocking {
        val client = signedIn()
        server.enqueue(json("""{"channels": [{"channel_id": -1, "name": "A"}, {"channel_id": -2, "name": "B", "trailing_allowed": false}]}"""))
        val offers = client.adminChannels()
        assertTrue(offers[0].trailingAllowed)
        assertFalse(offers[1].trailingAllowed)
    }

    @Test fun onlyTheCapabilityShowsTheSwitch() {
        assertTrue(AdminPowers(setOf("channels.grant", "channels.trailing")).channelTrailing)
        assertFalse(AdminPowers(setOf("channels.grant")).channelTrailing)
    }
}
