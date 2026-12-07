package com.golddesk.mobile.ui

import com.golddesk.mobile.data.Strategy
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** The engine's reading of a strategy written in English (POST /strategies/read). Nothing is saved. */
@Serializable
data class StrategyReading(
    val strategy: Strategy? = null,
    @SerialName("read_back") val readBack: List<String> = emptyList(),
    val unread: List<String> = emptyList(),
)

/** The engine's conversion of a TradingView strategy (POST /strategies/import-pine). Nothing is saved. */
@Serializable
data class PineConversion(
    val strategy: Strategy? = null,
    val notes: List<String> = emptyList(),
    @SerialName("not_convertible") val notConvertible: List<String> = emptyList(),
)

/** What the owner is told about a strategy read from words or Pine: exactly what was taken and what was not. */
internal object StrategyReadWords {
    const val WORDS_TITLE = "Write it in your own words"
    const val WORDS_LINE = "Say how it should trade. We show what we read, and what we did not."
    const val PINE_TITLE = "Paste a TradingView strategy"
    const val PINE_LINE = "Simple breakout strategies convert. We list what could not be converted."
    const val UNREAD_HEADING = "Not understood — nothing was taken from these"
    const val READ_HEADING = "What we read"
    const val SAVE_LABEL = "Save, switched off"
    const val SAVE_HINT = "A new strategy always starts switched off. Turn it on from its page after you have read the test."
    const val OPEN_LABEL = "Review, test and save"
    const val WORDS_NONE = "We could not read a strategy from this. Nothing was taken. Your words are still here to edit."
    const val PINE_NONE = "This could not be converted. Only simple breakout strategies convert today, and moving-average crossovers are not supported yet."
    const val NOT_OPENABLE = "We read this, but the builder cannot open it for editing yet, so it cannot be saved here."

    /** One line of the reading: [text] without the "(default)" marker, and whether it is a default the owner may change. */
    data class Line(val text: String, val isDefault: Boolean)

    private const val DEFAULT_MARK = "(default)"

    fun line(raw: String): Line {
        val t = raw.trim()
        return if (t.startsWith(DEFAULT_MARK)) Line(t.removePrefix(DEFAULT_MARK).trim(), true) else Line(t, false)
    }

    fun readBack(lines: List<String>): List<Line> = lines.map { it.trim() }.filter { it.isNotEmpty() }.map(::line)

    /** How a default is shown: it is not something the owner said. */
    fun defaultText(l: Line): String = "Default: ${l.text}. You can change it in the next step."

    fun unread(lines: List<String>): List<String> = lines.map { it.trim() }.filter { it.isNotEmpty() }

    fun cantConvert(line: String): String = "Can't convert: ${line.trim().removePrefix("Can't convert:").trim()}"

    fun notConvertible(lines: List<String>): List<String> = lines.map { it.trim() }.filter { it.isNotEmpty() }.map(::cantConvert)

    fun notes(lines: List<String>): List<String> = lines.map { it.trim() }.filter { it.isNotEmpty() }

    /** A strategy always comes in switched off, whatever the engine sent. */
    fun switchedOff(s: Strategy): Strategy = s.copy(id = "", enabled = false, alert = false)

    /** Only a click on the explicit Save may save: the label says what it does. */
    fun saveLabel(): String = SAVE_LABEL
}
