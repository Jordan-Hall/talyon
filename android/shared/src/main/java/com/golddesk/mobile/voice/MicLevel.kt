package com.golddesk.mobile.voice

import kotlin.math.sqrt

/**
 * How loud the microphone is right now, as 0..1 for the listening panel's sound waves. Pure Kotlin, so it is tested
 * on the JVM. Two sources: the offline model's own 16-bit recording ([fromPcm]) and Android's recogniser, which
 * reports its own loudness figure in onRmsChanged ([fromPlatformRms]).
 */
object MicLevel {
    /** Quieter than this (dBFS) shows as no movement: a quiet room. */
    const val FLOOR_DB = -55.0
    /** This loud (dBFS) or louder fills the waves: speaking close to the phone. */
    const val CEILING_DB = -15.0

    /** Android's onRmsChanged runs from about -2 (silence) to about 10 (loud speech); it is not dBFS. */
    const val PLATFORM_FLOOR = -2f
    const val PLATFORM_CEILING = 10f

    /** The mean square of the first [count] samples of [chunk] (0 when there are none). */
    fun meanSquare(chunk: ShortArray, count: Int = chunk.size): Double {
        val n = minOf(count.coerceAtLeast(0), chunk.size)
        if (n == 0) return 0.0
        var sum = 0.0
        for (i in 0 until n) { val s = chunk[i].toDouble(); sum += s * s }
        return sum / n
    }

    /** Root mean square of the first [count] samples, as a fraction of full scale (0..1). */
    fun rms(chunk: ShortArray, count: Int = chunk.size): Double = (sqrt(meanSquare(chunk, count)) / 32768.0).coerceIn(0.0, 1.0)

    /** A loudness in dBFS mapped onto 0..1 between [FLOOR_DB] and [CEILING_DB], clamped. */
    fun fromDbfs(db: Double): Float = ((db - FLOOR_DB) / (CEILING_DB - FLOOR_DB)).coerceIn(0.0, 1.0).toFloat()

    /** The level of one chunk of the recording, 0..1. */
    fun fromPcm(chunk: ShortArray, count: Int = chunk.size): Float = fromDbfs(EndOfSpeech.dbfs(meanSquare(chunk, count)))

    /** Android's onRmsChanged figure mapped onto 0..1, clamped. */
    fun fromPlatformRms(rmsdB: Float): Float {
        if (rmsdB.isNaN()) return 0f
        return ((rmsdB - PLATFORM_FLOOR) / (PLATFORM_CEILING - PLATFORM_FLOOR)).coerceIn(0f, 1f)
    }
}

/**
 * Steadies the level so the waves rise at once with a word and fall back gently after it, instead of jumping with
 * every chunk. [attack] and [release] are how far each new reading moves the level towards it (0..1).
 */
class LevelSmoother(private val attack: Float = 0.6f, private val release: Float = 0.15f) {
    var value: Float = 0f
        private set

    fun next(target: Float): Float {
        val t = if (target.isNaN()) 0f else target.coerceIn(0f, 1f)
        val rate = if (t > value) attack else release
        value = (value + (t - value) * rate).coerceIn(0f, 1f)
        return value
    }

    fun reset() { value = 0f }
}

/** The last [size] levels, oldest first: the bars of the sound waves, which scroll as new levels come in. */
class LevelHistory(val size: Int) {
    private val data = FloatArray(size.coerceAtLeast(1))
    private var start = 0

    fun push(level: Float) {
        data[start] = if (level.isNaN()) 0f else level.coerceIn(0f, 1f)
        start = (start + 1) % data.size
    }

    /** Oldest first, newest last. */
    fun values(): FloatArray = FloatArray(data.size) { data[(start + it) % data.size] }

    fun clear() { data.fill(0f); start = 0 }
}
