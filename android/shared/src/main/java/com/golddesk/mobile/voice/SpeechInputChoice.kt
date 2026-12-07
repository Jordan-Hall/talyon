package com.golddesk.mobile.voice

import android.content.Context

/** What the person picked in Settings (Offline voice, "Offline voice input"). */
enum class SpeechInputMode(val key: String) {
    /** The phone's own on-device recogniser when it has one, otherwise the offline model. The default. */
    AUTOMATIC("automatic"),
    /** Always the offline model (Moonshine), even when the phone has a recogniser of its own. */
    OFFLINE("offline");

    companion object {
        fun of(key: String?): SpeechInputMode = entries.firstOrNull { it.key == key } ?: AUTOMATIC
    }
}

/** Which way the mic turns speech into words right now. */
enum class SpeechEngine {
    /** Android's on-device recogniser. */
    PLATFORM,
    /** Moonshine through sherpa-onnx, its files on the phone. */
    OFFLINE,
    /** Moonshine is wanted but its files are not on the phone yet: tapping the mic downloads them. */
    OFFLINE_NEEDS_DOWNLOAD,
    /** No way to listen on this phone: no recogniser of its own and no offline library for its processor. */
    NONE,
}

/** The choice between the two speech inputs. Pure, so it is tested on the JVM. */
object SpeechInputChoice {
    /** The processors the offline library is shipped for (an arm64-only build drops x86_64, and such phones cannot install it anyway). */
    private val OFFLINE_ABIS = setOf("arm64-v8a", "x86_64")

    fun abiSupported(supportedAbis: List<String>): Boolean = supportedAbis.any { it in OFFLINE_ABIS }

    fun pick(mode: SpeechInputMode, platformAvailable: Boolean, offlineInstalled: Boolean, offlineSupported: Boolean = true): SpeechEngine {
        val offline = when {
            !offlineSupported -> null
            offlineInstalled -> SpeechEngine.OFFLINE
            else -> SpeechEngine.OFFLINE_NEEDS_DOWNLOAD
        }
        return when (mode) {
            SpeechInputMode.AUTOMATIC -> if (platformAvailable) SpeechEngine.PLATFORM else offline ?: SpeechEngine.NONE
            SpeechInputMode.OFFLINE -> offline ?: if (platformAvailable) SpeechEngine.PLATFORM else SpeechEngine.NONE
        }
    }
}

/** The Settings choice, kept in plain preferences on this phone (nothing secret in it). */
object SpeechInputSettings {
    private const val PREFS = "speech_input"
    private const val KEY_MODE = "mode"

    private fun prefs(c: Context) = c.applicationContext.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun mode(c: Context): SpeechInputMode = SpeechInputMode.of(prefs(c).getString(KEY_MODE, null))

    fun setMode(c: Context, mode: SpeechInputMode) = prefs(c).edit().putString(KEY_MODE, mode.key).apply()
}
