package com.golddesk.mobile.data

import com.golddesk.mobile.hub.HubClient
import kotlinx.coroutines.CancellationException

/**
 * One member's price alerts, wherever they are made (docs/HUB.md, Price
 * alerts). Signed in to the brand, the hub keeps the list and every change
 * goes there first; the engine on this phone then gets the whole list, so
 * it watches the broker's prices for the member. Not signed in, the alerts
 * live on this account's engine only.
 *
 * Both Android apps use this: the native screens and the React Native host.
 */
object PriceAlertSync {
    /**
     * The member's list, copied to the engine when there is one. Alerts made
     * on this account before the member signed in (or before the hub kept
     * alerts) are never lost to a sync: the engine hands them back, they are
     * added to the member's list with their own ids, and the next copy makes
     * them the hub's.
     */
    suspend fun pull(hub: HubClient?, core: CoreClient?): AlertList {
        if (hub == null) return AlertList(core?.listAlerts().orEmpty())
        var list = hub.memberAlerts()
        if (core == null) return list
        val local = copyToEngine(core, list.alerts)
        if (local.isNotEmpty()) {
            for (alert in local) {
                try { hub.saveMemberAlert(null, alert.draft()) } catch (c: CancellationException) { throw c } catch (_: Throwable) {}
            }
            list = hub.memberAlerts()
            copyToEngine(core, list.alerts)
        }
        return list
    }

    /** The engine's copy may lag; an engine that cannot take it now gets it at the next pull. */
    private suspend fun copyToEngine(core: CoreClient, alerts: List<AlertInfo>): List<AlertInfo> =
        try { core.syncAlerts(alerts) } catch (c: CancellationException) { throw c } catch (_: Throwable) { emptyList() }

    suspend fun save(hub: HubClient?, core: CoreClient?, id: String?, draft: AlertDraft): AlertInfo {
        PriceAlertWords.problem(draft)?.let { throw IllegalArgumentException(it) }
        if (hub == null) {
            val engine = core ?: throw IllegalStateException("Sign in or connect an MT5 account to set price alerts")
            return if (id == null) engine.createAlert(draft) else engine.updateAlert(id, draft)
        }
        val saved = hub.saveMemberAlert(id, draft.copy(id = id ?: draft.id))
        if (core != null) pull(hub, core)
        return saved
    }

    suspend fun delete(hub: HubClient?, core: CoreClient?, id: String) {
        if (hub == null) { core?.deleteAlert(id); return }
        hub.deleteMemberAlert(id)
        if (core != null) pull(hub, core)
    }

    /**
     * Whether this phone should tell the member of a firing it saw. The hub
     * answers no when its backstop or another device already did. With no hub
     * (not signed in) or no answer (offline), the phone notifies: missing an
     * alert is worse than hearing it twice.
     */
    suspend fun claim(hub: HubClient?, fired: FiredPriceAlert): Boolean {
        if (hub == null) return true
        return try {
            hub.claimMemberAlert(fired.id, AlertClaim(fired.triggerId, fired.version, fired.atMs, fired.price)).notify
        } catch (c: CancellationException) { throw c } catch (_: Throwable) { true }
    }
}

/** A `price_alert` event from the engine, or a `price_alert` push from the hub. */
data class FiredPriceAlert(
    val id: String,
    val version: Long,
    val triggerId: String,
    val symbol: String,
    val title: String,
    val body: String,
    val sound: String,
    val atMs: Long,
    val price: Double?,
) {
    companion object {
        private fun str(o: kotlinx.serialization.json.JsonObject, k: String) =
            (o[k] as? kotlinx.serialization.json.JsonPrimitive)?.takeIf { it.isString }?.content
        private fun num(o: kotlinx.serialization.json.JsonObject, k: String) =
            (o[k] as? kotlinx.serialization.json.JsonPrimitive)?.takeUnless { it.isString }?.content?.toDoubleOrNull()

        /** The engine's event (`type: price_alert`). */
        fun fromEvent(d: kotlinx.serialization.json.JsonObject): FiredPriceAlert? {
            val id = str(d, "id")?.takeIf { it.isNotBlank() } ?: return null
            val trigger = str(d, "trigger_id")?.takeIf { it.isNotBlank() } ?: return null
            val symbol = str(d, "symbol")?.takeIf { it.isNotBlank() } ?: return null
            return FiredPriceAlert(id, num(d, "version")?.toLong() ?: 1, trigger, symbol,
                str(d, "title").orEmpty().ifBlank { "${PriceAlertWords.market(symbol)} price alert" },
                str(d, "body").orEmpty(), str(d, "sound") ?: "default", num(d, "at_ms")?.toLong() ?: 0, num(d, "price"))
        }

        /** The hub's push (`kind: price_alert`, with `alert`): already claimed by the hub. */
        fun fromPush(content: String): FiredPriceAlert? = runCatching {
            val o = kotlinx.serialization.json.Json.parseToJsonElement(content) as? kotlinx.serialization.json.JsonObject ?: return null
            if (str(o, "kind") != "price_alert") return null
            val a = o["alert"] as? kotlinx.serialization.json.JsonObject ?: return null
            val symbol = str(a, "symbol")?.takeIf { it.isNotBlank() } ?: return null
            FiredPriceAlert(str(a, "id") ?: return null, 0, str(a, "trigger_id") ?: return null, symbol,
                str(o, "title").orEmpty().ifBlank { "${PriceAlertWords.market(symbol)} price alert" }, str(o, "body").orEmpty(),
                str(a, "sound") ?: "default", 0, null)
        }.getOrNull()
    }
}
