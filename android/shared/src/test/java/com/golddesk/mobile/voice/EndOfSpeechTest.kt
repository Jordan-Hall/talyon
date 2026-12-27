package com.golddesk.mobile.voice

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.PI
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.random.Random

class EndOfSpeechTest {
    private val rate = 16_000

    private fun samples(millis: Int) = rate * millis / 1000

    /** A 220 Hz tone at [amplitude] (8000 is about -15 dBFS, a voice close to the phone). */
    private fun tone(millis: Int, amplitude: Double = 8000.0) =
        ShortArray(samples(millis)) { (amplitude * sin(2 * PI * 220 * it / rate)).roundToInt().toShort() }

    /** Room noise: random samples within +-[amplitude] (100 is about -55 dBFS). */
    private fun noise(millis: Int, amplitude: Int = 100, seed: Int = 7): ShortArray {
        val r = Random(seed)
        return ShortArray(samples(millis)) { r.nextInt(-amplitude, amplitude + 1).toShort() }
    }

    private fun silence(millis: Int) = ShortArray(samples(millis))

    private fun join(vararg parts: ShortArray): ShortArray {
        val out = ShortArray(parts.sumOf { it.size })
        var at = 0
        for (p in parts) { p.copyInto(out, at); at += p.size }
        return out
    }

    /** Feeds [sound] in chunks of [chunk] samples; returns the state and how many samples were fed when it ended (or all). */
    private fun run(sound: ShortArray, chunk: Int = 1_600, end: EndOfSpeech = EndOfSpeech(rate)): Pair<EndOfSpeech.State, Int> {
        var at = 0
        while (at < sound.size && !end.done) {
            val n = minOf(chunk, sound.size - at)
            end.feed(sound.copyOfRange(at, at + n))
            at += n
        }
        return end.state to at
    }

    @Test fun silenceInFrontDoesNotEndIt() {
        val (state, _) = run(join(noise(2_000)))
        assertEquals(EndOfSpeech.State.WAITING, state)
    }

    /** Stopped by hand: a recogniser given only the room makes words up. */
    @Test fun stoppingBeforeAnyoneSpeaksIsNotSpeech() {
        val quiet = EndOfSpeech(rate).also { it.feed(noise(1_500)) }
        assertFalse(quiet.heardSpeech)
        val spoken = EndOfSpeech(rate).also { it.feed(join(noise(400), tone(600))) }
        assertTrue(spoken.heardSpeech)
    }

    @Test fun speechThenAPauseEndsAfterThePause() {
        val sound = join(noise(500), tone(1_000), noise(2_000, seed = 9))
        val (state, fed) = run(sound, chunk = 320)
        assertEquals(EndOfSpeech.State.ENDED, state)
        // Ends 800 ms into the pause, give or take a chunk.
        val endedAt = fed * 1000 / rate
        assertTrue("ended at $endedAt ms", endedAt in 2_280..2_340)
    }

    @Test fun aPauseShorterThanTheEndSilenceKeepsListening() {
        val sound = join(noise(400), tone(600), noise(500, seed = 3), tone(600), noise(300, seed = 4))
        val (state, _) = run(sound)
        assertEquals(EndOfSpeech.State.SPEAKING, state)
    }

    @Test fun quietNoiseIsNotSpeech() {
        val (state, fed) = run(join(noise(6_000, amplitude = 300)))
        assertEquals(EndOfSpeech.State.NO_SPEECH, state)
        assertEquals(samples(5_000), fed)
    }

    @Test fun aClickIsNotSpeech() {
        val sound = join(noise(500), tone(100), noise(5_000, seed = 5))
        val (state, _) = run(sound)
        assertEquals(EndOfSpeech.State.NO_SPEECH, state)
    }

    @Test fun speechInANoisyRoomStillEnds() {
        // Noise about -35 dBFS, speech about -15 dBFS.
        val sound = join(noise(500, amplitude = 1_000), tone(1_000), noise(1_500, amplitude = 1_000, seed = 11))
        assertEquals(EndOfSpeech.State.ENDED, run(sound).first)
    }

    @Test fun theResultDoesNotDependOnTheChunkSize() {
        val sound = join(silence(300), noise(300), tone(700), noise(1_200, seed = 2))
        val exact = run(sound, chunk = 1).second
        // 300 ms silence + 300 ms noise + 700 ms speech, then 800 ms of pause.
        assertEquals(samples(2_100), exact)
        for (chunk in listOf(77, 320, 1_600, 4_096, sound.size)) {
            val (state, fed) = run(sound, chunk = chunk)
            assertEquals(EndOfSpeech.State.ENDED, state)
            // The sample that ends it is the same; only where the chunk that holds it ends differs.
            assertTrue("chunk $chunk fed $fed against $exact", fed >= exact && fed - exact < chunk)
        }
    }

    @Test fun moreSoundAfterTheEndChangesNothing() {
        val end = EndOfSpeech(rate)
        run(join(noise(400), tone(600), noise(1_000)), end = end)
        assertTrue(end.done)
        assertEquals(EndOfSpeech.State.ENDED, end.feed(tone(1_000)))
    }

    @Test fun onlyTheReadCountIsUsed() {
        val end = EndOfSpeech(rate)
        val loud = tone(1_000)
        // A read that returned no samples (or an error count) adds nothing.
        assertEquals(EndOfSpeech.State.WAITING, end.feed(loud, 0))
        assertEquals(EndOfSpeech.State.WAITING, end.feed(loud, -3))
        assertEquals(null, end.noiseDb)
    }

    @Test fun loudnessIsMeasuredInDbfs() {
        assertEquals(-100.0, EndOfSpeech.dbfs(0.0), 1e-9)
        assertEquals(0.0, EndOfSpeech.dbfs(32768.0 * 32768.0), 1e-9)
        assertEquals(-6.02, EndOfSpeech.dbfs(16384.0 * 16384.0), 0.01)
        assertFalse(EndOfSpeech.dbfs(1.0) < -100.0)
    }
}
