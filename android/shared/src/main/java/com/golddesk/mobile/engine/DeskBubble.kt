package com.golddesk.mobile.engine

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Person
import android.content.Context
import android.content.Intent
import android.content.pm.ShortcutInfo
import android.content.pm.ShortcutManager
import android.graphics.drawable.Icon
import android.os.Build
import androidx.annotation.RequiresApi
import com.golddesk.mobile.BubbleActivity
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.R

/**
 * The desk as a chat head: a floating bubble that sits over whatever you are
 * doing, showing the account, and opening a small panel when tapped.
 *
 * A bubble is a presentation of a notification, not a way to stay alive. It
 * buys no background execution and stops nothing being killed -- what keeps
 * the engine running is the foreground service. What this buys is the glance
 * and the one tap, while a trade is moving and you are in another app.
 *
 * Bubbles need the user's permission once, per app, and the system may decline
 * to float one (a low-memory device, a user who turned bubbles off). Every
 * entry point here degrades to an ordinary notification rather than failing.
 */
object DeskBubble {
    const val CHANNEL = "desk-bubble"
    private const val SHORTCUT = "desk-bubble-shortcut"
    private const val NOTIFICATION_ID = 42

    /** Bubbles arrived in Android 11. Below that this is simply unavailable. */
    fun supported(): Boolean = Build.VERSION.SDK_INT >= 30

    fun createChannel(context: Context) {
        if (Build.VERSION.SDK_INT < 26) return
        val channel = NotificationChannel(CHANNEL, "Desk bubble", NotificationManager.IMPORTANCE_HIGH)
        // A bubble can only float from a channel that is allowed to.
        if (Build.VERSION.SDK_INT >= 29) channel.setAllowBubbles(true)
        context.getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    }

    /**
     * Show (or refresh) the bubble. `title` is the line on the collapsed head's
     * preview -- the account's equity and open P&L -- and refreshing with the
     * same id updates in place rather than stacking.
     */
    @RequiresApi(30)
    fun show(context: Context, title: String, body: String) {
        createChannel(context)
        val target = Intent(context, BubbleActivity::class.java)
            .setAction(Intent.ACTION_VIEW)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_DOCUMENT)

        val icon = Icon.createWithResource(context, R.mipmap.ic_launcher)
        val person = Person.Builder().setName(BuildConfig.BRAND_NAME).setIcon(icon).setImportant(true).build()

        // A bubble must be backed by a long-lived shortcut, or the system
        // refuses to float it.
        val shortcut = ShortcutInfo.Builder(context, SHORTCUT)
            .setLongLived(true)
            .setShortLabel(BuildConfig.BRAND_NAME)
            .setIcon(icon)
            .setIntent(target)
            .setPerson(person)
            .build()
        runCatching { context.getSystemService(ShortcutManager::class.java).pushDynamicShortcut(shortcut) }

        val content = PendingIntent.getActivity(
            context, 0, target, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val bubble = Notification.BubbleMetadata.Builder(content, icon)
            // Tall enough for the numbers and the buttons, short enough to
            // leave the app underneath usable.
            .setDesiredHeight(380)
            .setAutoExpandBubble(false)
            .setSuppressNotification(false)
            .build()

        val notification = Notification.Builder(context, CHANNEL)
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setContentTitle(title)
            .setContentText(body)
            .setShortcutId(SHORTCUT)
            .setBubbleMetadata(bubble)
            .addPerson(person)
            .setStyle(Notification.MessagingStyle(person).also { it.addMessage(title, System.currentTimeMillis(), person) })
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .build()

        runCatching { context.getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification) }
    }

    fun hide(context: Context) {
        runCatching { context.getSystemService(NotificationManager::class.java).cancel(NOTIFICATION_ID) }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            runCatching { context.getSystemService(ShortcutManager::class.java).removeLongLivedShortcuts(listOf(SHORTCUT)) }
        }
    }
}
