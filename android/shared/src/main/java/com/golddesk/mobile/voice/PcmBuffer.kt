package com.golddesk.mobile.voice

/**
 * The microphone's 16-bit mono PCM, held in memory up to a maximum length, then handed to the recogniser as floats
 * in -1..1. Pure Kotlin so it can be tested; nothing here touches the audio hardware or the disk.
 */
class PcmBuffer(val sampleRate: Int = MoonshineConfig.SAMPLE_RATE, maxSeconds: Int = MoonshineConfig.MAX_SECONDS) {
    val capacity: Int = sampleRate * maxSeconds
    private val data = ShortArray(capacity)

    var size: Int = 0
        private set

    /** True once the maximum length is reached: the caller stops recording. */
    val full: Boolean get() = size >= capacity

    val millis: Long get() = size * 1000L / sampleRate

    /** At least [minMillis] of sound: shorter than that was a tap on the mic, not speech. */
    fun isUsable(minMillis: Int = MoonshineConfig.MIN_MILLIS): Boolean = millis >= minMillis

    /** Adds the first [count] samples of [chunk]; returns how many fitted (the rest is dropped at the maximum). */
    fun append(chunk: ShortArray, count: Int = chunk.size): Int {
        val n = minOf(count.coerceAtLeast(0), chunk.size, capacity - size)
        if (n > 0) { System.arraycopy(chunk, 0, data, size, n); size += n }
        return n
    }

    fun floats(): FloatArray = FloatArray(size) { data[it] / 32768f }

    fun clear() { size = 0 }
}
