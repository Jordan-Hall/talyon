package com.golddesk.mobile.hub

import org.junit.Assert.*
import org.junit.Test

class HubBotConfigTest {
    private val group = HubBotGroup(Long.MIN_VALUE, "Signals", "https://t.me/+invite")
    @Test fun exactReadMetadataNeverExposesToken() {
        val result = decodeHubBot("""{"username":"desk_bot","version":"9223372036854775807","groups":[{"chat_id":"-9223372036854775808","title":"Signals","invite_link":"https://t.me/+invite"}],"bot_token":"private"}""")
        assertEquals(Long.MAX_VALUE, result.version); assertEquals(listOf(group), result.groups)
        assertFalse(result.toString().contains("private"))
        for (version in listOf("01", "-1", "9223372036854775808")) assertThrows(Exception::class.java) { canonicalBotVersion(version) }
        for (id in listOf("0", "-0", "+1", "01", "-9223372036854775809")) assertThrows(Exception::class.java) { canonicalBotChat(id) }
    }
    @Test fun explicitTokenModesPreserveOrChangeWithoutAccidentalClear() {
        val preserve = botWriteBody(HubBotTokenAction.Preserve, "", listOf(group))
        assertFalse(preserve.containsKey("bot_token")); assertTrue(preserve.toString().contains("\"-9223372036854775808\""))
        val change = botWriteBody(HubBotTokenAction.Change, " token ", listOf(group))
        assertEquals("\"token\"", change["bot_token"].toString())
        assertFalse(botWriteBody(HubBotTokenAction.Clear, "", emptyList()).containsKey("bot_token"))
        assertThrows(IllegalArgumentException::class.java) { botWriteBody(HubBotTokenAction.Clear, "", listOf(group)) }
        for (token in listOf("", "token value", "x".repeat(513), "€".repeat(171))) assertThrows(IllegalArgumentException::class.java) { botWriteBody(HubBotTokenAction.Change, token, emptyList()) }
    }
    @Test fun groupsEnforceUnicodeNamesAndSafeLinks() {
        validateBotGroups(listOf(group.copy(title = "😀".repeat(200))))
        assertThrows(IllegalArgumentException::class.java) { validateBotGroups(listOf(group.copy(title = "😀".repeat(201)))) }
        assertThrows(IllegalArgumentException::class.java) { validateBotGroups(listOf(group, group)) }
        for (link in listOf("http://t.me/x", "https://example.com/x", "https://user:pass@t.me/x", "https://t.me/x#secret", "https://t.me:8443/x")) assertThrows(IllegalArgumentException::class.java) { validateBotGroups(listOf(group.copy(inviteLink = link))) }
    }
    @Test fun confirmationRejectsStaleOrMismatchedAcknowledgements() {
        val bot = HubBot("desk_bot", listOf(group), 43)
        assertEquals(bot, confirmBotWrite(bot, HubBotTokenAction.Preserve, listOf(group), 42))
        assertThrows(IllegalArgumentException::class.java) { confirmBotWrite(bot.copy(version = 42), HubBotTokenAction.Preserve, listOf(group), 42) }
        assertThrows(IllegalArgumentException::class.java) { confirmBotWrite(bot, HubBotTokenAction.Preserve, emptyList(), 42) }
        assertThrows(IllegalArgumentException::class.java) { confirmBotWrite(bot.copy(groups = emptyList()), HubBotTokenAction.Clear, emptyList(), 42) }
        assertEquals(null, confirmBotWrite(HubBot(null, emptyList(), 43), HubBotTokenAction.Clear, emptyList(), 42).username)
    }
}
