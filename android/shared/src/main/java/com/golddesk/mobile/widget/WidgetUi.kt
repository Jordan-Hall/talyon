package com.golddesk.mobile.widget

import android.content.Context
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.DpSize
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.glance.GlanceModifier
import androidx.glance.action.Action
import androidx.glance.action.clickable
import androidx.glance.appwidget.cornerRadius
import androidx.glance.background
import androidx.glance.ImageProvider
import androidx.glance.layout.Alignment
import androidx.glance.layout.Row
import androidx.glance.layout.fillMaxWidth
import androidx.glance.layout.Box
import androidx.glance.layout.Column
import androidx.glance.layout.ColumnScope
import androidx.glance.layout.fillMaxSize
import androidx.glance.layout.padding
import androidx.glance.text.FontWeight
import androidx.glance.text.Text
import androidx.glance.text.TextAlign
import androidx.glance.text.TextStyle
import androidx.glance.unit.ColorProvider
import com.golddesk.mobile.R
import com.golddesk.mobile.data.Prefs

/** The colours for this phone's colour-blind choice, widget style and accent preference. */
fun widgetColours(context: Context): WidgetColours {
    val prefs = Prefs(context)
    val accent = WidgetTheme.accentByKey(prefs.widgetAccent, WidgetTheme.accent())
    return WidgetTheme.colours(prefs.colourBlind, accent, prefs.widgetStyle)
}

fun Long.glance(): ColorProvider = ColorProvider(Color(this.toInt()))
fun Long.compose(): Color = Color(this.toInt())

/** The breakpoints the responsive widgets lay out for: narrow, the default and wide or tall. */
object WidgetSizes {
    val SMALL = DpSize(110.dp, 48.dp)
    val SMALL_TALL = DpSize(110.dp, 110.dp)
    val MEDIUM = DpSize(180.dp, 48.dp)
    val MEDIUM_TALL = DpSize(180.dp, 110.dp)
    val WIDE = DpSize(250.dp, 110.dp)
    val WIDE_TALL = DpSize(250.dp, 220.dp)
    val ALL = setOf(SMALL, SMALL_TALL, MEDIUM, MEDIUM_TALL, WIDE, WIDE_TALL)
}

/**
 * The rounded card every widget sits on: a raised surface with a hairline edge (drawable
 * widget_card_bg, shared with the picker previews), never a bare black slab.
 */
@Composable
fun WidgetCard(
    colours: WidgetColours,
    onClick: Action? = null,
    padding: Int = WidgetTheme.SPACE_M,
    vertical: Int = padding,
    content: @Composable ColumnScope.() -> Unit,
) {
    var modifier = GlanceModifier.fillMaxSize()
        .cornerRadius(WidgetTheme.RADIUS_DP.dp)
        .let { m ->
            if (colours.surface == WidgetTheme.SURFACE) m.background(ImageProvider(R.drawable.widget_card_bg))
            else m.background(colours.surface.compose())
        }
        .padding(horizontal = padding.dp, vertical = vertical.dp)
    if (onClick != null) modifier = modifier.clickable(onClick)
    Column(modifier = modifier, content = content)
}

/** Optional compact UK trading session & next countdown strip for tall widgets. */
@Composable
fun SessionStrip(nowMs: Long, colours: WidgetColours) {
    val info = TradingCoachModel.sessionAt(nowMs)
    val colour = when {
        info.isWeekend -> colours.muted
        info.isRollover -> colours.amber
        info.isHighLiquidity -> colours.accent
        else -> colours.muted
    }
    OneLine(
        TradingCoachModel.compactStrip(nowMs),
        colour,
        size = 10.sp,
        modifier = GlanceModifier.fillMaxWidth().padding(top = 2.dp),
    )
}

/**
 * The top and bottom padding of a one-cell-high widget. Its layout is drawn for 48 dp: with
 * 4 dp above and below, a label line (11 sp) and a value line (16 sp) fit without clipping.
 */
const val SHORT_PAD = 4

/** The colour of a status word. */
fun WidgetColours.tone(t: StatusTone): Long = when (t) {
    StatusTone.GOOD -> up
    StatusTone.WARN -> amber
    StatusTone.ALARM -> down
    StatusTone.MUTED -> muted
}

/** A widget's top line: a small muted label on the left and, on the right, an optional value or status. */
@Composable
fun WidgetHeader(label: String, colours: WidgetColours, right: String = "", rightColour: Long = colours.muted) {
    Row(modifier = GlanceModifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        OneLine(label, colours.muted, size = 11.sp, modifier = GlanceModifier.defaultWeight())
        if (right.isNotEmpty()) OneLine(right, rightColour, size = 11.sp, bold = true)
    }
}

/**
 * "Stale · updated 5 min ago" in amber when the numbers are over two minutes old, a muted
 * "Updated 14:05" when the fallback refresh wrote them, nothing while the live stream draws.
 */
@Composable
fun StaleLine(s: WidgetSnapshot, nowMs: Long, colours: WidgetColours) {
    val line = WidgetWords.freshLine(s.atMs, nowMs, s.live)
    if (line.isEmpty()) return
    val colour = if (WidgetWords.stale(s.atMs, nowMs)) colours.amber else colours.muted
    OneLine(line, colour, size = 10.sp, modifier = GlanceModifier.fillMaxWidth().padding(top = 2.dp))
}

/** One line of text that never wraps: it is cut with an ellipsis instead. */
@Composable
fun OneLine(
    text: String,
    colour: Long,
    size: TextUnit = 13.sp,
    bold: Boolean = false,
    modifier: GlanceModifier = GlanceModifier,
    end: Boolean = false,
) {
    Text(
        text,
        modifier = modifier,
        maxLines = 1,
        style = TextStyle(
            color = colour.glance(),
            fontSize = size,
            fontWeight = if (bold) FontWeight.Bold else FontWeight.Normal,
            textAlign = if (end) TextAlign.End else TextAlign.Start,
        ),
    )
}

/** A centred message for a widget that has nothing to show yet. */
@Composable
fun WidgetMessage(text: String, colours: WidgetColours) {
    Box(modifier = GlanceModifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Text(text, style = TextStyle(color = colours.muted.glance(), fontSize = 12.sp, textAlign = TextAlign.Center))
    }
}
