package com.golddesk.mobile.ui

/**
 * Which account the Arm dialog and the Account row name, in words.
 *
 * Until the broker answers, the engine's snapshot says login 0 on an empty
 * server, which read as "Account 0 on" with "Type unknown". That is never
 * shown: while connecting, the words say so and name the saved account
 * instead, and Arm stays off until the broker has answered.
 */
internal object ArmWords {
    data class Identity(
        /** The broker has not answered yet: nothing can be armed. */
        val connecting: Boolean,
        /** "Account 10000001 on Vantage-Demo · Demo", or the connecting / refused line. */
        val line: String,
        /** Treat as real money: demo, contest and simulated accounts are the only exceptions. */
        val real: Boolean,
        /** Why the broker turned the connection down before answering; null while still connecting or connected. */
        val failed: String? = null,
    )

    /** Drops the internal transport prefix so the broker's own reason reads plainly. */
    fun cleanBrokerError(error: String): String {
        val trimmed = error.trim()
        return if (trimmed.startsWith("transport unavailable:", ignoreCase = true)) {
            trimmed.substringAfter(':').trim()
        } else trimmed
    }

    fun identity(
        login: Long?,
        server: String?,
        mode: String?,
        savedLogin: Long = 0,
        savedServer: String = "",
        brokerError: String? = null,
    ): Identity {
        val answered = login != null && login > 0 && !server.isNullOrBlank()
        if (!answered) {
            val saved = if (savedLogin > 0) "Account $savedLogin" + (if (savedServer.isNotBlank()) " on $savedServer" else "") else null
            val reason = brokerError?.let(::cleanBrokerError)?.takeIf { it.isNotEmpty() }
            if (reason != null) {
                return Identity(
                    connecting = true,
                    line = listOfNotNull("Broker login failed", saved).joinToString(" · "),
                    real = true,
                    failed = reason,
                )
            }
            return Identity(true, listOfNotNull("Connecting to your account…", saved).joinToString(" · "), real = true)
        }
        val real = mode !in listOf("demo", "contest", "sim")
        return Identity(false, "Account $login on $server · " + modeWords(mode), real)
    }

    /** The engine is on another account than the one chosen: arming now would arm the wrong one. */
    fun wrongAccount(chosen: Long, engine: Long): Boolean = chosen > 0 && engine > 0 && chosen != engine

    /** The Arm dialog's one tick: on real money it says so, so one tap covers both. */
    fun tick(real: Boolean): String = if (real) "I have read this, and this is or may be real money" else "I have read this"

    /** The account type with a capital; a broker that does not say is treated as real money. */
    fun modeWords(mode: String?): String = when (mode) {
        "demo" -> "Demo"
        "contest" -> "Contest"
        "sim" -> "Simulated"
        null -> "Real money (the broker did not say)"
        else -> "Real money"
    }
}
