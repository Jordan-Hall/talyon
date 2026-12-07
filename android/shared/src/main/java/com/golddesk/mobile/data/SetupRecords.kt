package com.golddesk.mobile.data

import android.content.Context

/**
 * Per engine and channel: the recommended setup this phone last put on the
 * channel, and the hash of one the owner dismissed.
 */
interface SetupLedger {
    fun applied(engine: String, id: Long): AppliedSetup?

    /** Applied now: remembered, and any dismissal forgotten. */
    fun remember(engine: String, id: Long, applied: AppliedSetup)

    fun dismissed(engine: String, id: Long): String?

    fun dismiss(engine: String, id: Long, hash: String)
}

/** The ledger in the phone's prefs: the engine drops settings keys it does not know, so it cannot keep this. */
class SetupRecords(context: Context) : SetupLedger {
    private val prefs = context.applicationContext.getSharedPreferences("gd-setups", Context.MODE_PRIVATE)

    override fun applied(engine: String, id: Long): AppliedSetup? = SetupAdoption.decode(prefs.getString("applied:$engine:$id", null))

    override fun remember(engine: String, id: Long, applied: AppliedSetup) {
        prefs.edit().putString("applied:$engine:$id", SetupAdoption.encode(applied)).remove("dismissed:$engine:$id").apply()
    }

    override fun dismissed(engine: String, id: Long): String? = prefs.getString("dismissed:$engine:$id", null)

    override fun dismiss(engine: String, id: Long, hash: String) {
        prefs.edit().putString("dismissed:$engine:$id", hash).apply()
    }
}
