package com.golddesk.mobile.voice

import org.junit.Assert.assertEquals
import org.junit.Test

class SpeechTextTest {
    private fun say(text: String) = SpeechText.speakable(text)

    @Test fun goldAndBitcoinHaveOneWord() {
        assertEquals("gold", say("XAUUSD"))
        assertEquals("bitcoin", say("BTCUSD"))
        assertEquals("gold", say("XAU/USD"))
        assertEquals("gold", say("XAUUSD.m"))
    }

    @Test fun otherPairsAreSpelledAsPairs() {
        assertEquals("euro dollar", say("EURUSD"))
        assertEquals("pound yen", say("GBPJPY"))
        assertEquals("australian dollar", say("AUDUSD"))
        assertEquals("Sold euro dollar at one point nought", say("Sold EURUSD at 1.0"))
    }

    @Test fun decimalsReadDigitByDigit() {
        assertEquals("nought point nought two", say("0.02"))
        assertEquals("one point five", say("1.5"))
        assertEquals("zero", say("0"))
    }

    @Test fun thousandsGetBritishAnd() {
        assertEquals("three thousand nine hundred and fifty point five", say("3,950.5"))
        assertEquals("three thousand nine hundred and fifty", say("3950"))
        assertEquals("two thousand and five", say("2005"))
        assertEquals("one hundred and one", say("101"))
        assertEquals("one million two hundred and fifty thousand", say("1,250,000"))
        assertEquals("one thousand", say("1000"))
        assertEquals("one thousand one hundred", say("1100"))
    }

    @Test fun percentAndMoney() {
        assertEquals("one percent", say("1%"))
        assertEquals("nought point five percent", say("0.5%"))
        assertEquals("twenty pounds", say("£20"))
        assertEquals("one pound", say("£1"))
        assertEquals("twenty dollars fifty", say("$20.50"))
        assertEquals("fifty pence", say("£0.50"))
        assertEquals("minus one point five percent", say("-1.5%"))
    }

    @Test fun timesRangesAndGluedLetters() {
        assertEquals("fourteen thirty", say("14:30"))
        assertEquals("oh nine oh five", say("09:05"))
        assertEquals("fourteen hundred", say("14:00"))
        assertEquals("R", say("R"))
        assertEquals("two R", say("2R"))
        assertEquals("TP one", say("TP1"))
        assertEquals("M fifteen", say("M15"))
        assertEquals("three thousand nine hundred and forty to three thousand nine hundred and fifty", say("3940-3950"))
    }

    @Test fun readBackSentence() {
        assertEquals(
            listOf("Bought gold at three thousand nine hundred and fifty point five.", "Stop three thousand nine hundred and forty!"),
            SpeechText.sentencesFor("Bought XAUUSD at 3,950.5. Stop 3,940!"),
        )
        assertEquals(listOf("Buy nought point two lots."), SpeechText.sentencesFor("Buy 0.2 lots"))
    }

    @Test fun sentencesSplitOnLinesAndKeepTitles() {
        assertEquals(listOf("Line one.", "Line two."), SpeechText.sentencesFor("Line one\nLine two"))
        assertEquals(listOf("Dr. Smith said hello."), SpeechText.sentencesFor("Dr. Smith said hello."))
        assertEquals(emptyList<String>(), SpeechText.sentencesFor("  ...  "))
    }

    @Test fun integerWordsOfVeryLongNumbersGoDigitByDigit() {
        assertEquals("one two three four five six seven eight nine one two three four five six seven", SpeechText.integerWords("1234567891234567"))
    }
}
