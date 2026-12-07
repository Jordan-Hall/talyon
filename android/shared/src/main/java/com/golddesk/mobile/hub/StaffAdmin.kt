package com.golddesk.mobile.hub

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/*
 * The staff and owner screens that read and change the brand and the
 * platform: service health, broker profiles, platform brands
 * and channels. Each answer from the hub is read here
 * strictly, so a screen never shows a half-understood reply.
 */

class StaffProblem(message: String) : IllegalStateException(message)

private fun unreadable(what: String): Nothing = throw StaffProblem("The hub's answer about $what could not be read. Refresh and try again.")
private fun obj(e: JsonElement?, what: String): JsonObject = e as? JsonObject ?: unreadable(what)
private fun arr(e: JsonElement?, what: String): JsonArray = e as? JsonArray ?: unreadable(what)
private fun str(e: JsonElement?, what: String): String = (e as? JsonPrimitive)?.takeIf { it.isString }?.content ?: unreadable(what)
private fun flag(e: JsonElement?, what: String): Boolean = (e as? JsonPrimitive)?.takeIf { !it.isString }?.booleanOrNull ?: unreadable(what)
private fun long(e: JsonElement?, what: String): Long = (e as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull ?: unreadable(what)
private fun controlFree(text: String) = text.none { it.isISOControl() }

// ---- service health --------------------------------------------------------

data class ServiceHealth(val service: String, val up: Boolean, val detail: String, val seenMs: Long?, val downSinceMs: Long?)
data class SpeedSummary(val kind: String, val who: String, val count: Long, val medianMs: Double, val p95Ms: Double, val maxMs: Double)
data class OperationsReport(val hours: Int, val services: List<ServiceHealth>, val summaries: List<SpeedSummary>) {
    val down: Int get() = services.count { !it.up }
    /** One line: how the services are now. */
    fun headline(): String = when {
        services.isEmpty() -> "No services have checked in."
        down == 0 -> "✓ All ${services.size} services are running"
        else -> "▲ $down of ${services.size} services are down"
    }
}

object Operations {
    val WINDOWS = listOf(1, 6, 24, 168)

    fun windowWords(hours: Int): String = if (hours == 168) "7 days" else "${hours}h"

    fun parse(text: String, hours: Int): OperationsReport {
        val root = obj(HubJson.parseToJsonElement(text), "service health")
        val status = obj(root["status"], "service health")
        val speed = obj(root["speed"], "speed")
        if ((speed["hours"] as? JsonPrimitive)?.longOrNull != hours.toLong()) unreadable("speed")
        val names = mutableSetOf<String>()
        fun time(e: JsonElement?): Long? = if (e == null || e is JsonNull) null else long(e, "a time").also { if (it < 0) unreadable("a time") }
        val services = arr(status["services"], "service health").map {
            val o = obj(it, "a service")
            val name = str(o["service"], "a service")
            if (name.isBlank() || !names.add(name)) unreadable("a service")
            ServiceHealth(name, flag(o["up"], "a service"), str(o["detail"], "a service"), time(o["seen_ms"]), time(o["down_since_ms"]))
        }
        val keys = mutableSetOf<Pair<String, String>>()
        val summaries = arr(speed["summaries"], "speed").map {
            val o = obj(it, "a timing")
            fun ms(k: String) = (o[k] as? JsonPrimitive)?.doubleOrNull?.takeIf { v -> v.isFinite() && v >= 0 } ?: unreadable("a timing")
            val s = SpeedSummary(str(o["kind"], "a timing"), str(o["who"], "a timing"), long(o["count"], "a timing"), ms("p50_ms"), ms("p95_ms"), ms("max_ms"))
            if (s.kind.isBlank() || s.count < 1 || !keys.add(s.kind to s.who)) unreadable("a timing")
            s
        }
        return OperationsReport(hours, services, summaries)
    }
}

// ---- broker profiles -------------------------------------------------------

data class BrokerProfile(val server: String, val broker: String, val updatedMs: Long, val updatedBy: Long)

/** A connection profile file read on the phone, reduced to the fields the hub accepts. */
class BrokerProfileImport(val server: String, val broker: String, private val body: JsonObject) {
    fun payload(): String = body.toString()
}

object BrokerProfiles {
    const val MAX_BYTES = 64 * 1024

    private fun server(value: String): String {
        if (value.isEmpty() || value.length > 127 || !controlFree(value)) throw StaffProblem("The profile names an invalid broker server.")
        return value
    }

    fun list(text: String): List<BrokerProfile> {
        val o = obj(HubJson.parseToJsonElement(text), "broker profiles")
        val seen = mutableSetOf<String>()
        return arr(o["profiles"], "broker profiles").map {
            val p = obj(it, "a broker profile")
            val s = runCatching { server(str(p["server"], "a broker profile")) }.getOrElse { unreadable("a broker profile") }
            if (!seen.add(s)) unreadable("broker profiles")
            BrokerProfile(s, str(p["broker"], "a broker profile"), long(p["updated_ms"], "a broker profile"), long(p["updated_by"], "a broker profile"))
        }
    }

    /** Reads an exported profile file: a bundle (`{address, profile}`) or a flat profile with its server. Account details never go up. */
    fun read(bytes: ByteArray): BrokerProfileImport {
        if (bytes.isEmpty() || bytes.size > MAX_BYTES) throw StaffProblem("Choose a profile file of at most 64 KB.")
        val text = bytes.toString(Charsets.UTF_8)
        if (!text.toByteArray(Charsets.UTF_8).contentEquals(bytes)) throw StaffProblem("The profile file must be plain UTF-8 text.")
        val root = runCatching { HubJson.parseToJsonElement(text.trimStart('﻿')) }.getOrNull() as? JsonObject
            ?: throw StaffProblem("This file is not a connection profile.")
        val profile = if ("profile" in root) root["profile"] as? JsonObject ?: throw StaffProblem("This file is not a connection profile.") else root
        fun s(o: JsonObject, k: String) = (o[k] as? JsonPrimitive)?.takeIf { it.isString }?.content ?: throw StaffProblem("The profile has no $k.")
        fun n(k: String) = (profile[k] as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull ?: throw StaffProblem("The profile has no $k.")
        val server = server(if (profile === root) s(root, "server") else s(profile["account"] as? JsonObject ?: throw StaffProblem("The profile has no account."), "server"))
        val address = s(root, "address").trim()
        if (address.length !in 1..1024 || !address.split(',').all { part ->
                val host = part.trim().substringBeforeLast(':', ""); val port = part.trim().substringAfterLast(':', "").toIntOrNull()
                host.isNotEmpty() && host.all { it.isLetterOrDigit() && it.code < 128 || it in ".-[]:" } && port != null && port in 1..65535
            }) throw StaffProblem("The profile's broker address must be host:port, or several separated by commas.")
        val clientBuild = n("client_build"); val serverBuild = n("server_build")
        if (clientBuild != 6182L || serverBuild !in 1..65535) throw StaffProblem("This profile is for a client build this app does not support (6182 only).")
        val environment = s(profile, "environment")
        if (environment.toByteArray(Charsets.UTF_8).size !in 1..16384) throw StaffProblem("The profile's compatibility details are missing.")
        val broker = (root["broker"] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty()
        return BrokerProfileImport(server, broker, buildJsonObject {
            put("server", server); put("broker", broker); put("address", address)
            put("client_build", clientBuild); put("server_build", serverBuild); put("environment", environment)
        })
    }

    /** The revision a replacement is checked against: "absent" for a new server, else the one being replaced. */
    fun expected(existing: List<BrokerProfile>, server: String): String = existing.firstOrNull { it.server == server }?.updatedMs?.toString() ?: "absent"
}

// ---- platform brands and channels ------------------------------------------

data class PlatformOffer(val channelId: Long, val name: String, val label: String, val access: String, val live: Boolean)
data class PlatformBrand(val id: String, val name: String, val accent: String, val status: String, val platform: Boolean, val registration: String, val offers: List<PlatformOffer>)
/** A forum topic is a channel of its own: [parentId] is its group, [topicId] its topic, [topic] its title. */
data class PlatformChannel(val id: Long, val name: String, val defaultSymbol: String, val enabled: Boolean, val dialect: JsonObject,
    val parentId: Long? = null, val topicId: Long? = null, val topic: String = "") {
    val isTopic: Boolean get() = parentId != null && topicId != null
}

object Platform {
    private val brandId = Regex("[a-z0-9]{2,40}")
    private val colour = Regex("#[0-9a-fA-F]{6}")
    private val email = Regex("[^@\\s]+@[^@\\s]+\\.[^@\\s]+")

    fun brandId(value: String): String {
        if (!brandId.matches(value)) throw StaffProblem("A brand id is 2 to 40 lowercase letters or digits.")
        return value
    }

    fun channelId(value: Long): Long { if (value == 0L) throw StaffProblem("A channel id cannot be 0."); return value }

    private fun offer(e: JsonElement): PlatformOffer {
        val o = obj(e, "a channel offer")
        // Every offer is grant-only; an older hub may still send the old "ib".
        val access = str(o["access"], "a channel offer")
        if (access != "grant" && access != "ib") unreadable("a channel offer")
        return PlatformOffer(channelId(long(o["channel_id"], "a channel offer")), str(o["name"], "a channel offer"), str(o["label"], "a channel offer"), "grant", flag(o["live"], "a channel offer"))
    }

    fun brand(e: JsonElement, offers: List<PlatformOffer> = emptyList()): PlatformBrand {
        val o = obj(e, "a brand")
        val status = str(o["status"], "a brand"); val accent = str(o["accent"], "a brand")
        if (status != "active" && status != "suspended" || !colour.matches(accent)) unreadable("a brand")
        return PlatformBrand(runCatching { brandId(str(o["id"], "a brand")) }.getOrElse { unreadable("a brand") }, str(o["name"], "a brand"), accent, status,
            flag(o["platform"], "a brand"), str(o["registration"], "a brand"), offers)
    }

    fun brands(text: String): List<PlatformBrand> {
        val o = obj(HubJson.parseToJsonElement(text), "the brands")
        val list = arr(o["tenants"], "the brands").map {
            val entry = obj(it, "a brand")
            val offers = arr(entry["channels"], "a brand's channels").map(::offer)
            if (offers.map { x -> x.channelId }.toSet().size != offers.size) unreadable("a brand's channels")
            brand(entry["tenant"] ?: unreadable("a brand"), offers)
        }
        if (list.map { it.id }.toSet().size != list.size) unreadable("the brands")
        return list
    }

    fun channel(e: JsonElement): PlatformChannel {
        val o = obj(e, "a channel")
        val parent = (o["parent_id"] as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull
        val topicId = (o["topic_id"] as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull
        val topic = (o["topic"] as? JsonPrimitive)?.takeIf { it.isString }?.content.orEmpty()
        return PlatformChannel(channelId(long(o["id"], "a channel")), str(o["name"], "a channel"), str(o["default_symbol"], "a channel"),
            flag(o["enabled"], "a channel"), o["dialect"] as? JsonObject ?: JsonObject(emptyMap()),
            parentId = parent?.takeIf { topicId != null }, topicId = topicId?.takeIf { parent != null }, topic = topic)
    }

    /**
     * The list as the admin shows it: each forum group's own row (its General)
     * with its topics under it, each topic a channel of its own; every other
     * channel by name.
     */
    fun listed(channels: List<PlatformChannel>): List<PlatformChannel> {
        val ids = channels.map { it.id }.toSet()
        fun group(c: PlatformChannel): Long = c.parentId?.takeIf { it in ids } ?: c.id
        val names = channels.associate { it.id to it.name.removePrefix("General — ").lowercase() }
        return channels.sortedWith(compareBy<PlatformChannel>({ names[group(it)] ?: "" }, { group(it) }, { if (group(it) == it.id) 0 else 1 }, { it.name.lowercase() }, { it.id }))
    }

    /** "Topic in SIGNAL FORUM" for a forum topic; empty for any other channel. */
    fun topicOf(c: PlatformChannel, channels: List<PlatformChannel>): String {
        if (!c.isTopic) return ""
        val group = channels.firstOrNull { it.id == c.parentId }?.name?.removePrefix("General — ")
        return if (group.isNullOrBlank()) "Forum topic" else "Topic in $group"
    }

    fun channels(text: String): List<PlatformChannel> {
        val list = arr(obj(HubJson.parseToJsonElement(text), "the channels")["channels"], "the channels").map(::channel)
        if (list.map { it.id }.toSet().size != list.size) unreadable("the channels")
        return list
    }

    fun newBrandBody(id: String, name: String, accent: String): String {
        val n = name.trim()
        if (n.isEmpty() || n.toByteArray(Charsets.UTF_8).size > 80 || !controlFree(n)) throw StaffProblem("Give the brand a name of up to 80 characters.")
        if (!colour.matches(accent)) throw StaffProblem("The accent is a colour like #D9A441.")
        return buildJsonObject { put("id", brandId(id)); put("name", n); put("accent", accent) }.toString()
    }

    fun statusBody(status: String): String {
        if (status != "active" && status != "suspended") throw StaffProblem("A brand is active or suspended.")
        return buildJsonObject { put("status", status) }.toString()
    }

    fun firstUserBody(email: String, name: String, role: String): String {
        val e = email.trim().lowercase(); val r = role.trim()
        if (!Platform.email.matches(e) || e.length > 254) throw StaffProblem("Enter a valid email address.")
        if (r.isEmpty() || r.length > 128 || !controlFree(r + name)) throw StaffProblem("Enter a role key, such as owner.")
        return buildJsonObject { put("email", e); put("name", name.trim()); put("role", r) }.toString()
    }

    fun channelBody(c: PlatformChannel): String {
        val symbol = c.defaultSymbol.trim().uppercase()
        if (c.name.isBlank() || symbol.isEmpty() || !controlFree(c.name + symbol)) throw StaffProblem("Give the channel a name and a default market.")
        return buildJsonObject { put("name", c.name.trim()); put("default_symbol", symbol); put("dialect", c.dialect); put("enabled", c.enabled) }.toString()
    }

    /** Offer a channel to a brand: only members the brand grants it to receive it. */
    fun offerBody(label: String): String {
        val l = label.trim()
        if (l.codePointCount(0, l.length) > 80 || !controlFree(l)) throw StaffProblem("Keep the label under 80 characters.")
        return buildJsonObject { put("access", "grant"); put("label", l) }.toString()
    }

    /** The channels in a desk's settings export (its `signal_channels`), ready to import switched off. */
    fun importRows(text: String): String {
        val root = runCatching { HubJson.parseToJsonElement(text.trimStart('﻿')) }.getOrNull() ?: throw StaffProblem("This file is not a desk settings export.")
        val rows = ((root as? JsonObject)?.get("signal_channels") ?: root) as? JsonArray ?: throw StaffProblem("This file has no signal channels.")
        if (rows.isEmpty()) throw StaffProblem("This file has no signal channels.")
        val ids = mutableSetOf<Long>()
        val out = buildJsonArray {
            for (r in rows) {
                val o = r as? JsonObject ?: throw StaffProblem("A channel in the file could not be read.")
                val id = (o["id"] as? JsonPrimitive)?.takeIf { !it.isString }?.longOrNull?.takeIf { it != 0L } ?: throw StaffProblem("A channel in the file has no id.")
                if (!ids.add(id)) throw StaffProblem("Channel $id is in the file twice.")
                add(buildJsonObject {
                    put("id", id)
                    put("name", (o["name"] as? JsonPrimitive)?.contentOrNull.orEmpty())
                    put("default_symbol", ((o["default_symbol"] as? JsonPrimitive)?.contentOrNull ?: "XAUUSD").uppercase())
                    put("dialect", o["dialect"] as? JsonObject ?: JsonObject(emptyMap()))
                })
            }
        }
        return out.toString()
    }
}
