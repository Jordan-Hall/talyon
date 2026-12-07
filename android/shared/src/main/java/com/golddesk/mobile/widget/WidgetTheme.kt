package com.golddesk.mobile.widget

import com.golddesk.mobile.BuildConfig

/**
 * The one look every home-screen widget shares, from docs/DESIGN.md (dark only: a widget
 * sits on any wallpaper, and the dark ink is the app's own ground). Colours are ARGB longs
 * so the bitmap renderer and the tests can use them without Android types.
 *
 * Direction never rests on colour alone: every gain or loss also carries a sign
 * (U+2212 for a loss) and an arrow (▲/▼). The colour-blind palette swaps green/red
 * for blue/orange, as the app does.
 */
data class WidgetColours(
    val background: Long,
    val surface: Long,
    val raised: Long,
    val outline: Long,
    val text: Long,
    val muted: Long,
    val up: Long,
    val down: Long,
    val amber: Long,
    val alarm: Long,
    val accent: Long,
) {
    /** Up, down or text colour for a signed amount, with the same 0.004 dead band as the app. */
    fun direction(value: Double?): Long = when {
        value == null -> text
        value > 0.004 -> up
        value < -0.004 -> down
        else -> text
    }
}

object WidgetTheme {
    const val BACKGROUND = 0xFF0B0F14
    const val SURFACE = 0xFF121820
    const val RAISED = 0xFF1A222C
    const val OUTLINE = 0xFF22303D
    const val TEXT = 0xFFE8ECF1
    const val MUTED = 0xFF8A97A8
    const val UP = 0xFF3FBF7F
    const val DOWN = 0xFFE0524F
    const val UP_CB = 0xFF4C92F2
    const val DOWN_CB = 0xFFF0902F
    const val AMBER = 0xFFE0A106
    const val AMBER_CB = 0xFFF4DC5A
    const val ALARM = 0xFFB3261E
    const val ALARM_CB = 0xFF9C1F74
    const val GOLD = 0xFFD9A441

    /** Corner radius of the widget card, in dp (DESIGN: card). */
    const val RADIUS_DP = 16
    /** Inner corner radius of rows and buttons, in dp (DESIGN: control). */
    const val RADIUS_SMALL_DP = 10
    /** The spacing scale the widgets use, in dp. */
    const val SPACE_S = 8
    const val SPACE_M = 12
    const val SPACE_L = 16

    /** Named widget accent presets selectable in Settings > Widgets. */
    val ACCENTS: List<Pair<String, String>> = listOf(
        "brand" to "Gold",
        "emerald" to "Emerald",
        "sky" to "Sky",
        "amber" to "Amber",
        "rose" to "Rose",
    )

    /** Named widget surface presets selectable in Settings > Widgets. */
    val STYLES: List<Pair<String, String>> = listOf(
        "obsidian" to "Obsidian",
        "amoled" to "AMOLED",
        "slate" to "Slate",
        "contrast" to "Contrast",
    )

    fun accentByKey(key: String, brandAccent: Long = accent()): Long = when (key.lowercase()) {
        "emerald" -> 0xFF3FBF7F
        "sky" -> 0xFF4C92F2
        "amber" -> 0xFFF2B632
        "rose" -> 0xFFE86A82
        else -> brandAccent
    }

    /** The brand accent from the flavour, gold when it cannot be read. */
    fun accent(argb: String = BuildConfig.BRAND_ACCENT): Long =
        argb.removePrefix("#").removePrefix("0x").toLongOrNull(16)?.let { if (it <= 0xFFFFFF) it or 0xFF000000 else it } ?: GOLD

    fun colours(colourBlind: Boolean, accent: Long = GOLD, style: String = "obsidian"): WidgetColours {
        val up = if (colourBlind) UP_CB else UP
        val down = if (colourBlind) DOWN_CB else DOWN
        val amber = if (colourBlind) AMBER_CB else AMBER
        val alarm = if (colourBlind) ALARM_CB else ALARM
        return when (style.lowercase()) {
            "amoled" -> WidgetColours(0xFF000000L, 0xFF050709L, 0xFF10151CL, 0xFF1F2A36L, 0xFFF2F5F8L, 0xFF94A3B8L, up, down, amber, alarm, accent)
            "slate" -> WidgetColours(0xFF131A24L, 0xFF1A2432L, 0xFF243244L, 0xFF33465EL, 0xFFEDF2F7L, 0xFFA0B0C4L, up, down, amber, alarm, accent)
            "contrast" -> WidgetColours(0xFF000000L, 0xFF080A0DL, 0xFF161C24L, 0xFF4B6075L, 0xFFFFFFFFL, 0xFFC5D1DEL, up, down, amber, alarm, accent)
            else -> WidgetColours(BACKGROUND, SURFACE, RAISED, OUTLINE, TEXT, MUTED, up, down, amber, alarm, accent)
        }
    }
}
