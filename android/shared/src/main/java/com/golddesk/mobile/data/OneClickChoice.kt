package com.golddesk.mobile.data

/** Whether Buy and Sell may send at once: only when the trader turned that on. */
internal enum class OneClickChoice {
    OFF, ON,
    /** On, but an earlier version turned it on by itself and nobody has said since. */
    ASK;

    companion object {
        /** [adopted]: that earlier version ran here. Without it, an "on" can only be the trader's own. [chosen]: answered since. */
        fun of(stored: Boolean, adopted: Boolean, chosen: Boolean): OneClickChoice = when {
            !stored -> OFF
            adopted && !chosen -> ASK
            else -> ON
        }
    }
}
