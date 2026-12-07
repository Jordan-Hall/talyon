package com.golddesk.mobile.voice

/**
 * Turns the assistant's read-back text into words a voice can say, one sentence
 * at a time. Pure Kotlin (no Android, no model), so it is unit-tested on the JVM.
 *
 * "XAUUSD" is "gold", "0.02" is "nought point nought two", "3,950.5" is "three
 * thousand nine hundred and fifty point five", "1%" is "one percent", "£20" is
 * "twenty pounds", "14:30" is "fourteen thirty". Words stay as written otherwise
 * ("R" stays "R"); the phonemizer lower-cases them.
 */
object SpeechText {
    private val ONES = listOf(
        "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve",
        "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
    )
    private val TENS = listOf("", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety")
    private val SCALES = listOf("", "thousand", "million", "billion", "trillion")

    /** What each three-letter code is called inside a pair: "EURUSD" is "euro dollar". */
    private val CODES = mapOf(
        "USD" to "dollar", "EUR" to "euro", "GBP" to "pound", "JPY" to "yen", "CHF" to "swiss", "AUD" to "australian",
        "CAD" to "canadian", "NZD" to "new zealand", "XAU" to "gold", "XAG" to "silver", "BTC" to "bitcoin", "ETH" to "ethereum",
    )

    /** Instruments that are one word, whatever they are quoted in. */
    private val SINGLE = mapOf(
        "XAUUSD" to "gold", "XAGUSD" to "silver", "BTCUSD" to "bitcoin", "ETHUSD" to "ethereum",
        "XTIUSD" to "oil", "XBRUSD" to "oil", "USOIL" to "oil", "UKOIL" to "oil", "WTI" to "oil",
        "US30" to "dow jones", "DJ30" to "dow jones", "NAS100" to "nasdaq", "USTEC" to "nasdaq", "US100" to "nasdaq",
        "SPX500" to "s and p five hundred", "US500" to "s and p five hundred", "GER40" to "dax", "DE40" to "dax",
        "UK100" to "footsie", "JP225" to "nikkei",
    )

    /** A lone code in a sentence. */
    private val ALONE = mapOf(
        "BTC" to "bitcoin", "ETH" to "ethereum", "XAU" to "gold", "XAG" to "silver",
        "USD" to "dollars", "EUR" to "euros", "GBP" to "pounds", "JPY" to "yen",
    )

    /** Whole number in words, British style ("and" before the last tens and ones). Digit by digit when it is very long. */
    fun integerWords(digits: String): String {
        val clean = digits.trimStart('0').ifEmpty { "0" }
        if (clean.length > 15) return digits.map { ONES[it - '0'] }.joinToString(" ")
        if (clean == "0") return "zero"
        val groups = ArrayList<Int>()
        var rest = clean
        while (rest.isNotEmpty()) {
            groups.add(rest.takeLast(3).toInt())
            rest = rest.dropLast(3)
        }
        val parts = ArrayList<String>()
        for (i in groups.indices.reversed()) {
            val g = groups[i]
            if (g == 0) continue
            val higher = groups.subList(i + 1, groups.size).any { it != 0 }
            var words = below1000(g)
            if (i == 0 && g < 100 && higher) words = "and $words"
            parts.add(if (i > 0) "$words ${SCALES[i]}" else words)
        }
        return parts.joinToString(" ")
    }

    private fun below1000(n: Int): String {
        val h = n / 100
        val r = n % 100
        val sb = StringBuilder()
        if (h > 0) sb.append(ONES[h]).append(" hundred")
        if (r > 0) {
            if (h > 0) sb.append(" and ")
            sb.append(below100(r))
        }
        return sb.toString()
    }

    private fun below100(n: Int): String =
        if (n < 20) ONES[n] else TENS[n / 10] + if (n % 10 > 0) " " + ONES[n % 10] else ""

    /** "nought point nought two" for 0.02; whole numbers as [integerWords]. */
    fun numberWords(whole: String, fraction: String?): String {
        val intPart = whole.replace(",", "")
        val head = if (fraction != null && intPart.trimStart('0').isEmpty()) "nought" else integerWords(intPart)
        if (fraction.isNullOrEmpty()) return head
        return head + " point " + fraction.map { if (it == '0') "nought" else ONES[it - '0'] }.joinToString(" ")
    }

    /** "14:30" is "fourteen thirty", "09:05" "oh nine oh five", "14:00" "fourteen hundred". */
    fun timeWords(hour: Int, minute: Int): String {
        if (hour == 0 && minute == 0) return "midnight"
        val h = if (hour == 0) "zero" else if (hour < 10) "oh ${ONES[hour]}" else below100(hour)
        val m = when {
            minute == 0 -> "hundred"
            minute < 10 -> "oh ${ONES[minute]}"
            else -> below100(minute)
        }
        return "$h $m"
    }

    private fun money(symbol: Char, whole: String, fraction: String?): String {
        val (major, majors, minorName) = when (symbol) {
            '£' -> Triple("pound", "pounds", "pence")
            '€' -> Triple("euro", "euros", "cents")
            else -> Triple("dollar", "dollars", "cents")
        }
        val w = whole.replace(",", "")
        val cents = fraction?.let { (it + "00").take(2).toInt() } ?: 0
        val longFraction = fraction != null && fraction.length > 2
        if (longFraction) return numberWords(whole, fraction) + " " + majors
        val parts = ArrayList<String>()
        val isOne = w.trimStart('0') == "1"
        val zeroWhole = w.trimStart('0').isEmpty()
        if (!zeroWhole || cents == 0) parts.add(integerWords(w) + " " + if (isOne) major else majors)
        if (cents > 0) parts.add(below100(cents) + if (zeroWhole) " $minorName" else "")
        return parts.joinToString(" ")
    }

    private val NUMBER = """\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+(?:\.\d+)?"""
    private val RE_SLASH_PAIR = Regex("""\b([A-Z]{3})/([A-Z]{3})\b""")
    private val RE_TICKER = Regex("""\b[A-Z]{2,6}\d{0,3}\b(?:\.[a-z]{1,2}\b)?""")
    private val RE_TIME = Regex("""(?<![\d:.])([01]?\d|2[0-3]):([0-5]\d)(?![\d:])""")
    private val RE_MONEY = Regex("""([£$€])\s?($NUMBER)""")
    private val RE_PERCENT = Regex("""($NUMBER)\s?%""")
    private val RE_RANGE = Regex("""(?<=\d)\s?[-–]\s?(?=\d)""")
    private val RE_NEG = Regex("""(?<![\w.])[-−](?=[\d£$€])""")
    private val RE_PLUS = Regex("""(?<![\w.])\+(?=\d)""")
    private val RE_NUMBER = Regex(NUMBER)
    private val RE_GLUED = Regex("""(?<=[A-Za-z])(?=\d)|(?<=\d)(?=[A-Za-z])""")

    private fun pair(a: String, b: String): String? {
        val one = SINGLE[a + b]
        if (one != null) return one
        val x = CODES[a] ?: return null
        val y = CODES[b] ?: return null
        return if (b == "USD" && (a == "XAU" || a == "XAG" || a == "BTC" || a == "ETH")) x else "$x $y"
    }

    private fun split(number: String): Pair<String, String?> {
        val dot = number.indexOf('.')
        return if (dot < 0) number to null else number.substring(0, dot) to number.substring(dot + 1)
    }

    /** The read-back text with every number, symbol and instrument turned into words (no sentence splitting). */
    fun speakable(raw: String): String {
        var t = raw.replace('’', '\'').replace('‘', '\'').replace('“', '"').replace('”', '"').replace(' ', ' ')
        t = t.replace(Regex("""\s*\r?\n+\s*"""), " | ")
        t = RE_SLASH_PAIR.replace(t) { m -> pair(m.groupValues[1], m.groupValues[2])?.let { " $it " } ?: m.value }
        t = RE_TICKER.replace(t) { m ->
            val base = m.value.substringBefore('.')
            val word = SINGLE[base] ?: if (base.length == 6) pair(base.take(3), base.drop(3)) else ALONE[base]
            word?.let { " $it " } ?: m.value
        }
        t = RE_RANGE.replace(t, " to ")
        t = RE_NEG.replace(t, " minus ")
        t = RE_PLUS.replace(t, " plus ")
        t = RE_TIME.replace(t) { m -> " " + timeWords(m.groupValues[1].toInt(), m.groupValues[2].toInt()) + " " }
        t = RE_MONEY.replace(t) { m -> val (w, f) = split(m.groupValues[2]); " " + money(m.groupValues[1][0], w, f) + " " }
        t = RE_PERCENT.replace(t) { m ->
            val (w, f) = split(m.groupValues[1])
            " " + numberWords(w, f) + " percent "
        }
        t = RE_GLUED.replace(t, " ")
        t = RE_NUMBER.replace(t) { m ->
            val (w, f) = split(m.value)
            " " + numberWords(w, f) + " "
        }
        t = t.replace("&", " and ").replace("@", " at ").replace("%", " percent ").replace("+", " plus ")
        // Anything else that is not a word or a mark the voice knows becomes a pause or a space.
        t = t.replace(Regex("""(?<=[A-Za-z])-(?=[A-Za-z])"""), " ")
        t = t.replace(Regex("""[;:()\[\]{}"—–\-/\\]"""), " , ").replace(Regex("""[^A-Za-z'|,.?!… ]"""), " ")
        t = t.replace("…", ".")
        return t.replace(Regex("""\s+"""), " ").trim()
    }

    private val ABBREVIATION = Regex("""(?:\b(?:mr|mrs|ms|dr|prof|sr|jr|st|vs|etc|no|inc|ltd|co|e\.g|i\.e|a\.m|p\.m)|\b[A-Z])\.$""", RegexOption.IGNORE_CASE)
    private val BREAK = Regex("""(?<=[.!?])\s+(?=[A-Za-z])|\s*\|\s*""")

    /** Splits spoken words into sentences, not after titles or initials. Each ends with a mark. */
    fun sentences(spoken: String): List<String> {
        val result = ArrayList<String>()
        var current = ""
        for (piece in spoken.split(BREAK)) {
            val p = piece.trim().trim(',').trim()
            if (p.isEmpty()) continue
            current = if (current.isEmpty()) p else "$current $p"
            if (!ABBREVIATION.containsMatchIn(current)) { result.add(current); current = "" }
        }
        if (current.isNotEmpty()) result.add(current)
        return result.filter { s -> s.any { it.isLetter() } }.map { s ->
            val clean = s.replace(Regex("""\s+([,.?!])"""), "$1").replace(Regex("""([,.?!])\1+"""), "$1")
            if (clean.last() in ".?!") clean else "$clean."
        }
    }

    /** The whole path: read-back text to sentences of speakable words. */
    fun sentencesFor(text: String): List<String> = sentences(speakable(text))
}
