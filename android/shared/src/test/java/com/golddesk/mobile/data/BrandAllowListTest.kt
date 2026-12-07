package com.golddesk.mobile.data

import com.golddesk.mobile.BuildConfig
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Verifies the active brand flavour parses its configured allow-list cleanly. */
class BrandAllowListTest {
    @Test fun brandAllowListMatchesConfiguredSymbols() {
        val expected = BrandSymbols.parse(BuildConfig.BRAND_SYMBOLS)
        assertEquals(expected, BrandSymbols.allowed)
        assertTrue(BrandSymbols.allowed.isNotEmpty())
    }
}
