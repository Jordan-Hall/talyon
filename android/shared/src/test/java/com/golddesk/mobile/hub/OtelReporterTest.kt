package com.golddesk.mobile.hub

import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class OtelReporterTest {
    @Test
    fun w3cIdsHaveValidHexLengths() {
        val traceId = OtelReporter.newTraceId()
        val spanId = OtelReporter.newSpanId()
        assertEquals(32, traceId.length)
        assertEquals(16, spanId.length)
        assertTrue(traceId.all { it in '0'..'9' || it in 'a'..'f' })
        assertTrue(spanId.all { it in '0'..'9' || it in 'a'..'f' })
    }

    @Test
    fun otlpJsonScrubsSecretsAndPreservesMt5Diagnostics() {
        val span = OtelSpan(
            name = "mt5.engine.start",
            startMs = 1_795_820_000_000L,
            endMs = 1_795_820_002_350L,
            ok = false,
            errorMessage = "MT5 login failed: invalid credentials (retcode 10015)",
            attributes = mapOf(
                "mt5.login" to "27685493",
                "mt5.server" to "VantageMarkets-Live 6",
                "mt5.password" to "SuperSecretMt5Pass!",
                "access_token" to "jwt-top-secret",
            ),
        )
        val payload = OtelReporter.buildOtlpJson(
            serviceName = "golddesk-android",
            appVersion = "1.0.1795820000",
            tenantId = "tmt",
            deviceId = "dev-123",
            deviceModel = "SM-S928B",
            osVersion = "14",
            spans = listOf(span),
        )
        val raw = payload.toString()
        assertFalse(raw.contains("SuperSecretMt5Pass!"))
        assertFalse(raw.contains("jwt-top-secret"))
        assertTrue(raw.contains("VantageMarkets-Live 6"))
        assertTrue(raw.contains("27685493"))
        assertTrue(raw.contains("retcode 10015"))
        val otlpSpan = payload["resourceSpans"]!!.jsonArray[0].jsonObject["scopeSpans"]!!
            .jsonArray[0].jsonObject["spans"]!!.jsonArray[0].jsonObject
        assertEquals("2", otlpSpan["status"]!!.jsonObject["code"]!!.jsonPrimitive.content)
        assertEquals("mt5.engine.start", otlpSpan["name"]!!.jsonPrimitive.content)
    }
}
