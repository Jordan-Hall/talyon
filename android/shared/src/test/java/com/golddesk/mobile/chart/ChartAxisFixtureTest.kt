package com.golddesk.mobile.chart

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.double
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.util.Locale

/**
 * Verifies Android's chart axis step and label formatting against the shared
 * cross-platform fixture `fixtures/chart_axis_cases.json`.
 */
class ChartAxisFixtureTest {
    private fun locateFixture(): File {
        val candidates = listOf(
            File("fixtures/chart_axis_cases.json"),
            File("../fixtures/chart_axis_cases.json"),
            File("../../fixtures/chart_axis_cases.json"),
            File("../../../fixtures/chart_axis_cases.json"),
        )
        return candidates.firstOrNull { it.exists() }
            ?: error("Could not find fixtures/chart_axis_cases.json from ${File(".").absolutePath}")
    }

    @Test
    fun android_price_axis_matches_shared_cross_platform_fixture() {
        val root = Json.parseToJsonElement(locateFixture().readText()).jsonObject
        val cases = root["cases"]!!.jsonArray
        assertTrue("Expected non-empty fixture cases", cases.isNotEmpty())
        for (item in cases) {
            val c = item.jsonObject
            val symbol = c["symbol"]!!.jsonPrimitive.content
            val digits = c["digits"]!!.jsonPrimitive.int
            val min = c["min"]!!.jsonPrimitive.double
            val max = c["max"]!!.jsonPrimitive.double
            val maxLabels = c["maxLabels"]!!.jsonPrimitive.int
            val expectedStep = c["expectedStep"]!!.jsonPrimitive.double
            val expectedDecimals = c["expectedDecimals"]!!.jsonPrimitive.int
            val firstText = c["firstText"]!!.jsonPrimitive.content
            val lastText = c["lastText"]!!.jsonPrimitive.content

            val step = niceStep(max - min, maxLabels)
            assertEquals("$symbol step", expectedStep, step, 1e-9)
            val ticks = priceAxisTicks(min, max, maxLabels, digits)
            assertTrue("$symbol ticks non-empty", ticks.isNotEmpty())
            assertEquals("$symbol decimals", expectedDecimals, maxOf(digits, decimalsFor(step)))
            assertEquals("$symbol first tick", firstText, ticks.first().text)
            assertEquals("$symbol last tick", lastText, ticks.last().text)
        }
    }
}
