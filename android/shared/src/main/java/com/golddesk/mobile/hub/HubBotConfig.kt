package com.golddesk.mobile.hub

import java.net.URI
import kotlinx.serialization.json.*

enum class HubBotTokenAction(val wire: String) { Preserve("preserve"), Change("change"), Clear("clear") }

fun canonicalBotVersion(value: String): Long = value.toLongOrNull()?.takeIf { it >= 0 && it.toString() == value } ?: error("Invalid Telegram configuration revision")
internal fun canonicalBotChat(value: String): Long = value.toLongOrNull()?.takeIf { it != 0L && it.toString() == value } ?: error("Use a canonical nonzero Telegram chat ID")
fun decodeBotGroups(payload: String): List<HubBotGroup> {
    require(payload.toByteArray(Charsets.UTF_8).size <= 250000) { "Telegram group list is too large" }
    return HubJson.parseToJsonElement(payload).jsonArray.map { value ->
        val group = value.jsonObject
        require(group.keys == setOf("chat_id", "title", "invite_link")) { "Unexpected group fields" }
        fun text(field: String): String { val value = group.getValue(field).jsonPrimitive; require(value.isString); return value.content }
        HubBotGroup(canonicalBotChat(text("chat_id")), text("title"), text("invite_link"))
    }.also(::validateBotGroups)
}
internal fun validateBotGroups(groups: List<HubBotGroup>) {
    require(groups.size <= 100 && groups.map { it.chatId }.distinct().size == groups.size && groups.all { it.chatId != 0L }) { "Use at most 100 unique nonzero chat IDs" }
    for (group in groups) {
        require(group.title.codePointCount(0, group.title.length) <= 200) { "Group titles can contain at most 200 characters" }
        require(group.inviteLink.toByteArray(Charsets.UTF_8).size <= 2048) { "Group invite links can contain at most 2048 bytes" }
        if (group.inviteLink.isNotEmpty()) {
            val link = URI(group.inviteLink)
            require(link.scheme?.lowercase() == "https" && link.host?.lowercase() in setOf("t.me", "telegram.me") && link.rawUserInfo == null && link.rawFragment == null && (link.port == -1 || link.port == 443)) { "Use an HTTPS Telegram invite link without credentials or a fragment" }
        }
    }
}
fun botWriteBody(action: HubBotTokenAction, token: String, groups: List<HubBotGroup>): JsonObject {
    validateBotGroups(groups)
    val secret = token.trim()
    if (action == HubBotTokenAction.Change) require(secret.isNotEmpty() && secret.toByteArray(Charsets.UTF_8).size <= 512 && secret.none { it.isWhitespace() || it.isISOControl() }) { "Enter a valid bot token of at most 512 bytes without whitespace" }
    else require(token.isEmpty()) { "Only a replacement token can be supplied" }
    require(action != HubBotTokenAction.Clear || groups.isEmpty()) { "Removing the bot must explicitly remove its groups" }
    return buildJsonObject {
        put("token_action", action.wire)
        if (action == HubBotTokenAction.Change) put("bot_token", secret)
        put("groups", buildJsonArray { for (group in groups) add(buildJsonObject { put("chat_id", group.chatId.toString()); put("title", group.title); put("invite_link", group.inviteLink) }) })
    }
}
internal fun decodeHubBot(body: String): HubBot {
    val value = HubJson.parseToJsonElement(body).jsonObject
    fun text(value: JsonElement?): String { val primitive = value as? JsonPrimitive ?: error("Invalid Telegram text"); require(primitive.isString); return primitive.content }
    val version = canonicalBotVersion(text(value["version"]))
    val username = if (value["username"] == JsonNull) null else text(value["username"])
    val groups = value.getValue("groups").jsonArray.map { element -> val group = element.jsonObject; HubBotGroup(canonicalBotChat(text(group["chat_id"])), text(group["title"]), text(group["invite_link"])) }
    validateBotGroups(groups)
    return HubBot(username = username, groups = groups, version = version)
}
internal fun confirmBotWrite(reply: HubBot, action: HubBotTokenAction, groups: List<HubBotGroup>, expectedVersion: Long): HubBot {
    require(reply.version > expectedVersion && reply.groups == groups && (if (action == HubBotTokenAction.Clear) reply.username == null else !reply.username.isNullOrBlank())) { "Telegram configuration could not be confirmed. Refresh before changing it again" }
    return reply
}
