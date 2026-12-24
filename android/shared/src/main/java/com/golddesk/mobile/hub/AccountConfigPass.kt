package com.golddesk.mobile.hub

import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreError
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject

/** One pass over an account's saved setup: takes in what changed there, then sends what changed here. */
internal object AccountConfigPass {
    /** What the last pass that worked ended with. */
    interface Memory {
        val version: Long
        val settingsHash: String?
        val rules: RuleBase?
        fun settingsDone(version: Long, hash: String)
        fun rulesDone(base: RuleBase)
    }

    sealed interface Result
    data class Done(val config: AccountConfigSnapshot, val pulled: Boolean, val pushed: Boolean, val mergesReplaced: Boolean) : Result
    data class Conflict(val current: AccountConfigSnapshot) : Result

    private val NO_RULES = JsonArray(emptyList())

    private suspend fun ask(engine: CoreClient, op: RuleOp) {
        when (op) {
            // It keeps the age it has on the other side: a new free day would let it be taken off at once.
            is RuleOp.Add -> newer({ engine.adoptRule(op.rule) }) { engine.addRule(op.rule) }
            is RuleOp.TakeOver -> newer({ engine.adoptRuleChange(op.change) }) { op.otherwise?.let { ask(engine, it) } }
            is RuleOp.Change -> engine.changeRule(op.id, op.rule)
            is RuleOp.Remove -> engine.removeRule(op.id)
            is RuleOp.Cancel -> engine.cancelRuleChange(op.id)
        }
    }

    /** [work], or [older] on an engine from before it could take over from another device (404). */
    private suspend fun newer(work: suspend () -> Unit, older: suspend () -> Unit) =
        try { work() } catch (e: CoreError) { if (e.code == 404) older() else throw e }

    suspend fun run(
        engine: CoreClient,
        remote: AccountConfigSnapshot,
        kept: Memory,
        forcePull: Boolean,
        now: Long = System.currentTimeMillis(),
        put: suspend (Long, JsonObject, JsonArray) -> AccountConfigPutResult,
    ): Result {
        val localRaw = engine.rawSettingsJson()
        // A read that fails or comes back in part ends the pass here: an unread book is never an empty one.
        val book = RuleSync.engineBook(engine.rawRulebookJson())
        val saved = if (remote.version <= 0) null else RuleSync.rules(remote.rulebook, "in your saved setup")
        val waiting = remote.settings[RuleSync.PENDING_KEY]
        val plan = RuleSync.plan(book, saved, RuleSync.changes(waiting), kept.rules, now)

        val action = AccountConfigSync.decide(
            localHash = AccountConfigSync.fingerprint(localRaw, NO_RULES),
            lastSyncedHash = kept.settingsHash,
            lastSyncedVersion = kept.version,
            remoteVersion = remote.version,
            remoteHasSettings = (remote.settings - RuleSync.PENDING_KEY).isNotEmpty(),
            forcePull = forcePull,
        )
        val pulled = action == SyncAction.Pull
        var settings = localRaw
        if (pulled) {
            // The engine doesn't know the waiting list, so it is not sent there and stays in the saved setup.
            engine.putRawSettingsJson(AccountConfigSync.mergeRemoteIntoLocal(localRaw, JsonObject(remote.settings - RuleSync.PENDING_KEY)))
            settings = engine.rawSettingsJson()
            kept.settingsDone(remote.version, AccountConfigSync.fingerprint(settings, NO_RULES))
        }
        // One rule the engine would not take stops here too: sent on as it stands, it would be lost from the saved setup.
        for (op in plan.ops) ask(engine, op)
        val held = if (plan.ops.isEmpty()) book else RuleSync.engineBook(engine.rawRulebookJson())
        // Only what the engine really keeps waiting counts as asked: anything else was done at once.
        val asked = plan.asked.filterKeys { id -> held.pending.any { RuleSync.id(it) == id } }
        // While one waits, this phone still holds the old rule. Remembered as anything else, it would look added here and go back to the web.
        val base = RuleBase(plan.rules.filter { RuleSync.id(it) !in asked } + held.rules.filter { RuleSync.id(it) in asked }, asked)

        val here = localRaw["trade_groups"]?.let { AccountConfigSync.canonical(it) } ?: "[]"
        val replaced = pulled && here != "[]" && remote.settings["trade_groups"]?.let { AccountConfigSync.canonical(it) } != here

        if (action != SyncAction.Push && !plan.push) {
            if (!pulled) kept.settingsDone(remote.version, AccountConfigSync.fingerprint(settings, NO_RULES))
            kept.rulesDone(base)
            return Done(remote, pulled, pushed = false, mergesReplaced = replaced)
        }
        val send = LinkedHashMap(if (action == SyncAction.Push) AccountConfigSync.sanitizeForCloud(localRaw) else remote.settings)
        (plan.pending ?: waiting)?.takeIf { waiting != null || plan.pending?.isNotEmpty() == true }?.let { send[RuleSync.PENDING_KEY] = it }
        return when (val res = put(remote.version, JsonObject(send), JsonArray(plan.rules))) {
            is AccountConfigPutResult.Conflict -> Conflict(res.current)
            is AccountConfigPutResult.Saved -> {
                kept.settingsDone(res.config.version, AccountConfigSync.fingerprint(settings, NO_RULES))
                kept.rulesDone(base)
                Done(res.config, pulled, pushed = true, mergesReplaced = replaced)
            }
        }
    }
}
