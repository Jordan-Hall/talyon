package com.golddesk.mobile.hub

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.serialization.KSerializer
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody
import okhttp3.RequestBody.Companion.toRequestBody
import java.io.IOException
import java.util.concurrent.TimeUnit

/**
 * A refusal or failure from the hub: the HTTP status and the hub's own
 * `error` sentence ("missing capability audit.view", "that user's role is
 * above yours"). [code] 0 means the hub was not reached.
 */
class HubError(val code: Int, val error: String) : IOException(error) {
    val forbidden: Boolean get() = code == 403
    val unauthorized: Boolean get() = code == 401

    companion object {
        fun signedOut(reason: String) = HubError(401, reason)
    }
}

/**
 * gd-hub over HTTP (docs/HUB.md, Endpoints). Public calls need no [auth];
 * signed-in calls take the access token from it, and on a 401 refresh once
 * and try again, so an expired token never reaches the screen as an error.
 */
class HubClient(
    baseUrl: String,
    private val auth: HubAuth? = null,
    private val http: OkHttpClient = shared,
) {
    val base: String = baseUrl.trim().trimEnd('/')
    private val jsonType = "application/json; charset=utf-8".toMediaType()

    fun url(path: String): String = base + path

    private suspend fun execute(request: Request): String = withContext(Dispatchers.IO) {
        try {
            http.newCall(request).execute().use { r ->
                val body = r.body?.string().orEmpty()
                if (!r.isSuccessful) throw HubError(r.code, errorText(body, r.code))
                body
            }
        } catch (e: HubError) {
            throw e
        } catch (e: IOException) {
            throw HubError(0, "could not reach the server")
        }
    }

    private fun request(path: String, method: String, body: RequestBody?, token: String?, tenant: String?): Request {
        val b = Request.Builder().url(url(path)).method(method, body)
        if (token != null) b.header("Authorization", "Bearer $token")
        if (tenant != null) b.header("X-Tenant", tenant)
        return b.build()
    }

    private suspend fun public(path: String, method: String = "GET", body: JsonElement? = null): String =
        execute(request(path, method, body?.toString()?.toRequestBody(jsonType), null, null))

    suspend fun platformBrands(): String = authed("/v1/platform/tenants")
    suspend fun platformChannels(): String = authed("/v1/platform/channels")
    private fun platformTarget(id: String): String { require(id.matches(Regex("[a-z0-9]{2,40}"))) { "Invalid brand target" }; return id }
    private fun platformPayload(payload: String, keys: Set<String>) {
        require(payload.toByteArray(Charsets.UTF_8).size <= 1048576) { "Platform payload too large" }
        require(HubJson.parseToJsonElement(payload).jsonObject.keys == keys) { "Review only the accepted platform fields" }
    }
    suspend fun changePlatformBrand(id: String?, payload: String): String {
        platformPayload(payload, if (id == null) setOf("id", "name", "accent") else setOf("status"))
        if (id == null) platformTarget(HubJson.parseToJsonElement(payload).jsonObject.getValue("id").jsonPrimitive.content)
        else platformTarget(id)
        return authed("/v1/platform/tenants" + if (id == null) "" else "/$id", if (id == null) "POST" else "PATCH", payload.toRequestBody(jsonType), refreshOn401 = false)
    }
    suspend fun createPlatformBrandUser(tenant: String, payload: String): String {
        platformTarget(tenant); platformPayload(payload, setOf("email", "name", "role"))
        return authed("/v1/platform/tenants/$tenant/users", "POST", payload.toRequestBody(jsonType), refreshOn401 = false)
    }
    suspend fun putPlatformChannel(id: Long, payload: String): String {
        require(id != 0L) { "Invalid channel identity" }; platformPayload(payload, setOf("name", "default_symbol", "dialect", "enabled"))
        return authed("/v1/platform/channels/$id", "PUT", payload.toRequestBody(jsonType), refreshOn401 = false)
    }
    /** Remove a channel: listed nowhere and sent to no one, its history kept; posting again does not bring it back. */
    suspend fun removePlatformChannel(id: Long): String {
        require(id != 0L) { "Invalid channel identity" }
        return authed("/v1/platform/channels/$id", "DELETE", null, refreshOn401 = false)
    }
    suspend fun importPlatformChannels(payload: String): String {
        require(payload.toByteArray(Charsets.UTF_8).size <= 1048576) { "Platform import too large" }
        val rows = HubJson.parseToJsonElement(payload).jsonArray
        require(rows.isNotEmpty() && rows.all { it.jsonObject.keys == setOf("id", "name", "default_symbol", "dialect") && it.jsonObject["id"]?.jsonPrimitive?.let { id -> !id.isString && id.longOrNull?.let { it != 0L } == true } == true }) { "Review only complete channel import rows" }
        return authed("/v1/platform/channels/import", "POST", payload.toRequestBody(jsonType), refreshOn401 = false)
    }
    suspend fun changePlatformChannelOffer(tenant: String, id: Long, payload: String): String {
        platformTarget(tenant); require(id != 0L) { "Invalid channel identity" }
        if (payload.isNotEmpty()) platformPayload(payload, setOf("access", "label"))
        return authed("/v1/platform/tenants/$tenant/channels/$id", if (payload.isEmpty()) "DELETE" else "PUT", if (payload.isEmpty()) null else payload.toRequestBody(jsonType), refreshOn401 = false)
    }

    suspend fun meetupCatalogue(past: Boolean): String {
        val session = auth ?: throw HubError.signedOut("Sign in to view hubs and events")
        val authority = session.reviewSessionNonce
        val venues = HubJson.parseToJsonElement(authed("/v1/admin/hubs"))
        val events = HubJson.parseToJsonElement(authed("/v1/admin/events?past=$past&limit=200"))
        if (session.reviewSessionNonce != authority) throw HubError.signedOut("The reviewed session changed. Refresh hubs and events")
        return buildJsonObject { put("hubs", venues); put("events", events) }.toString()
    }
    suspend fun meetupRsvps(id: Long): String { require(id > 0); return authed("/v1/admin/events/$id/rsvps") }
    private fun meetupResource(kind: String): String = when (kind) { "hub" -> "hubs"; "event" -> "events"; else -> error("Invalid meetup resource") }
    suspend fun changeMeetup(kind: String, id: Long?, payload: String): String {
        val resource = meetupResource(kind)
        require(id == null || id > 0) { "Invalid meetup identity" }
        require(payload.toByteArray(Charsets.UTF_8).size <= 32768) { "Meetup payload too large" }
        val expected = if (kind == "hub") setOf("name", "city", "address", "description", "members_only") else setOf("title", "description", "location", "hub_id", "starts_ms", "ends_ms", "capacity", "members_only") + if (id == null) emptySet() else setOf("status")
        // An event may also carry its booking fields; a repeat only when made, the series switch only when changed.
        val optional = if (kind == "hub") emptySet() else setOf("kind", "join_url", "cutoff_min") + if (id == null) setOf("repeat") else setOf("series")
        val keys = HubJson.parseToJsonElement(payload).jsonObject.keys
        require(keys.containsAll(expected) && (keys - expected).all { it in optional }) { "Review the complete venue or event fields" }
        return authed("/v1/admin/$resource" + (id?.let { "/$it" } ?: ""), if (id == null) "POST" else "PATCH", payload.toRequestBody(jsonType), refreshOn401 = false)
    }
    suspend fun deleteMeetup(kind: String, id: Long, series: Boolean = false): String {
        val resource = meetupResource(kind); require(id > 0) { "Invalid meetup identity" }
        require(!series || kind == "event") { "Only an event has a series" }
        return authed("/v1/admin/$resource/$id" + if (series) "?series=true" else "", "DELETE", refreshOn401 = false)
    }
    /** Staff: every event overlapping `[fromMs, toMs)`, cancelled ones too. */
    suspend fun meetupEventsBetween(fromMs: Long, toMs: Long): String {
        require(fromMs in 0 until toMs)
        return authed("/v1/admin/events?from_ms=$fromMs&to_ms=$toMs&limit=200")
    }
    suspend fun meetupHubs(): String = authed("/v1/admin/hubs")
    suspend fun meetupAttendeesCsv(id: Long): String { require(id > 0); return authed("/v1/admin/events/$id/attendees.csv") }
    suspend fun meetupCheckIn(id: Long, userId: Long, attended: Boolean): String {
        require(id > 0 && userId > 0)
        val body = buildJsonObject { put("user_id", userId); put("attended", attended) }.toString()
        return authed("/v1/admin/events/$id/check-in", "POST", body.toRequestBody(jsonType), refreshOn401 = false)
    }
    /** [to]: booked, waiting or everyone. */
    suspend fun meetupMessage(id: Long, text: String, to: String): String {
        require(id > 0 && to in setOf("booked", "waiting", "everyone") && text.isNotBlank() && text.length <= 500)
        val body = buildJsonObject { put("text", text.trim()); put("to", to) }.toString()
        return authed("/v1/admin/events/$id/message", "POST", body.toRequestBody(jsonType), refreshOn401 = false)
    }

    suspend fun liveCalls(past: Boolean): String = authed("/v1/admin/live-calls?past=$past")
    suspend fun changeLiveCall(id: Long?, payload: String): String {
        require(id == null || id > 0) { "Invalid live-call identity" }
        require(payload.toByteArray(Charsets.UTF_8).size <= 32768) { "Live-call payload too large" }
        val keys = HubJson.parseToJsonElement(payload).jsonObject.keys
        val expected = setOf("title", "description", "educator_id", "starts_ms", "duration_min", "join_url", "recording_url", "members_only") + if (id == null) emptySet() else setOf("status")
        require(keys == expected) { "Review the complete live-call fields" }
        return authed("/v1/admin/live-calls" + (id?.let { "/$it" } ?: ""), if (id == null) "POST" else "PATCH", payload.toRequestBody(jsonType), refreshOn401 = false)
    }
    suspend fun deleteLiveCall(id: Long): String {
        require(id > 0) { "Invalid live-call identity" }
        return authed("/v1/admin/live-calls/$id", "DELETE", refreshOn401 = false)
    }

    suspend fun memberCommunity(kind: String, id: Long?, past: Boolean): String {
        require(id==null || id>0)
        val path=when(kind) {
            "calls" -> { require(id==null); "/v1/live-calls?past=$past&limit=100" }
            "call" -> { require(id!=null); "/v1/live-calls/$id" }
            "hubs" -> { require(id==null); "/v1/hubs" }
            "hub" -> { require(id!=null); "/v1/hubs/$id" }
            "events" -> "/v1/events?past=$past&limit=100" + (id?.let { "&hub=$it" } ?: "")
            "event" -> { require(id!=null); "/v1/events/$id" }
            "rsvps" -> { require(id==null); "/v1/me/rsvps" }
            "alerts" -> { require(id==null); "/v1/me/live-alerts" }
            else -> error("Invalid member community route")
        }
        return authed(path)
    }
    /** Book a place (or I'm coming); [waitlist] joins the waiting list when it is full. Not going cancels or leaves the list. */
    suspend fun memberRsvp(id: Long, going: Boolean, waitlist: Boolean = false): String {
        require(id>0)
        return authed("/v1/events/$id/rsvp" + if (going && waitlist) "?waitlist=true" else "",if(going) "PUT" else "DELETE", if(going) ByteArray(0).toRequestBody(jsonType) else null, refreshOn401=false)
    }
    /** The events overlapping `[fromMs, toMs)`; [mine] only those I booked or wait for. */
    suspend fun memberEventsBetween(fromMs: Long, toMs: Long, mine: Boolean): String {
        require(fromMs in 0 until toMs)
        return authed("/v1/events?from_ms=$fromMs&to_ms=$toMs&limit=200" + if (mine) "&mine=true" else "")
    }
    suspend fun memberEventIcs(id: Long): String { require(id > 0); return authed("/v1/events/$id/ics") }
    /** GET reads it, POST makes a new link (the old one stops), DELETE stops it. */
    suspend fun memberCalendarFeed(method: String): String {
        require(method in setOf("GET", "POST", "DELETE"))
        return authed("/v1/me/calendar-feed", method, if (method == "POST") ByteArray(0).toRequestBody(jsonType) else null, refreshOn401 = method == "GET")
    }
    // ---- price alerts: the member's own (docs/HUB.md, Price alerts) ---------

    suspend fun memberAlerts(): com.golddesk.mobile.data.AlertList =
        decode(com.golddesk.mobile.data.AlertList.serializer(), authed("/v1/me/alerts"))

    /** A new alert (`id` null) or an edit, pause or move (a new version). */
    suspend fun saveMemberAlert(id: String?, draft: com.golddesk.mobile.data.AlertDraft): com.golddesk.mobile.data.AlertInfo {
        val body = HubJson.encodeToString(com.golddesk.mobile.data.AlertDraft.serializer(), draft).toRequestBody(jsonType)
        val text = if (id == null) authed("/v1/me/alerts", "POST", body, refreshOn401 = false)
            else authed("/v1/me/alerts/${java.net.URLEncoder.encode(id, "UTF-8")}", "PUT", body, refreshOn401 = false)
        return field(com.golddesk.mobile.data.AlertInfo.serializer(), text, "alert")
    }

    suspend fun deleteMemberAlert(id: String) {
        authed("/v1/me/alerts/${java.net.URLEncoder.encode(id, "UTF-8")}", "DELETE", refreshOn401 = false)
    }

    /** "This alert fired here": notify only when the hub says this is the first to tell the member. */
    suspend fun claimMemberAlert(id: String, claim: com.golddesk.mobile.data.AlertClaim): com.golddesk.mobile.data.AlertClaimAnswer {
        val body = HubJson.encodeToString(com.golddesk.mobile.data.AlertClaim.serializer(), claim).toRequestBody(jsonType)
        return decode(com.golddesk.mobile.data.AlertClaimAnswer.serializer(), authed("/v1/me/alerts/${java.net.URLEncoder.encode(id, "UTF-8")}/claim", "POST", body))
    }

    /** Whether the live exchange order flow runs, and its finished minutes since [sinceMs] (LiveFlowFeed). */
    suspend fun liveOrderFlow(symbol: String, sinceMs: Long): String =
        authed("/v1/orderflow/live?sym=${java.net.URLEncoder.encode(symbol, "UTF-8")}&since=$sinceMs")

    /**
     * MT5 brokers and the servers each one runs, by broker or server name, best match first.
     * Blank: only [com.golddesk.mobile.data.Mt5Search.suggested], the brokers to offer first.
     */
    suspend fun searchMt5Servers(query: String): com.golddesk.mobile.data.Mt5Search =
        decode(com.golddesk.mobile.data.Mt5Search.serializer(), authed("/v1/mt5/servers?q=${java.net.URLEncoder.encode(query.trim(), "UTF-8")}"))

    suspend fun memberLiveAlerts(on: Boolean): String = authed("/v1/me/live-alerts","PUT","{\"on\":$on}".toRequestBody(jsonType),refreshOn401=false)

    suspend fun ownTraderProfile(): String = authed("/v1/me/trader-profile")
    suspend fun uploadTraderAvatar(id: Long?, bytes: ByteArray, mime: String): String {
        require(id == null || id > 0); require(bytes.isNotEmpty() && bytes.size <= 512 * 1024 && mime in setOf("image/png", "image/jpeg", "image/webp")) { "Invalid reviewed trader image" }
        return authed(if(id==null) "/v1/me/trader-profile/avatar" else "/v1/admin/traders/$id/avatar", "PUT", bytes.toRequestBody(mime.toMediaType()), refreshOn401 = false)
    }
    suspend fun traderProfiles(): String = authed("/v1/admin/traders")
    suspend fun updateTraderProfile(id: Long, payload: String): String {
        require(id > 0 && payload.toByteArray(Charsets.UTF_8).size <= 262144) { "Invalid trader profile review" }
        val fields = HubJson.parseToJsonElement(payload).jsonObject
        require(fields.keys == setOf("headline", "bio", "specialities", "learning_notes", "path")) { "Review the complete profile fields" }
        return authed("/v1/admin/traders/$id", "PATCH", payload.toRequestBody(jsonType), refreshOn401 = false)
    }
    suspend fun removeTraderAvatar(id: Long): String {
        require(id > 0) { "Invalid trader identity" }
        return authed("/v1/admin/traders/$id/avatar", "DELETE", refreshOn401 = false)
    }

    private fun scriptPlainText(value: String, limit: Int): Boolean =
        value.codePointCount(0, value.length) <= limit && value.none {
            it.isISOControl() || it == '\u200e' || it == '\u200f' || it in '\u202a'..'\u202e' || it in '\u2066'..'\u2069'
        }

    suspend fun scriptCatalogue(scope: String, query: String): String {
        require(scope in setOf("all", "mine", "installed") && query.codePointCount(0,query.length) <= 100)
        return authed("/v1/scripts?scope=$scope&q=${seg(query)}")
    }
    suspend fun scriptDetail(id: Long): String { require(id > 0); return authed("/v1/scripts/$id") }
    suspend fun saveScript(id: Long?, payload: String): String {
        require(id == null || id > 0)
        val fields=HubJson.parseToJsonElement(payload).jsonObject
        require(payload.toByteArray(Charsets.UTF_8).size <= 2*1024*1024 && fields.keys.all { it in setOf("name","description","source","visibility") })
        if(id==null) require(fields.keys.containsAll(setOf("name","source")))
        fields["source"]?.jsonPrimitive?.let { require(it.isString && it.content.toByteArray(Charsets.UTF_8).size <= 65536) }
        fields["name"]?.jsonPrimitive?.let { require(it.isString && it.content.isNotBlank() && it.content.codePointCount(0,it.content.length) <= 60) }
        fields["description"]?.jsonPrimitive?.let { require(it.isString && it.content.codePointCount(0,it.content.length) <= 500) }
        fields["visibility"]?.jsonPrimitive?.let { require(it.isString && it.content in setOf("private","brand","followers","public")) }
        return authed(id?.let { "/v1/scripts/$it" } ?: "/v1/scripts",if(id==null)"POST" else "PATCH",payload.toRequestBody(jsonType),refreshOn401=false)
    }
    suspend fun deleteScript(id: Long): String { require(id>0);return authed("/v1/scripts/$id","DELETE",refreshOn401=false) }
    suspend fun forkScript(id: Long): String { require(id>0);return authed("/v1/scripts/$id/fork","POST","{}".toRequestBody(jsonType),refreshOn401=false) }
    suspend fun installScript(id: Long,payload: String): String {
        require(id>0 && payload.toByteArray(Charsets.UTF_8).size <= 32768)
        val fields=HubJson.parseToJsonElement(payload).jsonObject;require(fields.keys==setOf("inputs"))
        val inputs=fields.getValue("inputs").jsonObject;require(inputs.size<=32 && inputs.toString().toByteArray(Charsets.UTF_8).size<=4096)
        inputs.forEach { (key, value) ->
            require(scriptPlainText(key, 40))
            val primitive = value as? kotlinx.serialization.json.JsonPrimitive ?: error("Invalid script input")
            require(primitive !is JsonNull)
            if (primitive.isString) require(scriptPlainText(primitive.content, 40))
            else require(primitive.content == "true" || primitive.content == "false" || primitive.content.toDoubleOrNull()?.isFinite() == true)
        }
        return authed("/v1/scripts/$id/install","PUT",payload.toRequestBody(jsonType),refreshOn401=false)
    }
    suspend fun uninstallScript(id: Long): String { require(id>0);return authed("/v1/scripts/$id/install","DELETE",refreshOn401=false) }

    /** A signed-in call. A 401 refreshes the session once and repeats the call. */
    private suspend fun authed(path: String, method: String = "GET", body: RequestBody? = null, tenant: String? = null, refreshOn401: Boolean = true): String {
        val a = auth ?: throw HubError.signedOut("Sign in to use your account")
        val nonce = a.reviewSessionNonce
        val member = (a.state.value as? HubAuthState.SignedIn)?.userId ?: throw HubError.signedOut("Sign in to use your account")
        fun requireSession() {
            if (a.reviewSessionNonce != nonce || (a.state.value as? HubAuthState.SignedIn)?.userId != member) throw HubError.signedOut("The reviewed member session changed. Refresh before trying again")
        }
        val token = a.accessToken()
        requireSession()
        return try {
            execute(request(path, method, body, token, tenant)).also { requireSession() }
        } catch (e: HubError) {
            if (!e.unauthorized || !refreshOn401) throw e
            requireSession()
            val refreshed = a.forceRefresh(token)
            requireSession()
            execute(request(path, method, body, refreshed, tenant)).also { requireSession() }
        }
    }

    private suspend fun authedJson(path: String, method: String, body: JsonElement): String =
        authed(path, method, body.toString().toRequestBody(jsonType))

    private fun <T> decode(s: KSerializer<T>, text: String): T = HubJson.decodeFromString(s, text)
    private fun <T> field(s: KSerializer<T>, text: String, key: String): T =
        HubJson.decodeFromJsonElement(s, HubJson.parseToJsonElement(text).jsonObject[key] ?: throw HubError(0, "the server's answer had no $key"))

    // ---- public ------------------------------------------------------------

    suspend fun brand(tenant: String): HubBrand = decode(HubBrand.serializer(), public("/v1/tenants/${seg(tenant)}"))

    /** The logo image, or null when the brand has none. */
    suspend fun logo(path: String): ByteArray? = withContext(Dispatchers.IO) {
        runCatching {
            http.newCall(Request.Builder().url(url(path)).build()).execute().use { r ->
                if (r.isSuccessful) r.body?.bytes()?.takeIf { it.size <= 512 * 1024 } else null
            }
        }.getOrNull()
    }

    suspend fun login(tenant: String, email: String, password: String, device: String): HubSignIn {
        val text = public("/v1/auth/login", "POST", buildJsonObject {
            put("tenant", tenant); put("email", email.trim()); put("password", password); put("device", device)
        })
        val body = HubJson.parseToJsonElement(text).jsonObject
        return if (body["mfa_required"]?.jsonPrimitive?.content == "true") HubSignIn.NeedsCode(decode(HubChallenge.serializer(), text))
        else HubSignIn.Done(decode(HubTokens.serializer(), text))
    }

    /** Answers a sign-in's second step: [method] is "totp", "email" or "recovery". */
    suspend fun answer(challenge: HubChallenge, method: String, code: String): HubTokens =
        decode(HubTokens.serializer(), public("/v1/auth/mfa", "POST", buildJsonObject {
            put("mfa_token", challenge.token); put("method", method); put("code", code.trim())
        }))

    suspend fun emailSignInCode(challenge: HubChallenge) {
        public("/v1/auth/mfa/email", "POST", buildJsonObject { put("mfa_token", challenge.token) })
    }

    /** Mails a reset code when the email has a login; answers the same either way. */
    suspend fun forgot(tenant: String, email: String) {
        public("/v1/auth/forgot", "POST", buildJsonObject { put("tenant", tenant); put("email", email.trim()) })
    }

    suspend fun reset(tenant: String, email: String, code: String, password: String) {
        public("/v1/auth/reset", "POST", buildJsonObject {
            put("tenant", tenant); put("email", email.trim()); put("code", code.trim()); put("password", password)
        })
    }

    suspend fun register(tenant: String, email: String, password: String, name: String, device: String, whatsapp: String = "", telegram: String = ""): HubTokens =
        decode(HubTokens.serializer(), public("/v1/auth/register", "POST", buildJsonObject {
            put("tenant", tenant); put("email", email.trim()); put("password", password); put("name", name.trim()); put("device", device)
            put("whatsapp", whatsapp.trim()); put("telegram", telegram.trim())
        }))

    suspend fun refresh(refreshToken: String, attemptId: String? = null): HubTokens =
        decode(HubTokens.serializer(), public("/v1/auth/refresh", "POST", buildJsonObject {
            put("refresh_token", refreshToken)
            if (!attemptId.isNullOrBlank()) put("attempt_id", attemptId)
        }))

    suspend fun logout(refreshToken: String) {
        public("/v1/auth/logout", "POST", buildJsonObject { put("refresh_token", refreshToken) })
    }

    // ---- the signed-in user's own things -------------------------------------

    suspend fun capabilities(): HubCapabilities = decode(HubCapabilities.serializer(), authed("/v1/me/capabilities"))

    suspend fun changePassword(current: String, new: String) {
        authedJson("/v1/me/password", "POST", buildJsonObject { put("current", current); put("new", new) })
    }

    /** UK GDPR: everything the hub holds about me, as the hub's JSON (docs/DATA_RETENTION.md). */
    suspend fun myData(): String = authed("/v1/me/data")

    /** UK GDPR: erase my account. [confirm] is the word the hub asks for ("DELETE"). */
    suspend fun deleteMyAccount(password: String, confirm: String) {
        authedJson("/v1/me/delete", "POST", buildJsonObject { put("password", password); put("confirm", confirm.trim()) })
    }

    /** Staff (users.manage): a subject-access request, as the hub's JSON. */
    suspend fun userData(userId: Long): String = authed("/v1/admin/users/$userId/data")

    /** Staff (users.manage): erase a user of this brand. */
    suspend fun eraseUser(userId: Long) {
        authedJson("/v1/admin/users/$userId/erase", "POST", buildJsonObject { put("confirm", "ERASE") })
    }

    /** Staff: email a user a password reset code. */
    suspend fun sendReset(userId: Long) { authed("/v1/admin/users/$userId/send-reset", "POST", "{}".toRequestBody(jsonType)) }

    /** Staff: turn off a user's two-step sign-in (a lost phone). */
    suspend fun resetTwoStep(userId: Long) { authed("/v1/admin/users/$userId/reset-2fa", "POST", "{}".toRequestBody(jsonType)) }

    suspend fun security(): HubSecurity = decode(HubSecurity.serializer(), authed("/v1/me/security"))

    suspend fun startAuthenticator(password: String): HubTotpSetup =
        decode(HubTotpSetup.serializer(), authedJson("/v1/me/security/totp/start", "POST", buildJsonObject { put("password", password) }))

    /** Recovery codes when this is the first second factor, to show once. */
    suspend fun confirmAuthenticator(code: String): List<String>? =
        decode(HubRecoveryCodes.serializer(), authedJson("/v1/me/security/totp/confirm", "POST", buildJsonObject { put("code", code.trim()) })).codes

    suspend fun startEmailCodes(password: String) {
        authedJson("/v1/me/security/email/start", "POST", buildJsonObject { put("password", password) })
    }

    suspend fun confirmEmailCodes(code: String): List<String>? =
        decode(HubRecoveryCodes.serializer(), authedJson("/v1/me/security/email/confirm", "POST", buildJsonObject { put("code", code.trim()) })).codes

    /** [method] "totp" or "email". */
    suspend fun turnOff(password: String, method: String) {
        authedJson("/v1/me/security/off", "POST", buildJsonObject { put("password", password); put("method", method) })
    }

    suspend fun newRecoveryCodes(password: String): List<String> =
        decode(HubRecoveryCodes.serializer(), authedJson("/v1/me/security/recovery-codes", "POST", buildJsonObject { put("password", password) })).codes.orEmpty()

    /** Tokens this member gave to their own AI assistants. */
    suspend fun accessTokens(): List<HubAccessToken> =
        field(ListSerializer(HubAccessToken.serializer()), authed("/v1/me/access-tokens"), "tokens")

    /** The new token's secret, to show once. */
    suspend fun createAccessToken(password: String, name: String, scopes: List<String>, days: Int): String =
        field(kotlinx.serialization.serializer<String>(), authedJson("/v1/me/access-tokens", "POST", buildJsonObject {
            put("password", password)
            put("name", name)
            put("scopes", JsonArray(scopes.map { JsonPrimitive(it) }))
            put("days", days)
        }), "token")

    suspend fun deleteAccessToken(id: Long) { authed("/v1/me/access-tokens/$id", "DELETE") }

    /** Computers of this member's own whose AI answers here. */
    suspend fun ownComputers(): List<OwnComputer> =
        field(ListSerializer(OwnComputer.serializer()), authed("/v1/me/computers"), "computers")

    /** Which computer is showing this code, to check before saying yes. */
    suspend fun lookOwnComputer(code: String): PairingComputer =
        decode(PairingComputer.serializer(), authedJson("/v1/me/computers/look", "POST", buildJsonObject { put("code", code) }))

    suspend fun pairOwnComputer(code: String, password: String) {
        authedJson("/v1/me/computers/pair", "POST", buildJsonObject { put("code", code); put("password", password) })
    }

    suspend fun removeOwnComputer(id: Long) { require(id > 0); authed("/v1/me/computers/$id", "DELETE") }

    suspend fun askOwnComputer(id: Long, op: String, args: JsonObject = JsonObject(emptyMap())): String {
        require(id > 0)
        return authedJson("/v1/me/computers/$id/ask", "POST", buildJsonObject { put("op", op); put("args", args) })
    }

    suspend fun ownComputerThreads(id: Long): List<ComputerThread> =
        decode(ComputerThreads.serializer(), askOwnComputer(id, "threads")).threads

    suspend fun newOwnComputerThread(id: Long, model: String?, provider: String? = null, effort: String? = null): String =
        decode(ComputerNewThread.serializer(), askOwnComputer(id, "new", buildJsonObject {
            provider?.takeIf { it.isNotBlank() }?.let { put("provider", it) }
            model?.takeIf { it.isNotBlank() }?.let { put("model", it) }
            effort?.takeIf { it.isNotBlank() }?.let { put("effort", it) }
        })).id

    /** Waits up to [wait] seconds for something new. */
    suspend fun ownComputerEvents(id: Long, thread: String, after: Long, liveLen: Long, running: Boolean, wait: Int = 10): ComputerEvents =
        decode(ComputerEvents.serializer(), askOwnComputer(id, "events", buildJsonObject {
            put("thread", thread); put("after_seq", after); put("live_len", liveLen); put("running", running); put("wait", wait)
        }))

    suspend fun accounts(): List<HubAccount> = field(ListSerializer(HubAccount.serializer()), authed("/v1/accounts"), "accounts")

    /** Registers login, server, broker and mode. The MT5 password is not part of [NewHubAccount] and never sent. */
    suspend fun addAccount(account: NewHubAccount): HubAccount =
        field(HubAccount.serializer(), authedJson("/v1/accounts", "POST", HubJson.encodeToJsonElement(NewHubAccount.serializer(), account)), "account")

    suspend fun deleteAccount(id: Long) { authed("/v1/accounts/$id", "DELETE") }

    /** The native connection bundle for one of your accounts, as text for `ConnectionConfig.importNative`. */
    suspend fun nativeProfile(accountId: Long): String = authed("/v1/accounts/$accountId/native-profile")

    /** Read one account's 2-way synced configuration from the hub database. */
    suspend fun accountConfig(accountId: Long): AccountConfigSnapshot {
        require(accountId > 0) { "Invalid account id" }
        return field(AccountConfigSnapshot.serializer(), authed("/v1/accounts/$accountId/config"), "config")
    }

    /** Cross-platform 2-way synced chart workspace (saved views, layouts, indicators). */
    suspend fun chartWorkspaceJson(): String = authed("/v1/me/chart-workspace")

    suspend fun putChartWorkspaceJson(baseVersion: Long?, workspace: JsonObject): String {
        val body = buildJsonObject {
            if (baseVersion != null) put("base_version", baseVersion)
            put("workspace", workspace)
        }
        return authedJson("/v1/me/chart-workspace", "PUT", body)
    }

    /** Whether this user allows closed trades in strictly anonymised platform statistics. */
    suspend fun getStatsConsent(): Boolean {
        val raw = authed("/v1/me/stats-consent")
        val obj = HubJson.parseToJsonElement(raw).jsonObject
        return obj["share_anonymized_stats"]?.jsonPrimitive?.booleanOrNull ?: true
    }

    suspend fun setStatsConsent(enabled: Boolean): Boolean {
        val body = buildJsonObject { put("share_anonymized_stats", enabled) }
        val raw = authedJson("/v1/me/stats-consent", "PUT", body)
        val obj = HubJson.parseToJsonElement(raw).jsonObject
        return obj["share_anonymized_stats"]?.jsonPrimitive?.booleanOrNull ?: enabled
    }

    /**
     * Save one account's 2-way synced configuration with optimistic locking.
     * Returns [AccountConfigPutResult.Conflict] with the newer server snapshot on HTTP 409.
     */
    suspend fun putAccountConfig(
        accountId: Long,
        baseVersion: Long?,
        settings: JsonObject,
        rulebook: JsonArray? = null,
        note: String? = null,
    ): AccountConfigPutResult {
        require(accountId > 0) { "Invalid account id" }
        val payload = buildJsonObject {
            if (baseVersion != null) put("base_version", baseVersion)
            put("settings", settings)
            if (rulebook != null) put("rulebook", rulebook)
            if (note != null) put("note", note)
            put("source", "client")
        }
        val session = auth ?: throw HubError.signedOut("Sign in to sync account settings")
        val token = session.accessToken()
        val req = request("/v1/accounts/$accountId/config", "PUT", payload.toString().toRequestBody(jsonType), token, null)
        return withContext(Dispatchers.IO) {
            try {
                http.newCall(req).execute().use { r ->
                    val body = r.body?.string().orEmpty()
                    when (r.code) {
                        in 200..299 -> AccountConfigPutResult.Saved(field(AccountConfigSnapshot.serializer(), body, "config"))
                        409 -> {
                            val current = runCatching { field(AccountConfigSnapshot.serializer(), body, "current") }.getOrNull()
                                ?: throw HubError(409, errorText(body, 409))
                            AccountConfigPutResult.Conflict(current)
                        }
                        else -> throw HubError(r.code, errorText(body, r.code))
                    }
                }
            } catch (e: HubError) {
                throw e
            } catch (_: IOException) {
                throw HubError(0, "could not reach the server")
            }
        }
    }

    suspend fun channels(): List<HubChannel> = field(ListSerializer(HubChannel.serializer()), authed("/v1/channels"), "channels")

    /** Chart history from the brand's desk, the same bars as the broker's. */
    suspend fun marketBars(symbol: String, tf: String, count: Int, before: Long? = null): List<com.golddesk.mobile.data.CoreBar> =
        decode(ListSerializer(com.golddesk.mobile.data.CoreBar.serializer()),
            authed("/v1/market/bars?symbol=${seg(symbol)}&tf=${seg(tf)}&count=$count" + (before?.let { "&before=$it" } ?: "")))

    /** Public read-only reference bars for Guest / Paper Chart mode before sign-in or MT5 login. */
    suspend fun publicMarketBars(symbol: String, tf: String, count: Int, before: Long? = null): List<com.golddesk.mobile.data.CoreBar> =
        decode(ListSerializer(com.golddesk.mobile.data.CoreBar.serializer()),
            public("/v1/public/market/bars?symbol=${seg(symbol)}&tf=${seg(tf)}&count=${count.coerceIn(1, 500)}" + (before?.let { "&before=$it" } ?: "")))

    /** Your name, WhatsApp, and Telegram username; null fields stay as they are. */
    suspend fun updateProfile(name: String? = null, whatsapp: String? = null, telegram: String? = null): HubUser =
        field(HubUser.serializer(), authedJson("/v1/me/profile", "PATCH", buildJsonObject {
            name?.let { put("name", it) }
            whatsapp?.let { put("whatsapp", it) }
            telegram?.let { put("telegram", it) }
        }), "user")

    /** A one-time t.me link that ties your Telegram account to this login. */
    suspend fun telegramLink(): String =
        HubJson.parseToJsonElement(authed("/v1/me/telegram/link", "POST")).jsonObject["url"]?.jsonPrimitive?.content
            ?: throw HubError(0, "the server's answer had no link")

    /** RN transport identities remain exact decimal strings instead of rounded JS numbers. */
    suspend fun uploadJournalImage(entry:Long,image:JournalScreenshot):String {
        require(entry>0)
        return journalResponse(authed("/v1/me/journal/$entry/images","POST",image.bytes.toRequestBody(image.mime.toMediaType()),refreshOn401=false))
    }
    suspend fun journalImage(owner:Long?,id:Long):JournalScreenshot {
        require(id>0&&(owner==null||owner>0))
        val path=if(owner==null)"/v1/me/journal/images/$id" else "/v1/journals/$owner/images/$id"
        return JournalScreenshot(image(path,JournalScreenshot.MAX_BYTES,forceFresh=true))
    }

    private fun journalResponse(raw: String): String {
        val identityKeys=setOf("id","account","ticket","entry_id","before_id","deleted")
        fun normalize(value: JsonElement): JsonElement = when(value) {
            is JsonArray -> JsonArray(value.map(::normalize))
            is JsonObject -> JsonObject(value.mapValues { (key,item) ->
                if(key in identityKeys && item is JsonPrimitive && item != JsonNull) {
                    val exact=item.longOrNull ?: throw HubError(0,"Invalid journal identity.")
                    JsonPrimitive(exact.toString())
                } else normalize(item)
            })
            else -> value
        }
        return try { normalize(HubJson.parseToJsonElement(raw)).toString() }
        catch(_:Exception) {throw HubError(0,"The private journal response could not be read. No request is replayed.")}
    }
    suspend fun readJournal(kind:String,id:String,query:String):String {
        val key=if(id.isEmpty())null else id.toLongOrNull()?.takeIf {it>0 && it.toString()==id}
            ?: throw HubError(400,"Invalid journal identity.")
        val path=when(kind) {
            "list" -> "/v1/me/journal"
            "summary" -> "/v1/me/journal/summary"
            "accounts" -> "/v1/me/journal/accounts"
            "shares" -> "/v1/me/journal/shares"
            "entry" -> "/v1/me/journal/${key ?: throw HubError(400,"An entry is required.")}"
            "shared" -> "/v1/journals/${key ?: throw HubError(400,"An owner is required.")}"
            else -> throw HubError(400,"Invalid journal read.")
        }
        val allowed=setOf("account","from","to","tag","setup","source","before_ms","before_id","limit","tz","by")
        val url=(base+path+if(query.isEmpty())"" else "?$query").toHttpUrl()
        require(query.length<=4096 && url.queryParameterNames.all {it in allowed && url.queryParameterValues(it).size==1}) {"Invalid journal filters."}
        return journalResponse(authed(path+if(query.isEmpty())"" else "?$query"))
    }
    suspend fun writeJournal(kind:String,id:String,payload:String):String {
        require(payload.toByteArray(Charsets.UTF_8).size<=2*1024*1024) {"Journal body too large."}
        val body=HubJson.parseToJsonElement(payload).jsonObject
        val key=if(id.isEmpty())null else id.toLongOrNull()?.takeIf {it>0 && it.toString()==id}
            ?: throw HubError(400,"Invalid journal identity.")
        val notes=setOf("setup","result","mindset_before","mindset_after","emotions","notes","tags")
        val trade=setOf("account","symbol","side","lots","open_price","close_price","stop_loss","take_profit","opened_ms","closed_ms","profit","origin")
        val method:String;val path:String;val allowed:Set<String>
        when(kind) {
            "create" -> {require(key==null);method="POST";path="/v1/me/journal";allowed=notes+trade}
            "edit" -> {method="PATCH";path="/v1/me/journal/${key ?: throw HubError(400,"An entry is required.")}";allowed=notes+trade}
            "delete" -> {method="DELETE";path="/v1/me/journal/${key ?: throw HubError(400,"An entry is required.")}";allowed=emptySet()}
            "removeImage" -> {method="DELETE";path="/v1/me/journal/images/${key ?: throw HubError(400,"An image is required.")}";allowed=emptySet()}
            "balance" -> {method="PUT";path="/v1/me/journal/accounts/${key ?: throw HubError(400,"An account is required.")}";allowed=setOf("starting_balance","currency")}
            "removeBalance" -> {method="DELETE";path="/v1/me/journal/accounts/${key ?: throw HubError(400,"An account is required.")}";allowed=emptySet()}
            "share","unshare" -> {method=if(kind=="share")"PUT" else "DELETE";path="/v1/me/journal/shares/${key ?: throw HubError(400,"A member is required.")}";allowed=emptySet()}
            else -> throw HubError(400,"Invalid journal write.")
        }
        require(body.keys.all {it in allowed}) {"Unknown journal fields."}
        body["account"]?.takeIf {it!=JsonNull}?.let {require(it is JsonPrimitive && !it.isString && (it.longOrNull ?: 0)>0) {"Invalid account identity."}}
        return journalResponse(authed(path,method,body.toString().toRequestBody(jsonType),refreshOn401=false))
    }

    private fun memberCrmResponse(text: String): String {
      try {
        fun member(value: JsonElement): JsonElement {
            if (value is JsonNull) return value
            val fields = value.jsonObject.toMutableMap()
            for (key in listOf("id")) fields[key]?.let { if (it !is JsonNull) fields[key] = JsonPrimitive(it.jsonPrimitive.content) }
            fields["accounts"]?.let { rows -> fields["accounts"] = JsonArray(rows.jsonArray.map { account ->
                val values=account.jsonObject.toMutableMap()
                for(key in listOf("id","user_id","login")) values[key]?.let { values[key]=JsonPrimitive(it.jsonPrimitive.content) }
                JsonObject(values)
            }) }
            return JsonObject(fields)
        }
        val fields=HubJson.parseToJsonElement(text).jsonObject.toMutableMap()
        fields["members"]?.let { fields["members"]=JsonArray(it.jsonArray.map(::member)) }
        for(key in listOf("member","user")) fields[key]?.let { fields[key]=member(it) }
        return JsonObject(fields).toString()
      } catch (_: RuntimeException) {
        throw HubError(0, "The member response could not be read. Read the current roster; no request is replayed.")
      }
    }

    suspend fun memberCrmList(query: String): String = memberCrmResponse(authed("/v1/admin/members?q=${seg(query)}"))
    suspend fun saveMemberCrm(id: Long?, payload: String): String {
        require(id == null || id > 0)
        require(payload.toByteArray(Charsets.UTF_8).size <= 2*1024*1024)
        val fields=HubJson.parseToJsonElement(payload).jsonObject
        val allowed=if(id==null)setOf("name","email","whatsapp","telegram","accounts") else setOf("name","whatsapp","telegram")
        require(fields.keys.all { it in allowed } && fields["name"]?.jsonPrimitive?.isString==true && fields.getValue("name").jsonPrimitive.content.isNotBlank())
        for(key in listOf("email","whatsapp","telegram")) fields[key]?.let { require(it.jsonPrimitive.isString) }
        fields["accounts"]?.let { rows -> require(rows.jsonArray.all { !it.jsonPrimitive.isString && it.jsonPrimitive.content.toLongOrNull()?.let { number -> number>0 }==true }) }
        return memberCrmResponse(authed(id?.let {"/v1/admin/members/$it"} ?: "/v1/admin/members",if(id==null)"POST" else "PATCH",payload.toRequestBody(jsonType),refreshOn401=false))
    }
    suspend fun memberCrmTransition(id: Long, action: String): String {
        require(id>0 && action in setOf("remove","restore"))
        return authed("/v1/admin/members/$id/$action","POST",emptyBody(),refreshOn401=false)
    }

    suspend fun members(query: String = ""): List<HubMember> =
        field(ListSerializer(HubMember.serializer()), authed("/v1/admin/members?q=${seg(query)}"), "members")

    /** Add a member by hand. Returns their temporary password, when a login was made with an email. */
    suspend fun addMember(name: String, email: String, whatsapp: String, telegram: String, accounts: List<Long>): String? {
        val text = authed("/v1/admin/members", "POST", buildJsonObject {
            put("name", name.trim()); put("email", email.trim()); put("whatsapp", whatsapp.trim()); put("telegram", telegram.trim())
            put("accounts", kotlinx.serialization.json.JsonArray(accounts.map { kotlinx.serialization.json.JsonPrimitive(it) }))
        }.toString().toRequestBody(jsonType), refreshOn401=false)
        return HubJson.parseToJsonElement(text).jsonObject["temporary_password"]?.jsonPrimitive?.contentOrNull
    }

    suspend fun updateMember(id: Long, name: String, whatsapp: String, telegram: String) {
        authed("/v1/admin/members/$id", "PATCH", buildJsonObject {
            put("name", name.trim()); put("whatsapp", whatsapp.trim()); put("telegram", telegram.trim())
        }.toString().toRequestBody(jsonType), refreshOn401=false)
    }

    suspend fun removeMember(id: Long) { authed("/v1/admin/members/$id/remove", "POST", emptyBody(), refreshOn401=false) }
    suspend fun restoreMember(id: Long) { authed("/v1/admin/members/$id/restore", "POST", emptyBody(), refreshOn401=false) }

    suspend fun me(): HubUser = field(HubUser.serializer(), authed("/v1/me"), "user")

    suspend fun bot(): HubBot = decodeHubBot(authed("/v1/admin/telegram"))
    suspend fun saveBot(action: HubBotTokenAction, token: String, groups: List<HubBotGroup>, expectedVersion: Long): HubBot {
        require(expectedVersion >= 0) { "Review the current Telegram configuration" }
        val reply = decodeHubBot(authedJson("/v1/admin/telegram?expected_version=$expectedVersion", "PUT", botWriteBody(action, token, groups)))
        return confirmBotWrite(reply, action, groups, expectedVersion)
    }

    suspend fun channelRecords(days: Int = 30): List<HubChannelRecord> =
        field(ListSerializer(HubChannelRecord.serializer()), authed("/v1/channels/records?days=$days"), "records")

    /** Every backtested Telegram trader of the channels you may see; archived ones flagged. */
    suspend fun telegramTraders(): com.golddesk.mobile.data.TelegramTraderList =
        com.golddesk.mobile.data.TelegramTraderList.parse(authed("/v1/telegram-traders"))

    /** Owners only; anyone else gets a 403. */
    suspend fun services(): List<HubService> = field(ListSerializer(HubService.serializer()), authed("/v1/platform/status"), "services")

    suspend fun signals(since: Long, limit: Int = 100): HubSignalPage =
        decode(HubSignalPage.serializer(), authed("/v1/signals?since=${since.coerceAtLeast(0)}&limit=$limit"))

    suspend fun pushConfig(): HubPushConfig = decode(HubPushConfig.serializer(), authed("/v1/push/config"))

    /** UnifiedPush: the distributor's endpoint and the Web Push keys the connector made. */
    /** This phone's timings for the last minute (`POST /v1/me/speed`). */
    suspend fun speedReport(report: JsonElement) { authedJson("/v1/me/speed", "POST", report) }

    /** Typical and worst timings across phones: owners only. */
    suspend fun speed(hours: Int = 1): List<HubSpeed> = field(ListSerializer(HubSpeed.serializer()), authed("/v1/platform/speed?hours=$hours"), "summaries")

    suspend fun registerWebPush(endpoint: String, p256dh: String, authSecret: String): Long =
        HubJson.parseToJsonElement(authedJson("/v1/devices", "POST", buildJsonObject {
            put("kind", "webpush"); put("endpoint", endpoint); put("p256dh", p256dh); put("auth", authSecret)
        })).jsonObject["id"]?.jsonPrimitive?.content?.toLongOrNull() ?: 0

    /** This phone's push registration off the hub (`DELETE /v1/devices/:id`), before signing out. */
    suspend fun deleteDevice(id: Long) { authed("/v1/devices/$id", "DELETE") }

    // ---- brand administration (docs/HUB.md, /v1/admin) -------------------------

    suspend fun adminUsers(query: String = ""): List<HubUser> =
        field(ListSerializer(HubUser.serializer()), authed("/v1/admin/users?q=${java.net.URLEncoder.encode(query, "UTF-8")}"), "users")

    suspend fun adminRoles(): List<HubRole> = field(ListSerializer(HubRole.serializer()), authed("/v1/admin/roles"), "roles")

    suspend fun changeRole(operation: String, key: String, payload: String) {
        require(key.matches(Regex("[a-z0-9_]{2,40}"))) { "Invalid role key" }
        require(payload.length <= 16000) { "Role request is too large" }
        val body = HubJson.parseToJsonElement(payload).jsonObject
        val method = when (operation) { "create" -> "POST"; "update" -> "PATCH"; "delete" -> "DELETE"; else -> error("Invalid role operation") }
        val path = if (operation == "create") "/v1/admin/roles" else "/v1/admin/roles/$key"
        if (operation == "create") require(body["key"]?.jsonPrimitive?.content == key) { "Role key mismatch" }
        authedJson(path, method, body)
    }

    suspend fun setRole(userId: Long, role: String): HubUser =
        field(HubUser.serializer(), authedJson("/v1/admin/users/$userId/role", "PUT", buildJsonObject { put("role", role) }), "user")

    suspend fun grants(userId: Long): HubGrants = decode(HubGrants.serializer(), authed("/v1/admin/users/$userId/grants"))

    suspend fun setGrant(userId: Long, channelId: Long, allow: Boolean) {
        authedJson("/v1/admin/users/$userId/grants/$channelId", "PUT", buildJsonObject { put("allow", allow) })
    }

    suspend fun removeGrant(userId: Long, channelId: Long) { authed("/v1/admin/users/$userId/grants/$channelId", "DELETE") }

    suspend fun brokerProfilesJson(): String = authed("/v1/admin/native-profiles")
    suspend fun importBrokerProfile(payload: String, updatedMs: String): String {
        val reviewed = updatedMs.toLongOrNull()
        require(updatedMs == "absent" || reviewed != null && reviewed >= 0 && reviewed.toString() == updatedMs) { "Invalid import replacement review" }
        val query = if (updatedMs == "absent") "expect_absent=true" else "expected_updated_ms=$updatedMs"
        return authedJson("/v1/admin/native-profiles?$query", "POST", HubJson.parseToJsonElement(payload).jsonObject)
    }
    suspend fun deleteBrokerProfile(server: String, updatedMs: String): String {
        require(server.isNotEmpty() && server.length <= 127 && server.none { it.isISOControl() }) { "Invalid broker server" }
        val reviewed = updatedMs.toLongOrNull()
        require(reviewed != null && reviewed >= 0 && reviewed.toString() == updatedMs) { "Invalid profile review timestamp" }
        val pathServer = seg(server).replace("+", "%20")
        return authed("/v1/admin/native-profiles/$pathServer?expected_updated_ms=$updatedMs", "DELETE")
    }
    suspend fun operationsJson(hours: Int): String {
        require(hours in listOf(1, 6, 24, 168)) { "Invalid speed window" }
        val status = HubJson.parseToJsonElement(authed("/v1/platform/status"))
        val speed = HubJson.parseToJsonElement(authed("/v1/platform/speed?hours=$hours"))
        return buildJsonObject { put("status", status); put("speed", speed) }.toString()
    }
    suspend fun telemetryStatusJson(): String = authed("/v1/admin/telemetry/status")
    suspend fun platformAuditJson(limit: Int = 20): String = authed("/v1/platform/audit?limit=${limit.coerceIn(1, 100)}")
    suspend fun platformDiagnosticsJson(hours: Int = 24, limit: Int = 40, query: String = ""): String {
        val qPart = if (query.isBlank()) "" else "&q=${seg(query.trim())}"
        return authed("/v1/platform/diagnostics?hours=${hours.coerceIn(1, 168)}&limit=${limit.coerceIn(1, 200)}$qPart")
    }

    suspend fun adminAccounts(): List<HubAccount> =
        field(ListSerializer(HubAccount.serializer()), authed("/v1/admin/accounts"), "accounts")

    suspend fun adminChannels(): List<HubOffer> = field(ListSerializer(HubOffer.serializer()), authed("/v1/admin/channels"), "channels")

    /** Allow or forbid trailing stops on one of the brand's channels (capability `channels.trailing`). */
    suspend fun setChannelTrailing(channelId: Long, allowed: Boolean) {
        authedJson("/v1/admin/channels/$channelId/trailing", "PUT", buildJsonObject { put("trailing_allowed", allowed) })
    }

    suspend fun audit(before: Long? = null, limit: Int = 100): List<HubAuditRow> =
        field(ListSerializer(HubAuditRow.serializer()), authed("/v1/admin/audit?limit=$limit" + (before?.let { "&before=$it" } ?: "")), "audit")

    suspend fun platformAudit(before: Long? = null): List<HubAuditRow> =
        field(ListSerializer(HubAuditRow.serializer()), authed("/v1/platform/audit?limit=100" + (before?.let { "&before=$it" } ?: "")), "audit")

    suspend fun updateBranding(name: String? = null, accent: String? = null): HubTenant =
        field(HubTenant.serializer(), authedJson("/v1/admin/branding", "PATCH", buildJsonObject {
            name?.let { put("name", it) }; accent?.let { put("accent", it) }
        }), "tenant")

    /** PNG, JPEG or WebP, 256 KB or less; the hub checks the bytes, not the name. */
    suspend fun putLogo(bytes: ByteArray, contentType: String) {
        authed("/v1/admin/branding/logo", "PUT", bytes.toRequestBody(contentType.toMediaType()))
    }

    // ---- shared chart markup (docs/HUB.md, Shared chart markup) -----------------
    // Only markup goes up: the bodies below are built field by field, and the
    // hub refuses any field it does not know.

    private fun emptyBody(): RequestBody = "{}".toRequestBody(jsonType)

    /** `/v1/me` whole: the user with their provider flag, and the brand with its switches. */
    suspend fun meWithBrand(): HubMe = decode(HubMe.serializer(), authed("/v1/me"))

    /** `GET /v1/market-info`: the company behind [symbol], from its public filings. */
    suspend fun marketInfo(symbol: String): com.golddesk.mobile.data.MarketInfo =
        decode(com.golddesk.mobile.data.MarketInfo.serializer(), authed("/v1/market-info?symbol=${seg(symbol)}"))

    /** `GET /v1/orderflow` as text: `{"enabled":bool,"symbols":[...]}` (docs/ORDERFLOW.md, Hub interface). */
    suspend fun orderflow(): String = authed("/v1/orderflow")

    /**
     * `GET /v1/orderflow/history` as text, `{"frames":[...],"truncated":bool}`:
     * past frames for scrolling back and market replay (docs/ORDERFLOW.md).
     */
    suspend fun orderflowHistory(sym: String, fromMs: Long, toMs: Long, venues: String, kinds: String, res: Int): String =
        authed("/v1/orderflow/history?sym=${seg(sym)}&from=$fromMs&to=$toMs&venues=${seg(venues)}&kinds=${seg(kinds)}&res=$res")

    /** Charts I may see, mine included; [symbol] narrows it to one market. */
    suspend fun charts(symbol: String? = null): List<HubChart> =
        field(ListSerializer(HubChart.serializer()), authed("/v1/charts" + (symbol?.let { "?symbol=${seg(it)}" } ?: "")), "charts")

    /** A chart and all its drawings at one version. */
    suspend fun chart(id: Long): HubMarkup = decode(HubMarkup.serializer(), authed("/v1/charts/$id"))

    suspend fun createChart(symbol: String, timeframe: String, visibility: ChartVisibility, live: Boolean): HubChart =
        field(HubChart.serializer(), authedJson("/v1/charts", "POST", buildJsonObject {
            put("symbol", symbol); put("timeframe", timeframe); put("visibility", visibility.wire); put("live", live)
        }), "chart")

    /** Changes only what is given. */
    suspend fun updateChart(id: Long, expectedVersion: Long, visibility: ChartVisibility? = null, live: Boolean? = null, timeframe: String? = null): HubChart =
        field(HubChart.serializer(), authedJson("/v1/charts/$id?expected_version=${chartVersion(expectedVersion)}", "PATCH", buildJsonObject {
            visibility?.let { put("visibility", it.wire) }
            live?.let { put("live", it) }
            timeframe?.let { put("timeframe", it) }
        }), "chart")

    private fun chartVersion(version: Long): Long { require(version > 0) { "Refresh and review the chart version" }; return version }

    suspend fun deleteChart(id: Long, expectedVersion: Long) { authed("/v1/charts/$id?expected_version=${chartVersion(expectedVersion)}", "DELETE") }

    suspend fun putChartDrawing(chartId: Long, drawingId: String, drawing: WireDrawing, expectedVersion: Long): Long {
        val reply = authedJson("/v1/charts/$chartId/drawings/${seg(drawingId)}?expected_version=${chartVersion(expectedVersion)}", "PUT", drawing.body())
        return HubJson.parseToJsonElement(reply).jsonObject["version"]?.jsonPrimitive?.longOrNull?.takeIf { it > expectedVersion } ?: error("Drawing save could not be confirmed")
    }

    suspend fun deleteChartDrawing(chartId: Long, drawingId: String, expectedVersion: Long): Long {
        val reply = authed("/v1/charts/$chartId/drawings/${seg(drawingId)}?expected_version=${chartVersion(expectedVersion)}", "DELETE")
        return HubJson.parseToJsonElement(reply).jsonObject["version"]?.jsonPrimitive?.longOrNull?.takeIf { it > expectedVersion } ?: error("Drawing removal could not be confirmed")
    }

    /** Start mirroring a chart onto mine. The answer is its markup now; changes follow on the stream. */
    suspend fun copyChart(id: Long, expectedVersion: Long): HubMarkup {
        require(id > 0 && expectedVersion > 0) { "Review the current chart detail before copying" }
        return decode(HubMarkup.serializer(), authed("/v1/charts/$id/copy?expected_version=$expectedVersion", "PUT", emptyBody(), refreshOn401 = false))
    }

    suspend fun stopCopying(id: Long) { authed("/v1/charts/$id/copy", "DELETE") }

    suspend fun follows(): HubFollows = decode(HubFollows.serializer(), authed("/v1/follows"))
    suspend fun follow(userId: Long) { authed("/v1/follows/$userId", "PUT", emptyBody()) }
    suspend fun unfollow(userId: Long) { authed("/v1/follows/$userId", "DELETE") }

    /** Members of my brand who share charts now. */
    suspend fun providers(): List<HubProvider> = field(ListSerializer(HubProvider.serializer()), authed("/v1/providers"), "providers")

    /** Staff: mark a member as a provider, or not. */
    suspend fun setProvider(userId: Long, provider: Boolean) {
        authedJson("/v1/admin/users/$userId", "PATCH", buildJsonObject { put("provider", provider) })
    }

    /** The brand owner: the whole set of switches, every one, so none is turned off by being left out. */
    suspend fun setSwitches(s: HubSwitches) {
        authedJson("/v1/admin/branding", "PATCH", buildJsonObject {
            put("switches", HubJson.encodeToJsonElement(HubSwitches.serializer(), s))
        })
    }

    // ---- plain signed-in calls, for the member sections (Community.kt) --------

    /** A signed-in call with an optional JSON body; the answer's text. */
    internal suspend fun send(path: String, method: String = "GET", body: JsonElement? = null, refreshOn401:Boolean=true): String =
        authed(path, method, body?.toString()?.toRequestBody(jsonType) ?: if (method == "GET" || method == "DELETE") null else emptyBody(),refreshOn401=refreshOn401)

    // ---- Pine Script & Strategy Marketplace + Cross-device arm lease (S1) ----

    suspend fun marketplaceScripts(
        query: String = "",
        category: String = "",
        kind: String = "",
        sort: String = "trending",
        verifiedOnly: Boolean = false,
    ): String {
        val qs = buildList {
            if (query.isNotBlank()) add("q=${seg(query.trim())}")
            if (category.isNotBlank() && !category.equals("All", true)) add("category=${seg(category)}")
            if (kind.isNotBlank() && !kind.equals("all", true)) add("kind=${seg(kind)}")
            if (sort.isNotBlank()) add("sort=${seg(sort)}")
            if (verifiedOnly) add("verified_only=true")
        }.joinToString("&")
        return authed("/v1/scripts/marketplace" + if (qs.isEmpty()) "" else "?$qs")
    }

    suspend fun scriptExamples(): String = authed("/v1/scripts/examples")
    suspend fun publishScript(payload: JsonObject): String = authedJson("/v1/scripts", "POST", payload)
    suspend fun installScript(id: Long, inputs: JsonObject = buildJsonObject {}): String =
        authedJson("/v1/scripts/$id/install", "PUT", buildJsonObject { put("inputs", inputs) })
    suspend fun boostScript(id: Long, rating: Int = 5, review: String = ""): String =
        authedJson("/v1/scripts/$id/boost", "POST", buildJsonObject { put("rating", rating); put("review", review) })
    suspend fun unboostScript(id: Long): String = authed("/v1/scripts/$id/boost", "DELETE")
    suspend fun startScriptTrial(id: Long): String = authed("/v1/scripts/$id/trial", "POST", emptyBody())
    suspend fun runHubScript(id: Long, payload: JsonObject): String = authedJson("/v1/scripts/$id/run", "POST", payload)
    suspend fun backtestHubScript(id: Long, payload: JsonObject): String = authedJson("/v1/scripts/$id/backtest", "POST", payload)
    suspend fun verifyHubScript(id: Long, payload: JsonObject): String = authedJson("/v1/scripts/$id/verify", "POST", payload)

    // ---- Unified Training Platform (Step 0 Safeguarding, 9 Tracks, Quizzes, Coach) ----

    suspend fun trainingCatalogueJson(): String = public("/v1/public/training/catalogue")
    suspend fun trainingMeJson(): String = authed("/v1/training/me")
    suspend fun submitTrainingRiskGate(payload: JsonObject): String = authedJson("/v1/training/risk-gate", "POST", payload)
    suspend fun completeTrainingLesson(lessonId: String): String =
        authedJson("/v1/training/lessons/${seg(lessonId)}/complete", "POST", buildJsonObject {})
    suspend fun submitTrainingQuiz(quizId: String, answers: List<Int>): String =
        authedJson(
            "/v1/training/quizzes/${seg(quizId)}/attempt",
            "POST",
            buildJsonObject {
                put(
                    "answers",
                    kotlinx.serialization.json.JsonArray(answers.map { kotlinx.serialization.json.JsonPrimitive(it) }),
                )
            },
        )
    suspend fun trainingCoachJson(): String = authed("/v1/training/coach")

    // ---- Hub-Backed Multi-Account Paper Practice Accounts ----

    suspend fun publicMarketQuotesJson(): String = public("/v1/public/market/quotes")
    suspend fun paperAccountsJson(): String = authed("/v1/paper/accounts")
    suspend fun createPaperAccount(payload: JsonObject): String = authedJson("/v1/paper/accounts", "POST", payload)
    suspend fun updatePaperAccount(accountId: Long, payload: JsonObject): String = authedJson("/v1/paper/accounts/$accountId", "PATCH", payload)
    suspend fun deletePaperAccount(accountId: Long): String = authed("/v1/paper/accounts/$accountId", "DELETE")
    suspend fun resetPaperAccount(accountId: Long): String = authedJson("/v1/paper/accounts/$accountId/reset", "POST", buildJsonObject {})
    suspend fun placePaperOrder(accountId: Long, payload: JsonObject): String = authedJson("/v1/paper/accounts/$accountId/orders", "POST", payload)
    /** A paper account's own rules and settings, as saved. */
    suspend fun paperConfigJson(accountId: Long): String = authed("/v1/paper/accounts/$accountId/config")
    /** Saves them over the version last read; a 409 means another device saved first. */
    suspend fun putPaperConfigJson(accountId: Long, payload: JsonObject): String = authedJson("/v1/paper/accounts/$accountId/config", "PUT", payload)
    suspend fun modifyPaperOrder(accountId: Long, orderId: Long, payload: JsonObject): String = authedJson("/v1/paper/accounts/$accountId/orders/$orderId", "PATCH", payload)
    suspend fun cancelPaperOrder(accountId: Long, orderId: Long): String = authed("/v1/paper/accounts/$accountId/orders/$orderId", "DELETE")
    suspend fun modifyPaperPosition(accountId: Long, posId: Long, payload: JsonObject): String =
        authedJson("/v1/paper/accounts/$accountId/positions/$posId", "PATCH", payload)
    suspend fun closePaperPosition(accountId: Long, posId: Long, payload: JsonObject): String =
        authedJson("/v1/paper/accounts/$accountId/positions/$posId/close", "POST", payload)

    // ---- AI Trading, Scalping, Ask-AI & Discipline Desk ----

    suspend fun aiModelsJson(): String = authed("/v1/ai/models")
    suspend fun aiScanJson(): String = authed("/v1/ai/scan")

    /** Every call the AI made on the hub and how each turned out. Null: a hub from before it kept them. */
    suspend fun aiRecord(): AiRecord? = try {
        HubJson.decodeFromString<AiRecord>(authed("/v1/ai/record"))
    } catch (e: HubError) {
        if (e.code == 404) null else throw e
    }
    suspend fun aiDecideJson(symbol: String, mode: String = "auto"): String =
        authedJson(
            "/v1/ai/decide",
            "POST",
            buildJsonObject {
                put("symbol", symbol)
                put("mode", mode)
            },
        )
    suspend fun aiAskJson(question: String, symbol: String? = null, mode: String = "auto"): String =
        authedJson(
            "/v1/ai/ask",
            "POST",
            buildJsonObject {
                put("question", question)
                if (!symbol.isNullOrBlank()) put("symbol", symbol)
                put("mode", mode)
            },
        )
    suspend fun aiPaperExecuteJson(accountId: Long, symbol: String, mode: String = "auto", lots: Double? = null): String =
        authedJson(
            "/v1/ai/paper-execute",
            "POST",
            buildJsonObject {
                put("account_id", accountId)
                put("symbol", symbol)
                put("mode", mode)
                if (lots != null && lots > 0.0) put("lots", lots)
            },
        )

    /** A signed-in upload of raw bytes (a screenshot, an avatar) with their own content type. */
    internal suspend fun sendBytes(path: String, method: String, bytes: ByteArray, contentType: String, refreshOn401:Boolean=true): String =
        authed(path, method, bytes.toRequestBody(contentType.toMediaType()),refreshOn401=refreshOn401)

    /** A signed-in image's bytes, at most [maxBytes]. Screenshots and avatars need the sign-in, unlike the brand's logo. */
    internal suspend fun image(path: String, maxBytes: Int = 4 * 1024 * 1024, forceFresh:Boolean=false): ByteArray {
        val a = auth ?: throw HubError.signedOut("Sign in to use your account")
        suspend fun get(token: String): ByteArray = withContext(Dispatchers.IO) {
            try {
                http.newCall(request(path, "GET", null, token, null).let { if(forceFresh)it.newBuilder().cacheControl(okhttp3.CacheControl.FORCE_NETWORK).build() else it }).execute().use { r ->
                    if (!r.isSuccessful) throw HubError(r.code, errorText(r.body?.string().orEmpty(), r.code))
                    val bytes = r.body?.bytes() ?: ByteArray(0)
                    if (bytes.size > maxBytes) throw HubError(0, "the image is too large to show")
                    bytes
                }
            } catch (e: HubError) {
                throw e
            } catch (e: IOException) {
                throw HubError(0, "could not reach the server")
            }
        }
        val token = a.accessToken()
        return try { get(token) } catch (e: HubError) { if (!e.unauthorized) throw e; get(a.forceRefresh(token)) }
    }

    companion object {
        val shared: OkHttpClient by lazy {
            OkHttpClient.Builder()
                .connectTimeout(10, TimeUnit.SECONDS)
                .readTimeout(20, TimeUnit.SECONDS)
                // Sign-in and account changes are never repeated behind the user's back.
                .retryOnConnectionFailure(false)
                .followRedirects(false)
                .build()
        }

        private fun seg(v: String) = java.net.URLEncoder.encode(v, "UTF-8").replace("+", "%20")

        /** The hub's `{"error": "..."}` sentence, or a plain fallback. */
        fun errorText(body: String, code: Int): String =
            runCatching { HubJson.parseToJsonElement(body).jsonObject["error"]?.jsonPrimitive?.content }.getOrNull()
                ?.takeIf { it.isNotBlank() }
                ?: when (code) {
                    401 -> "sign in again"
                    403 -> "not allowed"
                    404 -> "not found"
                    429 -> "too many attempts; wait and try again"
                    in 500..599 -> "the server had a problem"
                    else -> "request failed ($code)"
                }

        /** A usable hub address: http(s), a host, nothing else. */
        fun validBase(value: String): Boolean = runCatching {
            val u = value.trim().trimEnd('/').toHttpUrl()
            u.host.isNotBlank() && u.username.isEmpty() && u.query == null && u.fragment == null
        }.getOrDefault(false)
    }
}
