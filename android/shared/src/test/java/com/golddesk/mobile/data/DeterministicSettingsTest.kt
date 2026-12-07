package com.golddesk.mobile.data

import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class DeterministicSettingsTest {
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    @Test fun modelAndSmallAccountPolicySurviveUnrelatedSettingsEdits() {
        val source = """{"strategies":[{"id":"det-xau-v1","enabled":false,
          "entry":{"kind":"deterministic","model":{"fast":8,"slow":32,"stop_distance":10.0},
          "small_account":{"enabled":true,"threshold_cash":750.0,"currency":"USD"}}}]}"""
        val settings = json.decodeFromString<CoreSettings>(source)
        val saved = json.parseToJsonElement(json.encodeToString(settings.copy(pollMs = 500))).jsonObject
        val before = json.parseToJsonElement(source).jsonObject["strategies"]!!.jsonArray[0].jsonObject["entry"]!!.jsonObject
        val after = saved["strategies"]!!.jsonArray[0].jsonObject["entry"]!!.jsonObject
        assertEquals(before["model"], after["model"])
        assertEquals(before["small_account"], after["small_account"])
        assertFalse(settings.strategies[0].enabled)
    }

    @Test fun legacyEntriesKeepTheirExistingDefaultKind() {
        val entry = json.decodeFromString<Entry>("{}")
        assertEquals("structure_break", entry.kind)
        assertEquals(emptyMap<String, Nothing>(), entry.model)
        assertEquals(emptyMap<String, Nothing>(), entry.smallAccount)
    }
}
