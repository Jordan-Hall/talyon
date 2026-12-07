package com.golddesk.mobile

import com.golddesk.mobile.ui.Step
import com.golddesk.mobile.ui.previousOnboardingStep
import org.junit.Assert.assertEquals
import org.junit.Test

class OnboardingTest {
    @Test fun backFromMt5RetainsTheBrandAccountStep() {
        assertEquals(Step.ACCOUNT, previousOnboardingStep(Step.MT5, true))
        assertEquals(Step.WELCOME, previousOnboardingStep(Step.ACCOUNT, true))
        assertEquals(Step.WELCOME, previousOnboardingStep(Step.MT5, false))
    }
}
