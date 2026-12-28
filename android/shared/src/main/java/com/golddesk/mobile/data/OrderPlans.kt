package com.golddesk.mobile.data

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import java.util.UUID

/** An order that stopped half-way (gd-core order_plan.rs): what is in place, what is not, and the two buttons. */
@Serializable
data class UnfinishedOrder(
    val id: String = "",
    val title: String = "",
    @SerialName("in_place") val inPlace: List<String> = emptyList(),
    val missing: List<String> = emptyList(),
    /** Null while the broker's answer is still out. */
    val finish: String? = null,
    @SerialName("finish_note") val finishNote: String = "",
    val cancel: String? = null,
    @SerialName("cancel_note") val cancelNote: String = "",
)

/** What came of sending an order in parts. */
@Serializable
data class PlanAnswer(
    val ok: Boolean = false,
    val placed: Int = 0,
    val results: List<BrokerResult> = emptyList(),
    /** Why it stopped, in the engine's or broker's words. */
    val stopped: String? = null,
    /** The broker has not answered for the part it stopped at. */
    val unknown: Boolean = false,
    val missing: List<String> = emptyList(),
)

/** An order in several parts, which the engine writes down whole before it sends the first. */
object OrderPlans {
    /**
     * [orders]: each command with its planned loss. [link]: filling one takes the other off. [offAt] and [offPrice]: a
     * waiting order comes off by itself then. [partials]: closed in parts on the way.
     */
    fun request(
        orders: List<Pair<JsonObject, Double>>,
        link: Boolean = false,
        offAt: Long? = null,
        offPrice: Double? = null,
        partials: JsonObject? = null,
        id: String = UUID.randomUUID().toString(),
    ): JsonObject = buildJsonObject {
        put("id", JsonPrimitive(id))
        put("legs", JsonArray(orders.mapIndexed { i, (command, risk) ->
            buildJsonObject {
                put("id", JsonPrimitive("$id-${i + 1}"))
                put("command", command)
                if (risk > 0.0) put("risk_cash", JsonPrimitive(risk))
            }
        }))
        if (link) put("link", JsonPrimitive(true))
        if (offAt != null || offPrice != null) put("guard", buildJsonObject {
            offPrice?.let { put("invalidate_at", JsonPrimitive(it)) }
            offAt?.let { put("expire_at_ms", JsonPrimitive(it)) }
        })
        partials?.let { put("partials", it) }
    }

    /** One line for an answer that is not whole, or null when everything is in place. */
    fun left(answer: PlanAnswer, parts: Int): String? = when {
        answer.ok -> null
        answer.unknown -> "${answer.placed} of $parts in. Your broker has not answered for the next one yet"
        answer.stopped != null && parts > 1 -> "${answer.placed} of $parts in. The next was refused: ${answer.stopped}"
        answer.stopped != null -> answer.stopped.trimEnd('.')
        else -> answer.missing.joinToString(". ").ifBlank { "part of it is not in place" }
    }
}
