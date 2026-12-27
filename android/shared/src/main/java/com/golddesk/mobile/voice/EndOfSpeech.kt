package com.golddesk.mobile.voice

import kotlin.math.log10
import kotlin.math.sqrt

/**
 * Ends offline listening by itself when the person stops talking: fed the microphone's 16-bit samples chunk by chunk,
 * it measures the loudness of each 20 ms frame against the room's own noise (the quietest frame of the first 300 ms,
 * and any quieter frame after) and says when there has been speech followed by a pause. Pure Kotlin, so it is tested
 * on synthetic sound; the result does not depend on how the samples are cut into chunks.
 *
 *  - A frame is speech when it is at least [marginDb] above the noise and above [minSpeechDb] (dBFS).
 *  - Listening becomes [State.SPEAKING] after [minSpeechMillis] of speech frames (a pause of 150 ms or more before
 *    that starts the count again, so a click or a cough on its own is not speech).
 *  - Then [endSilenceMillis] without speech is [State.ENDED].
 *  - Nothing that counts as speech within [noSpeechMillis] is [State.NO_SPEECH].
 */
class EndOfSpeech(
    sampleRate: Int = MoonshineConfig.SAMPLE_RATE,
    private val frameMillis: Int = 20,
    private val calibrateMillis: Int = 300,
    private val minSpeechMillis: Int = 250,
    private val endSilenceMillis: Int = 800,
    private val noSpeechMillis: Int = 5_000,
    private val marginDb: Double = 10.0,
    private val minSpeechDb: Double = -45.0,
) {
    enum class State { WAITING, SPEAKING, ENDED, NO_SPEECH }

    var state: State = State.WAITING
        private set

    /** The noise level the threshold is measured from, in dBFS (null until the first frame). */
    var noiseDb: Double? = null
        private set

    private val frameSize = (sampleRate * frameMillis / 1000).coerceAtLeast(1)
    private var sumSquares = 0.0
    private var inFrame = 0
    private var frames = 0
    private var speechRun = 0
    private var quietRun = 0

    private val calibrateFrames get() = calibrateMillis / frameMillis
    private fun framesFor(millis: Int) = (millis + frameMillis - 1) / frameMillis

    /** True once listening should stop ([State.ENDED] or [State.NO_SPEECH]). */
    val done: Boolean get() = state == State.ENDED || state == State.NO_SPEECH

    /** True once somebody has spoken. Without it the recording is only the room, and a recogniser makes words up from that. */
    val heardSpeech: Boolean get() = state == State.SPEAKING || state == State.ENDED

    /** Adds the first [count] samples of [chunk]; returns the state after them. Once done, more sound changes nothing. */
    fun feed(chunk: ShortArray, count: Int = chunk.size): State {
        val n = minOf(count.coerceAtLeast(0), chunk.size)
        for (i in 0 until n) {
            if (done) break
            val s = chunk[i].toDouble()
            sumSquares += s * s
            if (++inFrame == frameSize) {
                frame(sumSquares / frameSize)
                sumSquares = 0.0
                inFrame = 0
            }
        }
        return state
    }

    private fun frame(meanSquare: Double) {
        frames++
        val db = dbfs(meanSquare)
        val before = noiseDb
        // The noise: the quietest frame of the first [calibrateMillis]; after that a quieter frame lowers it at once
        // and a louder frame that is not speech raises it slowly (a fan switched on).
        if (before == null || db < before) noiseDb = db
        val noise = noiseDb ?: db
        val speech = db >= maxOf(noise + marginDb, minSpeechDb)
        if (!speech && frames > calibrateFrames && db > noise) noiseDb = noise + (db - noise) * 0.05
        if (speech) { speechRun++; quietRun = 0 } else quietRun++
        when (state) {
            State.WAITING -> {
                if (!speech && quietRun >= framesFor(150)) speechRun = 0
                if (speechRun >= framesFor(minSpeechMillis)) state = State.SPEAKING
                else if (frames >= framesFor(noSpeechMillis)) state = State.NO_SPEECH
            }
            State.SPEAKING -> if (quietRun >= framesFor(endSilenceMillis)) state = State.ENDED
            State.ENDED, State.NO_SPEECH -> Unit
        }
    }

    companion object {
        /** The loudness of a frame in dB relative to full scale (a full-scale square wave is 0); silence is -100. */
        fun dbfs(meanSquare: Double): Double {
            if (meanSquare <= 0.0) return -100.0
            return (20 * log10(sqrt(meanSquare) / 32768.0)).coerceAtLeast(-100.0)
        }
    }
}
