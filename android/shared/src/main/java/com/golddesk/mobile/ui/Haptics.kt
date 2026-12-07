package com.golddesk.mobile.ui

import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.View
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalView

/**
 * What a vibration means. Each has its own feel, so "done" and "refused" can
 * be told apart without looking, and without relying on colour.
 */
enum class Haptic {
    /** A choice made: a tile, a segment, a chip. */
    Tick,
    /** An action went through: a trade placed or closed, armed, signed in. */
    Confirm,
    /** An action was refused or failed. */
    Reject,
    /** A new signal arrived. */
    Signal,
}

/**
 * The app's vibrations, through the view's own haptic feedback: no vibrate
 * permission, and the phone's touch-feedback setting is respected. Off when
 * the user turns it off in Settings ([enabled], kept in Prefs).
 */
object Haptics {
    @Volatile var enabled: Boolean = true

    fun play(view: View, haptic: Haptic) {
        if (!enabled) return
        val modern = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
        when (haptic) {
            Haptic.Tick -> view.performHapticFeedback(HapticFeedbackConstants.CLOCK_TICK)
            Haptic.Confirm -> view.performHapticFeedback(if (modern) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.VIRTUAL_KEY)
            Haptic.Reject -> view.performHapticFeedback(if (modern) HapticFeedbackConstants.REJECT else HapticFeedbackConstants.LONG_PRESS)
            Haptic.Signal -> {
                view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                view.postDelayed({ if (enabled) view.performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY) }, 140)
            }
        }
    }
}

/** Plays a [Haptic] from the current screen. */
@Composable
fun rememberHaptic(): (Haptic) -> Unit {
    val view = LocalView.current
    return remember(view) { { h: Haptic -> Haptics.play(view, h) } }
}
