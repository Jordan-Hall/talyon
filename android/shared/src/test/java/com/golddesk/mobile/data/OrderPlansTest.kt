package com.golddesk.mobile.data

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class OrderPlansTest {
    private val order = JsonObject(mapOf("type" to JsonPrimitive("market")))

    @Test fun `every part has its own name, and only what was asked for is sent`() {
        val plain = OrderPlans.request(listOf(order to 5.0, order to 0.0), id = "p")
        val legs = plain["legs"]!!.jsonArray.map { it.jsonObject }
        assertEquals(listOf("p-1", "p-2"), legs.map { (it["id"] as JsonPrimitive).content })
        assertEquals("5.0", (legs[0]["risk_cash"] as JsonPrimitive).content)
        assertNull(legs[1]["risk_cash"])
        assertEquals(setOf("id", "legs"), plain.keys)
        val tied = OrderPlans.request(listOf(order to 5.0), link = true, offAt = 9L, id = "p")
        assertEquals(setOf("id", "legs", "link", "guard"), tied.keys)
        assertEquals(setOf("expire_at_ms"), tied["guard"]!!.jsonObject.keys)
    }

    @Test fun `what is left is said, and nothing is said when it is whole`() {
        assertNull(OrderPlans.left(PlanAnswer(ok = true, placed = 2), 2))
        assertEquals("1 of 2 in. The next was refused: no money", OrderPlans.left(PlanAnswer(placed = 1, stopped = "no money"), 2))
        assertEquals("no money", OrderPlans.left(PlanAnswer(placed = 1, stopped = "no money."), 1))
        assertTrue(OrderPlans.left(PlanAnswer(placed = 1, stopped = "timeout", unknown = true), 2)!!.contains("has not answered"))
        assertEquals("Filling one does not take the other off", OrderPlans.left(PlanAnswer(placed = 2, missing = listOf("Filling one does not take the other off")), 2))
    }

    @Test fun `an engine from before this has nothing unfinished, and a null button is no button`() {
        val json = Json { ignoreUnknownKeys = true }
        assertTrue(json.decodeFromString(CoreState.serializer(), "{}").unfinished.isEmpty())
        val u = json.decodeFromString(CoreState.serializer(), """{"unfinished":[{"id":"p","title":"t","in_place":["a"],"missing":["b"],"finish":null,"finish_note":"n","cancel":"Leave it","cancel_note":"c"}]}""").unfinished.single()
        assertNull(u.finish)
        assertEquals("Leave it", u.cancel)
    }
}
