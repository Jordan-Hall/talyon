package com.golddesk.mobile.hub

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class ScreenshotScaleTest {
    @Test fun smallPictureIsKept() {
        assertEquals(1200 to 800, ScreenshotScale.fit(1200, 800))
        assertEquals(1600 to 900, ScreenshotScale.fit(1600, 900))
    }

    @Test fun longEdgeIsCappedAndShapeKept() {
        assertEquals(1600 to 800, ScreenshotScale.fit(3200, 1600))
        assertEquals(900 to 1600, ScreenshotScale.fit(1800, 3200))
        assertEquals(1600 to 1, ScreenshotScale.fit(40000, 1))
    }

    @Test fun emptyPictureIsRefused() {
        try {
            ScreenshotScale.fit(0, 10)
            fail("no size")
        } catch (_: IllegalArgumentException) {
        }
    }

    @Test fun sampleSizeNeverDropsBelowTheCap() {
        assertEquals(1, ScreenshotScale.sampleSize(1600, 900))
        assertEquals(1, ScreenshotScale.sampleSize(3199, 100))
        assertEquals(2, ScreenshotScale.sampleSize(3200, 100))
        assertEquals(4, ScreenshotScale.sampleSize(4000, 6400))
    }

    @Test fun mimeChecks() {
        assertTrue(ScreenshotScale.isAllowedMime("image/png"))
        assertTrue(ScreenshotScale.isAllowedMime("IMAGE/JPEG; charset=x"))
        assertTrue(ScreenshotScale.isAllowedMime("image/jpg"))
        assertTrue(ScreenshotScale.isAllowedMime("image/webp"))
        assertFalse(ScreenshotScale.isAllowedMime("image/gif"))
        assertFalse(ScreenshotScale.isAllowedMime("application/pdf"))
        assertFalse(ScreenshotScale.isAllowedMime(null))
    }
}
