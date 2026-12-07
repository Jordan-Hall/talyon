package com.golddesk.mobile.hub

import kotlinx.serialization.json.JsonObject
import android.content.Context
import android.content.SharedPreferences
import android.os.Build
import androidx.security.crypto.EncryptedSharedPreferences
import androidx.security.crypto.MasterKey
import com.golddesk.mobile.BuildConfig
import com.golddesk.mobile.engine.EngineAlerts
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/**
 * The refresh token in Keystore-backed encrypted preferences, separate from
 * the desk's, and bound to the hub address it came from: pointing the app at
 * another hub never sends it this one's token.
 */
class EncryptedHubTokenStore(context: Context, private val baseUrl: String) : HubTokenStore {
    private val prefs: SharedPreferences = run {
        val key = MasterKey.Builder(context).setKeyScheme(MasterKey.KeyScheme.AES256_GCM).build()
        EncryptedSharedPreferences.create(context, "gd-hub-secure", key,
            EncryptedSharedPreferences.PrefKeyEncryptionScheme.AES256_SIV,
            EncryptedSharedPreferences.PrefValueEncryptionScheme.AES256_GCM)
    }

    override fun load(): StoredSession? {
        if (prefs.getString("hub", null) != baseUrl) return null
        val refresh = prefs.getString("refresh", null)?.takeIf { it.isNotBlank() } ?: return null
        return StoredSession(
            refreshToken = refresh,
            refreshExpiresAtMs = prefs.getLong("refresh_expires", 0),
            userId = prefs.getLong("user", 0),
            email = prefs.getString("email", "").orEmpty(),
            name = prefs.getString("name", "").orEmpty(),
            tenant = prefs.getString("tenant", "").orEmpty(),
            pendingAttemptId = prefs.getString("refresh_attempt", "").orEmpty(),
        )
    }

    override fun save(session: StoredSession) {
        val ok = prefs.edit()
            .putString("hub", baseUrl)
            .putString("refresh", session.refreshToken)
            .putLong("refresh_expires", session.refreshExpiresAtMs)
            .putLong("user", session.userId)
            .putString("email", session.email)
            .putString("name", session.name)
            .putString("tenant", session.tenant)
            .putString("refresh_attempt", session.pendingAttemptId)
            .commit()
        // The previous refresh token is already spent; losing this one signs the phone out.
        check(ok) { "Could not save the sign-in on this phone" }
    }

    override fun clear() {
        prefs.edit().clear().commit()
    }
}

/**
 * The hub for this process: one session, one token holder, one list of
 * signals, shared by the foreground service's stream, the push catch-up and
 * the screens. Absent while no hub address is set, which is how the app
 * behaves exactly as it did before the hub existed.
 */
object HubRuntime {
    private val lock = Any()
    @Volatile private var current: HubSession? = null
    private val _changes = MutableStateFlow(0)
    /** Bumps when the address changes or someone signs in or out, so screens rebuild. */
    val changes: StateFlow<Int> = _changes

    private fun settings(context: Context) = context.applicationContext.getSharedPreferences("gd-hub", Context.MODE_PRIVATE)

    /**
     * The hub this install talks to: the one built in, the same for every
     * brand and client. A debug build may point at another (About ›
     * Developer); a release build forgets any address an older version stored.
     */
    fun hubUrl(context: Context): String {
        val stored = settings(context).getString(KEY_URL, null)
        val resolved = HubAddress.resolve(BuildConfig.HUB_URL, BuildConfig.DEVELOPER_OPTIONS, stored)
        if (resolved.clearStored) settings(context).edit().remove(KEY_URL).apply()
        return resolved.url
    }

    /** The form an address is stored in, so the same hub typed twice is the same hub. */
    fun normalise(url: String): String = url.trim().trimEnd('/')

    /** Debug builds only: use [url] instead of the built-in hub; empty goes back to it. */
    fun setDeveloperHubUrl(context: Context, url: String) {
        check(BuildConfig.DEVELOPER_OPTIONS) { "Only a debug build can change the hub" }
        val clean = normalise(url)
        require(clean.isEmpty() || HubClient.validBase(clean)) { "Enter the address as https://host, or leave it empty" }
        // The same address again changes nothing. A second session would be a
        // second refresher for the one stored token, and one of them would
        // present it after the other had spent it, which ends the session.
        if ((clean.ifEmpty { normalise(BuildConfig.HUB_URL) }) == hubUrl(context)) return
        settings(context).edit().apply { if (clean.isEmpty()) remove(KEY_URL) else putString(KEY_URL, clean) }.commit()
        synchronized(lock) { current?.stopStream(); current = null }
        _changes.value++
    }

    private const val KEY_URL = "url"

    /** The session for the configured hub, or null when none is set. */
    fun session(context: Context): HubSession? {
        val url = hubUrl(context)
        if (url.isEmpty()) return null
        current?.takeIf { it.baseUrl == url }?.let { return it }
        return synchronized(lock) {
            current?.takeIf { it.baseUrl == url } ?: HubSession(context.applicationContext, url).also { current = it }
        }
    }

    /** The session already made, signed in, for code with no Context to hand. */
    fun active(): HubSession? = current?.takeIf { it.auth.signedIn }

    /** Whether the service should stay up for the hub's stream. */
    fun wantsStream(context: Context): Boolean = session(context)?.auth?.signedIn == true

    internal fun touched() { _changes.value++ }

    /**
     * Signed in with a one-time password from staff: the hub opens nothing
     * but choosing their own until it is replaced. Set at sign-in (and by
     * whatever reads `/v1/me`), cleared once a new password is saved.
     */
    val passwordChangeDue = MutableStateFlow(false)

    /**
     * One of your verified hub accounts, set up in the mode you chose for it
     * (Native MT5 with the profile fetched from the hub, or the MT5 web
     * terminal with its login and server), waiting for the connection form to
     * take it. The MT5 password is typed there, on the phone, and never goes
     * to the hub.
     */
    val pendingFromHub = MutableStateFlow<com.golddesk.mobile.data.TradingAccount?>(null)
}

/**
 * Where the app's hub is, as a pure rule so it can be tested: the built-in
 * address, unless a debug build stored another. A release build that finds an
 * address stored by an older version clears it and uses the built-in one.
 */
internal object HubAddress {
    data class Resolved(val url: String, val clearStored: Boolean)

    fun resolve(built: String, developer: Boolean, stored: String?): Resolved {
        val home = HubRuntime.normalise(built)
        val typed = stored?.let(HubRuntime::normalise).orEmpty()
        return when {
            developer && typed.isNotEmpty() && HubClient.validBase(typed) -> Resolved(typed, false)
            !developer && stored != null -> Resolved(home, true)
            else -> Resolved(home, false)
        }
    }
}

/** A signed-in (or not yet) connection to one hub. */
class HubSession(private val context: Context, val baseUrl: String) {
    val tenant: String = BuildConfig.HUB_TENANT
    private val public = HubClient(baseUrl)
    val auth = HubAuth(
        EncryptedHubTokenStore(context, baseUrl),
        { public.refresh(it) },
        refresherWithAttempt = { tok, aid -> public.refresh(tok, aid) },
    )
    val client = HubClient(baseUrl, auth)

    /** The stream the service runs, so signing out can close it at once. */
    @Volatile private var streamJob: Job? = null
    private val _signals = MutableStateFlow<List<HubSignal>>(emptyList())
    /** Newest first, one entry per channel message (an edit replaces it). */
    val signals: StateFlow<List<HubSignal>> = _signals
    private val _arrivals = MutableSharedFlow<HubSignal>(extraBufferCapacity = 16)
    /** Each new signal as it lands, for the open app's banner. */
    val arrivals: SharedFlow<HubSignal> = _arrivals
    private val _status = MutableStateFlow(StreamStatus.Stopped)
    val streamStatus: StateFlow<StreamStatus> = _status

    /** Set by the app while it is in front: then a signal is a banner, not a notification. */
    @Volatile var foreground: Boolean = false

    private val positions = context.getSharedPreferences("gd-hub", Context.MODE_PRIVATE)
    private fun resumeKey(): String? = (auth.state.value as? HubAuthState.SignedIn)?.let { "last_id:${it.userId}@$baseUrl" }
    private val handling = Mutex()

    /** Shared chart markup for whoever is signed in (docs/HUB.md, Shared chart markup). */
    val charts: SharedCharts by lazy {
        SharedCharts(client, positions, signedInUser = { (auth.state.value as? HubAuthState.SignedIn)?.userId })
    }

    /** Order flow on the hub's stream, while the chart shows it (docs/ORDERFLOW.md). */
    val orderFlow: com.golddesk.mobile.orderflow.OrderFlowLink by lazy { com.golddesk.mobile.orderflow.OrderFlowLink() }

    private var setups: Map<Long, JsonObject> = emptyMap()
    private var setupsAtMs = 0L

    private val _pinned = MutableStateFlow<Map<Long, HubPinned?>>(emptyMap())
    /** Each listed channel's pinned rules by channel id, null where nothing is pinned, for showing on its cards. */
    val pinned: StateFlow<Map<Long, HubPinned?>> = _pinned

    /** Keeps what the channel list says about pinned rules. Only a list the hub sent: a failed call keeps the last one. */
    private fun rememberPinned(list: List<HubChannel>) {
        _pinned.value = list.associate { c -> c.id to c.pinned }
    }

    /** Fetch the channel list once for the pinned rules on signal cards; a failure keeps what was shown. */
    suspend fun refreshPinned() {
        runCatching { client.channels() }.onSuccess(::rememberPinned)
    }

    /**
     * Stage 2 pinned rules: sync parsed `pinned_rules` onto matching channels in
     * the running engine without changing mode, risk or member overrides.
     */
    suspend fun syncPinnedRulesTo(core: com.golddesk.mobile.data.CoreClient) {
        val rulesById = _pinned.value.mapValues { (_, p) -> p?.rules }
        if (rulesById.isEmpty()) return
        runCatching {
            val raw = core.rawSettingsJson()
            val updated = com.golddesk.mobile.data.SettingsJson.channelPinnedRules(raw, rulesById)
            if (updated != raw) core.putRawSettingsJson(updated)
        }
    }

    /**
     * A channel's recommended setup from the hub, for adding it to this
     * phone's engine. Fetched at most once a minute, kept ten minutes.
     */
    private suspend fun setupFor(channelId: Long): JsonObject? {
        val now = System.currentTimeMillis()
        val stale = now - setupsAtMs > 10 * 60_000L || (channelId !in setups && now - setupsAtMs > 60_000L)
        if (stale) {
            runCatching { client.channels() }.onSuccess { list ->
                setups = list.mapNotNull { c -> c.setup?.let { c.id to it } }.toMap()
                setupsAtMs = now
                rememberPinned(list)
            }
        }
        return setups[channelId]
    }

    private var resume: Pair<String?, ResumePoint>? = null

    /** One resume point per signed-in user, shared by the stream and the push catch-up. */
    @Synchronized
    fun resumePoint(): ResumePoint {
        val key = resumeKey()
        resume?.takeIf { it.first == key }?.let { return it.second }
        return ResumePoint(key?.let { k -> positions.getLong(k, -1).takeIf { it >= 0 } }).also { resume = key to it }
    }

    private fun saveResume(id: Long) {
        resumeKey()?.let { positions.edit().putLong(it, id).apply() }
    }

    /** Signed in, or the second step still to answer with [answer]. */
    suspend fun signIn(email: String, password: String): HubSignIn =
        public.login(tenant, email, password, deviceLabel()).also {
            if (it is HubSignIn.Done) accepted(it.tokens)
        }

    suspend fun answer(challenge: HubChallenge, method: String, code: String): HubTokens =
        public.answer(challenge, method, code).also { accepted(it) }

    suspend fun emailSignInCode(challenge: HubChallenge) = public.emailSignInCode(challenge)
    suspend fun forgot(email: String) = public.forgot(tenant, email)
    suspend fun reset(email: String, code: String, password: String) = public.reset(tenant, email, code, password)

    suspend fun register(email: String, password: String, name: String, whatsapp: String = "", telegram: String = ""): HubTokens =
        public.register(tenant, email, password, name, deviceLabel(), whatsapp, telegram).also { accepted(it) }

    /**
     * A new session. One still signed in here (switching accounts) is
     * signed out first, at the hub and on the phone, so nothing of the old
     * account's (its push registration, signals, channels) carries over.
     * Push the user had on comes back for the new session.
     */
    private suspend fun accepted(tokens: HubTokens) {
        if (auth.signedIn) signOut()
        auth.accept(tokens, tenant)
        HubRuntime.passwordChangeDue.value = tokens.user.mustChangePassword
        HubRuntime.touched()
        runCatching { HubPush.resume(context, this) }
    }

    /**
     * Ends the session at the hub as well as here; a hub that cannot be
     * reached still loses it here. The push registration goes first, while
     * the session can still remove it; the hub's logout removes it as well.
     */
    suspend fun signOut() {
        stopStream()
        HubPush.deviceId(context)?.let { id -> runCatching { client.deleteDevice(id) } }
        auth.refreshTokenForLogout()?.let { runCatching { public.logout(it) } }
        auth.signOut()
        HubRuntime.passwordChangeDue.value = false
        clearLocal()
    }

    /**
     * UK GDPR: erase this account at the hub (password and the word
     * "DELETE"), then forget it here exactly as signing out does. The hub has
     * already ended every session and push device, so nothing is sent after.
     */
    suspend fun deleteAccount(password: String, confirm: String) {
        client.deleteMyAccount(password, confirm)
        stopStream()
        auth.signOut()
        clearLocal()
    }

    private val cleanup = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    init {
        // The hub ended the session (signed out elsewhere, revoked, reused
        // or expired): clear this phone exactly as signing out here does.
        cleanup.launch {
            auth.state.collect { if (it is HubAuthState.Ended) runCatching { clearLocal() } }
        }
    }

    /**
     * Nothing of the hub stays on the phone once signed out: the stream,
     * the signal list, shared charts, hub signal notifications, the push
     * registration, and the channels the hub put on this phone's engine
     * with their waiting signals.
     */
    private suspend fun clearLocal() {
        stopStream()
        charts.clear()
        orderFlow.clear()
        _signals.value = emptyList()
        val alerts = EngineAlerts(context)
        alerts.cancelHubSignals()
        alerts.cancelLiveCalls()
        runCatching { HubPush.signedOut(context) }
        runCatching { dropHubChannels(entitled = null, alerts = alerts) }
        HubRuntime.touched()
    }

    /** Which channels on this phone's engine the hub put there. */
    val hubChannels: HubChannelLedger by lazy { HubChannelRecords(context) }

    /** This phone's own engine while it runs; never a desk. */
    private fun phoneEngine(): com.golddesk.mobile.data.CoreClient? {
        val e = com.golddesk.mobile.engine.EngineService.state.value
        return if (e.running && e.port > 0) com.golddesk.mobile.data.CoreClient("http://127.0.0.1:${e.port}", e.token) else null
    }

    /**
     * Take off this phone's engine the channels the hub put there that the
     * user no longer has: all of them when signed out ([entitled] null),
     * otherwise those not in [entitled]. Their waiting signals are declined
     * and their notifications taken down. One with an open trade is switched
     * off and kept until the trade closes, so the trade keeps its breakeven
     * and trailing. Without the engine running nothing changes and the
     * record stays for next time.
     */
    suspend fun dropHubChannels(entitled: Set<Long>?, alerts: EngineAlerts?) {
        val added = hubChannels.added()
        if (added.isEmpty()) return
        val engine = phoneEngine() ?: return
        val state = engine.signals()
        val plan = HubChannels.plan(
            added = added,
            entitled = entitled,
            onEngine = state.channels.associate { it.id to it.mode },
            openTrades = state.baskets.map { it.channelId }.toSet(),
        )
        if (plan.empty) return
        for (id in HubChannels.pendingToDrop(state.pending, plan.dropPendingOf)) {
            runCatching { engine.rejectSignal(id) }
            alerts?.cancelSignal(id)
        }
        for (id in plan.switchOff) runCatching { engine.setChannelMode(id, "off") }
        engine.removeChannels(plan.remove)
        hubChannels.forget(plan.forget)
    }

    suspend fun brand(): HubBrand = public.brand(tenant)
    suspend fun logo(brand: HubBrand): ByteArray? = brand.logoUrl?.let { public.logo(it) }

    /** Fill the list with recent signals without notifying: after a restart the screen is not empty. */
    suspend fun loadRecent() {
        // Event ids count every brand's events, so look back a stretch of them.
        val top = resumePoint().lastId ?: client.signals(0, 1).latestId
        merge(client.signals(since = (top - 300).coerceAtLeast(0), limit = 500).events)
    }

    /** After a push or a reconnect outside the stream: fetch what was missed and treat it as new. */
    suspend fun catchUp(alerts: EngineAlerts?) {
        val resume = resumePoint()
        val since = resume.lastId ?: run {
            // Never connected: start from now rather than replaying history as notifications.
            val latest = client.signals(0, 1).latestId
            resume.onHello(latest); saveResume(latest); return
        }
        client.signals(since).events.sortedBy { it.id }.forEach { s ->
            handling.withLock { if (resume.accept(s.id)) delivered(s, alerts) }
        }
    }

    /**
     * A signal the resume point has just accepted: remember it, list it, and
     * hand it to this phone's engine when one runs, whose channel settings
     * place it or queue it and whose own alert then tells the user. Without
     * an engine, the hub's alert does.
     */
    private suspend fun delivered(s: HubSignal, alerts: EngineAlerts?) {
        // Signed out between fetching and handling: nothing is shown or traded.
        if (!auth.signedIn) return
        // Status notices never trade; handle immediately without touching the order fast-path.
        if (s.kind == "status") {
            saveResume(s.id)
            merge(listOf(s))
            if (foreground) _arrivals.tryEmit(s) else alerts?.hubSignal(s)
            return
        }
        val signedIn = auth.state.value as? HubAuthState.SignedIn ?: return
        val source = com.golddesk.mobile.data.SignalSource("hub", HubRuntime.normalise(baseUrl), tenant, signedIn.userId)
        // Fast-path: hand signal to the local engine FIRST before disk prefs or UI list work.
        // Arrival, measured before the engine works on it: the hub-to-phone leg alone.
        com.golddesk.mobile.data.Timing.signal(s.atMs, s.receivedMs)
        val engineTook = HubToEngine.deliver(s, source = source, setup = { setupFor(s.channelId) }, onAdded = hubChannels::add, context = context)
        saveResume(s.id)
        merge(listOf(s))
        if (engineTook) {
            phoneEngine()?.let { engineClient -> runCatching { alerts?.syncPending(engineClient) } }
            return
        }
        // A follow-up the engine did not act on (too old, engine off) changed
        // nothing: a notification would read as if it had. It still shows in the list.
        if (foreground) _arrivals.tryEmit(s) else if (s.kind == "call") alerts?.hubSignal(s)
    }

    private fun merge(events: List<HubSignal>) {
        val byMessage = LinkedHashMap<String, HubSignal>()
        for (s in (_signals.value + events).sortedBy { it.id }) byMessage[s.messageKey] = s
        _signals.value = byMessage.values.sortedByDescending { it.id }.take(200)
    }

    /**
     * Every channel the brand gives this user, on this phone's engine: one it
     * has not got yet is added on Ask me with the brand's setup. Before, a
     * channel appeared only after its first signal, so most were missing.
     * The desk's status channel is news for owners, never a trading channel.
     *
     * A channel it has already takes an updated setup only if the owner has
     * not changed it since the last one; otherwise the update comes back as
     * an offer for the Channels screen, by channel id.
     *
     * On this phone's own engine, a channel the hub added and the user no
     * longer has is taken off again, with its waiting signals ([dropHubChannels]).
     * Channels the user added themselves, and a desk's channels, are never touched.
     */
    suspend fun syncChannels(engine: com.golddesk.mobile.data.CoreClient): Map<Long, com.golddesk.mobile.data.SetupStep.Offer> {
        // Only a list the hub actually sent: a failed call throws, never reads as "no channels".
        val entitled = client.channels()
        rememberPinned(entitled)
        val offered = entitled.filter { it.id != STATUS_CHANNEL }
        HubToEngine.markKnown(offered.map { it.id })
        setups = offered.mapNotNull { c -> c.setup?.let { c.id to it } }.toMap()
        setupsAtMs = System.currentTimeMillis()
        val phone = engine.engineKey == "phone"
        if (phone && !hubChannels.seeded()) runCatching {
            // Both reads must succeed: without the phone's own Telegram chats
            // nothing tells its channels from the hub's, so wait for next time.
            val onEngine = engine.signals().channels.map { it.id }.toSet()
            val ownTelegram = engine.telegramStatus().chats.map { it.id }.toSet()
            hubChannels.seed(HubChannels.seed(offered.map { it.id }.toSet(), onEngine, ownTelegram))
        }
        for (c in offered) {
            if (engine.ensureChannel(c.id, c.name, mode = "notify", setup = c.setup) && phone) hubChannels.add(c.id)
        }
        // The brand's trailing policy for each channel, written only where it differs.
        runCatching { engine.syncChannelTrailing(offered.associate { it.id to it.trailingAllowed }) }
        if (phone) runCatching { dropHubChannels(entitled = entitled.map { it.id }.toSet(), alerts = EngineAlerts(context)) }
        return engine.adoptSetups(setups, setupRecords)
    }

    val setupRecords: com.golddesk.mobile.data.SetupRecords by lazy { com.golddesk.mobile.data.SetupRecords(context) }

    /**
     * Once a minute, this phone's timings to the hub: orders and signals since
     * the last report and the age of its prices. No account details; the
     * owners see them in Diagnostics and are warned when they turn slow.
     */
    private suspend fun reportSpeed() {
        var since = System.currentTimeMillis()
        while (true) {
            kotlinx.coroutines.delay(60_000)
            val now = System.currentTimeMillis()
            val orders = com.golddesk.mobile.data.Timing.orders.value.filter { it.atMs > since }.map { it.ms }
            val toPhone = com.golddesk.mobile.data.Timing.signals.value.filter { it.atMs > since }.mapNotNull { it.toPhoneMs }
            val engine = com.golddesk.mobile.engine.EngineService.state.value
            val state = if (engine.running && engine.port > 0) runCatching { com.golddesk.mobile.data.CoreClient(engine.url, engine.token).state() }.getOrNull() else null
            val ages = state?.quotes?.filterKeys { it.startsWith("XAU") || it.startsWith("BTC") }
                ?.filterValues { it.timeMs > 0 }?.mapValues { now - it.value.timeMs }.orEmpty()
            val report = kotlinx.serialization.json.buildJsonObject {
                put("device", kotlinx.serialization.json.JsonPrimitive(deviceLabel()))
                put("transport", kotlinx.serialization.json.JsonPrimitive(state?.engine?.transport.orEmpty()))
                put("orders_ms", kotlinx.serialization.json.JsonArray(orders.map { kotlinx.serialization.json.JsonPrimitive(it) }))
                put("to_phone_ms", kotlinx.serialization.json.JsonArray(toPhone.map { kotlinx.serialization.json.JsonPrimitive(it) }))
                put("price_age_ms", kotlinx.serialization.json.JsonObject(ages.mapValues { kotlinx.serialization.json.JsonPrimitive(it.value) }))
            }
            if (runCatching { client.speedReport(report) }.isSuccess) since = now
        }
    }

    /** Close the stream: signed out, or the app now points at another hub. */
    fun stopStream() { streamJob?.cancel(); streamJob = null }

    @Volatile private var stream: HubStream? = null

    /** Reconnect the live stream now: a new network, or the phone woke up. */
    fun wakeStream(networkChanged: Boolean) { stream?.wake(networkChanged) }

    /** The live stream, for the foreground service. */
    fun startStream(scope: CoroutineScope, alerts: EngineAlerts): Job {
        val resume = resumePoint()
        return scope.launch {
            streamJob = coroutineContext[Job]
            runCatching { loadRecent() }
            // Push was on before signing out (or registered before sessions were
            // recorded at the hub): register it again for this session.
            runCatching { HubPush.resume(context, this@HubSession) }
            launch { reportSpeed() }
            com.golddesk.mobile.engine.EngineService.state.value.takeIf { it.running && it.port > 0 }?.let { e ->
                runCatching { syncChannels(com.golddesk.mobile.data.CoreClient(e.url, e.token)) }
            }
            HubStream(
                client = client, auth = auth, resume = resume,
                // The stream has already accepted it against the shared resume point.
                onSignal = { handling.withLock { delivered(it, alerts) } },
                onStatus = { _status.value = it },
                onResume = ::saveResume,
                // Frames sent while the phone was away are gone, so look again on every connect.
                onHello = { charts.onHello(); ChartWorkspaceSync.onRemoteNotice(); AccountLease.onDisarmNotice() },
                onMarkup = { charts.onFrame(it) },
                onLiveCall = { f -> if (auth.signedIn) liveReminder(alerts, f.sessionId, com.golddesk.mobile.ui.CommunityWords.reminder(f.title, f.leadMin)) },
                onEvent = { f ->
                    if (auth.signedIn) alerts.eventNotice(f.eventId, "Hubs & events",
                        com.golddesk.mobile.ui.CommunityWords.eventLine(f.kind, f.title, f.text, f.leadMin))
                },
                onChartWorkspace = ChartWorkspaceSync::onRemoteNotice,
                onAccountConfig = { f ->
                    if (auth.signedIn) AccountConfigSyncer.onRemoteNotice(context, phoneEngine(), f)
                },
                orderFlow = orderFlow,
            ).also { stream = it }.run()
        }
    }

    /** A live-call reminder as a notification of its own, which opens the call. */
    fun liveReminder(alerts: EngineAlerts, sessionId: Long, line: String) {
        alerts.liveCall(sessionId, line, "Tap to see the call and how to join.")
    }

    private fun deviceLabel() ="${Build.MANUFACTURER} ${Build.MODEL}".trim().take(80)
}

/** The hub's channel for the desk's own health (gd-hub ops.rs). */
const val STATUS_CHANNEL = -2_000_000_000_100L
