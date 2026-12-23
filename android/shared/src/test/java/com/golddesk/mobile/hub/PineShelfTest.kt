package com.golddesk.mobile.hub

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PineShelfTest {
    private fun sc(id: String) = SyncedPineChartScript(id = id, title = id.uppercase(), source = "plot(close)")

    @Test fun `the newest goes on top and one back on the chart leaves`() {
        val one = PineShelf.shelve("", listOf(sc("a")), emptyList())
        val two = PineShelf.shelve(one, listOf(sc("b")), emptyList())
        assertEquals(listOf("b", "a"), PineShelf.read(two).map { it.id })
        assertEquals(listOf("a"), PineShelf.read(PineShelf.shelve(two, emptyList(), listOf("b"))).map { it.id })
        // Taken off a second time, it is listed once.
        assertEquals(listOf("a", "b"), PineShelf.read(PineShelf.shelve(two, listOf(sc("a")), emptyList())).map { it.id })
    }

    @Test fun `it holds the newest and copes with a bad file`() {
        val raw = (1..40).fold("") { all, i -> PineShelf.shelve(all, listOf(sc("s$i")), emptyList()) }
        assertEquals(PineShelf.MAX, PineShelf.read(raw).size)
        assertEquals("s40", PineShelf.read(raw).first().id)
        for (bad in listOf("", "{", "7", "{}", "[7,null]")) assertTrue(bad, PineShelf.read(bad).isEmpty())
        // One this app cannot read is left out of the list and kept in what is saved.
        assertTrue(PineShelf.shelve("""[{"id":"later","source":{}}]""", listOf(sc("a")), emptyList()).contains("later"))
    }
}
