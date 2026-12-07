package com.golddesk.mobile.data

import java.io.File
import java.net.URI
import kotlinx.serialization.json.*

object ConnectionConfig {
    const val MAX_PROFILE_BYTES = 64 * 1024

    fun httpAddress(value: String): Boolean = runCatching {
        val uri = URI(value)
        uri.scheme in listOf("https", "http") && !uri.host.isNullOrBlank() &&
            uri.userInfo == null && uri.query == null && uri.fragment == null
    }.getOrDefault(false)

    /** A native account with no connection details yet: they come from the brand's hub after a sign-in. */
    val NATIVE_NEEDS_SIGN_IN: String get() =
        "This account has no MT5 emulator connection yet. Sign in to ${com.golddesk.mobile.BuildConfig.BRAND_NAME} and add the account again; the MT5 emulator is the connection that places trades."

    private const val EXPORT_HINT = "export it on the desk with tools/export_native_connection.py"
    private val OBSOLETE_FIELDS = setOf("f28", "f35", "f28_hash", "f35_hash")

    /** Reads an exported bundle; every failure names what is wrong and what to do. */
    fun importNative(text: String): TradingAccount {
        require(text.toByteArray().size <= MAX_PROFILE_BYTES) { "Connection profile is too large" }
        val bundle = runCatching { Json.parseToJsonElement(text.trimStart('\uFEFF')) as JsonObject }
            .getOrElse { throw IllegalArgumentException("This file is not a native connection bundle; $EXPORT_HINT") }
        val profile = (bundle["profile"] as? JsonObject) ?: throw IllegalArgumentException(
            if ("account" in bundle || "client_build" in bundle) "This is a bare login profile without the broker address; $EXPORT_HINT"
            else "This file is not a native connection bundle; $EXPORT_HINT",
        )
        val obsolete = profile.keys intersect OBSOLETE_FIELDS
        require(obsolete.isEmpty()) { "This profile is from an older version (it still has ${obsolete.sorted().joinToString()}); remove those fields on the desk and export it again" }
        val address = (bundle["address"] as? JsonPrimitive)?.contentOrNull?.trim().orEmpty()
        require(address.isNotEmpty()) { "The bundle has no broker address; $EXPORT_HINT with --address" }
        val identity = profile["account"] as? JsonObject ?: throw IllegalArgumentException("The profile has no account identity; $EXPORT_HINT")
        val login = (identity["login"] as? JsonPrimitive)?.longOrNull?.takeIf { it > 0 }
            ?: throw IllegalArgumentException("The profile's account login is missing or not a number")
        val server = (identity["server"] as? JsonPrimitive)?.contentOrNull?.takeIf { it.isNotBlank() }
            ?: throw IllegalArgumentException("The profile's account server is missing")
        return TradingAccount(
            id = Accounts.newId(), name = login.toString(),
            connectionMode = ConnectionMode.NATIVE,
            mtLogin = login, mtServer = server,
            nativeAddress = address,
            nativeProfile = profile.toString(),
        ).also { nativeProfile(it) }
    }

    fun nativeProfile(account: TradingAccount): JsonObject {
        require(account.nativeProfile.toByteArray().size <= MAX_PROFILE_BYTES) { "Native profile is too large" }
        val profile = runCatching { Json.parseToJsonElement(account.nativeProfile) as JsonObject }
            .getOrElse { throw IllegalArgumentException("The native profile is not valid JSON; $EXPORT_HINT") }
        fun JsonObject.text(key: String) = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
        fun JsonObject.number(key: String) = (this[key] as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull
        val missing = setOf("client_build", "server_build", "environment", "account") - profile.keys
        require(missing.isEmpty()) { "The native profile is missing ${missing.sorted().joinToString()}; $EXPORT_HINT" }
        require(profile.keys.size == 4) { "Unsupported native profile fields: ${(profile.keys - setOf("client_build", "server_build", "environment", "account")).sorted().joinToString()}" }
        val build = profile.number("client_build")
        require(build == 6182L) { "This app supports native client build 6182; the profile is for ${build ?: "an unknown build"}" }
        require(profile.number("server_build") in 1L..65535L) { "Invalid server build" }
        require(profile.text("environment")?.toByteArray()?.size in 1..16384) { "Missing compatibility metadata" }
        val identity = profile["account"] as? JsonObject ?: throw IllegalArgumentException("The profile has no account identity")
        require(identity.keys.all { it in setOf("login", "server", "mode", "read_only") }) { "Unsupported account fields" }
        require(identity.number("login") == account.mtLogin && account.mtLogin > 0) { "Profile belongs to a different account" }
        require(identity.text("server") == account.mtServer && account.mtServer.isNotBlank()) { "Profile belongs to a different server" }
        require(identity.text("mode") in listOf("demo", "real", "contest")) { "Invalid account type" }
        require(nativeEndpoints(account.nativeAddress)) { "Broker address must be host:port, or several separated by commas" }
        return profile
    }

    /** The broker's access points as the desk exports them: one host:port, or several separated by commas. */
    fun nativeEndpoints(address: String): Boolean {
        val parts = address.split(',').map { it.trim() }
        return parts.isNotEmpty() && parts.size <= 16 && parts.all { part ->
            runCatching {
                val uri = URI("tcp://$part")
                !uri.host.isNullOrBlank() && uri.port in 1..65535 && uri.userInfo == null &&
                    uri.path.isNullOrEmpty() && uri.query == null && uri.fragment == null
            }.getOrDefault(false)
        }
    }

    fun validate(account: TradingAccount) {
        when (account.mode) {
            ConnectionMode.REMOTE -> require(httpAddress(account.engineUrl) && account.engineToken.isNotBlank()) { "Enter the desk URL and pairing token" }
            ConnectionMode.BRIDGE -> throw IllegalArgumentException("The MT5 terminal bridge is retired. Connect with the MT5 emulator, which places trades.")
            ConnectionMode.NATIVE, ConnectionMode.WEBTERM -> {
                require(account.mtLogin > 0 && account.mtServer.isNotBlank() && account.mtPassword.isNotBlank()) { "Enter your MT5 login, server and password" }
                if (account.mode == ConnectionMode.NATIVE) {
                    require(account.nativeProfile.isNotBlank()) { NATIVE_NEEDS_SIGN_IN }
                    nativeProfile(account)
                }
            }
        }
    }

    /**
     * [requireFreshArm] clears what was armed before the engine starts: true
     * after the owner stopped it, after Android paused it, and on a first run.
     * False when the engine is only coming back (an app update, a crash, the
     * system reclaiming memory): it re-arms itself, and only on the account
     * it was armed on.
     */
    fun host(account: TradingAccount, filesDir: File, engineId: String, token: String, terminalBridge: Boolean, requireFreshArm: Boolean = true): JsonObject {
        validate(account)
        require(account.onPhone && account.mode in ConnectionMode.available(terminalBridge)) { "This mode cannot run on this phone" }
        val directory = File(filesDir, "gd-core/accounts/${account.storageKey}").apply { mkdirs() }
        return buildJsonObject {
            put("engine_id", "$engineId-${account.storageKey.take(12)}")
            put("bind", "127.0.0.1:0"); put("token", token)
            put("data_dir", directory.absolutePath)
            put("require_fresh_arm", requireFreshArm)
            // Only the prices this phone uses: open trades, the chart on
            // screen, active channels and strategies.
            put("stream_on_demand", true)
            putJsonObject("transport") {
                when (account.mode) {
                    ConnectionMode.NATIVE -> {
                        val profileFile = File(directory, "native-profile.json")
                        profileFile.writeText(nativeProfile(account).toString())
                        put("kind", "mt5_native"); put("address", account.nativeAddress)
                        put("client_build", 6182); put("login_profile_path", profileFile.absolutePath)
                    }
                    ConnectionMode.WEBTERM -> put("kind", "web_term")
                    ConnectionMode.BRIDGE -> error("The MT5 terminal bridge is retired")
                    ConnectionMode.REMOTE -> error("Remote desks run their own engine")
                }
                if (account.mode in listOf(ConnectionMode.NATIVE, ConnectionMode.WEBTERM)) {
                    put("login", account.mtLogin); put("server", account.mtServer); put("password", account.mtPassword)
                }
            }
        }
    }
}
