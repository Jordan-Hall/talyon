package com.golddesk.mobile.data

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TelegramSignalPreviewTest {
    @Test
    fun parsesStandardGoldSignalWithZoneSlAndTps() {
        val p = TelegramSignalPreview.parse("GOLD BUY 3510-3514\nSL 3504\nTP1 3520\nTP2 3530")
        assertEquals("entry", p.kind)
        assertEquals("BUY XAUUSD", p.summary)
        assertTrue(p.detail.contains("3510–3514"))
        assertTrue(p.detail.contains("SL 3504"))
        assertTrue(p.detail.contains("3520"))
        assertTrue(p.warnings.isEmpty())
    }

    @Test
    fun parsesNas100AliasAndFlagsMissingStop() {
        val p = TelegramSignalPreview.parse("US100 SELL NOW @ 21450 TP1 21380")
        assertEquals("entry", p.kind)
        assertEquals("SELL NAS100", p.summary)
        assertTrue(p.warnings.any { "stop loss" in it.lowercase() })
    }

    @Test
    fun parsesManagementUpdate() {
        val p = TelegramSignalPreview.parse("Move SL to BE and close half now!")
        assertEquals("management", p.kind)
        assertTrue(p.detail.contains("MOVE SL"))
    }

    @Test
    fun ignoresChatter() {
        val p = TelegramSignalPreview.parse("Good morning team, London open in 15 minutes!")
        assertEquals("ignored", p.kind)
    }
}
