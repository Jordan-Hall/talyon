package com.golddesk.mobile.data

import kotlinx.serialization.json.*

fun decodeBrokerResult(body: String, json: Json): BrokerResult {
    val value = json.parseToJsonElement(body).jsonObject
    val ok = value["ok"] as? JsonPrimitive
    require(ok != null && !ok.isString && ok.booleanOrNull != null) { "The broker response has no explicit outcome" }
    return json.decodeFromJsonElement(BrokerResult.serializer(), value)
}
