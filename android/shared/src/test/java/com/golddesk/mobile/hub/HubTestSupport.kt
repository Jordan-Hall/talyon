package com.golddesk.mobile.hub

/** A captured gd-hub response (android/shared/src/test/resources/hub, from a local hub). */
fun fixture(name: String): String =
    requireNotNull(HubTestSupport::class.java.getResource("/hub/$name")) { "missing fixture $name" }.readText()

object HubTestSupport

/** The refresh token in memory, counting what the hub session does to it. */
class MemoryTokenStore(var session: StoredSession? = null) : HubTokenStore {
    var saves = 0
    var clears = 0
    override fun load(): StoredSession? = session
    override fun save(session: StoredSession) { this.session = session; saves++ }
    override fun clear() { session = null; clears++ }
}

fun tokens(access: String, refresh: String = "r-$access", accessSecs: Long = 900) = HubTokens(
    accessToken = access,
    accessExpiresIn = accessSecs,
    refreshToken = refresh,
    refreshExpiresIn = 30L * 86_400,
    user = HubUser(id = 4, tenantId = "tmt", email = "cus@tmt.test", name = "Casey Customer", role = "customer"),
)

fun stored(refresh: String = "r0", expiresAt: Long = Long.MAX_VALUE) =
    StoredSession(refreshToken = refresh, refreshExpiresAtMs = expiresAt, userId = 4, email = "cus@tmt.test", name = "Casey Customer", tenant = "tmt")
