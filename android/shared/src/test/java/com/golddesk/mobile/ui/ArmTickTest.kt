package com.golddesk.mobile.ui

import org.junit.Assert.assertEquals
import org.junit.Test

class ArmTickTest {
    @Test
    fun oneTickNamesRealMoneyOnlyWhenTheAccountIsReal() {
        assertEquals("I have read this, and this is or may be real money", ArmWords.tick(real = true))
        assertEquals("I have read this", ArmWords.tick(real = false))
    }
}
