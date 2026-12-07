package com.golddesk.mobile.voice

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class TinyVocaPhonemizerTest {
    // Lines as in phonemizer/lexicon.tsv (IPA with stress marks), a few words only.
    private val lexicon = TinyVocaPhonemizer.parseLexicon(
        sequenceOf(
            "gold\tɡ ˈoʊ l d",
            "dollar\td ˈɑː l ɚ",
            "a\tɐ",
            "no tab here",
        ),
    )
    private val p = TinyVocaPhonemizer(lexicon)

    @Test fun vocabularyIsTheModelsOrder() {
        assertEquals(76, TinyVocaPhonemizer.SYMBOLS.size)
        assertEquals(1, TinyVocaPhonemizer.SYMBOL_TO_ID.getValue("<bos>"))
        assertEquals(6, TinyVocaPhonemizer.SYMBOL_TO_ID.getValue("."))
        assertEquals(22, TinyVocaPhonemizer.SYMBOL_TO_ID.getValue("ɡ"))
        assertEquals(26, TinyVocaPhonemizer.SYMBOL_TO_ID.getValue("ð"))
        assertEquals(75, TinyVocaPhonemizer.SYMBOL_TO_ID.getValue("n̩"))
    }

    @Test fun lexiconParsingSkipsLinesWithoutATab() {
        assertEquals(3, lexicon.size)
    }

    @Test fun dictionaryWordWithStressAndFinalMark() {
        val r = p.phonemize("Gold.")!!
        assertArrayEquals(intArrayOf(1, 22, 62, 35, 20, 6, 2), r.ids)
        assertArrayEquals(intArrayOf(0, 0, 1, 0, 0, 0, 0), r.stress)
    }

    @Test fun wordsAreJoinedByASpaceTokenAndMarksCollapse() {
        assertArrayEquals(intArrayOf(1, 22, 62, 35, 20, 3, 22, 62, 35, 20, 8, 2), p.phonemize("gold gold!!")!!.ids)
    }

    @Test fun unknownWordsAreSpelledWithLetterNames() {
        val r = p.phonemize("xq")!!
        assertArrayEquals(intArrayOf(1, 50, 21, 27, 21, 37, 57, 2), r.ids)
        // the last letter keeps the main stress, earlier letters drop to secondary
        assertArrayEquals(intArrayOf(0, 2, 0, 0, 0, 0, 1, 0), r.stress)
    }

    @Test fun regularPluralOfADictionaryWord() {
        assertArrayEquals(intArrayOf(1, 20, 53, 35, 45, 28, 2), p.phonemize("dollars")!!.ids)
    }

    @Test fun readBackWordsTheDictionaryLacks() {
        assertArrayEquals(intArrayOf(1, 33, 55, 19, 2), p.phonemize("nought")!!.ids)
    }

    @Test fun nothingToSayGivesNull() {
        assertNull(p.phonemize("..."))
        assertNull(p.phonemize(""))
    }

    @Test fun longSentencesAreCutToFit() {
        val text = List(400) { "a" }.joinToString(" ")
        val whole = p.phonemize(text)!!
        assertTrue(whole.size > 500)
        val pieces = p.fit(text)
        assertTrue(pieces.size > 1)
        assertTrue(pieces.all { it.size <= TinyVocaPhonemizer.MAX_TOKENS })
        assertNotNull(p.fit("gold").single())
    }
}
