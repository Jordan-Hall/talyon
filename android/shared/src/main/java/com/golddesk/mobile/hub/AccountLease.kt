package com.golddesk.mobile.hub

import android.content.Context
import android.os.Build
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

/**
 * One device trades an MT5 account at a time, and the hub holds which
 * (docs/HUB.md, Account lease). The engine's own lease is a row in this
 * phone's ledger: it cannot see another phone or the web app.
 *
 * A phone takes the hub's lease before it arms, renews it every minute while
 * armed and gives it up when it disarms. The rules, in one place:
 *
 * - another device holds it: this one does not arm, and says where it is armed;
 * - the hub cannot be asked: this one arms, with a warning (owner, 23 Nov);
 * - a renew is refused because another device took it: this one disarms;
 * - a renew merely fails: this one keeps trading and keeps trying.
 */
object AccountLease {
    /** How often an armed phone renews; the hub frees a lease after three misses. */
    const val HEARTBEAT_MS = 60_000L
    /** How often the keeper looks at the engine. */
    const val FOLLOW_MS = 10_000L

    const val COULD_NOT_CHECK = "Could not check whether another device is trading this account."

    private val nudges = MutableSharedFlow<Unit>(extraBufferCapacity = 1)

    /** The hub says a disarm was asked for: every keeper renews now rather than within the minute. */
    fun onDisarmNotice() { nudges.tryEmit(Unit) }

    /** Until a keeper's next heartbeat: a minute, or sooner when the hub says a disarm was asked for. */
    suspend fun nextHeartbeat() { withTimeoutOrNull(HEARTBEAT_MS) { nudges.first() } }

    /** An account one of my devices trades now. */
    data class Armed(val account: Account, val deviceName: String, val mine: Boolean, val disarming: Boolean) {
        val where: String get() = if (mine) "this phone" else name(deviceName)
    }

    /** The hub's answer to what trades for me: `{leases: [..]}`. */
    fun armedList(text: String): List<Armed>? = runCatching {
        (HubJson.parseToJsonElement(text).jsonObject["leases"] as kotlinx.serialization.json.JsonArray).map { e ->
            val o = e.jsonObject
            fun text(k: String) = o[k]?.jsonPrimitive?.contentOrNull.orEmpty()
            Armed(Account(text("login").toLong(), text("server")), text("device_name"), text("mine") == "true", text("disarming") == "true")
        }
    }.getOrNull()

    /** The MT5 account a lease is for: the login number and the server, never a password. */
    data class Account(val login: Long, val server: String) {
        val known: Boolean get() = login > 0 && server.isNotBlank()
        /** The same account whatever case the broker's server came in. */
        fun same(other: Account?): Boolean = other != null && login == other.login && server.trim().equals(other.server.trim(), ignoreCase = true)
    }

    /** What the hub said when this device asked for the lease. */
    sealed interface Answer {
        /** This device holds it. */
        data object Granted : Answer
        /** This device holds it, and the user asked from another of their apps that it disarm. */
        data object DisarmAsked : Answer
        /** Another device holds it. */
        data class HeldElsewhere(val deviceName: String) : Answer
        /** Nobody holds it (a read only). */
        data object Free : Answer
        /** The hub could not be asked: offline, an error, or a hub that has no leases yet. */
        data object Unknown : Answer
        /** Not signed in to a hub: there is nothing to ask. */
        data object NoHub : Answer
    }

    sealed interface ArmDecision {
        /** Arm; [warning] is said to the user when the check could not be made. */
        data class Arm(val warning: String? = null) : ArmDecision
        data class Refuse(val message: String) : ArmDecision
    }

    sealed interface RenewDecision {
        data object Keep : RenewDecision
        data class Disarm(val title: String, val message: String) : RenewDecision
    }

    private fun name(deviceName: String): String = deviceName.trim().ifEmpty { "another device" }

    fun heldWords(deviceName: String): String = "Armed on ${name(deviceName)}. Disarm it there first."

    /** Before arming. Only another device holding the lease stops it. */
    fun beforeArm(answer: Answer): ArmDecision = when (answer) {
        is Answer.HeldElsewhere -> ArmDecision.Refuse(heldWords(answer.deviceName))
        Answer.Unknown -> ArmDecision.Arm(COULD_NOT_CHECK)
        Answer.Granted, Answer.DisarmAsked, Answer.Free, Answer.NoHub -> ArmDecision.Arm()
    }

    /** While armed. Only another device holding the lease disarms this one; a failed renew does not. */
    fun onRenew(answer: Answer): RenewDecision = when (answer) {
        is Answer.HeldElsewhere -> RenewDecision.Disarm(
            "Account disarmed",
            "This account is now armed on ${name(answer.deviceName)}, and only one device trades an account at a time. " +
                "Stops at the broker still hold. To trade here, disarm it there first.",
        )
        else -> RenewDecision.Keep
    }

    /** What is said once armed. */
    fun armedWords(warning: String?): String =
        listOfNotNull(warning, "Armed. The desk now trades this account on its own.").joinToString(" ")

    /**
     * What the engine's state says about the lease: the account it is armed
     * on, an unknown account ([Account.known] false) when it is not armed,
     * and null while it is armed but the broker has not yet said which
     * account this is, which must never read as disarmed.
     */
    fun armedOn(armed: Boolean, login: Long, server: String): Account? = when {
        !armed -> Account(0, "")
        login > 0 && server.isNotBlank() -> Account(login, server)
        else -> null
    }

    /** A phone's name as another device shows it ("Pixel 7"). */
    fun deviceName(model: String?): String = model.orEmpty().trim().take(60).ifEmpty { "an Android phone" }

    fun body(account: Account, deviceId: String, deviceName: String = ""): JsonObject = buildJsonObject {
        put("login", account.login)
        put("server", account.server.trim())
        put("device_id", deviceId)
        if (deviceName.isNotBlank()) put("device_name", deviceName)
    }

    /** The hub's answer to take or renew: `{granted, lease: {device_name}}`. */
    fun taken(text: String): Answer = runCatching {
        val o = HubJson.parseToJsonElement(text).jsonObject
        when (o["granted"]?.jsonPrimitive?.booleanOrNull) {
            true -> if (o["disarm"]?.jsonPrimitive?.booleanOrNull == true) Answer.DisarmAsked else Answer.Granted
            false -> Answer.HeldElsewhere((o["lease"] as? JsonObject)?.get("device_name")?.jsonPrimitive?.contentOrNull.orEmpty())
            null -> Answer.Unknown
        }
    }.getOrDefault(Answer.Unknown)

    /** The hub's answer to a read: `{lease: null or {device_name, mine}}`. */
    fun held(text: String): Answer = runCatching {
        val o = HubJson.parseToJsonElement(text).jsonObject
        if (!o.containsKey("lease")) return@runCatching Answer.Unknown
        val lease = o["lease"] as? JsonObject ?: return@runCatching Answer.Free
        if (lease["mine"]?.jsonPrimitive?.booleanOrNull == true) Answer.Granted
        else Answer.HeldElsewhere(lease["device_name"]?.jsonPrimitive?.contentOrNull.orEmpty())
    }.getOrDefault(Answer.Unknown)

    /** The hub as the lease needs it, so the rules run without one in tests. */
    interface Hub {
        suspend fun take(account: Account): Answer
        suspend fun read(account: Account): Answer
        suspend fun release(account: Account)
    }

    /** The engine as the keeper needs it. */
    interface Engine {
        /** The account it is armed on; [Account.known] false while it is not armed. Null: it did not answer. */
        suspend fun armedOn(): Account?
        suspend fun disarm()
    }

    /** The signed-in hub. Every failure is [Answer.Unknown]: a lease never stops a phone by failing. */
    class SignedInHub(private val context: Context, private val deviceId: String, private val deviceName: String = deviceName(Build.MODEL)) : Hub {
        private fun client(): HubClient? = HubRuntime.session(context)?.takeIf { it.auth.signedIn }?.client

        override suspend fun take(account: Account): Answer {
            val hub = client() ?: return Answer.NoHub
            return try { taken(hub.send("/v1/me/account-lease/take", "POST", body(account, deviceId, deviceName))) } catch (e: Exception) { rethrowCancel(e); Answer.Unknown }
        }

        override suspend fun read(account: Account): Answer {
            val hub = client() ?: return Answer.NoHub
            val query = "login=${account.login}&server=${java.net.URLEncoder.encode(account.server.trim(), "UTF-8")}&device_id=${java.net.URLEncoder.encode(deviceId, "UTF-8")}"
            return try { held(hub.send("/v1/me/account-lease?$query")) } catch (e: Exception) { rethrowCancel(e); Answer.Unknown }
        }

        override suspend fun release(account: Account) {
            val hub = client() ?: return
            try { hub.send("/v1/me/account-lease/release", "POST", body(account, deviceId)) } catch (e: Exception) { rethrowCancel(e) }
        }

        private fun rethrowCancel(e: Exception) { if (e is kotlinx.coroutines.CancellationException) throw e }
    }

    /**
     * Before the Arm button arms. On this phone's own engine the lease is
     * taken; a phone that only controls a desk elsewhere reads it, because
     * the lease would be the desk's to hold, not this phone's.
     */
    suspend fun checkBeforeArm(hub: Hub, account: Account, ownEngine: Boolean): ArmDecision {
        if (!account.known) return ArmDecision.Arm()
        var answer = if (ownEngine) hub.take(account) else hub.read(account)
        if (ownEngine && answer == Answer.DisarmAsked) {
            // A disarm asked of the last arming is not asked of this one.
            hub.release(account)
            answer = hub.take(account)
        }
        return beforeArm(answer)
    }
}

/**
 * Keeps the hub's lease in step with this phone's engine, on two timers.
 *
 * [renew] is the heartbeat: it talks to the hub only, never to the engine,
 * so an engine busy with the broker cannot make the lease lapse.
 * [follow] looks at the engine: armed with no lease held (armed again after
 * a restart, or by an older version) takes it; disarmed gives it up.
 *
 * A refusal because another device holds the lease disarms this one and
 * tells the user. A hub that cannot be asked changes nothing.
 */
class AccountLeaseKeeper(
    private val hub: AccountLease.Hub,
    private val engine: AccountLease.Engine,
    private val tell: (title: String, message: String) -> Unit,
) {
    /** The account whose lease this phone holds or keeps asking for; null while disarmed. */
    @Volatile var holding: AccountLease.Account? = null
        private set
    /** One hub call at a time, so a release never overtakes a renew. Never held across a read of the engine. */
    private val turn = Mutex()

    /** The heartbeat. No engine call unless the lease was lost. */
    suspend fun renew() = turn.withLock {
        val account = holding ?: return@withLock
        settle(account, hub.take(account))
    }

    /** A look at the engine. */
    suspend fun follow() {
        val on = engine.armedOn() ?: return
        turn.withLock {
            val held = holding
            if (!on.known) {
                if (held != null) release()
                return@withLock
            }
            if (on.same(held)) return@withLock
            // Armed on another account than the lease held: that one is free again.
            if (held != null) release()
            holding = on
            settle(on, hub.take(on))
        }
    }

    /** Gives the lease up: on disarm, and when the engine stops. */
    suspend fun giveUp() = turn.withLock { release() }

    private suspend fun release() {
        val account = holding ?: return
        holding = null
        hub.release(account)
    }

    private suspend fun settle(account: AccountLease.Account, answer: AccountLease.Answer) {
        if (answer == AccountLease.Answer.DisarmAsked) {
            // Given up only once the engine has disarmed, so the app that asked keeps
            // showing it armed until it is not. A failure is tried again at the next renew.
            engine.disarm()
            release()
            tell("Account disarmed", "You disarmed ${account.login} from another of your devices. Stops at the broker still hold.")
            return
        }
        val lost = AccountLease.onRenew(answer) as? AccountLease.RenewDecision.Disarm ?: return
        // The other device's lease is not this one's to release.
        if (account.same(holding)) holding = null
        engine.disarm()
        tell(lost.title, lost.message)
    }
}
