package com.golddesk.mobile.widget

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.DashPathEffect
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Shader
import android.graphics.Typeface

/** A horizontal line across a chart with a label at the right: the last price or an open trade's entry. */
data class PriceLine(val price: Double, val colour: Long, val label: String, val dashed: Boolean = false)

/**
 * Draws the widget charts to bitmaps. Every position comes from [ChartGeometry]; this only
 * paints. The bitmap is transparent so the widget card shows through.
 */
object WidgetChartRenderer {
    private fun paint(colour: Long, stroke: Float = 0f) = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = colour.toInt()
        if (stroke > 0f) {
            style = Paint.Style.STROKE
            strokeWidth = stroke
            strokeJoin = Paint.Join.ROUND
            strokeCap = Paint.Cap.ROUND
        }
    }

    private fun bitmap(w: Int, h: Int): Bitmap = Bitmap.createBitmap(w.coerceAtLeast(1), h.coerceAtLeast(1), Bitmap.Config.ARGB_8888)

    private fun path(points: List<Pt>): Path = Path().apply {
        points.forEachIndexed { i, p -> if (i == 0) moveTo(p.x, p.y) else lineTo(p.x, p.y) }
    }

    /** A thin line of [closes] in [colour], for a market row. */
    fun sparkline(closes: List<Double>, w: Int, h: Int, colour: Long, density: Float): Bitmap {
        val bmp = bitmap(w, h)
        val stroke = 1.5f * density
        val plot = Plot(stroke, stroke, w - stroke, h - stroke)
        val points = ChartGeometry.line(closes, plot)
        if (points.size >= 2) Canvas(bmp).drawPath(path(points), paint(colour, stroke))
        return bmp
    }

    /**
     * A filled line of [closes] with the day's [high] and [low] marked at the right, for a
     * single market on a small widget.
     */
    fun line(
        closes: List<Double>,
        high: Double?,
        low: Double?,
        w: Int,
        h: Int,
        colours: WidgetColours,
        colour: Long,
        density: Float,
        labels: (Double) -> String,
    ): Bitmap {
        val bmp = bitmap(w, h)
        val canvas = Canvas(bmp)
        val text = textPaint(colours.muted, density)
        val gutter = gutterWidth(text, listOfNotNull(high, low).map(labels))
        val stroke = 2f * density
        val plot = Plot(stroke, 8f * density, w - gutter - 4f * density, h - 8f * density)
        val range = ChartGeometry.range(closes, listOfNotNull(high, low), pad = 0.04) ?: return bmp
        val points = ChartGeometry.line(closes, plot, range)
        if (points.size < 2) return bmp
        val fill = Path(path(points)).apply {
            lineTo(points.last().x, plot.bottom)
            lineTo(points.first().x, plot.bottom)
            close()
        }
        val fade = paint(colour).apply {
            shader = LinearGradient(0f, plot.top, 0f, plot.bottom, withAlpha(colour, 0x55), withAlpha(colour, 0x00), Shader.TileMode.CLAMP)
        }
        canvas.drawPath(fill, fade)
        canvas.drawPath(path(points), paint(colour, stroke))
        val marks = listOfNotNull(high?.let { PriceLine(it, colours.muted, "H " + labels(it), dashed = true) },
            low?.let { PriceLine(it, colours.muted, "L " + labels(it), dashed = true) })
        drawLines(canvas, marks, range, plot, w.toFloat(), density, colours)
        return bmp
    }

    /**
     * [bars] as candles, with [lines] (the last price, open trades' entries) across the
     * chart and their labels in a gutter at the right.
     */
    fun candles(
        bars: List<WidgetBar>,
        lines: List<PriceLine>,
        w: Int,
        h: Int,
        colours: WidgetColours,
        density: Float,
    ): Bitmap {
        val bmp = bitmap(w, h)
        val canvas = Canvas(bmp)
        val text = textPaint(colours.text, density)
        val gutter = gutterWidth(text, lines.map { it.label })
        val plot = Plot(2f * density, 6f * density, w - gutter - 4f * density, h - 6f * density)
        val range = ChartGeometry.range(bars, lines.map { it.price }) ?: return bmp
        val up = paint(colours.up)
        val down = paint(colours.down)
        val wick = 1f * density
        ChartGeometry.candles(bars, plot, range).forEach { c ->
            val p = if (c.up) up else down
            canvas.drawRect(c.x - wick / 2, c.highY, c.x + wick / 2, c.lowY, p)
            canvas.drawRect(c.x - c.half, c.bodyTop, c.x + c.half, c.bodyBottom, p)
        }
        drawLines(canvas, lines, range, plot, w.toFloat(), density, colours)
        return bmp
    }

    private fun textPaint(colour: Long, density: Float) = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = colour.toInt()
        textSize = 10f * density
        typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
    }

    private fun gutterWidth(text: Paint, labels: List<String>): Float =
        if (labels.isEmpty()) 0f else labels.maxOf { text.measureText(it) } + text.textSize * 0.8f

    private fun drawLines(canvas: Canvas, lines: List<PriceLine>, range: PriceRange, plot: Plot, width: Float, density: Float, colours: WidgetColours) {
        val shown = lines.filter { ChartGeometry.inside(it.price, range) }
        if (shown.isEmpty()) return
        val ys = shown.map { ChartGeometry.y(it.price, range, plot) }
        val textSize = 10f * density
        val pill = textSize * 1.5f
        val labelYs = ChartGeometry.spreadLabels(ys, pill + 1f * density, plot.top + pill / 2, plot.bottom - pill / 2)
        shown.forEachIndexed { i, line ->
            val stroke = paint(line.colour, 1f * density).apply {
                if (line.dashed) pathEffect = DashPathEffect(floatArrayOf(4f * density, 3f * density), 0f)
            }
            canvas.drawLine(plot.left, ys[i], plot.right, ys[i], stroke)
            val text = textPaint(readableOn(line.colour, colours), density)
            val labelW = text.measureText(line.label) + textSize * 0.8f
            val left = width - labelW
            val y = labelYs[i]
            canvas.drawRoundRect(left, y - pill / 2, width, y + pill / 2, 4f * density, 4f * density, paint(line.colour))
            canvas.drawText(line.label, left + textSize * 0.4f, y + textSize * 0.36f, text)
        }
    }

    /** Dark text on a light label, light text on a dark one. */
    private fun readableOn(bg: Long, colours: WidgetColours): Long {
        val r = (bg shr 16 and 0xFF) / 255.0
        val g = (bg shr 8 and 0xFF) / 255.0
        val b = (bg and 0xFF) / 255.0
        return if (0.2126 * r + 0.7152 * g + 0.0722 * b > 0.5) colours.background else colours.text
    }

    private fun withAlpha(colour: Long, alpha: Int): Int = ((colour and 0xFFFFFF) or (alpha.toLong() shl 24)).toInt()
}
