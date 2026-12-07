package com.golddesk.mobile.data

/**
 * What a strategy does when its setup appears, per strategy, on this phone's
 * engine (never the server desk):
 *  - [AUTO] places the trade itself, stop and target at the broker;
 *  - [ALERT] tells you, with one tap to "Place this trade"; nothing is placed by itself;
 *  - [OFF] does nothing.
 * Stored as gd-core's `enabled` + `alert`, so an older engine or app reads an
 * Alert strategy as on and never as a different strategy.
 */
enum class RunMode(val key: String, val label: String) {
    OFF("off", "Off"), ALERT("alert", "Alert"), AUTO("auto", "Auto");

    /** One line under the choice. */
    val sentence: String get() = when (this) {
        OFF -> "Off: it does nothing."
        ALERT -> "Alert: it tells you when the setup appears. You place it with one tap."
        AUTO -> "Auto: it places the trade itself, with its stop and target at the broker."
    }

    companion object {
        fun of(key: String): RunMode = values().firstOrNull { it.key == key } ?: OFF
    }
}

val Strategy.mode: RunMode get() = when { !enabled -> RunMode.OFF; alert -> RunMode.ALERT; else -> RunMode.AUTO }

fun Strategy.withMode(mode: RunMode): Strategy = copy(enabled = mode != RunMode.OFF, alert = mode == RunMode.ALERT)
