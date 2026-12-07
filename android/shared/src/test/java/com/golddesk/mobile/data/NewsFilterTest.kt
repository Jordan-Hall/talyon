package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The chart's news markers and the News screen's status line, against a
 * `/calendar` body in the engine's shape, built from the Forex Factory week of
 * 28 Sep 2026 (crates/talyon-core/tests/fixtures/ff_calendar_thisweek.json)
 * as read at 12:00 UTC on Wednesday 30 Sep, half an hour before Core PCE.
 */
class NewsFilterTest {

    // CoreClient's own configuration, so a field the engine renames fails here.
    private val json = Json { ignoreUnknownKeys = true; isLenient = true; encodeDefaults = true; explicitNulls = false }

    private fun ev(name: String, ccy: String, imp: String, ts: Long, away: Long, forecast: String = "null") =
        """{"name":"$name","currency":"$ccy","importance":"$imp","timestamp":$ts.0,"seconds_away":$away,
           "forecast":$forecast,"previous":null,"actual":null,"surprise":null,"surprise_pct":null,
           "expected_change":null,"released":false}"""

    private val body = """{
        "ok": true, "source": "feed", "path": null, "updated_ts": 1790769000.0, "age_secs": 600,
        "stale": false, "refresh_failed": false, "error": null, "last_attempt_ts": 1790769000.0,
        "next_attempt_ts": 1790770800.0, "note": null,
        "blackout": "Core PCE Price Index m/m in 5 min", "blackout_enabled": true,
        "events": [
          ${ev("Core PCE Price Index m/m", "USD", "high", 1790771400, 1800, "0.3")},
          ${ev("Final GDP q/q", "USD", "high", 1790771400, 1800, "1.5")},
          ${ev("Pending Home Sales m/m", "USD", "medium", 1790776800, 7200)},
          ${ev("German Prelim CPI m/m", "EUR", "medium", 1790762400, -7200)},
          ${ev("Current Account", "GBP", "low", 1790751600, -18000)},
          ${ev("CPI y/y", "AUD", "high", 1790731800, -37800, "4.1")},
          ${ev("Non-Farm Employment Change", "USD", "high", 1790944200, 174600, "90000")},
          ${ev("FOMC Member Bowman Speaks", "USD", "low", 1790590500, -179100)}
        ]
    }"""

    private val view: CalendarView = json.decodeFromString(CalendarView.serializer(), body)

    @Test
    fun theEnginesBodyDecodesIncludingATextBlackout() {
        // A Boolean blackout used to throw here and blank both screens.
        assertEquals("Core PCE Price Index m/m in 5 min", view.blackout)
        assertTrue(view.ok)
        assertEquals(600L, view.ageSecs)
        assertEquals(8, view.events.size)
    }

    @Test
    fun aGoldChartMarksTodaysRedFolderUsdReleases() {
        val shown = NewsFilter.forChart(view.events, "XAUUSD", "high").map { it.name }
        assertEquals(listOf("Core PCE Price Index m/m", "Final GDP q/q", "Non-Farm Employment Change"), shown)
    }

    @Test
    fun brokerSuffixesAndCaseDoNotHideNews() {
        val upper = view.events.map { it.copy(importance = it.importance.uppercase()) }
        assertEquals(3, NewsFilter.forChart(upper, "xauusd.r", "high").size)
        assertEquals(3, NewsFilter.forChart(view.events, "BTCUSD", "high").size)
    }

    @Test
    fun theMinimumImportanceWidensTheSet() {
        assertEquals(4, NewsFilter.forChart(view.events, "XAUUSD", "medium").size)
        assertEquals(5, NewsFilter.forChart(view.events, "XAUUSD", "low").size)
        // EURUSD also takes the EUR release; GBP and AUD never reach it.
        assertEquals(
            listOf("Core PCE Price Index m/m", "Final GDP q/q", "Pending Home Sales m/m", "German Prelim CPI m/m", "Non-Farm Employment Change"),
            NewsFilter.forChart(view.events, "EURUSD", "medium").map { it.name },
        )
    }

    @Test
    fun upcomingIsDecidedByTimeBecauseTheFeedHasNoActuals() {
        val upcoming = view.events.filter(NewsFilter::isUpcoming).map { it.name }
        assertEquals(listOf("Core PCE Price Index m/m", "Final GDP q/q", "Pending Home Sales m/m", "Non-Farm Employment Change"), upcoming)
    }

    @Test
    fun theStatusLineAlwaysSaysSomething() {
        assertEquals("News is 10 min old · refreshes every 30 min", NewsFilter.status(view))
        val failed = json.decodeFromString(
            CalendarView.serializer(),
            """{"ok":false,"source":"none","events":[],"refresh_failed":true,"error":"timed out",
               "note":"Could not load news: timed out. Trying again in 5 min.","blackout":null,"blackout_enabled":false}""",
        )
        assertEquals("Could not load news: timed out. Trying again in 5 min.", NewsFilter.status(failed))
        assertFalse(failed.ok)
        assertEquals("News is not available from the engine right now.", NewsFilter.status(CalendarView()))
    }
}
