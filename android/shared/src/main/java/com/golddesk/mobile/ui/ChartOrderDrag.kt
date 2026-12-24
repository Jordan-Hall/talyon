package com.golddesk.mobile.ui

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.onGloballyPositioned
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.chart.ChartModel
import com.golddesk.mobile.chart.ChartOrder

/** Buy or Sell on its way from the bar to a price on the chart. Nothing is placed until it is let go over the candles. */
internal class OrderDrag {
    var chart: LayoutCoordinates? = null
    var buy by mutableStateOf(true)
    /** The finger, on the chart's own measure; null when nothing is being dragged. */
    var at by mutableStateOf<Offset?>(null)
}

/** The price under [at], or null when that is not over the candles. */
private fun dropPrice(model: ChartModel, at: Offset): Double? =
    if (ChartOrder.dropped(at.x, at.y, model.state.plotWidth, model.state.plotHeight)) model.roundPrice(model.priceAt(at.y)).takeIf { it.isFinite() && it > 0 } else null

/** Lets a price button be pulled onto the chart. A press and a press-and-hold still do what they did. */
internal fun Modifier.dragsOrder(drag: OrderDrag, model: ChartModel, buy: Boolean, onDrop: (Boolean, Double) -> Unit): Modifier = composed {
    val drop by rememberUpdatedState(onDrop)
    val button = remember { arrayOfNulls<LayoutCoordinates>(1) }
    onGloballyPositioned { button[0] = it }.pointerInput(drag, model, buy) {
        fun follow(finger: Offset) {
            val from = button[0]?.takeIf { it.isAttached }
            val chart = drag.chart?.takeIf { it.isAttached }
            // Still on the button: over the chart too when the bar is on it, but nothing has been aimed at yet.
            val onButton = finger.x >= 0 && finger.y >= 0 && finger.x <= size.width && finger.y <= size.height
            drag.at = if (from != null && chart != null && !onButton) chart.localPositionOf(from, finger) else null
        }
        try {
            detectDragGestures(
                onDragStart = { drag.buy = buy; follow(it) },
                onDragCancel = { drag.at = null },
                onDragEnd = {
                    val price = drag.at?.let { dropPrice(model, it) }
                    drag.at = null
                    if (price != null) drop(buy, price)
                },
            ) { change, _ -> change.consume(); follow(change.position) }
        } finally { drag.at = null }
    }
}

/** The line that follows the finger, with the kind of order it would be there in words. */
@Composable
internal fun OrderDragLine(drag: OrderDrag, model: ChartModel) {
    val at = drag.at ?: return
    val price = dropPrice(model, at) ?: return
    val color = if (drag.buy) ProfitGreen else LossRed
    val side = if (drag.buy) "${Glyph.UP} Buy" else "${Glyph.DOWN} Sell"
    val kind = if (model.bid > 0 && model.ask > 0) " " + ChartOrder.kindAt(drag.buy, price, model.bid, model.ask) else ""
    Box(Modifier.fillMaxSize()) {
        Canvas(Modifier.fillMaxSize()) {
            drawLine(color, Offset(0f, at.y), Offset(model.state.plotWidth, at.y), 1.5.dp.toPx(), pathEffect = PathEffect.dashPathEffect(floatArrayOf(6.dp.toPx(), 4.dp.toPx())))
        }
        Text(
            "$side$kind ${ChartOrder.price(price, model.spec.digits)} · let go to set this price",
            style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurface,
            // Above the line, clear of the finger; below it at the very top.
            modifier = Modifier.offset { val h = 30.dp.roundToPx(); IntOffset(8.dp.roundToPx(), at.y.toInt() - if (at.y > h) h else -8.dp.roundToPx()) }
                .background(MaterialTheme.colorScheme.surface, RoundedCornerShape(Radius.chip)).padding(horizontal = 8.dp, vertical = 4.dp),
        )
    }
}
