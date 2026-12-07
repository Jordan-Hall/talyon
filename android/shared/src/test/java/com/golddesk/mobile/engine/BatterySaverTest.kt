package com.golddesk.mobile.engine

import org.junit.Assert.assertEquals
import org.junit.Test

class BatterySaverTest {
    @Test fun theNotificationNamesBatterySaverOnlyWhenItIsOn() {
        assertEquals("2 positions · armed · Battery saver is on", BatterySaver.notificationBody("2 positions · armed", saverOn = true))
        assertEquals("2 positions · armed", BatterySaver.notificationBody("2 positions · armed", saverOn = false))
    }

    @Test fun theNoteIsAppendedAfterAnEmptyBodyWithoutChangingIt() {
        assertEquals("", BatterySaver.notificationBody("", saverOn = false))
        assertEquals(" · Battery saver is on", BatterySaver.notificationBody("", saverOn = true))
    }
}
