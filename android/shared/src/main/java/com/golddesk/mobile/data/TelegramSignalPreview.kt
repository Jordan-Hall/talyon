package com.golddesk.mobile.data

/**
 * Lightweight, offline signal-message preview for the personal Telegram tab.
 * Lets a user paste a sample post from their own Telegram channel and see how
 * direction, market, entry, stop, targets and management updates read BEFORE
 * turning Auto on — never sends anything to the engine or broker.
 */
object TelegramSignalPreview {
    data class Preview(
        val kind: String, // "entry" | "management" | "ignored"
        val summary: String,
        val detail: String,
        val warnings: List<String> = emptyList(),
    )

    private val SYMBOL_RE = Regex(
        """\b(XAUUSD|XAGUSD|GOLD|BTCUSD|BTC|ETHUSD|NAS100|US100|USTEC|NDX|SP500|US500|SPX|US30|GER40|DE40|DAX|USOIL|UKOIL|WTI|EURUSD|GBPUSD|USDJPY|GBPJPY|EURJPY|AUDUSD|USDCAD|USDCHF|NZDUSD|EURGBP|GBPCAD|EURAUD)\b""",
        RegexOption.IGNORE_CASE,
    )
    private val BUY_RE = Regex("""\b(BUY|LONG|BUY\s+LIMIT|BUY\s+STOP)\b""", RegexOption.IGNORE_CASE)
    private val SELL_RE = Regex("""\b(SELL|SHORT|SELL\s+LIMIT|SELL\s+STOP)\b""", RegexOption.IGNORE_CASE)
    private val SL_RE = Regex("""\b(?:SL|STOP\s*LOSS|STOP)\s*[:=@]?\s*(\d+(?:\.\d+)?)""", RegexOption.IGNORE_CASE)
    private val TP_RE = Regex("""\b(?:TP\s*\d*|TAKE\s*PROFIT\s*\d*|TARGET\s*\d*)\s*[:=@]?\s*(\d+(?:\.\d+)?)""", RegexOption.IGNORE_CASE)
    private val ENTRY_RE = Regex("""(?:@|ENTRY|AT|ZONE|NOW|LIMIT|BUY|SELL)\s*[:=@]?\s*(\d{2,6}(?:\.\d+)?)(?:\s*[-–/]\s*(\d{2,6}(?:\.\d+)?))?""", RegexOption.IGNORE_CASE)
    private val MGMT_RE = Regex("""\b(BREAKEVEN|BREAK\s*EVEN|SL\s*TO\s*BE|MOVE\s*SL|RISK\s*FREE|CLOSE\s*HALF|CLOSE\s*ALL|CLOSE\s*NOW|SECURE|PARTIALS?|CANCEL|DELETE\s*LIMIT)\b""", RegexOption.IGNORE_CASE)

    fun parse(raw: String): Preview {
        val text = raw.trim()
        if (text.isBlank()) {
            return Preview("ignored", "Paste a message to preview", "Try a real call or update from your Telegram channel.")
        }
        val buy = BUY_RE.containsMatchIn(text)
        val sell = SELL_RE.containsMatchIn(text)
        val sym = SYMBOL_RE.find(text)?.groupValues?.get(1)?.uppercase()?.let {
            when (it) {
                "GOLD" -> "XAUUSD"
                "BTC" -> "BTCUSD"
                "US100", "USTEC", "NDX" -> "NAS100"
                "US500", "SPX" -> "SP500"
                "DE40", "DAX" -> "GER40"
                "WTI" -> "USOIL"
                else -> it
            }
        }
        val sl = SL_RE.find(text)?.groupValues?.get(1)
        val tps = TP_RE.findAll(text).map { it.groupValues[1] }.distinct().toList()
        val entryMatch = ENTRY_RE.find(text)
        val entry = entryMatch?.let { m ->
            val a = m.groupValues[1]
            val b = m.groupValues.getOrNull(2).orEmpty()
            if (b.isNotBlank()) "$a–$b" else a
        }

        if ((buy xor sell)) {
            val side = if (buy) "BUY" else "SELL"
            val warnings = buildList {
                if (sym == null) add("No market symbol found — channel's default symbol will be used.")
                if (sl == null) add("No stop loss found — channels requiring a stated stop will skip this.")
                if (tps.isEmpty()) add("No take-profit levels found — trade will rely on trailing or manual updates.")
            }
            val market = sym ?: "(default symbol)"
            val parts = buildList {
                if (entry != null) add("entry $entry")
                if (sl != null) add("SL $sl")
                if (tps.isNotEmpty()) add("TP " + tps.take(4).joinToString(" / "))
            }
            return Preview(
                kind = "entry",
                summary = "$side $market",
                detail = if (parts.isEmpty()) "Direction detected without explicit prices." else parts.joinToString(" · "),
                warnings = warnings,
            )
        }

        val mgmt = MGMT_RE.findAll(text).map { it.value.uppercase() }.distinct().toList()
        if (mgmt.isNotEmpty()) {
            return Preview(
                kind = "management",
                summary = "Trade management update",
                detail = "Detected actions: ${mgmt.joinToString(", ")}. Applied only when 'Follow updates' is on for this channel.",
            )
        }

        return Preview(
            kind = "ignored",
            summary = "Not a trade call",
            detail = "No buy/sell call or trade management action detected — this message would be safely logged and ignored.",
        )
    }
}
