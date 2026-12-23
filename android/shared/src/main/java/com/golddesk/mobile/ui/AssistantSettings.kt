package com.golddesk.mobile.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.FilterChip
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import com.golddesk.mobile.data.CoreSession
import com.golddesk.mobile.engine.AiProviderSettings
import com.golddesk.mobile.engine.AiSettingsStore
import com.golddesk.mobile.engine.ModelConfig
import com.golddesk.mobile.engine.ModelManager
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull

private val AiJson = Json { ignoreUnknownKeys = true; isLenient = true }

/** Fixed words of the on-device assistant page. */
internal object AssistantWords {
    const val PRIVACY = "Keys stay privately on this device. Built-in offline mode sends nothing anywhere."
    const val WHAT = "Every AI-written Pine script is verified by our Pine compiler and every strategy is checked by our engine before it opens — with automatic error repair and instant offline fallback."
    fun progress(done: Long, total: Long): String =
        if (total > 0) "${ModelConfig.sizeWords(done)} of ${ModelConfig.sizeWords(total)}" else ModelConfig.sizeWords(done)
}

/** AI & Assistant settings: Bring Your Own Subscription / API key + multi-tier on-device GGUF catalog. */
@Composable
internal fun ColumnScope.AssistantPage(session: CoreSession?, onInfo: (String) -> Unit) {
    val context = LocalContext.current
    val models = ModelManager.of(context)
    val scope = rememberCoroutineScope()

    var cfg by remember { mutableStateOf(AiSettingsStore.load(context)) }
    var showKey by remember { mutableStateOf(false) }
    var testing by remember { mutableStateOf(false) }
    var testStatus by remember { mutableStateOf<String?>(null) }

    var installed by remember { mutableStateOf(models.installed) }
    var done by remember { mutableStateOf(0L) }
    var total by remember { mutableStateOf(-1L) }
    var job by remember { mutableStateOf<Job?>(null) }
    var message by remember { mutableStateOf<String?>(null) }
    var mobileData by remember { mutableStateOf(false) }
    var downloading by remember { mutableStateOf(false) }

    Text("AI Provider (Bring Your Own Key)", modifier = Modifier.settingSpot("AI Provider"), style = MaterialTheme.typography.titleMedium)
    Hint("Connect your own OpenAI, Anthropic Claude, Google Gemini, OpenRouter, DeepSeek, Ollama, or local Inkling 2 Mini server — or keep Built-in Offline ($0/mo).")
    KeyValue("Active", cfg.displayLabel())

    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for ((id, label) in listOf(
            "builtin" to "Built-in Offline",
            "openai" to "OpenAI",
            "anthropic" to "Claude",
            "gemini" to "Gemini",
            "custom" to "Custom / Local",
        )) {
            FilterChip(
                selected = cfg.provider == id,
                onClick = {
                    val nextModel = if (cfg.provider == id) cfg.model else AiProviderSettings.defaultModelFor(id)
                    val nextUrl = if (id == "custom" && cfg.baseUrl.isBlank()) AiProviderSettings.defaultBaseUrlFor(id) else cfg.baseUrl
                    cfg = cfg.copy(provider = id, model = nextModel, baseUrl = nextUrl)
                    testStatus = null
                },
                label = { Text(label) },
            )
        }
    }

    if (cfg.provider != "builtin") {
        val suggested = AiProviderSettings.suggestedModelsFor(cfg.provider)
        if (suggested.isNotEmpty()) {
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                for (m in suggested) {
                    FilterChip(
                        selected = cfg.resolvedModel() == m,
                        onClick = { cfg = cfg.copy(model = m) },
                        label = { Text(m) },
                    )
                }
            }
        }
        OutlinedTextField(
            value = cfg.model,
            onValueChange = { cfg = cfg.copy(model = it.take(100)) },
            label = { Text("Model") },
            placeholder = { Text(AiProviderSettings.defaultModelFor(cfg.provider)) },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        if (cfg.provider == "custom") {
            OutlinedTextField(
                value = cfg.baseUrl,
                onValueChange = { cfg = cfg.copy(baseUrl = it.take(240)) },
                label = { Text("OpenAI-compatible Base URL") },
                placeholder = { Text("http://127.0.0.1:11434/v1 or https://openrouter.ai/api/v1") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        }
        OutlinedTextField(
            value = cfg.apiKey,
            onValueChange = { cfg = cfg.copy(apiKey = it.take(240)) },
            label = { Text(if (cfg.provider == "custom") "API key (optional for local servers)" else "API key") },
            singleLine = true,
            visualTransformation = if (showKey) VisualTransformation.None else PasswordVisualTransformation(),
            trailingIcon = {
                TextButton(onClick = { showKey = !showKey }) { Text(if (showKey) "Hide" else "Show") }
            },
            modifier = Modifier.fillMaxWidth(),
        )
    }

    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        ActionButton("Save AI settings", Modifier.weight(1f), tag = "ai-save") {
            AiSettingsStore.save(context, cfg)
            onInfo("Saved AI provider: ${cfg.displayLabel()}")
        }
        if (cfg.provider != "builtin" && session != null) {
            ActionButton(if (testing) "Testing…" else "Test", Modifier.weight(1f), enabled = !testing, tag = "ai-test") {
                AiSettingsStore.save(context, cfg)
                testing = true
                testStatus = null
                scope.launch {
                    runCatching {
                        val raw = session.client.aiTest(cfg)
                        val o = AiJson.parseToJsonElement(raw).jsonObject
                        val ok = o["ok"]?.jsonPrimitive?.booleanOrNull == true
                        val ms = o["latency_ms"]?.jsonPrimitive?.longOrNull ?: 0L
                        val err = o["error"]?.jsonPrimitive?.content
                        if (ok) "Connected (${ms} ms) · ${cfg.resolvedModel()}" else "Failed: ${err ?: "check key/URL"}"
                    }.onSuccess { testStatus = it }
                        .onFailure { testStatus = "Failed: ${it.message ?: "connection error"}" }
                    testing = false
                }
            }
        }
    }
    testStatus?.let { Hint(it) }
    Hint(AssistantWords.PRIVACY)
    Hint(AssistantWords.WHAT)

    Gap(8)
    Text("On-Device Open-Weight Models (llama.cpp)", modifier = Modifier.settingSpot("On-Device Open-Weight Models"), style = MaterialTheme.typography.titleMedium)
    Hint("Google Gemma 4 E2B is selected by default as the best all-round phone model for Pine Script, strategy JSON, and long context. You can switch tiers any time.")
    val selectedTier = ModelConfig.tierById(cfg.onDeviceModelId)
    val tierInstalled = models.isInstalled(selectedTier)
    val tierBytes = models.sizeBytes(selectedTier)
    Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
        for (tier in ModelConfig.CATALOG) {
            val shortName = tier.title.substringBefore(" (") + if (tier.isDefault) " · Default" else ""
            FilterChip(
                selected = tier.id == selectedTier.id,
                onClick = {
                    cfg = cfg.copy(onDeviceModelId = tier.id)
                    AiSettingsStore.save(context, cfg)
                    installed = models.isInstalled(tier)
                    message = null
                },
                label = { Text(shortName) },
            )
        }
    }
    KeyValue("Model", selectedTier.title + if (selectedTier.isDefault) " (Default)" else "")
    KeyValue("Download size", ModelConfig.sizeWords(selectedTier.approxBytes))
    KeyValue("Memory", "${selectedTier.minRamGb} GB+ RAM")
    KeyValue("Licence", selectedTier.licence)
    Hint(selectedTier.bestFor)

    if (selectedTier.localServerOnly) {
        ActionButton("Use as Custom Local Server preset", Modifier.fillMaxWidth()) {
            cfg = cfg.copy(
                provider = "custom",
                model = selectedTier.id,
                baseUrl = cfg.baseUrl.ifBlank { "http://127.0.0.1:8080/v1" },
            )
            AiSettingsStore.save(context, cfg)
            onInfo("Switched AI provider to Custom Server (${selectedTier.title}). Set your Mac/PC LAN IP above.")
        }
    } else {
        KeyValue("Status", if (tierInstalled || installed) "Installed on phone" else if (downloading) "Downloading…" else "Not installed")
        OutlinedTextField(
            value = cfg.onDeviceDownloadUrl,
            onValueChange = {
                cfg = cfg.copy(onDeviceDownloadUrl = it.take(300))
                AiSettingsStore.save(context, cfg)
            },
            label = { Text("Custom GGUF URL (optional)") },
            placeholder = { Text("Leave blank for default open-weight download") },
            singleLine = true,
            modifier = Modifier.fillMaxWidth(),
        )
        if (downloading) {
            if (total > 0) LinearProgressIndicator(progress = { (done.toFloat() / total).coerceIn(0f, 1f) }, modifier = Modifier.fillMaxWidth())
            else LinearProgressIndicator(Modifier.fillMaxWidth())
            Hint(AssistantWords.progress(done, total))
            ActionButton("Pause", Modifier.fillMaxWidth(), tag = "assistant-pause") { job?.cancel() }
        } else if (tierInstalled || installed) {
            ActionButton("Remove ${selectedTier.title.substringBefore(" (")}", Modifier.fillMaxWidth(), danger = true, tag = "assistant-remove") {
                scope.launch {
                    models.remove(selectedTier)
                    installed = false
                    onInfo("Removed ${selectedTier.title.substringBefore(" (")}. Storage freed.")
                }
            }
        } else {
            SwitchLine("Use mobile data", "Off: the download waits for Wi-Fi.", mobileData) { mobileData = it }
            ActionButton(
                if (tierBytes > 0) "Resume download" else "Download ${selectedTier.title.substringBefore(" (")}",
                Modifier.fillMaxWidth(),
                tag = "assistant-download",
            ) {
                message = null
                downloading = true
                job = scope.launch {
                    try {
                        when (val r = models.download(selectedTier, mobileData, cfg.onDeviceDownloadUrl) { d, t -> done = d; total = t }) {
                            ModelManager.Result.Done -> {
                                installed = true
                                onInfo("${selectedTier.title.substringBefore(" (")} is installed and ready on this phone.")
                            }
                            is ModelManager.Result.Failed -> message = r.message
                        }
                    } finally { downloading = false }
                }
            }
        }
    }
    message?.let { Hint(it, Modifier.testTag("assistant-message")) }
    Hint("Educational and testing assistant only. AI-generated scripts or strategies can contain errors; always review and test manually.")
    OfflineVoiceSection(onInfo)
}

/** What the rulebook sheet needs from the on-device assistant. */
internal class AssistantHook(
    /** True when the model is installed and the library is present. */
    val ready: () -> Boolean,
    /** Proposals for sentences the keyword reader left unread. Never saves anything. */
    val propose: suspend (List<String>) -> List<com.golddesk.mobile.engine.AssistantPrompts.Proposal>,
)

internal fun assistantHook(
    context: android.content.Context,
    read: suspend (String) -> com.golddesk.mobile.data.RulebookReading,
): AssistantHook {
    val models = ModelManager.of(context)
    val mode = com.golddesk.mobile.engine.AssistantPrompts.MODE
    return AssistantHook(
        ready = { models.installed && com.golddesk.mobile.engine.LocalModel.available },
        propose = propose@{ unread ->
            val handle = models.handle()
            if (handle == 0L) return@propose emptyList()
            val grammar = if (mode == com.golddesk.mobile.engine.AssistantMode.JSON) models.grammar() else ""
            if (mode == com.golddesk.mobile.engine.AssistantMode.JSON && grammar.isEmpty()) return@propose emptyList()
            com.golddesk.mobile.engine.AssistantPrompts.propose(mode, unread,
                generate = { prompt, max -> com.golddesk.mobile.engine.LocalModel.generate(handle, prompt, grammar, max, ModelConfig.TEMPERATURE) },
                read = read)
        },
    )
}
