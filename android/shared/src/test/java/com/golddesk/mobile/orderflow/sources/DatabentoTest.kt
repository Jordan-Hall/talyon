package com.golddesk.mobile.orderflow.sources

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.EOFException
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Databento's sign-in and DBN records, on synthetic bytes laid out as its open-source clients define them. */
class DatabentoTest {
    private val key = "db-ABCDEFGHIJKLMNOPQRSTUVWXYZ123"

    @Test fun signInAnswersTheChallengeWithoutSendingTheKey() {
        val reply = DatabentoProtocol.authReply("abc123", key, client = "test")
        // SHA-256 of "abc123|db-ABCDEFGHIJKLMNOPQRSTUVWXYZ123", then the last five characters of the key.
        assertEquals(
            "auth=4d632e619004083260c5b5849024c5de9c165260ebbe025d911fe3239dce9461-YZ123|dataset=GLBX.MDP3|encoding=dbn|compression=none|ts_out=0|client=test\n",
            reply,
        )
        assertTrue(!reply.contains(key))
    }

    @Test fun gatewayAndControlLines() {
        assertEquals("glbx-mdp3.lsg.databento.com", DatabentoProtocol.host())
        assertEquals("schema=mbp-10|stype_in=raw_symbol|symbols=GCZ6|snapshot=0|is_last=1\n", DatabentoProtocol.subscription("GCZ6"))
        assertEquals(mapOf("success" to "1", "session_id" to "5"), DatabentoProtocol.fields("success=1|session_id=5\n"))
        assertEquals("abc", DatabentoProtocol.fields("cram=abc")["cram"])
    }

    @Test fun fixedPricesToTenths() {
        assertEquals(26501L, DatabentoProtocol.tenths(2_650_100_000_000L))
        assertEquals(26501L, DatabentoProtocol.tenths(2_650_099_999_999L))
        assertNull(DatabentoProtocol.tenths(Long.MAX_VALUE))
        assertNull(DatabentoProtocol.tenths(0))
    }

    private fun px(dollars: Double): Long = Math.round(dollars * 10) * 100_000_000L

    private fun mbp10(action: Char, side: Char, price: Double, size: Int, bids: List<Pair<Double, Int>>, asks: List<Pair<Double, Int>>): ByteArray {
        val b = ByteBuffer.allocate(DatabentoProtocol.MBP10_BYTES).order(ByteOrder.LITTLE_ENDIAN)
        b.put(0, (DatabentoProtocol.MBP10_BYTES / 4).toByte())
        b.put(1, DatabentoProtocol.RTYPE_MBP10.toByte())
        b.putShort(2, 1); b.putInt(4, 42)
        b.putLong(8, 1_790_000_000_123_000_000L)
        b.putLong(16, px(price)); b.putInt(24, size)
        b.put(28, action.code.toByte()); b.put(29, side.code.toByte())
        for (i in 0 until 10) {
            val o = 48 + i * 32
            b.putLong(o, bids.getOrNull(i)?.let { px(it.first) } ?: Long.MAX_VALUE)
            b.putLong(o + 8, asks.getOrNull(i)?.let { px(it.first) } ?: Long.MAX_VALUE)
            b.putInt(o + 16, bids.getOrNull(i)?.second ?: 0)
            b.putInt(o + 20, asks.getOrNull(i)?.second ?: 0)
        }
        return b.array()
    }

    private fun system(text: String): ByteArray {
        val b = ByteBuffer.allocate(80).order(ByteOrder.LITTLE_ENDIAN)
        b.put(0, 20); b.put(1, DatabentoProtocol.RTYPE_SYSTEM.toByte())
        text.toByteArray().forEachIndexed { i, c -> b.put(16 + i, c) }
        return b.array()
    }

    private fun stream(vararg records: ByteArray): ByteArrayInputStream {
        val meta = byteArrayOf(9, 9, 9, 9)
        val head = ByteBuffer.allocate(8).order(ByteOrder.LITTLE_ENDIAN)
        head.put("DBN".toByteArray()); head.put(2); head.putInt(meta.size)
        return ByteArrayInputStream(head.array() + meta + records.fold(ByteArray(0)) { a, r -> a + r })
    }

    @Test fun readsMetadataThenRecordsThenEnds() {
        val r = DbnReader(stream(
            mbp10('A', 'B', 2650.0, 3, listOf(2650.0 to 5, 2649.9 to 2), listOf(2650.1 to 4)),
            system("Heartbeat"),
            mbp10('T', 'A', 2650.0, 2, listOf(2650.0 to 3, 2649.9 to 2), listOf(2650.1 to 4)),
        ))
        val first = (r.next() as DbnRecord.Book).m
        assertEquals(listOf(GoldLevel(26500, 5), GoldLevel(26499, 2)), first.bids)
        assertEquals(listOf(GoldLevel(26501, 4)), first.asks)
        assertEquals('A', first.action)
        assertEquals(DbnRecord.System("Heartbeat"), r.next())
        val trade = (r.next() as DbnRecord.Book).m
        assertEquals('T', trade.action); assertEquals('A', trade.side); assertEquals(26500L, trade.price); assertEquals(2L, trade.size)
        try {
            r.next(); fail("expected the end")
        } catch (e: EOFException) {
            assertTrue(e is EOFException)
        }
    }

    @Test fun topTenBooksBecomeASnapshotThenDiffs() {
        val d = Mbp10Differ()
        val a = Mbp10(0, 0, 0, 'A', 'B', listOf(GoldLevel(26500, 5), GoldLevel(26499, 2)), listOf(GoldLevel(26501, 4)))
        assertEquals(GoldMsg.Snapshot(1, a.bids, a.asks), d.book(a, 1))
        assertNull(d.book(a, 2)) // nothing changed
        val b = a.copy(bids = listOf(GoldLevel(26500, 3)), asks = listOf(GoldLevel(26501, 4), GoldLevel(26502, 1)))
        assertEquals(
            GoldMsg.Diff(3, listOf(GoldLevel(26499, 0), GoldLevel(26500, 3)), listOf(GoldLevel(26502, 1))),
            d.book(b, 3),
        )
        d.reset()
        assertTrue(d.book(b, 4) is GoldMsg.Snapshot)
    }

    @Test fun tradeSideIsTheAggressor() {
        val base = Mbp10(1_790_000_000_123_000_000L, 26500, 2, 'T', 'B', emptyList(), emptyList())
        assertEquals(GoldMsg.Trade(5, 26500, 2, true, 1_790_000_000_123L), Mbp10Differ.trade(base, 5))
        assertEquals(false, Mbp10Differ.trade(base.copy(side = 'A'), 5)?.buy)
        assertNull(Mbp10Differ.trade(base.copy(side = 'N'), 5))
        assertNull(Mbp10Differ.trade(base.copy(action = 'A'), 5))
    }
}
