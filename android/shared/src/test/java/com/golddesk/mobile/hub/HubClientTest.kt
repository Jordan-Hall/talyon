package com.golddesk.mobile.hub

import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.*
import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Before
import org.junit.Test

class HubClientTest {
    private val server = MockWebServer()

    @Before fun up() = server.start()
    @After fun down() = server.shutdown()

    private fun json(body: String, code: Int = 200) = MockResponse().setResponseCode(code).setHeader("content-type", "application/json").setBody(body)

    private fun signedIn(access: String = "a1"): Pair<HubClient, MemoryTokenStore> {
        val base = server.url("/").toString()
        val store = MemoryTokenStore()
        val refresher = HubClient(base)
        val auth = HubAuth(store, { refresher.refresh(it) })
        auth.accept(tokens(access), "tmt")
        return HubClient(base, auth) to store
    }

    @Test fun journalRoutesPreserveExactIdentitiesAndOneShotBodies()=runBlocking {
        val (client,_)=signedIn()
        server.enqueue(json("""{"entries":[{"id":9223372036854775807,"account":9223372036854775806,"profit":1.25}],"next":{"before_id":9223372036854775807,"before_ms":1700000000000}}"""))
        val page=HubJson.parseToJsonElement(client.readJournal("list","","limit=50&account=9223372036854775806")).jsonObject
        assertEquals("9223372036854775807",page.getValue("entries").jsonArray[0].jsonObject.getValue("id").jsonPrimitive.content)
        assertFalse(page.getValue("entries").jsonArray[0].jsonObject.getValue("profit").jsonPrimitive.isString)
        assertEquals("/v1/me/journal?limit=50&account=9223372036854775806",server.takeRequest().path)
        server.enqueue(json("""{"entry":{"id":7}}"""))
        client.writeJournal("create","","""{"symbol":"XAUUSD","side":"buy","opened_ms":1700000000000,"account":9223372036854775806}""")
        val created=server.takeRequest();assertEquals("POST",created.method);assertTrue(created.body.readUtf8().contains("9223372036854775806"))
        server.enqueue(json("""{"entry":{"id":7}}"""));client.writeJournal("edit","7","""{"notes":"Private","mindset_before":null}""")
        val edited=server.takeRequest();assertEquals("PATCH",edited.method);assertEquals("/v1/me/journal/7",edited.path)
    }
    @Test fun journalWritesNeverRefreshOrReplay401()=runBlocking {
        val (client,_)=signedIn()
        for(kind in listOf("create","edit","delete","balance","removeBalance","share","unshare","removeImage")) {
            server.enqueue(json("""{"error":"expired"}""",401))
            try {client.writeJournal(kind,if(kind=="create")"" else "7","{}");fail("401 must surface")}
            catch(error:HubError){assertEquals(401,error.code)}
            server.takeRequest()
        }
        assertEquals(8,server.requestCount)
    }
    @Test fun journalLegacyNativeManagementAlsoDoesNotReplayWrites()=runBlocking {
        val (client,_)=signedIn();val journal=Community(client)
        val writes=listOf<suspend ()->Unit>({journal.share(7)},{journal.unshare(7)},{journal.deleteEntry(7)},{journal.removeBalance(7)},{journal.setBalance(7,100.0,"GBP")})
        for(write in writes){server.enqueue(json("""{"error":"expired"}""",401));try{write();fail("401 must surface")}catch(error:HubError){assertEquals(401,error.code)};server.takeRequest()}
        assertEquals(5,server.requestCount)
    }

    @Test fun journalScreenshotsSendRealRawBytesAndReadOwnedSharedPathsFreshly()=runBlocking {
        val (client,_)=signedIn();val png=byteArrayOf(137.toByte(),80,78,71,13,10,26,10,1,2,3)
        server.enqueue(json("""{"image":{"id":9223372036854775807,"content_type":"image/png","size":11,"url":"/v1/me/journal/images/9223372036854775807"}}"""))
        val image=HubJson.parseToJsonElement(client.uploadJournalImage(7,JournalScreenshot(png,"image/png"))).jsonObject.getValue("image").jsonObject
        assertEquals("9223372036854775807",image.getValue("id").jsonPrimitive.content)
        val uploaded=server.takeRequest();assertEquals("POST",uploaded.method);assertEquals("/v1/me/journal/7/images",uploaded.path);assertEquals("image/png",uploaded.getHeader("Content-Type"));assertTrue(uploaded.body.readByteArray().contentEquals(png))
        for(owner in listOf<Long?>(null,9L)) {
            server.enqueue(MockResponse().setResponseCode(200).setHeader("Content-Type","image/png").setBody(okio.Buffer().write(png)))
            val read=client.journalImage(owner,7);assertTrue(read.bytes.contentEquals(png))
            val request=server.takeRequest();assertEquals(if(owner==null)"/v1/me/journal/images/7" else "/v1/journals/9/images/7",request.path);assertEquals("Bearer a1",request.getHeader("Authorization"));assertEquals("no-cache",request.getHeader("Cache-Control"))
        }
        server.enqueue(json("""{"error":"expired"}""",401));try{client.uploadJournalImage(7,JournalScreenshot(png));fail("No upload retry")}catch(error:HubError){assertEquals(401,error.code)};server.takeRequest();assertEquals(4,server.requestCount)
    }

    @Test fun journalRefusesForgedRoutesFieldsAndUnsafeAccountBeforeHttp()=runBlocking {
        val (client,_)=signedIn()
        val invalid=listOf<suspend ()->String>(
            {client.readJournal("admin","7","")},
            {client.readJournal("list","","tenant=other")},
            {client.readJournal("entry","07","")},
            {client.writeJournal("edit","7","""{"user_id":99,"notes":"Other journal"}""")},
            {client.writeJournal("create","","""{"account":"9223372036854775807"}""")},
            {client.writeJournal("delete","7","""{"notes":"unexpected"}""")})
        for(call in invalid){try{call();fail("invalid journal boundary") }catch(_:Exception){}}
        assertEquals(0,server.requestCount)
    }

    @Test fun memberCrmMalformedCredentialResponseCannotLeakPasswordThroughParserErrors()=runBlocking {
        val (client, _) = signedIn()
        server.enqueue(json("""{"temporary_password":"fake-sensitive-fixture",BROKEN}"""))
        try {client.saveMemberCrm(null,"""{"name":"Member"}""");fail("malformed response must fail")}
        catch(error:HubError){assertFalse(error.error.contains("fake-sensitive-fixture"));assertTrue(error.error.contains("no request is replayed"))}
        assertEquals(1,server.requestCount)
    }

    @Test fun memberCrmAdaptersPreserveReturnedIdentityAndExactInt64Bodies() = runBlocking {
        val (client, _) = signedIn()
        val member="""{"id":9223372036854775807,"tenant_id":"tmt","role":"customer","name":"Jordan","email":"j@client.io","whatsapp":"","telegram":"","status":"active","member_status":"active","entitled":false,"telegram_linked":false,"accounts":[{"id":7,"user_id":9223372036854775807,"tenant_id":"tmt","login":9223372036854775805,"server":"Broker"}]}"""
        server.enqueue(json("""{"members":[$member]}"""))
        val roster=HubJson.parseToJsonElement(client.memberCrmList("j & co")).jsonObject.getValue("members").jsonArray[0].jsonObject
        assertTrue(roster.getValue("id").jsonPrimitive.isString);assertEquals("9223372036854775807",roster.getValue("id").jsonPrimitive.content)
        assertEquals("9223372036854775805",roster.getValue("accounts").jsonArray[0].jsonObject.getValue("login").jsonPrimitive.content)
        assertEquals("/v1/admin/members?q=j%20%26%20co",server.takeRequest().path)
        val payload="""{"name":"Jordan","email":"j@client.io","whatsapp":"","telegram":"","accounts":[9223372036854775805]}"""
        server.enqueue(json("""{"member":$member,"temporary_password":"fake-one-time-fixture"}"""))
        val created=HubJson.parseToJsonElement(client.saveMemberCrm(null,payload)).jsonObject
        assertEquals("9223372036854775807",created.getValue("member").jsonObject.getValue("id").jsonPrimitive.content)
        assertEquals("fake-one-time-fixture",created.getValue("temporary_password").jsonPrimitive.content)
        val create=server.takeRequest();assertEquals("POST",create.method);assertEquals("/v1/admin/members",create.path);assertEquals(payload,create.body.readUtf8());assertEquals(null,create.getHeader("X-Tenant"))
        server.enqueue(json("""{"user":$member}"""));client.saveMemberCrm(Long.MAX_VALUE,"""{"name":"Jordan","whatsapp":"","telegram":""}""")
        val update=server.takeRequest();assertEquals("PATCH",update.method);assertEquals("/v1/admin/members/9223372036854775807",update.path);assertTrue(update.body.readUtf8().contains("\"whatsapp\":\"\""))
        for(action in listOf("remove","restore")){server.enqueue(json("{}"));client.memberCrmTransition(Long.MAX_VALUE,action);val request=server.takeRequest();assertEquals("POST",request.method);assertEquals("/v1/admin/members/9223372036854775807/$action",request.path)}
    }

    @Test fun memberCrmAndExistingMemberWritesNeverRefreshOrReplay401()=runBlocking {
        val (client, _) = signedIn()
        val actions:List<suspend ()->Unit> = listOf(
            {client.saveMemberCrm(null,"""{"name":"Member"}""");Unit},
            {client.saveMemberCrm(7,"""{"name":"Member"}""");Unit},
            {client.memberCrmTransition(7,"remove");Unit},{client.memberCrmTransition(7,"restore");Unit},
            {client.addMember("Member","m@x.io","","",emptyList());Unit},
            {client.updateMember(7,"Member","","")}, {client.removeMember(7)}, {client.restoreMember(7)}
        )
        for(action in actions){server.enqueue(json("""{"error":"unauthorized"}""",401));try {action();fail("401 must fail")}catch(_:HubError){}}
        assertEquals(actions.size,server.requestCount);repeat(actions.size){assertFalse(server.takeRequest().path!!.contains("auth/refresh"))}
    }

    @Test fun memberCrmRejectsForgedAuthorityAndNonExactNumericFieldsBeforeHttp()=runBlocking {
        val (client, _) = signedIn()
        for(payload in listOf("""{"name":"Member","role":"owner"}""", """{"name":"Member","tenant_id":"foreign"}""", """{"name":"Member","accounts":[1.5]}""", """{"name":"Member","accounts":[9223372036854775808]}""")){
            try {client.saveMemberCrm(null,payload);fail("invalid fields must fail")}catch(_:IllegalArgumentException){}
        }
        try {client.saveMemberCrm(7,"""{"name":"Member","email":"cannot-change@x.io"}""");fail("edit may not change email")}catch(_:IllegalArgumentException){}
        try {client.memberCrmTransition(7,"delete");fail("unrecognized action must fail")}catch(_:IllegalArgumentException){}
        assertEquals(0,server.requestCount)
    }

    @Test fun scriptCatalogueAndAllWritesUseTheirExactRoutesAndRawInputs() = runBlocking {
        val (client, _) = signedIn()
        server.enqueue(json("{}"));client.scriptCatalogue("installed", "gold & silver")
        assertEquals("/v1/scripts?scope=installed&q=gold%20%26%20silver", server.takeRequest().path)
        val actions: List<Triple<String, String, suspend () -> String>> = listOf(
            Triple("POST", "/v1/scripts") { client.saveScript(null, """{"name":"Levels","source":"plot(close)","visibility":"private"}""") },
            Triple("PATCH", "/v1/scripts/7") { client.saveScript(7, """{"source":"plot(open)"}""") },
            Triple("DELETE", "/v1/scripts/7") { client.deleteScript(7) },
            Triple("POST", "/v1/scripts/7/fork") { client.forkScript(7) },
            Triple("PUT", "/v1/scripts/7/install") { client.installScript(7, """{"inputs":{"period":0,"enabled":false}}""") },
            Triple("DELETE", "/v1/scripts/7/install") { client.uninstallScript(7) }
        )
        for ((method, path, action) in actions) {
            server.enqueue(json("{}"));action()
            val request=server.takeRequest();assertEquals(method,request.method);assertEquals(path,request.path)
            assertEquals("Bearer a1",request.getHeader("Authorization"));assertEquals(null,request.getHeader("X-Tenant"))
            if(method=="PUT") assertEquals("""{"inputs":{"period":0,"enabled":false}}""",request.body.readUtf8())
            if(path.endsWith("fork")) assertEquals("{}",request.body.readUtf8())
        }
    }

    @Test fun scriptWritesNeverRefreshOrReplayAfterUnauthorized() = runBlocking {
        val (client, _) = signedIn()
        val actions: List<suspend () -> String> = listOf(
            {client.saveScript(null,"""{"name":"Level","source":"plot(close)"}""")},
            {client.saveScript(7,"""{"source":"plot(close)"}""")},
            {client.deleteScript(7)},{client.forkScript(7)},
            {client.installScript(7,"""{"inputs":{}}""")},{client.uninstallScript(7)}
        )
        for(action in actions) {server.enqueue(json("""{"error":"unauthorized"}""",401));try {action();fail("401 must fail") } catch(_:HubError) {} }
        assertEquals(actions.size,server.requestCount)
        repeat(actions.size) {assertFalse(server.takeRequest().path!!.contains("auth/refresh"))}
    }

    @Test fun scriptInvalidInputsAndForgedAuthorityAreRejectedBeforeHttp() = runBlocking {
        val (client, _) = signedIn()
        for(payload in listOf("""{"inputs":{"nested":{}}}""", """{"inputs":{"value":1e500}}""", """{"inputs":{"bad\n":true}}""", """{"inputs":{},"expected_version":1}""")) {
            try {client.installScript(7,payload);fail("invalid inputs must fail")} catch(_:IllegalArgumentException) {} catch(_:IllegalStateException) {}
        }
        try {client.saveScript(null,"""{"name":"Level","source":"plot(close)","command":"buy"}""");fail("authority field must fail")}catch(_:IllegalArgumentException){}
        assertEquals(0,server.requestCount)
    }

    @Test
    fun anExpiredAccessTokenIsRefreshedOnceAndTheCallRepeated() = runBlocking {
        val (client, store) = signedIn("a1")
        server.enqueue(json("""{"error":"unauthorized"}""", 401))
        server.enqueue(json(fixture("tokens.json").replace("access_token-placeholder", "a2").replace("refresh_token-placeholder", "r2")))
        server.enqueue(json(fixture("accounts.json")))

        val accounts = client.accounts()

        assertEquals(listOf(51234567L, 51234999L), accounts.map { it.login })
        val first = server.takeRequest()
        assertEquals("Bearer a1", first.getHeader("Authorization"))
        val refresh = server.takeRequest()
        assertEquals("/v1/auth/refresh", refresh.path)
        assertEquals("r-a1", HubJson.parseToJsonElement(refresh.body.readUtf8()).jsonObject["refresh_token"].toString().trim('"'))
        val retry = server.takeRequest()
        assertEquals("Bearer a2", retry.getHeader("Authorization"))
        assertEquals("r2", store.session!!.refreshToken)
    }

    @Test
    fun addingAnAccountSendsOnlyLoginServerBrokerAndMode() = runBlocking {
        val (client, _) = signedIn()
        server.enqueue(json("""{"account":{"id":9,"login":51234567,"server":"VantageInternational-Demo"}}"""))
        val added = client.addAccount(NewHubAccount(login = 51234567, server = "VantageInternational-Demo", broker = "Vantage", mode = "demo"))
        assertEquals(51234567L, added.login)
        val sent = HubJson.parseToJsonElement(server.takeRequest().body.readUtf8()).jsonObject
        assertEquals(setOf("login", "server", "broker", "mode"), sent.keys)
        assertFalse(sent.keys.any { it.contains("pass", ignoreCase = true) })
    }

    @Test
    fun aRefusalCarriesTheHubsOwnWords() = runBlocking {
        val (client, _) = signedIn()
        server.enqueue(json(fixture("forbidden.json"), 403))
        try {
            client.audit(); fail("expected a refusal")
        } catch (e: HubError) {
            assertTrue(e.forbidden)
            assertEquals("missing capability audit.view", e.error)
            assertEquals("Not allowed: Missing capability audit.view.", HubWords.error(e, "Partner Brand"))
        }
    }

    @Test
    fun theNativeProfileFeedsTheExistingNativeImport() = runBlocking {
        val (client, _) = signedIn()
        server.enqueue(json(fixture("native_profile.json")))
        val account = com.golddesk.mobile.data.ConnectionConfig.importNative(client.nativeProfile(1))
        assertEquals(51234567L, account.mtLogin)
        assertEquals("VantageInternational-Demo", account.mtServer)
        assertEquals("mt5-demo.example.net:443", account.nativeAddress)
        assertEquals("", account.mtPassword)
        assertEquals("/v1/accounts/1/native-profile", server.takeRequest().path)
    }

    @Test
    fun theBrokerListComesGroupedByBroker() = runBlocking {
        val (client, _) = signedIn()
        server.enqueue(json("""{"servers":[],"truncated":false,"suggested":[],"brokers":[{"company":"Raw Trading Ltd","servers":[
            {"name":"ICMarketsSC-Demo","company":"Raw Trading Ltd","mode":"demo","addresses":["203.0.113.3:443"]}]}]}"""))
        val found = client.searchMt5Servers(" IC Markets ")
        assertEquals("/v1/mt5/servers?q=IC+Markets", server.takeRequest().path)
        assertEquals(listOf("ICMarketsSC-Demo"), found.brokers.single().servers.map { it.name })
        assertTrue(found.lists("icmarketssc-demo"))
        assertEquals("demo", found.brokers.single().servers.single().mode)
    }

    @Test
    fun signInIsPublicAndNamesTheBrand() = runBlocking {
        val client = HubClient(server.url("/").toString())
        server.enqueue(json(fixture("tokens.json")))
        val t = (client.login("tmt", " cus@tmt.test ", "pw", "Pixel 7") as HubSignIn.Done).tokens
        assertEquals("customer", t.user.role)
        val req = server.takeRequest()
        assertEquals(null, req.getHeader("Authorization"))
        val body = HubJson.parseToJsonElement(req.body.readUtf8()).jsonObject
        assertEquals("\"tmt\"", body["tenant"].toString())
        assertEquals("\"cus@tmt.test\"", body["email"].toString())
    }

    @Test
    fun aSecondFactorComesBackAsAChallengeNotTokens() = runBlocking {
        val client = HubClient(server.url("/").toString())
        server.enqueue(json("""{"mfa_required":true,"mfa_token":"tok","methods":["totp","recovery"],"expires_in":600}"""))
        val r = client.login("talyon", "a@x.io", "pw", "Pixel 7")
        assertEquals(HubSignIn.NeedsCode(HubChallenge("tok", listOf("totp", "recovery"), 600)), r)
        server.takeRequest()
        server.enqueue(json(fixture("tokens.json")))
        assertEquals("customer", client.answer((r as HubSignIn.NeedsCode).challenge, "totp", " 123456 ").user.role)
        val body = HubJson.parseToJsonElement(server.takeRequest().body.readUtf8()).jsonObject
        assertEquals("\"123456\"", body["code"].toString())
        assertEquals("\"tok\"", body["mfa_token"].toString())
    }

    @Test
    fun anUnreachableHubIsCodeZero() = runBlocking {
        val client = HubClient("http://127.0.0.1:1")
        try { client.brand("tmt"); fail() } catch (e: HubError) {
            assertEquals(0, e.code)
            assertEquals("Cannot reach Partner Brand. Check your connection and try again.", HubWords.error(e, "Partner Brand"))
        }
    }

    @Test
    fun onlyPlainHubAddressesAreAccepted() {
        assertTrue(HubClient.validBase("https://hub.example.com"))
        assertTrue(HubClient.validBase("http://127.0.0.1:8795/"))
        assertFalse(HubClient.validBase("hub.example.com"))
        assertFalse(HubClient.validBase("https://user:pw@hub.example.com"))
        assertFalse(HubClient.validBase("https://hub.example.com/?x=1"))
        // Typed twice, with or without the slash, it is one hub and so one session.
        assertEquals(HubRuntime.normalise("http://127.0.0.1:8795"), HubRuntime.normalise(" http://127.0.0.1:8795/ "))
    }

    @Test fun platformBrandNamedNewIsPatchedRatherThanCreated() = runBlocking {
        val (client, _) = signedIn()
        server.enqueue(json("{}"))
        client.changePlatformBrand("new", """{"status":"suspended"}""")
        val sent = server.takeRequest()
        assertEquals("PATCH", sent.method)
        assertEquals("/v1/platform/tenants/new", sent.path)
    }
    @Test fun platformWritesNeverReplayUnauthorizedResponses() = runBlocking {
        val (client, _) = signedIn()
        server.enqueue(json("""{"error":"unauthorized"}""", 401))
        try { client.putPlatformChannel(-123, """{"name":"Gold","default_symbol":"XAUUSD","dialect":{},"enabled":false}"""); fail("Expected refusal") } catch (_: HubError) {}
        assertEquals(1, server.requestCount)
        assertEquals("/v1/platform/channels/-123", server.takeRequest().path)
    }
    @Test fun platformImportRefusesDeskSecretsBeforeDispatch() = runBlocking {
        val (client, _) = signedIn()
        try { client.importPlatformChannels("""[{"id":-123,"name":"Gold","default_symbol":"XAUUSD","dialect":{},"password":"secret"}]"""); fail("Expected refusal") } catch (_: IllegalArgumentException) {}
        assertEquals(0, server.requestCount)
    }

    @Test fun ownAndAdminAvatarUploadsSendExactRawImageBytesAndMime() = runBlocking {
        val (client, _) = signedIn()
        val image = byteArrayOf(137.toByte(),80,78,71,13,10,26,10)
        for(id in listOf<Long?>(null,2)) {
            server.enqueue(json("""{"avatar_url":"/v1/traders/2/avatar"}"""))
            client.uploadTraderAvatar(id,image,"image/png")
            val sent=server.takeRequest()
            assertEquals("PUT",sent.method)
            assertEquals(if(id==null) "/v1/me/trader-profile/avatar" else "/v1/admin/traders/2/avatar",sent.path)
            assertEquals("image/png",sent.getHeader("Content-Type"))
            org.junit.Assert.assertArrayEquals(image,sent.body.readByteArray())
            assertEquals(null,sent.getHeader("X-Tenant"))
        }
    }
    @Test fun avatarUploadNeverRefreshesOrReplaysAnUnauthorizedPut() = runBlocking {
        val (client, _) = signedIn()
        server.enqueue(json("""{"error":"unauthorized"}""",401))
        try{client.uploadTraderAvatar(2,byteArrayOf(255.toByte(),216.toByte(),255.toByte()),"image/jpeg");fail("Expected refusal")}catch(_:HubError){}
        assertEquals(1,server.requestCount)
        assertEquals("PUT",server.takeRequest().method)
    }

    @Test fun memberCommunityReadsExactSignedInRoutesWithoutAdminOrTenantOverride() = runBlocking {
        val (client, _) = signedIn()
        val routes=listOf(Triple("calls",null,"/v1/live-calls?past=true&limit=100"),Triple("call",2L,"/v1/live-calls/2"),Triple("hubs",null,"/v1/hubs"),Triple("events",3L,"/v1/events?past=true&limit=100&hub=3"),Triple("event",2L,"/v1/events/2"),Triple("rsvps",null,"/v1/me/rsvps"),Triple("alerts",null,"/v1/me/live-alerts"))
        for((kind,id,path) in routes) {
            server.enqueue(json("{}"));client.memberCommunity(kind,id,true)
            val sent=server.takeRequest();assertEquals("GET",sent.method);assertEquals(path,sent.path);assertEquals("Bearer a1",sent.getHeader("Authorization"));assertEquals(null,sent.getHeader("X-Tenant"))
        }
    }
    @Test fun memberRsvpAndCancellationNeverReplay401AndUseNoCallerAuthorityBody() = runBlocking {
        val (client, _) = signedIn()
        for(going in listOf(true,false)) {
            server.enqueue(json("""{"error":"unauthorized"}""",401))
            try{client.memberRsvp(2,going);fail("Expected refusal")}catch(_:HubError){}
            val sent=server.takeRequest();assertEquals(if(going) "PUT" else "DELETE",sent.method);assertEquals("/v1/events/2/rsvp",sent.path);assertEquals(0L,sent.bodySize);assertEquals(null,sent.getHeader("X-Tenant"))
        }
        assertEquals(2,server.requestCount)
    }
    @Test fun memberLiveReminderWritesOnlyTheExplicitFlagAndNeverReplays401() = runBlocking {
        val (client, _) = signedIn()
        server.enqueue(json("""{"error":"unauthorized"}""",401))
        try{client.memberLiveAlerts(true);fail("Expected refusal")}catch(_:HubError){}
        val sent=server.takeRequest();assertEquals("PUT",sent.method);assertEquals("/v1/me/live-alerts",sent.path);assertEquals("""{"on":true}""",sent.body.readUtf8());assertEquals(1,server.requestCount)
    }
    @Test fun memberCommunityRejectsUnknownRoutesAndInvalidIdentitiesBeforeDispatch() = runBlocking {
        val (client, _) = signedIn()
        try{client.memberCommunity("admin",null,false);fail("Invalid route")}catch(_:IllegalStateException){}
        try{client.memberRsvp(0,true);fail("Invalid event")}catch(_:IllegalArgumentException){}
        assertEquals(0,server.requestCount)
    }

}

