package com.golddesk.mobile.voice

/**
 * What the mic's panel shows, from tap to words. Pure, so it is tested on the JVM. The panel follows what the
 * engines report (these events), not their listening/working flags, which change in separate steps and would make
 * the panel flicker back to the text box between "Listening" and "Working out what you said…".
 */
sealed interface MicPanel {
    /** The text box shows; the mic is closed. */
    data object Idle : MicPanel
    /** The mic is open: sound waves, and what has been heard so far when the engine gives it. */
    data class Listening(val heard: String = "") : MicPanel
    /** The mic has closed and what was heard is being turned into words. */
    data object Recognising : MicPanel
    /** Listening ended with these words; the text box shows again, filled with them. */
    data class Filled(val text: String) : MicPanel
    /** Listening ended without words: what went wrong, in plain words, with what to do. */
    data class Problem(val message: String) : MicPanel

    /** True when the panel takes the place of the text box. */
    val covers: Boolean get() = this is Listening || this is Recognising || this is Problem
}

sealed interface MicEvent {
    /** The mic actually opened (after the permission was granted). */
    data object Started : MicEvent
    /** The person tapped to stop, or the engine heard the end of speech: the words are on their way. */
    data object Closed : MicEvent
    data class Partial(val heard: String) : MicEvent
    data class Heard(val text: String) : MicEvent
    data class Failed(val message: String) : MicEvent
    /** Cancel: nothing arrives after this, so the panel goes at once. */
    data object Cancelled : MicEvent
    /** "Type instead", or the words were taken into the box. */
    data object Dismissed : MicEvent
}

object ListeningFlow {
    fun next(state: MicPanel, event: MicEvent): MicPanel = when (event) {
        MicEvent.Started -> MicPanel.Listening()
        MicEvent.Closed -> if (state is MicPanel.Listening) MicPanel.Recognising else state
        is MicEvent.Partial -> if (state is MicPanel.Listening) MicPanel.Listening(event.heard.trim()) else state
        is MicEvent.Heard -> when (state) {
            // Words after a cancel or after the panel was closed are dropped.
            is MicPanel.Listening, MicPanel.Recognising -> {
                val t = event.text.trim()
                if (t.isEmpty()) MicPanel.Problem(NOT_CAUGHT) else MicPanel.Filled(t)
            }
            else -> state
        }
        // A problem shows whenever it comes: a refused permission arrives before the mic ever opened.
        is MicEvent.Failed -> MicPanel.Problem(event.message)
        MicEvent.Cancelled -> MicPanel.Idle
        MicEvent.Dismissed -> if (state is MicPanel.Problem || state is MicPanel.Filled) MicPanel.Idle else state
    }

    const val NOT_CAUGHT = "I did not catch that. Try again, or type it."
}
