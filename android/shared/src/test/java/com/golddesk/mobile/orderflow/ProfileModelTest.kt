package com.golddesk.mobile.orderflow

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ProfileModelTest {
    // Prices in cents (pd 2), sizes in whole contracts (qd 0, lot 1).
    private val meta = OfMeta("T", "Exchange data", pd = 2, qd = 0, lot = 1, heatMs = 1000, barMs = 60_000, venues = emptyList())

    private val reply = """{"ok":true,"tick":100,"total":60,"poc":20000,"val":10000,"vah":30000,""" +
        """"rows":[[10000,5,5],[20000,20,10],[30000,5,5]],"developing_poc":[]}"""

    @Test
    fun rowsAndLevelsAreParsedOnPlainPrices() {
        val m = ProfileModel.parse(reply, meta)
        assertEquals(listOf(300.0, 200.0, 100.0), m.rows.map { it.price })
        assertEquals(listOf(10.0, 30.0, 10.0), m.rows.map { it.volume })
        assertEquals(200.0, m.poc, 0.0)
        assertEquals(300.0, m.vah, 0.0)
        assertEquals(100.0, m.`val`, 0.0)
        assertEquals(1.0, m.tick, 0.0)
        assertEquals(30.0, m.maxVolume, 0.0)
    }

    @Test
    fun offsetShiftsEveryPrice() {
        val m = ProfileModel.parse(reply, meta, offset = -12.5)
        assertEquals(listOf(287.5, 187.5, 87.5), m.rows.map { it.price })
        assertEquals(187.5, m.poc, 1e-9)
        assertEquals(287.5, m.vah, 1e-9)
        assertEquals(87.5, m.`val`, 1e-9)
    }

    @Test
    fun shiftedMovesAParsedModelToANewOffset() {
        val m = ProfileModel.parse(reply, meta, offset = 1.0).shifted(2.0)
        assertEquals(203.0, m.poc, 1e-9)
        assertEquals(3.0, m.offset, 1e-9)
        assertEquals(m, ProfileModel.parse(reply, meta, offset = 3.0))
    }

    @Test
    fun widestRowGetsTheMaximumWidthAndTheRestInProportion() {
        val m = ProfileModel.parse(reply, meta)
        val bars = ProfileModel.bars(m.rows, m.maxVolume, plotRight = 500f, maxWidthPx = 90f, priceToY = { (1000 - it).toFloat() }, rowHeightPx = 4f)
        assertEquals(3, bars.size)
        assertEquals(410f, bars[1].left, 1e-3f)
        assertEquals(500f, bars[1].right, 0f)
        assertEquals(470f, bars[0].left, 1e-3f)
        assertEquals(470f, bars[2].left, 1e-3f)
    }

    @Test
    fun barsStandOnTheirRowsPriceAndRiseByTheRowHeight() {
        val bars = ProfileModel.bars(listOf(ProfileRow(200.0, 7.0)), 7.0, 300f, 60f, { (1000 - it).toFloat() }, 5f)
        assertEquals(800f, bars[0].bottom, 0f)
        assertEquals(795f, bars[0].top, 0f)
        assertEquals(240f, bars[0].left, 0f)
    }

    @Test
    fun noVolumeOrNoWidthDrawsNothing() {
        val rows = listOf(ProfileRow(1.0, 0.0))
        assertTrue(ProfileModel.bars(rows, 0.0, 100f, 20f, { it.toFloat() }, 1f).isEmpty())
        assertTrue(ProfileModel.bars(listOf(ProfileRow(1.0, 2.0)), 2.0, 100f, 0f, { it.toFloat() }, 1f).isEmpty())
        assertTrue(ProfileModel.bars(emptyList(), 1.0, 100f, 20f, { it.toFloat() }, 1f).isEmpty())
    }

    @Test
    fun emptyAndMalformedReplyGiveAnEmptyModel() {
        assertTrue(ProfileModel.parse(null, meta).isEmpty)
        assertTrue(ProfileModel.parse("", meta).isEmpty)
        assertTrue(ProfileModel.parse("not json", meta).isEmpty)
        assertTrue(ProfileModel.parse("""{"ok":false,"error":"x"}""", meta).isEmpty)
        assertTrue(ProfileModel.parse("""{"ok":true,"rows":[]}""", meta).isEmpty)
        assertTrue(ProfileModel.parse("""{"ok":true,"rows":[[1,2]]}""", meta).isEmpty)
        assertTrue(ProfileModel.parse(reply, null).isEmpty)
    }

    @Test
    fun aMissingLevelIsNotANumber() {
        val m = ProfileModel.parse("""{"ok":true,"tick":100,"rows":[[10000,1,1]]}""", meta)
        assertTrue(m.poc.isNaN())
        assertEquals(1, m.rows.size)
    }
}
