package com.golddesk.mobile.engine

import com.golddesk.mobile.BuildConfig

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.Updater
import com.golddesk.mobile.data.safeBackgroundScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.util.Locale
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import java.io.File
import java.security.SecureRandom
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

data class PhoneEngine(
    val running: Boolean, val port: Int, val token: String, val error: String? = null,
    /** With several accounts running: the storage key of the account this engine is. Blank for the single engine. */
    val key: String = "",
) {
    val url: String get() = "http://127.0.0.1:$port"
}

/** User-visible native execution, with explicit handling of Android's limits. */
class EngineService : Service() {
    private var wakeLock: PowerManager.WakeLock? = null
    private val alerts by lazy { EngineAlerts(this) }
    private val main = Handler(Looper.getMainLooper())
    private val generation = AtomicInteger(0)
    private var starting = false
    private var stopping = false
    private val serviceScope = safeBackgroundScope("EngineService")
    private var accountJob: Job? = null
    /** Follows the engine's live stream for the home-screen widgets (idle while none is placed). */
    private var widgetJob: Job? = null
    /** The brand hub's signal stream: its own lifecycle, untouched by engine restarts. */
    private var hubJob: Job? = null
    /** Watching a remote engine for fills; with the phone engine, a reason to stay up. */
    private var remoteWatching = false
    private var networkWatch: android.net.ConnectivityManager.NetworkCallback? = null
    override fun onBind(intent: Intent?): IBinder? = null
    /** Battery saver on or off: the notification names it, so redraw when it changes. */
    @Volatile private var lastText = "Connecting to your MT5 account…"
    private val saverReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) { updateNotification(lastText) }
    }
    override fun onCreate() {
        super.onCreate(); createChannel(this)
        ContextCompat.registerReceiver(this, saverReceiver, IntentFilter(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED), ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        try {
            val notification = buildNotification("Connecting to your MT5 account…")
            // On 34+ claim specialUse, which has no six-hour ceiling. dataSync
            // below that, where no such type exists and the ceiling does not
            // apply either.
            val type = if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE
            else ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            if (Build.VERSION.SDK_INT >= 29) startForeground(NOTIFICATION_ID, notification, type)
            else startForeground(NOTIFICATION_ID, notification)
        } catch (error: RuntimeException) {
            // Android brought the service back by itself (no intent) and then would not let it run:
            // that is not the owner's pause, so the watchdog may still try again.
            if (intent == null) notifyResumeRequired(this, "Open ${BuildConfig.BRAND_NAME} to connect your MT5 account")
            else pauseForUser(error.message ?: "Android refused background execution")
            stopSelf(startId)
            return START_NOT_STICKY
        }
        serviceActive = true
        // It is running again: the notice asking to open the app is out of date.
        runCatching { getSystemService(NotificationManager::class.java).cancel(RESUME_ID) }
        if (intent?.action == ACTION_DISARM_ALL) {
            disarmAll()
            stopIfIdle()
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_STOP) {
            recordPause(this, "Stopped by user")
            stopHub()
            stopEngine("Stopped by user")
            stopSelf(startId)
            return START_NOT_STICKY
        }
        if (lifecycle(this).getBoolean(PAUSED, false)) {
            stopEngine(lifecycle(this).getString("reason", "Open the app to resume"))
            stopUnlessSignals(startId)
            return START_NOT_STICKY
        }
        val reconnecting = intent?.action == ACTION_RECONNECT
        val prefs = Prefs(this)
        // Several accounts at once (off by default). Changing between the two ways of running
        // stops, and so disarms, everything first: nothing carries an arm across the change.
        val severalNow = prefs.runSeveralAccounts && prefs.engineMode == "phone" && prefs.isCoreConfigured
        if (severalNow != severalMode) {
            if (severalMode || starting || state.value.running) stopEngine("Changing how accounts run")
            severalMode = severalNow
        }
        // The same across a process death: whichever way accounts ran last is remembered, and the
        // first start the other way asks for every account to be armed again. Nothing is written
        // while the setting has never been on.
        val lifecycleStore = lifecycle(this)
        if (severalNow != lifecycleStore.getBoolean(SEVERAL_MODE, false)) {
            val edit = lifecycleStore.edit().putBoolean(SEVERAL_MODE, severalNow).putBoolean(FRESH_ARM, true)
            for (name in lifecycleStore.all.keys) if (name.startsWith(FRESH_ARM_ONE)) edit.remove(name)
            edit.commit()
        }
        if (severalNow) {
            startHub()
            return runSeveral(prefs, reconnecting)
        }
        val before = "running=${state.value.running} starting=$starting stopping=$stopping port=${state.value.port}"
        if (reconnecting) stopEngine("Changing connection")
        if (reconnecting) runCatching {
            val to = prefs.connection
            val now = System.currentTimeMillis()
            com.golddesk.mobile.hub.OtelReporter.emit(
                this, name = "mt5.engine.reconnect", startMs = now, endMs = now,
                attributes = mapOf(
                    "mt5.login" to to.mtLogin.toString(), "mt5.server" to to.mtServer, "mt5.mode" to to.mode.name,
                    "engine.before" to before,
                    "engine.after_stop" to "running=${state.value.running} starting=$starting stopping=$stopping",
                    "engine.mode" to prefs.engineMode, "engine.configured" to prefs.isCoreConfigured.toString(),
                ),
            )
        }
        // Signed in to the brand's hub: keep its signal stream open whatever
        // the engine does. With no hub address set this does nothing.
        val hubStreaming = startHub()
        // No MT5 account yet on the phone engine: nothing to host, and no
        // reason to pause and nag a new user. Only the hub stream, if any.
        if (prefs.engineMode != "phone" || !prefs.isCoreConfigured) {
            if (prefs.engineMode != "phone" && prefs.notifyTrades && prefs.coreUrl.isNotBlank()) {
                updateNotification("Watching your desk for trade events")
                val client = CoreClient(prefs.coreUrl, prefs.coreToken, prefs.connection)
                alerts.start(client)
                watchAccount(client, prefs.connection)
                remoteWatching = true
                return START_NOT_STICKY
            }
            if (hubStreaming) {
                updateNotification("Watching ${BuildConfig.BRAND_NAME} signals")
                return whenEnded()
            }
            stopSelf(startId)
            return START_NOT_STICKY
        }
        if (starting || state.value.running) return whenEnded()
        starting = true; stopping = false
        val currentGeneration = generation.incrementAndGet()
        val token = state.value.token.ifBlank { newToken() }
        val connSnapshot = prefs.connection
        val freshArm = reconnecting || lifecycle(this).getBoolean(FRESH_ARM, true)
        val configStartMs = System.currentTimeMillis()
        val config = runCatching {
            com.golddesk.mobile.data.ConnectionConfig.host(
                connSnapshot, filesDir, prefs.phoneEngineId, token, BuildConfig.SUPPORTS_TERMINAL_BRIDGE,
                // Set when the owner stops the engine or Android pauses it, cleared once it
                // is running: an update or a crash in between does not ask to arm again.
                // Changing account or connection always asks: an account left armed long ago
                // must not arm itself when it is chosen again.
                requireFreshArm = freshArm,
            ).toString()
        }.getOrElse { err ->
            com.golddesk.mobile.hub.OtelReporter.emit(
                this,
                name = "mt5.engine.config",
                startMs = configStartMs,
                ok = false,
                errorMessage = err.message ?: "Incomplete connection settings",
                attributes = mapOf(
                    "mt5.login" to connSnapshot.mtLogin.toString(),
                    "mt5.server" to connSnapshot.mtServer,
                    "mt5.mode" to connSnapshot.connectionMode?.name.orEmpty(),
                    "error.class" to err.javaClass.simpleName,
                ),
            )
            pauseForUser(err.message ?: "Incomplete connection settings")
            stopUnlessSignals(startId)
            return START_NOT_STICKY
        }
        val nativeStartMs = System.currentTimeMillis()
        nativeExecutor.execute {
            if (generation.get() != currentGeneration || lifecycle(this).getBoolean(PAUSED, false)) return@execute
            val result = runCatching {
                check(EngineNative.available()) { "libtalyon_core.so is not bundled for this device" }
                EngineNative.start(config).also { check(it in 1..65535) { "Native host returned an invalid port" } }
            }
            val nativeEndMs = System.currentTimeMillis()
            result.onSuccess { port ->
                com.golddesk.mobile.hub.OtelReporter.emit(
                    this,
                    name = "mt5.engine.start",
                    startMs = nativeStartMs,
                    endMs = nativeEndMs,
                    ok = true,
                    attributes = mapOf(
                        "mt5.login" to connSnapshot.mtLogin.toString(),
                        "mt5.server" to connSnapshot.mtServer,
                        "mt5.mode" to connSnapshot.connectionMode?.name.orEmpty(),
                        "engine.port" to port.toString(),
                    ),
                )
            }.onFailure { error ->
                com.golddesk.mobile.hub.OtelReporter.emit(
                    this,
                    name = "mt5.engine.start",
                    startMs = nativeStartMs,
                    endMs = nativeEndMs,
                    ok = false,
                    errorMessage = error.message ?: "Native startup failed",
                    attributes = mapOf(
                        "mt5.login" to connSnapshot.mtLogin.toString(),
                        "mt5.server" to connSnapshot.mtServer,
                        "mt5.mode" to connSnapshot.connectionMode?.name.orEmpty(),
                        "error.class" to error.javaClass.simpleName,
                    ),
                )
            }
            main.post {
                if (generation.get() != currentGeneration || stopping || lifecycle(this).getBoolean(PAUSED, false)) return@post
                starting = false
                result.onSuccess { port ->
                    lifecycle(this).edit().putBoolean(FRESH_ARM, false).apply()
                    acquireWakeLock()
                    state.value = PhoneEngine(true, port, token)
                    updateNotification(if (freshArm) "Connected to your MT5 account. Check it, then arm it in the app"
                        else "Connected to your MT5 account again")
                    val client = CoreClient("http://127.0.0.1:$port", token, prefs.connection)
                    alerts.start(client, ownEngine = true)
                    watchAccount(client, connSnapshot)
                    watchNetwork(client)
                    // Signed out while the engine was down: the channels the hub
                    // put on it, and their waiting signals, go now.
                    com.golddesk.mobile.hub.HubRuntime.session(this)?.takeIf { !it.auth.signedIn }?.let { hub ->
                        serviceScope.launch { runCatching { hub.dropHubChannels(entitled = null, alerts = alerts) } }
                    }
                }.onFailure { error ->
                    Log.e(TAG, "Native startup failed", error)
                    pauseForUser(error.message ?: "Could not connect to your MT5 account")
                    stopUnlessSignals(startId)
                }
            }
        }
        return whenEnded()
    }
    /** What Android does if it ends the process while trading or signals run: bring the service back, where it may. */
    private fun whenEnded(): Int =
        if (ServiceStartPolicy.restartAtOnce(Build.VERSION.SDK_INT, runsUnrestricted(this))) START_STICKY else START_NOT_STICKY
    override fun onTimeout(startId: Int, fgsType: Int) {
        pauseForUser("Android background time limit reached. Phone trading is paused. Open the app to resume and re-arm; broker-held stops remain in force.")
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf(startId)
    }
    override fun onDestroy() {
        stopHub()
        stopEngine(state.value.error)
        serviceActive = false
        runCatching { unregisterReceiver(saverReceiver) }
        super.onDestroy()
    }
    private fun pauseForUser(reason: String) {
        recordPause(this, reason)
        stopEngine(reason)
        notifyResumeRequired(this, reason)
    }
    private fun stopEngine(reason: String? = null) {
        generation.incrementAndGet(); starting = false
        if (stopping) return
        stopping = true
        // Atomic native admission gate; it performs no database/network IO.
        runCatching { if (EngineNative.available()) EngineNative.pauseEntries() }
        accountJob?.cancel(); accountJob = null; liveLine = null
        if (widgetJob != null) com.golddesk.mobile.widget.WidgetLive.stopped(this)
        widgetJob?.cancel(); widgetJob = null
        unwatchNetwork()
        remoteWatching = false
        runCatching { DeskBubble.hide(this) }
        alerts.stop()
        clearSeveral()
        state.value = state.value.copy(running = false, port = 0, error = reason, key = "")
        main.removeCallbacks(renewWakeLock)
        wakeLock?.let { if (it.isHeld) it.release() }; wakeLock = null
        nativeExecutor.execute { runCatching { if (EngineNative.available()) EngineNative.stop() }.onFailure { Log.e(TAG, "Native shutdown failed", it) } }
    }
    /** Open the hub stream if signed in and not already open. True while it runs. */
    private fun startHub(): Boolean {
        val hub = com.golddesk.mobile.hub.HubRuntime.session(this)
        if (hub == null || !hub.auth.signedIn) { stopHub(); return false }
        if (hubJob?.isActive != true) {
            hubJob = hub.startStream(serviceScope, alerts).also { job ->
                // Signed out, or the session ended: stop too, unless something else keeps the service.
                job.invokeOnCompletion { main.post { if (hubJob === job) { hubJob = null; stopIfIdle() } } }
            }
        }
        return true
    }
    /**
     * Trading has paused; signals have not. The hub stream lived and died with
     * this service, so a failed MT5 connection or a pause left signals to the
     * next push's catch-up: 29 minutes typical on 29 Sep.
     */
    private fun stopUnlessSignals(startId: Int) {
        if (startHub()) updateNotification("Trading paused. ${BuildConfig.BRAND_NAME} signals still arrive.")
        else stopSelf(startId)
    }
    private fun stopIfIdle() {
        if (hubJob == null && !remoteWatching && !starting && !state.value.running && hosted.isEmpty() && launching.isEmpty()) stopSelf()
    }
    private fun stopHub() { hubJob?.cancel(); hubJob = null }
    private val renewWakeLock = Runnable { if (wakeLock != null) acquireWakeLock() }
    /**
     * Held while an engine runs. The six-hour limit is a backstop, so it is renewed every hour:
     * taken once, it ran out and the phone slept through signals from then on.
     */
    private fun acquireWakeLock() {
        val lock = wakeLock ?: (getSystemService(Context.POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "golddesk:engine").apply { setReferenceCounted(false) }.also { wakeLock = it }
        lock.acquire(TimeUnit.HOURS.toMillis(6))
        main.removeCallbacks(renewWakeLock)
        main.postDelayed(renewWakeLock, TimeUnit.HOURS.toMillis(1))
    }
    private fun buildNotification(text: String): Notification {
        lastText = text
        val open = PendingIntent.getActivity(this, 0, appLaunchIntent(this), PendingIntent.FLAG_IMMUTABLE)
        val stop = PendingIntent.getService(this, 1, Intent(this, EngineService::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE)
        // The notification is permanent anyway, so it may as well be the
        // glance: equity and open P&L on the lock screen, without unlocking
        // the phone or opening anything.
        // Several accounts: a line for each, armed ones first, and one action that disarms them all.
        val accounts = if (severalMode) several.value else emptyList()
        if (accounts.isNotEmpty()) {
            val lines = SeveralAccounts.notificationLines(accounts)
            val builder = NotificationCompat.Builder(this, CHANNEL)
                .setContentTitle(SeveralAccounts.notificationTitle(accounts))
                .setContentText(BatterySaver.notificationBody(lines.first(), BatterySaver.isOn(this)))
                .setStyle(NotificationCompat.InboxStyle().also { style -> lines.forEach { style.addLine(it) } })
                .setSmallIcon(android.R.drawable.stat_notify_sync)
                .setOngoing(true)
                .setOnlyAlertOnce(true)
                .setContentIntent(open)
            if (SeveralAccounts.armed(accounts).isNotEmpty()) {
                val disarm = PendingIntent.getService(this, 2, Intent(this, EngineService::class.java).setAction(ACTION_DISARM_ALL), PendingIntent.FLAG_IMMUTABLE)
                builder.addAction(0, "Disarm all", disarm)
            }
            return builder.addAction(0, "Stop", stop).build()
        }
        val live = liveLine
        val title = if (live == null) "${BuildConfig.BRAND_NAME}" else live.title
        val body = BatterySaver.notificationBody(live?.body ?: text, BatterySaver.isOn(this))
        return NotificationCompat.Builder(this, CHANNEL)
            .setContentTitle(title)
            .setContentText(body)
            .setSmallIcon(android.R.drawable.stat_notify_sync)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setContentIntent(open)
            .addAction(0, "Stop", stop)
            .build()
    }

    /** The numbers behind the ongoing notification, or null before the first read. */
    data class LiveLine(val title: String, val body: String)

    @Volatile private var liveLine: LiveLine? = null

    /**
     * Keep the ongoing notification showing the account, quietly. Polls the
     * engine on loopback -- no network, no wake-up of its own -- and only
     * redraws when the text actually changes, so it costs nothing to leave on.
     */
    /**
     * Wi-Fi to mobile data, a new cell: the broker connection on the old
     * network is dead but looks alive until it times out. The MT5 app
     * reconnects the moment the network changes; so does this engine.
     */
    private fun watchNetwork(client: CoreClient) {
        unwatchNetwork()
        val manager = getSystemService(android.net.ConnectivityManager::class.java) ?: return
        val callback = object : android.net.ConnectivityManager.NetworkCallback() {
            private var current: android.net.Network? = null
            override fun onAvailable(network: android.net.Network) {
                val previous = current
                current = network
                // The first call names the network already in use.
                if (previous != null && previous != network) serviceScope.launch { runCatching { client.networkChanged() } }
                if (previous != null) com.golddesk.mobile.hub.HubRuntime.active()?.wakeStream(true)
            }
        }
        runCatching { manager.registerDefaultNetworkCallback(callback) }.onSuccess { networkWatch = callback }
    }
    private fun unwatchNetwork() {
        val callback = networkWatch ?: return
        networkWatch = null
        runCatching { getSystemService(android.net.ConnectivityManager::class.java)?.unregisterNetworkCallback(callback) }
    }
    /**
     * What the phone's network looks like, for a connection report: Wi-Fi,
     * mobile data, a VPN on top, and whether Android thinks it reaches the internet.
     */
    private fun networkWords(): String = runCatching {
        val manager = getSystemService(android.net.ConnectivityManager::class.java) ?: return "unknown"
        val caps = manager.getNetworkCapabilities(manager.activeNetwork ?: return "none") ?: return "none"
        val kinds = buildList {
            if (caps.hasTransport(android.net.NetworkCapabilities.TRANSPORT_WIFI)) add("wifi")
            if (caps.hasTransport(android.net.NetworkCapabilities.TRANSPORT_CELLULAR)) add("mobile")
            if (caps.hasTransport(android.net.NetworkCapabilities.TRANSPORT_VPN)) add("vpn")
            if (caps.hasTransport(android.net.NetworkCapabilities.TRANSPORT_ETHERNET)) add("ethernet")
        }.joinToString("+").ifEmpty { "other" }
        val validated = if (caps.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_VALIDATED)) "validated" else "not validated"
        val dns = if (Build.VERSION.SDK_INT < 28) "" else
            manager.getLinkProperties(manager.activeNetwork)?.let { if (it.isPrivateDnsActive) "private dns ${it.privateDnsServerName.orEmpty()}" else "" }.orEmpty()
        listOf(kinds, validated, dns).filter { it.isNotBlank() }.joinToString(", ")
    }.getOrDefault("unknown")

    private fun watchAccount(client: CoreClient, expected: com.golddesk.mobile.data.TradingAccount) {
        accountJob?.cancel()
        // Real-time widgets: every snapshot and tick goes through the widgets' throttle.
        widgetJob?.cancel()
        widgetJob = serviceScope.launch { com.golddesk.mobile.widget.WidgetLive.follow(this@EngineService, client) }
        accountJob = serviceScope.launch {
            // The owner's own Telegram runs inside this engine and goes down with it.
            if (Prefs(this@EngineService).engineMode == "phone") launch { TelegramResume.keep(this@EngineService, client, expected.storageKey) }
            var last: String? = null
            var lastLink: String? = null
            while (isActive) {
                runCatching {
                    val st = client.state()
                    // One report each time the broker link, its error or the account on it changes.
                    val wrong = expected.mtLogin > 0 && st.login > 0 && st.login != expected.mtLogin
                    val link = EngineLinkReport.key(st.engine.transportUp, st.engine.brokerError, st.login, wrong)
                    if (link != lastLink) {
                        lastLink = link
                        val now = System.currentTimeMillis()
                        com.golddesk.mobile.hub.OtelReporter.emit(
                            this@EngineService, name = EngineLinkReport.name(st.engine.transportUp, wrong), startMs = now, endMs = now,
                            ok = st.engine.transportUp && !wrong,
                            errorMessage = if (wrong) "engine is on ${st.login}, the app expects ${expected.mtLogin}" else st.engine.brokerError,
                            attributes = mapOf(
                                "mt5.login" to expected.mtLogin.toString(), "mt5.server" to expected.mtServer, "mt5.mode" to expected.mode.name,
                                "engine.login" to st.login.toString(), "engine.server" to st.server, "engine.transport" to st.engine.transport,
                                "engine.transport_up" to st.engine.transportUp.toString(), "engine.armed" to st.engine.armed.toString(),
                                "engine.address_count" to expected.nativeAddress.split(',').count { it.isNotBlank() }.toString(),
                                "net" to networkWords(),
                            ),
                        )
                    }
                    // Also the widgets' heartbeat: the snapshot's age stays honest when nothing ticks.
                    com.golddesk.mobile.widget.WidgetLive.push(this@EngineService, st, connected = true)
                    // Candles and the strategy watch for the widgets: launched, never awaited here.
                    com.golddesk.mobile.widget.WidgetData.refreshExtras(this@EngineService, client)
                    // Per-account 2-way cloud sync (strictly matched to this login+server, rate-limited).
                    com.golddesk.mobile.hub.AccountConfigSyncer.tick(this@EngineService, client, st.login)
                    val open = st.positions.sumOf { it.profit }
                    val armed = if (st.engine.armed) "armed" else "not armed"
                    // Keep the ongoing notification title short enough that Android never
                    // truncates the equity figure on lock screens ("$3.85 $0.00...").
                    val line = if (st.positions.isEmpty()) {
                        LiveLine(
                            title = "${com.golddesk.mobile.data.Money.format(st.equity, st.currency)} · $armed",
                            body = "0 positions · Balance ${com.golddesk.mobile.data.Money.format(st.balance, st.currency)}",
                        )
                    } else {
                        LiveLine(
                            title = "${com.golddesk.mobile.data.Money.format(st.equity, st.currency)} (${com.golddesk.mobile.data.Money.format(open, st.currency, signed = true)})",
                            body = "${st.positions.size} position${if (st.positions.size == 1) "" else "s"} · $armed",
                        )
                    }
                    if (line.title + line.body != last) {
                        last = line.title + line.body
                        liveLine = line
                        updateNotification(line.body)
                        // Same numbers, floated over whatever app is in front.
                        if (Prefs(this@EngineService).deskBubble && DeskBubble.supported()) {
                            DeskBubble.show(this@EngineService, line.title, line.body)
                        }
                    }
                }
                delay(10_000)
            }
        }
    }

    // ---- several accounts at once (Prefs.runSeveralAccounts, off by default; rules in SeveralAccounts) ----
    // One engine per account in the native host, keyed by the account's storage key. The shared
    // phone-engine state is always the engine of the account on screen, so everything that
    // follows "the phone's engine" (trade alerts, hub signals, widgets, reports) follows the
    // account on screen. Every method here runs on the main thread; none is reached with the
    // setting off.

    private class Launch(val identity: Int, val view: SeveralAccounts.Running)
    private class Hosted(val account: com.golddesk.mobile.data.TradingAccount, val port: Int, val token: String, val identity: Int, val client: CoreClient, var view: SeveralAccounts.Running) {
        var watch: Job? = null
        var lease: Job? = null
        /** Channel messages for this engine, in the order they came. One engine that is slow never holds up another. */
        val inbox = kotlinx.coroutines.channels.Channel<BackgroundMessage>(kotlinx.coroutines.channels.Channel.UNLIMITED)
        var keeper: com.golddesk.mobile.hub.AccountLeaseKeeper? = null
    }
    @Volatile private var severalMode = false
    private val hosted = LinkedHashMap<String, Hosted>()
    /** Engines being started. Read on the native lifecycle thread too. */
    private val launching = java.util.concurrent.ConcurrentHashMap<String, Launch>()
    private val failed = LinkedHashMap<String, SeveralAccounts.Running>()
    /** The engine the screen's watchers are on now, and the one they should be on. */
    private var screenKey: String? = null
    private var wantedScreen: String? = null

    /** Bring the running engines in line with the saved accounts: stop what should not run, start what should, touch nothing else. */
    private fun runSeveral(prefs: Prefs, reconnecting: Boolean): Int {
        stopping = false
        val onScreen = prefs.connection
        val screen = onScreen.storageKey
        val plan = SeveralAccounts.plan(true, prefs.accounts, onScreen, prefs.keepRunningIds)
        val wanted = plan.run.associateBy { it.storageKey }
        for (key in (hosted.keys + launching.keys).toSet()) {
            val want = wanted[key]
            val identity = hosted[key]?.identity ?: launching[key]?.identity
            // No longer wanted, logged in with other details, or "log in again" on the account on screen.
            if (want == null || identity != SeveralAccounts.identity(want) || (reconnecting && key == screen)) stopOne(key)
            else hosted[key]?.let { it.view = it.view.copy(name = want.name, accountId = want.id) }
        }
        failed.keys.retainAll(wanted.keys)
        // An account that is not meant to run, or is being logged in to again, asks to be armed
        // again when it next starts, also when this process never hosted it (it died armed and
        // came back with other accounts chosen).
        val store = lifecycle(this)
        val stale = SeveralAccounts.mustArmAgain(store.all.keys, FRESH_ARM_ONE, wanted.keys, if (reconnecting) screen else null)
        if (stale.isNotEmpty()) store.edit().also { e -> stale.forEach { e.remove(it) } }.commit()
        if (reconnecting) failed.remove(screen)
        wantedScreen = screen
        for (account in plan.run) {
            val key = account.storageKey
            if (key !in hosted && !launching.containsKey(key) && key !in failed) startOne(account, prefs)
        }
        bindScreen()
        publishSeveral()
        return whenEnded()
    }

    private fun startOne(account: com.golddesk.mobile.data.TradingAccount, prefs: Prefs) {
        val key = account.storageKey
        val store = lifecycle(this)
        // Per account: true until that account's engine has run, and again after it is stopped or
        // the phone pauses. False only when the engine is coming back by itself (an update, a crash).
        val fresh = store.getBoolean(FRESH_ARM_ONE + key, true)
        val token = newToken()
        val config = runCatching {
            com.golddesk.mobile.data.ConnectionConfig.host(account, filesDir, prefs.phoneEngineId, token, BuildConfig.SUPPORTS_TERMINAL_BRIDGE, requireFreshArm = fresh).toString()
        }.getOrElse { err -> failOne(account, err.message ?: "Incomplete connection settings"); return }
        val launch = Launch(SeveralAccounts.identity(account), SeveralAccounts.Running(key, account.id, account.name, account.mtLogin))
        launching[key] = launch
        val started = generation.get()
        val startMs = System.currentTimeMillis()
        nativeExecutor.execute {
            if (launching[key] !== launch || generation.get() != started || store.getBoolean(PAUSED, false)) return@execute
            val result = runCatching {
                check(EngineNative.available()) { "libtalyon_core.so is not bundled for this device" }
                EngineNative.startAccount(key, config).also { check(it in 1..65535) { "Native host returned an invalid port" } }
            }
            com.golddesk.mobile.hub.OtelReporter.emit(
                this, name = "mt5.engine.start", startMs = startMs, endMs = System.currentTimeMillis(), ok = result.isSuccess,
                errorMessage = result.exceptionOrNull()?.let { it.message ?: "Native startup failed" },
                attributes = mapOf(
                    "mt5.login" to account.mtLogin.toString(), "mt5.server" to account.mtServer, "mt5.mode" to account.mode.name,
                    "engine.port" to (result.getOrNull() ?: 0).toString(), "engine.several" to "true", "engine.fresh_arm" to fresh.toString(),
                ),
            )
            main.post {
                // Stopped while it was starting: that stop is queued behind this start on the same
                // thread, so the engine that just came up is on its way down.
                if (launching[key] !== launch) return@post
                launching.remove(key)
                if (generation.get() != started || stopping || store.getBoolean(PAUSED, false)) return@post
                result.onSuccess { port ->
                    store.edit().putBoolean(FRESH_ARM_ONE + key, false).apply()
                    acquireWakeLock()
                    val client = CoreClient("http://127.0.0.1:$port", token, account)
                    val h = Hosted(account, port, token, launch.identity, client, launch.view)
                    hosted[key] = h
                    watchOne(key, h)
                    if (key == wantedScreen) bindScreen() else keepLease(h)
                    publishSeveral()
                }.onFailure { error ->
                    Log.e(TAG, "Native startup of one account failed", error)
                    failOne(account, error.message ?: "Could not connect to your MT5 account")
                }
            }
        }
    }

    /** One account could not start. The others are not touched; this one says why until it is logged in to again. */
    private fun failOne(account: com.golddesk.mobile.data.TradingAccount, message: String) {
        val key = account.storageKey
        lifecycle(this).edit().remove(FRESH_ARM_ONE + key).apply()
        failed[key] = SeveralAccounts.Running(key, account.id, account.name, account.mtLogin, error = message)
        if (key == wantedScreen) state.value = PhoneEngine(false, 0, "", error = message, key = key)
        notifyResumeRequired(this, "${account.name}: $message")
        publishSeveral()
    }

    /** Stops one account's engine, which disarms it. No other engine is touched. */
    private fun stopOne(key: String) {
        launching.remove(key)
        failed.remove(key)
        val h = hosted.remove(key)
        inboxes.remove(key)
        if (screenKey == key) unbindScreen(giveUpLease = true)
        if (h != null) {
            h.watch?.cancel(); h.lease?.cancel()
            // Stopped means disarmed: the account is free for another device now.
            h.keeper?.let { keeper -> serviceScope.launch { runCatching { keeper.giveUp() } } }
        }
        lifecycle(this).edit().remove(FRESH_ARM_ONE + key).apply()
        // That engine's own admission gate first; it does no database or network work.
        runCatching { if (EngineNative.available()) EngineNative.pauseAccount(key) }
        nativeExecutor.execute { runCatching { if (EngineNative.available()) EngineNative.stopAccount(key) }.onFailure { Log.e(TAG, "Native shutdown of one account failed", it) } }
    }

    /** Everything stopped at once (the owner's Stop, an Android pause, the service ending): the native stop that follows stops every engine. */
    private fun clearSeveral() {
        for (h in hosted.values) {
            h.watch?.cancel(); h.lease?.cancel()
            h.keeper?.let { keeper -> serviceScope.launch { runCatching { keeper.giveUp() } } }
        }
        inboxes.clear()
        hosted.clear(); launching.clear(); failed.clear()
        screenKey = null; wantedScreen = null
        if (several.value.isNotEmpty()) several.value = emptyList()
    }

    /** Takes the screen's watchers off the engine they are on. That engine keeps running. */
    private fun unbindScreen(giveUpLease: Boolean) {
        accountJob?.cancel(); accountJob = null; liveLine = null
        if (widgetJob != null) com.golddesk.mobile.widget.WidgetLive.stopped(this)
        widgetJob?.cancel(); widgetJob = null
        unwatchNetwork()
        runCatching { DeskBubble.hide(this) }
        alerts.stop(giveUpLease)
        screenKey = null
    }

    /** Points the shared phone-engine state, and with it every screen and the trade alerts, at the engine of the account on screen. */
    private fun bindScreen() {
        val key = wantedScreen ?: return
        val h = hosted[key]
        if (h != null && screenKey == key && state.value.port == h.port) return
        val previous = screenKey
        if (previous != null) {
            // The account being left keeps its engine and its arm. Its hub lease is not given
            // up: its own keeper carries it on from here.
            unbindScreen(giveUpLease = false)
            hosted[previous]?.let { keepLease(it) }
        }
        if (h == null) {
            // Not running yet: no engine on screen until it is, never the one being left.
            state.value = PhoneEngine(false, 0, "", error = failed[key]?.error, key = key)
            return
        }
        // The screen's own lease keeper (in the alerts) holds this account's lease from here.
        h.lease?.cancel(); h.lease = null; h.keeper = null
        screenKey = key
        state.value = PhoneEngine(true, h.port, h.token, key = key)
        alerts.start(h.client, ownEngine = true)
        watchAccount(h.client, h.account)
        watchNetworkSeveral()
    }

    /** The hub's one-device lease for an armed account that is not on screen: taken, renewed and given up exactly as for the one on screen. */
    private fun keepLease(h: Hosted) {
        if (h.lease?.isActive == true) return
        val keeper = com.golddesk.mobile.hub.AccountLeaseKeeper(
            hub = com.golddesk.mobile.hub.AccountLease.SignedInHub(this, Prefs(this).phoneEngineId),
            engine = object : com.golddesk.mobile.hub.AccountLease.Engine {
                override suspend fun armedOn(): com.golddesk.mobile.hub.AccountLease.Account? = kotlinx.coroutines.withTimeoutOrNull(8_000) {
                    runCatching { h.client.state() }.getOrNull()?.let { com.golddesk.mobile.hub.AccountLease.armedOn(it.engine.armed, it.login, it.server) }
                }
                override suspend fun disarm() { h.client.disarm() }
            },
            tell = { _, text -> notifyResumeRequired(this, "${h.view.name}: $text") },
        )
        h.keeper = keeper
        h.lease = serviceScope.launch {
            launch {
                while (isActive) {
                    com.golddesk.mobile.hub.AccountLease.nextHeartbeat()
                    runCatching { keeper.renew() }
                }
            }
            while (isActive) {
                runCatching { keeper.follow() }
                delay(com.golddesk.mobile.hub.AccountLease.FOLLOW_MS)
            }
        }
    }

    /** Follows one engine for Home, the account switcher and the notification: armed or not, and its own numbers. */
    private fun watchOne(key: String, h: Hosted) {
        // Read without an expected account, so an engine on the wrong login is seen and said.
        val raw = CoreClient("http://127.0.0.1:${h.port}", h.token)
        inboxes[key] = h.inbox
        h.watch = serviceScope.launch {
            launch {
                for (next in h.inbox) {
                    // Never acted on by an engine that is on another login.
                    if (h.view.wrongAccount) continue
                    next.prepare(raw)
                    runCatching { raw.inbound(next.message) }.onFailure { Log.w(TAG, "A background account's engine did not take a channel message", it) }
                }
            }
            while (isActive) {
                val seen = poke.value
                val read = runCatching { raw.state() }
                main.post {
                    if (hosted[key] !== h) return@post
                    // A read that failed keeps what was last known: armed is never under-reported.
                    h.view = read.fold({ st -> seenView(h, st) }, { h.view.copy(connected = false) })
                    publishSeveral()
                    // The account on screen syncs its settings in watchAccount. The others do it here, or a
                    // limit or strategy changed elsewhere would not reach them until they were opened.
                    val login = read.getOrNull()?.login ?: 0L
                    if (key != screenKey && login > 0 && !h.view.wrongAccount) {
                        com.golddesk.mobile.hub.AccountConfigSyncer.tick(this@EngineService, h.client, login, background = true)
                    }
                }
                kotlinx.coroutines.withTimeoutOrNull(10_000) { poke.first { it != seen } }
            }
        }
    }

    private fun seenView(h: Hosted, st: com.golddesk.mobile.data.CoreState): SeveralAccounts.Running {
        val wrong = h.account.mtLogin > 0 && st.login > 0 && st.login != h.account.mtLogin
        // Numbers only once the broker has said which account this is, and only if it is this one.
        val known = st.login > 0 && !wrong
        val money = if (!known) null else com.golddesk.mobile.data.Money.format(st.equity, st.currency) +
            (if (st.positions.isEmpty()) "" else " (${com.golddesk.mobile.data.Money.format(st.positions.sumOf { it.profit }, st.currency, signed = true)})")
        val brokerError = if (st.engine.transportUp) null else st.engine.brokerError?.takeIf { it.isNotBlank() }
        return h.view.copy(connected = true, armed = st.engine.armed, wrongAccount = wrong, money = money,
            positions = if (known) st.positions.size else 0, brokerUp = st.engine.transportUp, error = brokerError)
    }

    private fun publishSeveral() {
        val list = (hosted.values.map { it.view } + launching.values.map { it.view }.filter { it.key !in hosted } + failed.values)
            .map { it.copy(onScreen = it.key == wantedScreen) }.sortedByDescending { it.onScreen }
        if (several.value != list) {
            several.value = list
            updateNotification(lastText)
        }
    }

    /** A new network: every engine makes a fresh broker connection, not only the one on screen. */
    private fun watchNetworkSeveral() {
        unwatchNetwork()
        val manager = getSystemService(android.net.ConnectivityManager::class.java) ?: return
        val callback = object : android.net.ConnectivityManager.NetworkCallback() {
            private var current: android.net.Network? = null
            override fun onAvailable(network: android.net.Network) {
                val previous = current
                current = network
                if (previous != null) com.golddesk.mobile.hub.HubRuntime.active()?.wakeStream(true)
                if (previous != null && previous != network) main.post {
                    val clients = hosted.values.map { it.client }
                    serviceScope.launch { for (client in clients) runCatching { client.networkChanged() } }
                }
            }
        }
        runCatching { manager.registerDefaultNetworkCallback(callback) }.onSuccess { networkWatch = callback }
    }

    fun updateNotification(text: String) { runCatching { getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, buildNotification(text)) } }
    private fun newToken(): String = ByteArray(24).also { SecureRandom().nextBytes(it) }.joinToString("") { "%02x".format(it) }

    companion object {
        private const val TAG = "EngineService"
        const val CHANNEL = "engine"
        const val NOTIFICATION_ID = 41
        private const val RESUME_ID = 42
        const val ACTION_RECONNECT = "com.golddesk.mobile.engine.RECONNECT"
        const val ACTION_STOP = "com.golddesk.mobile.engine.STOP"
        const val ACTION_DISARM_ALL = "com.golddesk.mobile.engine.DISARM_ALL"
        /** Per account (suffixed with its storage key) when several run at once. */
        private const val FRESH_ARM_ONE = "require_fresh_arm_"
        /** Which way accounts ran last: several at once, or one. */
        private const val SEVERAL_MODE = "several_mode"
        private const val WATCHDOG = "engine-watchdog"
        private const val PAUSED = "paused"
        private const val FRESH_ARM = "require_fresh_arm"
        @Volatile private var serviceActive = false
        private val nativeExecutor = Executors.newSingleThreadExecutor { task -> Thread(task, "gold-desk-native-lifecycle") }
        val state = MutableStateFlow(PhoneEngine(false, 0, ""))
        val phoneEngine: StateFlow<PhoneEngine> = state
        /** A channel message for one engine, and what that engine needs first ([prepare] never throws). */
        internal class BackgroundMessage(val message: kotlinx.serialization.json.JsonObject, val prepare: suspend (CoreClient) -> Unit)
        internal val inboxes = java.util.concurrent.ConcurrentHashMap<String, kotlinx.coroutines.channels.SendChannel<BackgroundMessage>>()
        /**
         * Hands a channel message to every engine except [screen]'s, which takes it directly.
         * Each engine goes by its own account's channel settings and its own arm; a channel that
         * account does not have does nothing there. Returns at once. Nothing with one account running.
         */
        fun toBackgroundEngines(screen: String, message: kotlinx.serialization.json.JsonObject, prepare: suspend (CoreClient) -> Unit = {}) {
            for ((key, inbox) in inboxes) if (key != screen) inbox.trySend(BackgroundMessage(message, prepare))
        }
        private val several = MutableStateFlow<List<SeveralAccounts.Running>>(emptyList())
        /** Every account's engine while several run at once, the one on screen first. Empty with that setting off. */
        val accountsRunning: StateFlow<List<SeveralAccounts.Running>> = several
        /** Bumped to make every engine's watcher read again now, after a disarm. */
        private val poke = MutableStateFlow(0)
        /**
         * The owner's disarm of every engine on this phone, the single one included. They stay
         * connected and none arms itself again. Not on the lifecycle thread: a disarm never waits
         * behind an engine that is starting.
         */
        fun disarmAll() {
            kotlin.concurrent.thread(name = "gold-desk-disarm") {
                runCatching { if (EngineNative.available()) EngineNative.disarmAll() }.onFailure { Log.e(TAG, "Disarm all failed", it) }
                poke.value += 1
            }
        }
        /** The owner's disarm of one account's engine by its storage key; the others are not touched. */
        fun disarmAccount(key: String) {
            kotlin.concurrent.thread(name = "gold-desk-disarm") {
                runCatching { if (EngineNative.available()) EngineNative.disarmAccount(key) }.onFailure { Log.e(TAG, "Disarm failed", it) }
                poke.value += 1
            }
        }
        private fun lifecycle(context: Context) = context.getSharedPreferences("engine-lifecycle", Context.MODE_PRIVATE)
        private fun recordPause(context: Context, reason: String) {
            // Persist before the timeout callback returns and Android may kill
            // the process; do not rely only on an in-memory pause flag.
            val store = lifecycle(context)
            val edit = store.edit().putBoolean(PAUSED, true).putBoolean(FRESH_ARM, true).putString("reason", reason)
            // Every account asks to be armed again after a stop or a pause, not only the one on screen.
            for (name in store.all.keys) if (name.startsWith(FRESH_ARM_ONE)) edit.remove(name)
            val saved = edit.commit()
            if (!saved) Log.e(TAG, "Could not persist lifecycle pause; device storage needs attention")
            WorkManager.getInstance(context).cancelUniqueWork(WATCHDOG)
        }
        fun start(context: Context, userInitiated: Boolean = true, reconnect: Boolean = false) {
            // The bridge build after the move: its successor trades now, never both (AppHandoff.kt).
            if (com.golddesk.mobile.data.AppHandoff.handedOff(context)) return
            val store = lifecycle(context)
            if (!userInitiated && !ServiceStartPolicy.allowBackgroundStart(Build.VERSION.SDK_INT, store.getBoolean(PAUSED, false), runsUnrestricted(context))) {
                val what = if (com.golddesk.mobile.data.Prefs(context).engineMode == "phone") "to connect your MT5 account" else "to keep watching for signals and trades"
                notifyResumeRequired(context, store.getString("reason", null) ?: "Open ${BuildConfig.BRAND_NAME} $what")
                return
            }
            if (userInitiated) { store.edit().putBoolean(PAUSED, false).remove("reason").apply(); state.value = state.value.copy(error = null) }
            try {
                val intent = Intent(context, EngineService::class.java).apply { if (reconnect) action = ACTION_RECONNECT }
                if (Build.VERSION.SDK_INT >= 26) context.startForegroundService(intent) else context.startService(intent)
                scheduleWatchdog(context)
            } catch (error: RuntimeException) {
                val reason = error.message ?: "Android needs you to open the app to connect"
                // A refused background start is Android's doing, not a pause: the watchdog tries again.
                if (userInitiated) recordPause(context, reason)
                state.value = state.value.copy(running = false, error = reason)
                notifyResumeRequired(context, reason)
            }
        }
        fun stop(context: Context) {
            recordPause(context, "Stopped by user")
            runCatching { if (EngineNative.available()) EngineNative.pauseEntries() }
            context.stopService(Intent(context, EngineService::class.java))
        }
        private fun runsUnrestricted(context: Context): Boolean =
            context.getSystemService(PowerManager::class.java)?.isIgnoringBatteryOptimizations(context.packageName) == true
        fun scheduleWatchdog(context: Context) {
            val request = PeriodicWorkRequestBuilder<EngineWatchdog>(15, TimeUnit.MINUTES).build()
            WorkManager.getInstance(context).enqueueUniquePeriodicWork(WATCHDOG, ExistingPeriodicWorkPolicy.KEEP, request)
        }
        fun recoverFromBackground(context: Context) {
            if (!serviceActive && !lifecycle(context).getBoolean(PAUSED, false)) start(context, userInitiated = false)
        }
        private fun createChannel(context: Context) {
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(NotificationChannel(CHANNEL, "Account connection", NotificationManager.IMPORTANCE_LOW))
        }
        fun notifyResumeRequired(context: Context, reason: String) {
            createChannel(context)
            val open = PendingIntent.getActivity(context, 42, appLaunchIntent(context), PendingIntent.FLAG_IMMUTABLE)
            val notification = NotificationCompat.Builder(context, CHANNEL).setContentTitle("Your account connection needs attention")
                .setContentText(reason).setStyle(NotificationCompat.BigTextStyle().bigText(reason))
                .setSmallIcon(android.R.drawable.stat_notify_error).setContentIntent(open).setAutoCancel(true).build()
            runCatching { context.getSystemService(NotificationManager::class.java).notify(RESUME_ID, notification) }
        }
    }
}
class EngineWatchdog(context: Context, params: WorkerParameters) : Worker(context, params) {
    override fun doWork(): Result {
        val prefs = Prefs(applicationContext)
        if ((prefs.engineMode == "phone" && prefs.isCoreConfigured) || (prefs.notifyTrades && prefs.coreUrl.isNotBlank()) || com.golddesk.mobile.hub.HubRuntime.wantsStream(applicationContext)) {
            EngineService.recoverFromBackground(applicationContext)
        }
        if (prefs.autoUpdateCheck) checkForUpdate(prefs)
        return Result.success()
    }
    private fun checkForUpdate(prefs: Prefs) {
        val desk = prefs.coreUrl.takeIf { it.isNotBlank() }?.let { CoreClient(it, prefs.coreToken) }
        val source = com.golddesk.mobile.data.updateSource(applicationContext, desk) ?: return
        val release = kotlinx.coroutines.runBlocking { runCatching { Updater(applicationContext).check(source) }.getOrNull() } ?: return
        // Fetched in the background on Wi-Fi; that job says when it is ready.
        com.golddesk.mobile.data.UpdateWorker.enqueue(applicationContext)
        val store = applicationContext.getSharedPreferences("gold-desk-update", Context.MODE_PRIVATE)
        if (store.getLong("update-notified", 0L) == release.versionCode) return
        store.edit().putLong("update-notified", release.versionCode).apply()
        EngineAlerts(applicationContext).notifyUpdate(release)
    }
}
