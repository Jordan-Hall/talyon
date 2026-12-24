package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Test

class OneClickChoiceTest {
    @Test fun offUntilTurnedOn() {
        assertEquals(OneClickChoice.OFF, OneClickChoice.of(stored = false, adopted = false, chosen = false))
        assertEquals(OneClickChoice.OFF, OneClickChoice.of(stored = false, adopted = true, chosen = false))
        assertEquals(OneClickChoice.OFF, OneClickChoice.of(stored = false, adopted = true, chosen = true))
    }

    @Test fun someoneWhoChoseItKeepsIt() {
        // Turned on before the version that turned it on for everybody, or turned on since.
        assertEquals(OneClickChoice.ON, OneClickChoice.of(stored = true, adopted = false, chosen = false))
        assertEquals(OneClickChoice.ON, OneClickChoice.of(stored = true, adopted = true, chosen = true))
    }

    @Test fun anOnThatMayNotBeTheirsIsAskedAbout() =
        assertEquals(OneClickChoice.ASK, OneClickChoice.of(stored = true, adopted = true, chosen = false))
}
