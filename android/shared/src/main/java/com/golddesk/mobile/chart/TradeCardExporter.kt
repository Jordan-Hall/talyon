package com.golddesk.mobile.chart

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Typeface
import androidx.core.content.FileProvider
import com.golddesk.mobile.data.CoreBar
import com.golddesk.mobile.data.CorePosition
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.Locale
import kotlin.math.abs

/**
 * 1-tap Annotated Trade Card generator:
 * Renders a crisp dark-theme candlestick snapshot with Entry, SL, TP, P&L,
 * R-multiple, and brand stamp as a PNG for Hub Journal attachment or sharing.
 */
object TradeCardExporter {
    data class CardSummary(
        val symbol: String,
        val timeframe: String,
        val isBuy: Boolean,
        val lots: Double,
        val entry: Double,
        val currentPrice: Double,
        val sl: Double,
        val tp: Double,
        val pnl: Double,
        val currency: String,
        val digits: Int,
        val brandName: String,
    ) {
        val rMultiple: Double? get() {
            val risk = abs(entry - sl)
            if (sl <= 0.0 || risk <= 1e-9) return null
            val move = if (isBuy) currentPrice - entry else entry - currentPrice
            return move / risk
        }
    }

    fun renderPng(summary: CardSummary, bars: List<CoreBar>): ByteArray {
        val w = 1080
        val h = 640
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        c.drawColor(Color.parseColor("#0B0F14"))

        val cardPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.parseColor("#121820") }
        c.drawRoundRect(RectF(20f, 20f, w - 20f, h - 20f), 28f, 28f, cardPaint)

        val titlePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.parseColor("#E8ECF1")
            textSize = 40f
            typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
        }
        val subPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.parseColor("#8A97A8")
            textSize = 24f
            typeface = Typeface.MONOSPACE
        }
        val upCol = Color.parseColor("#3FBF7F")
        val downCol = Color.parseColor("#E0524F")
        val goldCol = Color.parseColor("#D9A441")

        val sideWord = if (summary.isBuy) "BUY" else "SELL"
        c.drawText("${summary.symbol} · $sideWord ${String.format(Locale.UK, "%.2f", summary.lots)}L · ${summary.timeframe}", 48f, 84f, titlePaint)

        val pnlPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = if (summary.pnl >= 0) upCol else downCol
            textSize = 44f
            typeface = Typeface.create(Typeface.DEFAULT, Typeface.BOLD)
            textAlign = Paint.Align.RIGHT
        }
        val sign = if (summary.pnl >= 0) "+" else "−"
        val pnlTxt = "$sign${String.format(Locale.UK, "%.2f", abs(summary.pnl))} ${summary.currency}".trim()
        c.drawText(pnlTxt, w - 48f, 84f, pnlPaint)

        val rText = summary.rMultiple?.let { String.format(Locale.UK, "%+.2fR", it) } ?: "No SL"
        val d = summary.digits.coerceIn(0, 6)
        c.drawText(
            "Entry %.${d}f   SL %s   TP %s   %s".format(
                Locale.UK,
                summary.entry,
                if (summary.sl > 0) String.format(Locale.UK, "%.${d}f", summary.sl) else "—",
                if (summary.tp > 0) String.format(Locale.UK, "%.${d}f", summary.tp) else "—",
                rText,
            ),
            48f,
            124f,
            subPaint,
        )

        // Chart area
        val plot = RectF(48f, 152f, w - 48f, h - 78f)
        val plotBg = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = Color.parseColor("#0E141B") }
        c.drawRoundRect(plot, 18f, 18f, plotBg)

        val slice = bars.takeLast(60)
        if (slice.size >= 2) {
            var lo = slice.minOf { it.low }
            var hi = slice.maxOf { it.high }
            if (summary.entry > 0) { lo = minOf(lo, summary.entry); hi = maxOf(hi, summary.entry) }
            if (summary.sl > 0) { lo = minOf(lo, summary.sl); hi = maxOf(hi, summary.sl) }
            if (summary.tp > 0) { lo = minOf(lo, summary.tp); hi = maxOf(hi, summary.tp) }
            val pad = (hi - lo).coerceAtLeast(1e-4) * 0.08
            lo -= pad; hi += pad
            val span = (hi - lo).coerceAtLeast(1e-6)
            fun yOf(p: Double): Float = plot.bottom - ((p - lo) / span).toFloat() * plot.height()

            val candlePaint = Paint(Paint.ANTI_ALIAS_FLAG).apply { strokeWidth = 2.5f }
            val slot = (plot.width() - 32f) / slice.size
            val bodyW = (slot * 0.62f).coerceIn(4f, 18f)
            slice.forEachIndexed { idx, b ->
                val cx = plot.left + 16f + slot * (idx + 0.5f)
                candlePaint.color = if (b.close >= b.open) upCol else downCol
                c.drawLine(cx, yOf(b.high), cx, yOf(b.low), candlePaint)
                val top = yOf(maxOf(b.open, b.close))
                val bot = yOf(minOf(b.open, b.close))
                c.drawRect(cx - bodyW / 2f, top, cx + bodyW / 2f, (bot).coerceAtLeast(top + 2f), candlePaint)
            }

            fun drawLevel(price: Double, col: Int, label: String) {
                if (price <= 0.0) return
                val y = yOf(price).coerceIn(plot.top + 8f, plot.bottom - 8f)
                val lp = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = col; strokeWidth = 2.5f }
                c.drawLine(plot.left + 8f, y, plot.right - 8f, y, lp)
                val tag = Paint(Paint.ANTI_ALIAS_FLAG).apply { color = col; textSize = 22f; typeface = Typeface.DEFAULT_BOLD }
                c.drawText("$label %.${d}f".format(Locale.UK, price), plot.left + 16f, (y - 6f).coerceAtLeast(plot.top + 24f), tag)
            }
            drawLevel(summary.entry, goldCol, "ENTRY")
            drawLevel(summary.sl, downCol, "SL")
            drawLevel(summary.tp, upCol, "TP")
        }

        c.drawText("${summary.brandName} · Annotated Trade Card", 48f, h - 38f, subPaint)

        val out = ByteArrayOutputStream()
        bmp.compress(Bitmap.CompressFormat.PNG, 95, out)
        bmp.recycle()
        return out.toByteArray()
    }

    /** Save PNG to cache and launch Android share sheet. */
    fun sharePng(context: Context, png: ByteArray, symbol: String): Boolean = runCatching {
        val dir = File(context.cacheDir, "trade-cards").apply { mkdirs() }
        val file = File(dir, "trade-${symbol.lowercase()}-${System.currentTimeMillis()}.png")
        file.writeBytes(png)
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
        val intent = Intent(Intent.ACTION_SEND).apply {
            type = "image/png"
            putExtra(Intent.EXTRA_STREAM, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(Intent.createChooser(intent, "Share annotated trade card").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        true
    }.getOrDefault(false)

    fun fromPosition(p: CorePosition, tf: String, curPrice: Double, currency: String, digits: Int, brandName: String): CardSummary =
        CardSummary(
            symbol = p.symbol,
            timeframe = tf,
            isBuy = p.isBuy,
            lots = p.volume,
            entry = p.priceOpen,
            currentPrice = curPrice.takeIf { it > 0 } ?: p.priceOpen,
            sl = p.sl,
            tp = p.tp,
            pnl = p.net,
            currency = currency,
            digits = digits,
            brandName = brandName,
        )
}
