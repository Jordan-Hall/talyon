package com.golddesk.mobile.engine

import com.golddesk.mobile.BuildConfig

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.core.app.NotificationCompat
import com.golddesk.mobile.MainActivity
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreEvent
import com.golddesk.mobile.data.safeBackgroundScope
import com.golddesk.mobile.hub.AccountLease
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.JsonPrimitive

/**
 * What a tapped notification opens: the launcher screen of the app it came
 * from. That is MainActivity in the native app and the React Native screen in
 * the React Native app, which share this engine but not their screens.
 */
internal fun appLaunchIntent(context: Context): Intent =
    context.packageManager?.getLaunchIntentForPackage(context.packageName)
        ?: Intent(context, MainActivity::class.java)

/**
 * Turns the phone-hosted engine's event stream into system notifications, so a
 * price alerts, lost leases and broker outages reach you with the screen off. The in-app
 * snackbars only exist while the app is open; the engine does not.
 */
class EngineAlerts(private val context: Context) {
    private val prefs by lazy { com.golddesk.mobile.data.Prefs(context) }
    private val scope = safeBackgroundScope("EngineAlerts")
    private var job: Job? = null
    private var sync: Job? = null
    private var logs: Job? = null
    private var closes: Job? = null
    private var flow: Job? = null
    private var lease: Job? = null
    private var pendingSync: Job? = null
    private var leaseKeeper: com.golddesk.mobile.hub.AccountLeaseKeeper? = null
    private val logger by lazy { com.golddesk.mobile.hub.DeviceLogger(context) }
    private val closeSync = com.golddesk.mobile.hub.CloseSyncTrigger(start = System.currentTimeMillis())
    private var seq = 0
    /** Stop milestones already told, per ticket, kept across restarts so none is told twice. */
    private val stopLog = object : StopMilestones.Log() {
        private val sp = context.getSharedPreferences("stop-milestones", Context.MODE_PRIVATE)
        init {
            for (k in sp.all.keys) k.toLongOrNull()?.let { t -> sp.getString(k, null)?.split(',')?.filter { it.isNotBlank() }?.let { seen[t] = it.toMutableSet() } }
        }
        override fun record(ticket: Long, milestone: String) {
            super.record(ticket, milestone)
            val e = sp.edit().clear()
            seen.forEach { (t, m) -> e.putString(t.toString(), m.joinToString(",")) }
            e.apply()
        }
    }
    private val newsDedup = NewsReleaseDedup(context.getSharedPreferences("news-release-dedup", Context.MODE_PRIVATE))

    /** The account whose engine these alerts follow when several run at once; blank otherwise. Every button carries it. */
    @Volatile private var boundKey: String? = null
    private fun engineKey(): String = boundKey ?: EngineService.phoneEngine.value.key

    /** [ownEngine]: [client] is the engine on this phone, not a desk elsewhere that this phone only watches. */
    fun start(client: CoreClient, ownEngine: Boolean = false) {
        stop(giveUpLease = false)
        boundKey = EngineService.phoneEngine.value.key
        createChannel()
        // One device trades an account at a time: while this phone's engine is
        // armed it holds the hub's lease. The heartbeat talks to the hub only,
        // so a slow broker call in the engine cannot make the lease lapse.
        if (ownEngine) {
            val keeper = com.golddesk.mobile.hub.AccountLeaseKeeper(
                hub = AccountLease.SignedInHub(context, prefs.phoneEngineId),
                engine = object : AccountLease.Engine {
                    override suspend fun armedOn() = kotlinx.coroutines.withTimeoutOrNull(8_000) {
                        runCatching { client.state() }.getOrNull()?.let { AccountLease.armedOn(it.engine.armed, it.login, it.server) }
                    }
                    override suspend fun disarm() { client.disarm() }
                },
                tell = { title, text -> post(title, text, trade = false, key = "account-lease") },
            )
            leaseKeeper = keeper
            lease = scope.launch {
                launch {
                    while (isActive) {
                        AccountLease.nextHeartbeat()
                        runCatching { keeper.renew() }
                    }
                }
                while (isActive) {
                    runCatching { keeper.follow() }
                    delay(AccountLease.FOLLOW_MS)
                }
            }
        }
        // The member's price alerts from the hub, copied to this engine now
        // and every minute, so an alert made on the website or the other app
        // is watched here with the broker's prices.
        sync = scope.launch {
            while (isActive) {
                val hub = com.golddesk.mobile.hub.HubRuntime.session(context)?.takeIf { it.auth.signedIn }?.client
                if (hub != null) runCatching { com.golddesk.mobile.data.PriceAlertSync.pull(hub, client) }
                delay(60_000)
            }
        }
        // Live Bitcoin order flow from the hub for strategies with an order-flow
        // check; without it the engine switches them off and says why.
        flow = scope.launch {
            val feed = com.golddesk.mobile.data.LiveFlowFeed()
            while (isActive) {
                val hub = com.golddesk.mobile.hub.HubRuntime.session(context)?.takeIf { it.auth.signedIn }?.client
                runCatching { feed.tick(hub, client) }
                delay(com.golddesk.mobile.data.LiveFlowFeed.EVERY_MS)
            }
        }
        // The device log: a look at the account every minute, and the upload.
        logs = scope.launch {
            while (isActive) {
                runCatching { logger.tick(client) }
                delay(60_000)
            }
        }
        // MT5 is the source of truth: after any close (MT5, the broker's stop
        // or target, this app), and every half hour, recent deals go to the journal.
        closes = scope.launch {
            while (isActive) {
                delay(5_000)
                val now = System.currentTimeMillis()
                if (closeSync.due(now) && !com.golddesk.mobile.hub.JournalSyncer.busy) {
                    closeSync.ran(now)
                    com.golddesk.mobile.hub.JournalSyncer.recent(context, client, onTrades = logger::onTrades)
                }
            }
        }
        // Pending-signal backstop: reconciles client.signals().pending on
        // start and every 15 s so no waiting signal is ever missed across
        // startup races, SSE reconnects, engine restarts, or remote-desk
        // disconnects, and resolved signals have their notifications cleared.
        pendingSync = scope.launch {
            while (isActive) {
                runCatching { syncPending(client) }
                delay(15_000)
            }
        }
        job = scope.launch {
            var transportUp: Boolean? = null
            var outage: Job? = null
            while (isActive) {
                runCatching {
                    runCatching { syncPending(client) }
                    client.events().collect { ev ->
                        runCatching { logger.onEvent(ev) }
                        if (ev.type == "position_closed") closeSync.closed(System.currentTimeMillis())
                        // A waiting signal is its own kind of notification: it
                        // carries the two buttons that answer it.
                        if (ev.type == "news_released" && prefs.newsReleaseAlertsEnabled &&
                            androidx.core.app.NotificationManagerCompat.from(context).areNotificationsEnabled()) {
                            val d = ev.data
                            val title = d["title"]?.jsonPrimitive?.content.orEmpty()
                            val ccy = d["currency"]?.jsonPrimitive?.content.orEmpty()
                            val actual = d["actual"]?.jsonPrimitive?.content.orEmpty()
                            val forecast = d["forecast"]?.jsonPrimitive?.content
                            val importance = d["importance"]?.jsonPrimitive?.content.orEmpty().lowercase()
                            val accepted = newsImportanceAccepted(prefs.newsReleaseAlertsImportance, importance)
                            if (accepted && title.isNotBlank() && actual.isNotBlank()) {
                                val account = runCatching { client.newsAlertAccountScope() }.getOrNull()
                                if (account != null) {
                                    val releaseId = d["release_id"]?.jsonPrimitive?.content
                                    val legacy = "${java.time.LocalDate.now(java.time.ZoneOffset.UTC)}|$ccy|$title|$actual"
                                    val eventId = newsReleaseIdentity(releaseId, d["scheduled_ts"]?.jsonPrimitive?.takeUnless { it.isString }?.longOrNull, legacy, d.containsKey("release_id") || d.containsKey("scheduled_ts"))
                                    val key = "${BuildConfig.BRAND_ID}|$account|$eventId"
                                    if (eventId != null && newsDedup.claim(key)) newsReleased(
                                        title = if (ccy.isBlank()) title else "$ccy · $title",
                                        body = newsReleaseBody(actual, forecast, d["previous"]?.jsonPrimitive?.takeUnless { it is kotlinx.serialization.json.JsonNull }?.content),
                                    )
                                }
                            }
                        }
                        // A member's price alert fired on the broker's prices.
                        // Ask the hub first: its backstop or another device
                        // may already have told the member of this move.
                        if (ev.type == "price_alert") {
                            com.golddesk.mobile.data.FiredPriceAlert.fromEvent(ev.data)?.let { fired ->
                                launch {
                                    val hub = com.golddesk.mobile.hub.HubRuntime.session(context)?.takeIf { it.auth.signedIn }?.client
                                    if (com.golddesk.mobile.data.PriceAlertSync.claim(hub, fired)) priceAlert(fired)
                                }
                            }
                        }
                        // An alert set on a drawing (line, zone or level) was reached.
                        if (ev.type == "smart_alert") {
                            val d = ev.data
                            val symbol = d["symbol"]?.jsonPrimitive?.content.orEmpty()
                            priceAlert(com.golddesk.mobile.data.FiredPriceAlert(
                                id = d["id"]?.jsonPrimitive?.content.orEmpty(), version = 1, triggerId = "smart:" + d["id"]?.jsonPrimitive?.content.orEmpty(), symbol = symbol,
                                title = com.golddesk.mobile.data.PriceAlertWords.market(symbol) + " alert", body = d["message"]?.jsonPrimitive?.content.orEmpty(),
                                sound = "default", atMs = d["triggered_ms"]?.jsonPrimitive?.longOrNull ?: 0L, price = d["price"]?.jsonPrimitive?.doubleOrNull,
                            ))
                        }
                        // An Alert-mode strategy found its setup on this phone.
                        // Nothing was placed: the notification places it with one tap.
                        if (ev.type == "strategy_alert") {
                            val d = ev.data
                            strategyAlert(
                                id = d["id"]?.jsonPrimitive?.content.orEmpty(),
                                title = d["title"]?.jsonPrimitive?.content.orEmpty(),
                                body = d["body"]?.jsonPrimitive?.content.orEmpty(),
                            )
                        }
                        // Smart Reversal Protection fired on an open trade in profit.
                        if (ev.type == "reversal_guard") {
                            val d = ev.data
                            reversalGuardAlert(
                                ticket = d["ticket"]?.jsonPrimitive?.longOrNull ?: 0L,
                                title = d["title"]?.jsonPrimitive?.content.orEmpty(),
                                body = d["body"]?.jsonPrimitive?.content.orEmpty(),
                                action = d["action"]?.jsonPrimitive?.content.orEmpty(),
                            )
                        }
                        // Every queued signal always gets an actionable OS
                        // notification (deduped by signal ID across service,
                        // app, and pending-sync) so a transient in-app banner
                        // or multi-signal burst never leaves pending trades
                        // sitting in the app with no notification in the shade.
                        if (ev.type == "signal_queued") {
                            val d = ev.data
                            signalWaitingIfNew(
                                id = d["id"]?.jsonPrimitive?.content.orEmpty(),
                                channel = d["channel"]?.jsonPrimitive?.content.orEmpty(),
                                summary = d["summary"]?.jsonPrimitive?.content.orEmpty(),
                                risk = d["risk_cash"]?.jsonPrimitive?.doubleOrNull ?: 0.0,
                                headline = d["title"]?.jsonPrimitive?.content.orEmpty(),
                                opposite = (d["opposite"] as? kotlinx.serialization.json.JsonArray)?.size ?: 0,
                            )
                        }
                        // The offer's trade resolved: take its notification down
                        // so it cannot be placed late.
                        if (ev.type == "signal_withdrawn" || ev.type == "signal_placed" || ev.type == "signal_sent") {
                            cancelSignal(ev.data["id"]?.jsonPrimitive?.content.orEmpty())
                        }
                        // One outage notification; recovery clears it quietly.
                        // The persistent service notification shows the current link.
                        // A dropped broker connection is usually redialled within a
                        // second or two, so the outage is only announced if it lasts.
                        // A trade sound, once the broker has confirmed it: carried by
                        // the notification when there is one, else played here.
                        val sound = com.golddesk.mobile.data.TradeSounds.eventFor(ev.type, ev.data)
                        // Auto stop moves: only the first to break-even and the first into
                        // profit, and with the app open its own banner says it.
                        val alert = if (ev.type == "mutation" && StopMilestones.isAutoStopChange(ev.data)) {
                            val positions = runCatching { client.state().positions }.getOrNull().orEmpty()
                            StopMilestones.decide(ev.data, stopLog) { t -> positions.firstOrNull { it.ticket == t } }
                                ?.takeUnless { AppVisibility.foreground }
                        } else alertFor(ev, transportUp)
                        if (sound != null && alert == null) TradeSoundPlayer.play(context, sound)
                        alert?.let { (title, text) ->
                            if (ev.type == "transport") {
                                outage?.cancel()
                                outage = launch {
                                    delay(OUTAGE_GRACE_MS)
                                    post(title, text, trade = false, key = statusKey(ev))
                                }
                            } else post(title, text, trade = ev.type.startsWith("position_"),
                                key = statusKey(ev), sub = TradeWords.source(ev.data)?.takeUnless { title.contains(it) }, sound = sound,
                                opened = if (ev.type == "position_opened") TradeActionIntent.ticketOf(ev.data)?.let { t -> ev.data["symbol"]?.jsonPrimitive?.content?.takeIf { it.isNotBlank() }?.let { t to it } } else null)
                        }
                        if (ev.type == "transport") transportUp = ev.data["up"]?.jsonPrimitive?.booleanOrNull
                        // Back in reach, by either route: the outage notification goes, quietly, and a
                        // later outage is announced afresh.
                        val backAgain = ev.type == "warning" && ev.data["message"]?.jsonPrimitive?.content.orEmpty().startsWith("Your broker account is connected again")
                        if ((ev.type == "transport" && transportUp == true) || backAgain) {
                            outage?.cancel(); outage = null
                            recent.remove("transport")
                            context.getSystemService(NotificationManager::class.java).cancel(BASE_ID - 100 - ("transport".hashCode() and 0xF))
                        }
                    }
                }
                // stream ended (engine restarting, or it died): back off and re-attach
                delay(5_000)
            }
        }
    }

    /** [giveUpLease] false: the watching restarts on the same engine, which keeps its lease. */
    fun stop(giveUpLease: Boolean = true) {
        job?.cancel(); job = null
        sync?.cancel(); sync = null
        logs?.cancel(); logs = null
        closes?.cancel(); closes = null
        flow?.cancel(); flow = null
        lease?.cancel(); lease = null
        pendingSync?.cancel(); pendingSync = null
        // The engine is stopping: the account is free for another device now, not in three minutes.
        if (giveUpLease) leaseKeeper?.let { keeper -> scope.launch { runCatching { keeper.giveUp() } } }
        leaseKeeper = null
    }

    /**
     * A price alert, on its own channel and in its own block of ids, so it
     * never replaces a signal's notification. Tapping it opens the chart at
     * the alert's market. Called after the hub's claim (or for the hub's own
     * push, which the hub claimed).
     */
    fun priceAlert(fired: com.golddesk.mobile.data.FiredPriceAlert) {
        createChannel()
        if (!androidx.core.app.NotificationManagerCompat.from(context).areNotificationsEnabled()) return
        val id = priceAlertId(fired.triggerId)
        val intent = appLaunchIntent(context)
            .putExtra(EXTRA_ALERT_SYMBOL, fired.symbol)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        val open = PendingIntent.getActivity(context, id, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val n = NotificationCompat.Builder(context, if (fired.sound == "silent") PRICE_ALERT_QUIET_CHANNEL else PRICE_ALERT_CHANNEL)
            .setContentTitle(fired.title)
            .setContentText(fired.body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(fired.body))
            .setSmallIcon(android.R.drawable.ic_popup_reminder)
            .setPriority(if (fired.sound == "silent") NotificationCompat.PRIORITY_LOW else NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_ALARM)
            .setGroup(PRICE_ALERT_CHANNEL)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(id, n) }
    }

    /**
     * A newer build is published, or (with [downloaded]) already fetched and
     * checked; tapping opens the app to install. One notification, updated in place.
     */
    fun notifyUpdate(release: com.golddesk.mobile.data.AppRelease, downloaded: Boolean = false) {
        createChannel()
        val open = PendingIntent.getActivity(context, 1, appLaunchIntent(context), PendingIntent.FLAG_IMMUTABLE)
        val ver = if (release.versionName.isNotBlank()) " (${release.versionName})" else ""
        // Below the published minimum the notification says so and stays until the update is in.
        val required = com.golddesk.mobile.data.Updater.required(release, BuildConfig.APP_VERSION_CODE)
        val text = when {
            required -> com.golddesk.mobile.ui.UPDATE_REQUIRED_WORDS
            downloaded -> "Downloaded and checked. Tap to install; it takes a few seconds."
            else -> "A newer ${BuildConfig.BRAND_NAME} build is ready (${release.size / 1_000_000} MB). Open to install."
        }
        val n = NotificationCompat.Builder(context, TRADE_CHANNEL)
            .setContentTitle(if (downloaded) "Update ready$ver, tap to install" else "Update available$ver")
            .setContentText(text)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setAutoCancel(!required)
            .setOngoing(required)
            .setContentIntent(open)
            .build()
        context.getSystemService(NotificationManager::class.java).notify(BASE_ID - 1, n)
    }

    /** Android wants the user to confirm the install: the tap shows its own question. */
    fun notifyUpdateConfirm(confirm: android.content.Intent) {
        createChannel()
        val open = PendingIntent.getActivity(context, 2, confirm, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val n = NotificationCompat.Builder(context, TRADE_CHANNEL)
            .setContentTitle("Update ready, tap to install")
            .setContentText("Android asks you to confirm this one.")
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(BASE_ID - 1, n) }
    }

    /** The install did not go through; the download is kept, so the tap tries again at once. */
    fun notifyUpdateFailed(why: String) {
        createChannel()
        val open = PendingIntent.getActivity(context, 1, appLaunchIntent(context), PendingIntent.FLAG_IMMUTABLE)
        val n = NotificationCompat.Builder(context, TRADE_CHANNEL)
            .setContentTitle("The update did not install")
            .setContentText(why.ifBlank { "Open the app and choose Install to try again." })
            .setSmallIcon(android.R.drawable.stat_notify_error)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(BASE_ID - 1, n) }
    }

    /** Android's install question was closed without confirming: offer it again, the APK is kept. */
    fun notifyUpdateNotConfirmed() {
        createChannel()
        val open = PendingIntent.getActivity(context, 1, appLaunchIntent(context), PendingIntent.FLAG_IMMUTABLE)
        val n = NotificationCompat.Builder(context, TRADE_CHANNEL)
            .setContentTitle("Update not installed yet")
            .setContentText("Android's question was closed. Open the app and choose Update available to install.")
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(BASE_ID - 1, n) }
    }

    fun cancelUpdate() {
        runCatching { context.getSystemService(NotificationManager::class.java).cancel(BASE_ID - 1) }
    }

    // A fill or a close is news, not an alarm: it gets the trade channel and a
    // gentler presentation. A lost lease or a dead bridge stays an alarm.
    /**
     * A signal waiting for an answer, with the answer on the notification.
     *
     * Two buttons and no app launch. The heads-up priority is deliberate: this
     * is the one notification where a minute's delay changes the price you get.
     */
    /** Create the notification channels up front, so a caller that only ever
     *  posts a signal (the foreground app, not the watch service) still has them. */
    fun ensureChannels() = createChannel()

    /**
     * An Alert-mode strategy's setup: "Place this trade" places it on this
     * phone's engine (the same order Auto would have placed, re-measured from
     * the live price), "Dismiss" lets it go. The answer that follows is the
     * broker's: confirmed, refused with the reason, or not confirmed yet.
     */
    fun strategyAlert(id: String, title: String, body: String) {
        if (id.isBlank()) return
        createChannel()
        val notificationId = SIGNAL_BASE_ID + STRATEGY_ID_OFFSET + (id.hashCode() and 0xffff)
        fun action(act: String) = PendingIntent.getBroadcast(
            context, notificationId + act.hashCode(),
            Intent(context, SignalActionReceiver::class.java).apply {
                action = act
                putExtra(SignalActionReceiver.EXTRA_ID, id)
                putExtra(SignalActionReceiver.EXTRA_NOTIFICATION, notificationId)
                putExtra(SignalActionReceiver.EXTRA_LABEL, title)
                putExtra(SignalActionReceiver.EXTRA_ENGINE_KEY, engineKey())
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val open = PendingIntent.getActivity(context, notificationId, appLaunchIntent(context), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val n = NotificationCompat.Builder(context, SIGNAL_CHANNEL)
            .setContentTitle(title.ifBlank { "Strategy setup" })
            .setContentText(body)
            .setSubText("Alert · nothing placed")
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setSmallIcon(android.R.drawable.stat_sys_upload)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_RECOMMENDATION)
            .setAutoCancel(true)
            .setContentIntent(open)
            .addAction(0, "Place this trade", action(SignalActionReceiver.ACTION_STRATEGY_PLACE))
            .addAction(0, "Dismiss", action(SignalActionReceiver.ACTION_STRATEGY_DISMISS))
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(notificationId, n) }
    }

    /** Smart Reversal Protection notification ("💰 Take profit · XAUUSD buy"). */
    fun reversalGuardAlert(ticket: Long, title: String, body: String, action: String) {
        if (title.isBlank() && body.isBlank()) return
        createChannel()
        val notificationId = SIGNAL_BASE_ID + STRATEGY_ID_OFFSET + 8_000 + ((ticket xor body.hashCode().toLong()).toInt() and 0x3fff)
        val open = PendingIntent.getActivity(context, notificationId, appLaunchIntent(context), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val sub = when (action) {
            "tighten_sl" -> "Smart reversal · stop tightened"
            "take_partial" -> "Smart reversal · partial profit taken"
            "auto_close" -> "Smart reversal · closed at market"
            else -> "Smart reversal · tap to manage"
        }
        val n = NotificationCompat.Builder(context, SIGNAL_CHANNEL)
            .setContentTitle("\uD83D\uDCB0 " + title.ifBlank { "Take profit alert" })
            .setContentText(body)
            .setSubText(sub)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setSmallIcon(android.R.drawable.stat_sys_upload)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_RECOMMENDATION)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(notificationId, n) }
    }

    /**
     * Post a waiting-signal OS notification if and only if [id] has not yet
     * been notified in this process or across restarts (shared ledger across
     * [EngineService], [DeskApp], and [HubRuntime]).
     */
    fun signalWaitingIfNew(id: String, channel: String, summary: String, risk: Double, headline: String = "", opposite: Int = 0) {
        if (id.isBlank()) return
        if (!PendingSignalRegistry.claim(context, id)) return
        signalWaiting(id, channel, summary, risk, headline, opposite)
    }

    /** Fetch the engine's current pending signals and reconcile OS notifications with them. */
    suspend fun syncPending(client: CoreClient) {
        val since = PendingSignalRegistry.mark(context)
        val pending = client.signals().pending
        reconcilePending(pending, since)
    }

    /** Post OS notifications for any un-notified pending signals and cancel resolved ones. */
    fun reconcilePending(pending: List<com.golddesk.mobile.data.CorePending>, fetchedSince: Long = Long.MAX_VALUE) {
        val plan = PendingSignalRegistry.reconcile(context, pending, fetchedSince)
        for (p in plan.toNotify) {
            signalWaiting(
                id = p.id,
                channel = p.channel,
                summary = PendingSignalTracker.summaryFor(p),
                risk = p.plan.riskCash,
                headline = PendingSignalTracker.headlineFor(p),
                opposite = p.opposite.size,
            )
        }
        for (id in plan.toCancel) {
            cancelSignal(id)
        }
    }

    fun signalWaiting(id: String, channel: String, summary: String, risk: Double, headline: String = "", opposite: Int = 0) {
        if (id.isBlank()) return
        createChannel()
        val notificationId = SIGNAL_BASE_ID + (id.hashCode() and 0xffff)
        // What the result notification names if it is not placed: channel · side · market.
        val label = TradeWords.label(channel, headline, summary)
        fun action(act: String) = PendingIntent.getBroadcast(
            context,
            notificationId + act.hashCode(),
            Intent(context, SignalActionReceiver::class.java).apply {
                action = act
                putExtra(SignalActionReceiver.EXTRA_ID, id)
                putExtra(SignalActionReceiver.EXTRA_NOTIFICATION, notificationId)
                putExtra(SignalActionReceiver.EXTRA_LABEL, label)
                putExtra(SignalActionReceiver.EXTRA_ENGINE_KEY, engineKey())
            },
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val openIntent = appLaunchIntent(context)
            .putExtra(EXTRA_SIGNAL, id)
            .putExtra(EXTRA_SCREEN, "signals")
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        val open = PendingIntent.getActivity(context, notificationId, openIntent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val notice = TradeWords.waitingNotification(channel, summary, risk, headline)
        val n = NotificationCompat.Builder(context, SIGNAL_CHANNEL)
            .setContentTitle(notice.title)
            .setContentText(notice.collapsed)
            .apply { notice.channelTag.takeIf { it.isNotBlank() }?.let { setSubText(it) } }
            .setStyle(NotificationCompat.BigTextStyle().bigText(notice.expanded))
            .setSmallIcon(android.R.drawable.stat_sys_upload)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_RECOMMENDATION)
            .setAutoCancel(true)
            .setContentIntent(open)
            // Against an open trade (hedging off), placing it closes that trade first.
            .addAction(0, if (opposite > 0) "Close opposite and place" else "Place trade", action(SignalActionReceiver.ACTION_APPROVE))
            .addAction(0, "Decline", action(SignalActionReceiver.ACTION_REJECT))
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(notificationId, n) }
    }

    /**
     * A signal from the brand's hub, on the same loud Signals channel as a
     * waiting desk signal and worded the same way, but without Place / No
     * thanks: the hub does not place trades, and its event id is not one the
     * engine could approve. An edit of the same message updates it in place.
     */
    fun hubSignal(signal: com.golddesk.mobile.hub.HubSignal) {
        createChannel()
        val (title, text) = com.golddesk.mobile.hub.HubWords.notification(signal)
        val open = PendingIntent.getActivity(context, 0, appLaunchIntent(context), PendingIntent.FLAG_IMMUTABLE)
        val n = NotificationCompat.Builder(context, SIGNAL_CHANNEL)
            .setContentTitle(title)
            .setContentText(text.lineSequence().first())
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setSmallIcon(android.R.drawable.stat_sys_upload)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_RECOMMENDATION)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        val id = SIGNAL_BASE_ID + HUB_ID_OFFSET + ("hub:" + signal.messageKey).hashCode().and(0xffff)
        runCatching { context.getSystemService(NotificationManager::class.java).notify(id, n) }
    }

    /**
     * A live-call reminder ("Gold weekly starts in 15 minutes"), on its own
     * channel and in its own block of ids, so it never replaces a signal's
     * notification. Tapping it opens the call.
     */
    fun liveCall(sessionId: Long, title: String, text: String) {
        createChannel()
        val intent = appLaunchIntent(context)
            .putExtra(EXTRA_LIVE_CALL, sessionId)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        val open = PendingIntent.getActivity(context, liveCallId(sessionId), intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val n = NotificationCompat.Builder(context, LIVE_CHANNEL)
            .setContentTitle(title)
            .setContentText(text)
            .setSmallIcon(android.R.drawable.ic_popup_reminder)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_REMINDER)
            // The stream and the push can both bring this reminder: the second replaces the first, without a second buzz.
            .setOnlyAlertOnce(true)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(liveCallId(sessionId), n) }
    }

    /** Signed out of the hub: take down every live-call reminder still showing. */
    fun cancelLiveCalls() {
        val nm = context.getSystemService(NotificationManager::class.java) ?: return
        runCatching { nm.activeNotifications.filter { isLiveCallId(it.id) }.forEach { nm.cancel(it.tag, it.id) } }
    }

    /** Signed out of the hub: take down every hub signal still showing. */
    fun cancelHubSignals() {
        val nm = context.getSystemService(NotificationManager::class.java) ?: return
        runCatching {
            nm.activeNotifications.filter { isHubSignalId(it.id) }.forEach { nm.cancel(it.tag, it.id) }
        }
    }

    /** What came of tapping one of those buttons. */
    fun signalResult(title: String, text: String) {
        post(title, text, trade = true)
    }

    /**
     * The answer to Place trade, naming the signal it was for. Tapping it
     * opens Signals at that signal and its decision trail; a refusal caused
     * by a setting the owner can change carries a button to that setting.
     */
    fun signalResult(title: String, text: String, signalId: String, fix: TradeWords.Fix?) {
        val open = PendingIntent.getActivity(context, signalId.hashCode(),
            appLaunchIntent(context).putExtra(EXTRA_SIGNAL, signalId), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val b = NotificationCompat.Builder(context, TRADE_CHANNEL)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setSmallIcon(android.R.drawable.stat_sys_upload_done)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setAutoCancel(true)
            .setContentIntent(open)
        if (fix != null) {
            val go = PendingIntent.getActivity(context, signalId.hashCode() + 1,
                appLaunchIntent(context).putExtra(EXTRA_SCREEN, fix.screen), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
            b.addAction(0, fix.label, go)
        }
        context.getSystemService(NotificationManager::class.java).notify(BASE_ID + (seq++ % 50), b.build())
    }

    /**
     * A strategy on the strategy watch widget came near its setup (only with
     * Settings > Widgets > near alerts on). Tapping it opens the strategy. It
     * offers no trade: nothing is placed from here.
     */
    fun strategyNear(title: String, text: String, strategyId: String) {
        val open = PendingIntent.getActivity(context, NEAR_BASE_ID + (strategyId.hashCode() and 0xffff),
            appLaunchIntent(context).putExtra(EXTRA_STRATEGY, strategyId), PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val b = NotificationCompat.Builder(context, TRADE_CHANNEL)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setSmallIcon(android.R.drawable.stat_notify_more)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setAutoCancel(true)
            .setContentIntent(open)
        runCatching {
            context.getSystemService(NotificationManager::class.java).notify(NEAR_BASE_ID + (strategyId.hashCode() and 0xffff), b.build())
        }
    }

    /** A macro release that has just printed. */
    fun newsReleased(title: String, body: String) {
        post(title, body, trade = true)
    }

    /** Take a waiting-signal notification down: its trade has resolved, so the
     *  offer is stale and the Place trade / Decline buttons would place it late. */
    fun cancelSignal(id: String) {
        if (id.isBlank()) return
        PendingSignalRegistry.markResolved(context, id)
        val notificationId = SIGNAL_BASE_ID + (id.hashCode() and 0xffff)
        runCatching { context.getSystemService(NotificationManager::class.java).cancel(notificationId) }
    }

    /**
     * The notification a repeating fact belongs on, or null for an event that
     * deserves its own line. Same key means the same notification, updated in
     * place.
     */
    /** Subject -> (words, when shown), for not repeating the same alert. */
    private val recent = java.util.concurrent.ConcurrentHashMap<String, Pair<String, Long>>()
    @Volatile private var lastAudibleMs = 0L

    private fun statusKey(ev: CoreEvent): String? = when (ev.type) {
        "transport" -> "transport"
        "lease" -> "lease"
        // The desk repeats an undone connection switch to every client that
        // connects for ten minutes; it is one fact, so one notification.
        "warning" -> ev.data["message"]?.jsonPrimitive?.content.orEmpty().let { m ->
            when {
                m.startsWith("Connection change undone") -> "transport_notice"
                // The engine's "out of reach for a minute" is the same outage as the link dropping.
                m.startsWith(OUT_OF_REACH) || m.startsWith(BACK_AGAIN) || m.startsWith("tick stream") -> "transport"
                else -> null
            }
        }
        else -> null
    }

    /** `sub` is the channel's short name, shown beside the app name when the title had no room for it. */
    private fun post(title: String, text: String, trade: Boolean = false, key: String? = null, sub: String? = null, sound: com.golddesk.mobile.data.TradeSoundEvent? = null, opened: Pair<Long, String>? = null) {
        val open = PendingIntent.getActivity(context, 0, appLaunchIntent(context), PendingIntent.FLAG_IMMUTABLE)
        // With the app open the sound plays in the app and the notification
        // stays silent, so it is heard once.
        val inApp = sound != null && AppVisibility.foreground
        // One notification per subject. An alert that is not a fill or a close (a refusal, a
        // warning) replaces the last one with the same title instead of stacking: three refused
        // attempts on gold are one line, not three. The same words again within ten minutes are
        // not shown at all, and alerts arriving together make one sound between them.
        val now = System.currentTimeMillis()
        val subject = key ?: if (!trade) "t:$title" else null
        // The same words under the same key are said once, whether the key is a title or a named status.
        if (subject != null) {
            val last = recent[subject]
            if (last != null && last.first == text && now - last.second < REPEAT_QUIET_MS) return
            recent[subject] = text to now
            if (recent.size > 64) recent.entries.removeAll { now - it.value.second > REPEAT_QUIET_MS }
        }
        val crowded = !trade && now - lastAudibleMs < BURST_QUIET_MS
        if (!trade && !crowded) lastAudibleMs = now
        if (inApp) TradeSoundPlayer.play(context, sound!!)
        val channel = when {
            sound != null -> TradeSoundPlayer.channel(context, sound, prefs)
            trade -> TRADE_CHANNEL
            else -> CHANNEL
        }
        val n: Notification = NotificationCompat.Builder(context, channel)
            .setSilent(inApp || crowded)
            .setContentTitle(title)
            .setContentText(text)
            .apply { if (!sub.isNullOrBlank()) setSubText(sub) }
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setSmallIcon(if (trade) android.R.drawable.stat_sys_upload_done else android.R.drawable.stat_notify_error)
            .setPriority(if (trade) NotificationCompat.PRIORITY_DEFAULT else NotificationCompat.PRIORITY_HIGH)
            .setCategory(if (trade) NotificationCompat.CATEGORY_STATUS else NotificationCompat.CATEGORY_ALARM)
            .setAutoCancel(true)
            // Updating a notification in place should not buzz the phone again.
            .setOnlyAlertOnce(subject != null)
            .setContentIntent(open)
            // Close and Breakeven only open the app's confirmation; nothing is sent from here.
            .apply {
                opened?.let { (ticket, symbol) ->
                    for (action in TradeActionIntent.ACTIONS) {
                        val intent = appLaunchIntent(context)
                            .putExtra(TradeActionIntent.EXTRA_TICKET, ticket)
                            .putExtra(TradeActionIntent.EXTRA_SYMBOL, symbol)
                            .putExtra(TradeActionIntent.EXTRA_ACTION, action)
                            .putExtra(TradeActionIntent.EXTRA_ENGINE_KEY, engineKey())
                            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                        val pending = PendingIntent.getActivity(context, TradeActionIntent.requestCode(ticket, action), intent,
                            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
                        addAction(0, TradeActionIntent.buttonLabel(action), pending)
                    }
                }
            }
            .build()
        val id = when {
            key != null -> BASE_ID - 100 - (key.hashCode() and 0xF)
            subject != null -> BASE_ID - 200 - (subject.hashCode() and 0x3F)
            else -> BASE_ID + (seq++ % 50)
        }
        context.getSystemService(NotificationManager::class.java).notify(id, n)
    }

    private fun createChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = context.getSystemService(NotificationManager::class.java)
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL, "Account alerts", NotificationManager.IMPORTANCE_HIGH).apply {
                    description = "Lost lease, broker unreachable, failed auto-rules"
                },
            )
            nm.createNotificationChannel(
                NotificationChannel(TRADE_CHANNEL, "Trades", NotificationManager.IMPORTANCE_DEFAULT).apply {
                    description = "A position opened or closed, with its profit or loss"
                },
            )
            // Its own channel, and a loud one: this is the notification you act
            // on rather than read, and it is the only one where waiting costs
            // you the entry.
            nm.createNotificationChannel(
                NotificationChannel(SIGNAL_CHANNEL, "Signals", NotificationManager.IMPORTANCE_HIGH).apply {
                    description = "A signal from one of your channels, with place and decline on it"
                },
            )
            nm.createNotificationChannel(
                NotificationChannel(LIVE_CHANNEL, "Live calls", NotificationManager.IMPORTANCE_HIGH).apply {
                    description = "A reminder a day and 15 minutes before a live call, when Alerts is on"
                },
            )
            nm.createNotificationChannel(
                NotificationChannel(EVENT_CHANNEL, "Hubs & events", NotificationManager.IMPORTANCE_HIGH).apply {
                    description = "Your bookings: a place that opened up for you, reminders a day and 15 minutes before, and messages from the organisers"
                },
            )
            // Price alerts have channels of their own: the phone's settings
            // can make them louder or quieter than signals.
            nm.createNotificationChannel(
                NotificationChannel(PRICE_ALERT_CHANNEL, "Price alerts", NotificationManager.IMPORTANCE_HIGH).apply {
                    description = "Your price alerts: a level reached or crossed, a % move, an order-flow event"
                },
            )
            nm.createNotificationChannel(
                NotificationChannel(PRICE_ALERT_QUIET_CHANNEL, "Price alerts (silent)", NotificationManager.IMPORTANCE_LOW).apply {
                    description = "Price alerts set to Silent"
                    setSound(null, null)
                },
            )
        }
    }

    /** The hub's one notice that order-flow alerts paused; they resume by themselves, so it is quiet. */
    fun alertPause(title: String, text: String) {
        createChannel()
        if (!androidx.core.app.NotificationManagerCompat.from(context).areNotificationsEnabled()) return
        val open = PendingIntent.getActivity(context, ALERT_PAUSE_ID, appLaunchIntent(context), PendingIntent.FLAG_IMMUTABLE)
        val n = NotificationCompat.Builder(context, PRICE_ALERT_QUIET_CHANNEL)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setSmallIcon(android.R.drawable.ic_popup_reminder)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setContentIntent(open)
            .setAutoCancel(true)
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(ALERT_PAUSE_ID, n) }
    }

    /**
     * An event notice (a place from the waiting list, a reminder, a message
     * from staff, a cancellation), on its own channel and block of ids. One
     * per event: a newer notice about the same event replaces the older.
     * Tapping it opens the event.
     */
    fun eventNotice(eventId: Long, title: String, text: String) {
        createChannel()
        val intent = appLaunchIntent(context)
            .putExtra(EXTRA_EVENT, eventId)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        val open = PendingIntent.getActivity(context, eventNoticeId(eventId), intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val n = NotificationCompat.Builder(context, EVENT_CHANNEL)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setSmallIcon(android.R.drawable.ic_popup_reminder)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_EVENT)
            // The stream and the push can both bring this notice: the second replaces the first, without a second buzz.
            .setOnlyAlertOnce(true)
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { context.getSystemService(NotificationManager::class.java).notify(eventNoticeId(eventId), n) }
    }

    companion object {
        const val CHANNEL = "engine-alerts"
        const val TRADE_CHANNEL = "trades"
        const val SIGNAL_CHANNEL = "signals"
        const val LIVE_CHANNEL = "live-calls"
        const val PRICE_ALERT_CHANNEL = "price-alerts"
        const val PRICE_ALERT_QUIET_CHANNEL = "price-alerts-silent"
        /** The intent extra that opens the chart at a price alert's market. */
        const val EXTRA_ALERT_SYMBOL = "open_alert_symbol"
        /** A signal result was tapped: open Signals at this signal. */
        const val EXTRA_SIGNAL = "open_signal"
        /** A result's fix button: open this screen ("engine", "settings"). */
        const val EXTRA_SCREEN = "open_screen"
        /** The strategy watch widget: open Strategies at this strategy. */
        const val EXTRA_STRATEGY = "open_strategy"
        private const val STRATEGY_ID_OFFSET = 0x20000
        /** Price alerts: their own 16-bit block of ids, above live calls and signals. */
        private const val PRICE_ALERT_BASE_ID = 400_000
        fun priceAlertId(triggerId: String): Int = PRICE_ALERT_BASE_ID + (triggerId.hashCode() and 0xffff)
        fun isPriceAlertId(id: Int): Boolean = id in PRICE_ALERT_BASE_ID until PRICE_ALERT_BASE_ID + 0x10000
        /** The intent extra that opens a live call's page. */
        const val EXTRA_LIVE_CALL = "open_live_call"
        /** Live-call reminders: one 16-bit block of their own, above every signal id. */
        private const val LIVE_BASE_ID = 300_000

        fun liveCallId(sessionId: Long): Int = LIVE_BASE_ID + (sessionId and 0xffff).toInt()
        fun isLiveCallId(id: Int): Boolean = id in LIVE_BASE_ID until LIVE_BASE_ID + 0x10000
        const val EVENT_CHANNEL = "events"
        /** The one "order-flow alerts paused" notice: a fixed id, so a second replaces the first. */
        private const val ALERT_PAUSE_ID = 299_999
        /** The intent extra that opens an event's page. */
        const val EXTRA_EVENT = "open_event"
        /** Event notices: their own 16-bit block, above the live calls'. */
        private const val EVENT_BASE_ID = 500_000
        /** Strategy watch "near" notices: their own block, one per strategy. */
        private const val NEAR_BASE_ID = 600_000

        fun eventNoticeId(eventId: Long): Int = EVENT_BASE_ID + (eventId and 0xffff).toInt()
        private const val BASE_ID = 100
        private const val SIGNAL_BASE_ID = 20_000
        /** Hub signals sit above the waiting-signal ids, one 16-bit block of their own. */
        private const val HUB_ID_OFFSET = 0x10000

        /** Whether a notification id is a hub signal's ([hubSignal]). */
        fun isHubSignalId(id: Int): Boolean = id in (SIGNAL_BASE_ID + HUB_ID_OFFSET) until (SIGNAL_BASE_ID + 2 * HUB_ID_OFFSET)

        /**
         * Which events deserve a notification. Pure so it is unit-tested:
         * returns (title, text) or null. Recovery clears the outage notification.
         */
        /** How long a broker outage must last before it is worth a notification. */
        const val OUTAGE_GRACE_MS = 20_000L
        /** The same alert in the same words is not shown again inside this. */
        const val REPEAT_QUIET_MS = 10 * 60_000L
        /** Alerts closer together than this share one sound. */
        const val BURST_QUIET_MS = 60_000L
        private val QUIET_DISARMS = setOf("user", "handoff", "shutdown")

        fun alertFor(ev: CoreEvent, wasUp: Boolean?): Pair<String, String>? {
            val d = ev.data
            fun str(k: String) = d[k]?.jsonPrimitive?.content
            return when (ev.type) {
                "alert" -> {
                    val symbol = (d["symbol"] as? JsonPrimitive)?.content?.takeIf { it.isNotBlank() } ?: return null
                    val level = (d["level"] as? JsonPrimitive)?.doubleOrNull?.takeIf { it.isFinite() } ?: return null
                    val price = (d["price"] as? JsonPrimitive)?.doubleOrNull?.takeIf { it.isFinite() } ?: return null
                    val upward = (d["upward"] as? JsonPrimitive)?.booleanOrNull ?: return null
                    val kind = (d["kind"] as? JsonPrimitive)?.content.orEmpty()
                    val relation = when (kind) {
                        "price_above" -> "is at or above"
                        "price_below" -> "is at or below"
                        "price_cross_up" -> "crossed above"
                        "price_cross_down" -> "crossed below"
                        else -> if (upward) "crossed above" else "crossed below"
                    }
                    val category = if (kind.startsWith("price_")) "price" else "chart"
                    "$symbol $category alert" to "Price $relation $level. Now $price."
                }
                "lease" -> {
                    val armed = d["armed"]?.jsonPrimitive?.booleanOrNull ?: return null
                    val reason = str("reason").orEmpty()
                    // The owner's own disarm, a hand-over, and a restart (it keeps
                    // the arm and re-arms on start) are not news.
                    if (!armed && reason !in QUIET_DISARMS) "Account disarmed" to "Breakeven, trailing, take-profit steps and Auto signals are paused (${disarmWhy(reason)}). Stops at the broker still hold. Open Account to arm again." else null
                }
                "transport" -> {
                    val up = d["up"]?.jsonPrimitive?.booleanOrNull ?: return null
                    when {
                        !up -> OUTAGE_TITLE to OUTAGE_WORDS
                        // Recovery is already visible in the persistent connection status.
                        // Clear the outage notification without sounding another alarm.
                        else -> null
                    }
                }
                "position_opened" -> TradeWords.opened(d)
                "position_closed" -> TradeWords.closed(d)
                // With the app open its own banner says it; once is enough.
                "signal_placed" -> {
                    if (AppVisibility.foreground) return null
                    str("channel") ?: return null
                    TradeWords.placed(d)
                }
                // Sent, and the broker has yet to confirm it: "placed" follows.
                "signal_sent" -> {
                    if (AppVisibility.foreground) return null
                    str("channel") ?: return null
                    TradeWords.sent(d)
                }
                "signal_managed" -> {
                    if (AppVisibility.foreground) return null
                    str("channel") ?: return null
                    TradeWords.managed(d)
                }
                // A command in doubt is shown in the app's banner until it
                // settles; pushed as well, a slow broker sent one per retry.
                // "Connected again" clears the outage notification where it is handled; it is not news of its own.
                // Transient tick-stream reconnects and unsupported optional broker symbols (e.g. "unknown symbol USOIL")
                // are never account alarms.
                "warning" -> {
                    val m = str("message").orEmpty()
                    val quiet = m.startsWith("mutation ") ||
                        m.startsWith(BACK_AGAIN) ||
                        m == "tick stream ended; reconnecting" ||
                        m == "tick stream is back" ||
                        // Live prices drop and come back on their own; the app's status shows it.
                        m.startsWith("tick stream unavailable") ||
                        // A strategy that passed on a setup (limit reached, outside hours) is its log, not news.
                        m.contains(" skipped ")
                    if (quiet) null else plainWarning(m)
                }
                "mutation" -> {
                    val auto = d["auto"]?.jsonPrimitive?.booleanOrNull ?: false
                    // Every auto outcome is told: confirmed (with its ticket), refused
                    // (with the reason), or sent and not confirmed yet.
                    // Except one the engine turned down itself before sending.
                    // Only a refusal is news: an opened or closed trade is told by
                    // position_opened / position_closed, without ticket numbers.
                    if (auto && !TradeWords.isQuietAutoRefusal(d)) TradeWords.autoMutation(d).takeIf { it.first.endsWith("not placed") } else null
                }
                else -> null
            }
        }
    }
}

/**
 * A warning from the engine as a notification title and line. An engine
 * from before plain words said "initial snapshot failed: timeout" when the
 * broker was merely slow to answer; that becomes what it means.
 */
internal const val OUTAGE_TITLE = "Broker connection"
/** The one thing said about a broker that is not answering: what is happening, what the app does, what still protects you. */
internal const val OUTAGE_WORDS = "Your broker has not answered for a minute. The app keeps trying on its own. Stops and targets already at the broker still hold."
private const val OUT_OF_REACH = "Could not reach your broker account"
private const val BACK_AGAIN = "Your broker account is connected again"

internal fun plainWarning(message: String): Pair<String, String>? = when {
    message.startsWith("initial snapshot failed") ->
        "Broker connection" to "Still connecting to your broker account. It keeps trying in the background."
    // The engine's own plain words for an account out of reach, and back.
    message.startsWith(OUT_OF_REACH) -> OUTAGE_TITLE to OUTAGE_WORDS
    message.startsWith(BACK_AGAIN) -> OUTAGE_TITLE to "Your broker account is connected again."
    message.startsWith("tick stream unavailable") -> "Live prices" to "Reconnecting to live prices from your broker. Stops and targets at the broker still hold."
    // A strategy switched off for no live order flow, or told it may be switched on again.
    message.contains("reads live order flow") || message.startsWith("Live order flow for Bitcoin is back") -> "Strategies" to message
    // A stop or order the broker turned down protects money: always told.
    Regex("stop|rejected|refused|margin", RegexOption.IGNORE_CASE).containsMatchIn(message) -> "Account warning" to message
    // Anything else is engine detail: kept in the app's log, never pushed.
    else -> null
}

/** Why the account was disarmed, in words, not the engine's code. */
internal fun disarmWhy(reason: String): String = when (reason) {
    "lease_lost", "lease_taken" -> "another device took over this account"
    "daily_loss", "daily_loss_limit" -> "the daily loss limit was reached"
    "hub_down", "hub_unreachable" -> "the hub could not be reached"
    "" -> "no reason given"
    else -> reason.replace('_', ' ')
}
