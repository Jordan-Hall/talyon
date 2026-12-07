package com.golddesk.mobile.hub

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** What survives a restart: the refresh token and who it belongs to. Never the access token. */
data class StoredSession(
    val refreshToken: String,
    val refreshExpiresAtMs: Long,
    val userId: Long,
    val email: String,
    val name: String,
    val tenant: String,
    /** Persisted idempotency key for an in-flight refresh of [refreshToken], cleared once rotated. */
    val pendingAttemptId: String = "",
)

/** Where the refresh token lives: Keystore-encrypted preferences on the phone, a map in tests. */
interface HubTokenStore {
    fun load(): StoredSession?
    /** Must be durable when it returns: the old refresh token is already spent. */
    fun save(session: StoredSession)
    fun clear()
}

sealed interface HubAuthState {
    data object SignedOut : HubAuthState
    data class SignedIn(val userId: Long, val email: String, val name: String) : HubAuthState
    /** The hub ended the session (signed out elsewhere, disabled, or the token was reused). */
    data class Ended(val reason: String) : HubAuthState
}

/**
 * The one holder of the hub session in this process. The service's stream,
 * the push catch-up and every screen go through it.
 *
 * Refresh tokens work once, and presenting a spent one revokes the whole
 * session (docs/HUB.md, Auth flow). So refreshing is single-flight: callers
 * that find the access token stale at the same moment share one refresh, and
 * [forceRefresh] refreshes only if nobody has since.
 */
class HubAuth(
    private val store: HubTokenStore,
    private val refresher: suspend (refreshToken: String) -> HubTokens,
    private val now: () -> Long = System::currentTimeMillis,
    private val refresherWithAttempt: (suspend (refreshToken: String, attemptId: String) -> HubTokens)? = null,
) {
    private val mutex = Mutex()
    private val authorityLock = Any()
    @Volatile private var memberTenant: String? = null
    @Volatile private var access: String? = null
    @Volatile private var accessExpiresAtMs: Long = 0
    @Volatile var reviewSessionNonce: String = java.util.UUID.randomUUID().toString()
        private set
    private val _reviewSessionChanges = MutableStateFlow(reviewSessionNonce)
    val reviewSessionChanges: StateFlow<String> = _reviewSessionChanges

    private val _state = MutableStateFlow<HubAuthState>(
        store.load()?.let { HubAuthState.SignedIn(it.userId, it.email, it.name) } ?: HubAuthState.SignedOut,
    )
    val state: StateFlow<HubAuthState> = _state

    val signedIn: Boolean get() = _state.value is HubAuthState.SignedIn

    /** After sign-in, sign-up or a refresh: keep the refresh token durably, then the access token in memory. */
    fun accept(tokens: HubTokens, tenant: String) = synchronized(authorityLock) { install(tokens, tenant, newSession = true) }

    private fun install(tokens: HubTokens, tenant: String, newSession: Boolean) {
        val at = now()
        store.save(
            StoredSession(
                refreshToken = tokens.refreshToken,
                refreshExpiresAtMs = at + tokens.refreshExpiresIn * 1000,
                userId = tokens.user.id,
                email = tokens.user.email,
                name = tokens.user.name,
                tenant = tenant,
            ),
        )
        if (newSession) reviewSessionNonce = java.util.UUID.randomUUID().toString()
        memberTenant = tokens.user.tenantId
        access = tokens.accessToken
        accessExpiresAtMs = at + tokens.accessExpiresIn * 1000
        _state.value = HubAuthState.SignedIn(tokens.user.id, tokens.user.email, tokens.user.name)
        if (newSession) _reviewSessionChanges.value = reviewSessionNonce
    }

    /** A current access token, refreshed first when it is within [MARGIN_MS] of expiring. */
    suspend fun accessToken(): String {
        access?.takeIf { now() < accessExpiresAtMs - MARGIN_MS }?.let { return it }
        return mutex.withLock {
            access?.takeIf { now() < accessExpiresAtMs - MARGIN_MS } ?: refreshLocked()
        }
    }

    /**
     * The hub refused [stale] (a 401, or `reauth` on the stream). Refresh,
     * unless another caller already replaced it, in which case use theirs.
     */
    suspend fun forceRefresh(stale: String): String = mutex.withLock {
        val current = access
        if (current != null && current != stale && now() < accessExpiresAtMs - MARGIN_MS) current else refreshLocked()
    }

    private suspend fun refreshLocked(): String {
        val captured = synchronized(authorityLock) {
            val loaded = store.load() ?: run {
                _state.value = HubAuthState.SignedOut
                throw HubError.signedOut("Sign in to use your account")
            }
            if (loaded.refreshExpiresAtMs <= now()) end("Your session has expired. Sign in again.")
            // Persist a stable attempt_id for this refresh token before calling the hub so
            // a dropped 4G/Wi-Fi response or process kill mid-refresh retries idempotently
            // instead of tripping token-reuse revocation.
            val session = if (loaded.pendingAttemptId.isNotBlank()) loaded else {
                loaded.copy(pendingAttemptId = java.util.UUID.randomUUID().toString()).also { store.save(it) }
            }
            Triple(session, reviewSessionNonce, memberTenant)
        }
        val session = captured.first
        fun requireAuthority() {
            val cur = store.load()
            if (reviewSessionNonce != captured.second || cur == null || cur.refreshToken != session.refreshToken || cur.userId != session.userId) {
                throw HubError.signedOut("The member session changed. Refresh the workspace")
            }
        }
        val tokens = try {
            refresherWithAttempt?.invoke(session.refreshToken, session.pendingAttemptId)
                ?: refresher(session.refreshToken)
        } catch (failure: HubError) {
            synchronized(authorityLock) {
                requireAuthority()
                if (failure.code == 401) end("Your session ended. Sign in again.")
            }
            throw failure
        }
        synchronized(authorityLock) {
            requireAuthority()
            if (tokens.user.id != session.userId || captured.third != null && tokens.user.tenantId != captured.third) end("The member account changed. Sign in again.")
            install(tokens, session.tenant, newSession = false)
        }
        return tokens.accessToken
    }

    private fun end(reason: String): Nothing = synchronized(authorityLock) {
        reviewSessionNonce = java.util.UUID.randomUUID().toString()
        store.clear()
        memberTenant = null
        access = null; accessExpiresAtMs = 0
        _state.value = HubAuthState.Ended(reason)
        _reviewSessionChanges.value = reviewSessionNonce
        throw HubError.signedOut(reason)
    }

    /** Forget the session on this phone. The caller also tells the hub (`/v1/auth/logout`). */
    fun signOut() = synchronized(authorityLock) {
        reviewSessionNonce = java.util.UUID.randomUUID().toString()
        store.clear()
        memberTenant = null
        access = null; accessExpiresAtMs = 0
        _state.value = HubAuthState.SignedOut
        _reviewSessionChanges.value = reviewSessionNonce
    }

    /** The refresh token, for `/v1/auth/logout`. */
    fun refreshTokenForLogout(): String? = store.load()?.refreshToken

    companion object {
        /** Refresh this long before the access token expires. */
        const val MARGIN_MS = 60_000L
    }
}
