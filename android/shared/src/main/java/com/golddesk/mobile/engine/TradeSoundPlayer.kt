package com.golddesk.mobile.engine

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.ContentResolver
import android.content.Context
import android.media.AudioAttributes
import android.media.AudioManager
import android.media.SoundPool
import android.net.Uri
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.SoundChoice
import com.golddesk.mobile.data.TradeSoundEvent
import com.golddesk.mobile.data.TradeSounds

/**
 * Trade sounds, played two ways so each plays once:
 * - with the app closed, by the notification itself, on a channel per event
 *   ("Trade entered", "Take profit hit", "Stop loss hit", "Trade updates")
 *   that carries the sound, so Android's silent mode and Do Not Disturb apply;
 * - with the app open, the notification is posted silent and the sound plays
 *   here, through SoundPool, still only when the phone is not silenced.
 */
object TradeSoundPlayer {
    private val attributes: AudioAttributes = AudioAttributes.Builder()
        .setUsage(AudioAttributes.USAGE_NOTIFICATION_EVENT)
        .setContentType(AudioAttributes.CONTENT_TYPE_SONIFICATION)
        .build()
    private val lock = Any()
    private var pool: SoundPool? = null
    private val loaded = mutableMapOf<String, Int>()
    private val ready = mutableSetOf<Int>()
    private val waiting = mutableSetOf<Int>()

    private fun rawId(context: Context, name: String): Int =
        context.resources.getIdentifier(name, "raw", context.packageName)

    private fun soundUri(context: Context, name: String): Uri =
        Uri.parse("${ContentResolver.SCHEME_ANDROID_RESOURCE}://${context.packageName}/${rawId(context, name)}")

    /** The channel [event] posts on now, made (and the stale choices removed) if needed. */
    fun channel(context: Context, event: TradeSoundEvent, prefs: Prefs = Prefs(context)): String {
        val enabled = prefs.tradeSoundsEnabled
        val choice = prefs.tradeSound(event)
        val id = TradeSounds.channelId(event, choice, enabled)
        val nm = context.getSystemService(NotificationManager::class.java)
        if (nm.getNotificationChannel(id) == null) {
            val ch = NotificationChannel(id, TradeSounds.channelName(event, choice, enabled), NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "Sounds when the broker confirms it"
                val name = TradeSounds.rawName(event, if (enabled) choice else SoundChoice.NONE)
                if (name == null) setSound(null, null) else setSound(soundUri(context, name), attributes)
            }
            nm.createNotificationChannel(ch)
        }
        // Only the channel in use stays in Android's list.
        for (c in nm.notificationChannels) {
            if (c.id.startsWith("trade-sound-${event.key}-") && c.id != id) nm.deleteNotificationChannel(c.id)
        }
        return id
    }

    /** Make every event's channel as set now; call after a choice changes. */
    fun syncChannels(context: Context) {
        val prefs = Prefs(context)
        for (e in TradeSoundEvent.entries) channel(context, e, prefs)
    }

    /** Whether the phone would let a notification sound now (not silent, not Do Not Disturb). */
    private fun audible(context: Context): Boolean {
        val audio = context.getSystemService(AudioManager::class.java)
        val nm = context.getSystemService(NotificationManager::class.java)
        return audio.ringerMode == AudioManager.RINGER_MODE_NORMAL &&
            nm.currentInterruptionFilter <= NotificationManager.INTERRUPTION_FILTER_ALL
    }

    /** Play [event] as set, in the app; quiet when switched off, None, or the phone is silenced. */
    fun play(context: Context, event: TradeSoundEvent) {
        val prefs = Prefs(context)
        if (!prefs.tradeSoundsEnabled || !audible(context)) return
        TradeSounds.rawName(event, prefs.tradeSound(event))?.let { play(context.applicationContext, it) }
    }

    /** The ▶ in Settings: play [choice] for [event] now, whatever the switch says. */
    fun preview(context: Context, event: TradeSoundEvent, choice: SoundChoice) {
        TradeSounds.rawName(event, choice)?.let { play(context.applicationContext, it) }
    }

    private fun play(context: Context, name: String) {
        synchronized(lock) {
            val p = pool ?: SoundPool.Builder().setMaxStreams(3).setAudioAttributes(attributes).build().also { made ->
                made.setOnLoadCompleteListener { sp, id, status ->
                    synchronized(lock) {
                        if (status == 0) ready += id
                        if (waiting.remove(id) && status == 0) sp.play(id, 1f, 1f, 1, 0, 1f)
                    }
                }
                pool = made
            }
            val id = loaded[name] ?: rawId(context, name).takeIf { it != 0 }?.let { p.load(context, it, 1) }?.also { loaded[name] = it } ?: return
            if (id in ready) p.play(id, 1f, 1f, 1, 0, 1f) else waiting += id
        }
    }
}
