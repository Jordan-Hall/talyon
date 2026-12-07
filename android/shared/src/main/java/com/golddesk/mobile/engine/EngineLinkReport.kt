package com.golddesk.mobile.engine

/**
 * When the engine service reports the broker link for diagnosis: once each
 * time the link goes up or down, the broker's reason changes, or the account
 * on the link changes. A retry countdown ("waiting 3s … after 4 failed
 * connection attempts") is the same reason, so its numbers do not count.
 */
object EngineLinkReport {
    fun key(transportUp: Boolean, brokerError: String?, engineLogin: Long, wrongAccount: Boolean): String {
        val reason = if (transportUp) "" else brokerError.orEmpty().replace(Regex("\\d+"), "#").trim()
        return "$transportUp|$engineLogin|$wrongAccount|$reason"
    }

    fun name(transportUp: Boolean, wrongAccount: Boolean): String = when {
        wrongAccount -> "mt5.account.mismatch"
        transportUp -> "mt5.engine.link_up"
        else -> "mt5.engine.link_down"
    }
}
