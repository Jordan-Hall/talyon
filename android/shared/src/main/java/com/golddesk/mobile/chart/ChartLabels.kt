package com.golddesk.mobile.chart

/** A label's box on the plot, in pixels. */
data class LabelBox(val left: Float, val top: Float, val right: Float, val bottom: Float) {
    val width: Float get() = right - left
    fun touches(o: LabelBox): Boolean = left < o.right && o.left < right && top < o.bottom && o.top < bottom
}

/** One label as it was drawn. [kind] is "close" for the X that closes a trade or cancels an order. */
data class PlacedLabel(val kind: String, val box: LabelBox)

/**
 * Who gets which space on the plot, worked out afresh each frame. The trades' own labels and their X take theirs
 * first; every other label then fits round them, moving left or not being drawn. Nothing may cover an X: a price tag
 * over it hides the way out of a trade.
 */
class ChartLabels {
    private val all = ArrayList<PlacedLabel>()
    val placed: List<PlacedLabel> get() = all

    fun clear() = all.clear()

    fun take(kind: String, box: LabelBox) { all += PlacedLabel(kind, box) }

    fun isFree(box: LabelBox): Boolean = all.none { it.box.touches(box) }

    /** The first of [wanted] that is free, else the first one moved left past what is in its way. Null: do not draw it. */
    fun fit(kind: String, wanted: List<LabelBox>, leftEdge: Float = 4f): LabelBox? {
        val at = wanted.firstOrNull { isFree(it) } ?: wanted.firstOrNull()?.let { slideLeft(it, leftEdge) } ?: return null
        take(kind, at)
        return at
    }

    fun fit(kind: String, wanted: LabelBox): LabelBox? = fit(kind, listOf(wanted))

    private fun slideLeft(from: LabelBox, leftEdge: Float): LabelBox? {
        var b = from
        while (true) {
            val inWay = all.filter { it.box.touches(b) }
            if (inWay.isEmpty()) return b
            val right = inWay.minOf { it.box.left } - GAP
            b = b.copy(left = right - b.width, right = right)
            if (b.left < leftEdge) return null
        }
    }

    companion object {
        const val GAP = 6f

        /** Set by a device test to see each frame's labels. Never set in the app. */
        @Volatile var onFrame: ((List<PlacedLabel>) -> Unit)? = null
    }
}
