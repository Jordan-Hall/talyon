package com.golddesk.mobile.engine

import com.golddesk.mobile.data.TelegramStatus
import org.junit.Assert.assertEquals
import org.junit.Test

class TelegramResumeTest {
    private val now = 1_790_000_000_000L
    private val off = TelegramStatus(running = false, authorization = "stopped")

    @Test fun aLinkedAccountConnectsAgainAfterTheEngineRestarts() {
        assertEquals(TelegramResume.Step.Start, TelegramResume.step(true, off, now))
        assertEquals(TelegramResume.Step.Nothing, TelegramResume.step(true, off.copy(running = true, authorization = "authorizationStateReady"), now))
    }

    @Test fun neverWithoutTheOwnersSignInOrDuringTelegramsWait() {
        assertEquals(TelegramResume.Step.Nothing, TelegramResume.step(false, off, now))
        assertEquals(TelegramResume.Step.Nothing, TelegramResume.step(true, off.copy(retryAfterMs = now + 1), now))
    }

    @Test fun signedOutElsewhereForgetsTheLink() {
        assertEquals(TelegramResume.Step.Forget, TelegramResume.step(true, off.copy(running = true, authorization = "authorizationStateWaitPhoneNumber"), now))
    }

    @Test fun ownKeysWinOverTheApps() {
        val a = "a".repeat(32); val b = "b".repeat(32)
        assertEquals("""{"action":"start","api_id":7,"api_hash":"$a"}""", TelegramResume.request("7", a, 9, b).toString())
        assertEquals("""{"action":"start","api_id":9,"api_hash":"$b"}""", TelegramResume.request("", "", 9, b).toString())
        assertEquals("""{"action":"start"}""", TelegramResume.request("", "", 0, "").toString())
    }
}
