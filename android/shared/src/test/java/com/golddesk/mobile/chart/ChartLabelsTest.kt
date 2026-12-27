package com.golddesk.mobile.chart

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

class ChartLabelsTest {
    private val close = LabelBox(500f, 100f, 530f, 130f)
    private val entry = LabelBox(300f, 100f, 530f, 130f)
    private fun taken() = ChartLabels().apply { take("trade", entry); take("close", close) }

    @Test fun `ask goes under its line when the close button is above it`() {
        val above = LabelBox(520f, 95f, 556f, 118f)
        val below = LabelBox(520f, 132f, 556f, 155f)
        assertEquals(below, taken().fit("ask", listOf(above, below)))
    }

    @Test fun `with no free place it moves left of the whole trade label`() {
        val at = taken().fit("ask", listOf(LabelBox(520f, 95f, 556f, 118f), LabelBox(520f, 120f, 556f, 143f)))!!
        assertEquals(entry.left - ChartLabels.GAP, at.right)
        assertFalse(at.touches(close))
    }

    @Test fun `a label with nowhere to go is not drawn and takes nothing`() {
        val labels = taken()
        assertNull(labels.fit("level", LabelBox(40f, 90f, 540f, 120f)))
        assertEquals(2, labels.placed.size)
    }

    @Test fun `one that touches nothing stays where it wanted to be`() {
        val far = LabelBox(300f, 300f, 540f, 330f)
        assertEquals(far, taken().fit("level", far))
    }
}
