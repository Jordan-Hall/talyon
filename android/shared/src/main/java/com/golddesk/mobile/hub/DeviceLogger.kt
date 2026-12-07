package com.golddesk.mobile.hub

import android.content.Context
import android.os.Build
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreEvent
import com.golddesk.mobile.data.DailyTargetState
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.ui.Trade
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.File
import java.util.UUID

/**
 * Runs [DeviceLogs] in the engine service: rows from engine events, a look
 * at the account every minute (daily target changes, the hourly snapshot,
 * the stops and targets the journal needs), and the upload once signed in.
 * Off in Settings: nothing is collected or sent, and what waited is deleted.
 */
class DeviceLogger(context: Context) {
    private val app = context.applicationContext
    private val prefs = Prefs(app)
    private val sp = app.getSharedPreferences("gd-device-logs", Context.MODE_PRIVATE)
    val queue = DeviceLogQueue(File(app.filesDir, "device-logs.jsonl"))
    @Volatile private var login = 0L
    @Volatile private var currency = ""
    private var target: DailyTargetState? = null
    private var targetLogin = 0L
    private var lastSnapshotMs = 0L
    private var snapshotLogin = 0L
    private var lastSetup = ""
    private var lastBrokerError: String? = null
    @Volatile private var offUntilMs = 0L
    private val sending = Mutex()

    private companion object { const val MAX_SIGNALS_A_LOOK = 200 }

    private val on: Boolean get() = prefs.deviceLogsEnabled

    private val deviceId: String
        get() = sp.getString("device_id", null) ?: UUID.randomUUID().toString().also { sp.edit().putString("device_id", it).apply() }

    fun onEvent(ev: CoreEvent) {
        if (!on) return
        val acct = if (login > 0) login else prefs.activeAccount?.mtLogin ?: 0L
        runCatching { DeviceLogs.fromEvent(ev, acct, currency, System.currentTimeMillis())?.let(queue::add) }
    }

    /** One row per trade MT5 shows closed, once each. */
    fun onTrades(account: Long, trades: List<Trade>) {
        if (!on || account <= 0) return
        val key = "closed:$account"
        val logged = sp.getString(key, null).orEmpty().split(',').mapNotNull { it.toLongOrNull() }
        val fresh = DeviceLogs.freshCloses(trades, logged.toSet())
        if (fresh.isEmpty()) return
        val now = System.currentTimeMillis()
        val cur = if (account == login) currency else ""
        fresh.forEach { queue.add(DeviceLogs.closedTrade(it, account, cur, now)) }
        sp.edit().putString(key, (logged + fresh.map { it.positionId }).takeLast(1000).joinToString(",")).apply()
    }

    /** Every minute while the engine runs. */
    suspend fun tick(client: CoreClient) {
        val state = runCatching { client.state() }.getOrNull()
        if (state != null && state.login > 0) {
            login = state.login
            currency = state.currency
            runCatching { TradeLevels.record(app, state) }
        }
        if (!on) {
            if (queue.size > 0 || queue.droppedCount > 0) queue.clear()
            return
        }
        val now = System.currentTimeMillis()
        val brokerErr = state?.engine?.brokerError?.takeIf { !state.engine.transportUp && it.isNotBlank() }
        if (brokerErr != null && brokerErr != lastBrokerError) {
            lastBrokerError = brokerErr
            val acct = state.login.takeIf { it > 0 } ?: prefs.activeAccount?.mtLogin ?: 0L
            OtelReporter.emit(
                app,
                name = "mt5.broker.link_down",
                startMs = now,
                endMs = now,
                ok = false,
                errorMessage = brokerErr,
                attributes = mapOf(
                    "mt5.login" to acct.toString(),
                    "mt5.server" to prefs.activeAccount?.mtServer.orEmpty(),
                    "mt5.transport" to state.engine.transport,
                ),
            )
            queue.add(
                DeviceLog(
                    id = UUID.randomUUID().toString(),
                    atMs = now,
                    level = "warning",
                    kind = "transport",
                    message = DeviceLogs.clip("Broker link down (${state.engine.transport}): $brokerErr"),
                    account = acct,
                    currency = state.currency,
                ),
            )
        } else if (state?.engine?.transportUp == true) {
            lastBrokerError = null
        }
        if (state != null && state.login > 0) {
            if (targetLogin == state.login) DeviceLogs.dailyTargetChange(target, state.dailyTarget, state.login, state.currency, now)?.let(queue::add)
            target = state.dailyTarget
            targetLogin = state.login
            if (now - lastSnapshotMs >= DeviceLogs.SNAPSHOT_EVERY_MS || snapshotLogin != state.login) {
                queue.add(DeviceLogs.snapshot(state, now))
                lastSnapshotMs = now
                snapshotLogin = state.login
                lastSetup = ""
            }
            logSetup(client, state.engine.armed, state.login, state.currency, now)
            logSignals(client, state.login, state.currency, now)
        }
        upload()
    }

    /** The setup row: hourly with the snapshot, and at once when a switch changes. */
    private suspend fun logSetup(client: CoreClient, armed: Boolean, account: Long, currency: String, now: Long) {
        val settings = runCatching { client.settings() }.getOrNull() ?: return
        val detail = DeviceLogs.setupDetail(settings, armed)
        val key = detail.toString()
        if (key == lastSetup) return
        lastSetup = key
        queue.add(DeviceLogs.setup(detail, account, currency, now))
    }

    /** One row per signal the engine handled since the last look, oldest first. */
    private suspend fun logSignals(client: CoreClient, account: Long, currency: String, now: Long) {
        val history = runCatching { client.signalHistory() }.getOrNull() ?: return
        val seen = sp.getLong("signal_seen", 0L)
        val fresh = history.filter { it.id > seen }.sortedBy { it.id }.takeLast(MAX_SIGNALS_A_LOOK)
        if (fresh.isEmpty()) return
        fresh.forEach { queue.add(DeviceLogs.signalDecision(it, account, currency, now)) }
        sp.edit().putLong("signal_seen", fresh.maxOf { it.id }).apply()
    }

    /**
     * The waiting rows, in batches, while signed in. A row leaves the queue
     * only once the hub has it. A batch the hub will not take is halved until
     * the one row it refuses is found; that row is counted as dropped and
     * the count is sent. Offline, signed out or a hub without logs: kept for later.
     */
    private suspend fun upload() {
        sending.withLock {
            val hub = HubRuntime.session(app)?.takeIf { it.auth.signedIn } ?: return
            if (System.currentTimeMillis() < offUntilMs) return
            var rows = DeviceLogs.BATCH_ROWS
            repeat(10) {
                val batch = queue.batch(rows)
                if (batch.isEmpty()) return
                try {
                    hub.client.send("/v1/me/device-logs", "POST", DeviceLogs.body(batch, deviceId, Build.MODEL.orEmpty(), BuildConfig.APP_VERSION_NAME))
                    queue.remove(batch.map { it.id }.toSet())
                    rows = DeviceLogs.BATCH_ROWS
                } catch (e: HubError) {
                    when (e.code) {
                        400, 413 -> if (batch.size > 1) rows = (batch.size / 2).coerceAtLeast(1) else queue.reject(batch[0].id)
                        404 -> { offUntilMs = System.currentTimeMillis() + 30 * 60_000L; return }
                        else -> return
                    }
                } catch (e: Exception) {
                    return
                }
            }
        }
    }
}
