package com.golddesk.mobile.hub

import kotlinx.coroutines.runBlocking
import okhttp3.mockwebserver.Dispatcher
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.mockwebserver.RecordedRequest
import org.junit.Assert.*
import org.junit.Test

class HubClientSessionTest {
    @Test fun meetupCatalogueAndRosterUseFixedBrandAuthenticatedReadRoutes() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { error("No refresh expected") }, now = { 1000000L }); auth.accept(tokens("original"), "tmt")
        val server = MockWebServer(); server.enqueue(MockResponse().setBody("{\"hubs\":[],\"enabled\":false}")); server.enqueue(MockResponse().setBody("{\"events\":[],\"enabled\":false}")); server.enqueue(MockResponse().setBody("{\"going\":[]}")); server.start()
        try {
            val client = HubClient(server.url("/").toString(), auth)
            val result = HubJson.parseToJsonElement(client.meetupCatalogue(true)).toString(); assertTrue(result.contains("events")); client.meetupRsvps(7)
            for (path in listOf("/v1/admin/hubs", "/v1/admin/events?past=true&limit=200", "/v1/admin/events/7/rsvps")) {
                val request = server.takeRequest(); assertEquals(path, request.path); assertEquals("GET", request.method); assertEquals("Bearer original", request.getHeader("Authorization")); assertNull(request.getHeader("X-Tenant"))
            }
        } finally { server.shutdown() }
    }
    @Test fun meetupWritesRefuseUnknownAuthorityAndUseOnlyReviewedFieldsWithout401Replay() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { error("Meetup writes must not refresh") }, now = { 1000000L }); auth.accept(tokens("original"), "tmt")
        val server = MockWebServer(); repeat(6) { server.enqueue(MockResponse().setResponseCode(401)) }; server.start()
        try {
            val client = HubClient(server.url("/").toString(), auth)
            try { client.changeMeetup("hub", null, "{\"tenant\":\"other\"}"); fail("Authority must refuse") } catch (_: IllegalArgumentException) {}
            try { client.deleteMeetup("../../users", 7); fail("Unknown resource must refuse") } catch (_: IllegalStateException) {}
            assertEquals(0, server.requestCount)
            val hub = """{"name":"London","city":"London","address":"Street","description":"Learning","members_only":true}"""
            val event = """{"title":"Workshop","description":"Risk","location":"Room","hub_id":null,"starts_ms":1800000000000,"ends_ms":1800003600000,"capacity":null,"members_only":false}"""
            for ((kind, payload) in listOf("hub" to hub, "event" to event)) {
                val resource = if (kind == "hub") "hubs" else "events"
                try { client.changeMeetup(kind, null, payload); fail("Expected unauthorized") } catch (failure: HubError) { assertEquals(401, failure.code) }
                val create = server.takeRequest(); assertEquals("POST", create.method); assertEquals("/v1/admin/$resource", create.path); assertEquals(payload, create.body.readUtf8())
                val patch = if (kind == "hub") payload else payload.dropLast(1) + ",\"status\":\"cancelled\"}"
                try { client.changeMeetup(kind, 7, patch); fail("Expected unauthorized") } catch (failure: HubError) { assertEquals(401, failure.code) }
                val update = server.takeRequest(); assertEquals("PATCH", update.method); assertEquals("/v1/admin/$resource/7", update.path); assertEquals(patch, update.body.readUtf8()); assertNull(update.getHeader("X-Tenant"))
                try { client.deleteMeetup(kind, 7); fail("Expected unauthorized") } catch (failure: HubError) { assertEquals(401, failure.code) }
                val delete = server.takeRequest(); assertEquals("DELETE", delete.method); assertEquals("/v1/admin/$resource/7", delete.path)
            }
            assertEquals(6, server.requestCount)
        } finally { server.shutdown() }
    }

    @Test fun liveCallListUsesAuthenticatedBrandAndExplicitPastQuery() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { error("No refresh expected") }, now = { 1000000L }); auth.accept(tokens("original"), "tmt")
        val server = MockWebServer(); server.enqueue(MockResponse().setBody("{\"sessions\":[],\"enabled\":false}")); server.start()
        try {
            HubClient(server.url("/").toString(), auth).liveCalls(true)
            val request = server.takeRequest(); assertEquals("/v1/admin/live-calls?past=true", request.path)
            assertEquals("Bearer original", request.getHeader("Authorization")); assertNull(request.getHeader("X-Tenant"))
        } finally { server.shutdown() }
    }
    @Test fun liveCallCreateAndPatchRefuseAuthorityFieldsAndNeverReplay401() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { error("Live write must not refresh") }, now = { 1000000L }); auth.accept(tokens("original"), "tmt")
        val server = MockWebServer(); server.enqueue(MockResponse().setResponseCode(401)); server.enqueue(MockResponse().setResponseCode(401)); server.start()
        try {
            val client = HubClient(server.url("/").toString(), auth)
            try { client.changeLiveCall(null, "{\"tenant\":\"other\"}"); fail("Authority must refuse") } catch (_: IllegalArgumentException) {}
            assertEquals(0, server.requestCount)
            val payload = """{"title":"Gold","description":"Risk","educator_id":null,"starts_ms":1800000000000,"duration_min":60,"join_url":"","recording_url":"","members_only":true}"""
            try { client.changeLiveCall(null, payload); fail("Expected unauthorized") } catch (failure: HubError) { assertEquals(401, failure.code) }
            val create = server.takeRequest(); assertEquals("POST", create.method); assertEquals("/v1/admin/live-calls", create.path); assertEquals(payload, create.body.readUtf8())
            val patch = payload.dropLast(1) + ",\"status\":\"cancelled\"}"
            try { client.changeLiveCall(7, patch); fail("Expected unauthorized") } catch (failure: HubError) { assertEquals(401, failure.code) }
            val update = server.takeRequest(); assertEquals("PATCH", update.method); assertEquals("/v1/admin/live-calls/7", update.path); assertEquals(patch, update.body.readUtf8()); assertNull(update.getHeader("X-Tenant"))
            assertEquals(2, server.requestCount)
        } finally { server.shutdown() }
    }
    @Test fun liveCallDeletionNeverReplaysUnauthorizedRequest() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { error("Live deletion must not refresh") }, now = { 1000000L }); auth.accept(tokens("original"), "tmt")
        val server = MockWebServer(); server.enqueue(MockResponse().setResponseCode(401)); server.start()
        try {
            try { HubClient(server.url("/").toString(), auth).deleteLiveCall(7); fail("Expected unauthorized") } catch (failure: HubError) { assertEquals(401, failure.code) }
            val request = server.takeRequest(); assertEquals("DELETE", request.method); assertEquals("/v1/admin/live-calls/7", request.path); assertEquals(1, server.requestCount)
        } finally { server.shutdown() }
    }

    @Test fun traderProfileReviewRejectsCallerAuthorityAndDoesNotReplay401() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { error("Trader profile must not refresh") }, now = { 1000000L })
        auth.accept(tokens("original"), "tmt")
        val server = MockWebServer(); server.enqueue(MockResponse().setResponseCode(401).setBody("{\"error\":\"expired\"}")); server.start()
        try {
            val client = HubClient(server.url("/").toString(), auth)
            try { client.updateTraderProfile(7, "{\"tenant\":\"other\"}"); fail("Caller authority must refuse") } catch (_: IllegalArgumentException) {}
            assertEquals(0, server.requestCount)
            val payload = "{\"headline\":\"Gold\",\"bio\":\"Biography\",\"specialities\":[],\"learning_notes\":\"Risk first\",\"path\":[]}"
            try { client.updateTraderProfile(7, payload); fail("Expected unauthorized") } catch (failure: HubError) { assertEquals(401, failure.code) }
            assertEquals(1, server.requestCount)
            val request = server.takeRequest(); assertEquals("/v1/admin/traders/7", request.path); assertEquals("PATCH", request.method)
            assertEquals(payload, request.body.readUtf8()); assertNull(request.getHeader("X-Tenant"))
        } finally { server.shutdown() }
    }
    @Test fun traderDirectoryUsesAuthenticatedMemberBrand() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { error("No refresh expected") }, now = { 1000000L })
        auth.accept(tokens("original"), "tmt")
        val server = MockWebServer(); server.enqueue(MockResponse().setBody("{\"traders\":[]}")); server.start()
        try {
            assertEquals("{\"traders\":[]}", HubClient(server.url("/").toString(), auth).traderProfiles())
            val request = server.takeRequest(); assertEquals("/v1/admin/traders", request.path)
            assertEquals("Bearer original", request.getHeader("Authorization")); assertNull(request.getHeader("X-Tenant"))
        } finally { server.shutdown() }
    }
    @Test fun traderAvatarRemovalNeverReplaysUnauthorizedRequest() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { error("Avatar removal must not refresh") }, now = { 1000000L })
        auth.accept(tokens("original"), "tmt")
        val server = MockWebServer(); server.enqueue(MockResponse().setResponseCode(401).setBody("{\"error\":\"expired\"}")); server.start()
        try {
            try { HubClient(server.url("/").toString(), auth).removeTraderAvatar(7); fail("Expected unauthorized") } catch (failure: HubError) { assertEquals(401, failure.code) }
            assertEquals(1, server.requestCount); val request = server.takeRequest()
            assertEquals("/v1/admin/traders/7/avatar", request.path); assertEquals("DELETE", request.method)
        } finally { server.shutdown() }
    }
    @Test fun chartCopyRefusesZeroAndDoesNotReplayAfter401() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { error("Copy must not refresh") }, now = { 1000000L })
        auth.accept(tokens("original"), "tmt")
        val server = MockWebServer(); server.enqueue(MockResponse().setResponseCode(401).setBody("{\"error\":\"expired\"}")); server.start()
        try {
            val client = HubClient(server.url("/").toString(), auth)
            try { client.copyChart(7, 0); fail("Zero revision must refuse") } catch (_: IllegalArgumentException) {}
            assertEquals(0, server.requestCount)
            try { client.copyChart(7, 3); fail("Expected unauthorized") } catch (failure: HubError) { assertEquals(401, failure.code) }
            assertEquals(1, server.requestCount)
            assertEquals("/v1/charts/7/copy?expected_version=3", server.takeRequest().path)
        } finally { server.shutdown() }
    }
    @Test fun chartCopyIncludesOnlyTheReviewedDetailVersionAndNeverSilentlyFetchesLatest() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { error("No refresh expected") }, now = { 1000000L })
        auth.accept(tokens("original"), "tmt")
        val server = MockWebServer(); server.enqueue(MockResponse().setResponseCode(409).setBody("{\"error\":\"conflict\"}")); server.start()
        try {
            try { HubClient(server.url("/").toString(), auth).copyChart(7, 3); fail("Expected stale refusal") }
            catch (failure: HubError) { assertEquals(409, failure.code) }
            assertEquals(1, server.requestCount)
            val request = server.takeRequest(); assertEquals("PUT", request.method)
            assertEquals("/v1/charts/7/copy?expected_version=3", request.path)
        } finally { server.shutdown() }
    }
    @Test fun unauthorizedStaffWriteNeverRetriesUnderAnotherLoginEvenForTheSameMember() = runBlocking {
        for (newMember in listOf(4L, 77L)) {
            val auth = HubAuth(MemoryTokenStore(), { error("No refresh after login switch") }, now = { 1000000L })
            auth.accept(tokens("original"), "tmt")
            val server = MockWebServer()
            server.dispatcher = object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse {
                    auth.accept(tokens("new-session").copy(user = tokens("new-session").user.copy(id = newMember)), "tmt")
                    return MockResponse().setResponseCode(401).setBody("""{"error":"expired"}""")
                }
            }
            server.start()
            try {
                try { HubClient(server.url("/").toString(), auth).updateBranding("Reviewed brand", "#123456"); fail("The old review must not replay") }
                catch (failure: HubError) { assertTrue(failure.error.contains("session changed")) }
                assertEquals(1, server.requestCount)
                assertEquals("Bearer original", server.takeRequest().getHeader("Authorization"))
            } finally { server.shutdown() }
        }
    }
    @Test fun sameMemberTokenRefreshCanRetryTheOriginalRequest() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { tokens("refreshed") }, now = { 1000000L })
        auth.accept(tokens("original"), "tmt")
        val server = MockWebServer()
        server.enqueue(MockResponse().setResponseCode(401).setBody("""{"error":"expired"}"""))
        server.enqueue(MockResponse().setBody(fixture("capabilities_owner.json")))
        server.start()
        try {
            HubClient(server.url("/").toString(), auth).capabilities()
            assertEquals(2, server.requestCount)
            assertEquals("Bearer original", server.takeRequest().getHeader("Authorization"))
            assertEquals("Bearer refreshed", server.takeRequest().getHeader("Authorization"))
        } finally { server.shutdown() }
    }
    @Test fun refreshResponseChangingMemberNeverDispatchesTheOldWriteAgain() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { tokens("other").copy(user = tokens("other").user.copy(id = 77)) }, now = { 1000000L })
        auth.accept(tokens("original"), "tmt")
        val server = MockWebServer()
        server.enqueue(MockResponse().setResponseCode(401).setBody("""{"error":"expired"}"""))
        server.start()
        try {
            try { HubClient(server.url("/").toString(), auth).updateBranding("Reviewed brand", "#123456"); fail("The old member must not replay") }
            catch (failure: HubError) { assertTrue(failure.unauthorized) }
            assertEquals(1, server.requestCount)
        } finally { server.shutdown() }
    }
}
