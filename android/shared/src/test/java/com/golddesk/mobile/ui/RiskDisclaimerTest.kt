package com.golddesk.mobile.ui

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RiskDisclaimerTest {
    @Test fun namesTheBrandAndDisclaimsLiability() {
        val text = RiskDisclaimer.paragraphs("Acme").joinToString(" ")
        assertTrue(text.contains("Acme"))
        assertTrue(text.contains("no liability"))
        assertTrue(text.contains("bugs"))
        assertTrue(text.contains("\"as is\""))
    }

    @Test fun askedUntilTheCurrentVersionIsAccepted() {
        assertFalse(RiskDisclaimer.accepted(0))
        assertFalse(RiskDisclaimer.accepted(RiskDisclaimer.VERSION - 1))
        assertTrue(RiskDisclaimer.accepted(RiskDisclaimer.VERSION))
    }
}
