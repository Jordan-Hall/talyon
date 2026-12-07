package com.golddesk.mobile.data

import android.content.Context
import com.golddesk.mobile.hub.HubError
import com.golddesk.mobile.hub.HubSession
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull

/**
 * Which app is running. Both apps share this module, so the running app says
 * which it is in its manifest ([AppKind.META_KEY]); the native app says
 * nothing and is [Native]. Each kind only ever reads its own feeds: the React
 * Native app is never offered the native APK, nor the other way round.
 */
enum class AppKind {
    Native,
    Rn;

    companion object {
        const val META_KEY = "com.golddesk.mobile.UPDATE_APP"

        fun of(declared: String?): AppKind = if (declared == "rn") Rn else Native

        fun running(context: Context): AppKind = of(runCatching {
            @Suppress("DEPRECATION")
            context.packageManager.getApplicationInfo(context.packageName, android.content.pm.PackageManager.GET_META_DATA)
                .metaData?.getString(META_KEY)
        }.getOrNull())
    }
}

/** Every phone gets [Stable]; [Test] goes only to holders of `app.test_builds`. */
enum class ReleaseChannel(val segment: String) {
    Stable("stable"),
    Test("test"),
}

/**
 * Where each app and channel publishes on the hub (docs/HUB.md, App updates).
 * Pure, so the choice is tested without a phone.
 */
object UpdateFeeds {
    const val TEST_BUILDS_CAPABILITY = "app.test_builds"

    /**
     * Test builds only when the person turned them on, the hub last said they
     * may have them, and they are signed in to send that proof with each request.
     */
    fun channel(switchedOn: Boolean, allowed: Boolean, signedIn: Boolean): ReleaseChannel =
        if (switchedOn && allowed && signedIn) ReleaseChannel.Test else ReleaseChannel.Stable

    /**
     * The `latest.json` to read, or null when there is none. [brandFeed] is
     * the build's own stable native feed (BuildConfig.UPDATE_FEED_URL), which
     * stays exactly as phones already installed read it; every other feed is
     * on the [hub].
     */
    fun feedUrl(hub: String, tenant: String, kind: AppKind, channel: ReleaseChannel, brandFeed: String): String? {
        val base = hub.trim().trimEnd('/')
        return when {
            kind == AppKind.Native && channel == ReleaseChannel.Stable -> brandFeed.takeIf { it.isNotBlank() }
            base.isBlank() || tenant.isBlank() -> null
            kind == AppKind.Native -> "$base/v1/app/$tenant/test/latest.json"
            else -> "$base/v1/app/$tenant/rn/${channel.segment}/latest.json"
        }
    }

    /** The React Native app's signed JavaScript bundle manifest for a channel. */
    fun bundleManifestUrl(hub: String, tenant: String, channel: ReleaseChannel): String? {
        val base = hub.trim().trimEnd('/')
        if (base.isBlank() || tenant.isBlank()) return null
        return "$base/v1/app/$tenant/rn/${channel.segment}/bundle.json"
    }

    /**
     * Whether [url] is on the hub, so the hub's sign-in may go with it. A
     * brand whose stable feed lives elsewhere (Partner Brand' GitHub
     * releases) never receives the token.
     */
    fun onHub(url: String, hub: String): Boolean {
        val a = url.toHttpUrlOrNull() ?: return false
        val b = hub.trim().trimEnd('/').toHttpUrlOrNull() ?: return false
        return a.scheme == b.scheme && a.host == b.host && a.port == b.port
    }
}

/**
 * The hub's sign-in for a test feed: a current token per request, and a
 * fresh one after the hub refused a stale one. Asked again on every retry,
 * since a resumed download can outlive an access token.
 */
interface FeedAuth {
    suspend fun token(): String?
    suspend fun refreshed(stale: String): String?
}

/** [FeedAuth] from the signed-in hub session. */
class HubFeedAuth(private val session: HubSession) : FeedAuth {
    override suspend fun token(): String? = runCatching { session.auth.accessToken() }.getOrNull()
    override suspend fun refreshed(stale: String): String? = runCatching { session.auth.forceRefresh(stale) }.getOrNull()
}

/**
 * The person's "Test builds" switch and what the hub last said about it. The
 * switch shows only while [allowed]; the hub is the one that enforces it, so
 * a stale [allowed] only ever shows a switch whose feed then answers 403.
 */
class TestBuilds(context: Context) {
    private val store = context.applicationContext.getSharedPreferences(STORE, Context.MODE_PRIVATE)

    var switchedOn: Boolean
        get() = store.getBoolean(KEY_ON, false)
        set(value) { store.edit().putBoolean(KEY_ON, value).apply() }

    var allowed: Boolean
        get() = store.getBoolean(KEY_ALLOWED, false)
        set(value) { store.edit().putBoolean(KEY_ALLOWED, value).apply() }

    /** Ask the hub whether this person holds `app.test_builds` now. A network failure keeps the last answer. */
    suspend fun refresh(session: HubSession?): Boolean {
        if (session == null || !session.auth.signedIn) return false.also { allowed = false }
        return try {
            (UpdateFeeds.TEST_BUILDS_CAPABILITY in session.client.capabilities().capabilities).also { allowed = it }
        } catch (e: HubError) {
            if (e.code == 401 || e.code == 403) false.also { allowed = false } else allowed
        }
    }

    fun channel(signedIn: Boolean): ReleaseChannel = UpdateFeeds.channel(switchedOn, allowed, signedIn)

    companion object {
        const val STORE = "gold-desk-update"
        private const val KEY_ON = "test_builds_on"
        private const val KEY_ALLOWED = "test_builds_allowed"
    }
}
