package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Test

class InstallGateTest {
    private val s = 31 // Android 12
    private val r = 30 // Android 11

    private fun bg(sdk: Int = s, engine: Boolean = false, writes: Int = 0) =
        InstallGate.decide(sdk, userTapped = false, appForeground = false, engineRunning = engine, writesInFlight = writes)

    @Test fun `out of sight with nothing trading installs quietly on Android 12 and later`() {
        assertEquals(InstallStep.Install, bg())
        assertEquals(InstallStep.Install, bg(sdk = 35))
    }

    @Test fun `the app on screen is never replaced on its own`() {
        assertEquals(InstallStep.Notify, InstallGate.decide(s, userTapped = false, appForeground = true, engineRunning = false, writesInFlight = 0))
    }

    @Test fun `a running phone engine means a notification, not an install`() {
        assertEquals(InstallStep.Notify, bg(engine = true))
    }

    @Test fun `an order on the wire holds the install back`() {
        assertEquals(InstallStep.Notify, bg(writes = 1))
        assertEquals(InstallStep.Wait, InstallGate.decide(s, userTapped = true, appForeground = true, engineRunning = true, writesInFlight = 2))
    }

    @Test fun `before Android 12 every install would ask, so the background job only notifies`() {
        assertEquals(InstallStep.Notify, bg(sdk = r))
        assertEquals(InstallStep.Notify, bg(sdk = 26))
    }

    @Test fun `the user's tap installs whatever else is going on, once writes are done`() {
        assertEquals(InstallStep.Install, InstallGate.decide(r, userTapped = true, appForeground = true, engineRunning = true, writesInFlight = 0))
        assertEquals(InstallStep.Install, InstallGate.decide(s, userTapped = true, appForeground = false, engineRunning = false, writesInFlight = 0))
    }

    @Test fun `writes in flight count up and down and never go below zero`() {
        val before = WritesInFlight.count
        WritesInFlight.begin(); WritesInFlight.begin()
        assertEquals(before + 2, WritesInFlight.count)
        WritesInFlight.end(); WritesInFlight.end()
        assertEquals(before, WritesInFlight.count)
        if (before == 0) { WritesInFlight.end(); assertEquals(0, WritesInFlight.count) }
    }
}
