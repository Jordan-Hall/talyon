package com.golddesk.mobile.ui

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import com.golddesk.mobile.chart.MarkKind
import com.golddesk.mobile.chart.StopChange
import com.golddesk.mobile.chart.TradeMark
import com.golddesk.mobile.chart.TradeReview
import com.golddesk.mobile.data.CoreBar
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.double
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long

/**
 * The gallery's trade review: the fixture trade (fixtures/trade-review-btc.json,
 * packed as a debug asset) with its candles; the marks come from this phone's
 * engine, as in the app. [cursor] pins the replay; [animation] pins a new mark
 * part-way in.
 */
@Composable
internal fun ReplayGallery(cursor: Int?, animation: Float?) {
    val context = LocalContext.current
    val fixture = remember { ReplayFixture.read(context) }
    TradeReviewContent(
        fixture.review, "Review #2132156685", 2, loadBars = { _, _, _, _ -> fixture.bars }, onClose = {},
        pin = cursor?.let { ReviewPin(it, animation) }, initialTimeframe = "M15",
    )
}

internal class ReplayFixture(val bars: List<CoreBar>, val review: TradeReview) {
    companion object {
        fun read(context: Context): ReplayFixture {
            val doc = Json.parseToJsonElement(context.assets.open("trade-review-btc.json").bufferedReader().readText()).jsonObject
            fun JsonObject.d(k: String) = this[k]!!.jsonPrimitive.double
            fun JsonObject.l(k: String) = this[k]!!.jsonPrimitive.long
            val bars = doc["bars"]!!.jsonArray.map { val o = it.jsonObject; CoreBar(o.l("time"), o.d("open"), o.d("high"), o.d("low"), o.d("close"), 0.0) }
            val r = doc["review"]!!.jsonObject
            val review = TradeReview(
                symbol = "BTCUSD", isBuy = true, openTime = r.l("openTime"), closeTime = r.l("closeTime"), entry = r.d("entry"), exit = r.d("exit"),
                stop = r.d("stop"), targets = r["targets"]!!.jsonArray.map { it.jsonPrimitive.double }, net = r.d("net"),
                marks = buildList {
                    add(TradeMark(MarkKind.ENTRY, r.l("openTime"), r.d("entry"), 0.02))
                    for (p in r["partials"]!!.jsonArray) add(TradeMark(MarkKind.PARTIAL, p.jsonObject.l("time"), p.jsonObject.d("price"), 0.01))
                    add(TradeMark(MarkKind.EXIT, r.l("closeTime"), r.d("exit"), 0.01))
                },
                stopChanges = r["stopChanges"]!!.jsonArray.map { StopChange(it.jsonObject.l("time"), it.jsonObject.d("price")) },
            )
            return ReplayFixture(bars, review)
        }
    }
}
