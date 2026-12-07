package com.golddesk.mobile.ui

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.put

data class AtmLegPreset(
    val label: String,
    val sharePct: Int,
    val rrMultiple: Double,
)

/**
 * Cross-platform ATM Strategy Template (identical schema to `web/src/chart/atm.ts`
 * and `gd-orders/src/atm.rs`), synced inside `/v1/me/chart-workspace`.
 */
data class AtmPreset(
    val id: String,
    val name: String,
    val sizingMode: String = "risk_pct",
    val sizingValue: Double = 0.5,
    val breakevenTriggerR: Double? = 1.0,
    val breakevenCushionPips: Double = 1.0,
    val legs: List<AtmLegPreset> = listOf(AtmLegPreset("TP1", 100, 2.0)),
    val trailingMode: String = "none",
    val cancelIfTp1Hit: Boolean = true,
    val pendingExpiryMin: Int = 120,
) {
    val primaryRr: Double get() = legs.lastOrNull()?.rrMultiple ?: 2.0
    val usesSplitTarget: Boolean get() = legs.size >= 2
}

object AtmPresets {
    val DEFAULTS: List<AtmPreset> = listOf(
        AtmPreset(
            id = "atm-scalp-05",
            name = "Scalp 0.5% · 1:2 + BE@1R",
            sizingMode = "risk_pct",
            sizingValue = 0.5,
            breakevenTriggerR = 1.0,
            breakevenCushionPips = 1.0,
            legs = listOf(AtmLegPreset("TP1", 100, 2.0)),
            trailingMode = "none",
            cancelIfTp1Hit = true,
            pendingExpiryMin = 120,
        ),
        AtmPreset(
            id = "atm-intraday-10",
            name = "Intraday 1% · 50% TP1@1.5R + Trail TP2@3R",
            sizingMode = "risk_pct",
            sizingValue = 1.0,
            breakevenTriggerR = 1.5,
            breakevenCushionPips = 2.0,
            legs = listOf(
                AtmLegPreset("TP1", 50, 1.5),
                AtmLegPreset("TP2 Runner", 50, 3.0),
            ),
            trailingMode = "atr",
            cancelIfTp1Hit = true,
            pendingExpiryMin = 240,
        ),
        AtmPreset(
            id = "atm-prop-safe-025",
            name = "Prop Safe 0.25% · Auto-BE@0.8R",
            sizingMode = "risk_pct",
            sizingValue = 0.25,
            breakevenTriggerR = 0.8,
            breakevenCushionPips = 1.0,
            legs = listOf(
                AtmLegPreset("TP1", 60, 1.5),
                AtmLegPreset("TP2", 40, 2.5),
            ),
            trailingMode = "step_ratchet",
            cancelIfTp1Hit = true,
            pendingExpiryMin = 180,
        ),
    )

    fun parseList(arr: JsonArray?): List<AtmPreset> {
        if (arr == null || arr.isEmpty()) return DEFAULTS
        val out = arr.mapNotNull { el ->
            val o = runCatching { el.jsonObject }.getOrNull() ?: return@mapNotNull null
            val id = o["id"]?.jsonPrimitive?.content?.trim().orEmpty()
            val name = o["name"]?.jsonPrimitive?.content?.trim().orEmpty()
            if (id.isEmpty() || name.isEmpty()) return@mapNotNull null
            val legs = runCatching { o["legs"]?.jsonArray }.getOrNull().orEmpty().mapNotNull { le ->
                val lo = runCatching { le.jsonObject }.getOrNull() ?: return@mapNotNull null
                AtmLegPreset(
                    label = lo["label"]?.jsonPrimitive?.content.orEmpty().ifBlank { "TP" },
                    sharePct = lo["sharePct"]?.jsonPrimitive?.intOrNull?.coerceIn(1, 100) ?: 100,
                    rrMultiple = lo["rrMultiple"]?.jsonPrimitive?.doubleOrNull?.takeIf { it > 0.0 } ?: 2.0,
                )
            }
            AtmPreset(
                id = id,
                name = name,
                sizingMode = o["sizingMode"]?.jsonPrimitive?.content.orEmpty().ifBlank { "risk_pct" },
                sizingValue = o["sizingValue"]?.jsonPrimitive?.doubleOrNull?.takeIf { it > 0.0 } ?: 0.5,
                breakevenTriggerR = o["breakevenTriggerR"]?.let {
                    if (it is JsonNull) null else it.jsonPrimitive.doubleOrNull?.takeIf { v -> v > 0.0 }
                },
                breakevenCushionPips = o["breakevenCushionPips"]?.jsonPrimitive?.doubleOrNull?.coerceAtLeast(0.0) ?: 1.0,
                legs = legs.ifEmpty { listOf(AtmLegPreset("TP1", 100, 2.0)) },
                trailingMode = o["trailingMode"]?.jsonPrimitive?.content.orEmpty().ifBlank { "none" },
                cancelIfTp1Hit = o["cancelIfTp1Hit"]?.jsonPrimitive?.booleanOrNull ?: true,
                pendingExpiryMin = o["pendingExpiryMin"]?.jsonPrimitive?.intOrNull?.coerceAtLeast(0) ?: 0,
            )
        }
        return out.ifEmpty { DEFAULTS }
    }

    fun encodeList(list: List<AtmPreset>): JsonArray = buildJsonArray {
        for (p in list) {
            add(buildJsonObject {
                put("id", p.id)
                put("name", p.name)
                put("sizingMode", p.sizingMode)
                put("sizingValue", p.sizingValue)
                if (p.breakevenTriggerR != null) put("breakevenTriggerR", p.breakevenTriggerR) else put("breakevenTriggerR", JsonNull)
                put("breakevenCushionPips", p.breakevenCushionPips)
                put("legs", buildJsonArray {
                    for (l in p.legs) {
                        add(buildJsonObject {
                            put("label", l.label)
                            put("sharePct", l.sharePct)
                            put("rrMultiple", l.rrMultiple)
                        })
                    }
                })
                put("trailingMode", p.trailingMode)
                put("cancelIfTp1Hit", p.cancelIfTp1Hit)
                put("pendingExpiryMin", p.pendingExpiryMin)
            })
        }
    }
}
