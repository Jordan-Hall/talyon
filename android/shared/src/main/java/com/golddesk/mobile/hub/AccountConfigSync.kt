package com.golddesk.mobile.hub

import android.content.Context
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.safeBackgroundScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import java.security.MessageDigest

/** One account's 2-way synced configuration stored on `gd-hub` (`account_configs`). */
@Serializable
data class AccountConfigSnapshot(
    @SerialName("account_id") val accountId: Long,
    val login: Long = 0,
    val server: String = "",
    val version: Long = 0,
    @SerialName("updated_ms") val updatedMs: Long = 0,
    @SerialName("updated_by") val updatedBy: String = "client",
    val note: String = "",
    val settings: JsonObject = JsonObject(emptyMap()),
    /** Null when the answer carried none: that is "not known", never "no rules". */
    val rulebook: JsonArray? = null,
)

sealed interface AccountConfigPutResult {
    data class Saved(val config: AccountConfigSnapshot) : AccountConfigPutResult
    data class Conflict(val current: AccountConfigSnapshot) : AccountConfigPutResult
}

enum class SyncAction { Pull, Push, UpToDate }

/** Live UI status for Settings → Account → Account cloud sync. */
data class AccountConfigSyncState(
    val accountId: Long? = null,
    val login: Long = 0,
    val server: String = "",
    val version: Long = 0,
    val updatedBy: String = "",
    val note: String = "",
    val lastSyncMs: Long = 0,
    val lastDirection: String = "",
    val error: String? = null,
)

/**
 * Pure per-account 2-way sync helpers (tested off-device in `AccountConfigSyncTest`).
 *
 * Security invariants:
 * - Broker credentials (`transport`, passwords) and BYOK AI keys (`ai`, secrets,
 *   tokens) are stripped before upload AND preserved locally on remote apply.
 * - Remote sync NEVER arms live trading (`armed` / `arm_intent` are stripped).
 * - Sync is strictly bound to one matched `(login, server) -> hubAccountId`.
 */
object AccountConfigSync {
    private val LOCAL_ONLY_KEYS = setOf(
        "transport",
        "ai",
        "ai_provider",
        "password",
        "api_key",
        "token",
        "secret",
        "telegram_bot_token",
        "tick_store",
        "record_ticks",
        "armed",
        "arm_intent",
    )

    fun isSecretKey(key: String): Boolean {
        val lower = key.lowercase()
        return lower in LOCAL_ONLY_KEYS ||
            "password" in lower ||
            "secret" in lower ||
            "api_key" in lower ||
            "access_token" in lower ||
            "refresh_token" in lower ||
            "private_key" in lower
    }

    private fun scrub(el: JsonElement): JsonElement = when (el) {
        is JsonObject -> JsonObject(el.entries.filterNot { isSecretKey(it.key) }.associate { it.key to scrub(it.value) })
        is JsonArray -> JsonArray(el.map(::scrub))
        else -> el
    }

    /** Strip credentials and local-only fields before uploading to `gd-hub`. */
    fun sanitizeForCloud(rawSettings: JsonObject): JsonObject = scrub(rawSettings).jsonObject

    /**
     * Overlay remote non-secret trading config onto the phone's raw engine settings,
     * preserving local `transport`, BYOK `ai` keys, and other local-only fields.
     */
    fun mergeRemoteIntoLocal(localRaw: JsonObject, remoteSettings: JsonObject): JsonObject {
        val merged = LinkedHashMap<String, JsonElement>(localRaw.size + remoteSettings.size)
        merged.putAll(localRaw)
        for ((k, v) in remoteSettings) {
            if (!isSecretKey(k)) merged[k] = scrub(v)
        }
        return JsonObject(merged)
    }

    /** Canonical sorted-key JSON string so hashing is deterministic across key orders. */
    fun canonical(el: JsonElement): String = when (el) {
        is JsonObject -> el.entries.sortedBy { it.key }.joinToString(",", "{", "}") { (k, v) ->
            "${JsonPrimitive(k)}:${canonical(v)}"
        }
        is JsonArray -> el.joinToString(",", "[", "]") { canonical(it) }
        else -> el.toString()
    }

    /** Deterministic SHA-256 fingerprint of sanitized settings + rulebook rules. */
    fun fingerprint(settings: JsonObject, rulebook: JsonArray): String {
        val clean = JsonObject(sanitizeForCloud(settings) - RuleSync.PENDING_KEY)
        val payload = canonical(clean) + "|" + canonical(scrub(rulebook))
        val digest = MessageDigest.getInstance("SHA-256").digest(payload.toByteArray(Charsets.UTF_8))
        return digest.joinToString("") { "%02x".format(it) }
    }

    /**
     * Conflict-safe 2-way decision:
     * - Remote bumped (`remoteVersion > lastSyncedVersion`) with non-empty settings -> `Pull`
     * - Local changed (`localHash != lastSyncedHash`) on same base version -> `Push`
     * - First sync when remote is empty (`remoteVersion == 0`) -> `Push` local baseline
     * - Otherwise -> `UpToDate`
     */
    fun decide(
        localHash: String,
        lastSyncedHash: String?,
        lastSyncedVersion: Long,
        remoteVersion: Long,
        remoteHasSettings: Boolean,
        forcePull: Boolean = false,
    ): SyncAction {
        if (forcePull && remoteVersion > 0 && remoteHasSettings) return SyncAction.Pull
        if (remoteVersion > lastSyncedVersion && remoteHasSettings) return SyncAction.Pull
        if (remoteVersion == 0L && lastSyncedVersion == 0L) return SyncAction.Push
        if (lastSyncedHash == null || localHash != lastSyncedHash) return SyncAction.Push
        return SyncAction.UpToDate
    }

    /** Match the running engine's `(login, server)` to ONE registered hub account. */
    fun matchAccount(accounts: List<HubAccount>, login: Long, server: String): HubAccount? {
        if (login <= 0 || server.isBlank()) return null
        val wantServer = server.trim()
        return accounts.firstOrNull { it.login == login && it.server.trim().equals(wantServer, ignoreCase = true) }
    }

    /** Human-readable actor label for the Settings card. */
    fun actorLabel(updatedBy: String): String = when (updatedBy.lowercase()) {
        "admin", "cli" -> "Cloud setup"
        "web" -> "Web trading"
        "client" -> "This device"
        else -> updatedBy.ifBlank { "Cloud" }
    }
}

/**
 * When an account may sync again: each account in its own time, so one that
 * runs in the background never uses up the turn of the one on screen.
 * Coming on screen counts as new, so its status is right straight away.
 */
class SyncPace(private val intervalMs: Long) {
    private val last = HashMap<Pair<Long, Boolean>, Long>()

    @Synchronized
    fun due(login: Long, background: Boolean, nowMs: Long): Boolean {
        val before = last[login to background]
        if (before != null && nowMs - before < intervalMs) return false
        last[login to background] = nowMs
        last.remove(login to !background)
        return true
    }
}

/**
 * Background 2-way sync runner between the phone's `gd-core` engine and `gd-hub`'s
 * per-account `account_configs` table. Strictly targets the single matched account.
 */
object AccountConfigSyncer {
    private val scope = safeBackgroundScope("AccountConfigSync")
    private val mutex = Mutex()
    private const val MIN_INTERVAL_MS = 55_000L
    private val pace = SyncPace(MIN_INTERVAL_MS)
    private const val PREF_ENABLED = "account_config_sync_enabled"

    private val _state = MutableStateFlow(AccountConfigSyncState())
    val state: StateFlow<AccountConfigSyncState> = _state

    private fun prefs(context: Context) =
        context.applicationContext.getSharedPreferences("gd-account-config-sync", Context.MODE_PRIVATE)

    fun isEnabled(context: Context): Boolean = prefs(context).getBoolean(PREF_ENABLED, true)

    fun setEnabled(context: Context, enabled: Boolean) {
        prefs(context).edit().putBoolean(PREF_ENABLED, enabled).apply()
    }

    /**
     * Periodic tick from `EngineService` (each account about once a minute).
     * [background] is an account that runs while another is on screen: it is
     * synced the same way, but the Settings card keeps showing the one on screen.
     */
    fun tick(context: Context, engine: CoreClient, login: Long, background: Boolean = false) {
        if (!isEnabled(context) || !pace.due(login, background, System.currentTimeMillis())) return
        val app = context.applicationContext
        scope.launch {
            runCatching { syncNow(app, engine, forcePull = false, onCard = !background) }
                .onFailure { failed(app, it, login, onCard = !background) }
        }
    }

    /**
     * A sync that fails must never pass in silence: until 30 Nov the engine
     * refused the owner's saved setup every minute (one channel carried a value
     * it does not know) and nothing said so, so the phone traded on other
     * settings. The reason goes on the Settings card and to the hub's reports,
     * once per distinct reason.
     */
    private val lastFailure = java.util.concurrent.ConcurrentHashMap<Long, String>()
    private fun failed(context: Context, error: Throwable, login: Long, onCard: Boolean = true) {
        if (error is kotlinx.coroutines.CancellationException) return
        val reason = failureWords(error.message ?: error.javaClass.simpleName)
        if (onCard) _state.value = _state.value.copy(error = reason)
        if (lastFailure.put(login, reason) == reason) return
        val now = System.currentTimeMillis()
        OtelReporter.emit(context, name = "account.config.sync", startMs = now, endMs = now, ok = false, errorMessage = reason,
            attributes = mapOf("mt5.login" to login.toString(), "error.class" to error.javaClass.simpleName))
    }

    /** What the Settings card says when the saved setup could not be applied or sent. */
    fun failureWords(raw: String): String =
        "Your saved setup for this account could not be applied, so this device is still using its own settings. Reason: " + raw.take(300)

    /** Immediate pull triggered when `gd-hub` pushes an `account_config` frame on `/v1/stream`. */
    fun onRemoteNotice(context: Context, engine: CoreClient?, notice: HubFrame.AccountConfig) {
        if (!isEnabled(context) || engine == null) return
        val app = context.applicationContext
        scope.launch {
            runCatching {
                val st = engine.state()
                if (st.login == notice.login && st.server.equals(notice.server, ignoreCase = true)) {
                    syncNow(app, engine, forcePull = true)
                }
            }.onFailure { failed(app, it, notice.login) }
        }
    }

    /** Run one 2-way sync pass for the account [engine] is connected to. [onCard]: show the outcome on the Settings card. */
    suspend fun syncNow(
        context: Context,
        engine: CoreClient,
        forcePull: Boolean = false,
        onCard: Boolean = true,
    ): AccountConfigSyncState = mutex.withLock {
        val hub = HubRuntime.session(context)?.takeIf { it.auth.signedIn }
            ?: return _state.value.copy(error = "Sign in to sync account settings")
        val st = engine.state()
        if (st.login <= 0 || st.server.isBlank()) {
            return _state.value.copy(error = "Connect an MT5 account first")
        }
        val accounts = hub.client.accounts()
        val acct = AccountConfigSync.matchAccount(accounts, st.login, st.server)
            ?: return _state.value.copy(
                accountId = null,
                login = st.login,
                server = st.server,
                error = "Register login ${st.login} in your hub account to enable cloud sync",
            )
        val sp = prefs(context)
        val kept = Kept(sp, "${hub.baseUrl}:${acct.id}")
        var remote = hub.client.accountConfig(acct.id)
        var conflict = false
        // Another device can save between the read and the push: then what it saved is taken in first, and sent again.
        repeat(3) {
            val pass = AccountConfigPass.run(engine, remote, kept, forcePull || conflict) { base, settings, rules ->
                hub.client.putAccountConfig(acct.id, base, settings, rules)
            }
            when (pass) {
                is AccountConfigPass.Conflict -> { remote = pass.current; conflict = true }
                is AccountConfigPass.Done -> {
                    // A merge made here while another device saved is replaced, so say so rather than lose it quietly.
                    val lost = "Another device changed this account at the same time, so your merged trades are as they were there. Merge them again if you need to."
                        .takeIf { conflict && pass.mergesReplaced }
                    return AccountConfigSyncState(
                        accountId = acct.id,
                        login = acct.login,
                        server = acct.server,
                        version = pass.config.version,
                        updatedBy = pass.config.updatedBy,
                        note = pass.config.note,
                        lastSyncMs = System.currentTimeMillis(),
                        lastDirection = when {
                            pass.pushed -> "Pushed v${pass.config.version}"
                            pass.pulled -> "Pulled v${pass.config.version} (${AccountConfigSync.actorLabel(pass.config.updatedBy)})"
                            else -> "Up to date (v${pass.config.version})"
                        },
                        error = lost,
                    ).also { if (onCard) _state.value = it }
                }
            }
        }
        error("Other devices kept changing this account's setup. It will be tried again in a minute.")
    }

    /** What the last sync of one account ended with, kept between runs. */
    private class Kept(private val sp: android.content.SharedPreferences, private val key: String) : AccountConfigPass.Memory {
        override val version: Long get() = sp.getLong("ver:$key", 0L)
        override val settingsHash: String? get() = sp.getString("settings:$key", null)
        override val rules: RuleBase? get() = RuleBase.parse(sp.getString("rules:$key", null))
        override fun settingsDone(version: Long, hash: String) = sp.edit().putLong("ver:$key", version).putString("settings:$key", hash).apply()
        override fun rulesDone(base: RuleBase) = sp.edit().putString("rules:$key", base.json().toString()).apply()
    }
}
