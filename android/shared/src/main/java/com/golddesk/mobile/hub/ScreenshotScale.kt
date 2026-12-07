package com.golddesk.mobile.hub

/** Pure maths and type checks for a journal screenshot before it is uploaded (no Android types). */
object ScreenshotScale {
    const val MAX_EDGE = 1600
    const val JPEG_QUALITY = 85
    val ALLOWED_MIMES = setOf("image/png", "image/jpeg", "image/webp")

    /** The size with the long edge at most [maxEdge], keeping the shape; never enlarges, never below 1 px. */
    fun fit(width: Int, height: Int, maxEdge: Int = MAX_EDGE): Pair<Int, Int> {
        require(width > 0 && height > 0 && maxEdge > 0) { "The picture has no size." }
        val long = maxOf(width, height)
        if (long <= maxEdge) return width to height
        val k = maxEdge.toDouble() / long
        return maxOf(1, Math.round(width * k).toInt()) to maxOf(1, Math.round(height * k).toInt())
    }

    /** The largest power-of-two decode step that still leaves the long edge at or above [maxEdge]. */
    fun sampleSize(width: Int, height: Int, maxEdge: Int = MAX_EDGE): Int {
        require(width > 0 && height > 0 && maxEdge > 0) { "The picture has no size." }
        var n = 1
        while (maxOf(width, height) / (n * 2) >= maxEdge) n *= 2
        return n
    }

    /** True for PNG, JPEG or WebP; "image/jpg" counts as JPEG. */
    fun isAllowedMime(mime: String?): Boolean = normalise(mime) in ALLOWED_MIMES

    fun normalise(mime: String?): String =
        mime.orEmpty().substringBefore(';').trim().lowercase().let { if (it == "image/jpg") "image/jpeg" else it }
}
