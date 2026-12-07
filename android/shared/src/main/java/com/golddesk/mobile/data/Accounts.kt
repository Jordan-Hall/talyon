package com.golddesk.mobile.data

import com.golddesk.mobile.BuildConfig
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import kotlinx.serialization.json.Json

enum class ConnectionMode(val label: String, val short: String, val detail: String, val needs: String) {
    REMOTE("Remote desk", "Desk", "Control your own desk or VPS using its address and pairing token.",
        "Needs the desk's URL and pairing token. The desk chooses its own broker connection."),
    BRIDGE("MT5 terminal bridge", "Bridge", "Trade from this phone through your computer's MT5 bridge.",
        "Needs the bridge URL and token printed by run_mobile_stack on the computer running MT5. That computer must stay on."),
    WEBTERM("MT5 web terminal", "Web terminal", "Uses the same service as MT5 in a browser. Works with any MT5 account.",
        "Your MT5 login, server and password. No computer involved."),
    NATIVE("MT5 emulator", "MT5 emulator", "Connects like the MT5 desktop app, straight to your broker.",
        "Your MT5 login, server and password, and a signed-in ${com.golddesk.mobile.BuildConfig.BRAND_NAME} account.");

    companion object {
        fun available(terminalBridge: Boolean) = entries.filter { it != BRIDGE }
    }
}

@Serializable
data class TradingAccount(
    val id: String,
    /** What you call it: "Demo", "Live", "Prop challenge". */
    val name: String,
    /** gd-cored's address, or blank to host the engine on this phone. */
    val engineUrl: String = "",
    val engineToken: String = "",
    /** The bridge the phone-hosted engine should use for this account. */
    val bridgeUrl: String = "",
    val bridgeToken: String = "",
    /** Broker credentials for direct connections; expected identity for a remote desk. */
    val mtLogin: Long = 0,
    val mtServer: String = "",
    val mtPassword: String = "",
    val connectionMode: ConnectionMode? = null,
    val nativeAddress: String = "",
    val nativeProfile: String = "",
) {
    // Infer pre-mode installs without reinterpreting direct credentials as a bridge login.
    val mode: ConnectionMode get() = connectionMode ?: when {
        engineUrl.isNotBlank() -> ConnectionMode.REMOTE
        mtLogin > 0 && bridgeUrl.isBlank() -> ConnectionMode.WEBTERM
        else -> ConnectionMode.BRIDGE
    }
    val onPhone: Boolean get() = mode != ConnectionMode.REMOTE
    val sharesTerminal: Boolean get() = mode == ConnectionMode.BRIDGE && mtLogin > 0
    /** The phone-hosted modes this saved account already has what it needs for. */
    fun switchableModes(terminalBridge: Boolean): List<ConnectionMode> = if (!onPhone) emptyList() else
        ConnectionMode.available(terminalBridge).filter {
            when (it) {
                ConnectionMode.REMOTE -> false
                ConnectionMode.BRIDGE -> bridgeUrl.isNotBlank()
                ConnectionMode.WEBTERM -> mtLogin > 0 && mtServer.isNotBlank() && mtPassword.isNotBlank()
                ConnectionMode.NATIVE -> nativeProfile.isNotBlank() && mtPassword.isNotBlank()
            }
        }
    val storageKey: String get() {
        val identity = when (mode) {
            ConnectionMode.NATIVE, ConnectionMode.WEBTERM -> "${mode.name}\u0000$mtServer\u0000$mtLogin"
            ConnectionMode.BRIDGE -> "bridge\u0000$bridgeUrl\u0000$mtServer\u0000$mtLogin"
            ConnectionMode.REMOTE -> "remote\u0000$engineUrl"
        }
        return java.security.MessageDigest.getInstance("SHA-256").digest(identity.toByteArray())
            .joinToString("") { "%02x".format(it) }
    }

}

/**
 * Where a session gets its prices and bars when nobody has chosen: the engine
 * on this phone, talking straight to the broker with the user's MT5 account.
 * A remote desk only when this install already saved one.
 */
fun defaultEngineMode(stored: String?, storedCoreUrl: String, accounts: List<TradingAccount>): String = when {
    !stored.isNullOrBlank() -> stored
    storedCoreUrl.isNotBlank() || accounts.any { it.mode == ConnectionMode.REMOTE } -> "remote"
    else -> "phone"
}

/** The engine a session reads quotes and bars from and sends orders to. */
data class SessionEndpoint(val url: String, val token: String, val onPhone: Boolean)

/**
 * The one rule for which engine a session talks to: the engine on this phone
 * once it runs, a remote desk only when the user chose one, else none (the
 * chart then asks for an MT5 account). Never a desk the build was made with.
 */
fun sessionEndpoint(engineMode: String, coreUrl: String, coreToken: String, phoneEngineRunning: Boolean, phoneUrl: String, phoneToken: String): SessionEndpoint? = when {
    engineMode == "phone" && phoneEngineRunning -> SessionEndpoint(phoneUrl, phoneToken, onPhone = true)
    engineMode != "phone" && coreUrl.isNotBlank() -> SessionEndpoint(coreUrl, coreToken, onPhone = false)
    else -> null
}

object Accounts {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    /** The longest nickname kept: it has to fit the menu's account picker on one line. */
    const val NICKNAME_MAX = 30

    /**
     * The accounts with [id] given the nickname [typed] (trimmed, at most [NICKNAME_MAX] characters). Blank puts back
     * the login and server, so no account is ever unnamed. Only the name moves.
     */
    fun rename(accounts: List<TradingAccount>, id: String, typed: String): List<TradingAccount> = accounts.map { a ->
        if (a.id != id) a else a.copy(name = typed.trim().take(NICKNAME_MAX).ifBlank { a.fallbackName() })
    }

    private fun TradingAccount.fallbackName(): String = if (mtLogin > 0) "$mtLogin on $mtServer" else name

    /** The second line under a nickname in the account picker: the login and server, or "Desk". */
    fun detail(a: TradingAccount): String = if (a.mtLogin > 0) "${a.mtLogin} · ${a.mtServer}" else "Desk"

    /**
     * The desk address an owner build was made with (-PownerDeskPreset), or
     * blank. Only ever offered as the starting text of "Connect a desk"; it is
     * never an account, never the default connection, and never on a client brand.
     */
    fun deskPreset(): String = BuildConfig.DESK_CORE_URL.takeUnless { BuildConfig.BRAND_CUSTOMER_APP }.orEmpty()

    fun parse(stored: String): List<TradingAccount> =
        runCatching { json.decodeFromString(ListSerializer(TradingAccount.serializer()), stored) }.getOrDefault(emptyList())

    fun serialise(list: List<TradingAccount>): String =
        json.encodeToString(ListSerializer(TradingAccount.serializer()), list)

    fun newId(): String = "acct-" + java.util.UUID.randomUUID().toString()
}
