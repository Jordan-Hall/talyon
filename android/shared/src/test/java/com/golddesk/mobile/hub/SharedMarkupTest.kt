package com.golddesk.mobile.hub

import com.golddesk.mobile.chart.DrawKind
import com.golddesk.mobile.chart.Drawing
import com.golddesk.mobile.chart.Pt
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SharedMarkupTest {
    private val t0 = 1_790_000_000L

    private fun line(kind: DrawKind = DrawKind.HLine, points: List<Pt> = List(kind.points) { Pt(t0 + it * 3600, 4390.5 + it) }, text: String = "", keepPrivate: Boolean = false, alert: Boolean = false, color: Long = 0xFFE0B25C, width: Float = 2f, timeframe: String = "") =
        Drawing(id = "0b9f-line_1", symbol = "XAUUSD", kind = kind, points = points, text = text, keepPrivate = keepPrivate, alert = alert, color = color, width = width, timeframe = timeframe)

    // ---- 1. shapes ------------------------------------------------------------------

    @Test
    fun theSixSharedKindsMapToTheHubsShapes() {
        assertEquals("hline", MarkupShapes.shapeOf(DrawKind.HLine))
        assertEquals("hray", MarkupShapes.shapeOf(DrawKind.HRay))
        assertEquals("trend_line", MarkupShapes.shapeOf(DrawKind.TrendLine))
        assertEquals("ray", MarkupShapes.shapeOf(DrawKind.Ray))
        assertEquals("rect", MarkupShapes.shapeOf(DrawKind.Rect))
        assertEquals("text", MarkupShapes.shapeOf(DrawKind.Text))
        for (k in DrawKind.entries) MarkupShapes.shapeOf(k)?.let { assertEquals(k, MarkupShapes.kindOf(it)) }
    }

    @Test
    fun kindsTheHubRefusesHaveNoShapeAndNoShareAction() {
        for (k in listOf(DrawKind.Fib, DrawKind.FibExt, DrawKind.Channel, DrawKind.Arrow, DrawKind.Ellipse, DrawKind.VLine)) {
            assertNull(k.name, MarkupShapes.shapeOf(k))
            assertFalse(k.name, MarkupShapes.shareable(k))
            assertTrue(SharedDrawings.outgoing(line(k)) is Outgoing.NotShared)
        }
        assertNull(MarkupShapes.kindOf("fib"))
        assertNull(MarkupShapes.kindOf("ellipse"))
    }

    // ---- 2. colours -------------------------------------------------------------------

    @Test
    fun coloursConvertBothWays() {
        assertEquals("#E0B25C", MarkupColour.toHex(0xFFE0B25C))
        assertEquals("#4ECB8D", MarkupColour.toHex(0x804ECB8D)) // alpha is dropped
        assertEquals("#000000", MarkupColour.toHex(0xFF000000))
        assertEquals(0xFFE0B25C, MarkupColour.fromHex("#E0B25C"))
        assertEquals(0xFFE0B25C, MarkupColour.fromHex("#e0b25c"))
        assertEquals(0xFFFFFFFF, MarkupColour.fromHex("FFFFFF"))
        for (c in listOf(0xFFE0B25C, 0xFF4ECB8D, 0xFFE5484D, 0xFF7FA8D9, 0xFFFFFFFF, 0xFFB57BEE)) {
            assertEquals(c, MarkupColour.fromHex(MarkupColour.toHex(c)))
        }
    }

    @Test
    fun aColourThatIsNotOneIsNull() {
        for (bad in listOf(null, "", "#E0B25", "#E0B25C0", "red", "#GGGGGG", "#E0B25C;x")) assertNull(bad, MarkupColour.fromHex(bad))
    }

    // ---- 3. text ------------------------------------------------------------------------

    @Test
    fun labelsLoseLineBreaksAndControlCharacters() {
        assertEquals("Support zone here", MarkupText.sanitise("Support\nzone\r\n\there"))
        assertEquals("Buy", MarkupText.sanitise("B\u0000u\u0007y\u007F"))
        assertEquals("Take profit", MarkupText.sanitise("  Take   profit  "))
        assertEquals("", MarkupText.sanitise("\n\t\r"))
    }

    @Test
    fun labelsLoseCharactersThatReorderText() {
        assertEquals("abc", MarkupText.sanitise("a‮b⁦c‏"))
    }

    @Test
    fun labelsAreCutAt200CharactersWithoutSplittingOne() {
        assertEquals(200, MarkupText.sanitise("x".repeat(500)).length)
        val emoji = "🚀" // one character, two UTF-16 units
        val cut = MarkupText.sanitise(emoji.repeat(250))
        assertEquals(200, cut.codePointCount(0, cut.length))
        assertTrue(cut.endsWith(emoji))
        // A lone half of a pair is not a character at all.
        assertEquals("ab", MarkupText.sanitise("a\uD83Db"))
    }

    // ---- a drawing, out and back ------------------------------------------------------

    @Test
    fun aLineGoesOutAsTheSevenFieldsTheHubTakes() {
        val out = SharedDrawings.outgoing(line(DrawKind.HLine, text = "Support\nlevel", alert = true, width = 2.3f, timeframe = "h1")) as Outgoing.Ready
        assertEquals("0b9f-line_1", out.id)
        assertEquals(WireDrawing("hline", listOf(t0 to 4390.5), "Support level", "#E0B25C", 2.3, true, "H1"), out.wire)
        val body: JsonObject = out.wire.body()
        assertEquals(setOf("shape", "points", "text", "colour", "width", "alert", "timeframe"), body.keys)
        assertEquals("""[[$t0,4390.5]]""", body["points"].toString())
    }

    @Test
    fun onlyLinesAlert() {
        assertFalse((SharedDrawings.outgoing(line(DrawKind.Rect, alert = true)) as Outgoing.Ready).wire.alert)
        assertFalse((SharedDrawings.outgoing(line(DrawKind.Text, alert = true, text = "x")) as Outgoing.Ready).wire.alert)
        assertTrue((SharedDrawings.outgoing(line(DrawKind.Ray, alert = true)) as Outgoing.Ready).wire.alert)
    }

    @Test
    fun whatTheHubWouldRefuseStaysOnThePhone() {
        assertTrue(SharedDrawings.outgoing(line(keepPrivate = true)) is Outgoing.NotShared)
        assertTrue(SharedDrawings.outgoing(line(points = listOf(Pt(0, 4390.0)))) is Outgoing.NotShared)
        assertTrue(SharedDrawings.outgoing(line(points = listOf(Pt(t0, 0.0)))) is Outgoing.NotShared)
        assertTrue(SharedDrawings.outgoing(line(points = listOf(Pt(t0, Double.NaN)))) is Outgoing.NotShared)
        assertTrue(SharedDrawings.outgoing(line(DrawKind.TrendLine, points = listOf(Pt(t0, 1.0)))) is Outgoing.NotShared)
        val wide = (SharedDrawings.outgoing(line(width = 40f)) as Outgoing.Ready).wire
        assertEquals(10.0, wide.width, 0.0)
        assertEquals("", (SharedDrawings.outgoing(line(timeframe = "W1")) as Outgoing.Ready).wire.timeframe)
    }

    @Test
    fun drawingIdsAreOnesTheHubAccepts() {
        val uuid = "5f0c7a52-3a1e-4b8e-9d7e-0c3f1a2b4c5d"
        assertEquals(uuid, SharedDrawings.hubId(uuid))
        assertEquals("auto_level_4390_5", SharedDrawings.hubId("auto:level/4390.5"))
        // The same id always maps the same way, so a later change or delete finds it.
        assertEquals(SharedDrawings.hubId("a b:c"), SharedDrawings.hubId("a b:c"))
        assertEquals("a_b_c", SharedDrawings.hubId("a b:c"))
        assertEquals(64, SharedDrawings.hubId("x".repeat(80) + "!").length)
        assertEquals("d", SharedDrawings.hubId(""))
    }

    @Test
    fun aBrokersLowerCaseSuffixStillMatchesTheHubsUpperCaseSymbol() {
        // The hub stores symbols upper case: XAUUSD.r comes back as XAUUSD.R.
        assertTrue(SharedDrawings.sameSymbol("XAUUSD.R", "XAUUSD.r"))
        assertTrue(SharedDrawings.sameSymbol("BTCUSD", "BTCUSD"))
        assertFalse(SharedDrawings.sameSymbol("XAUUSD", "XAUUSD.r"))
    }

    @Test
    fun someoneElsesDrawingComesBackLockedAndTheSameShape() {
        val mine = line(DrawKind.Rect, text = "Zone", color = 0xFF7FA8D9)
        val wire = (SharedDrawings.outgoing(mine) as Outgoing.Ready).wire
        val stored = HubSharedDrawing(id = "0b9f-line_1", kind = "zone", shape = wire.shape, points = wire.points.map { listOf(it.first.toDouble(), it.second) }, text = wire.text, colour = wire.colour, width = wire.width, timeframe = wire.timeframe)
        assertEquals(wire, stored.wire())
        val back = SharedDrawings.incoming(stored, "XAUUSD")!!
        assertEquals(DrawKind.Rect, back.kind)
        assertEquals(mine.points, back.points)
        assertEquals(0xFF7FA8D9, back.color)
        assertEquals("Zone", back.text)
        assertTrue(back.locked)
        assertFalse(back.alert)
        assertNull(SharedDrawings.incoming(stored.copy(shape = "fib"), "XAUUSD"))
        assertNull(SharedDrawings.incoming(stored.copy(points = listOf(listOf(1.0, 2.0))), "XAUUSD"))
    }

    @Test
    fun onlyLinesTheHubIsMissingAreSentOnSync() {
        val a = line().copy(id = "a"); val b = line().copy(id = "b"); val c = line(DrawKind.Fib).copy(id = "c")
        val onHub = listOf(HubSharedDrawing(id = "a", shape = "hline", points = listOf(listOf(t0.toDouble(), 1.0))))
        assertEquals(listOf("b"), SharedDrawings.missing(listOf(a, b, c), onHub).map { it.id })
    }

    // ---- stream frames -----------------------------------------------------------------

    private val chartJson = """{"id":7,"owner":{"id":3,"name":"Jordan"},"symbol":"XAUUSD","timeframe":"H1","visibility":"followers","live":true,"version":12,"created_ms":1,"updated_ms":2}"""
    private val drawingJson = """{"id":"d1","kind":"level","shape":"hline","points":[[1790000000,4390.5]],"text":"Support","colour":"#E0B25C","width":2.0,"alert":false,"timeframe":"","estimated":false,"created_ms":1,"updated_ms":2}"""

    @Test
    fun markupFramesAreReadAsTheHubSendsThem() {
        val settings = HubFrame.parse("""{"type":"chart","chart_id":7,"version":12,"chart":$chartJson}""") as HubFrame.Markup
        assertEquals(MarkupFrame.Settings(7, 12, HubJson.decodeFromString(HubChart.serializer(), chartJson)), settings.frame)
        val put = (HubFrame.parse("""{"type":"markup","chart_id":7,"version":13,"drawing":$drawingJson}""") as HubFrame.Markup).frame as MarkupFrame.Put
        assertEquals(listOf(listOf(1_790_000_000.0, 4390.5)), put.drawing.points)
        assertEquals(MarkupFrame.Deleted(7, 14, "d1"), (HubFrame.parse("""{"type":"markup_deleted","chart_id":7,"version":14,"drawing_id":"d1"}""") as HubFrame.Markup).frame)
        assertEquals(MarkupFrame.Gone(7, 14), (HubFrame.parse("""{"type":"chart_gone","chart_id":7,"version":14}""") as HubFrame.Markup).frame)
    }

    @Test
    fun aBrokenMarkupFrameIsIgnoredNotFatal() {
        assertEquals(HubFrame.Other("markup"), HubFrame.parse("""{"type":"markup","chart_id":7,"version":13}"""))
        assertEquals(HubFrame.Other("chart_gone"), HubFrame.parse("""{"type":"chart_gone","version":13}"""))
        assertEquals(HubFrame.Other("later"), HubFrame.parse("""{"type":"later"}"""))
    }

    @Test
    fun theHubsAnswersDecode() {
        val me = HubJson.decodeFromString(HubMe.serializer(), """{"user":{"id":3,"email":"a@b.c","provider":true},"tenant":{"id":"talyon","name":"Talyon","switches":{"providers_can_share":true,"members_can_share":false,"live_streaming":true,"copy_markup":false}},"accounts":[]}""")
        assertTrue(me.user.provider)
        assertEquals(HubSwitches(providersCanShare = true, liveStreaming = true), me.tenant!!.switches)
        val listed = HubJson.decodeFromString(HubChart.serializer(), chartJson.dropLast(1) + ""","mine":true,"copying":false,"drawings":4}""")
        assertEquals(4, listed.drawingCount)
        assertTrue(listed.mine)
        val full = HubJson.decodeFromString(HubMarkup.serializer(), """{"version":12,"copying":true,"drawings":[$drawingJson],"chart":$chartJson}""")
        assertEquals(1, full.drawings.size)
        assertTrue(full.copying)
        val switches = HubJson.encodeToJsonElement(HubSwitches.serializer(), HubSwitches(copyMarkup = true)).jsonObject
        // The whole set, every time: a switch left out is turned off by the hub.
        assertEquals(
            setOf("providers_can_share", "members_can_share", "live_streaming", "copy_markup", "public_scripts", "journal", "live_calls", "hubs_and_events", "trader_profiles", "orderflow", "orderflow_gold_hub"),
            switches.keys,
        )
    }

    // ---- 4 and 5. versions, gaps and resync ----------------------------------------------

    private val chart = HubJson.decodeFromString(HubChart.serializer(), chartJson)
    private fun drawing(id: String) = HubJson.decodeFromString(HubSharedDrawing.serializer(), drawingJson).copy(id = id)
    private fun markup(version: Long, vararg ids: String, copying: Boolean = false) = HubMarkup(chart.copy(version = version), version, ids.map { drawing(it) }, copying)

    @Test
    fun aFrameForAnUnknownChartMeansFetchIt() {
        val t = MarkupTracker()
        assertEquals(MarkupTracker.Step.Fetch(7), t.onFrame(MarkupFrame.Put(7, 13, drawing("d1"))))
        assertEquals(MarkupTracker.Step.Fetch(7), t.onFrame(MarkupFrame.Settings(7, 13, chart)))
        // Nothing to drop, and fetching a chart that is gone would only be refused.
        assertEquals(MarkupTracker.Step.Ignored, t.onFrame(MarkupFrame.Gone(7, 13)))
    }

    @Test
    fun theNextVersionAppliesAndOldOnesAreIgnored() {
        val t = MarkupTracker()
        t.install(markup(12, "d1"))
        assertEquals(MarkupTracker.Step.Applied(7), t.onFrame(MarkupFrame.Put(7, 13, drawing("d2"))))
        assertEquals(setOf("d1", "d2"), t.get(7)!!.drawings.keys)
        assertEquals(MarkupTracker.Step.Ignored, t.onFrame(MarkupFrame.Put(7, 13, drawing("d3"))))
        assertEquals(MarkupTracker.Step.Ignored, t.onFrame(MarkupFrame.Deleted(7, 10, "d1")))
        assertEquals(MarkupTracker.Step.Applied(7), t.onFrame(MarkupFrame.Deleted(7, 14, "d1")))
        assertEquals(setOf("d2"), t.get(7)!!.drawings.keys)
        assertEquals(14L, t.get(7)!!.version)
    }

    @Test
    fun aGapInVersionsMeansFetchAgain() {
        val t = MarkupTracker()
        t.install(markup(12, "d1"))
        assertEquals(MarkupTracker.Step.Fetch(7), t.onFrame(MarkupFrame.Put(7, 15, drawing("d2"))))
        // Nothing was applied out of order.
        assertEquals(setOf("d1"), t.get(7)!!.drawings.keys)
    }

    @Test
    fun framesDuringAFetchAreReplayedOnTheAnswer() {
        val t = MarkupTracker()
        assertTrue(t.beginFetch(7))
        assertFalse(t.beginFetch(7)) // one read per chart at a time
        assertEquals(MarkupTracker.Step.Ignored, t.onFrame(MarkupFrame.Put(7, 12, drawing("old"))))
        assertEquals(MarkupTracker.Step.Ignored, t.onFrame(MarkupFrame.Put(7, 13, drawing("new"))))
        val steps = t.install(markup(12, "d1", "old"))
        assertEquals(listOf(MarkupTracker.Step.Applied(7), MarkupTracker.Step.Applied(7)), steps)
        assertEquals(setOf("d1", "old", "new"), t.get(7)!!.drawings.keys)
        assertEquals(13L, t.get(7)!!.version)
        assertFalse(t.isFetching(7))
    }

    @Test
    fun anOlderAnswerDoesNotUndoNewerFrames() {
        val t = MarkupTracker()
        t.install(markup(12, "d1"))
        t.onFrame(MarkupFrame.Put(7, 13, drawing("d2")))
        assertEquals(emptyList<MarkupTracker.Step>(), t.install(markup(12, "d1")))
        assertEquals(setOf("d1", "d2"), t.get(7)!!.drawings.keys)
    }

    @Test
    fun onEveryHelloEveryHeldChartIsReadAgain() {
        val t = MarkupTracker()
        t.install(markup(12, "d1"))
        t.install(HubMarkup(chart.copy(id = 9), 3, emptyList(), copying = true))
        assertEquals(setOf(7L, 9L), t.known())
    }

    // ---- 6. gone -----------------------------------------------------------------------------

    @Test
    fun chartGoneDropsTheChartWhateverItsVersion() {
        val t = MarkupTracker()
        t.install(markup(14, "d1", copying = true))
        // A delete sends the version it had, not one more.
        assertEquals(MarkupTracker.Step.Gone(7, wasCopying = true, owner = "Jordan"), t.onFrame(MarkupFrame.Gone(7, 14)))
        assertNull(t.get(7))
    }

    @Test
    fun aChartTheHubNoLongerHasIsGoneAfterAFailedFetch() {
        val t = MarkupTracker()
        t.install(markup(12, "d1"))
        t.beginFetch(7)
        assertEquals(MarkupTracker.Step.Ignored, t.fetchFailed(7, gone = false))
        assertNotNull(t.get(7))
        t.beginFetch(7)
        assertEquals(MarkupTracker.Step.Gone(7, wasCopying = false, owner = "Jordan"), t.fetchFailed(7, gone = true))
        assertNull(t.get(7))
    }

    @Test
    fun settingsFramesKeepWhetherTheChartIsMine() {
        val t = MarkupTracker()
        t.install(markup(12), mine = true)
        t.onFrame(MarkupFrame.Settings(7, 13, chart.copy(live = false, version = 13)))
        assertTrue(t.get(7)!!.chart.mine)
        assertFalse(t.get(7)!!.chart.live)
    }

    // ---- 7. debounce and the write budget --------------------------------------------------

    private val wire = WireDrawing("hline", listOf(t0 to 1.0), "", "#E0B25C", 2.0, false, "")
    private fun put(id: String, price: Double = 1.0) = MarkupWrite.Put(7, id, wire.copy(points = listOf(t0 to price)))

    @Test
    fun aDragOrSliderSendsOneWriteWhenItSettles() {
        val q = MarkupWriteQueue(quietMs = 700, maxWaitMs = 3_000)
        for (i in 0 until 10) q.offer(put("a", i.toDouble()), now = i * 100L)
        assertNull(q.take(1_000))
        assertEquals(1_600L, q.nextAt(1_000))
        assertEquals(put("a", 9.0), q.take(1_600))
        assertNull(q.take(5_000))
        assertNull(q.nextAt(5_000))
    }

    @Test
    fun aLongDragStillSendsAtLeastEveryFewSeconds() {
        val q = MarkupWriteQueue(quietMs = 700, maxWaitMs = 3_000)
        var sent = 0
        for (t in 0L..10_000L step 100) {
            q.offer(put("a", t.toDouble()), t)
            if (q.take(t) != null) sent++
        }
        assertTrue("sent $sent", sent in 3..4)
    }

    @Test
    fun aDeleteReplacesAnUnsentPut() {
        val q = MarkupWriteQueue()
        q.offer(put("a"), 0)
        q.offer(MarkupWrite.Delete(7, "a"), 10)
        assertEquals(1, q.size)
        assertEquals(MarkupWrite.Delete(7, "a"), q.take(10_000))
        assertNull(q.take(10_000))
    }

    @Test
    fun neverMoreThanTheBudgetInAMinute() {
        val q = MarkupWriteQueue(quietMs = 0, perWindow = 90, windowMs = 60_000)
        for (i in 0 until 200) q.offer(put("d$i"), 0)
        var sent = 0
        while (q.take(0) != null) sent++
        assertEquals(90, sent)
        assertEquals(60_000L, q.nextAt(1_000))
        assertNull(q.take(59_999))
        assertNotNull(q.take(60_000))
    }

    @Test
    fun sharingAndFollowingCountTowardTheMinute() {
        val q = MarkupWriteQueue(quietMs = 0, perWindow = 3)
        q.record(0); q.record(0)
        q.offer(put("a"), 0); q.offer(put("b"), 0)
        assertNotNull(q.take(0))
        assertNull(q.take(0))
    }

    @Test
    fun aRetryNeverOverwritesANewerChange() {
        val q = MarkupWriteQueue(quietMs = 0)
        val old = put("a", 1.0)
        q.offer(old, 0)
        assertEquals(old, q.take(0))
        q.offer(put("a", 2.0), 5)
        q.retry(old, 30_000)
        assertEquals(put("a", 2.0), q.take(5))
        q.retry(old, 30_000)
        assertNull(q.take(29_999))
        assertEquals(old, q.take(30_000))
    }

    // ---- 9. switch gating -------------------------------------------------------------------

    @Test
    fun everythingIsHiddenWhenTheBrandHasSharingOff() {
        val g = ShareGate(HubSwitches(), provider = true, member = true)
        assertFalse(g.canShare); assertFalse(g.canGoLive); assertFalse(g.canCopy); assertFalse(g.seesShared); assertFalse(g.anything)
        assertFalse(ShareGate.OFF.anything)
    }

    @Test
    fun providersShareOnlyUnderTheProvidersSwitch() {
        val sw = HubSwitches(providersCanShare = true)
        assertTrue(ShareGate(sw, provider = true, member = true).canShare)
        val follower = ShareGate(sw, provider = false, member = true)
        assertFalse(follower.canShare)
        assertTrue(follower.seesShared) // there are providers to follow
        assertTrue(follower.anything)
    }

    @Test
    fun liveNeedsSharingAndTheLiveSwitch() {
        assertFalse(ShareGate(HubSwitches(liveStreaming = true), provider = true, member = true).canGoLive)
        assertTrue(ShareGate(HubSwitches(membersCanShare = true, liveStreaming = true), provider = false, member = true).canGoLive)
        assertFalse(ShareGate(HubSwitches(membersCanShare = true), provider = false, member = true).canGoLive)
    }

    @Test
    fun copyingFollowsItsOwnSwitch() {
        assertTrue(ShareGate(HubSwitches(copyMarkup = true, providersCanShare = true), provider = false, member = true).canCopy)
        assertFalse(ShareGate(HubSwitches(providersCanShare = true), provider = false, member = true).canCopy)
    }

    @Test
    fun aRemovedMemberGetsNothing() {
        val all = HubSwitches(true, true, true, true)
        val g = ShareGate(all, provider = true, member = false)
        assertFalse(g.anything); assertFalse(g.canCopy)
        val removed = HubMe(HubUser(id = 1, provider = true, memberStatus = "removed"), HubTenant(id = "b", name = "B", switches = all))
        assertFalse(ShareGate.of(removed).anything)
        val active = HubMe(HubUser(id = 1, provider = true), HubTenant(id = "b", name = "B", switches = all))
        assertTrue(ShareGate.of(active).canGoLive)
    }
}
