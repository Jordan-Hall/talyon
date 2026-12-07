package com.golddesk.mobile.hub

import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.launch
import kotlinx.coroutines.yield
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.util.concurrent.atomic.AtomicInteger

class HubAuthTest {
    @Test fun sameMemberSessionReplacementEmitsAuthorityButOrdinaryRefreshPreservesIt() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { tokens("refreshed") }, now = { 1000000L })
        auth.accept(tokens("original"), "tmt")
        val member = auth.state.value
        val notifications = mutableListOf<String>()
        val collector = launch(start = CoroutineStart.UNDISPATCHED) { auth.reviewSessionChanges.collect { notifications.add(it) } }
        try {
            auth.accept(tokens("replacement"), "tmt"); yield()
            assertEquals(member, auth.state.value); assertEquals(2, notifications.size)
            assertNotEquals(notifications[0], notifications[1]); assertEquals("replacement", auth.accessToken())
            auth.forceRefresh("replacement"); yield()
            assertEquals(member, auth.state.value); assertEquals(2, notifications.size); assertEquals("refreshed", auth.accessToken())
            auth.signOut(); yield(); assertEquals(3, notifications.size); assertNotEquals(notifications[1], notifications[2])
        } finally { collector.cancel(); collector.join() }
    }

    private var clock = 1_000_000L

    @Test fun oldRefreshCannotOverwriteANewSignInOrClearItOnUnauthorized() = runBlocking {
        for (unauthorized in listOf(false, true)) {
            val started = CompletableDeferred<Unit>()
            val release = CompletableDeferred<Unit>()
            val store = MemoryTokenStore()
            val auth = HubAuth(store, { started.complete(Unit); release.await(); if (unauthorized) throw HubError(401, "old session expired"); tokens("old-refresh") }, now = { clock })
            auth.accept(tokens("original"), "tmt")
            val waiting = async(Dispatchers.Default) { runCatching { auth.forceRefresh("original") } }
            started.await()
            auth.accept(tokens("new-login").copy(user = tokens("new-login").user.copy(id = 77)), "tmt")
            val nonce = auth.reviewSessionNonce
            release.complete(Unit)
            assertTrue(waiting.await().isFailure)
            assertEquals("new-login", auth.accessToken())
            assertEquals("r-new-login", store.session?.refreshToken)
            assertEquals(77L, (auth.state.value as HubAuthState.SignedIn).userId)
            assertEquals(nonce, auth.reviewSessionNonce)
        }
    }

    @Test fun anOldRefreshCannotRestoreASignedOutSession() = runBlocking {
        val started = CompletableDeferred<Unit>()
            val release = CompletableDeferred<Unit>()
        val store = MemoryTokenStore()
        val auth = HubAuth(store, { started.complete(Unit); release.await(); tokens("old-refresh") }, now = { clock })
        auth.accept(tokens("original"), "tmt")
        val waiting = async(Dispatchers.Default) { runCatching { auth.forceRefresh("original") } }
        started.await(); auth.signOut(); release.complete(Unit)
        assertTrue(waiting.await().isFailure)
        assertNull(store.session)
        assertEquals(HubAuthState.SignedOut, auth.state.value)
    }

    @Test fun refreshCannotMoveTheSameMemberToAnotherBrand() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { tokens("other-brand").copy(user = tokens("other-brand").user.copy(tenantId = "platform")) }, now = { clock })
        auth.accept(tokens("original"), "tmt")
        try { auth.forceRefresh("original"); fail("Brand-changing refresh must end the old session") }
        catch (failure: HubError) { assertTrue(failure.unauthorized) }
        assertTrue(auth.state.value is HubAuthState.Ended)
    }

    @Test fun reviewSessionSurvivesRefreshAndChangesOnSameMemberSignIn() = runBlocking {
        val auth = HubAuth(MemoryTokenStore(), { tokens("a2") }, now = { clock })
        auth.accept(tokens("a1"), "tmt")
        val original = auth.reviewSessionNonce
        auth.forceRefresh("a1")
        assertEquals(original, auth.reviewSessionNonce)
        auth.signOut()
        assertNotEquals(original, auth.reviewSessionNonce)
        val signedOut = auth.reviewSessionNonce
        auth.accept(tokens("a3"), "tmt")
        assertNotEquals(signedOut, auth.reviewSessionNonce)
        assertNotEquals(original, auth.reviewSessionNonce)
    }

    @Test
    fun signInKeepsTheRefreshTokenDurablyAndTheAccessTokenInMemory() = runBlocking {
        val store = MemoryTokenStore()
        val auth = HubAuth(store, { fail("no refresh expected"); throw IllegalStateException() }, now = { clock })
        auth.accept(tokens("a1"), "tmt")
        assertEquals("r-a1", store.session!!.refreshToken)
        assertEquals("tmt", store.session!!.tenant)
        assertEquals("a1", auth.accessToken())
        assertTrue(auth.state.value is HubAuthState.SignedIn)
    }

    @Test
    fun refreshesOnlyWithinAMinuteOfExpiry() = runBlocking {
        val store = MemoryTokenStore()
        val calls = AtomicInteger()
        val auth = HubAuth(store, { r -> calls.incrementAndGet(); assertEquals("r-a1", r); tokens("a2") }, now = { clock })
        auth.accept(tokens("a1", accessSecs = 900), "tmt")
        clock += 839_000 // 61 s left
        assertEquals("a1", auth.accessToken())
        assertEquals(0, calls.get())
        clock += 2_000 // 59 s left
        assertEquals("a2", auth.accessToken())
        assertEquals(1, calls.get())
        assertEquals("r-a2", store.session!!.refreshToken)
    }

    @Test
    fun concurrentCallersShareOneRefresh() = runBlocking {
        // A refresh token works once; two refreshes with it would revoke the session.
        val gate = CompletableDeferred<Unit>()
        val calls = AtomicInteger()
        val auth = HubAuth(MemoryTokenStore(stored()), { calls.incrementAndGet(); gate.await(); tokens("fresh") }, now = { clock })
        val a = async(Dispatchers.Default) { auth.accessToken() }
        val b = async(Dispatchers.Default) { auth.accessToken() }
        val c = async(Dispatchers.Default) { auth.forceRefresh("stale-from-before") }
        delay(200)
        gate.complete(Unit)
        assertEquals(listOf("fresh", "fresh", "fresh"), listOf(a.await(), b.await(), c.await()))
        assertEquals(1, calls.get())
    }

    @Test
    fun forceRefreshRefreshesOnlyWhenTheRefusedTokenIsStillCurrent() = runBlocking {
        val calls = AtomicInteger()
        val auth = HubAuth(MemoryTokenStore(), { calls.incrementAndGet(); tokens("a${calls.get() + 1}") }, now = { clock })
        auth.accept(tokens("a1"), "tmt")
        assertEquals("a2", auth.forceRefresh("a1"))
        // Someone else already replaced a1: use theirs, spend nothing.
        assertEquals("a2", auth.forceRefresh("a1"))
        assertEquals(1, calls.get())
    }

    @Test
    fun aRefusedRefreshEndsTheSessionAndForgetsTheToken() = runBlocking {
        val store = MemoryTokenStore(stored())
        val auth = HubAuth(store, { throw HubError(401, "unauthorized") }, now = { clock })
        try {
            auth.accessToken(); fail("expected sign-out")
        } catch (e: HubError) {
            assertTrue(e.unauthorized)
        }
        assertNull(store.session)
        assertTrue(auth.state.value is HubAuthState.Ended)
    }

    @Test
    fun anUnreachableHubKeepsTheSessionForTheNextTry() = runBlocking {
        val store = MemoryTokenStore(stored())
        val auth = HubAuth(store, { throw HubError(0, "connect timed out") }, now = { clock })
        try { auth.accessToken(); fail() } catch (e: HubError) { assertEquals(0, e.code) }
        assertEquals("r0", store.session!!.refreshToken)
        assertTrue(auth.state.value is HubAuthState.SignedIn)
    }

    @Test
    fun anExpiredRefreshTokenIsNotPresented() = runBlocking {
        val store = MemoryTokenStore(stored(expiresAt = clock - 1))
        val auth = HubAuth(store, { fail("a spent or expired token must not be sent"); throw IllegalStateException() }, now = { clock })
        try { auth.accessToken(); fail() } catch (e: HubError) { assertTrue(e.unauthorized) }
        assertTrue(auth.state.value is HubAuthState.Ended)
    }

    @Test
    fun signOutForgetsEverything() {
        val store = MemoryTokenStore()
        val auth = HubAuth(store, { tokens("x") }, now = { clock })
        auth.accept(tokens("a1"), "tmt")
        auth.signOut()
        assertNull(store.session)
        assertEquals(HubAuthState.SignedOut, auth.state.value)
    }

    @Test
    fun droppedNetworkRefreshReusesSameAttemptIdAndClearsItOnSuccess() = runBlocking {
        val store = MemoryTokenStore(stored())
        val seenAttempts = mutableListOf<String>()
        var failFirst = true
        val auth = HubAuth(
            store,
            { fail("should use attempt-aware refresher"); throw IllegalStateException() },
            now = { clock },
            refresherWithAttempt = { r, aid ->
                assertEquals("r0", r)
                seenAttempts.add(aid)
                if (failFirst) {
                    failFirst = false
                    throw HubError(0, "connection reset")
                }
                tokens("a2")
            },
        )
        try { auth.accessToken(); fail("expected network error") } catch (e: HubError) { assertEquals(0, e.code) }
        assertTrue(store.session!!.pendingAttemptId.isNotBlank())
        assertEquals("a2", auth.accessToken())
        assertEquals(2, seenAttempts.size)
        assertEquals(seenAttempts[0], seenAttempts[1])
        assertEquals("r-a2", store.session!!.refreshToken)
        assertEquals("", store.session!!.pendingAttemptId)
    }
}
