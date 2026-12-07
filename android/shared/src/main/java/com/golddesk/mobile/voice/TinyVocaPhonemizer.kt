package com.golddesk.mobile.voice

/** Phoneme ids and stress for one utterance, as tiny-voca's graph takes them (start and end tokens included). */
class Phonemized(val ids: IntArray, val stress: IntArray, val unknown: List<String>) {
    val size: Int get() = ids.size
}

/**
 * A small port of "dizione" (Apache-2.0, https://github.com/n4ze3m/dizione), the phonemizer tiny-voca was trained
 * with. It ports the path that matters for read-back text: the dictionary built from CMUdict (lexicon.tsv, IPA
 * with stress marks), the token sequence (`symbols.tokenize`), and dizione's own last resort when it has no
 * unknown-word model: the names of the letters. Regular endings (s, 's, ed, ing) of dictionary words are added on
 * top. Not ported: the neural unknown-word model, homograph rules and sentence-level stress. No Android and no
 * ONNX Runtime in here, so it is unit-tested on the JVM.
 */
class TinyVocaPhonemizer(private val lexicon: Map<String, String>) {

    /** Words the dictionary lacks that our read-back says (checked before the dictionary). */
    private val extras = mapOf(
        "nought" to "n ˈɔː t",
        "ethereum" to "ɪ θ ˈiə ɹ iə m",
    )

    private fun fromText(text: String): List<Pair<String, Int>> = text.split(' ').filter { it.isNotEmpty() }.map { unit ->
        when (unit[0]) {
            STRESS_PRIMARY -> unit.substring(1) to 1
            STRESS_SECONDARY -> unit.substring(1) to 2
            else -> unit to 0
        }
    }

    private fun known(word: String): List<Pair<String, Int>>? =
        (extras[word] ?: lexicon[word])?.let(::fromText)

    private val sibilants = setOf("s", "z", "ʃ", "ʒ", "tʃ", "dʒ")
    private val voiceless = setOf("p", "t", "k", "f", "θ")

    private fun plural(base: List<Pair<String, Int>>): List<Pair<String, Int>> {
        val last = base.last().first
        val add = when { last in sibilants -> listOf("ɪ", "z"); last in voiceless -> listOf("s"); else -> listOf("z") }
        return base + add.map { it to 0 }
    }

    private fun past(base: List<Pair<String, Int>>): List<Pair<String, Int>> {
        val last = base.last().first
        val add = when { last == "t" || last == "d" -> listOf("ɪ", "d"); last in voiceless || last == "s" || last == "ʃ" || last == "tʃ" -> listOf("t"); else -> listOf("d") }
        return base + add.map { it to 0 }
    }

    /** A word the dictionary lacks, from a dictionary stem and a regular ending; null when there is no such stem. */
    private fun derived(word: String): List<Pair<String, Int>>? {
        if (word.length < 4) return null
        if (word.endsWith("'s")) return known(word.dropLast(2))?.let(::plural)
        if (word.endsWith("ies")) known(word.dropLast(3) + "y")?.let { return plural(it) }
        if (word.endsWith("es")) known(word.dropLast(2))?.takeIf { it.last().first in sibilants }?.let { return plural(it) }
        if (word.endsWith("s") && !word.endsWith("ss")) known(word.dropLast(1))?.let { return plural(it) }
        if (word.endsWith("ed")) {
            known(word.dropLast(2))?.let { return past(it) }
            known(word.dropLast(1))?.let { return past(it) }
        }
        if (word.endsWith("ing")) {
            val stem = word.dropLast(3)
            val base = known(stem) ?: known(stem + "e") ?: (if (stem.length > 2 && stem[stem.length - 1] == stem[stem.length - 2]) known(stem.dropLast(1)) else null)
            if (base != null) return base + listOf("ɪ" to 0, "ŋ" to 0)
        }
        return null
    }

    /** Letter names, joined: the last letter keeps the main stress, the others drop to secondary. */
    private fun spell(word: String): List<Pair<String, Int>> {
        val names = word.filter { it in 'a'..'z' }.mapNotNull { LETTERS[it.toString()]?.let(::fromText) }
        val out = ArrayList<Pair<String, Int>>()
        names.forEachIndexed { i, name ->
            name.forEach { (phone, stress) -> out.add(phone to if (stress != 0 && i < names.size - 1) 2 else stress) }
        }
        return out
    }

    /** Pronunciation of one lower-case word: dictionary, then regular endings, then letter names. */
    fun word(word: String): List<Pair<String, Int>> {
        known(word)?.let { return it }
        val trimmed = word.trim('\'')
        if (trimmed.isEmpty()) return emptyList()
        known(trimmed)?.let { return it }
        derived(trimmed)?.let { return it }
        return spell(trimmed)
    }

    /** `symbols.tokenize` of dizione: start token, words joined by <sp>, punctuation collapsed, end token. Null when nothing is pronounceable. */
    fun phonemize(text: String): Phonemized? {
        val symbols = arrayListOf(BOS)
        val stress = arrayListOf(0)
        val unknown = ArrayList<String>()
        for (m in TOKEN.findAll(text.lowercase())) {
            val token = m.value
            if (token in PUNCTUATION) {
                if (symbols.last() != token) { symbols.add(token); stress.add(0) }
                continue
            }
            val phones = word(token)
            if (phones.isEmpty()) continue
            if (symbols.last() in PHONE_SET || symbols.last() == UNK) { symbols.add(SP); stress.add(0) }
            for ((phone, level) in phones) {
                if (phone in PHONE_SET) { symbols.add(phone); stress.add(level) }
                else { unknown.add(phone); symbols.add(UNK); stress.add(0) }
            }
        }
        symbols.add(EOS); stress.add(0)
        if (symbols.none { it in PHONE_SET || it == UNK }) return null
        return Phonemized(IntArray(symbols.size) { SYMBOL_TO_ID.getValue(symbols[it]) }, stress.toIntArray(), unknown)
    }

    /** One utterance holds at most 512 tokens: longer sentences are cut at commas, then by words. */
    fun fit(sentence: String, maxTokens: Int = MAX_TOKENS - 12): List<Phonemized> {
        val whole = phonemize(sentence) ?: return emptyList()
        if (whole.size <= maxTokens) return listOf(whole)
        val pieces = sentence.split(Regex("""(?<=[,;:—])\s+"""))
        if (pieces.size > 1) return pieces.flatMap { fit(it, maxTokens) }
        val words = sentence.split(' ').filter { it.isNotEmpty() }
        if (words.size < 2) return emptyList()
        val half = (words.size + 1) / 2
        return fit(words.take(half).joinToString(" "), maxTokens) + fit(words.drop(half).joinToString(" "), maxTokens)
    }

    companion object {
        const val STRESS_PRIMARY = 'ˈ'
        const val STRESS_SECONDARY = 'ˌ'
        const val MAX_TOKENS = 512
        const val BOS = "<bos>"
        const val EOS = "<eos>"
        const val SP = "<sp>"
        const val UNK = "<unk>"

        /** The 12 punctuation marks, then the 59 phones. The order is the model's vocabulary (config.json), append-only. */
        private val PUNCT_LIST = listOf(",", ".", "?", "!", ";", ":", "\"", "'", "(", ")", "—", "…")
        private val PHONE_LIST = listOf(
            "p", "b", "t", "d", "k", "ɡ", "f", "v", "θ", "ð", "s", "z", "ʃ", "ʒ", "h", "m", "n", "ŋ", "l", "ɹ",
            "j", "w", "tʃ", "dʒ", "ɾ", "ʔ", "ə", "ɐ", "ɚ", "ᵻ", "ɪ", "i", "iː", "ɛ", "æ",
            "ʌ", "ɑː", "ɔ", "ɔː", "ʊ", "uː", "ɜː", "eɪ", "aɪ", "ɔɪ", "oʊ",
            "aʊ", "iə", "oː", "ɑːɹ", "ɔːɹ", "oːɹ", "ɪɹ", "ɛɹ", "ʊɹ",
            "aɪɚ", "aɪə", "əl", "n̩",
        )
        val SYMBOLS: List<String> = listOf("<pad>", BOS, EOS, SP, UNK) + PUNCT_LIST + PHONE_LIST
        val SYMBOL_TO_ID: Map<String, Int> = SYMBOLS.withIndex().associate { it.value to it.index }
        private val PHONE_SET = PHONE_LIST.toSet()
        private val PUNCTUATION = setOf(",", ".", "?", "!", ";", ":", "…")
        private val TOKEN = Regex("""[a-z][a-z']*|'[a-z]+|[,.?!;:…]""")

        private val LETTERS: Map<String, String> = mapOf(
            "a" to "ˈeɪ", "b" to "b ˈiː", "c" to "s ˈiː", "d" to "d ˈiː", "e" to "ˈiː",
            "f" to "ˈɛ f", "g" to "dʒ ˈiː", "h" to "ˈeɪ tʃ", "i" to "ˈaɪ",
            "j" to "dʒ ˈeɪ", "k" to "k ˈeɪ", "l" to "ˈɛ l", "m" to "ˈɛ m", "n" to "ˈɛ n",
            "o" to "ˈoʊ", "p" to "p ˈiː", "q" to "k j ˈuː", "r" to "ˈɑːɹ", "s" to "ˈɛ s",
            "t" to "t ˈiː", "u" to "j ˈuː", "v" to "v ˈiː", "w" to "d ˈʌ b əl j uː",
            "x" to "ˈɛ k s", "y" to "w ˈaɪ", "z" to "z ˈiː",
        )

        /** Parses lexicon.tsv: one "word<TAB>phones" per line. */
        fun parseLexicon(lines: Sequence<String>): Map<String, String> {
            val map = HashMap<String, String>(200_000)
            for (line in lines) {
                val tab = line.indexOf('\t')
                if (tab > 0) map[line.substring(0, tab)] = line.substring(tab + 1)
            }
            return map
        }
    }
}
