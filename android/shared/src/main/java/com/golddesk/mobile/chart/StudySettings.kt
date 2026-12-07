package com.golddesk.mobile.chart

/**
 * What each study on the chart is set to: opening range, zones, averages,
 * VWAP and the OLTG study. Plain data with a text form, so it saves in one
 * preference and a test can round-trip it without a phone.
 *
 * Colours are ARGB longs; null means "the standard one". Every field here is
 * read by the drawing code, none is for show.
 */
enum class LineStyle(val title: String) { SOLID("Solid"), DASHED("Dashed"), DOTTED("Dotted") }

/** How far from the VWAP its deviation bands sit: none, one deviation, or one and two. */
enum class BandMode(val title: String) { OFF("Off"), ONE("1 deviation"), TWO("1 and 2 deviations") }

/** How strong the shaded part of a zone is, against today's look. */
enum class ZoneOpacity(val title: String, val scale: Float) { LIGHT("Light", 0.5f), NORMAL("Normal", 1f), STRONG("Strong", 1.7f) }

/** An own colour and thickness for one line; null is the standard. */
data class LineLook(val colour: Long? = null, val width: Float? = null) {
    val isStandard: Boolean get() = colour == null && width == null
}

/** Thickness choices for averages and VWAP, in the same units the lines are drawn in. */
object Thickness {
    val STEPS: List<Pair<Float, String>> = listOf(1f to "Thin", 1.6f to "Normal", 2.4f to "Thick", 3.2f to "Heavy")
}

/** The small text format every settings class saves in: key=value pairs with ; between. */
internal object Kv {
    private fun esc(s: String) = buildString { for (c in s) when (c) { '%' -> append("%25"); ';' -> append("%3B"); '=' -> append("%3D"); else -> append(c) } }
    private fun unesc(s: String) = s.replace("%3D", "=").replace("%3B", ";").replace("%25", "%")

    fun encode(m: Map<String, String>): String = m.entries.joinToString(";") { esc(it.key) + "=" + esc(it.value) }

    fun decode(s: String): Map<String, String> {
        val out = LinkedHashMap<String, String>()
        for (part in s.split(';')) {
            val i = part.indexOf('=')
            if (i <= 0) continue
            out[unesc(part.substring(0, i))] = unesc(part.substring(i + 1))
        }
        return out
    }

    fun Map<String, String>.bool(k: String, d: Boolean) = this[k]?.let { it == "1" } ?: d
    fun Map<String, String>.int(k: String, d: Int, range: IntRange) = (this[k]?.toIntOrNull() ?: d).coerceIn(range)
    fun Map<String, String>.colour(k: String): Long? = this[k]?.takeIf { it.isNotEmpty() }?.toLongOrNull()
    fun Map<String, String>.colour(k: String, d: Long): Long = colour(k) ?: d
    inline fun <reified E : Enum<E>> Map<String, String>.enum(k: String, d: E): E = this[k]?.let { n -> enumValues<E>().firstOrNull { it.name == n } } ?: d
    fun b(v: Boolean) = if (v) "1" else "0"
}

private fun Map<String, String>.sub(k: String): Map<String, String> = this[k]?.let { Kv.decode(it) } ?: emptyMap()

/** Where an opening range starts: a place's clock, so daylight saving moves with it. */
data class OrbSettings(
    val enabled: Boolean = false,
    /** A time zone name such as Europe/London. */
    val zone: String = "Europe/London",
    val startHour: Int = 8,
    val startMinute: Int = 0,
    /** How long the range is, in minutes. */
    val minutes: Int = 30,
    /** How long the box and lines run on after the range closes, in minutes. */
    val extendMinutes: Int = 240,
    val showHigh: Boolean = true,
    val showLow: Boolean = true,
    val showMid: Boolean = true,
    val colour: Long? = null,
) {
    val validZone: Boolean get() = Orb.zoneOf(zone) != null

    fun spec(name: String = "ORB"): OrbSpec = OrbSpec(name, zone, startHour, startMinute, minutes, extendMinutes, showHigh, showLow, showMid, colour ?: Orb.DEFAULT_COLOUR)

    /** The standard look, keeping on or off as it is. */
    fun reset() = OrbSettings(enabled = enabled)

    fun toKv(): Map<String, String> = mapOf(
        "on" to Kv.b(enabled), "zone" to zone, "h" to startHour.toString(), "m" to startMinute.toString(), "len" to minutes.toString(),
        "ext" to extendMinutes.toString(), "sh" to Kv.b(showHigh), "sl" to Kv.b(showLow), "sm" to Kv.b(showMid), "c" to (colour?.toString() ?: ""),
    )

    companion object {
        /** The places the sheet offers, with the clock an opening range usually starts on. */
        val PLACES: List<Triple<String, String, Pair<Int, Int>>> = listOf(
            Triple("London", "Europe/London", 8 to 0),
            Triple("New York", "America/New_York", 9 to 30),
            Triple("Tokyo", "Asia/Tokyo", 9 to 0),
            Triple("UTC", "UTC", 0 to 0),
        )

        fun fromKv(m: Map<String, String>): OrbSettings = with(Kv) {
            val d = OrbSettings()
            OrbSettings(
                m.bool("on", d.enabled), m["zone"]?.takeIf { it.isNotBlank() } ?: d.zone,
                m.int("h", d.startHour, 0..23), m.int("m", d.startMinute, 0..59), m.int("len", d.minutes, 1..720),
                m.int("ext", d.extendMinutes, 0..1440), m.bool("sh", true), m.bool("sl", true), m.bool("sm", true), m.colour("c"),
            )
        }
    }
}

/** What the zones (support and resistance, fair value gaps) look like. Which are on is the chart's layer list. */
data class ZoneSettings(
    val opacity: ZoneOpacity = ZoneOpacity.NORMAL,
    val supportColour: Long? = null,
    val resistanceColour: Long? = null,
    val gapColour: Long? = null,
    val inverseGapColour: Long? = null,
) {
    fun reset() = ZoneSettings()

    fun toKv(): Map<String, String> = mapOf(
        "op" to opacity.name, "s" to (supportColour?.toString() ?: ""), "r" to (resistanceColour?.toString() ?: ""),
        "g" to (gapColour?.toString() ?: ""), "ig" to (inverseGapColour?.toString() ?: ""),
    )

    companion object {
        fun fromKv(m: Map<String, String>): ZoneSettings = with(Kv) {
            ZoneSettings(m.enum("op", ZoneOpacity.NORMAL), m.colour("s"), m.colour("r"), m.colour("g"), m.colour("ig"))
        }
    }
}

/** What the VWAP lines share. Which anchors are on is the chart's indicator list. */
data class VwapSettings(val bands: BandMode = BandMode.TWO) {
    fun toKv(): Map<String, String> = mapOf("b" to bands.name)

    companion object {
        fun fromKv(m: Map<String, String>): VwapSettings = with(Kv) { VwapSettings(m.enum("b", BandMode.TWO)) }
    }
}

/** How big the OLTG labels are. */
enum class LabelSize(val title: String, val scale: Float) { TINY("Tiny", 0.8f), SMALL("Small", 1f), NORMAL("Normal", 1.2f), LARGE("Large", 1.5f) }

/**
 * The OLTG Previous Candle Levels study. Every input and default here is the
 * one the study's page lists (colours, label size, ORB duration and start,
 * averages, VWAP, gaps); how it works inside is not on the page.
 */
data class OltgSettings(
    val enabled: Boolean = false,
    val monthlyHigh: Long = 0xFF9C27B0, val monthlyLow: Long = 0xFF9C27B0, val monthlyMid: Long = 0xFF787B86,
    val weeklyHigh: Long = 0xFFF23645, val weeklyLow: Long = 0xFFF23645,
    val dailyHigh: Long = 0xFFFF9800, val dailyLow: Long = 0xFFFF9800, val dailyMid: Long = 0xFFFDD835,
    val showLabels: Boolean = true,
    val labelSize: LabelSize = LabelSize.SMALL,
    val showOrb: Boolean = true,
    val orbMinutes: Int = 60,
    val orbExtendHours: Int = 2,
    val asiaHour: Int = 20, val asiaMinute: Int = 0,
    /** The page gives one start time and zone; the London start is not on it, so it is set here, never hidden. */
    val londonHour: Int = 3, val londonMinute: Int = 0,
    val orbZone: String = "America/New_York",
    val showEma50: Boolean = true, val showEma100: Boolean = true, val showEma200: Boolean = true,
    val ema50Colour: Long = 0xFF4CAF50, val ema100Colour: Long = 0xFFFDD835, val ema200Colour: Long = 0xFFF23645,
    val ema50Width: Int = 2, val ema100Width: Int = 2, val ema200Width: Int = 2,
    val showVwap: Boolean = true, val vwapColour: Long = 0xFF9C27B0, val vwapWidth: Int = 2,
    val showFvg: Boolean = true, val showBullFvg: Boolean = true, val showBearFvg: Boolean = true,
    val fvgText: Boolean = true, val fvgMid: Boolean = true, val fvgRemoveOnClose: Boolean = true,
    val fvgLength: Int = 12, val fvgMax: Int = 100,
    val bullFvgColour: Long = 0xFF4CAF50, val bearFvgColour: Long = 0xFFF23645,
    val fvgTransparency: Int = 85,
    val bullMidColour: Long = 0xFF4CAF50, val bearMidColour: Long = 0xFFF23645,
) {
    /** The page's defaults, with the study still on or off as it is. */
    fun reset() = OltgSettings(enabled = enabled)

    /** The averages and VWAP this study draws, so the chart computes them. */
    fun neededIndicators(): List<Indicator> = buildList {
        if (!enabled) return@buildList
        if (showEma50) add(Indicator(Indicator.EMA, 50))
        if (showEma100) add(Indicator(Indicator.EMA, 100))
        if (showEma200) add(Indicator(Indicator.EMA, 200))
        if (showVwap) add(Indicator(Indicator.VWAP, 1))
    }

    /** The two opening ranges, Asia then London, as the sheet has them. */
    fun orbSpecs(): List<OrbSpec> = if (!enabled || !showOrb) emptyList() else listOf(
        OrbSpec("Asia", orbZone, asiaHour, asiaMinute, orbMinutes, orbExtendHours * 60, true, true, false, 0xFF9C27B0),
        OrbSpec("London", orbZone, londonHour, londonMinute, orbMinutes, orbExtendHours * 60, true, true, false, 0xFF2962FF),
    )

    fun toKv(): Map<String, String> = linkedMapOf(
        "on" to Kv.b(enabled),
        "mh" to monthlyHigh.toString(), "ml" to monthlyLow.toString(), "mm" to monthlyMid.toString(),
        "wh" to weeklyHigh.toString(), "wl" to weeklyLow.toString(),
        "dh" to dailyHigh.toString(), "dl" to dailyLow.toString(), "dm" to dailyMid.toString(),
        "lab" to Kv.b(showLabels), "ls" to labelSize.name,
        "orb" to Kv.b(showOrb), "olen" to orbMinutes.toString(), "oext" to orbExtendHours.toString(),
        "ah" to asiaHour.toString(), "am" to asiaMinute.toString(), "lh" to londonHour.toString(), "lm" to londonMinute.toString(), "oz" to orbZone,
        "e50" to Kv.b(showEma50), "e100" to Kv.b(showEma100), "e200" to Kv.b(showEma200),
        "e50c" to ema50Colour.toString(), "e100c" to ema100Colour.toString(), "e200c" to ema200Colour.toString(),
        "e50w" to ema50Width.toString(), "e100w" to ema100Width.toString(), "e200w" to ema200Width.toString(),
        "vw" to Kv.b(showVwap), "vwc" to vwapColour.toString(), "vww" to vwapWidth.toString(),
        "fv" to Kv.b(showFvg), "fb" to Kv.b(showBullFvg), "fr" to Kv.b(showBearFvg), "ft" to Kv.b(fvgText), "fm" to Kv.b(fvgMid),
        "fx" to Kv.b(fvgRemoveOnClose), "fl" to fvgLength.toString(), "fn" to fvgMax.toString(),
        "fbc" to bullFvgColour.toString(), "frc" to bearFvgColour.toString(), "ftr" to fvgTransparency.toString(),
        "fbm" to bullMidColour.toString(), "frm" to bearMidColour.toString(),
    )

    companion object {
        fun fromKv(m: Map<String, String>): OltgSettings = with(Kv) {
            val d = OltgSettings()
            OltgSettings(
                enabled = m.bool("on", d.enabled),
                monthlyHigh = m.colour("mh", d.monthlyHigh), monthlyLow = m.colour("ml", d.monthlyLow), monthlyMid = m.colour("mm", d.monthlyMid),
                weeklyHigh = m.colour("wh", d.weeklyHigh), weeklyLow = m.colour("wl", d.weeklyLow),
                dailyHigh = m.colour("dh", d.dailyHigh), dailyLow = m.colour("dl", d.dailyLow), dailyMid = m.colour("dm", d.dailyMid),
                showLabels = m.bool("lab", true), labelSize = m.enum("ls", LabelSize.SMALL),
                showOrb = m.bool("orb", true), orbMinutes = m.int("olen", d.orbMinutes, 1..720), orbExtendHours = m.int("oext", d.orbExtendHours, 0..24),
                asiaHour = m.int("ah", d.asiaHour, 0..23), asiaMinute = m.int("am", d.asiaMinute, 0..59),
                londonHour = m.int("lh", d.londonHour, 0..23), londonMinute = m.int("lm", d.londonMinute, 0..59),
                orbZone = m["oz"]?.takeIf { it.isNotBlank() } ?: d.orbZone,
                showEma50 = m.bool("e50", true), showEma100 = m.bool("e100", true), showEma200 = m.bool("e200", true),
                ema50Colour = m.colour("e50c", d.ema50Colour), ema100Colour = m.colour("e100c", d.ema100Colour), ema200Colour = m.colour("e200c", d.ema200Colour),
                ema50Width = m.int("e50w", 2, 1..5), ema100Width = m.int("e100w", 2, 1..5), ema200Width = m.int("e200w", 2, 1..5),
                showVwap = m.bool("vw", true), vwapColour = m.colour("vwc", d.vwapColour), vwapWidth = m.int("vww", 2, 1..5),
                showFvg = m.bool("fv", true), showBullFvg = m.bool("fb", true), showBearFvg = m.bool("fr", true),
                fvgText = m.bool("ft", true), fvgMid = m.bool("fm", true), fvgRemoveOnClose = m.bool("fx", true),
                fvgLength = m.int("fl", d.fvgLength, 3..200), fvgMax = m.int("fn", d.fvgMax, 1..500),
                bullFvgColour = m.colour("fbc", d.bullFvgColour), bearFvgColour = m.colour("frc", d.bearFvgColour),
                fvgTransparency = m.int("ftr", d.fvgTransparency, 0..100),
                bullMidColour = m.colour("fbm", d.bullMidColour), bearMidColour = m.colour("frm", d.bearMidColour),
            )
        }
    }
}

/** Everything the study sheets save, in one preference. */
data class StudySettings(
    val orb: OrbSettings = OrbSettings(),
    val zones: ZoneSettings = ZoneSettings(),
    val vwap: VwapSettings = VwapSettings(),
    /** Own colour and thickness by indicator id ("ema:21", "vwap:1"). */
    val looks: Map<String, LineLook> = emptyMap(),
    val oltg: OltgSettings = OltgSettings(),
) {
    fun lookOf(id: String): LineLook = looks[id] ?: LineLook()

    /** Sets one line's look; a look with nothing set is dropped so the map holds only changes. */
    fun withLook(id: String, look: LineLook): StudySettings =
        copy(looks = if (look.isStandard) looks - id else looks + (id to look))

    /** Back to the standard colour and thickness for every id with [prefix] ("ema", "sma"). */
    fun withoutLooks(vararg kinds: String): StudySettings =
        copy(looks = looks.filterKeys { id -> kinds.none { id.startsWith("$it:") } })

    fun encode(): String = Kv.encode(mapOf(
        "orb" to Kv.encode(orb.toKv()), "zones" to Kv.encode(zones.toKv()), "vwap" to Kv.encode(vwap.toKv()),
        "oltg" to Kv.encode(oltg.toKv()),
        "looks" to Kv.encode(looks.mapValues { (_, l) -> (l.colour?.toString() ?: "") + "/" + (l.width?.toString() ?: "") }),
    ))

    companion object {
        /** A stored string is user data: anything unreadable falls back to the standard. */
        fun decode(s: String): StudySettings = runCatching {
            val m = Kv.decode(s)
            StudySettings(
                OrbSettings.fromKv(m.sub("orb")), ZoneSettings.fromKv(m.sub("zones")), VwapSettings.fromKv(m.sub("vwap")),
                m.sub("looks").mapNotNull { (id, v) ->
                    val (c, w) = v.split('/').takeIf { it.size == 2 } ?: return@mapNotNull null
                    id to LineLook(c.toLongOrNull(), w.toFloatOrNull()?.takeIf { it in 0.5f..8f })
                }.filter { !it.second.isStandard }.toMap(),
                OltgSettings.fromKv(m.sub("oltg")),
            )
        }.getOrDefault(StudySettings())
    }
}

/** The keys of the seven study sheets (and the OLTG one): what a row or a legend entry opens. */
object StudyKeys {
    const val ORB = "orb"
    const val ZONES = "zones"
    const val EMA = "ema"
    const val VWAP = "vwap"
    const val MONTH = "month"
    const val WEEK = "week"
    const val DAY = "day"
    const val OLTG = "oltg"

    /** In the order the owner listed them, then the OLTG study. */
    val ALL: List<Pair<String, String>> = listOf(ORB to "ORB", ZONES to "Zones", EMA to "EMAs", VWAP to "VWAP", MONTH to "Monthly", WEEK to "Weekly", DAY to "Daily", OLTG to "OLTG levels")

    fun titleOf(key: String): String = when (key) {
        ORB -> "Opening range (ORB)"; ZONES -> "Zones"; EMA -> "Moving averages"; VWAP -> "VWAP"
        MONTH -> "Previous month levels"; WEEK -> "Previous week levels"; DAY -> "Previous day levels"
        else -> "OLTG Previous Candle Levels"
    }

    /** The sheet a moving average or VWAP line on the chart belongs to. */
    fun of(ind: Indicator): String = if (ind.kind == Indicator.VWAP) VWAP else EMA
}
