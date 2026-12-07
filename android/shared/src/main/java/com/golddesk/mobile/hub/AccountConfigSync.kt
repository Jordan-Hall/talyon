package com.golddesk.mobile.hub

import android.content.Context
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.Prefs
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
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
    val rulebook: JsonArray = JsonArray(emptyList()),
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
        val clean = sanitizeForCloud(settings)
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

    /** Extract the rule definitions to sync from `/rulebook`'s raw JSON response. */
    fun extractRuleDefinitions(rawRulebook: JsonObject): JsonArray {
        val rules = rawRulebook["rules"] as? JsonArray ?: return JsonArray(emptyList())
        return JsonArray(rules.mapNotNull { item ->
            val obj = item as? JsonObject ?: return@mapNotNull null
            obj["rule"] ?: obj
        })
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
 * Background 2-way sync runner between the phone's `gd-core` engine and `gd-hub`'s
 * per-account `account_configs` table. Strictly targets the single matched account.
 */
object AccountConfigSyncer {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val mutex = Mutex()
    @Volatile private var lastTickMs = 0L
    private const val MIN_INTERVAL_MS = 55_000L
    private const val PREF_ENABLED = "account_config_sync_enabled"

    private val _state = MutableStateFlow(AccountConfigSyncState())
    val state: StateFlow<AccountConfigSyncState> = _state

    private fun prefs(context: Context) =
        context.applicationContext.getSharedPreferences("gd-account-config-sync", Context.MODE_PRIVATE)

    fun isEnabled(context: Context): Boolean = prefs(context).getBoolean(PREF_ENABLED, true)

    fun setEnabled(context: Context, enabled: Boolean) {
        prefs(context).edit().putBoolean(PREF_ENABLED, enabled).apply()
    }

    /** Periodic background tick from `EngineService` (rate-limited to ~once a minute). */
    fun tick(context: Context, engine: CoreClient) {
        if (!isEnabled(context)) return
        val now = System.currentTimeMillis()
        if (now - lastTickMs < MIN_INTERVAL_MS) return
        lastTickMs = now
        val app = context.applicationContext
        scope.launch { runCatching { syncNow(app, engine, forcePull = false) }.onFailure { failed(app, it) } }
    }

    /**
     * A sync that fails must never pass in silence: until 30 Nov the engine
     * refused the owner's saved setup every minute (one channel carried a value
     * it does not know) and nothing said so, so the phone traded on other
     * settings. The reason goes on the Settings card and to the hub's reports,
     * once per distinct reason.
     */
    @Volatile private var lastFailure: String? = null
    private fun failed(context: Context, error: Throwable) {
        if (error is kotlinx.coroutines.CancellationException) return
        val reason = failureWords(error.message ?: error.javaClass.simpleName)
        _state.value = _state.value.copy(error = reason)
        if (reason == lastFailure) return
        lastFailure = reason
        val now = System.currentTimeMillis()
        OtelReporter.emit(context, name = "account.config.sync", startMs = now, endMs = now, ok = false, errorMessage = reason,
            attributes = mapOf("mt5.login" to _state.value.login.toString(), "error.class" to error.javaClass.simpleName))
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
            }.onFailure { failed(app, it) }
        }
    }

    /** Run one 2-way sync pass for the currently connected account. Returns status summary. */
    suspend fun syncNow(
        context: Context,
        engine: CoreClient,
        forcePull: Boolean = false,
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
        val verKey = "ver:${hub.baseUrl}:${acct.id}"
        val hashKey = "hash:${hub.baseUrl}:${acct.id}"
        val lastVer = sp.getLong(verKey, 0L)
        val lastHash = sp.getString(hashKey, null)

        val remote = hub.client.accountConfig(acct.id)
        val localRaw = engine.rawSettingsJson()
        val localClean = AccountConfigSync.sanitizeForCloud(localRaw)
        val localRulebook = runCatching { AccountConfigSync.extractRuleDefinitions(engine.rawRulebookJson()) }
            .getOrDefault(JsonArray(emptyList()))
        val localHash = AccountConfigSync.fingerprint(localClean, localRulebook)

        suspend fun applyRemote(cfg: AccountConfigSnapshot, conflict: Boolean = false): AccountConfigSyncState {
            // A merge made here while another device saved is replaced, so say so rather than lose it quietly.
            val here = localRaw["trade_groups"]?.let { AccountConfigSync.canonical(it) } ?: "[]"
            val lost = "Another device changed this account at the same time, so your merged trades are as they were there. Merge them again if you need to."
                .takeIf { conflict && here != "[]" && cfg.settings["trade_groups"]?.let { AccountConfigSync.canonical(it) } != here }
            if (cfg.settings.isNotEmpty()) {
                val merged = AccountConfigSync.mergeRemoteIntoLocal(localRaw, cfg.settings)
                engine.putRawSettingsJson(merged)
            }
            if (cfg.rulebook.isNotEmpty()) {
                applyRemoteRulebook(engine, localRulebook, cfg.rulebook)
            }
            val afterRaw = runCatching { engine.rawSettingsJson() }.getOrDefault(localRaw)
            val afterRb = runCatching { AccountConfigSync.extractRuleDefinitions(engine.rawRulebookJson()) }
                .getOrDefault(localRulebook)
            val newHash = AccountConfigSync.fingerprint(afterRaw, afterRb)
            val now = System.currentTimeMillis()
            sp.edit().putLong(verKey, cfg.version).putString(hashKey, newHash).apply()
            return AccountConfigSyncState(
                accountId = acct.id,
                login = acct.login,
                server = acct.server,
                version = cfg.version,
                updatedBy = cfg.updatedBy,
                note = cfg.note,
                lastSyncMs = now,
                lastDirection = "Pulled v${cfg.version} (${AccountConfigSync.actorLabel(cfg.updatedBy)})",
                error = lost,
            ).also { _state.value = it }
        }

        val action = AccountConfigSync.decide(
            localHash = localHash,
            lastSyncedHash = lastHash,
            lastSyncedVersion = lastVer,
            remoteVersion = remote.version,
            remoteHasSettings = remote.settings.isNotEmpty(),
            forcePull = forcePull,
        )
        return when (action) {
            SyncAction.Pull -> applyRemote(remote)
            SyncAction.Push -> {
                when (val res = hub.client.putAccountConfig(acct.id, remote.version, localClean, localRulebook)) {
                    is AccountConfigPutResult.Saved -> {
                        val now = System.currentTimeMillis()
                        sp.edit().putLong(verKey, res.config.version).putString(hashKey, localHash).apply()
                        AccountConfigSyncState(
                            accountId = acct.id,
                            login = acct.login,
                            server = acct.server,
                            version = res.config.version,
                            updatedBy = res.config.updatedBy,
                            note = res.config.note,
                            lastSyncMs = now,
                            lastDirection = "Pushed v${res.config.version}",
                            error = null,
                        ).also { _state.value = it }
                    }
                    is AccountConfigPutResult.Conflict -> applyRemote(res.current, conflict = true)
                }
            }
            SyncAction.UpToDate -> {
                val now = System.currentTimeMillis()
                sp.edit().putLong(verKey, remote.version).putString(hashKey, localHash).apply()
                AccountConfigSyncState(
                    accountId = acct.id,
                    login = acct.login,
                    server = acct.server,
                    version = remote.version,
                    updatedBy = remote.updatedBy,
                    note = remote.note,
                    lastSyncMs = now,
                    lastDirection = "Up to date (v${remote.version})",
                    error = null,
                ).also { _state.value = it }
            }
        }
    }

    /** Add any non-negotiable rules pushed from the cloud that are not already active on the engine. */
    private suspend fun applyRemoteRulebook(engine: CoreClient, localRules: JsonArray, remoteRules: JsonArray) {
        val existingCanonical = localRules.map { AccountConfigSync.canonical(it) }.toMutableSet()
        for (ruleEl in remoteRules) {
            val obj = ruleEl as? JsonObject ?: continue
            val canon = AccountConfigSync.canonical(obj)
            if (canon in existingCanonical) continue
            runCatching { engine.addRule(obj) }.onSuccess { existingCanonical.add(canon) }
        }
    }
}
