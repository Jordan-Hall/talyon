package com.golddesk.mobile.ui

import android.content.Context
import android.content.Intent
import android.os.Build
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import android.speech.tts.TextToSpeech
import android.speech.tts.Voice
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Mic
import androidx.compose.material.icons.filled.VolumeOff
import androidx.compose.material.icons.filled.VolumeUp
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import com.golddesk.mobile.data.CoreCommands
import com.golddesk.mobile.data.CoreError
import com.golddesk.mobile.data.CoreClient
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.data.CoreTick
import com.golddesk.mobile.data.Markets
import com.golddesk.mobile.data.PriceAlertWords
import com.golddesk.mobile.data.Prefs
import com.golddesk.mobile.data.SendState
import com.golddesk.mobile.data.Sizing
import com.golddesk.mobile.data.TicketRuleLines
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal const val VOICE_PACK_HINT = "Voice needs Android's offline speech pack (Settings › System › Languages › On-device speech)"

/** Where the assistant sends the screens that are not its own. */
class AssistantNav(
    val positions: () -> Unit,
    val history: () -> Unit,
    val alert: (AssistantAction.SetAlert) -> Unit,
    val rule: (String) -> Unit,
    val strategy: (String) -> Unit = {},
    val pine: (String) -> Unit = {},
)

/**
 * What the screen under the sheet does with an action. [onChart] runs a chart-only action and answers null, or the
 * words for why it cannot; [onTicket] opens the full order ticket for a market, prefilled.
 */
class AssistantHost(
    val nav: AssistantNav,
    val onChart: (AssistantAction, String) -> String?,
    val onTicket: (String, TicketPrefill) -> Unit,
)

/** What Today hands the chart, read once when the chart is on screen. */
sealed interface AssistantChartJob {
    data class Act(val action: AssistantAction, val words: String) : AssistantChartJob
    data class Ticket(val symbol: String, val prefill: TicketPrefill) : AssistantChartJob
}

/** Hand-overs between screens: set by the assistant, taken (and cleared) by the screen that shows them. */
object AssistantBus {
    var chart by androidx.compose.runtime.mutableStateOf<AssistantChartJob?>(null)
    var alert by androidx.compose.runtime.mutableStateOf<AssistantAction.SetAlert?>(null)
    var rule by androidx.compose.runtime.mutableStateOf<String?>(null)
    var strategy by androidx.compose.runtime.mutableStateOf<String?>(null)
}

private object AssistantSupport {
    val known = java.util.WeakHashMap<CoreClient, Boolean>()
}

/**
 * True unless this engine has said it has no assistant reader (an older engine's 404). Shown while unknown: a probe that
 * failed because the engine was still starting or the network blinked hid the button until the connection changed (23 Nov).
 */
@Composable
fun rememberAssistantSupported(session: CoreSession?): Boolean {
    val client = session?.client ?: return false
    var ok by remember(client) { mutableStateOf(synchronized(AssistantSupport.known) { AssistantSupport.known[client] } != false) }
    LaunchedEffect(client, session.connected) {
        if (synchronized(AssistantSupport.known) { AssistantSupport.known[client] } != null) return@LaunchedEffect
        try {
            client.assistantRead("hello")
            synchronized(AssistantSupport.known) { AssistantSupport.known[client] = true }
        } catch (e: CancellationException) {
            throw e
        } catch (e: CoreError) {
            if (e.code == 404 || e.code == 405) {
                synchronized(AssistantSupport.known) { AssistantSupport.known[client] = false }
                ok = false
            }
        } catch (_: Exception) {
            // Not reachable just now: nothing learned, the button stays and the sheet says so if tapped.
        }
    }
    return ok
}

/** The engine's market name for what was said, as this account lists it. */
internal fun resolveAssistantSymbol(symbol: String, markets: Markets, known: Collection<String>): String {
    markets.broker(symbol)?.let { if (known.isEmpty() || it in known) return it }
    known.firstOrNull { PriceAlertWords.sameMarket(it, symbol) }?.let { return it }
    return markets.broker(symbol) ?: symbol
}

private fun freshQuote(q: CoreTick?, nowMs: Long): Boolean =
    q != null && q.bid.isFinite() && q.ask.isFinite() && q.bid > 0 && q.ask >= q.bid && q.timeMs > 0 && nowMs - q.timeMs in -5_000L..30_000L

/** The order the one-tap bar will send, as the request gave it. */
private class BarOrder(
    val buy: Boolean, val symbol: String, val market: String, val lots: Double, val sl: Double, val tp: Double?,
    val facts: List<AssistantFact>, val rules: List<TicketRuleLines.Shown>, val words: String,
)

/** Android's on-device recogniser only: never the network one, and never any audio sent anywhere. */
internal class VoiceInput(
    private val context: Context,
    private val onPartial: (String) -> Unit,
    private val onFinal: (String) -> Unit,
    private val onProblem: (String) -> Unit,
    /** The mic closed (end of speech, or stop) and the words are being finished. */
    private val onClosed: () -> Unit = {},
) : SpeechInput {
    override var listening by mutableStateOf(false)
        private set
    /** The recogniser heard the end of speech (or was told to stop) and is finishing the words. */
    override var working by mutableStateOf(false)
        private set
    override val listeningHint: String get() = "It stops when you pause, or tap the mic when you are done."
    private val levelNow = mutableFloatStateOf(0f)
    private val smoother = com.golddesk.mobile.voice.LevelSmoother()
    /** From onRmsChanged, which the recogniser calls on the main thread while the mic is open. */
    override val level: Float get() = levelNow.floatValue
    private var recognizer: SpeechRecognizer? = null

    private fun closed() {
        if (recognizer == null || working) return
        listening = false
        working = true
        smoother.reset(); levelNow.floatValue = 0f
        onClosed()
    }

    override fun start() {
        if (!available(context)) { onProblem(VOICE_PACK_HINT); return }
        release()
        if (Build.VERSION.SDK_INT < 31) return
        val r = SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
        r.setRecognitionListener(object : RecognitionListener {
            override fun onReadyForSpeech(params: android.os.Bundle?) {}
            override fun onBeginningOfSpeech() {}
            override fun onRmsChanged(rmsdB: Float) {
                if (listening) levelNow.floatValue = smoother.next(com.golddesk.mobile.voice.MicLevel.fromPlatformRms(rmsdB))
            }
            override fun onBufferReceived(buffer: ByteArray?) {}
            override fun onEndOfSpeech() = closed()
            override fun onEvent(eventType: Int, params: android.os.Bundle?) {}
            override fun onPartialResults(partialResults: android.os.Bundle?) {
                first(partialResults)?.let(onPartial)
            }
            override fun onResults(results: android.os.Bundle?) {
                val said = first(results)
                release()
                if (said != null) onFinal(said) else onProblem("I did not catch that. Try again, or type it.")
            }
            override fun onError(error: Int) {
                release()
                when (error) {
                    SpeechRecognizer.ERROR_LANGUAGE_NOT_SUPPORTED, SpeechRecognizer.ERROR_LANGUAGE_UNAVAILABLE -> onProblem(VOICE_PACK_HINT)
                    SpeechRecognizer.ERROR_NO_MATCH, SpeechRecognizer.ERROR_SPEECH_TIMEOUT -> onProblem("I did not catch that. Try again, or type it.")
                    SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> onProblem("Allow the microphone in Settings to talk. Typing still works.")
                    else -> onProblem("Listening did not work just now. Type it instead.")
                }
            }
        })
        recognizer = r
        smoother.reset(); levelNow.floatValue = 0f
        listening = true
        working = false
        r.startListening(
            Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
                .putExtra(RecognizerIntent.EXTRA_LANGUAGE, "en-GB")
                .putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
                .putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true),
        )
    }

    /** Ends listening; what was heard so far arrives as the final result. */
    override fun stop() { recognizer?.stopListening(); closed() }

    /** Android's recogniser drops what it heard when it is cancelled. */
    override fun cancel() = release()

    override fun release() {
        recognizer?.let { runCatching { it.cancel() }; runCatching { it.destroy() } }
        recognizer = null
        listening = false
        working = false
        smoother.reset(); levelNow.floatValue = 0f
    }

    private fun first(b: android.os.Bundle?): String? =
        b?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)?.firstOrNull()?.trim()?.takeIf { it.isNotEmpty() }

    companion object {
        fun available(context: Context): Boolean = Build.VERSION.SDK_INT >= 31 && SpeechRecognizer.isOnDeviceRecognitionAvailable(context)
    }
}

/**
 * Reads the engine's words aloud, and only with an offline voice: the phone's own when it has one (unchanged),
 * otherwise the downloaded tiny-voca voice (Settings, Offline voice). With neither, the speaker toggle is hidden.
 */
internal class AssistantSpeaker(context: Context) {
    var voiceReady by mutableStateOf(false)
        private set
    private var platformChecked by mutableStateOf(false)
    private val tiny = com.golddesk.mobile.voice.TinyVocaVoice.of(context)
    private var voice: Voice? = null
    private var tts: TextToSpeech? = null

    /** The downloaded voice stands in only once the phone has said it has no offline voice of its own. */
    private val tinyReady: Boolean get() = platformChecked && !voiceReady && tiny.installed

    /** True when something can read aloud, so the toggle shows. */
    val ready: Boolean get() = voiceReady || tinyReady

    init {
        tts = TextToSpeech(context.applicationContext) { status ->
            val engine = tts
            if (status == TextToSpeech.SUCCESS && engine != null) {
                val usable = runCatching { engine.voices.orEmpty() }.getOrDefault(emptySet()).filter { v ->
                    !v.isNetworkConnectionRequired && v.locale.language == "en" &&
                        TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED !in v.features.orEmpty()
                }
                voice = usable.firstOrNull { it.locale.country == "GB" } ?: usable.firstOrNull()
                voiceReady = voice != null
            }
            platformChecked = true
        }
    }

    fun speak(words: String) {
        if (words.isBlank()) return
        val engine = tts
        val v = voice
        if (engine != null && v != null) {
            engine.setVoice(v)
            engine.speak(words.take(300), TextToSpeech.QUEUE_FLUSH, null, "assistant")
        } else if (tinyReady) {
            tiny.speak(words.take(300))
        }
    }

    fun stop() { tts?.stop(); tiny.stop() }

    fun shutdown() { tts?.stop(); tts?.shutdown(); tts = null; tiny.release() }
}

/**
 * The assistant: type or talk, and it does one thing from a fixed list. Chart-only changes happen at once (the chart says
 * what it did and offers Undo). Anything with money is never sent by words alone: with one-tap trading on, one bar states
 * exactly what Send will send; with it off, the full ticket opens, with only what you said filled in.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun AssistantSheet(
    session: CoreSession, prefs: Prefs, host: AssistantHost, initialText: String? = null,
    /** The page it was opened on: what words resolve to there (AssistantPages). */
    page: AssistantPage = AssistantPage.OTHER,
    onDismiss: () -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val markets = rememberMarkets(session)
    var text by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var message by remember { mutableStateOf<String?>(null) }
    // A short conversation: when the engine asks for a missing piece it hands back what it understood so far; the next turn
    // carries it as context, so "0.02" or "stop 3940" fills the gap instead of starting over.
    var turns by remember { mutableStateOf<List<AssistantTurn>>(emptyList()) }
    var pending by remember { mutableStateOf<kotlinx.serialization.json.JsonObject?>(null) }
    var bar by remember { mutableStateOf<BarOrder?>(null) }
    var readMarketFor by remember { mutableStateOf<String?>(null) }
    var speakOn by remember { mutableStateOf(false) }
    val speaker = remember { AssistantSpeaker(context) }
    DisposableEffect(Unit) { onDispose { speaker.shutdown() } }
    fun say(words: String) { if (speakOn && speaker.ready) speaker.speak(words) }

    fun symbolFor(said: String?): String =
        resolveAssistantSymbol(said ?: prefs.chartSymbol, markets, session.state?.specs?.keys.orEmpty())

    suspend fun prepare(o: AssistantAction.PrepareOrder, words: String) {
        val symbol = symbolFor(o.symbol)
        val prefill = TicketPrefill(buy = o.buy, assistant = true, lots = o.lots, sl = o.sl, tp = o.tp, riskPct = o.riskPct)
        fun ticket() { host.onTicket(symbol, prefill); onDismiss() }
        // Read now, not when the sheet opened: the owner's one-tap setting at this moment decides.
        if (!prefs.oneClick || !AssistantModels.canConfirmInBar(o)) { ticket(); return }
        val lots = o.lots ?: run { ticket(); return }
        val sl = o.sl ?: run { ticket(); return }
        // Prices stream only for the market in use: ask for this one and give it a moment.
        runCatching { session.client.watch(listOf(symbol)) }
        var waited = 0
        while (!freshQuote(session.quotes[symbol], System.currentTimeMillis()) && waited < 4_000) { delay(250); waited += 250 }
        val quote = session.quotes[symbol]
        val spec = session.state?.specs?.get(symbol)
        val entry = if (quote == null) 0.0 else if (o.buy) quote.ask else quote.bid
        val sizeOk = spec != null && lots >= spec.volumeMin && lots <= spec.volumeMax && kotlin.math.abs(Sizing.roundVolume(spec, lots) - lots) < 1e-9
        val stopOk = if (o.buy) sl < entry else sl > entry
        val targetOk = o.tp == null || (if (o.buy) o.tp > entry else o.tp < entry)
        val armed = session.state?.engine?.armed == true
        if (spec == null || !freshQuote(quote, System.currentTimeMillis()) || !session.connected || !armed || !sizeOk || !stopOk || !targetOk) { ticket(); return }
        val risk = Sizing.riskCash(spec, lots, entry, sl)
        val rules = runCatching { TicketRuleLines.shown(session.client.ruleStatus(symbol, o.buy, lots, sl, o.tp ?: 0.0)) }.getOrDefault(emptyList())
        val facts = AssistantModels.orderFacts(o, markets.label(symbol).let { marketName(it) }, risk.takeIf { it > 0 }, session.state?.currency.orEmpty())
        bar = BarOrder(o.buy, symbol, marketName(markets.label(symbol)), lots, sl, o.tp, facts, rules, words)
        say(words)
    }

    fun send(b: BarOrder) {
        bar = null
        busy = true
        message = "Sending to the broker…"
        scope.launch {
            try {
                // The ticket's confirm path: the same command and the same call, with the risk the engine's rules read.
                val spec = session.state?.specs?.get(b.symbol)
                val quote = session.quotes[b.symbol]
                if (spec == null || !freshQuote(quote, System.currentTimeMillis())) {
                    message = "Nothing was sent: the price is not current. Say it again."
                    return@launch
                }
                val entry = if (b.buy) quote!!.ask else quote!!.bid
                val risk = Sizing.riskCash(spec, b.lots, entry, b.sl)
                val what = "${if (b.buy) "Buy" else "Sell"} ${b.market} ${AssistantModels.num(b.lots)} lots"
                if (!SizeAsk.ok(session, b.symbol, b.lots)) { message = "Nothing was sent."; return@launch }
                val state = runCatching {
                    session.client.mutate(CoreCommands.market(b.symbol, b.buy, b.lots, b.sl, b.tp ?: 0.0, "mobile"), riskCash = risk)
                }.fold({ SendState.of(it) }, { SendState.of(it) })
                message = "$what: ${state.words(session.paper != null)}"
                runCatching { session.refresh() }
            } finally { busy = false }
        }
    }

    fun act(action: AssistantAction, words: String) {
        when (action) {
            is AssistantAction.OpenChart, is AssistantAction.AddStudy, is AssistantAction.RemoveStudy,
            is AssistantAction.DrawLevel, is AssistantAction.MarkPrice, is AssistantAction.ToggleOverlay -> {
                val problem = host.onChart(action, words)
                if (problem != null) message = problem else onDismiss()
            }
            AssistantAction.ShowPositions -> { host.nav.positions(); onDismiss() }
            AssistantAction.ShowHistory -> { host.nav.history(); onDismiss() }
            is AssistantAction.SetAlert -> { host.nav.alert(action); onDismiss() }
            is AssistantAction.StartRule -> { host.nav.rule(action.text); onDismiss() }
            is AssistantAction.StartStrategy -> { host.nav.strategy(action.text); onDismiss() }
            is AssistantAction.OpenPine -> { host.nav.pine(action.prompt); onDismiss() }
            is AssistantAction.ReadMarket -> readMarketFor = symbolFor(action.symbol)
            is AssistantAction.PrepareOrder -> scope.launch { prepare(action, words) }
        }
    }

    fun submit(said: String) {
        val q = said.trim()
        if (q.isEmpty() || busy) return
        busy = true; message = null; bar = null
        scope.launch {
            try {
                val reading = try {
                    AssistantPages.route(page, AssistantModels.parse(session.client.assistantRead(q, pending)), q)
                } catch (e: CancellationException) { throw e } catch (e: Exception) {
                    message = "The assistant could not be reached just now. Try again."
                    return@launch
                }
                turns = AssistantTalk.turnsAfter(turns, q, reading)
                pending = AssistantTalk.contextAfter(reading)
                when (reading) {
                    is AssistantReading.Unknown -> { message = reading.message; say(reading.message) }
                    is AssistantReading.Ask -> { message = reading.question; say(reading.question); if (reading.pending != null) text = "" }
                    is AssistantReading.Action -> {
                        if (reading.action !is AssistantAction.PrepareOrder) say(reading.words)
                        act(reading.action, reading.words)
                    }
                }
            } finally { busy = false }
        }
    }

    // Words from the phone's own assistant: read by the same engine reader and run through the same path as typed words.
    LaunchedEffect(initialText) {
        if (!initialText.isNullOrBlank()) { text = initialText; submit(initialText) }
    }
    // Voice in: on the device only (Dictation.kt). The microphone permission is asked for the first time the mic is pressed.
    // While the mic is in use its panel (sound waves, then "Working out what you said…", or what went wrong) takes the
    // place of the box; when it ends the box comes back filled with what was heard, to check and send with Do it.
    val mic = rememberOnDeviceMic(onFinal = { text = it.take(300); message = null })
    val micCovers = mic.panel.covers
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true)) {
        Column(
            Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = Space.l).padding(bottom = Space.xl).testTag("assistant-sheet"),
            verticalArrangement = Arrangement.spacedBy(Space.m),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("Assistant", style = MaterialTheme.typography.headlineSmall, modifier = Modifier.weight(1f))
                if (speaker.ready) IconButton(
                    onClick = { speakOn = !speakOn; if (!speakOn) speaker.stop() },
                    modifier = Modifier.testTag("assistant-speaker").semantics { contentDescription = if (speakOn) "Reading answers aloud: on" else "Reading answers aloud: off" },
                ) { Icon(if (speakOn) Icons.Filled.VolumeUp else Icons.Filled.VolumeOff, null, tint = if (speakOn) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant) }
            }
            AssistantPages.hint(page)?.let { Hint(it, Modifier.testTag("assistant-page-hint")) }
            if (micCovers) ListeningPanel(mic, tag = "assistant")
            else {
                OutlinedTextField(
                    value = text, onValueChange = { text = it.take(300); message = null },
                    placeholder = { Text(if (pending != null) "Your answer, for example 0.02 or stop 3940" else AssistantPages.placeholder(page)) },
                    minLines = 2, modifier = Modifier.fillMaxWidth().testTag("assistant-text"),
                    keyboardOptions = KeyboardOptions(imeAction = ImeAction.Send),
                    keyboardActions = KeyboardActions(onSend = { submit(text) }),
                )
                if (pending == null && text.isBlank()) {
                    val quickPrompts = when (page) {
                        AssistantPage.CHART -> listOf(
                            "Show BOS" to "show bos",
                            "Show FVG" to "show fair value gaps",
                            "Add VWAP" to "add vwap",
                            "Pine indicator" to "write a pine indicator for EMA 20, 50 and VWAP",
                        )
                        AssistantPage.STRATEGIES -> listOf(
                            "BOS + confirm" to "build a strategy gold H1 BOS with strong close, room, target 2.5R",
                            "Liquidity sweep" to "build a strategy gold M30 liquidity sweep, strong close, target 2.5R",
                            "Pine EMA 9/21" to "write a pine script for EMA 9 and 21 crossover with VWAP",
                        )
                        else -> listOf(
                            "Gold H1" to "gold H1",
                            "Build strategy" to "build a strategy gold H1 BOS with strong close, target 2.5R",
                            "Pine script" to "write a pine script for liquidity sweep with H1 trend filter",
                            "Show FVG" to "show fair value gaps",
                        )
                    }
                    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(Space.s)) {
                        for ((lbl, cmd) in quickPrompts) {
                            FilterChip(
                                selected = false,
                                onClick = { text = cmd; submit(cmd) },
                                label = { Text(lbl) },
                            )
                        }
                    }
                }
                Row(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically) {
                    ActionButton(if (busy) "Working…" else "Do it", Modifier.weight(1f), enabled = text.isNotBlank() && !busy, tag = "assistant-go") { submit(text) }
                    if (mic.available) IconButton(
                        onClick = { mic.toggle() }, enabled = !busy && !mic.working,
                        modifier = Modifier.testTag("assistant-mic").semantics { contentDescription = "Talk" },
                    ) { Icon(Icons.Filled.Mic, null, tint = if (mic.working) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.primary) }
                }
                if (!mic.available) Hint(OnDeviceMic.UNAVAILABLE, Modifier.testTag("assistant-voice-hint"))
                mic.downloadLine?.let { Hint(it, Modifier.testTag("assistant-voice-download")) }
            }
            // The earlier turns of a conversation, short; the latest answer is the message below.
            val earlier = if (turns.lastOrNull()?.fromUser == false && turns.last().text == message) turns.dropLast(1) else turns
            if (turns.size > 2) for ((i, t) in earlier.takeLast(6).withIndex()) {
                Text(
                    if (t.fromUser) "You: ${t.text}" else t.text, style = MaterialTheme.typography.bodySmall,
                    color = if (t.fromUser) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.testTag("assistant-turn-$i"),
                )
            }
            message?.let { Text(it, style = MaterialTheme.typography.bodyLarge, modifier = Modifier.testTag("assistant-message")) }
            if (pending != null) TextButton(
                onClick = { pending = null; turns = emptyList(); message = null; text = "" },
                modifier = Modifier.testTag("assistant-start-over"),
            ) { Text("Start over") }
            bar?.let { b ->
                Surface(color = MaterialTheme.colorScheme.surfaceVariant, shape = RoundedCornerShape(Radius.panel), modifier = Modifier.fillMaxWidth().testTag("assistant-bar")) {
                    Column(Modifier.padding(Space.l), verticalArrangement = Arrangement.spacedBy(Space.s)) {
                        Text("This will be sent", style = MaterialTheme.typography.labelLarge, color = MaterialTheme.colorScheme.onSurfaceVariant)
                        if (b.words.isNotBlank()) Text(b.words, style = MaterialTheme.typography.bodyMedium, modifier = Modifier.testTag("assistant-words"))
                        for ((i, f) in b.facts.withIndex()) {
                            Column {
                                if (i > 0) Text(f.label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                Text(
                                    if (i == 0) "${f.label} ${f.value}" else f.value,
                                    style = if (i == 0) MaterialTheme.typography.headlineMedium else MaterialTheme.typography.displaySmall,
                                    color = if (i == 0) (if (b.buy) ProfitGreen else LossRed) else MaterialTheme.colorScheme.onSurface,
                                )
                            }
                        }
                        for (r in b.rules) Text(r.words, style = MaterialTheme.typography.bodySmall, color = if (r.blocking) WarnAmber else MaterialTheme.colorScheme.onSurfaceVariant)
                        Row(horizontalArrangement = Arrangement.spacedBy(Space.s), verticalAlignment = Alignment.CenterVertically) {
                            Button(
                                onClick = { send(b) }, enabled = !busy,
                                colors = ButtonDefaults.buttonColors(containerColor = if (b.buy) ProfitGreen else LossRed),
                                modifier = Modifier.weight(1f).testTag("assistant-send"),
                            ) { Text("Send") }
                            TextButton(onClick = { bar = null }) { Text("Cancel") }
                        }
                    }
                }
            }
        }
    }
    readMarketFor?.let { sym ->
        MarketReadSheet(session, sym, prefs.chartTimeframe, markets.label(sym)) { readMarketFor = null }
    }
}
