package com.golddesk.mobile.hub

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PushWordsTest {
    private val ours = listOf("https://push.talyon.example")

    @Test
    fun anAddressOnOurServerIsAllowedAndNtfyShIsNot() {
        assertTrue(PushWords.allowed("https://push.talyon.example/upAbC123?up=1", ours))
        assertTrue(PushWords.allowed("https://PUSH.talyon.example:443/upAbC123", ours))
        assertFalse(PushWords.allowed("https://ntfy.sh/upAbC123?up=1", ours))
        assertFalse(PushWords.allowed("http://push.talyon.example/upAbC123", ours))
        assertFalse(PushWords.allowed("https://push.talyon.example.evil.example/up1", ours))
        assertFalse(PushWords.allowed("not a url", ours))
    }

    @Test
    fun theWordsNameTheAppAndTheServer() {
        val install = PushWords.install("https://push.talyon.example")
        assertTrue(install.contains("ntfy") && install.contains("Default server") && install.contains("https://push.talyon.example"))
        assertTrue(PushWords.wrongServer("https://push.talyon.example").contains("https://push.talyon.example"))
        assertFalse(PushWords.install(null).contains("null"))
    }
}
